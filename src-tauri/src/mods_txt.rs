use std::fs;
use std::io;
use std::path::Path;

use thiserror::Error;

pub const BP_MOD_LOADER_MOD: &str = "BPModLoaderMod";
pub const KEYBINDS_MOD: &str = "Keybinds";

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
    Entry { name: String, enabled: bool },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModsTxt {
    lines: Vec<ModsTxtLine>,
}

impl ModsTxt {
    pub fn parse(input: &str) -> Result<Self, ModsTxtError> {
        let mut lines = Vec::new();

        for (idx, raw_line) in input.lines().enumerate() {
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

            let Some((raw_name, raw_value)) = raw_line.split_once(':') else {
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
            } if entry_name == name => Some(*enabled),
            _ => None,
        })
    }

    pub fn entries(&self) -> Vec<(&str, bool)> {
        self.lines
            .iter()
            .filter_map(|line| match line {
                ModsTxtLine::Entry { name, enabled } => Some((name.as_str(), *enabled)),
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
            });
        }
        self.normalize_order();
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
                ModsTxtLine::Entry { name, enabled } => {
                    if let Some(ModsTxtLine::Entry {
                        enabled: existing, ..
                    }) = remaining.iter_mut().find(|existing| {
                        matches!(existing, ModsTxtLine::Entry { name: n, .. } if n == &name)
                    }) {
                        *existing = enabled;
                    } else {
                        remaining.push(ModsTxtLine::Entry { name, enabled });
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
                ModsTxtLine::Entry { name, enabled } => {
                    let flag = if *enabled { '1' } else { '0' };
                    out.push_str(name);
                    out.push_str(" : ");
                    out.push(flag);
                    out.push('\n');
                }
            }
        }
        out
    }
}
