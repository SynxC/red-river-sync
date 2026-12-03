use std::fmt::Write as _;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{AUTHORIZATION, USER_AGENT};
use reqwest::Client;
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::ledger::normalize_rel_path;
use crate::manifest::{validate_safe_rel_path, ManifestError, SquadPackManifest, SyncedConfig};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_USER_AGENT: &str = "red-river-sync/0.1";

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

pub trait HttpTransport: Send + Sync {
    fn get<'a>(
        &'a self,
        url: &'a str,
        bearer_token: Option<&'a str>,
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
            let mut req = self.client.get(url).header(USER_AGENT, DEFAULT_USER_AGENT);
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
