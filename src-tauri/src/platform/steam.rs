use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::platform::{GameInstall, PlatformError};

const KNOWN_PROJECT_SUBFOLDERS: &[&str] = &["Test_C", "IncursionRedRiver"];

pub fn build_game_install(
    game_root: &Path,
    steam_build_id: Option<String>,
) -> Result<GameInstall, PlatformError> {
    let project_dir = detect_project_subfolder(game_root)?;
    let paks_dir = project_dir.join("Content").join("Paks");
    let mods_dir = paks_dir.join("~mods");
    let logic_mods_dir = paks_dir.join("LogicMods");
    let ue4ss_dir = project_dir.join("Binaries").join("Win64").join("ue4ss");

    Ok(GameInstall {
        game_root: game_root.to_path_buf(),
        project_dir,
        paks_dir,
        mods_dir,
        logic_mods_dir,
        ue4ss_dir,
        steam_build_id,
    })
}

pub fn detect_project_subfolder(game_root: &Path) -> Result<PathBuf, PlatformError> {
    for candidate in KNOWN_PROJECT_SUBFOLDERS {
        let dir = game_root.join(candidate);
        if dir.join("Content").join("Paks").is_dir() || dir.join("Binaries").join("Win64").is_dir()
        {
            return Ok(dir);
        }
    }
    Err(PlatformError::ProjectSubfolderNotFound(
        game_root.to_path_buf(),
    ))
}

pub fn read_build_id_for_game_root(
    game_root: &Path,
    app_id: u32,
) -> Result<Option<String>, PlatformError> {
    // Standard Steam layout: <library>/steamapps/common/<installdir>
    let Some(steamapps_dir) = game_root.parent().and_then(|common| common.parent()) else {
        return Ok(None);
    };
    let manifest_path = steamapps_dir.join(format!("appmanifest_{app_id}.acf"));
    if !manifest_path.is_file() {
        return Ok(None);
    }
    let contents = fs::read_to_string(&manifest_path)?;
    let manifest = parse_app_manifest(&contents)?;
    Ok(Some(manifest.build_id))
}

pub fn detect_game_install_in_libraries(
    libraries: &[PathBuf],
    app_id: u32,
) -> Result<GameInstall, PlatformError> {
    let manifest_name = format!("appmanifest_{app_id}.acf");
    for library in libraries {
        let steamapps = library.join("steamapps");
        let manifest_path = steamapps.join(&manifest_name);
        if !manifest_path.is_file() {
            continue;
        }
        let contents = fs::read_to_string(&manifest_path)?;
        let manifest = parse_app_manifest(&contents)?;
        let game_root = steamapps.join("common").join(&manifest.install_dir);
        if game_root.is_dir() {
            return build_game_install(&game_root, Some(manifest.build_id));
        }
    }
    Err(PlatformError::GameNotFound(format!(
        "could not find Steam app {app_id} in {} library folder(s)",
        libraries.len()
    )))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppManifest {
    pub app_id: u32,
    pub install_dir: String,
    pub build_id: String,
}

pub fn parse_app_manifest(acf: &str) -> Result<AppManifest, PlatformError> {
    let (root_key, entries) = parse_root(acf)?;
    if !root_key.eq_ignore_ascii_case("AppState") {
        return Err(PlatformError::ParseError(format!(
            "expected 'AppState' root, got '{root_key}'"
        )));
    }

    let find_str = |name: &str| -> Result<String, PlatformError> {
        entries
            .iter()
            .find_map(|(k, v)| match v {
                VdfValue::Str(s) if k.eq_ignore_ascii_case(name) => Some(s.clone()),
                _ => None,
            })
            .ok_or_else(|| PlatformError::ParseError(format!("missing required key '{name}'")))
    };

    let app_id_raw = find_str("appid")?;
    let app_id = app_id_raw
        .parse::<u32>()
        .map_err(|_| PlatformError::ParseError(format!("invalid appid '{app_id_raw}'")))?;
    let install_dir = find_str("installdir")?;
    let build_id = find_str("buildid")?;

    Ok(AppManifest {
        app_id,
        install_dir,
        build_id,
    })
}

#[derive(Debug)]
enum VdfValue {
    Str(String),
    Block(Vec<(String, VdfValue)>),
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Quoted(String),
    LBrace,
    RBrace,
}

fn tokenize_vdf(input: &str) -> Result<Vec<Token>, PlatformError> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '/' {
            chars.next();
            if chars.peek() == Some(&'/') {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                continue;
            }
            return Err(PlatformError::ParseError(
                "unexpected '/' outside string".into(),
            ));
        }
        match ch {
            '{' => {
                chars.next();
                tokens.push(Token::LBrace);
            }
            '}' => {
                chars.next();
                tokens.push(Token::RBrace);
            }
            '"' => {
                chars.next();
                let mut s = String::new();
                let mut closed = false;
                while let Some(c) = chars.next() {
                    match c {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => {
                            let Some(escaped) = chars.next() else {
                                return Err(PlatformError::ParseError(
                                    "unterminated escape sequence".into(),
                                ));
                            };
                            match escaped {
                                '\\' => s.push('\\'),
                                '"' => s.push('"'),
                                'n' => s.push('\n'),
                                't' => s.push('\t'),
                                other => {
                                    s.push('\\');
                                    s.push(other);
                                }
                            }
                        }
                        other => s.push(other),
                    }
                }
                if !closed {
                    return Err(PlatformError::ParseError("unterminated quoted string".into()));
                }
                tokens.push(Token::Quoted(s));
            }
            other => {
                return Err(PlatformError::ParseError(format!(
                    "unexpected character '{other}'"
                )));
            }
        }
    }

    Ok(tokens)
}

