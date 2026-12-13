use std::fmt::Write as _;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{ACCEPT, AUTHORIZATION, CACHE_CONTROL, USER_AGENT};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::curator::{
    prepare_squad_pack_export, CuratorError, ExportedConfigFile, PrepareSquadPackRequest,
    PreparedSquadPackExport,
};
use crate::ledger::{normalize_rel_path, DeploymentLedger};
use crate::manifest::{validate_safe_rel_path, ManifestError, SquadPackManifest, SyncedConfig};
use crate::platform::GameInstall;
use crate::ue4ss_compat::Ue4ssCompatibilityReport;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_USER_AGENT: &str = "red-river-sync/0.1";
const GITHUB_API_BASE: &str = "https://api.github.com";
const GITHUB_API_ACCEPT: &str = "application/vnd.github+json";
const GITHUB_API_VERSION: &str = "2022-11-28";

#[derive(Debug, Error)]
pub enum FetchError {
    #[error("invalid Squad Pack repository URL: {0}")]
    InvalidUrl(String),
    #[error("unsafe repository file path: {0}")]
    UnsafeRepoPath(String),
    #[error("unauthorized ({status}) fetching {url}; check GitHub PAT for private repositories")]
    Unauthorized { status: u16, url: String },
    #[error("resource not found (404) at {url}")]
    NotFound { url: String },
    #[error("unexpected HTTP status {status} fetching {url}")]
    HttpStatus { status: u16, url: String },
    #[error("network error: {0}")]
    Network(String),
    #[error("invalid manifest: {0}")]
    Manifest(#[from] ManifestError),
    #[error("SHA-256 mismatch for {repo_path}: expected {expected}, got {actual}")]
    HashMismatch {
        repo_path: String,
        expected: String,
        actual: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
    Patch,
}

pub trait HttpTransport: Send + Sync {
    fn get<'a>(
        &'a self,
        url: &'a str,
        bearer_token: Option<&'a str>,
    ) -> Pin<Box<dyn Future<Output = Result<HttpResponse, FetchError>> + Send + 'a>>;
}

pub trait GitHubApiTransport: Send + Sync {
    fn send_json<'a>(
        &'a self,
        method: HttpMethod,
        url: &'a str,
        bearer_token: &'a str,
        body: Option<&'a Value>,
    ) -> Pin<Box<dyn Future<Output = Result<HttpResponse, FetchError>> + Send + 'a>>;
}

#[derive(Debug, Clone)]
pub struct ReqwestTransport {
    client: Client,
}

impl ReqwestTransport {
    pub fn new() -> Result<Self, FetchError> {
        let client = Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|err| FetchError::Network(err.to_string()))?;
        Ok(Self { client })
    }
}

impl HttpTransport for ReqwestTransport {
    fn get<'a>(
        &'a self,
        url: &'a str,
        bearer_token: Option<&'a str>,
    ) -> Pin<Box<dyn Future<Output = Result<HttpResponse, FetchError>> + Send + 'a>> {
        Box::pin(async move {
            let mut req = self
                .client
                .get(url)
                .header(USER_AGENT, DEFAULT_USER_AGENT)
                .header(CACHE_CONTROL, "no-cache");
            if let Some(token) = bearer_token {
                req = req.header(AUTHORIZATION, format!("Bearer {token}"));
            }

            let response = req
                .send()
                .await
                .map_err(|err| FetchError::Network(err.to_string()))?;
            let status = response.status().as_u16();
            let body = response
                .bytes()
                .await
                .map_err(|err| FetchError::Network(err.to_string()))?
                .to_vec();

            Ok(HttpResponse { status, body })
        })
    }
}

