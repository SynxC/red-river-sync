use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const BP_MOD_LOADER_MOD: &str = "BPModLoaderMod";
pub const KEYBINDS_MOD: &str = "Keybinds";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ue4ssModSource {
    #[default]
    ModsTxt,
    EnabledTxt,
    FolderOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ue4ssDiscoveredMod {
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub source: Ue4ssModSource,
}

#[derive(Debug, Error)]
pub enum ModsTxtError {
    #[error("invalid mods.txt line {line}: {content}")]
    InvalidLine { line: usize, content: String },
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ModsTxtLine {
    Comment(String),
    Blank,
    Entry {
        name: String,
        enabled: bool,
        inline_comment: Option<String>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModsTxt {
    lines: Vec<ModsTxtLine>,
}

impl ModsTxt {
    pub fn parse(input: &str) -> Result<Self, ModsTxtError> {
        let mut lines = Vec::new();
        let cleaned_input = input.strip_prefix('\u{feff}').unwrap_or(input);

        for (idx, raw_line) in cleaned_input.lines().enumerate() {
            let line_num = idx + 1;
            let trimmed = raw_line.trim();
            if trimmed.is_empty() {
                lines.push(ModsTxtLine::Blank);
                continue;
            }
            if trimmed.starts_with(';') {
                lines.push(ModsTxtLine::Comment(raw_line.to_string()));
                continue;
            }

            let (entry_part, inline_comment) = match raw_line.split_once(';') {
                Some((before, after)) => (before, Some(format!(";{after}"))),
                None => (raw_line, None),
            };
            let Some((raw_name, raw_value)) = entry_part.split_once(':') else {
                return Err(ModsTxtError::InvalidLine {
                    line: line_num,
                    content: raw_line.to_string(),
                });
            };

            let name = raw_name.trim();
            let value = raw_value.trim();
            if name.is_empty() {
                return Err(ModsTxtError::InvalidLine {
                    line: line_num,
                    content: raw_line.to_string(),
                });
            }

            let enabled = match value {
                "1" => true,
                "0" => false,
                _ => {
                    return Err(ModsTxtError::InvalidLine {
                        line: line_num,
                        content: raw_line.to_string(),
                    });
                }
            };

            lines.push(ModsTxtLine::Entry {
                name: name.to_string(),
                enabled,
                inline_comment,
            });
        }

        let mut mods = Self { lines };
        mods.normalize_order();
        Ok(mods)
    }

    pub fn load_or_default(path: &Path) -> Result<Self, ModsTxtError> {
        match fs::read_to_string(path) {
            Ok(contents) => Self::parse(&contents),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(ModsTxtError::Io(err)),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), ModsTxtError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, self.render())?;
        Ok(())
    }

    pub fn is_enabled(&self, name: &str) -> Option<bool> {
        self.lines.iter().find_map(|line| match line {
            ModsTxtLine::Entry {
                name: entry_name,
                enabled,
                ..
            } if entry_name == name => Some(*enabled),
            _ => None,
        })
    }

    pub fn entries(&self) -> Vec<(&str, bool)> {
        self.lines
            .iter()
            .filter_map(|line| match line {
                ModsTxtLine::Entry { name, enabled, .. } => Some((name.as_str(), *enabled)),
                _ => None,
            })
            .collect()
    }

    pub fn set_mod(&mut self, name: &str, enabled: bool) {
        let mut updated = false;
        for line in &mut self.lines {
            if let ModsTxtLine::Entry {
                name: entry_name,
                enabled: current,
                ..
            } = line
            {
                if entry_name == name {
                    *current = enabled;
                    updated = true;
                }
            }
        }
        if !updated {
            self.lines.push(ModsTxtLine::Entry {
                name: name.to_string(),
                enabled,
                inline_comment: None,
            });
        }
        self.normalize_order();
    }

    pub fn remove_mod(&mut self, name: &str) -> bool {
        let before = self.lines.len();
        self.lines.retain(|line| {
            !matches!(line, ModsTxtLine::Entry { name: entry_name, .. } if entry_name == name)
        });
        let removed = self.lines.len() != before;
        if removed {
            self.normalize_order();
        }
        removed
    }

    pub fn normalize_order(&mut self) {
        let mut bp_mod: Option<ModsTxtLine> = None;
        let mut keybinds_mod: Option<ModsTxtLine> = None;
        let mut remaining: Vec<ModsTxtLine> = Vec::with_capacity(self.lines.len());

        for line in self.lines.drain(..) {
            match line {
                ModsTxtLine::Entry { ref name, .. } if name == BP_MOD_LOADER_MOD => {
                    bp_mod = Some(line);
                }
                ModsTxtLine::Entry { ref name, .. } if name == KEYBINDS_MOD => {
                    keybinds_mod = Some(line);
                }
                ModsTxtLine::Entry {
                    name,
                    enabled,
                    inline_comment,
                } => {
                    if let Some(ModsTxtLine::Entry {
                        enabled: existing,
                        inline_comment: existing_comment,
                        ..
                    }) = remaining.iter_mut().find(|existing| {
                        matches!(existing, ModsTxtLine::Entry { name: n, .. } if n == &name)
                    }) {
                        *existing = enabled;
                        if inline_comment.is_some() {
                            *existing_comment = inline_comment;
                        }
                    } else {
                        remaining.push(ModsTxtLine::Entry {
                            name,
                            enabled,
                            inline_comment,
                        });
                    }
                }
                other => remaining.push(other),
            }
        }

        if let Some(bp_line) = bp_mod {
            let insert_idx = remaining
                .iter()
                .position(|line| matches!(line, ModsTxtLine::Entry { .. }))
                .unwrap_or(remaining.len());
            remaining.insert(insert_idx, bp_line);
        }

        if let Some(keybinds_line) = keybinds_mod {
            remaining.push(keybinds_line);
        }

        self.lines = remaining;
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            match line {
                ModsTxtLine::Comment(text) => {
                    out.push_str(text);
                    out.push('\n');
                }
                ModsTxtLine::Blank => {
                    out.push('\n');
                }
                ModsTxtLine::Entry {
                    name,
                    enabled,
                    inline_comment,
                } => {
                    let flag = if *enabled { '1' } else { '0' };
                    out.push_str(name);
                    out.push_str(" : ");
                    out.push(flag);
                    if let Some(comment) = inline_comment {
                        out.push(' ');
                        out.push_str(comment);
                    }
                    out.push('\n');
                }
            }
        }
        out
    }
}

/// Discovers UE4SS mods in `ue4ss_mods_dir` (`Binaries/Win64/ue4ss/Mods`), combining:
/// 1. Explicit entries from `mods.txt` in exact load order (`Ue4ssModSource::ModsTxt`), and
/// 2. Additional mod folders on disk not listed in `mods.txt`:
///    - folders containing `enabled.txt` (`enabled = true`, `Ue4ssModSource::EnabledTxt`), and
///    - folders containing a `Scripts/` or `dlls/` subdirectory (`enabled = false`,
///      `Ue4ssModSource::FolderOnly`).
///
/// Per UE4SS v3 rules, `mods.txt` entries take precedence over `enabled.txt`, and the
/// `shared` utility folder is ignored. If `mods.txt` contains a syntax error, folder
/// discovery still proceeds rather than hiding valid `enabled.txt` mods.
pub fn discover_ue4ss_mods(ue4ss_mods_dir: &Path) -> Result<Vec<Ue4ssDiscoveredMod>, ModsTxtError> {
    let mods_txt_path = ue4ss_mods_dir.join("mods.txt");
    let parsed = match ModsTxt::load_or_default(&mods_txt_path) {
        Ok(parsed) => parsed,
        Err(ModsTxtError::InvalidLine { .. }) => ModsTxt::default(),
        Err(err) => return Err(err),
    };

    let mut discovered: Vec<Ue4ssDiscoveredMod> = Vec::new();
    let mut seen_lower: HashSet<String> = HashSet::new();

    for (name, enabled) in parsed.entries() {
        seen_lower.insert(name.to_ascii_lowercase());
        discovered.push(Ue4ssDiscoveredMod {
            name: name.to_string(),
            enabled,
            source: Ue4ssModSource::ModsTxt,
        });
    }

    if !ue4ss_mods_dir.is_dir() {
        return Ok(discovered);
    }

    let mut folder_mods: Vec<Ue4ssDiscoveredMod> = Vec::new();
    for entry in fs::read_dir(ue4ss_mods_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Some(folder_name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let lower = folder_name.to_ascii_lowercase();
        if lower == "shared" || seen_lower.contains(&lower) {
            continue;
        }

        if let Some(source) = classify_ue4ss_mod_dir(&entry.path())? {
            seen_lower.insert(lower);
            folder_mods.push(Ue4ssDiscoveredMod {
                name: folder_name,
                enabled: source == Ue4ssModSource::EnabledTxt,
                source,
            });
        }
    }

    folder_mods.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    discovered.extend(folder_mods);
    Ok(discovered)
}

fn classify_ue4ss_mod_dir(mod_dir: &Path) -> io::Result<Option<Ue4ssModSource>> {
    let mut has_payload = false;
    for entry in fs::read_dir(mod_dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if file_type.is_file() && name.eq_ignore_ascii_case("enabled.txt") {
            return Ok(Some(Ue4ssModSource::EnabledTxt));
        }
        if file_type.is_dir()
            && (name.eq_ignore_ascii_case("scripts") || name.eq_ignore_ascii_case("dlls"))
        {
            has_payload = true;
        }
    }
    Ok(has_payload.then_some(Ue4ssModSource::FolderOnly))
}
