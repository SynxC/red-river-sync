use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use red_river_sync_lib::deploy::ConfigPolicy;
use red_river_sync_lib::github::{
    normalize_github_raw_base_url, FetchError, GitHubFetcher, HttpResponse, HttpTransport,
};
use red_river_sync_lib::manifest::{ManifestError, SyncedConfig};
use sha2::{Digest, Sha256};

const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn valid_manifest_json(config_sha256: &str) -> String {
    format!(
        r#"{{
            "schema_version": 1,
            "pack_name": "Squad Alpha",
            "pack_version": "1.0.0",
            "tested_steam_build_id": "16543210",
            "ue4ss": {{
                "version": "3.0.1",
                "source": {{ "type": "direct", "url": "https://example.com/ue4ss.zip" }},
                "sha256": "{HASH_A}"
            }},
            "irr_mod_merger": {{
                "required": false,
                "nexus_mod_id": 160,
                "nexus_file_id": 999,
                "version": "1.0.0"
            }},
            "mods": [
                {{
                    "id": "tactical-ai",
                    "name": "Tactical AI",
                    "author": "Author",
                    "version": "1.0.0",
                    "enabled": true,
                    "load_order": 1,
                    "requires_merge": false,
                    "source": {{
                        "type": "nexus",
                        "game_domain": "incursionredriver",
                        "mod_id": 42,
                        "file_id": 101
                    }},
                    "sha256": "{HASH_B}",
                    "install_rules": [
                        {{ "from": ".", "to": "paks_mods" }}
                    ],
                    "configs": [
                        {{
                            "repo_path": "configs/tactical.ini",
                            "target_rel_path": "Binaries/Win64/ue4ss/Mods/TacticalAI/config.ini",
                            "policy": "always_sync",
                            "sha256": "{config_sha256}"
                        }}
                    ]
                }}
            ]
        }}"#
    )
}

#[derive(Clone)]
struct MockRoute {
    status: u16,
    body: Vec<u8>,
    required_token: Option<String>,
}

struct MockTransport {
    routes: HashMap<String, MockRoute>,
    recorded: Arc<Mutex<Vec<(String, Option<String>)>>>,
    network_error: Option<String>,
}

impl MockTransport {
    fn new(routes: HashMap<String, MockRoute>) -> (Arc<Self>, Arc<Mutex<Vec<(String, Option<String>)>>>) {
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let transport = Arc::new(Self {
            routes,
            recorded: Arc::clone(&recorded),
            network_error: None,
        });
        (transport, recorded)
    }

    fn failing(message: &str) -> Arc<Self> {
        Arc::new(Self {
            routes: HashMap::new(),
            recorded: Arc::new(Mutex::new(Vec::new())),
            network_error: Some(message.to_string()),
        })
    }
}

impl HttpTransport for MockTransport {
    fn get<'a>(
        &'a self,
        url: &'a str,
        bearer_token: Option<&'a str>,
    ) -> Pin<Box<dyn Future<Output = Result<HttpResponse, FetchError>> + Send + 'a>> {
        Box::pin(async move {
            self.recorded
                .lock()
                .unwrap()
                .push((url.to_string(), bearer_token.map(str::to_string)));

            if let Some(ref err) = self.network_error {
                return Err(FetchError::Network(err.clone()));
            }

            let Some(route) = self.routes.get(url) else {
                return Ok(HttpResponse {
                    status: 404,
                    body: b"Not Found".to_vec(),
                });
            };

            if let Some(ref required) = route.required_token {
                if bearer_token != Some(required.as_str()) {
                    return Ok(HttpResponse {
                        status: 401,
                        body: b"Unauthorized".to_vec(),
                    });
                }
            }

            Ok(HttpResponse {
                status: route.status,
                body: route.body.clone(),
            })
        })
    }
}

#[test]
fn normalizes_github_and_raw_urls() {
    let cases = [
        (
            "https://github.com/squad/pack",
            "https://raw.githubusercontent.com/squad/pack/main",
        ),
        (
            "https://github.com/squad/pack/",
            "https://raw.githubusercontent.com/squad/pack/main",
        ),
        (
            "https://github.com/squad/pack/tree/v2",
            "https://raw.githubusercontent.com/squad/pack/v2",
        ),
        (
            "https://github.com/squad/pack/blob/release/manifest.json",
            "https://raw.githubusercontent.com/squad/pack/release",
        ),
        (
            "https://raw.githubusercontent.com/squad/pack/main/manifest.json",
            "https://raw.githubusercontent.com/squad/pack/main",
        ),
        (
            "https://raw.githubusercontent.com/squad/pack/main/",
            "https://raw.githubusercontent.com/squad/pack/main",
        ),
    ];

    for (input, expected) in cases {
        assert_eq!(normalize_github_raw_base_url(input).unwrap(), expected);
    }

    assert!(matches!(
        normalize_github_raw_base_url("ftp://example.com/repo"),
        Err(FetchError::InvalidUrl(_))
    ));
}

