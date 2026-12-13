use std::collections::VecDeque;
use std::fs;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use red_river_sync_lib::curator::{
    export_squad_pack_with_ledger, CuratorError, ExportSquadPackRequest,
};
use red_river_sync_lib::deploy::ConfigPolicy;
use red_river_sync_lib::github::{
    encode_base64, parse_github_repo_target, publish_squad_pack_to_github_with_transport,
    FetchError, GitHubApiTransport, GitHubRepoTarget, HttpMethod, HttpResponse, PublishError,
    PublishSquadPackRequest,
};
use red_river_sync_lib::ledger::{DeployedFile, DeploymentLedger};
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    SyncedConfig, Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use red_river_sync_lib::platform::macos::create_mock_game_dir;
use red_river_sync_lib::staging::sha256_file;
use serde_json::{json, Value};
use tempfile::tempdir;

#[test]
fn parses_supported_github_repo_and_raw_urls_and_rejects_invalid() {
    let valid_cases = [
        (
            "https://github.com/squad/pack",
            GitHubRepoTarget {
                owner: "squad".into(),
                repo: "pack".into(),
                branch: None,
            },
        ),
        (
            "https://github.com/squad/pack/",
            GitHubRepoTarget {
                owner: "squad".into(),
                repo: "pack".into(),
                branch: None,
            },
        ),
        (
            "https://github.com/squad/pack.git",
            GitHubRepoTarget {
                owner: "squad".into(),
                repo: "pack".into(),
                branch: None,
            },
        ),
        (
            "https://github.com/squad/pack/tree/v2",
            GitHubRepoTarget {
                owner: "squad".into(),
                repo: "pack".into(),
                branch: Some("v2".into()),
            },
        ),
        (
            "https://github.com/squad/pack/blob/release/manifest.json",
            GitHubRepoTarget {
                owner: "squad".into(),
                repo: "pack".into(),
                branch: Some("release".into()),
            },
        ),
        (
            "https://raw.githubusercontent.com/squad/pack/main/manifest.json",
            GitHubRepoTarget {
                owner: "squad".into(),
                repo: "pack".into(),
                branch: Some("main".into()),
            },
        ),
        (
            "https://raw.githubusercontent.com/squad/pack/main/",
            GitHubRepoTarget {
                owner: "squad".into(),
                repo: "pack".into(),
                branch: Some("main".into()),
            },
        ),
        (
            "https://raw.githubusercontent.com/squad/pack/refs/heads/develop/manifest.json",
            GitHubRepoTarget {
                owner: "squad".into(),
                repo: "pack".into(),
                branch: Some("develop".into()),
            },
        ),
        (
            "  https://github.com/squad/pack?tab=readme-ov-file#readme  ",
            GitHubRepoTarget {
                owner: "squad".into(),
                repo: "pack".into(),
                branch: None,
            },
        ),
    ];

    for (input, expected) in valid_cases {
        assert_eq!(
            parse_github_repo_target(input).unwrap(),
            expected,
            "failed for input: {input}"
        );
    }

    let invalid_cases = [
        "",
        "sandbox://demo-pack",
        "ftp://github.com/squad/pack",
        "https://example.com/squad/pack",
        "https://github.com/only-owner",
        "https://github.com/squad/.git",
        "https://github.com/squad/pack/tree/",
        "https://github.com/squad/pack/blob/",
        "https://github.com/squad/pack/issues/1",
        "https://raw.githubusercontent.com/squad/pack",
        "https://raw.githubusercontent.com/squad/pack/refs/heads/",
        "https://github.com/../pack",
    ];

    for input in invalid_cases {
        assert!(
            matches!(parse_github_repo_target(input), Err(FetchError::InvalidUrl(_))),
            "expected InvalidUrl for input: {input}"
        );
    }
}

