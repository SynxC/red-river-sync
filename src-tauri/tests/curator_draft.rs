use red_river_sync_lib::curator_draft::{CuratorDraft, CuratorDraftError};
use red_river_sync_lib::layout::AppDataLayout;
use red_river_sync_lib::manifest::{
    InstallRule, InstallTarget, IrrModMergerSpec, ModEntry, ModSource, SquadPackManifest,
    Ue4ssSpec, MANIFEST_SCHEMA_VERSION,
};
use tempfile::TempDir;

fn sample_manifest(version: &str) -> SquadPackManifest {
    SquadPackManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        pack_name: "Alpha Squad".to_string(),
        pack_version: version.to_string(),
        tested_steam_build_id: "16500000".to_string(),
        ue4ss: Ue4ssSpec {
            version: "3.0.1".to_string(),
            source: ModSource::Direct {
                url: "https://example.com/ue4ss.zip".to_string(),
            },
            sha256: "b".repeat(64),
            settings_override: None,
        },
        irr_mod_merger: IrrModMergerSpec {
            required: false,
            nexus_mod_id: 160,
            nexus_file_id: 1,
            version: "1.0.0".to_string(),
        },
        mods: vec![ModEntry {
            id: "tactical-hud".to_string(),
            name: "Tactical HUD".to_string(),
            author: "Modder".to_string(),
            version: "1.0.0".to_string(),
            enabled: true,
            optional: false,
            load_order: 10,
            requires_merge: false,
            source: ModSource::Nexus {
                game_domain: "incursionredriver".to_string(),
                mod_id: 42,
                file_id: 100,
            },
            sha256: "a".repeat(64),
            install_rules: vec![InstallRule {
                from: ".".to_string(),
                to: InstallTarget::PaksMods,
                enable_in_mods_txt: None,
            }],
            configs: vec![],
            expected_files: vec![],
            ue4ss_requirement: None,
        }],
    }
}

#[test]
fn load_returns_none_when_file_missing() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path());

    let loaded = CuratorDraft::load(&layout.curator_draft_path()).unwrap();
    assert_eq!(loaded, None);
}

#[test]
fn save_and_load_round_trip_preserves_all_fields() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path());
    let path = layout.curator_draft_path();

    let remote = sample_manifest("1.0.0");
    let mut draft = CuratorDraft::from_remote(&remote);
    draft.manifest.mods[0].version = "1.1.0".to_string();
    draft.updated_mod_ids.push("tactical-hud".to_string());
    draft.exported_pack_version = Some("1.0.1".to_string());

    draft.save_atomic(&path).unwrap();
    assert!(path.is_file());

    let loaded = CuratorDraft::load(&path).unwrap().expect("expected draft");
    assert_eq!(loaded, draft);
}

#[test]
fn save_rejects_invalid_manifest_without_writing_file() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path());
    let path = layout.curator_draft_path();

    let remote = sample_manifest("1.0.0");
    let mut draft = CuratorDraft::from_remote(&remote);
    draft.manifest.mods[0].sha256 = "not-a-valid-sha".to_string();

    let err = draft.save_atomic(&path).unwrap_err();
    assert!(
        matches!(err, CuratorDraftError::ManifestValidation(_)),
        "expected ManifestValidation, got {err:?}"
    );
    assert!(!path.exists(), "invalid draft must not be written to disk");
}

#[test]
fn discard_removes_saved_draft_and_is_idempotent() {
    let temp = TempDir::new().unwrap();
    let layout = AppDataLayout::new(temp.path());
    let path = layout.curator_draft_path();

    let draft = CuratorDraft::from_remote(&sample_manifest("1.0.0"));
    draft.save_atomic(&path).unwrap();
    assert!(path.is_file());

    CuratorDraft::discard(&path).unwrap();
    assert!(!path.exists());
    assert_eq!(CuratorDraft::load(&path).unwrap(), None);

    // Calling discard again when file is absent is a no-op.
    CuratorDraft::discard(&path).unwrap();
}