impl GitHubApiTransport for ReqwestTransport {
    fn send_json<'a>(
        &'a self,
        method: HttpMethod,
        url: &'a str,
        bearer_token: &'a str,
        body: Option<&'a Value>,
    ) -> Pin<Box<dyn Future<Output = Result<HttpResponse, FetchError>> + Send + 'a>> {
        Box::pin(async move {
            let req = match method {
                HttpMethod::Get => self.client.get(url),
                HttpMethod::Post => self.client.post(url),
                HttpMethod::Patch => self.client.patch(url),
            }
            .header(USER_AGENT, DEFAULT_USER_AGENT)
            .header(ACCEPT, GITHUB_API_ACCEPT)
            .header("X-GitHub-Api-Version", GITHUB_API_VERSION)
            .header(AUTHORIZATION, format!("Bearer {bearer_token}"));

            let req = if let Some(payload) = body {
                req.json(payload)
            } else {
                req
            };

            let response = req
                .send()
                .await
                .map_err(|err| FetchError::Network(err.to_string()))?;
            let status = response.status().as_u16();
            let resp_body = response
                .bytes()
                .await
                .map_err(|err| FetchError::Network(err.to_string()))?
                .to_vec();

            Ok(HttpResponse {
                status,
                body: resp_body,
            })
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubRepoTarget {
    pub owner: String,
    pub repo: String,
    pub branch: Option<String>,
}

fn is_valid_github_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment.chars().any(char::is_whitespace)
}

/// Parses a GitHub repository URL (`github.com`) or raw content URL
/// (`raw.githubusercontent.com`) into `{ owner, repo, branch }`.
/// Returns `branch: None` when the URL points at the repository root without an
/// explicit branch so the caller can resolve the repository's default branch via
/// the GitHub API.
pub fn parse_github_repo_target(input: &str) -> Result<GitHubRepoTarget, FetchError> {
    let trimmed = input.trim();
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_fragment
        .split('?')
        .next()
        .unwrap_or(without_fragment)
        .trim_end_matches('/');

    if let Some(rest) = without_query
        .strip_prefix("https://github.com/")
        .or_else(|| without_query.strip_prefix("http://github.com/"))
    {
        let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() < 2 {
            return Err(FetchError::InvalidUrl(input.to_string()));
        }
        let owner = parts[0];
        let repo = parts[1].strip_suffix(".git").unwrap_or(parts[1]);
        if !is_valid_github_segment(owner) || !is_valid_github_segment(repo) {
            return Err(FetchError::InvalidUrl(input.to_string()));
        }
        let branch = match parts.get(2).copied() {
            None => None,
            Some("tree") | Some("blob") => {
                let b = parts
                    .get(3)
                    .copied()
                    .filter(|s| is_valid_github_segment(s))
                    .ok_or_else(|| FetchError::InvalidUrl(input.to_string()))?;
                Some(b.to_string())
            }
            Some(_) => return Err(FetchError::InvalidUrl(input.to_string())),
        };

        return Ok(GitHubRepoTarget {
            owner: owner.to_string(),
            repo: repo.to_string(),
            branch,
        });
    }

    if let Some(rest) = without_query
        .strip_prefix("https://raw.githubusercontent.com/")
        .or_else(|| without_query.strip_prefix("http://raw.githubusercontent.com/"))
    {
        let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() < 3 {
            return Err(FetchError::InvalidUrl(input.to_string()));
        }
        let owner = parts[0];
        let repo = parts[1].strip_suffix(".git").unwrap_or(parts[1]);
        if !is_valid_github_segment(owner) || !is_valid_github_segment(repo) {
            return Err(FetchError::InvalidUrl(input.to_string()));
        }
        let branch = if parts.get(2).copied() == Some("refs")
            && parts.get(3).copied() == Some("heads")
        {
            parts
                .get(4)
                .copied()
                .filter(|s| is_valid_github_segment(s))
                .ok_or_else(|| FetchError::InvalidUrl(input.to_string()))?
        } else {
            let b = parts[2];
            if !is_valid_github_segment(b) {
                return Err(FetchError::InvalidUrl(input.to_string()));
            }
            b
        };

        return Ok(GitHubRepoTarget {
            owner: owner.to_string(),
            repo: repo.to_string(),
            branch: Some(branch.to_string()),
        });
    }

    Err(FetchError::InvalidUrl(input.to_string()))
}

/// Encodes arbitrary bytes using standard RFC 4648 base64 (`+`, `/`, `=` padding)
/// for GitHub Git Data API blob creation.
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };

        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Normalizes a GitHub repository URL or raw content URL into a raw base URL
