use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::header::USER_AGENT;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tauri::Url;
use thiserror::Error;

use crate::nxm::NxmLink;

const NEXUS_API_BASE_URL: &str = "https://api.nexusmods.com/v1";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_USER_AGENT: &str = "red-river-sync/0.1";

#[derive(Debug, Error)]
pub enum NexusError {
    #[error("Nexus Personal API Key is empty")]
    MissingApiKey,
    #[error("invalid Nexus request parameters: {0}")]
    InvalidRequest(String),
    #[error("bad request (400): {message}")]
    BadRequest { message: String },
    #[error("unauthorized (401): {message}")]
    Unauthorized { message: String },
    #[error("forbidden (403): {message}")]
    Forbidden { message: String },
    #[error("resource not found (404) at {url}")]
    NotFound { url: String },
    #[error("nxm:// download link expired (410): {message}")]
    LinkExpired { message: String },
    #[error("Nexus API rate limit exceeded (429): {message}")]
    RateLimited {
        rate_limits: NexusRateLimits,
        message: String,
    },
    #[error("unexpected Nexus API HTTP status {status}: {message}")]
    HttpStatus { status: u16, message: String },
    #[error("network error: {0}")]
    Network(String),
    #[error("failed to parse Nexus API response: {0}")]
    Parse(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexusRateLimits {
    pub daily_limit: Option<u32>,
    pub daily_remaining: Option<u32>,
    pub daily_reset: Option<String>,
    pub hourly_limit: Option<u32>,
    pub hourly_remaining: Option<u32>,
    pub hourly_reset: Option<String>,
}

impl NexusRateLimits {
    pub fn from_headers(headers: &BTreeMap<String, String>) -> Self {
        let mut limits = Self::default();
        for (name, value) in headers {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                continue;
            }
            match name.to_ascii_lowercase().as_str() {
                "x-rl-daily-limit" => limits.daily_limit = trimmed.parse().ok(),
                "x-rl-daily-remaining" => limits.daily_remaining = trimmed.parse().ok(),
                "x-rl-daily-reset" => limits.daily_reset = Some(trimmed.to_string()),
                "x-rl-hourly-limit" => limits.hourly_limit = trimmed.parse().ok(),
                "x-rl-hourly-remaining" => limits.hourly_remaining = trimmed.parse().ok(),
                "x-rl-hourly-reset" => limits.hourly_reset = Some(trimmed.to_string()),
                _ => {}
            }
        }
        limits
    }

    pub fn is_empty(&self) -> bool {
        self.daily_limit.is_none()
            && self.daily_remaining.is_none()
            && self.daily_reset.is_none()
            && self.hourly_limit.is_none()
            && self.hourly_remaining.is_none()
            && self.hourly_reset.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexusUserValidation {
    pub user_id: u64,
    pub key: String,
    pub name: String,
    pub is_premium: bool,
    pub is_supporter: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_url: Option<String>,
    pub rate_limits: NexusRateLimits,
}

#[derive(Debug, Deserialize)]
struct RawNexusUserValidation {
    user_id: u64,
    key: String,
    name: String,
    #[serde(default)]
    is_premium: Option<bool>,
    #[serde(default, rename = "is_premium?")]
    is_premium_legacy: Option<bool>,
    #[serde(default)]
    is_supporter: Option<bool>,
    #[serde(default, rename = "is_supporter?")]
    is_supporter_legacy: Option<bool>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    profile_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NxmDownloadAuth<'a> {
    pub key: &'a str,
    pub expires: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexusDownloadLink {
    pub name: String,
    pub short_name: String,
    #[serde(alias = "URI")]
    pub uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexusDownloadLinksResponse {
    pub links: Vec<NexusDownloadLink>,
    pub rate_limits: NexusRateLimits,
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexusModFile {
    pub file_id: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub file_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub version: String,
    #[serde(default)]
    pub category_name: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub uploaded_timestamp: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub size_kb: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexusModFilesResponse {
    pub files: Vec<NexusModFile>,
    pub rate_limits: NexusRateLimits,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexusModInfo {
    pub mod_id: u64,
    pub game_domain: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub rate_limits: NexusRateLimits,
}

#[derive(Debug, Deserialize)]
struct RawNexusModInfo {
    #[serde(default)]
    mod_id: Option<u64>,
    #[serde(default)]
    domain_name: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    author: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    version: String,
}

#[derive(Debug, Deserialize)]
struct RawNexusModFilesResponse {
    #[serde(default)]
    files: Vec<NexusModFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NexusHttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

pub trait NexusTransport: Send + Sync {
    fn get<'a>(
        &'a self,
        url: &'a str,
        api_key: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<NexusHttpResponse, NexusError>> + Send + 'a>>;
}

#[derive(Debug, Clone)]
pub struct ReqwestNexusTransport {
    client: Client,
}

impl ReqwestNexusTransport {
    pub fn new() -> Result<Self, NexusError> {
        let client = Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|err| NexusError::Network(err.to_string()))?;
        Ok(Self { client })
    }
}

impl NexusTransport for ReqwestNexusTransport {
    fn get<'a>(
        &'a self,
        url: &'a str,
        api_key: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<NexusHttpResponse, NexusError>> + Send + 'a>> {
        Box::pin(async move {
            let response = self
                .client
                .get(url)
                .header(USER_AGENT, DEFAULT_USER_AGENT)
                .header("apikey", api_key)
                .header("accept", "application/json")
                .send()
                .await
                .map_err(|err| NexusError::Network(err.to_string()))?;

            let status = response.status().as_u16();
            let mut headers = BTreeMap::new();
            for (name, value) in response.headers() {
                if let Ok(val_str) = value.to_str() {
                    headers.insert(name.as_str().to_ascii_lowercase(), val_str.to_string());
                }
            }
            let body = response
                .bytes()
                .await
                .map_err(|err| NexusError::Network(err.to_string()))?
                .to_vec();

            Ok(NexusHttpResponse {
                status,
                headers,
                body,
            })
        })
    }
}

/// Builds the direct Nexus Mods file page URL for a **Mod Entry**.
pub fn nexus_file_page_url(game_domain: &str, mod_id: u64, file_id: u64) -> String {
    format!("https://www.nexusmods.com/{game_domain}/mods/{mod_id}?tab=files&file_id={file_id}")
}

#[derive(Clone)]
pub struct NexusClient {
    transport: Arc<dyn NexusTransport>,
    api_key: String,
    last_rate_limits: Arc<Mutex<Option<NexusRateLimits>>>,
}

impl NexusClient {
    pub fn new(api_key: impl Into<String>) -> Result<Self, NexusError> {
        let transport = Arc::new(ReqwestNexusTransport::new()?);
        Self::with_transport(api_key, transport)
    }

    pub fn with_transport(
        api_key: impl Into<String>,
        transport: Arc<dyn NexusTransport>,
    ) -> Result<Self, NexusError> {
        let cleaned = api_key.into().trim().to_string();
        if cleaned.is_empty() {
            return Err(NexusError::MissingApiKey);
        }

        Ok(Self {
            transport,
            api_key: cleaned,
            last_rate_limits: Arc::new(Mutex::new(None)),
        })
    }

    pub fn last_rate_limits(&self) -> Option<NexusRateLimits> {
        self.last_rate_limits.lock().ok().and_then(|g| g.clone())
    }

    pub async fn validate_key(&self) -> Result<NexusUserValidation, NexusError> {
        let url = format!("{NEXUS_API_BASE_URL}/users/validate.json");
        let (body, rate_limits) = self.get_json_bytes(&url).await?;
        let raw: RawNexusUserValidation = serde_json::from_slice(&body)?;

        Ok(NexusUserValidation {
            user_id: raw.user_id,
            key: raw.key,
            name: raw.name,
            is_premium: raw.is_premium.or(raw.is_premium_legacy).unwrap_or(false),
            is_supporter: raw.is_supporter.or(raw.is_supporter_legacy).unwrap_or(false),
            email: raw.email,
            profile_url: raw.profile_url,
            rate_limits,
        })
    }

    pub async fn get_download_links_for_nxm(
        &self,
        link: &NxmLink,
    ) -> Result<NexusDownloadLinksResponse, NexusError> {
        self.get_download_links(
            &link.game_domain,
            link.mod_id,
            link.file_id,
            Some(NxmDownloadAuth {
                key: &link.key,
                expires: link.expires,
            }),
        )
        .await
    }

    pub async fn get_download_links(
        &self,
        game_domain: &str,
        mod_id: u64,
        file_id: u64,
        auth: Option<NxmDownloadAuth<'_>>,
    ) -> Result<NexusDownloadLinksResponse, NexusError> {
        let domain = game_domain.trim();
        if domain.is_empty() || domain.contains('/') || domain.contains('\\') {
            return Err(NexusError::InvalidRequest(format!(
                "invalid game_domain '{game_domain}'"
            )));
        }
        if mod_id == 0 || file_id == 0 {
            return Err(NexusError::InvalidRequest(
                "mod_id and file_id must be greater than 0".to_string(),
            ));
        }

        let base = format!(
            "{NEXUS_API_BASE_URL}/games/{domain}/mods/{mod_id}/files/{file_id}/download_link.json"
        );
        let mut url =
            Url::parse(&base).map_err(|err| NexusError::InvalidRequest(err.to_string()))?;

        if let Some(nxm_auth) = auth {
            let trimmed_key = nxm_auth.key.trim();
            if trimmed_key.is_empty() || nxm_auth.expires == 0 {
                return Err(NexusError::InvalidRequest(
                    "nxm download auth requires a non-empty key and positive expires timestamp"
                        .to_string(),
                ));
            }
            url.query_pairs_mut()
                .append_pair("key", trimmed_key)
                .append_pair("expires", &nxm_auth.expires.to_string());
        }

        let (body, rate_limits) = self.get_json_bytes(url.as_str()).await?;
        let links: Vec<NexusDownloadLink> = serde_json::from_slice(&body)?;

        Ok(NexusDownloadLinksResponse { links, rate_limits })
    }

    pub async fn get_mod_files(
        &self,
        game_domain: &str,
        mod_id: u64,
    ) -> Result<NexusModFilesResponse, NexusError> {
        let domain = game_domain.trim();
        if domain.is_empty() || domain.contains('/') || domain.contains('\\') {
            return Err(NexusError::InvalidRequest(format!(
                "invalid game_domain '{game_domain}'"
            )));
        }
        if mod_id == 0 {
            return Err(NexusError::InvalidRequest(
                "mod_id must be greater than 0".to_string(),
            ));
        }

        let url = format!("{NEXUS_API_BASE_URL}/games/{domain}/mods/{mod_id}/files.json");
        let (body, rate_limits) = self.get_json_bytes(&url).await?;
        let raw: RawNexusModFilesResponse = serde_json::from_slice(&body)?;

        Ok(NexusModFilesResponse {
            files: raw.files,
            rate_limits,
        })
    }

    pub async fn get_mod_info(
        &self,
        game_domain: &str,
        mod_id: u64,
    ) -> Result<NexusModInfo, NexusError> {
        let domain = game_domain.trim();
        if domain.is_empty() || domain.contains('/') || domain.contains('\\') {
            return Err(NexusError::InvalidRequest(format!(
                "invalid game_domain '{game_domain}'"
            )));
        }
        if mod_id == 0 {
            return Err(NexusError::InvalidRequest(
                "mod_id must be greater than 0".to_string(),
            ));
        }

        let url = format!("{NEXUS_API_BASE_URL}/games/{domain}/mods/{mod_id}.json");
        let (body, rate_limits) = self.get_json_bytes(&url).await?;
        let raw: RawNexusModInfo = serde_json::from_slice(&body)?;

        Ok(NexusModInfo {
            mod_id: raw.mod_id.unwrap_or(mod_id),
            game_domain: raw
                .domain_name
                .filter(|d| !d.trim().is_empty())
                .unwrap_or_else(|| domain.to_string()),
            name: raw.name.trim().to_string(),
            author: raw.author.trim().to_string(),
            version: raw.version.trim().to_string(),
            rate_limits,
        })
    }

    async fn get_json_bytes(&self, url: &str) -> Result<(Vec<u8>, NexusRateLimits), NexusError> {
        let response = self.transport.get(url, &self.api_key).await?;
        let rate_limits = NexusRateLimits::from_headers(&response.headers);
        if !rate_limits.is_empty() {
            if let Ok(mut guard) = self.last_rate_limits.lock() {
                *guard = Some(rate_limits.clone());
            }
        }

        if (200..300).contains(&response.status) {
            return Ok((response.body, rate_limits));
        }

        let message = extract_error_message(&response.body);
        match response.status {
            400 => Err(NexusError::BadRequest { message }),
            401 => Err(NexusError::Unauthorized { message }),
            403 => Err(NexusError::Forbidden { message }),
            404 => Err(NexusError::NotFound {
                url: url.to_string(),
            }),
            410 => Err(NexusError::LinkExpired { message }),
            429 => Err(NexusError::RateLimited {
                rate_limits,
                message,
            }),
            status => Err(NexusError::HttpStatus { status, message }),
        }
    }
}

#[derive(Debug, Deserialize)]
struct NexusApiErrorBody {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

fn extract_error_message(body: &[u8]) -> String {
    if let Ok(parsed) = serde_json::from_slice::<NexusApiErrorBody>(body) {
        if let Some(msg) = parsed.message.or(parsed.error) {
            let trimmed = msg.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }

    let raw = String::from_utf8_lossy(body).trim().to_string();
    if raw.is_empty() {
        "no error details provided".to_string()
    } else {
        raw
    }
}
