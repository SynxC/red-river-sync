use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use red_river_sync_lib::nexus::{
    nexus_file_page_url, NexusClient, NexusError, NexusHttpResponse, NexusTransport,
    NxmDownloadAuth,
};
use red_river_sync_lib::nxm::NxmLink;

#[derive(Default)]
struct MockNexusTransport {
    requests: Mutex<Vec<(String, String)>>,
    responses: Mutex<BTreeMap<String, Result<NexusHttpResponse, String>>>,
}

impl MockNexusTransport {
    fn stub(&self, url: impl Into<String>, response: NexusHttpResponse) {
        self.responses
            .lock()
            .unwrap()
            .insert(url.into(), Ok(response));
    }

    fn recorded_requests(&self) -> Vec<(String, String)> {
        self.requests.lock().unwrap().clone()
    }
}

impl NexusTransport for MockNexusTransport {
    fn get<'a>(
        &'a self,
        url: &'a str,
        api_key: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<NexusHttpResponse, NexusError>> + Send + 'a>> {
        let url = url.to_string();
        let api_key = api_key.to_string();
        Box::pin(async move {
            self.requests
                .lock()
                .unwrap()
                .push((url.clone(), api_key));

            match self.responses.lock().unwrap().get(&url).cloned() {
                Some(Ok(resp)) => Ok(resp),
                Some(Err(msg)) => Err(NexusError::Network(msg)),
                None => Ok(NexusHttpResponse {
                    status: 404,
                    headers: BTreeMap::new(),
                    body: br#"{"message":"Not Found"}"#.to_vec(),
                }),
            }
        })
    }
}

fn sample_rl_headers() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("X-RL-Daily-Limit".into(), "20000".into()),
        ("x-rl-daily-remaining".into(), "19942".into()),
        ("x-rl-daily-reset".into(), "2026-12-04T00:00:00+00:00".into()),
        ("x-rl-hourly-limit".into(), "500".into()),
        ("x-rl-hourly-remaining".into(), "488".into()),
        ("X-RL-Hourly-Reset".into(), "2026-12-03T12:00:00+00:00".into()),
    ])
}

#[tokio::test]
async fn validates_personal_api_key_and_tracks_rate_limit_headers() {
    let transport = Arc::new(MockNexusTransport::default());
    transport.stub(
        "https://api.nexusmods.com/v1/users/validate.json",
        NexusHttpResponse {
            status: 200,
            headers: sample_rl_headers(),
            body: br#"{
                "user_id": 424242,
                "key": "secret-key-123",
                "name": "SquadCurator",
                "is_premium": false,
                "is_premium?": false,
                "is_supporter": true,
                "is_supporter?": true,
                "email": "curator@example.com",
                "profile_url": "https://www.nexusmods.com/users/424242"
            }"#
            .to_vec(),
        },
    );

    let client = NexusClient::with_transport("  secret-key-123  ", transport.clone()).unwrap();
    let user = client.validate_key().await.expect("validate_key should succeed");

    assert_eq!(user.user_id, 424242);
    assert_eq!(user.name, "SquadCurator");
    assert!(!user.is_premium);
    assert!(user.is_supporter);
    assert_eq!(user.email.as_deref(), Some("curator@example.com"));
    assert_eq!(user.rate_limits.daily_limit, Some(20000));
    assert_eq!(user.rate_limits.daily_remaining, Some(19942));
    assert_eq!(
        user.rate_limits.daily_reset.as_deref(),
        Some("2026-12-04T00:00:00+00:00")
    );
    assert_eq!(user.rate_limits.hourly_limit, Some(500));
    assert_eq!(user.rate_limits.hourly_remaining, Some(488));
    assert_eq!(
        user.rate_limits.hourly_reset.as_deref(),
        Some("2026-12-03T12:00:00+00:00")
    );
    assert_eq!(client.last_rate_limits(), Some(user.rate_limits.clone()));

    let reqs = transport.recorded_requests();
    assert_eq!(
        reqs,
        vec![(
            "https://api.nexusmods.com/v1/users/validate.json".to_string(),
            "secret-key-123".to_string()
        )]
    );
}

