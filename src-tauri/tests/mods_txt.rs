use red_river_sync_lib::mods_txt::{ModsTxt, ModsTxtError};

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