#[test]
fn encode_base64_matches_rfc4648_vectors_and_binary_bytes() {
    let vectors: &[(&[u8], &str)] = &[
        (b"", ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
        (b"foob", "Zm9vYg=="),
        (b"fooba", "Zm9vYmE="),
        (b"foobar", "Zm9vYmFy"),
        (&[0x00, 0x10, 0x83, 0x10, 0x51, 0x87, 0x20, 0x92, 0x8b], "ABCDEFGHIJKL"),
        (&[0x00, 0xff, 0x80, 0x7f], "AP+Afw=="),
    ];

    for (input, expected) in vectors {
        assert_eq!(encode_base64(input), *expected);
    }
}

#[derive(Debug, Clone)]
struct RecordedApiCall {
    method: HttpMethod,
    url: String,
    token: String,
    body: Option<Value>,
}

struct MockGitHubApiTransport {
    responses: Mutex<VecDeque<Result<HttpResponse, FetchError>>>,
    calls: Mutex<Vec<RecordedApiCall>>,
}

impl MockGitHubApiTransport {
    fn new(responses: Vec<Result<HttpResponse, FetchError>>) -> Arc<Self> {
        Arc::new(Self {
            responses: Mutex::new(VecDeque::from(responses)),
            calls: Mutex::new(Vec::new()),
        })
    }

    fn json_ok(value: Value) -> Result<HttpResponse, FetchError> {
        Ok(HttpResponse {
            status: 200,
            body: serde_json::to_vec(&value).unwrap(),
        })
    }

    fn json_status(status: u16, value: Value) -> Result<HttpResponse, FetchError> {
        Ok(HttpResponse {
            status,
            body: serde_json::to_vec(&value).unwrap(),
        })
    }

    fn calls(&self) -> Vec<RecordedApiCall> {
        self.calls.lock().unwrap().clone()
    }
}

impl GitHubApiTransport for MockGitHubApiTransport {
    fn send_json<'a>(
        &'a self,
        method: HttpMethod,
        url: &'a str,
        bearer_token: &'a str,
        body: Option<&'a Value>,
    ) -> Pin<Box<dyn Future<Output = Result<HttpResponse, FetchError>> + Send + 'a>> {
        let recorded = RecordedApiCall {
            method,
            url: url.to_string(),
            token: bearer_token.to_string(),
            body: body.cloned(),
        };
        Box::pin(async move {
            self.calls.lock().unwrap().push(recorded);
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| {
                    Ok(HttpResponse {
                        status: 500,
                        body: br#"{"message":"unexpected extra request"}"#.to_vec(),
                    })
                })
        })
    }
}

fn dummy_sha(ch: char) -> String {
    std::iter::repeat_n(ch, 64).collect()
}

fn sample_manifest(ue4ss_version: &str, mods: Vec<ModEntry>) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Alpha Squad".into(),
        pack_version: "1.0.0".into(),
        tested_steam_build_id: "16543210".into(),
        ue4ss: Ue4ssSpec {
            version: ue4ss_version.into(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".into(),
            },
            sha256: dummy_sha('a'),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: false,
            nexus_mod_id: 160,
            nexus_file_id: 412,
            version: "1.4.0".into(),
        },
        mods,
    }
}

fn sample_mod(
    id: &str,
    name: &str,
    target: InstallTarget,
    ue4ss_requirement: Option<&str>,
) -> ModEntry {
    ModEntry {
        id: id.into(),
        name: name.into(),
        author: "Author".into(),
        version: "1.2.0".into(),
        enabled: true,
        optional: false,
        load_order: 10,
        requires_merge: false,
        source: ModSource::Nexus {
            game_domain: "incursionredriver".into(),
            mod_id: 42,
            file_id: 1001,
        },
        sha256: dummy_sha('b'),
        install_rules: vec![InstallRule {
            from: ".".into(),
            to: target,
            enable_in_mods_txt: None,
        }],
        configs: vec![],
        expected_files: vec![],
        ue4ss_requirement: ue4ss_requirement.map(str::to_string),
    }
}

