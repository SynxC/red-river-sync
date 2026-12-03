use red_river_sync_lib::manifest::ModSource;
use red_river_sync_lib::nxm::{extract_nxm_links_from_args, NxmLink, NxmParseError, PendingNxmLinks};

#[test]
fn parses_valid_nxm_url_and_matches_nexus_source() {
    let raw = "  NXM://IncursionRedRiver/mods/160/files/412?key=abcDEF_123-&expires=1735689600&user_id=98765&extra=ignored  ";
    let link = NxmLink::parse(raw).expect("valid nxm:// URL should parse");

    assert_eq!(link.game_domain, "incursionredriver");
    assert_eq!(link.mod_id, 160);
    assert_eq!(link.file_id, 412);
    assert_eq!(link.key, "abcDEF_123-");
    assert_eq!(link.expires, 1735689600);
    assert_eq!(link.user_id, 98765);

    assert!(!link.is_expired_at(1735689599));
    assert!(link.is_expired_at(1735689600));
    assert!(link.is_expired_at(1735689601));

    let matching = ModSource::Nexus {
        game_domain: "IncursionRedRiver".into(),
        mod_id: 160,
        file_id: 412,
    };
    let different_file = ModSource::Nexus {
        game_domain: "incursionredriver".into(),
        mod_id: 160,
        file_id: 413,
    };
    let direct = ModSource::Direct {
        url: "https://example.com/mod.zip".into(),
    };

    assert!(link.matches_source(&matching));
    assert!(!link.matches_source(&different_file));
    assert!(!link.matches_source(&direct));
}

#[test]
fn rejects_malformed_nxm_urls_table_driven() {
    let cases: &[(&str, &str)] = &[
        ("empty string", ""),
        ("wrong scheme", "https://incursionredriver/mods/1/files/2?key=k&expires=10&user_id=1"),
        ("missing domain", "nxm:///mods/1/files/2?key=k&expires=10&user_id=1"),
        ("wrong path segment", "nxm://incursionredriver/mod/1/files/2?key=k&expires=10&user_id=1"),
        ("extra path segment", "nxm://incursionredriver/mods/1/files/2/extra?key=k&expires=10&user_id=1"),
        ("non-numeric mod_id", "nxm://incursionredriver/mods/abc/files/2?key=k&expires=10&user_id=1"),
        ("zero mod_id", "nxm://incursionredriver/mods/0/files/2?key=k&expires=10&user_id=1"),
        ("non-numeric file_id", "nxm://incursionredriver/mods/1/files/xyz?key=k&expires=10&user_id=1"),
        ("zero file_id", "nxm://incursionredriver/mods/1/files/0?key=k&expires=10&user_id=1"),
        ("missing key", "nxm://incursionredriver/mods/1/files/2?expires=10&user_id=1"),
        ("empty key", "nxm://incursionredriver/mods/1/files/2?key=&expires=10&user_id=1"),
        ("missing expires", "nxm://incursionredriver/mods/1/files/2?key=k&user_id=1"),
        ("non-numeric expires", "nxm://incursionredriver/mods/1/files/2?key=k&expires=soon&user_id=1"),
        ("zero expires", "nxm://incursionredriver/mods/1/files/2?key=k&expires=0&user_id=1"),
        ("missing user_id", "nxm://incursionredriver/mods/1/files/2?key=k&expires=10"),
        ("non-numeric user_id", "nxm://incursionredriver/mods/1/files/2?key=k&expires=10&user_id=me"),
        ("zero user_id", "nxm://incursionredriver/mods/1/files/2?key=k&expires=10&user_id=0"),
    ];

    for (label, input) in cases {
        let result = NxmLink::parse(input);
        assert!(
            result.is_err(),
            "expected error for case '{label}' ({input}), got {result:?}"
        );
    }

    assert!(matches!(
        NxmLink::parse("https://incursionredriver/mods/1/files/2?key=k&expires=10&user_id=1"),
        Err(NxmParseError::InvalidScheme(_))
    ));
    assert!(matches!(
        NxmLink::parse("nxm://incursionredriver/mods/1/files/2?expires=10&user_id=1"),
        Err(NxmParseError::MissingQueryParam("key"))
    ));
}

#[test]
fn round_trips_to_url_string_and_extracts_from_cli_args() {
    let link = NxmLink {
        game_domain: "incursionredriver".into(),
        mod_id: 160,
        file_id: 412,
        key: "abc+123/==".into(),
        expires: 1735689600,
        user_id: 98765,
    };

    let url = link.to_url_string();
    assert_eq!(NxmLink::parse(&url).unwrap(), link);

    let args = vec![
        "red-river-sync.exe".to_string(),
        "--flag".to_string(),
        url,
        "nxm://broken/url".to_string(),
    ];
    assert_eq!(extract_nxm_links_from_args(&args), vec![link]);
}

#[test]
fn pending_nxm_links_deduplicates_and_drains_cleanly() {
    let queue = PendingNxmLinks::default();
    let link = NxmLink {
        game_domain: "incursionredriver".into(),
        mod_id: 160,
        file_id: 412,
        key: "abc".into(),
        expires: 1735689600,
        user_id: 99,
    };

    queue.push_unique(link.clone());
    queue.push_unique(link.clone());
    assert_eq!(queue.drain(), vec![link]);
    assert!(queue.drain().is_empty());
}
