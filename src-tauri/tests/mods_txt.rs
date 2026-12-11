use std::fs;

use red_river_sync_lib::mods_txt::{
    discover_ue4ss_mods, ModsTxt, ModsTxtError, Ue4ssDiscoveredMod, Ue4ssModSource,
};
use tempfile::tempdir;

#[test]
fn parses_and_renders_mods_txt_preserving_comments_and_canonical_order() {
    let raw = "\
; UE4SS built-in mods
CheatManagerEnablerMod : 0
Keybinds : 1
; Squad Lua mods
BPModLoaderMod : 1
";

    let mut mods = ModsTxt::parse(raw).unwrap();
    assert_eq!(mods.is_enabled("CheatManagerEnablerMod"), Some(false));
    assert_eq!(mods.is_enabled("Keybinds"), Some(true));
    assert_eq!(mods.is_enabled("BPModLoaderMod"), Some(true));

    mods.set_mod("TacticalHud", true);
    mods.set_mod("CheatManagerEnablerMod", true);

    let rendered = mods.render();
    assert_eq!(
        rendered,
        "\
; UE4SS built-in mods
BPModLoaderMod : 1
CheatManagerEnablerMod : 1
; Squad Lua mods
TacticalHud : 1
Keybinds : 1
"
    );
}

#[test]
fn inserts_bp_mod_loader_near_top_and_keybinds_at_bottom_when_added_fresh() {
    let mut mods = ModsTxt::default();
    mods.set_mod("Keybinds", true);
    mods.set_mod("TacticalHud", true);
    mods.set_mod("BPModLoaderMod", true);
    mods.set_mod("SquadCompass", false);

    assert_eq!(
        mods.entries(),
        vec![
            ("BPModLoaderMod", true),
            ("TacticalHud", true),
            ("SquadCompass", false),
            ("Keybinds", true),
        ]
    );

    assert_eq!(
        mods.render(),
        "\
BPModLoaderMod : 1
TacticalHud : 1
SquadCompass : 0
Keybinds : 1
"
    );
}

#[test]
fn rejects_malformed_mods_txt_lines() {
    let raw = "\
; comment
NotAValidEntry
";
    let err = ModsTxt::parse(raw).unwrap_err();
    assert!(matches!(err, ModsTxtError::InvalidLine { line: 2, .. }));
}

#[test]
fn deduplicates_repeated_mod_entries_keeping_latest_state() {
    let raw = "\
BPModLoaderMod : 1
TacticalHud : 1
TacticalHud : 0
Keybinds : 1
";
    let mut mods = ModsTxt::parse(raw).unwrap();
    assert_eq!(
        mods.entries(),
        vec![
            ("BPModLoaderMod", true),
            ("TacticalHud", false),
            ("Keybinds", true),
        ]
    );

    mods.set_mod("TacticalHud", true);
    assert_eq!(
        mods.entries(),
        vec![
            ("BPModLoaderMod", true),
            ("TacticalHud", true),
            ("Keybinds", true),
        ]
    );
}

#[test]
fn parses_utf8_bom_and_preserves_inline_semicolon_comments_on_render() {
    let raw = "\u{feff}BPModLoaderMod : 1 ; core loader\nShowMeTheKeys : 1 ; added manually\nKeybinds : 1\n";
    let mods = ModsTxt::parse(raw).unwrap();
    assert_eq!(
        mods.entries(),
        vec![
            ("BPModLoaderMod", true),
            ("ShowMeTheKeys", true),
            ("Keybinds", true),
        ]
    );
    assert_eq!(
        mods.render(),
        "BPModLoaderMod : 1 ; core loader\nShowMeTheKeys : 1 ; added manually\nKeybinds : 1\n"
    );
}

#[test]
fn malformed_mods_txt_does_not_block_enabled_txt_discovery() {
    let tmp = tempdir().unwrap();
    let mods_dir = tmp.path().join("ue4ss").join("Mods");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("mods.txt"), "BrokenLineWithoutColon\n").unwrap();

    let smtk = mods_dir.join("ShowMeTheKeys");
    fs::create_dir_all(smtk.join("Scripts")).unwrap();
    fs::write(smtk.join("enabled.txt"), b"").unwrap();

    let discovered = discover_ue4ss_mods(&mods_dir).unwrap();
    assert_eq!(
        discovered,
        vec![Ue4ssDiscoveredMod {
            name: "ShowMeTheKeys".into(),
            enabled: true,
            source: Ue4ssModSource::EnabledTxt,
        }]
    );
}

#[test]
fn discovers_enabled_txt_and_folder_only_ue4ss_mods_alongside_mods_txt() {
    let tmp = tempdir().unwrap();
    let mods_dir = tmp.path().join("ue4ss").join("Mods");
    fs::create_dir_all(&mods_dir).unwrap();

    fs::write(
        mods_dir.join("mods.txt"),
        "BPModLoaderMod : 1\nExplicitlyDisabled : 0\nKeybinds : 1\n",
    )
    .unwrap();

    // 1. Mod enabled via enabled.txt (not listed in mods.txt)
    let smtk = mods_dir.join("ShowMeTheKeys");
    fs::create_dir_all(smtk.join("Scripts")).unwrap();
    fs::write(smtk.join("Scripts").join("main.lua"), b"-- lua").unwrap();
    fs::write(smtk.join("enabled.txt"), b"").unwrap();

    // 2. Mod listed as 0 in mods.txt even though enabled.txt exists -> mods.txt wins
    let disabled = mods_dir.join("ExplicitlyDisabled");
    fs::create_dir_all(disabled.join("Scripts")).unwrap();
    fs::write(disabled.join("enabled.txt"), b"").unwrap();

    // 3. Mod folder with Scripts/ but neither mods.txt nor enabled.txt -> folder_only (inactive)
    let dormant = mods_dir.join("DormantLuaMod");
    fs::create_dir_all(dormant.join("Scripts")).unwrap();
    fs::write(dormant.join("Scripts").join("main.lua"), b"-- lua").unwrap();

    // 4. Shared utility folder -> ignored
    fs::create_dir_all(mods_dir.join("shared").join("UEHelpers")).unwrap();

    let discovered = discover_ue4ss_mods(&mods_dir).unwrap();
    assert_eq!(
        discovered,
        vec![
            Ue4ssDiscoveredMod {
                name: "BPModLoaderMod".into(),
                enabled: true,
                source: Ue4ssModSource::ModsTxt,
            },
            Ue4ssDiscoveredMod {
                name: "ExplicitlyDisabled".into(),
                enabled: false,
                source: Ue4ssModSource::ModsTxt,
            },
            Ue4ssDiscoveredMod {
                name: "Keybinds".into(),
                enabled: true,
                source: Ue4ssModSource::ModsTxt,
            },
            Ue4ssDiscoveredMod {
                name: "DormantLuaMod".into(),
                enabled: false,
                source: Ue4ssModSource::FolderOnly,
            },
            Ue4ssDiscoveredMod {
                name: "ShowMeTheKeys".into(),
                enabled: true,
                source: Ue4ssModSource::EnabledTxt,
            },
        ]
    );
}