#[tokio::test]
async fn fetches_download_links_with_nxm_key_and_without_for_premium() {
    let transport = Arc::new(MockNexusTransport::default());
    let free_url = "https://api.nexusmods.com/v1/games/incursionredriver/mods/160/files/412/download_link.json?key=abc%2B123&expires=1735689600";
    let premium_url = "https://api.nexusmods.com/v1/games/incursionredriver/mods/160/files/412/download_link.json";

    let body = br#"[
        {
            "name": "Nexus CDN",
            "short_name": "Nexus CDN",
            "URI": "https://cf-files.nexusmods.com/cdn/1234/mod.zip?md5=xyz"
        }
    ]"#
    .to_vec();

    transport.stub(
        free_url,
        NexusHttpResponse {
            status: 200,
            headers: sample_rl_headers(),
            body: body.clone(),
        },
    );
    transport.stub(
        premium_url,
        NexusHttpResponse {
            status: 200,
            headers: sample_rl_headers(),
            body,
        },
    );

    let client = NexusClient::with_transport("my-key", transport.clone()).unwrap();

    let nxm = NxmLink {
        game_domain: "incursionredriver".into(),
        mod_id: 160,
        file_id: 412,
        key: "abc+123".into(),
        expires: 1735689600,
        user_id: 99,
    };
    let free_resp = client.get_download_links_for_nxm(&nxm).await.unwrap();
    assert_eq!(free_resp.links.len(), 1);
    assert_eq!(
        free_resp.links[0].uri,
        "https://cf-files.nexusmods.com/cdn/1234/mod.zip?md5=xyz"
    );
    assert_eq!(free_resp.rate_limits.hourly_remaining, Some(488));

    let premium_resp = client
        .get_download_links("incursionredriver", 160, 412, None)
        .await
        .unwrap();
    assert_eq!(premium_resp.links.len(), 1);

    assert_eq!(
        nexus_file_page_url("incursionredriver", 160, 412),
        "https://www.nexusmods.com/incursionredriver/mods/160?tab=files&file_id=412"
    );
}

#[tokio::test]
async fn maps_nexus_http_error_statuses_and_rejects_empty_api_key() {
    let transport = Arc::new(MockNexusTransport::default());
    assert!(matches!(
        NexusClient::with_transport("   ", transport.clone()),
        Err(NexusError::MissingApiKey)
    ));

    let base_dl = "https://api.nexusmods.com/v1/games/incursionredriver/mods/160/files/412/download_link.json";
    transport.stub(
        format!("{base_dl}?key=bad&expires=1735689600"),
        NexusHttpResponse {
            status: 400,
            headers: BTreeMap::new(),
            body: br#"{"message":"Provided key is invalid"}"#.to_vec(),
        },
    );
    transport.stub(
        "https://api.nexusmods.com/v1/users/validate.json",
        NexusHttpResponse {
            status: 401,
            headers: BTreeMap::new(),
            body: br#"{"message":"Please provide a valid API key"}"#.to_vec(),
        },
    );
    transport.stub(
        base_dl,
        NexusHttpResponse {
            status: 403,
            headers: BTreeMap::new(),
            body: br#"{"message":"You don't have permission to get download links from the API without visiting nexusmods.com"}"#.to_vec(),
        },
    );
    transport.stub(
        format!("{base_dl}?key=old&expires=1700000000"),
        NexusHttpResponse {
            status: 410,
            headers: BTreeMap::new(),
            body: br#"{"message":"Provided key has expired"}"#.to_vec(),
        },
    );
    transport.stub(
        format!("{base_dl}?key=rl&expires=1735689600"),
        NexusHttpResponse {
            status: 429,
            headers: BTreeMap::from([
                ("x-rl-hourly-limit".into(), "500".into()),
                ("x-rl-hourly-remaining".into(), "0".into()),
                ("x-rl-hourly-reset".into(), "2026-12-03T13:00:00+00:00".into()),
            ]),
            body: br#"{"message":"You have exceeded the hourly rate limit"}"#.to_vec(),
        },
    );

    let client = NexusClient::with_transport("my-key", transport).unwrap();

    let err_400 = client
        .get_download_links(
            "incursionredriver",
            160,
            412,
            Some(NxmDownloadAuth {
                key: "bad",
                expires: 1735689600,
            }),
        )
        .await
        .unwrap_err();
    assert!(matches!(err_400, NexusError::BadRequest { .. }));

    let err_401 = client.validate_key().await.unwrap_err();
    assert!(matches!(err_401, NexusError::Unauthorized { .. }));

    let err_403 = client
        .get_download_links("incursionredriver", 160, 412, None)
        .await
        .unwrap_err();
    assert!(matches!(err_403, NexusError::Forbidden { .. }));

    let err_410 = client
        .get_download_links(
            "incursionredriver",
            160,
            412,
            Some(NxmDownloadAuth {
                key: "old",
                expires: 1700000000,
            }),
        )
        .await
        .unwrap_err();
    assert!(matches!(err_410, NexusError::LinkExpired { .. }));

    let err_429 = client
        .get_download_links(
            "incursionredriver",
            160,
            412,
            Some(NxmDownloadAuth {
                key: "rl",
                expires: 1735689600,
            }),
        )
        .await
        .unwrap_err();
    match err_429 {
        NexusError::RateLimited { rate_limits, .. } => {
            assert_eq!(rate_limits.hourly_remaining, Some(0));
            assert_eq!(
                rate_limits.hourly_reset.as_deref(),
                Some("2026-12-03T13:00:00+00:00")
            );
        }
        other => panic!("expected RateLimited, got {other:?}"),
    }
}

