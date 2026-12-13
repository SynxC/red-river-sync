use red_river_sync_lib::deploy::{ConfigPolicy, PakTarget};
use red_river_sync_lib::manifest::{
    InstallTarget, ManifestError, ModSource, SquadPackManifest, MANIFEST_SCHEMA_VERSION,
};

const VALID_HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const VALID_HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const VALID_HASH_C: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const VALID_HASH_D: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

fn sample_manifest_json() -> String {
    format!(
        r#"{{
            "schema_version": 1,
            "pack_name": "Alpha Squad Pack",
            "pack_version": "2026.12.01",
            "tested_steam_build_id": "16543210",
            "ue4ss": {{
                "version": "3.0.1",
                "source": {{
                    "type": "direct",
                    "url": "https://github.com/UE4SS-RE/RE-UE4SS/releases/download/v3.0.1/UE4SS_v3.0.1.zip"
                }},
                "sha256": "{VALID_HASH_A}",
                "settings_override": "configs/UE4SS-settings.ini"
            }},
            "irr_mod_merger": {{
                "required": true,
                "nexus_mod_id": 160,
                "nexus_file_id": 999,
                "version": "1.2.0"
            }},
            "mods": [
                {{
                    "id": "tactical-ai",
                    "name": "Tactical AI Overhaul",
                    "author": "SquadAuthor",
                    "version": "1.4.2",
                    "enabled": true,
                    "load_order": 10,
                    "requires_merge": true,
                    "source": {{
                        "type": "nexus",
                        "game_domain": "incursionredriver",
                        "mod_id": 42,
                        "file_id": 1001
                    }},
                    "sha256": "{VALID_HASH_B}",
                    "install_rules": [
                        {{
                            "from": "Paks",
                            "to": "paks_mods"
                        }},
                        {{
                            "from": "Logic",
                            "to": "logic_mods"
                        }}
                    ],
                    "configs": [
                        {{
                            "repo_path": "configs/tactical-ai.ini",
                            "target_rel_path": "Binaries/Win64/ue4ss/Mods/TacticalAI/config.ini",
                            "policy": "always_sync",
                            "sha256": "{VALID_HASH_C}"
                        }}
                    ]
                }},
                {{
                    "id": "squad-hud",
                    "name": "Squad HUD",
                    "author": "Curator",
                    "version": "0.9.0",
                    "enabled": true,
                    "load_order": 20,
                    "requires_merge": false,
                    "source": {{
                        "type": "direct",
                        "url": "https://mirror.example.com/squad-hud-0.9.0.zip"
                    }},
                    "sha256": "{VALID_HASH_D}",
                    "install_rules": [
                        {{
                            "from": ".",
                            "to": "ue4ss_mods",
                            "enable_in_mods_txt": true
                        }}
                    ],
                    "configs": [
                        {{
                            "repo_path": "configs/hud-defaults.json",
                            "target_rel_path": "Binaries/Win64/ue4ss/Mods/SquadHud/settings.json",
                            "policy": "seed_once",
                            "sha256": "{VALID_HASH_C}"
                        }}
                    ]
                }}
            ]
        }}"#
    )
}