#[tokio::test]
async fn publishes_atomic_single_commit_resolving_default_branch_and_matching_local_export() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let export_dir = temp.path().join("local-export");

    let cfg_rel = "Binaries/Win64/ue4ss/Mods/BetterAI/config.ini";
    let cfg_path = install.project_dir.join(cfg_rel);
    fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
    let cfg_bytes = b"[AI]\nAccuracy=0.68\r\n";
    fs::write(&cfg_path, cfg_bytes).unwrap();

    let pak_rel = "Content/Paks/~mods/BetterAI_P.pak";
    let pak_path = install.project_dir.join(pak_rel);
    fs::create_dir_all(pak_path.parent().unwrap()).unwrap();
    fs::write(&pak_path, b"pak-bytes").unwrap();
    let pak_sha = sha256_file(&pak_path).unwrap().to_ascii_lowercase();

    let mut ledger = DeploymentLedger::default();
    ledger.record_mod("better-ai", "1.2.0", &dummy_sha('b'));
    ledger.record_file(pak_rel, DeployedFile::new("better-ai", &pak_sha));

    let mut mod_entry = sample_mod(
        "better-ai",
        "Better AI",
        InstallTarget::Ue4ssMods,
        Some(">=3.0.0, <4.0.0"),
    );
    mod_entry.configs.push(SyncedConfig {
        repo_path: "configs/better-ai/config.ini".into(),
        target_rel_path: cfg_rel.into(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: dummy_sha('0'),
    });
    let manifest = sample_manifest("v3.0.1", vec![mod_entry]);

    // Compare against local export to prove exact byte parity.
    let local_report = export_squad_pack_with_ledger(
        &manifest,
        &install,
        Some(&ledger),
        &ExportSquadPackRequest {
            export_dir: export_dir.to_string_lossy().into_owned(),
            pack_version: "1.1.0".into(),
            tested_steam_build_id: "19001234".into(),
        },
    )
    .unwrap();
    let local_manifest_bytes = fs::read(export_dir.join("manifest.json")).unwrap();

    let transport = MockGitHubApiTransport::new(vec![
        // 1. GET /repos/squad/pack -> default_branch
        MockGitHubApiTransport::json_ok(json!({ "default_branch": "main" })),
        // 2. GET /repos/squad/pack/git/ref/heads/main -> head_sha
        MockGitHubApiTransport::json_ok(json!({ "object": { "sha": "head_sha_111" } })),
        // 3. GET /repos/squad/pack/git/commits/head_sha_111 -> base_tree
        MockGitHubApiTransport::json_ok(json!({ "tree": { "sha": "base_tree_222" } })),
        // 4. POST /git/blobs (manifest.json)
        MockGitHubApiTransport::json_status(201, json!({ "sha": "blob_manifest_333" })),
        // 5. POST /git/blobs (configs/better-ai/config.ini)
        MockGitHubApiTransport::json_status(201, json!({ "sha": "blob_cfg_444" })),
        // 6. POST /git/trees
        MockGitHubApiTransport::json_status(201, json!({ "sha": "new_tree_555" })),
        // 7. POST /git/commits
        MockGitHubApiTransport::json_status(201, json!({ "sha": "new_commit_666" })),
        // 8. PATCH /git/refs/heads/main
        MockGitHubApiTransport::json_ok(json!({ "object": { "sha": "new_commit_666" } })),
    ]);

    let report = publish_squad_pack_to_github_with_transport(
        "https://github.com/squad/pack",
        Some("  github_pat_secret  "),
        &manifest,
        &install,
        Some(&ledger),
        &PublishSquadPackRequest {
            pack_version: "1.1.0".into(),
            tested_steam_build_id: "19001234".into(),
            commit_message: Some("Update Better AI tuned accuracy".into()),
        },
        transport.clone(),
    )
    .await
    .expect("publish should succeed");

    assert_eq!(report.owner, "squad");
    assert_eq!(report.repo, "pack");
    assert_eq!(report.branch, "main");
    assert_eq!(report.commit_sha, "new_commit_666");
    assert_eq!(
        report.commit_url,
        "https://github.com/squad/pack/commit/new_commit_666"
    );
    assert_eq!(report.pack_version, "1.1.0");
    assert_eq!(report.tested_steam_build_id, "19001234");
    assert_eq!(report.exported_configs, local_report.exported_configs);
    assert_eq!(report.fingerprinted_mods, 1);
    assert!(!report.ue4ss_compatibility.has_incompatible);

    let calls = transport.calls();
    assert_eq!(calls.len(), 8);
    assert!(calls.iter().all(|c| c.token == "github_pat_secret"));

    assert_eq!(calls[0].method, HttpMethod::Get);
    assert_eq!(calls[0].url, "https://api.github.com/repos/squad/pack");

    assert_eq!(calls[1].method, HttpMethod::Get);
    assert_eq!(
        calls[1].url,
        "https://api.github.com/repos/squad/pack/git/ref/heads/main"
    );

    assert_eq!(calls[2].method, HttpMethod::Get);
    assert_eq!(
        calls[2].url,
        "https://api.github.com/repos/squad/pack/git/commits/head_sha_111"
    );

    // Blob 1: manifest.json matches local export byte-for-byte
    assert_eq!(calls[3].method, HttpMethod::Post);
    assert_eq!(
        calls[3].url,
        "https://api.github.com/repos/squad/pack/git/blobs"
    );
    assert_eq!(
        calls[3].body.as_ref().unwrap(),
        &json!({
            "content": encode_base64(&local_manifest_bytes),
            "encoding": "base64"
        })
    );

    // Blob 2: Synced Config bytes
    assert_eq!(calls[4].method, HttpMethod::Post);
    assert_eq!(
        calls[4].url,
        "https://api.github.com/repos/squad/pack/git/blobs"
    );
    assert_eq!(
        calls[4].body.as_ref().unwrap(),
        &json!({
            "content": encode_base64(cfg_bytes),
            "encoding": "base64"
        })
    );

    // Tree creation with base_tree + both blobs
    assert_eq!(calls[5].method, HttpMethod::Post);
    assert_eq!(
        calls[5].url,
        "https://api.github.com/repos/squad/pack/git/trees"
    );
    assert_eq!(
        calls[5].body.as_ref().unwrap(),
        &json!({
            "base_tree": "base_tree_222",
            "tree": [
                {
                    "path": "manifest.json",
                    "mode": "100644",
                    "type": "blob",
                    "sha": "blob_manifest_333"
                },
                {
                    "path": "configs/better-ai/config.ini",
                    "mode": "100644",
                    "type": "blob",
                    "sha": "blob_cfg_444"
                }
            ]
        })
    );

    // Single atomic commit
    assert_eq!(calls[6].method, HttpMethod::Post);
    assert_eq!(
        calls[6].url,
        "https://api.github.com/repos/squad/pack/git/commits"
    );
    assert_eq!(
        calls[6].body.as_ref().unwrap(),
        &json!({
            "message": "Update Better AI tuned accuracy",
            "tree": "new_tree_555",
            "parents": ["head_sha_111"]
        })
    );

    // Fast-forward ref patch with force: false
    assert_eq!(calls[7].method, HttpMethod::Patch);
    assert_eq!(
        calls[7].url,
        "https://api.github.com/repos/squad/pack/git/refs/heads/main"
    );
    assert_eq!(
        calls[7].body.as_ref().unwrap(),
        &json!({
            "sha": "new_commit_666",
            "force": false
        })
    );
}