#[tokio::test]
async fn fetches_mod_files_metadata_and_tracks_rate_limits() {
    let transport = Arc::new(MockNexusTransport::default());
    let files_url = "https://api.nexusmods.com/v1/games/incursionredriver/mods/142/files.json";

    transport.stub(
        files_url,
        NexusHttpResponse {
            status: 200,
            headers: sample_rl_headers(),
            body: br#"{
                "files": [
                    {
                        "file_id": 500,
                        "name": "Better AI v1.0.0",
                        "version": "1.0.0",
                        "category_name": "OLD_VERSION",
                        "uploaded_timestamp": 1730000000
                    },
                    {
                        "file_id": 612,
                        "name": "Better AI v1.2.0",
                        "version": "1.2.0",
                        "category_name": "MAIN",
                        "uploaded_timestamp": 1735689600
                    },
                    {
                        "file_id": 613,
                        "name": "Optional Harder Preset",
                        "version": null,
                        "category_name": null,
                        "uploaded_timestamp": 1735690000
                    }
                ]
            }"#
            .to_vec(),
        },
    );

    let client = NexusClient::with_transport("curator-key", transport.clone()).unwrap();
    let resp = client
        .get_mod_files("incursionredriver", 142)
        .await
        .expect("get_mod_files should succeed");

    assert_eq!(resp.files.len(), 3);
    assert_eq!(resp.files[1].file_id, 612);
    assert_eq!(resp.files[1].version, "1.2.0");
    assert_eq!(resp.files[1].name, "Better AI v1.2.0");
    assert_eq!(resp.files[1].category_name.as_deref(), Some("MAIN"));
    assert_eq!(resp.files[1].uploaded_timestamp, 1735689600);
    assert_eq!(resp.files[2].version, "");
    assert_eq!(resp.files[2].category_name, None);

    assert_eq!(resp.rate_limits.hourly_remaining, Some(488));
    assert_eq!(resp.rate_limits.daily_remaining, Some(19942));
    assert_eq!(client.last_rate_limits(), Some(resp.rate_limits.clone()));

    let invalid = client.get_mod_files("incursionredriver", 0).await;
    assert!(matches!(invalid, Err(NexusError::InvalidRequest(_))));
}