#[tokio::test]
async fn fetches_public_manifest_and_synced_config_with_hash_verification() {
    let base = "https://raw.githubusercontent.com/squad/pack/main";
    let config_bytes = b"[AI]\nDifficulty=Hard\n".to_vec();
    let config_hash = sha256_hex(&config_bytes);
    let manifest_body = valid_manifest_json(&config_hash).into_bytes();

    let mut routes = HashMap::new();
    routes.insert(
        format!("{base}/manifest.json"),
        MockRoute {
            status: 200,
            body: manifest_body,
            required_token: None,
        },
    );
    routes.insert(
        format!("{base}/configs/tactical.ini"),
        MockRoute {
            status: 200,
            body: config_bytes.clone(),
            required_token: None,
        },
    );

    let (transport, recorded) = MockTransport::new(routes);
    let fetcher =
        GitHubFetcher::with_transport("https://github.com/squad/pack", None, transport).unwrap();

    let manifest = fetcher.fetch_manifest().await.unwrap();
    assert_eq!(manifest.pack_name, "Squad Alpha");

    let fetched_cfg = fetcher
        .fetch_synced_config(&manifest.mods[0].configs[0])
        .await
        .unwrap();
    assert_eq!(fetched_cfg, config_bytes);

    let reqs = recorded.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0], (format!("{base}/manifest.json"), None));
    assert_eq!(reqs[1], (format!("{base}/configs/tactical.ini"), None));
}

#[tokio::test]
async fn sends_bearer_pat_for_private_repo_and_handles_unauthorized() {
    let base = "https://raw.githubusercontent.com/squad/private-pack/main";
    let config_bytes = b"secret=1".to_vec();
    let config_hash = sha256_hex(&config_bytes);
    let manifest_body = valid_manifest_json(&config_hash).into_bytes();

    let mut routes = HashMap::new();
    routes.insert(
        format!("{base}/manifest.json"),
        MockRoute {
            status: 200,
            body: manifest_body,
            required_token: Some("ghp_test_secret".to_string()),
        },
    );

    let (transport, _recorded) = MockTransport::new(routes);

    let unauth_fetcher = GitHubFetcher::with_transport(base, None, transport.clone()).unwrap();
    let err = unauth_fetcher.fetch_manifest().await.unwrap_err();
    assert!(matches!(err, FetchError::Unauthorized { status: 401, .. }));

    let auth_fetcher =
        GitHubFetcher::with_transport(base, Some("  ghp_test_secret  ".to_string()), transport)
            .unwrap();
    let manifest = auth_fetcher.fetch_manifest().await.unwrap();
    assert_eq!(manifest.pack_version, "1.0.0");
}

#[tokio::test]
async fn reports_http_network_parse_hash_and_path_errors_cleanly() {
    let base = "https://raw.githubusercontent.com/squad/pack/main";
    let mut routes = HashMap::new();
    routes.insert(
        format!("{base}/manifest.json"),
        MockRoute {
            status: 200,
            body: br#"{"schema_version": 99}"#.to_vec(),
            required_token: None,
        },
    );
    routes.insert(
        format!("{base}/configs/tampered.ini"),
        MockRoute {
            status: 200,
            body: b"tampered-content".to_vec(),
            required_token: None,
        },
    );
    routes.insert(
        format!("{base}/configs/server-error.ini"),
        MockRoute {
            status: 500,
            body: b"boom".to_vec(),
            required_token: None,
        },
    );

    let (transport, recorded) = MockTransport::new(routes);
    let fetcher = GitHubFetcher::with_transport(base, None, transport).unwrap();

    // Invalid manifest schema/fields fails with FetchError::Manifest
    let manifest_err = fetcher.fetch_manifest().await.unwrap_err();
    assert!(matches!(
        manifest_err,
        FetchError::Manifest(ManifestError::Parse(_))
    ));

    // Missing config returns FetchError::NotFound
    let missing_cfg = SyncedConfig {
        repo_path: "configs/missing.ini".to_string(),
        target_rel_path: "Binaries/Win64/ue4ss/Mods/X/config.ini".to_string(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: HASH_A.to_string(),
    };
    assert!(matches!(
        fetcher.fetch_synced_config(&missing_cfg).await.unwrap_err(),
        FetchError::NotFound { .. }
    ));

    // 500 returns FetchError::HttpStatus
    assert!(matches!(
        fetcher
            .fetch_raw_file("configs/server-error.ini")
            .await
            .unwrap_err(),
        FetchError::HttpStatus { status: 500, .. }
    ));

    // Tampered config returns FetchError::HashMismatch
    let tampered_cfg = SyncedConfig {
        repo_path: "configs/tampered.ini".to_string(),
        target_rel_path: "Binaries/Win64/ue4ss/Mods/X/config.ini".to_string(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: HASH_A.to_string(),
    };
    assert!(matches!(
        fetcher.fetch_synced_config(&tampered_cfg).await.unwrap_err(),
        FetchError::HashMismatch { .. }
    ));

    // Unsafe repo_path is rejected before making any HTTP call
    let req_count_before = recorded.lock().unwrap().len();
    let unsafe_cfg = SyncedConfig {
        repo_path: "../etc/passwd".to_string(),
        target_rel_path: "Binaries/Win64/ue4ss/Mods/X/config.ini".to_string(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: HASH_A.to_string(),
    };
    assert!(matches!(
        fetcher.fetch_synced_config(&unsafe_cfg).await.unwrap_err(),
        FetchError::UnsafeRepoPath(_)
    ));
    assert_eq!(recorded.lock().unwrap().len(), req_count_before);

    // Transport/network errors propagate cleanly
    let failing_fetcher =
        GitHubFetcher::with_transport(base, None, MockTransport::failing("connection reset"))
            .unwrap();
    assert!(matches!(
        failing_fetcher.fetch_manifest().await.unwrap_err(),
        FetchError::Network(msg) if msg.contains("connection reset")
    ));
}