#[tokio::test]
async fn skips_default_branch_lookup_when_branch_is_in_url_and_uses_default_commit_message() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let manifest = sample_manifest(
        "v3.0.1",
        vec![sample_mod("pak-only", "Pak Only", InstallTarget::PaksMods, None)],
    );

    let transport = MockGitHubApiTransport::new(vec![
        MockGitHubApiTransport::json_ok(json!({ "object": { "sha": "head_rel" } })),
        MockGitHubApiTransport::json_ok(json!({ "tree": { "sha": "tree_rel" } })),
        MockGitHubApiTransport::json_status(201, json!({ "sha": "blob_manifest" })),
        MockGitHubApiTransport::json_status(201, json!({ "sha": "new_tree" })),
        MockGitHubApiTransport::json_status(201, json!({ "sha": "commit_rel" })),
        MockGitHubApiTransport::json_ok(json!({ "object": { "sha": "commit_rel" } })),
    ]);

    let report = publish_squad_pack_to_github_with_transport(
        "https://raw.githubusercontent.com/squad/pack/release/manifest.json",
        Some("ghp_token"),
        &manifest,
        &install,
        None,
        &PublishSquadPackRequest {
            pack_version: "2.0.0".into(),
            tested_steam_build_id: "20001111".into(),
            commit_message: Some("   ".into()),
        },
        transport.clone(),
    )
    .await
    .unwrap();

    assert_eq!(report.branch, "release");
    assert_eq!(report.commit_sha, "commit_rel");
    let calls = transport.calls();
    assert_eq!(calls.len(), 6);
    assert_eq!(
        calls[0].url,
        "https://api.github.com/repos/squad/pack/git/ref/heads/release"
    );
    assert_eq!(
        calls[4].body.as_ref().unwrap()["message"],
        json!("Publish Squad Pack v2.0.0")
    );
}

