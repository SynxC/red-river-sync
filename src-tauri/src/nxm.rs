use std::str::FromStr;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::Url;
use thiserror::Error;

use crate::manifest::ModSource;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NxmLink {
    pub game_domain: String,
    pub mod_id: u64,
    pub file_id: u64,
    pub key: String,
    pub expires: u64,
    pub user_id: u64,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NxmParseError {
    #[error("malformed nxm:// URL: {0}")]
    MalformedUrl(String),
    #[error("expected nxm:// scheme, got '{0}'")]
    InvalidScheme(String),
    #[error("missing game domain in nxm:// URL")]
    MissingGameDomain,
    #[error("invalid nxm:// path '{0}' (expected /mods/<mod_id>/files/<file_id>)")]
    InvalidPath(String),
    #[error("invalid numeric field '{field}': '{value}'")]
    InvalidNumber { field: &'static str, value: String },
    #[error("missing required query parameter '{0}'")]
    MissingQueryParam(&'static str),
}

impl NxmLink {
    pub fn parse(raw: &str) -> Result<Self, NxmParseError> {
        let trimmed = raw.trim();
        let url =
            Url::parse(trimmed).map_err(|err| NxmParseError::MalformedUrl(err.to_string()))?;

        if !url.scheme().eq_ignore_ascii_case("nxm") {
            return Err(NxmParseError::InvalidScheme(url.scheme().to_string()));
        }

        let host = url
            .host_str()
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .ok_or(NxmParseError::MissingGameDomain)?;
        let game_domain = host.to_ascii_lowercase();

        let segments: Vec<&str> = url
            .path_segments()
            .map(|iter| iter.collect())
            .unwrap_or_default();

        if segments.len() != 4 || segments[0] != "mods" || segments[2] != "files" {
            return Err(NxmParseError::InvalidPath(url.path().to_string()));
        }

        let mod_id = parse_positive_u64("mod_id", segments[1])?;
        let file_id = parse_positive_u64("file_id", segments[3])?;

        let mut key: Option<String> = None;
        let mut expires_raw: Option<String> = None;
        let mut user_id_raw: Option<String> = None;

        for (param_key, param_val) in url.query_pairs() {
            let value = param_val.trim();
            if value.is_empty() {
                continue;
            }
            let slot = match param_key.as_ref() {
                "key" => &mut key,
                "expires" => &mut expires_raw,
                "user_id" => &mut user_id_raw,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(value.to_string());
            }
        }

        let key = key.ok_or(NxmParseError::MissingQueryParam("key"))?;
        let expires = parse_positive_u64(
            "expires",
            &expires_raw.ok_or(NxmParseError::MissingQueryParam("expires"))?,
        )?;
        let user_id = parse_positive_u64(
            "user_id",
            &user_id_raw.ok_or(NxmParseError::MissingQueryParam("user_id"))?,
        )?;

        Ok(Self {
            game_domain,
            mod_id,
            file_id,
            key,
            expires,
            user_id,
        })
    }

    pub fn is_expired_at(&self, unix_now: u64) -> bool {
        unix_now >= self.expires
    }

    pub fn matches_source(&self, source: &ModSource) -> bool {
        match source {
            ModSource::Nexus {
                game_domain,
                mod_id,
                file_id,
            } => {
                self.game_domain.eq_ignore_ascii_case(game_domain)
                    && self.mod_id == *mod_id
                    && self.file_id == *file_id
            }
            ModSource::Direct { .. } => false,
        }
    }

    pub fn to_url_string(&self) -> String {
        let mut url = Url::parse(&format!(
            "nxm://{}/mods/{}/files/{}",
            self.game_domain, self.mod_id, self.file_id
        ))
        .expect("NxmLink fields produce a valid nxm:// URL");
        url.query_pairs_mut()
            .append_pair("key", &self.key)
            .append_pair("expires", &self.expires.to_string())
            .append_pair("user_id", &self.user_id.to_string());
        url.into()
    }
}

impl FromStr for NxmLink {
    type Err = NxmParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Extracts and parses all valid `nxm://` URLs from process CLI arguments.
pub fn extract_nxm_links_from_args<S: AsRef<str>>(args: &[S]) -> Vec<NxmLink> {
    args.iter()
        .filter_map(|arg| NxmLink::parse(arg.as_ref()).ok())
        .collect()
}

/// Thread-safe queue of cold-start `nxm://` links captured before the frontend
/// registers its `nxm-link-received` event listener.
#[derive(Debug, Default)]
pub struct PendingNxmLinks {
    links: Mutex<Vec<NxmLink>>,
}

impl PendingNxmLinks {
    pub fn push_unique(&self, link: NxmLink) {
        let mut guard = self.links.lock().expect("pending nxm links lock");
        if !guard.contains(&link) {
            guard.push(link);
        }
    }

    pub fn drain(&self) -> Vec<NxmLink> {
        let mut guard = self.links.lock().expect("pending nxm links lock");
        std::mem::take(&mut *guard)
    }
}

fn parse_positive_u64(field: &'static str, raw: &str) -> Result<u64, NxmParseError> {
    let value: u64 = raw.parse().map_err(|_| NxmParseError::InvalidNumber {
        field,
        value: raw.to_string(),
    })?;
    if value == 0 {
        return Err(NxmParseError::InvalidNumber {
            field,
            value: raw.to_string(),
        });
    }
    Ok(value)
}
