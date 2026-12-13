//! Saved rename "presets": a named rule chain that can be stored and reapplied
//! later, Directory Opus / ReNamer style. The rule types already derive serde,
//! so a preset is just JSON next to the other config files. Parsing and
//! serialising are pure and unit-tested; file I/O is a thin wrapper.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::rename_engine::RuleItem;

/// The serialisable part of a rename setup: the rule chain plus the three
/// options that change renaming behaviour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetData {
    pub rules: Vec<RuleItem>,
    pub allow_extension_change: bool,
    pub include_directories: bool,
    pub skip_invalid: bool,
    pub include_folder_contents: bool,
}

impl Default for PresetData {
    fn default() -> Self {
        Self {
            rules: Vec::new(),
            allow_extension_change: false,
            include_directories: false,
            skip_invalid: true,
            include_folder_contents: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedPreset {
    pub name: String,
    pub data: PresetData,
}

/// Parse a presets file. A corrupt file yields an empty list rather than
/// crashing start-up.
pub fn parse(text: &str) -> Vec<NamedPreset> {
    serde_json::from_str(text).unwrap_or_default()
}

/// Serialise presets, pretty-printed so a user can inspect the file.
pub fn serialise(presets: &[NamedPreset]) -> String {
    serde_json::to_string_pretty(presets).unwrap_or_else(|_| "[]".to_string())
}

fn state_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("DirectoryFile")
}

pub fn path() -> PathBuf {
    state_dir().join("rename_presets.json")
}

pub fn load() -> Vec<NamedPreset> {
    std::fs::read_to_string(path())
        .map(|s| parse(&s))
        .unwrap_or_default()
}

pub fn save(presets: &[NamedPreset]) {
    let p = path();
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(p, serialise(presets));
}

/// Replace (or add) a preset by name. Names are unique; re-saving the same
/// name updates it in place.
pub fn upsert(presets: &mut Vec<NamedPreset>, preset: NamedPreset) {
    if let Some(existing) = presets.iter_mut().find(|p| p.name == preset.name) {
        *existing = preset;
    } else {
        presets.push(preset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rename_engine::{RenameRule, ReplaceRule};

    fn sample(name: &str) -> NamedPreset {
        NamedPreset {
            name: name.to_string(),
            data: PresetData {
                rules: vec![RuleItem {
                    enabled: true,
                    rule: RenameRule::Replace(ReplaceRule {
                        find: "a".into(),
                        replace: "b".into(),
                        ..Default::default()
                    }),
                }],
                allow_extension_change: false,
                include_directories: true,
                skip_invalid: true,
                include_folder_contents: false,
            },
        }
    }

    #[test]
    fn round_trip_preserves_rules_and_options() {
        let presets = vec![sample("cleanup"), sample("numbered")];
        let text = serialise(&presets);
        let back = parse(&text);
        assert_eq!(back, presets);
    }

    #[test]
    fn corrupt_file_is_empty() {
        assert!(parse("not json {{{").is_empty());
        assert!(parse("[]").is_empty());
    }

    #[test]
    fn upsert_replaces_same_name_and_appends_new() {
        let mut v = vec![sample("a")];
        upsert(&mut v, sample("a"));
        assert_eq!(v.len(), 1);
        upsert(&mut v, sample("b"));
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].name, "b");
    }
}