#[tokio::test]
async fn reports_non_fast_forward_conflict_on_422_and_409_ref_patch() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let manifest = sample_manifest(
        "3.0.1",
        vec![sample_mod("pak-only", "Pak Only", InstallTarget::PaksMods, None)],
    );

    for conflict_status in [422u16, 409u16] {
        let transport = MockGitHubApiTransport::new(vec![
            MockGitHubApiTransport::json_ok(json!({ "object": { "sha": "head_1" } })),
            MockGitHubApiTransport::json_ok(json!({ "tree": { "sha": "tree_1" } })),
            MockGitHubApiTransport::json_status(201, json!({ "sha": "blob_1" })),
            MockGitHubApiTransport::json_status(201, json!({ "sha": "new_tree_1" })),
            MockGitHubApiTransport::json_status(201, json!({ "sha": "commit_1" })),
            MockGitHubApiTransport::json_status(
                conflict_status,
                json!({ "message": "Update is not a fast forward" }),
            ),
        ]);

        let err = publish_squad_pack_to_github_with_transport(
            "https://github.com/squad/pack/tree/main",
            Some("ghp_token"),
            &manifest,
            &install,
            None,
            &PublishSquadPackRequest {
                pack_version: "1.1.0".into(),
                tested_steam_build_id: "16543210".into(),
                commit_message: None,
            },
            transport,
        )
        .await
        .unwrap_err();

        assert!(
            matches!(err, PublishError::NonFastForwardConflict { ref branch, .. } if branch == "main"),
            "expected NonFastForwardConflict for status {conflict_status}, got: {err:?}"
        );
        let msg = err.to_string().to_lowercase();
        assert!(msg.contains("main"));
        assert!(msg.contains("fast-forward") || msg.contains("moved"));
    }
}

#[tokio::test]
async fn refuses_missing_pat_and_handles_401_and_403_errors() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let manifest = sample_manifest(
        "3.0.1",
        vec![sample_mod("pak-only", "Pak Only", InstallTarget::PaksMods, None)],
    );
    let req = PublishSquadPackRequest {
        pack_version: "1.1.0".into(),
        tested_steam_build_id: "16543210".into(),
        commit_message: None,
    };

    // Missing or blank PAT -> zero network calls.
    for pat in [None, Some(""), Some("   ")] {
        let transport = MockGitHubApiTransport::new(vec![]);
        let err = publish_squad_pack_to_github_with_transport(
            "https://github.com/squad/pack",
            pat,
            &manifest,
            &install,
            None,
            &req,
            transport.clone(),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, PublishError::MissingGitHubPat));
        assert!(transport.calls().is_empty());
    }

    // 401 and 403 -> Unauthorized with Contents: Read & Write hint.
    for status in [401u16, 403u16] {
        let transport = MockGitHubApiTransport::new(vec![MockGitHubApiTransport::json_status(
            status,
            json!({ "message": "Resource not accessible by personal access token" }),
        )]);
        let err = publish_squad_pack_to_github_with_transport(
            "https://github.com/squad/pack",
            Some("ghp_bad"),
            &manifest,
            &install,
            None,
            &req,
            transport,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, PublishError::Unauthorized { status: s, .. } if s == status));
        assert!(err.to_string().contains("Contents: Read & Write"));
    }
}