/// (without trailing slash or `/manifest.json`) suitable for fetching `manifest.json`
/// and relative **Synced Config** paths.
pub fn normalize_github_raw_base_url(input: &str) -> Result<String, FetchError> {
    let trimmed = input.trim().trim_end_matches('/');
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(FetchError::InvalidUrl(input.to_string()));
    }

    if let Some(rest) = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
    {
        let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() < 2 {
            return Err(FetchError::InvalidUrl(input.to_string()));
        }
        let owner = parts[0];
        let repo = parts[1].strip_suffix(".git").unwrap_or(parts[1]);
        let branch = match parts.get(2).copied() {
            Some("tree") | Some("blob") => parts
                .get(3)
                .copied()
                .ok_or_else(|| FetchError::InvalidUrl(input.to_string()))?,
            None => "main",
            Some(_) => return Err(FetchError::InvalidUrl(input.to_string())),
        };
        return Ok(format!(
            "https://raw.githubusercontent.com/{owner}/{repo}/{branch}"
        ));
    }

    let base = trimmed
        .strip_suffix("/manifest.json")
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if base.is_empty() {
        return Err(FetchError::InvalidUrl(input.to_string()));
    }
    Ok(base.to_string())
}

#[derive(Clone)]
pub struct GitHubFetcher {
    transport: Arc<dyn HttpTransport>,
    base_url: String,
    pat: Option<String>,
}

impl GitHubFetcher {
    pub fn new(repo_or_raw_url: impl AsRef<str>, pat: Option<String>) -> Result<Self, FetchError> {
        let transport = Arc::new(ReqwestTransport::new()?);
        Self::with_transport(repo_or_raw_url, pat, transport)
    }