#[test]
fn parses_and_validates_valid_v1_manifest_with_nexus_and_direct_sources() {
    let manifest = SquadPackManifest::parse_and_validate(&sample_manifest_json()).unwrap();

    assert_eq!(manifest.schema_version, MANIFEST_SCHEMA_VERSION);
    assert_eq!(manifest.pack_name, "Alpha Squad Pack");
    assert_eq!(manifest.pack_version, "2026.12.01");
    assert_eq!(manifest.tested_steam_build_id, "16543210");
    assert_eq!(manifest.mods.len(), 2);

    assert_eq!(
        manifest.mods[0].source,
        ModSource::Nexus {
            game_domain: "incursionredriver".to_string(),
            mod_id: 42,
            file_id: 1001,
        }
    );
    assert_eq!(
        manifest.mods[0].install_rules[0].to.as_pak_target(),
        Some(PakTarget::PaksMods)
    );
    assert_eq!(
        manifest.mods[0].install_rules[1].to.as_pak_target(),
        Some(PakTarget::LogicMods)
    );
    assert_eq!(manifest.mods[0].configs[0].policy, ConfigPolicy::AlwaysSync);

    assert_eq!(
        manifest.mods[1].source,
        ModSource::Direct {
            url: "https://mirror.example.com/squad-hud-0.9.0.zip".to_string(),
        }
    );
    assert_eq!(manifest.mods[1].install_rules[0].to, InstallTarget::Ue4ssMods);
    assert_eq!(manifest.mods[1].install_rules[0].to.as_pak_target(), None);
    assert_eq!(manifest.mods[1].install_rules[0].enable_in_mods_txt, Some(true));
    assert_eq!(manifest.mods[1].configs[0].policy, ConfigPolicy::SeedOnce);

    // Round-trip serialization preserves schema and validates cleanly.
    let serialized = serde_json::to_string(&manifest).unwrap();
    let round_tripped = SquadPackManifest::parse_and_validate(&serialized).unwrap();
    assert_eq!(round_tripped, manifest);

    // Omitting config policy defaults to always_sync per SPEC.md §1.
    let without_policy = sample_manifest_json().replace(r#""policy": "always_sync","#, "");
    let defaulted = SquadPackManifest::parse_and_validate(&without_policy).unwrap();
    assert_eq!(defaulted.mods[0].configs[0].policy, ConfigPolicy::AlwaysSync);
}

#[test]
fn rejects_invalid_manifests_table_driven() {
    let base = SquadPackManifest::parse_and_validate(&sample_manifest_json()).unwrap();

    struct Case {
        name: &'static str,
        mutate: fn(&mut SquadPackManifest),
        check: fn(&ManifestError) -> bool,
    }

    let cases = [
        Case {
            name: "unsupported schema version 2",
            mutate: |m| m.schema_version = 2,
            check: |e| matches!(e, ManifestError::UnsupportedSchemaVersion { found: 2, expected: 1 }),
        },
        Case {
            name: "unsupported schema version 0",
            mutate: |m| m.schema_version = 0,
            check: |e| matches!(e, ManifestError::UnsupportedSchemaVersion { found: 0, expected: 1 }),
        },
        Case {
            name: "duplicate mod IDs",
            mutate: |m| m.mods[1].id = m.mods[0].id.clone(),
            check: |e| matches!(e, ManifestError::DuplicateModId(id) if id == "tactical-ai"),
        },
        Case {
            name: "unsafe mod id with path traversal",
            mutate: |m| m.mods[0].id = "../escape".to_string(),
            check: |e| matches!(e, ManifestError::UnsafePath { .. }),
        },
        Case {
            name: "unsafe mod version with slash",
            mutate: |m| m.mods[0].version = "1.0/beta".to_string(),
            check: |e| matches!(e, ManifestError::UnsafePath { .. }),
        },
        Case {
            name: "unsafe install_rule from path traversal",
            mutate: |m| m.mods[0].install_rules[0].from = "../../outside".to_string(),
            check: |e| matches!(e, ManifestError::UnsafePath { .. }),
        },
        Case {
            name: "unsafe install_rule absolute path",
            mutate: |m| m.mods[0].install_rules[0].from = "/etc/passwd".to_string(),
            check: |e| matches!(e, ManifestError::UnsafePath { .. }),
        },
        Case {
            name: "unsafe config repo_path traversal",
            mutate: |m| m.mods[0].configs[0].repo_path = "../secret.ini".to_string(),
            check: |e| matches!(e, ManifestError::UnsafePath { .. }),
        },
        Case {
            name: "unsafe config target_rel_path traversal",
            mutate: |m| m.mods[0].configs[0].target_rel_path = "Binaries/../../evil.dll".to_string(),
            check: |e| matches!(e, ManifestError::UnsafePath { .. }),
        },
        Case {
            name: "empty config target_rel_path",
            mutate: |m| m.mods[0].configs[0].target_rel_path = "".to_string(),
            check: |e| matches!(e, ManifestError::UnsafePath { .. }),
        },
        Case {
            name: "unsafe ue4ss settings_override path",
            mutate: |m| m.ue4ss.settings_override = Some("../UE4SS-settings.ini".to_string()),
            check: |e| matches!(e, ManifestError::UnsafePath { .. }),
        },
        Case {
            name: "invalid mod sha256 length",
            mutate: |m| m.mods[0].sha256 = "deadbeef".to_string(),
            check: |e| matches!(e, ManifestError::InvalidSha256 { .. }),
        },
        Case {
            name: "invalid config sha256 non-hex",
            mutate: |m| m.mods[0].configs[0].sha256 = "z".repeat(64),
            check: |e| matches!(e, ManifestError::InvalidSha256 { .. }),
        },
        Case {
            name: "invalid direct source url scheme",
            mutate: |m| {
                m.mods[1].source = ModSource::Direct {
                    url: "file:///etc/passwd".to_string(),
                };
            },
            check: |e| matches!(e, ManifestError::InvalidField { .. }),
        },
        Case {
            name: "invalid nexus source zero mod_id",
            mutate: |m| {
                m.mods[0].source = ModSource::Nexus {
                    game_domain: "incursionredriver".to_string(),
                    mod_id: 0,
                    file_id: 1001,
                };
            },
            check: |e| matches!(e, ManifestError::InvalidField { .. }),
        },
        Case {
            name: "ue4ss source must be direct not nexus",
            mutate: |m| {
                m.ue4ss.source = ModSource::Nexus {
                    game_domain: "incursionredriver".to_string(),
                    mod_id: 1,
                    file_id: 2,
                };
            },
            check: |e| matches!(e, ManifestError::InvalidField { field, .. } if field == "ue4ss.source"),
        },
    ];

    for case in cases {
        let mut manifest = base.clone();
        (case.mutate)(&mut manifest);
        let err = manifest
            .validate()
            .expect_err(&format!("expected validation failure for case: {}", case.name));
        assert!(
            (case.check)(&err),
            "unexpected error for case '{}': {err:?}",
            case.name
        );
    }
}

#[test]
fn mod_entry_optional_defaults_false_and_omits_false_on_serialize() {
    let mut manifest = SquadPackManifest::parse_and_validate(&sample_manifest_json())
        .expect("legacy manifest without optional field should parse");
    assert_eq!(manifest.schema_version, 1);
    assert!(!manifest.mods[0].optional);
    assert!(!manifest.mods[1].optional);

    let serialized_default = serde_json::to_string(&manifest).unwrap();
    assert!(
        !serialized_default.contains("\"optional\""),
        "optional: false must be omitted for v0.3.x manifest compatibility, got: {serialized_default}"
    );

    manifest.mods[1].optional = true;
    let serialized_optional = serde_json::to_string(&manifest).unwrap();
    assert!(serialized_optional.contains("\"optional\":true"));

    let reparsed = SquadPackManifest::parse_and_validate(&serialized_optional).unwrap();
    assert!(!reparsed.mods[0].optional);
    assert!(reparsed.mods[1].optional);
}