#[tokio::test]
async fn refuses_publish_on_u3_ue4ss_incompatibility_and_shared_validation_errors_before_network() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    let req = PublishSquadPackRequest {
        pack_version: "1.1.0".into(),
        tested_steam_build_id: "16543210".into(),
        commit_message: None,
    };

    // 1. U3 UE4SS incompatibility refuses before any GitHub API calls.
    let incompatible_manifest = sample_manifest(
        "v2.5.2",
        vec![sample_mod(
            "swap-reload",
            "Swap Reload",
            InstallTarget::Ue4ssMods,
            Some(">=3.0.0, <4.0.0"),
        )],
    );
    let transport = MockGitHubApiTransport::new(vec![]);
    let err = publish_squad_pack_to_github_with_transport(
        "https://github.com/squad/pack",
        Some("ghp_valid"),
        &incompatible_manifest,
        &install,
        None,
        &req,
        transport.clone(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, PublishError::Ue4ssIncompatible(ref mods) if mods.len() == 1));
    assert!(transport.calls().is_empty());

    // 2. Shared validation parity: missing local config for enabled mod refuses before network.
    let mut missing_cfg_mod = sample_mod("cfg-mod", "Cfg Mod", InstallTarget::PaksMods, None);
    missing_cfg_mod.configs.push(SyncedConfig {
        repo_path: "configs/missing.ini".into(),
        target_rel_path: "Binaries/Win64/ue4ss/Mods/Missing/config.ini".into(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: dummy_sha('1'),
    });
    let transport2 = MockGitHubApiTransport::new(vec![]);
    let err2 = publish_squad_pack_to_github_with_transport(
        "https://github.com/squad/pack",
        Some("ghp_valid"),
        &sample_manifest("3.0.1", vec![missing_cfg_mod]),
        &install,
        None,
        &req,
        transport2.clone(),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err2,
        PublishError::Curator(CuratorError::MissingLocalConfig { .. })
    ));
    assert!(transport2.calls().is_empty());

    // 3. Shared validation parity: unsafe repo_path refuses before network.
    let mut unsafe_mod = sample_mod("unsafe-mod", "Unsafe Mod", InstallTarget::PaksMods, None);
    unsafe_mod.configs.push(SyncedConfig {
        repo_path: "../escape.ini".into(),
        target_rel_path: "Binaries/Win64/ue4ss/Mods/Safe/config.ini".into(),
        policy: ConfigPolicy::AlwaysSync,
        sha256: dummy_sha('2'),
    });
    let transport3 = MockGitHubApiTransport::new(vec![]);
    let err3 = publish_squad_pack_to_github_with_transport(
        "https://github.com/squad/pack",
        Some("ghp_valid"),
        &sample_manifest("3.0.1", vec![unsafe_mod]),
        &install,
        None,
        &req,
        transport3.clone(),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err3,
        PublishError::Curator(CuratorError::UnsafePath { .. })
    ));
    assert!(transport3.calls().is_empty());

    // 4. Invalid repo URL (e.g., sandbox://demo-pack) refuses before any network calls.
    let transport4 = MockGitHubApiTransport::new(vec![]);
    let err4 = publish_squad_pack_to_github_with_transport(
        "sandbox://demo-pack",
        Some("ghp_valid"),
        &sample_manifest(
            "3.0.1",
            vec![sample_mod("pak-only", "Pak Only", InstallTarget::PaksMods, None)],
        ),
        &install,
        None,
        &req,
        transport4.clone(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err4, PublishError::InvalidRepoUrl(_)));
    assert!(transport4.calls().is_empty());
}

#[tokio::test]
async fn allows_soft_ue4ss_warnings_and_normalizes_v_prefix_in_default_commit_message() {
    let temp = tempdir().unwrap();
    let install = create_mock_game_dir(&temp.path().join("game")).unwrap();
    // Undeclared ue4ss_requirement on a UE4SS mod is a soft warning, not an incompatibility.
    let manifest = sample_manifest(
        "3.0.1",
        vec![sample_mod(
            "undeclared-lua",
            "Undeclared Lua",
            InstallTarget::Ue4ssMods,
            None,
        )],
    );

    let transport = MockGitHubApiTransport::new(vec![
        MockGitHubApiTransport::json_ok(json!({ "object": { "sha": "h1" } })),
        MockGitHubApiTransport::json_ok(json!({ "tree": { "sha": "t1" } })),
        MockGitHubApiTransport::json_status(201, json!({ "sha": "b1" })),
        MockGitHubApiTransport::json_status(201, json!({ "sha": "nt1" })),
        MockGitHubApiTransport::json_status(201, json!({ "sha": "c1" })),
        MockGitHubApiTransport::json_ok(json!({ "object": { "sha": "c1" } })),
    ]);

    let report = publish_squad_pack_to_github_with_transport(
        "https://github.com/squad/pack/tree/main",
        Some("ghp_valid"),
        &manifest,
        &install,
        None,
        &PublishSquadPackRequest {
            pack_version: "v1.4.0".into(),
            tested_steam_build_id: "16543210".into(),
            commit_message: None,
        },
        transport.clone(),
    )
    .await
    .expect("soft UE4SS warnings should not block publish");

    assert!(report.ue4ss_compatibility.has_warnings);
    assert!(!report.ue4ss_compatibility.has_incompatible);
    assert_eq!(
        transport.calls()[4].body.as_ref().unwrap()["message"],
        json!("Publish Squad Pack v1.4.0")
    );
}

