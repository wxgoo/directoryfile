//! Saved rename "presets": a named rule chain that can be stored and reapplied
//! later, Directory Opus / ReNamer style. The rule types already derive serde,
//! so a preset is just JSON next to the other config files. Parsing and
//! serialising are pure and unit-tested; file I/O is a thin wrapper.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::rename_engine::*;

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

/// 常用内置模板：不写入用户的方案文件，在界面里一键套用（类似 ReNamer 自带预设）。
pub fn builtin_presets() -> Vec<NamedPreset> {
    let item = |rule: RenameRule| RuleItem { enabled: true, rule };
    let data = |rules: Vec<RuleItem>| PresetData {
        rules,
        allow_extension_change: false,
        include_directories: false,
        skip_invalid: true,
        include_folder_contents: true,
    };
    vec![
        NamedPreset {
            name: "序号前缀（001 - 名称）".into(),
            data: data(vec![item(RenameRule::Sequence(SequenceRule {
                start: 1,
                step: 1,
                digits: 3,
                position: "prefix".into(),
                separator: " - ".into(),
                group_by: String::new(),
                scope: "stem".into(),
            }))]),
        },
        NamedPreset {
            name: "纯序号命名（001、002…）".into(),
            data: data(vec![item(RenameRule::Script(ScriptRule {
                code: "{index:3}".into(),
                scope: "stem".into(),
            }))]),
        },
        NamedPreset {
            name: "去除开头序号（001 - / 1. / 1、/ (1) / 第1集）".into(),
            data: data(vec![item(RenameRule::Regex(RegexRule {
                pattern: r"^\s*(?:(?:第\s*\d+\s*[集章回话节期篇部]|[(（\[【]\s*\d+\s*[)）\]】]|\d+\s*[.．、_\-—:：)）\]]|\d+\s+)\s*[-_—.．、:：]?\s*)+".into(),
                replacement: String::new(),
                scope: "stem".into(),
            }))]),
        },
        NamedPreset {
            name: "按修改日期加前缀（YYYY-MM-DD_）".into(),
            data: data(vec![item(RenameRule::DateFormat(DateFormatRule {
                pattern: "%Y-%m-%d_".into(),
                source: "modified".into(),
                position: "prefix".into(),
                scope: "stem".into(),
            }))]),
        },
        NamedPreset {
            name: "按标签命名：艺术家 - 标题".into(),
            data: data(vec![item(RenameRule::Script(ScriptRule {
                code: "{default(meta:artist, parent)} - {default(meta:title, stem)}".into(),
                scope: "stem".into(),
            }))]),
        },
        NamedPreset {
            name: "去除括号及内容".into(),
            data: data(vec![item(RenameRule::Cleanup(CleanupRule {
                remove_brackets: true,
                collapse_spaces: true,
                trim_spaces: true,
                scope: "stem".into(),
                ..Default::default()
            }))]),
        },
        NamedPreset {
            name: "空格转下划线".into(),
            data: data(vec![item(RenameRule::Replace(ReplaceRule {
                find: " ".into(),
                replace: "_".into(),
                scope: "stem".into(),
                ..Default::default()
            }))]),
        },
        NamedPreset {
            name: "下划线转空格".into(),
            data: data(vec![item(RenameRule::Replace(ReplaceRule {
                find: "_".into(),
                replace: " ".into(),
                scope: "stem".into(),
                ..Default::default()
            }))]),
        },
        NamedPreset {
            name: "中文转拼音（连字符）".into(),
            data: data(vec![item(RenameRule::Transliterate(TransliterateRule {
                mode: "pinyin".into(),
                separator: "-".into(),
                scope: "stem".into(),
            }))]),
        },
        NamedPreset {
            name: "统一小写".into(),
            data: data(vec![item(RenameRule::Case(CaseRule {
                mode: "lower".into(),
                scope: "stem".into(),
            }))]),
        },
        NamedPreset {
            name: "清理 Windows 非法字符".into(),
            data: data(vec![
                item(RenameRule::Replace(ReplaceRule {
                    find: r#"[\\/:*?"<>|]"#.into(),
                    replace: "_".into(),
                    use_regex: true,
                    scope: "stem".into(),
                    ..Default::default()
                })),
                item(RenameRule::Cleanup(CleanupRule {
                    trim_spaces: true,
                    collapse_spaces: true,
                    scope: "stem".into(),
                    ..Default::default()
                })),
            ]),
        },
    ]
}