    pub fn with_transport(
        repo_or_raw_url: impl AsRef<str>,
        pat: Option<String>,
        transport: Arc<dyn HttpTransport>,
    ) -> Result<Self, FetchError> {
        let base_url = normalize_github_raw_base_url(repo_or_raw_url.as_ref())?;
        let cleaned_pat = pat
            .map(|token| token.trim().to_string())
            .filter(|token| !token.is_empty());

        Ok(Self {
            transport,
            base_url,
            pat: cleaned_pat,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub async fn fetch_manifest(&self) -> Result<SquadPackManifest, FetchError> {
        let bytes = self.fetch_raw_file("manifest.json").await?;
        let text = String::from_utf8_lossy(&bytes);
        let manifest = SquadPackManifest::parse_and_validate(&text)?;
        Ok(manifest)
    }

    pub async fn fetch_synced_config(&self, config: &SyncedConfig) -> Result<Vec<u8>, FetchError> {
        let bytes = self.fetch_raw_file(&config.repo_path).await?;
        let actual = sha256_bytes(&bytes);
        let expected = config.sha256.trim().to_ascii_lowercase();
        if actual != expected {
            return Err(FetchError::HashMismatch {
                repo_path: config.repo_path.clone(),
                expected,
                actual,
            });
        }
        Ok(bytes)
    }

    pub async fn fetch_raw_file(&self, repo_path: &str) -> Result<Vec<u8>, FetchError> {
        validate_safe_rel_path("repo_path", repo_path, false)
            .map_err(|_| FetchError::UnsafeRepoPath(repo_path.to_string()))?;

        let rel = normalize_rel_path(repo_path);
        let url = format!("{}/{rel}", self.base_url);

        let response = self.transport.get(&url, self.pat.as_deref()).await?;

        if (200..300).contains(&response.status) {
            return Ok(response.body);
        }

        match response.status {
            401 | 403 => Err(FetchError::Unauthorized {
                status: response.status,
                url,
            }),
            404 => Err(FetchError::NotFound { url }),
            status => Err(FetchError::HttpStatus { status, url }),
        }
    }
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishSquadPackRequest {
    pub pack_version: String,
    pub tested_steam_build_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishSquadPackReport {
    pub owner: String,
    pub repo: String,
    pub branch: String,
    pub commit_sha: String,
    pub commit_url: String,
    pub pack_version: String,
    pub tested_steam_build_id: String,
    pub exported_configs: Vec<ExportedConfigFile>,
    pub missing_local_configs: Vec<String>,
    pub fingerprinted_mods: usize,
    pub ue4ss_compatibility: Ue4ssCompatibilityReport,
}

#[derive(Debug, Error)]
pub enum PublishError {
    #[error("GitHub PAT is required to publish a Squad Pack. Add a fine-grained PAT with 'Contents: Read & Write' permission in Settings.")]
    MissingGitHubPat,
    #[error("invalid GitHub repository URL for publishing: {0}")]
    InvalidRepoUrl(String),
    #[error("cannot publish Squad Pack with incompatible UE4SS Requirements: {}", .0.join(", "))]
    Ue4ssIncompatible(Vec<String>),
    #[error("{0}")]
    Curator(#[from] CuratorError),
    #[error("GitHub rejected the token (HTTP {status}): {message}. Verify your fine-grained PAT grants 'Contents: Read & Write' on this repository.")]
    Unauthorized { status: u16, message: String },
    #[error("remote branch '{branch}' moved before publish could fast-forward ({message}). Refresh the Squad Pack, review changes, and try again.")]
    NonFastForwardConflict { branch: String, message: String },
    #[error("GitHub resource not found (404) at {url}: {message}")]
    NotFound { url: String, message: String },
    #[error("GitHub API error (HTTP {status}) at {url}: {message}")]
    ApiError {
        status: u16,
        url: String,
        message: String,
    },
    #[error("network error communicating with GitHub: {0}")]
    Network(String),
    #[error("unexpected GitHub API response from {url}: {message}")]
    InvalidResponse { url: String, message: String },
}

fn extract_github_error_message(body: &[u8]) -> String {
    if let Ok(value) = serde_json::from_slice::<Value>(body) {
        if let Some(msg) = value.get("message").and_then(Value::as_str) {
            if !msg.trim().is_empty() {
                return msg.trim().to_string();
            }
        }
    }
    let fallback = String::from_utf8_lossy(body).trim().to_string();
    if fallback.is_empty() {
        "no details returned".to_string()
    } else {
        fallback
    }
}

fn default_commit_message(pack_version: &str) -> String {
    let trimmed = pack_version.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    format!("Publish Squad Pack v{stripped}")
}

fn parse_json_response(url: &str, response: HttpResponse) -> Result<Value, PublishError> {
    if (200..300).contains(&response.status) {
        return serde_json::from_slice(&response.body).map_err(|err| {
            PublishError::InvalidResponse {
                url: url.to_string(),
                message: err.to_string(),
            }
        });
    }

    let message = extract_github_error_message(&response.body);
    match response.status {
        401 | 403 => Err(PublishError::Unauthorized {
            status: response.status,
            message,
        }),
        404 => Err(PublishError::NotFound {
            url: url.to_string(),
            message,
        }),
        status => Err(PublishError::ApiError {
            status,
            url: url.to_string(),
            message,
        }),
    }
}

async fn api_json_request(
    transport: &dyn GitHubApiTransport,
    method: HttpMethod,
    url: &str,
    token: &str,
    body: Option<&Value>,
) -> Result<Value, PublishError> {
    let response = transport
        .send_json(method, url, token, body)
        .await
        .map_err(|err| PublishError::Network(err.to_string()))?;
    parse_json_response(url, response)
}

fn require_string_field(value: &Value, path: &[&str], url: &str) -> Result<String, PublishError> {
    let mut current = value;
    for key in path {
        current = current
            .get(*key)
            .ok_or_else(|| PublishError::InvalidResponse {
                url: url.to_string(),
                message: format!("missing field '{}'", path.join(".")),
            })?;
    }
    current
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| PublishError::InvalidResponse {
            url: url.to_string(),
            message: format!("field '{}' must be a non-empty string", path.join(".")),
        })
}

/// Publishes a pre-prepared **Squad Pack** export (`PreparedSquadPackExport`) to GitHub
/// as **one atomic commit** via the Git Data API using the supplied `GitHubApiTransport`.
pub async fn publish_prepared_squad_pack_with_transport(
    repo_url: &str,
    github_pat: Option<&str>,
    prepared: PreparedSquadPackExport,
    commit_message: Option<&str>,
    transport: Arc<dyn GitHubApiTransport>,
) -> Result<PublishSquadPackReport, PublishError> {
    let token = github_pat
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or(PublishError::MissingGitHubPat)?;

    let target = parse_github_repo_target(repo_url)
        .map_err(|_| PublishError::InvalidRepoUrl(repo_url.to_string()))?;

    if prepared.ue4ss_compatibility.has_incompatible {
        let details: Vec<String> = prepared
            .ue4ss_compatibility
            .incompatible_entries()
            .map(|entry| {
                let req = entry.requirement.as_deref().unwrap_or("unknown");
                format!(
                    "{} (requires {}, pinned UE4SS {})",
                    entry.mod_name, req, prepared.ue4ss_compatibility.pinned_ue4ss_version
                )
            })
            .collect();
        return Err(PublishError::Ue4ssIncompatible(details));
    }

    let repo_api = format!("{GITHUB_API_BASE}/repos/{}/{}", target.owner, target.repo);

    // 1. Resolve default branch when omitted from URL.
    let branch = match target.branch {
        Some(branch) => branch,
        None => {
            let repo_json =
                api_json_request(transport.as_ref(), HttpMethod::Get, &repo_api, token, None)
                    .await?;
            require_string_field(&repo_json, &["default_branch"], &repo_api)?
        }
    };

    // 2. Fetch current branch ref -> head_sha.
    let ref_get_url = format!("{repo_api}/git/ref/heads/{branch}");
    let ref_json =
        api_json_request(transport.as_ref(), HttpMethod::Get, &ref_get_url, token, None).await?;
    let head_sha = require_string_field(&ref_json, &["object", "sha"], &ref_get_url)?;

    // 3. Fetch commit object -> base_tree SHA.
    let commit_get_url = format!("{repo_api}/git/commits/{head_sha}");
    let commit_json = api_json_request(
        transport.as_ref(),
        HttpMethod::Get,
        &commit_get_url,
        token,
        None,
    )
    .await?;
    let base_tree_sha = require_string_field(&commit_json, &["tree", "sha"], &commit_get_url)?;

    // 4. Create blobs for manifest.json + all exported Synced Configs.
    let blobs_url = format!("{repo_api}/git/blobs");
    let manifest_blob_body = json!({
        "content": encode_base64(&prepared.manifest_bytes),
        "encoding": "base64",
    });
    let manifest_blob_json = api_json_request(
        transport.as_ref(),
        HttpMethod::Post,
        &blobs_url,
        token,
        Some(&manifest_blob_body),
    )
    .await?;
    let manifest_blob_sha = require_string_field(&manifest_blob_json, &["sha"], &blobs_url)?;

    let mut tree_entries = Vec::with_capacity(1 + prepared.config_payloads.len());
    tree_entries.push(json!({
        "path": "manifest.json",
        "mode": "100644",
        "type": "blob",
        "sha": manifest_blob_sha,
    }));

    let mut exported_configs = Vec::with_capacity(prepared.config_payloads.len());
    for payload in prepared.config_payloads {
        let cfg_blob_body = json!({
            "content": encode_base64(&payload.bytes),
            "encoding": "base64",
        });
        let cfg_blob_json = api_json_request(
            transport.as_ref(),
            HttpMethod::Post,
            &blobs_url,
            token,
            Some(&cfg_blob_body),
        )
        .await?;
        let cfg_blob_sha = require_string_field(&cfg_blob_json, &["sha"], &blobs_url)?;

        tree_entries.push(json!({
            "path": payload.repo_path,
            "mode": "100644",
            "type": "blob",
            "sha": cfg_blob_sha,
        }));
        exported_configs.push(payload.meta);
    }

    // 5. Create new tree rooted at base_tree.
    let trees_url = format!("{repo_api}/git/trees");
    let tree_body = json!({
        "base_tree": base_tree_sha,
        "tree": tree_entries,
    });
    let tree_json = api_json_request(
        transport.as_ref(),
        HttpMethod::Post,
        &trees_url,
        token,
        Some(&tree_body),
    )
    .await?;
    let new_tree_sha = require_string_field(&tree_json, &["sha"], &trees_url)?;

    // 6. Create one atomic commit with parent = head_sha.
    let message = commit_message
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| default_commit_message(&prepared.pack_version));

    let commits_url = format!("{repo_api}/git/commits");
    let new_commit_body = json!({
        "message": message,
        "tree": new_tree_sha,
        "parents": [head_sha],
    });
    let new_commit_json = api_json_request(
        transport.as_ref(),
        HttpMethod::Post,
        &commits_url,
        token,
        Some(&new_commit_body),
    )
    .await?;
    let commit_sha = require_string_field(&new_commit_json, &["sha"], &commits_url)?;

    // 7. Fast-forward the target branch ref with force: false.
    let ref_patch_url = format!("{repo_api}/git/refs/heads/{branch}");
    let patch_body = json!({
        "sha": commit_sha,
        "force": false,
    });
    let patch_response = transport
        .send_json(HttpMethod::Patch, &ref_patch_url, token, Some(&patch_body))
        .await
        .map_err(|err| PublishError::Network(err.to_string()))?;

    if matches!(patch_response.status, 409 | 422) {
        return Err(PublishError::NonFastForwardConflict {
            branch,
            message: extract_github_error_message(&patch_response.body),
        });
    }
    let _ = parse_json_response(&ref_patch_url, patch_response)?;

    let commit_url = format!(
        "https://github.com/{}/{}/commit/{}",
        target.owner, target.repo, commit_sha
    );

    Ok(PublishSquadPackReport {
        owner: target.owner,
        repo: target.repo,
        branch,
        commit_sha,
        commit_url,
        pack_version: prepared.pack_version,
        tested_steam_build_id: prepared.tested_steam_build_id,
        exported_configs,
        missing_local_configs: prepared.missing_local_configs,
        fingerprinted_mods: prepared.fingerprinted_mods,
        ue4ss_compatibility: prepared.ue4ss_compatibility,
    })
}

/// Validates and publishes the active **Squad Pack** (manifest + local tuned **Synced Configs** +
/// `expected_files` fingerprints) to GitHub as one atomic commit using a custom transport.
pub async fn publish_squad_pack_to_github_with_transport(
    repo_url: &str,
    github_pat: Option<&str>,
    manifest: &SquadPackManifest,
    install: &GameInstall,
    ledger: Option<&DeploymentLedger>,
    request: &PublishSquadPackRequest,
    transport: Arc<dyn GitHubApiTransport>,
) -> Result<PublishSquadPackReport, PublishError> {
    // Check PAT and URL before touching disk or network.
    let token = github_pat
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or(PublishError::MissingGitHubPat)?;
    parse_github_repo_target(repo_url)
        .map_err(|_| PublishError::InvalidRepoUrl(repo_url.to_string()))?;

    let prepared = prepare_squad_pack_export(
        manifest,
        install,
        ledger,
        &PrepareSquadPackRequest {
            pack_version: request.pack_version.clone(),
            tested_steam_build_id: request.tested_steam_build_id.clone(),
        },
    )?;

    publish_prepared_squad_pack_with_transport(
        repo_url,
        Some(token),
        prepared,
        request.commit_message.as_deref(),
        transport,
    )
    .await
}

/// Production entry point using `ReqwestTransport` to publish the **Squad Pack** directly to GitHub.
pub async fn publish_squad_pack_to_github(
    repo_url: &str,
    github_pat: Option<&str>,
    manifest: &SquadPackManifest,
    install: &GameInstall,
    ledger: Option<&DeploymentLedger>,
    request: &PublishSquadPackRequest,
) -> Result<PublishSquadPackReport, PublishError> {
    let transport = Arc::new(
        ReqwestTransport::new().map_err(|err| PublishError::Network(err.to_string()))?,
    );
    publish_squad_pack_to_github_with_transport(
        repo_url, github_pat, manifest, install, ledger, request, transport,
    )
    .await
}