fn parse_block(tokens: &[Token], pos: &mut usize) -> Result<Vec<(String, VdfValue)>, PlatformError> {
    let mut entries = Vec::new();
    while *pos < tokens.len() {
        match &tokens[*pos] {
            Token::RBrace => {
                *pos += 1;
                return Ok(entries);
            }
            Token::Quoted(key) => {
                let key = key.clone();
                *pos += 1;
                if *pos >= tokens.len() {
                    return Err(PlatformError::ParseError(format!(
                        "missing value for key '{key}'"
                    )));
                }
                match &tokens[*pos] {
                    Token::Quoted(val) => {
                        entries.push((key, VdfValue::Str(val.clone())));
                        *pos += 1;
                    }
                    Token::LBrace => {
                        *pos += 1;
                        let block = parse_block(tokens, pos)?;
                        entries.push((key, VdfValue::Block(block)));
                    }
                    Token::RBrace => {
                        return Err(PlatformError::ParseError(format!(
                            "unexpected '}}' after key '{key}'"
                        )));
                    }
                }
            }
            Token::LBrace => {
                return Err(PlatformError::ParseError("unexpected '{'".into()));
            }
        }
    }
    Err(PlatformError::ParseError("unclosed block".into()))
}

fn parse_root(input: &str) -> Result<(String, Vec<(String, VdfValue)>), PlatformError> {
    let tokens = tokenize_vdf(input)?;
    let mut pos = 0;
    let Some(Token::Quoted(root_key)) = tokens.get(pos) else {
        return Err(PlatformError::ParseError("expected root key".into()));
    };
    let root_key = root_key.clone();
    pos += 1;
    if tokens.get(pos) != Some(&Token::LBrace) {
        return Err(PlatformError::ParseError(
            "expected '{' after root key".into(),
        ));
    }
    pos += 1;
    let entries = parse_block(&tokens, &mut pos)?;
    Ok((root_key, entries))
}

pub fn parse_library_folders(vdf: &str) -> Result<Vec<PathBuf>, PlatformError> {
    let (root_key, entries) = parse_root(vdf)?;
    if !root_key.eq_ignore_ascii_case("libraryfolders") {
        return Err(PlatformError::ParseError(format!(
            "expected 'libraryfolders' root, got '{root_key}'"
        )));
    }

    let mut indexed: BTreeMap<usize, PathBuf> = BTreeMap::new();
    for (key, value) in entries {
        let Ok(idx) = key.parse::<usize>() else {
            continue;
        };
        match value {
            VdfValue::Block(fields) => {
                if let Some((_, VdfValue::Str(path))) = fields
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("path"))
                {
                    if !path.is_empty() {
                        indexed.insert(idx, PathBuf::from(path));
                    }
                }
            }
            VdfValue::Str(path) => {
                if !path.is_empty() {
                    indexed.insert(idx, PathBuf::from(path));
                }
            }
        }
    }

    Ok(indexed.into_values().collect())
}