/// 导出为 ReNamer 风格的独立方案文件（`.rnp`，内部为 UTF-8 JSON，带格式标识）。
pub fn export_rnp_text(name: &str, data: &PresetData) -> String {
    let value = serde_json::json!({
        "format": "DirectoryFile-ReNamer-Preset",
        "version": 1,
        "name": name,
        "preset": data,
    });
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into())
}

/// 解析 `.rnp` 方案文件；同时兼容旧式/手工编辑的纯 PresetData 或 NamedPreset JSON。
pub fn parse_rnp_text(text: &str) -> Result<NamedPreset, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("方案文件不是有效的 .rnp：{e}"))?;
    if let Some(obj) = value.as_object() {
        if let Some(preset_value) = obj.get("preset").or_else(|| obj.get("data")) {
            let data: PresetData = serde_json::from_value(preset_value.clone())
                .map_err(|e| format!("方案规则内容无效：{e}"))?;
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("导入的方案")
                .to_string();
            return Ok(NamedPreset { name, data });
        }
        if obj.contains_key("rules") {
            let data: PresetData = serde_json::from_value(value)
                .map_err(|e| format!("方案规则内容无效：{e}"))?;
            return Ok(NamedPreset { name: "导入的方案".into(), data });
        }
    }
    if let Ok(named) = serde_json::from_value::<NamedPreset>(value.clone()) {
        if !named.name.trim().is_empty() {
            return Ok(named);
        }
    }
    Err("无法识别的方案文件格式".into())
}

pub fn save_rnp_file(path: &std::path::Path, preset: &NamedPreset) -> Result<(), String> {
    let text = export_rnp_text(&preset.name, &preset.data);
    std::fs::write(path, text).map_err(|e| format!("导出方案失败：{e}"))
}

pub fn load_rnp_file(path: &std::path::Path) -> Result<NamedPreset, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取方案文件失败：{e}"))?;
    parse_rnp_text(&text)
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

    #[test]
    fn builtin_presets_are_named_and_have_rules() {
        let presets = builtin_presets();
        assert!(presets.len() >= 8);
        for p in &presets {
            assert!(!p.name.trim().is_empty());
            assert!(!p.data.rules.is_empty(), "{} has no rules", p.name);
        }
    }

    #[test]
    fn rnp_export_and_import_round_trip() {
        let original = sample("我的方案");
        let text = export_rnp_text(&original.name, &original.data);
        let imported = parse_rnp_text(&text).unwrap();
        assert_eq!(imported, original);
        // 也接受直接导出的 PresetData 或 NamedPreset JSON（兼容手工编辑）。
        let direct = serde_json::to_string(&original.data).unwrap();
        assert_eq!(parse_rnp_text(&direct).unwrap().data, original.data);
        let named = serde_json::to_string(&original).unwrap();
        assert_eq!(parse_rnp_text(&named).unwrap(), original);
        assert!(parse_rnp_text("not a preset").is_err());
    }

    #[test]
    fn remove_leading_numbers_builtin_strips_common_prefixes() {
        let presets = builtin_presets();
        let p = presets
            .iter()
            .find(|p| p.name.starts_with("去除开头序号"))
            .expect("leading-number template missing");
        for (input, expected) in [
            ("001 - 我的文件.txt", "我的文件.txt"),
            ("1. 报告.mp3", "报告.mp3"),
            ("2、图片.png", "图片.png"),
            ("(3) 视频.mp4", "视频.mp4"),
            ("第04集 动画.mkv", "动画.mkv"),
            ("[05] 音乐.flac", "音乐.flac"),
            ("12 普通名称.doc", "普通名称.doc"),
        ] {
            let mut ctx = crate::rename_engine::RuleContext::from_file(
                std::path::Path::new(input),
                input,
                1,
            );
            let out = crate::rename_engine::apply_chain(&mut ctx, &p.data.rules).unwrap();
            assert_eq!(out, expected, "input {input}");
        }
    }
}
