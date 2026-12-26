//! 通用批量重命名规则引擎（ReNamer Pro 风格）。
//!
//! 与 `book_organizer::rename_rules`（图书专用、固定顺序的字段式规则）不同，
//! 这里采用**可自由排序的规则链**：每条规则是一条独立的 `RenameRule`，
//! 按 `Vec` 顺序依次作用于文件名，交互形态与 ReNamer Pro 的「添加规则」一致。
//!
//! 规则作用于「主干（stem）+ 扩展名（ext）」两部分，多数规则可限定作用范围
//! （`stem` / `ext` / `both`）。所有规则共享同一套变量（`{name}`、`{index}`…）。
//!
//! 预览与执行必须调用同一个 `apply_chain`，否则结果会不一致。

pub mod script;
pub mod translit;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

// ---------------------------------------------------------------- 规则定义

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RenameRule {
    /// 插入文本
    Insert(InsertRule),
    /// 删除区间（从起始标记删到结束标记）
    Delete(DeleteRule),
    /// 移除匹配的文本
    Remove(RemoveRule),
    /// 查找并替换
    Replace(ReplaceRule),
    /// 按分隔符重排分段
    Reorder(ReorderRule),
    /// 扩展名处理
    Extension(ExtensionRule),
    /// 清除字符
    Clear(ClearRule),
    /// 大小写转换
    Case(CaseRule),
    /// 序号
    Sequence(SequenceRule),
    /// 随机串
    Randomize(RandomRule),
    /// 填充（补零等）
    Pad(PadRule),
    /// 清理
    Cleanup(CleanupRule),
    /// 音译
    Transliterate(TransliterateRule),
    /// 日期格式转换
    DateFormat(DateFormatRule),
    /// 正则替换
    Regex(RegexRule),
    /// 脚本 / 模板
    Script(ScriptRule),
    /// 用户输入（按顺序逐条套用）
    UserInput(UserInputRule),
    /// 映射表
    Mapping(MappingRule),
}

impl Default for RenameRule {
    fn default() -> Self {
        RenameRule::Replace(ReplaceRule::default())
    }
}

/// 规则链中的一项：带启用开关。
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RuleItem {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub rule: RenameRule,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct InsertRule {
    pub text: String,
    /// prefix | suffix | at | beforeText | afterText | replaceName
    pub position: String,
    /// `at` 时的字符位置（1 起，插入到第 n 个字符之前）
    pub at: usize,
    pub before_text: String,
    pub after_text: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DeleteRule {
    /// 起始标记；空表示从开头
    pub start: String,
    /// 结束标记；空表示删到结尾
    pub end: String,
    pub use_regex: bool,
    /// all | first | last
    pub occurrence: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoveRule {
    pub pattern: String,
    pub use_regex: bool,
    /// all | first | last
    pub occurrence: String,
    pub ignore_case: bool,
    pub whole_word: bool,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ReplaceRule {
    pub find: String,
    pub replace: String,
    pub use_regex: bool,
    pub ignore_case: bool,
    /// all | first | last
    pub occurrence: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ReorderRule {
    /// 分段分隔符
    pub separator: String,
    /// 新模板，`$1`/`$2` 引用分段，`$0` 引用原名，`$_` 引用扩展名
    pub template: String,
    pub right_to_left: bool,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ExtensionRule {
    /// change | remove | add | toggle
    pub action: String,
    pub value: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ClearRule {
    /// latin | digits | symbols | brackets | custom | unicode
    pub classes: Vec<String>,
    pub custom: String,
    /// 形如 `10000-10FFFF`
    pub unicode_range: String,
    /// anywhere | start | trailing
    pub position: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CaseRule {
    /// lower | upper | title | camel | sentence | toggle | alternating
    pub mode: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SequenceRule {
    pub start: i64,
    pub step: i64,
    pub digits: u32,
    /// prefix | suffix
    pub position: String,
    pub separator: String,
    /// "" | ext | date | parent | prefix:N
    pub group_by: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RandomRule {
    pub length: usize,
    /// digits | letters | alnum | custom
    pub charset: String,
    pub custom: String,
    /// prefix | suffix
    pub position: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PadRule {
    /// 目标长度
    pub length: usize,
    pub fill: String,
    /// left | right
    pub mode: String,
    /// whole | number
    pub target: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CleanupRule {
    pub remove_brackets: bool,
    pub spaces_to_underscores: bool,
    pub trim_spaces: bool,
    pub collapse_spaces: bool,
    pub remove_emoji: bool,
    pub remove_combining: bool,
    pub space_before_caps: bool,
    pub share_point_safe: bool,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct TransliterateRule {
    /// pinyin | romaji | korean | generic
    pub mode: String,
    /// 拼音音节之间的分隔符
    pub separator: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DateFormatRule {
    /// chrono 格式串，如 %Y-%m-%d
    pub pattern: String,
    /// modified | created | accessed
    pub source: String,
    /// prefix | suffix | replace
    pub position: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RegexRule {
    pub pattern: String,
    pub replacement: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptRule {
    /// 模板 / 表达式代码
    pub code: String,
    pub scope: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct UserInputRule {
    /// 按顺序套用到每个文件；数量不足时其余文件保持原名
    pub values: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MappingPair {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub ignore_case: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MappingRule {
    pub pairs: Vec<MappingPair>,
    pub scope: String,
}

// ---------------------------------------------------------------- 上下文

/// 单个文件的处理上下文。
#[derive(Clone, Debug, Default)]
pub struct RuleContext {
    /// 原始文件名
    pub original: String,
    /// 当前主干
    pub stem: String,
    /// 当前扩展名（不含点）
    pub ext: String,
    /// 批次内序号（1 起）
    pub seq: usize,
    /// 分组内序号（1 起）
    pub group_seq: usize,
    /// 分组键
    pub group_key: String,
    /// 修改时间（Unix 秒）
    pub modified: u64,
    /// 创建时间
    pub created: u64,
    /// 访问时间
    pub accessed: u64,
    /// 文件大小（字节）
    pub size: u64,
    /// 父目录名
    pub parent: String,
    /// 完整路径
    pub path: Option<PathBuf>,
    /// 内嵌元数据（键小写）
    pub meta: Vec<(String, String)>,
}

impl RuleContext {
    /// 由文件名与路径构造上下文（时间/大小缺失时用 0）。
    pub fn from_file(path: &std::path::Path, file_name: &str, seq: usize) -> Self {
        let (stem, ext) = split_name(file_name);
        let mut ctx = RuleContext {
            original: file_name.to_string(),
            stem,
            ext,
            seq,
            group_seq: seq,
            group_key: String::new(),
            modified: 0,
            created: 0,
            accessed: 0,
            size: 0,
            parent: path
                .parent()
                .and_then(|p| p.file_name())
                .map(|v| v.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: Some(path.to_path_buf()),
            meta: Vec::new(),
        };
        if let Ok(meta) = std::fs::metadata(path) {
            ctx.size = meta.len();
            ctx.modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            ctx.created = meta
                .created()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            ctx.accessed = meta
                .accessed()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
        }
        ctx
    }

    fn current_name(&self) -> String {
        if self.ext.is_empty() {
            self.stem.clone()
        } else {
            format!("{}.{}", self.stem, self.ext)
        }
    }

    fn date_of(&self, source: &str) -> u64 {
        match source {
            "created" => self.created,
            "accessed" => self.accessed,
            _ => self.modified,
        }
    }
}

/// 把上下文暴露成脚本引擎可读的变量表。
struct CtxVars<'a> {
    ctx: &'a RuleContext,
}

impl<'a> script::VarSource for CtxVars<'a> {
    fn var(&self, name: &str) -> Option<String> {
        match name {
            "name" => Some(self.ctx.current_name()),
            "stem" => Some(self.ctx.stem.clone()),
            "ext" => Some(self.ctx.ext.clone()),
            "original" => Some(self.ctx.original.clone()),
            "index" => Some(self.ctx.seq.to_string()),
            "group_index" => Some(self.ctx.group_seq.to_string()),
            "parent" => Some(self.ctx.parent.clone()),
            "size" => Some(self.ctx.size.to_string()),
            "date" => Some(format_date(self.ctx.modified, "%Y-%m-%d")),
            "created" => Some(format_date(self.ctx.created, "%Y-%m-%d")),
            "accessed" => Some(format_date(self.ctx.accessed, "%Y-%m-%d")),
            "time" => Some(format_date(self.ctx.modified, "%H%M%S")),
            _ => None,
        }
    }

    fn meta(&self, key: &str) -> Option<String> {
        let key = key.to_lowercase();
        if let Some((_, value)) = self.ctx.meta.iter().find(|(k, _)| *k == key) {
            return Some(value.clone());
        }
        // 常见标签缺失时返回空字符串，方便模板用 {default(meta:artist, '未知')} 回退；
        // 完全未知的标签键仍然报错，避免拼错变量名被静默吞掉。
        const KNOWN_META: [&str; 14] = [
            "title", "artist", "album", "album_artist", "genre", "year", "track",
            "disc", "comment", "composer", "copyright", "encoder", "lyricist",
            "description",
        ];
        if KNOWN_META.contains(&key.as_str()) {
            Some(String::new())
        } else {
            None
        }
    }

    fn dated(&self, name: &str, arg: &str) -> Option<String> {
        match name {
            "date" => Some(format_date(self.ctx.modified, arg)),
            "created" => Some(format_date(self.ctx.created, arg)),
            "accessed" => Some(format_date(self.ctx.accessed, arg)),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- 流水线

/// 依次套用规则链，返回新的文件名（含扩展名）。
pub fn apply_chain(ctx: &mut RuleContext, rules: &[RuleItem]) -> Result<String, String> {
    for item in rules {
        if !item.enabled {
            continue;
        }
        apply_rule(ctx, &item.rule)?;
    }
    if ctx.stem.trim().is_empty() {
        return Err("规则执行后名称为空".into());
    }
    Ok(ctx.current_name())
}

/// 套用单条规则。
pub fn apply_rule(ctx: &mut RuleContext, rule: &RenameRule) -> Result<(), String> {
    match rule {
        RenameRule::Insert(rule) => apply_insert(ctx, rule),
        RenameRule::Delete(rule) => apply_delete(ctx, rule),
        RenameRule::Remove(rule) => apply_remove(ctx, rule),
        RenameRule::Replace(rule) => apply_replace(ctx, rule),
        RenameRule::Reorder(rule) => apply_reorder(ctx, rule),
        RenameRule::Extension(rule) => apply_extension(ctx, rule),
        RenameRule::Clear(rule) => apply_clear(ctx, rule),
        RenameRule::Case(rule) => apply_case(ctx, rule),
        RenameRule::Sequence(rule) => apply_sequence(ctx, rule),
        RenameRule::Randomize(rule) => apply_randomize(ctx, rule),
        RenameRule::Pad(rule) => apply_pad(ctx, rule),
        RenameRule::Cleanup(rule) => apply_cleanup(ctx, rule),
        RenameRule::Transliterate(rule) => apply_transliterate(ctx, rule),
        RenameRule::DateFormat(rule) => apply_date_format(ctx, rule),
        RenameRule::Regex(rule) => apply_regex(ctx, rule),
        RenameRule::Script(rule) => apply_script(ctx, rule),
        RenameRule::UserInput(rule) => apply_user_input(ctx, rule),
        RenameRule::Mapping(rule) => apply_mapping(ctx, rule),
    }
}

/// 按作用范围把处理函数作用到主干 / 扩展名上。
fn with_scope<F>(ctx: &mut RuleContext, scope: &str, f: F) -> Result<(), String>
where
    F: Fn(&str) -> Result<String, String>,
{
    match scope {
        "ext" => ctx.ext = f(&ctx.ext)?,
        "both" => {
            ctx.stem = f(&ctx.stem)?;
            ctx.ext = f(&ctx.ext)?;
        }
        _ => ctx.stem = f(&ctx.stem)?,
    }
    Ok(())
}

// ---------------------------------------------------------------- 各规则实现

fn apply_insert(ctx: &mut RuleContext, rule: &InsertRule) -> Result<(), String> {
    let vars = CtxVars { ctx };
    let text = script::expand(&rule.text, &vars)?;
    let position = if rule.position.is_empty() { "prefix" } else { rule.position.as_str() };
    if position == "replaceName" {
        let (stem, ext) = split_name(&text);
        ctx.stem = stem;
        ctx.ext = ext;
        return Ok(());
    }
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        Ok(match position {
            "suffix" => format!("{value}{text}"),
            "at" => {
                let chars: Vec<char> = value.chars().collect();
                let index = rule.at.saturating_sub(1).min(chars.len());
                let mut out: String = chars[..index].iter().collect();
                out.push_str(&text);
                out.extend(chars[index..].iter());
                out
            }
            "beforeText" => {
                if rule.before_text.is_empty() {
                    value.to_string()
                } else {
                    value.replacen(&rule.before_text, &format!("{text}{}", rule.before_text), 1)
                }
            }
            "afterText" => {
                if rule.after_text.is_empty() {
                    value.to_string()
                } else {
                    value.replacen(&rule.after_text, &format!("{}{}", rule.after_text, text), 1)
                }
            }
            _ => format!("{text}{value}"),
        })
    })
}

fn apply_delete(ctx: &mut RuleContext, rule: &DeleteRule) -> Result<(), String> {
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        // 开始标记为空：从开头删到结束标记。first=第一个结束标记，last/all=最后一个结束标记。
        if rule.start.is_empty() && !rule.end.is_empty() {
            let ends = find_marker_ends(value, &rule.end, rule.use_regex)?;
            if ends.is_empty() {
                return Ok(value.to_string());
            }
            let end = if rule.occurrence == "first" {
                ends[0]
            } else {
                ends[ends.len() - 1]
            };
            return Ok(value[end..].to_string());
        }
        let ranges = find_ranges(value, &rule.start, &rule.end, rule.use_regex)?;
        Ok(remove_ranges(value, &ranges, &rule.occurrence))
    })
}

/// 找出结束标记每次匹配的结束位置（字节下标）。
fn find_marker_ends(text: &str, marker: &str, use_regex: bool) -> Result<Vec<usize>, String> {
    if marker.is_empty() {
        return Ok(vec![]);
    }
    let mut ends = vec![];
    if use_regex {
        let re = regex::Regex::new(marker).map_err(|e| format!("结束标记正则无效：{e}"))?;
        let mut cursor = 0usize;
        while cursor <= text.len() {
            let Some(m) = re.find_at(text, cursor) else { break };
            if m.end() > m.start() {
                ends.push(m.end());
                cursor = m.end();
            } else if m.end() >= text.len() {
                break;
            } else {
                cursor = m.end() + text[m.end()..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            }
        }
        return Ok(ends);
    }
    let mut from = 0usize;
    while from <= text.len() {
        let Some(at) = text.get(from..).and_then(|rest| rest.find(marker)) else { break };
        let end = from + at + marker.len();
        ends.push(end);
        from = end;
    }
    Ok(ends)
}

/// 找到 [start, end) 的所有区间。
/// 空 `start` 表示从开头开始，空 `end` 表示一直删到结尾；两者都空时不改动。
fn find_ranges(text: &str, start: &str, end: &str, use_regex: bool) -> Result<Vec<(usize, usize)>, String> {
    if start.is_empty() && end.is_empty() {
        return Ok(vec![]);
    }
    let start_re = if use_regex && !start.is_empty() {
        Some(regex::Regex::new(start).map_err(|e| format!("开始标记正则无效：{e}"))?)
    } else {
        None
    };
    let end_re = if use_regex && !end.is_empty() {
        Some(regex::Regex::new(end).map_err(|e| format!("结束标记正则无效：{e}"))?)
    } else {
        None
    };
    let find_from = |haystack: &str, needle: &str, pattern: Option<&regex::Regex>, from: usize| -> Option<(usize, usize)> {
        if needle.is_empty() || from > haystack.len() || !haystack.is_char_boundary(from) {
            return None;
        }
        if let Some(re) = pattern {
            re.find_at(haystack, from).map(|m| (m.start(), m.end()))
        } else {
            haystack.get(from..)?.find(needle).map(|at| (from + at, from + at + needle.len()))
        }
    };
    // 零长度匹配时向前移动一个完整字符，避免切在多字节字符中间或死循环。
    let advance = |at: usize| -> usize {
        if at >= text.len() {
            text.len() + 1
        } else {
            at + text[at..].chars().next().map(|c| c.len_utf8()).unwrap_or(1)
        }
    };
    let mut ranges: Vec<(usize, usize)> = vec![];
    if start.is_empty() {
        // 从开头删到结束标记。
        let mut cursor = 0usize;
        while cursor <= text.len() {
            let Some((s, e)) = find_from(text, end, end_re.as_ref(), cursor) else { break };
            if e == s {
                cursor = advance(e);
                continue;
            }
            ranges.push((cursor, e));
            cursor = e;
        }
        return Ok(ranges);
    }
    let mut cursor = 0usize;
    while cursor <= text.len() {
        let Some((s, se)) = find_from(text, start, start_re.as_ref(), cursor) else { break };
        let e = if end.is_empty() {
            text.len()
        } else {
            match find_from(text, end, end_re.as_ref(), se) {
                Some((_, e)) => e,
                None => text.len(),
            }
        };
        let e = e.max(se);
        ranges.push((s, e));
        cursor = if e > s { e } else { advance(se) };
        if cursor > text.len() {
            break;
        }
    }
    Ok(ranges)
}

/// 按出现次数移除区间。
fn remove_ranges(text: &str, ranges: &[(usize, usize)], occurrence: &str) -> String {
    if ranges.is_empty() {
        return text.to_string();
    }
    let selected: Vec<(usize, usize)> = match occurrence {
        "first" => vec![ranges[0]],
        "last" => vec![ranges[ranges.len() - 1]],
        _ => ranges.to_vec(),
    };
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for (s, e) in selected {
        if s < cursor {
            continue;
        }
        out.push_str(&text[cursor..s]);
        cursor = e;
    }
    out.push_str(&text[cursor..]);
    out
}

fn apply_remove(ctx: &mut RuleContext, rule: &RemoveRule) -> Result<(), String> {
    if rule.pattern.is_empty() {
        return Ok(());
    }
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        Ok(remove_matching(
            value,
            &rule.pattern,
            rule.use_regex,
            rule.ignore_case,
            rule.whole_word,
            &rule.occurrence,
        ))
    })
}

/// 从文本中移除匹配的片段。
fn remove_matching(
    text: &str,
    pattern: &str,
    use_regex: bool,
    ignore_case: bool,
    whole_word: bool,
    occurrence: &str,
) -> String {
    let mut hits: Vec<(usize, usize)> = vec![];
    if use_regex {
        let Ok(re) = regex::RegexBuilder::new(pattern)
            .case_insensitive(ignore_case)
            .build()
        else {
            return text.to_string();
        };
        for m in re.find_iter(text) {
            if whole_word && !is_word_boundary(text, m.start(), m.end()) {
                continue;
            }
            hits.push((m.start(), m.end()));
        }
    } else {
        // 字面量匹配同样交给正则引擎，避免手写字节扫描切在多字节字符中间。
        let escaped = regex::escape(pattern);
        let Ok(re) = regex::RegexBuilder::new(&escaped)
            .case_insensitive(ignore_case)
            .build()
        else {
            return text.to_string();
        };
        for m in re.find_iter(text) {
            if whole_word && !is_word_boundary(text, m.start(), m.end()) {
                continue;
            }
            hits.push((m.start(), m.end()));
        }
    }
    if hits.is_empty() {
        return text.to_string();
    }
    let selected: Vec<(usize, usize)> = match occurrence {
        "first" => vec![hits[0]],
        "last" => vec![hits[hits.len() - 1]],
        _ => hits,
    };
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for (s, e) in selected {
        if s < cursor {
            continue;
        }
        out.push_str(&text[cursor..s]);
        cursor = e;
    }
    out.push_str(&text[cursor..]);
    out
}

/// 判断 [start, end) 两侧是否为词边界。
fn is_word_boundary(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    let is_word = |c: Option<char>| c.map(|c| c.is_alphanumeric() || c == '_').unwrap_or(false);
    !is_word(before) && !is_word(after)
}

fn apply_replace(ctx: &mut RuleContext, rule: &ReplaceRule) -> Result<(), String> {
    if rule.find.is_empty() {
        return Ok(());
    }
    // 替换文本里的 {变量} 用当前上下文展开；正则的 $1 捕获组保持不变。
    let replacement = if rule.replace.contains('{') {
        let vars = CtxVars { ctx };
        script::expand(&rule.replace, &vars)?
    } else {
        rule.replace.clone()
    };
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        Ok(replace_matching(
            value,
            &rule.find,
            &replacement,
            rule.use_regex,
            rule.ignore_case,
            &rule.occurrence,
        ))
    })
}

/// 查找替换（支持正则与出现次数）。
fn replace_matching(
    text: &str,
    find: &str,
    replacement: &str,
    use_regex: bool,
    ignore_case: bool,
    occurrence: &str,
) -> String {
    if use_regex {
        let Ok(re) = regex::RegexBuilder::new(find)
            .case_insensitive(ignore_case)
            .build()
        else {
            return text.to_string();
        };
        if occurrence == "last" {
            // 只保留最后一次匹配。
            let all: Vec<regex::Captures> = re.captures_iter(text).collect();
            if let Some(caps) = all.last() {
                let Some(m) = caps.get(0) else { return text.to_string() };
                let mut out = String::with_capacity(text.len());
                out.push_str(&text[..m.start()]);
                out.push_str(&expand_caps(replacement, caps));
                out.push_str(&text[m.end()..]);
                return out;
            }
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for (index, caps) in re.captures_iter(text).enumerate() {
            if occurrence == "first" && index > 0 {
                break;
            }
            let Some(m) = caps.get(0) else { continue };
            out.push_str(&text[last..m.start()]);
            out.push_str(&expand_caps(replacement, &caps));
            last = m.end();
        }
        out.push_str(&text[last..]);
        return out;
    }
    // 字面量匹配也交给正则引擎：手写字节扫描会在多字节字符（中文）中间切断，
    // 导致 panic；引擎还能正确处理 Unicode 大小写折叠。
    let pattern = regex::escape(find);
    let Ok(re) = regex::RegexBuilder::new(&pattern)
        .case_insensitive(ignore_case)
        .build()
    else {
        return text.to_string();
    };
    let hits: Vec<(usize, usize)> = re.find_iter(text).map(|m| (m.start(), m.end())).collect();
    if hits.is_empty() {
        return text.to_string();
    }
    let selected: Vec<(usize, usize)> = match occurrence {
        "first" => vec![hits[0]],
        "last" => vec![hits[hits.len() - 1]],
        _ => hits,
    };
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for (s, e) in selected {
        out.push_str(&text[cursor..s]);
        out.push_str(replacement);
        cursor = e;
    }
    out.push_str(&text[cursor..]);
    out
}

/// 展开正则替换里的 `$1` 捕获组。
fn expand_caps(replacement: &str, caps: &regex::Captures) -> String {
    let mut out = String::with_capacity(replacement.len());
    let chars: Vec<char> = replacement.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() {
            let mut j = i + 1;
            let mut number = String::new();
            while j < chars.len() && chars[j].is_ascii_digit() {
                number.push(chars[j]);
                j += 1;
            }
            if let Ok(n) = number.parse::<usize>() {
                if let Some(group) = caps.get(n) {
                    out.push_str(group.as_str());
                    i = j;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn apply_reorder(ctx: &mut RuleContext, rule: &ReorderRule) -> Result<(), String> {
    if rule.template.trim().is_empty() {
        return Ok(());
    }
    let scope = rule.scope.as_str();
    let extension = ctx.ext.clone();
    with_scope(ctx, scope, |value| {
        let separator = if rule.separator.is_empty() { " " } else { rule.separator.as_str() };
        let mut parts: Vec<&str> = value.split(separator).collect();
        if rule.right_to_left {
            parts.reverse();
        }
        let mut out = String::new();
        let chars: Vec<char> = rule.template.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let ch = chars[i];
            if ch == '$' && i + 1 < chars.len() {
                let mut j = i + 1;
                let mut number = String::new();
                while j < chars.len() && chars[j].is_ascii_digit() {
                    number.push(chars[j]);
                    j += 1;
                }
                if let Ok(n) = number.parse::<usize>() {
                    if n == 0 {
                        out.push_str(value);
                    } else if n <= parts.len() {
                        out.push_str(parts[n - 1]);
                    }
                    i = j;
                    continue;
                }
                if j < chars.len() && chars[j] == '_' {
                    out.push_str(&extension);
                    i = j + 1;
                    continue;
                }
            }
            out.push(ch);
            i += 1;
        }
        Ok(out)
    })
}

fn apply_extension(ctx: &mut RuleContext, rule: &ExtensionRule) -> Result<(), String> {
    let value = rule.value.trim().trim_start_matches('.').to_string();
    match rule.action.as_str() {
        "remove" => ctx.ext = String::new(),
        "add" => {
            if !value.is_empty() {
                ctx.ext = value;
            }
        }
        "toggle" => {
            if ctx.ext.eq_ignore_ascii_case(&value) {
                ctx.ext = String::new();
            } else {
                ctx.ext = value;
            }
        }
        _ => {
            if !value.is_empty() {
                ctx.ext = value;
            }
        }
    }
    Ok(())
}

fn apply_clear(ctx: &mut RuleContext, rule: &ClearRule) -> Result<(), String> {
    let classes = rule.classes.clone();
    let custom = rule.custom.clone();
    let range = rule.unicode_range.clone();
    let position = rule.position.as_str();
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        let hit = |ch: char| -> bool {
            if classes.iter().any(|c| c == "latin") && ch.is_ascii_alphabetic() {
                return true;
            }
            if classes.iter().any(|c| c == "digits") && ch.is_ascii_digit() {
                return true;
            }
            if classes.iter().any(|c| c == "symbols") && !ch.is_alphanumeric() && !ch.is_whitespace() {
                return true;
            }
            if classes.iter().any(|c| c == "brackets")
                && matches!(ch, '(' | ')' | '[' | ']' | '{' | '}' | '【' | '】' | '《' | '》' | '「' | '」' | '『' | '』')
            {
                return true;
            }
            if classes.iter().any(|c| c == "custom") && !custom.is_empty() && custom.contains(ch) {
                return true;
            }
            if classes.iter().any(|c| c == "unicode") {
                if let Some((lo, hi)) = parse_unicode_range(&range) {
                    let code = ch as u32;
                    if code >= lo && code <= hi {
                        return true;
                    }
                }
            }
            false
        };
        Ok(match position {
            "start" => {
                // 只清除开头连续的命中字符。
                let stripped: String = value.chars().take_while(|c| hit(*c)).collect();
                if stripped.is_empty() {
                    value.to_string()
                } else {
                    value[stripped.len()..].to_string()
                }
            }
            "trailing" => {
                let stripped: String = value.chars().rev().take_while(|c| hit(*c)).collect();
                if stripped.is_empty() {
                    value.to_string()
                } else {
                    value[..value.len() - stripped.len()].to_string()
                }
            }
            _ => value.chars().filter(|c| !hit(*c)).collect(),
        })
    })
}

fn parse_unicode_range(text: &str) -> Option<(u32, u32)> {
    let text = text.trim().replace("..", "-");
    if text.is_empty() {
        return None;
    }
    let mut parts = text.splitn(2, '-');
    let lo = parts.next()?.trim().trim_start_matches("U+").trim_start_matches("u+");
    let hi = parts.next().unwrap_or(lo).trim().trim_start_matches("U+").trim_start_matches("u+");
    let lo = u32::from_str_radix(lo, 16).ok()?;
    let hi = u32::from_str_radix(hi, 16).ok()?;
    Some((lo, hi))
}

fn apply_case(ctx: &mut RuleContext, rule: &CaseRule) -> Result<(), String> {
    let mode = rule.mode.as_str();
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        Ok(match mode {
            "upper" => value.to_uppercase(),
            "lower" => value.to_lowercase(),
            "title" => script::title_case(value),
            "camel" => camel_case(value),
            "sentence" => sentence_case(value),
            "toggle" => toggle_case(value),
            "alternating" => alternating_case(value),
            _ => value.to_string(),
        })
    })
}

fn camel_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut upper = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            if upper {
                out.extend(ch.to_uppercase());
                upper = false;
            } else {
                out.extend(ch.to_lowercase());
            }
        } else {
            upper = true;
        }
    }
    out
}

fn sentence_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start = true;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            if start {
                out.extend(ch.to_uppercase());
                start = false;
            } else {
                out.extend(ch.to_lowercase());
            }
        } else {
            out.push(ch);
            if matches!(ch, '.' | '!' | '?' | '。' | '！' | '？') {
                start = true;
            }
        }
    }
    out
}

fn toggle_case(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_uppercase() {
                c.to_lowercase().next().unwrap_or(c)
            } else if c.is_lowercase() {
                c.to_uppercase().next().unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

fn alternating_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut upper = true;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            if upper {
                out.extend(ch.to_uppercase());
            } else {
                out.extend(ch.to_lowercase());
            }
            upper = !upper;
        } else {
            out.push(ch);
        }
    }
    out
}

fn apply_sequence(ctx: &mut RuleContext, rule: &SequenceRule) -> Result<(), String> {
    let number = rule.start + rule.step * (ctx.group_seq as i64 - 1);
    let mut text = number.to_string();
    if rule.digits > 0 {
        let negative = text.starts_with('-');
        let digits = text.trim_start_matches('-');
        let padded = format!("{:0>width$}", digits, width = rule.digits as usize);
        text = if negative { format!("-{padded}") } else { padded };
    }
    let separator = rule.separator.as_str();
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        Ok(if rule.position == "suffix" {
            format!("{value}{separator}{text}")
        } else {
            format!("{text}{separator}{value}")
        })
    })
}

fn apply_randomize(ctx: &mut RuleContext, rule: &RandomRule) -> Result<(), String> {
    if rule.length == 0 {
        return Ok(());
    }
    let charset = match rule.charset.as_str() {
        "digits" => "0123456789".to_string(),
        "letters" => "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ".to_string(),
        "alnum" => "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".to_string(),
        "custom" => rule.custom.clone(),
        _ => "abcdefghijklmnopqrstuvwxyz0123456789".to_string(),
    };
    if charset.is_empty() {
        return Err("随机化字符集为空".into());
    }
    // 用「原文件名 + 序号」派生种子，保证预览与执行结果一致。
    let seed = seed_from(&format!("{}#{}", ctx.original, ctx.seq));
    let mut state = seed | 1;
    let chars: Vec<char> = charset.chars().collect();
    let mut token = String::with_capacity(rule.length);
    for _ in 0..rule.length {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        token.push(chars[(state as usize) % chars.len()]);
    }
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        Ok(if rule.position == "suffix" {
            format!("{value}{token}")
        } else {
            format!("{token}{value}")
        })
    })
}

/// 由字符串派生一个稳定的 64 位种子。
fn seed_from(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn apply_pad(ctx: &mut RuleContext, rule: &PadRule) -> Result<(), String> {
    if rule.length == 0 {
        return Ok(());
    }
    let fill = rule.fill.chars().next().unwrap_or('0');
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        Ok(match rule.target.as_str() {
            "number" => pad_numbers(value, rule.length, fill, rule.mode.as_str()),
            _ => {
                let len = value.chars().count();
                if len >= rule.length {
                    value.to_string()
                } else if rule.mode == "left" {
                    let mut out: String = std::iter::repeat(fill).take(rule.length - len).collect();
                    out.push_str(value);
                    out
                } else {
                    let mut out = value.to_string();
                    out.extend(std::iter::repeat(fill).take(rule.length - len));
                    out
                }
            }
        })
    })
}

/// 只给文本里的数字段补零。
fn pad_numbers(text: &str, width: usize, fill: char, mode: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let digits: String = chars[start..i].iter().collect();
            let trimmed = digits.trim_start_matches('0');
            let pad = width.saturating_sub(trimmed.len());
            if mode == "left" {
                out.extend(std::iter::repeat(fill).take(pad));
                out.push_str(trimmed);
            } else {
                out.push_str(trimmed);
                out.extend(std::iter::repeat(fill).take(pad));
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn apply_cleanup(ctx: &mut RuleContext, rule: &CleanupRule) -> Result<(), String> {
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        let mut text = value.to_string();
        if rule.remove_brackets {
            text = remove_bracket_contents(&text);
        }
        if rule.spaces_to_underscores {
            text = text.replace(' ', "_");
        }
        if rule.collapse_spaces {
            text = collapse_spaces(&text);
        }
        if rule.trim_spaces {
            text = text.trim().to_string();
        }
        if rule.remove_emoji {
            text = text.chars().filter(|c| !is_emoji(*c)).collect();
        }
        if rule.remove_combining {
            text = text
                .chars()
                .filter(|c| !matches!(*c, '\u{0300}'..='\u{036F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{20D0}'..='\u{20FF}' | '\u{FE20}'..='\u{FE2F}'))
                .collect();
        }
        if rule.space_before_caps {
            text = space_before_caps(&text);
        }
        if rule.share_point_safe {
            text = text
                .chars()
                .map(|c| if matches!(c, '"' | '*' | ':' | '<' | '>' | '?' | '|' | '\\' | '/' | '#' | '%') { '_' } else { c })
                .collect();
        }
        Ok(text)
    })
}

/// 移除成对括号及其中的内容。
fn remove_bracket_contents(text: &str) -> String {
    let pairs: [(char, char); 6] = [
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('【', '】'),
        ('《', '》'),
        ('「', '」'),
    ];
    let mut out = String::with_capacity(text.len());
    let mut skip_until: Option<char> = None;
    for ch in text.chars() {
        if let Some(close) = skip_until {
            if ch == close {
                skip_until = None;
            }
            continue;
        }
        if let Some((_, close)) = pairs.iter().find(|(open, _)| *open == ch) {
            skip_until = Some(*close);
            continue;
        }
        out.push(ch);
    }
    out
}

fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    out
}

/// 近似判断 emoji（含表情符号区与扩展区）。
fn is_emoji(ch: char) -> bool {
    let code = ch as u32;
    (0x1F300..=0x1FAFF).contains(&code)
        || (0x2600..=0x27BF).contains(&code)
        || (0x1F000..=0x1F2FF).contains(&code)
        || (0xFE00..=0xFE0F).contains(&code)
        || (0x1F1E6..=0x1F1FF).contains(&code)
}

/// 在大写字母前插入空格（camelCase → Camel Case）。
fn space_before_caps(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    let chars: Vec<char> = text.chars().collect();
    for (index, ch) in chars.iter().enumerate() {
        if index > 0 && ch.is_uppercase() {
            let prev = chars[index - 1];
            let next = chars.get(index + 1).copied();
            let word_start = prev.is_lowercase() || prev.is_numeric()
                || (prev.is_uppercase() && next.map(|c| c.is_lowercase()).unwrap_or(false));
            if word_start {
                out.push(' ');
            }
        }
        out.push(*ch);
    }
    out
}

fn apply_transliterate(ctx: &mut RuleContext, rule: &TransliterateRule) -> Result<(), String> {
    let mode = rule.mode.as_str();
    let separator = if rule.separator.is_empty() { "-" } else { rule.separator.as_str() };
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        Ok(match mode {
            "pinyin" => translit::to_pinyin(value, separator),
            "romaji" => translit::to_romaji(value),
            "korean" => translit::to_korean_roman(value),
            _ => translit::transliterate(value, separator),
        })
    })
}

fn apply_date_format(ctx: &mut RuleContext, rule: &DateFormatRule) -> Result<(), String> {
    let timestamp = ctx.date_of(&rule.source);
    if timestamp == 0 {
        return Ok(());
    }
    let text = format_date(timestamp, &rule.pattern);
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        Ok(match rule.position.as_str() {
            "suffix" => format!("{value}{text}"),
            "replace" => text.clone(),
            _ => format!("{text}{value}"),
        })
    })
}

fn apply_regex(ctx: &mut RuleContext, rule: &RegexRule) -> Result<(), String> {
    if rule.pattern.is_empty() {
        return Ok(());
    }
    let re = regex::Regex::new(&rule.pattern).map_err(|e| format!("正则无效：{e}"))?;
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| Ok(re.replace_all(value, rule.replacement.as_str()).into_owned()))
}

fn apply_script(ctx: &mut RuleContext, rule: &ScriptRule) -> Result<(), String> {
    if rule.code.trim().is_empty() {
        return Ok(());
    }
    let vars = CtxVars { ctx };
    let text = script::expand(&rule.code, &vars)?;
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |_| Ok(text.clone()))
}

fn apply_user_input(ctx: &mut RuleContext, rule: &UserInputRule) -> Result<(), String> {
    // 按批次顺序取用户输入；数量不足时保持原名。
    let Some(value) = rule.values.get(ctx.seq.saturating_sub(1)) else {
        return Ok(());
    };
    let value = value.trim();
    if value.is_empty() {
        return Ok(());
    }
    ctx.stem = value.to_string();
    Ok(())
}

fn apply_mapping(ctx: &mut RuleContext, rule: &MappingRule) -> Result<(), String> {
    if rule.pairs.is_empty() {
        return Ok(());
    }
    // 最长匹配优先，避免 "a" 抢先命中 "abc"。
    let mut pairs = rule.pairs.clone();
    pairs.sort_by(|a, b| b.from.chars().count().cmp(&a.from.chars().count()));
    let scope = rule.scope.as_str();
    with_scope(ctx, scope, |value| {
        let mut out = value.to_string();
        for pair in &pairs {
            if pair.from.is_empty() {
                continue;
            }
            out = if pair.ignore_case {
                replace_ignore_case(&out, &pair.from, &pair.to)
            } else {
                out.replace(&pair.from, &pair.to)
            };
        }
        Ok(out)
    })
}

/// 不区分大小写的字面量替换。
fn replace_ignore_case(text: &str, find: &str, replace: &str) -> String {
    if find.is_empty() {
        return text.to_string();
    }
    // 交给正则引擎，避免小写化后长度变化导致字节切片切在字符中间。
    let escaped = regex::escape(find);
    let Ok(re) = regex::RegexBuilder::new(&escaped).case_insensitive(true).build() else {
        return text.to_string();
    };
    // NoExpand：替换值按字面量处理，`$1` 不会被当成捕获组。
    re.replace_all(text, regex::NoExpand(replace)).into_owned()
}

// ---------------------------------------------------------------- 工具函数

/// 拆分主干与扩展名。
pub fn split_name(name: &str) -> (String, String) {
    match name.rfind('.') {
        Some(at) if at > 0 && at < name.len() - 1 => (name[..at].to_string(), name[at + 1..].to_string()),
        _ => (name.to_string(), String::new()),
    }
}

/// 时间格式化（chrono 格式串）。
pub fn format_date(timestamp: u64, pattern: &str) -> String {
    chrono::DateTime::from_timestamp(timestamp as i64, 0)
        .map(|d| d.format(pattern).to_string())
        .unwrap_or_default()
}

/// 计算分组键（供序号规则使用）。
pub fn group_key_for(ctx: &RuleContext, group_by: &str) -> String {
    match group_by {
        "ext" => ctx.ext.to_lowercase(),
        "date" => format_date(ctx.modified, "%Y%m%d"),
        "parent" => ctx.parent.to_lowercase(),
        other => {
            if let Some(prefix) = other.strip_prefix("prefix:") {
                let prefix = prefix.to_lowercase();
                ctx.stem
                    .to_lowercase()
                    .strip_prefix(&prefix)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| ctx.stem.to_lowercase())
            } else {
                String::new()
            }
        }
    }
}

/// 变量表（供前端展示「当前可用变量」）。
pub fn variable_catalog() -> Vec<(&'static str, &'static str)> {
    vec![
        ("name", "当前文件名"),
        ("stem", "不含扩展名的名称"),
        ("ext", "扩展名"),
        ("original", "原始文件名"),
        ("index", "批次序号"),
        ("group_index", "分组内序号"),
        ("parent", "父目录名"),
        ("size", "文件大小（字节）"),
        ("date", "修改日期"),
        ("created", "创建日期"),
        ("accessed", "访问日期"),
        ("meta:title", "内嵌标题元数据"),
        ("meta:artist", "内嵌艺术家元数据"),
        ("meta:album", "内嵌专辑元数据"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(name: &str) -> RuleContext {
        let (stem, ext) = split_name(name);
        RuleContext {
            original: name.to_string(),
            stem,
            ext,
            seq: 1,
            group_seq: 1,
            ..Default::default()
        }
    }

    fn run(name: &str, rules: Vec<RuleItem>) -> String {
        let mut context = ctx(name);
        apply_chain(&mut context, &rules).unwrap()
    }

    fn item(rule: RenameRule) -> RuleItem {
        RuleItem { enabled: true, rule }
    }

    #[test]
    fn split_name_handles_dotfiles() {
        assert_eq!(split_name("a.txt"), ("a".into(), "txt".into()));
        assert_eq!(split_name(".gitignore"), (".gitignore".into(), String::new()));
        assert_eq!(split_name("noext"), ("noext".into(), String::new()));
    }

    #[test]
    fn replace_rule_changes_stem() {
        let rules = vec![item(RenameRule::Replace(ReplaceRule {
            find: "old".into(),
            replace: "new".into(),
            ..Default::default()
        }))];
        assert_eq!(run("old-book.mp3", rules), "new-book.mp3");
    }

    #[test]
    fn replace_rule_ignores_case_when_asked() {
        let rules = vec![item(RenameRule::Replace(ReplaceRule {
            find: "ABC".into(),
            replace: "X".into(),
            ignore_case: true,
            ..Default::default()
        }))];
        assert_eq!(run("abc-file.mp3", rules), "X-file.mp3");
    }

    #[test]
    fn insert_rule_supports_positions() {
        let prefix = vec![item(RenameRule::Insert(InsertRule {
            text: "PRE ".into(),
            position: "prefix".into(),
            ..Default::default()
        }))];
        assert_eq!(run("a.mp3", prefix), "PRE a.mp3");

        let suffix = vec![item(RenameRule::Insert(InsertRule {
            text: " POST".into(),
            position: "suffix".into(),
            ..Default::default()
        }))];
        assert_eq!(run("a.mp3", suffix), "a POST.mp3");
    }

    #[test]
    fn insert_rule_expands_variables() {
        let rules = vec![item(RenameRule::Insert(InsertRule {
            text: "{index:3} ".into(),
            position: "prefix".into(),
            ..Default::default()
        }))];
        assert_eq!(run("a.mp3", rules), "001 a.mp3");
    }

    #[test]
    fn delete_rule_removes_range() {
        let rules = vec![item(RenameRule::Delete(DeleteRule {
            start: "[".into(),
            end: "]".into(),
            ..Default::default()
        }))];
        assert_eq!(run("book [draft].epub", rules), "book .epub");
    }

    #[test]
    fn remove_rule_deletes_all_matches() {
        let rules = vec![item(RenameRule::Remove(RemoveRule {
            pattern: "x".into(),
            ..Default::default()
        }))];
        assert_eq!(run("xaxbx.mp3", rules), "ab.mp3");
    }

    #[test]
    fn remove_rule_whole_word_only() {
        let rules = vec![item(RenameRule::Remove(RemoveRule {
            pattern: "ab".into(),
            whole_word: true,
            ..Default::default()
        }))];
        // 「ab」是独立单词会被删掉；「cab」里的 ab 属于词内，不动。
        assert_eq!(run("ab cab.mp3", rules), " cab.mp3");
    }

    #[test]
    fn reorder_rule_swaps_segments() {
        let rules = vec![item(RenameRule::Reorder(ReorderRule {
            separator: "-".into(),
            template: "$3 $1 $2".into(),
            ..Default::default()
        }))];
        assert_eq!(run("a-b-c.mp3", rules), "c a b.mp3");
    }

    #[test]
    fn extension_rule_handles_actions() {
        let remove = vec![item(RenameRule::Extension(ExtensionRule {
            action: "remove".into(),
            ..Default::default()
        }))];
        assert_eq!(run("a.txt", remove), "a");

        let change = vec![item(RenameRule::Extension(ExtensionRule {
            action: "change".into(),
            value: "epub".into(),
            ..Default::default()
        }))];
        assert_eq!(run("a.txt", change), "a.epub");
    }

    #[test]
    fn clear_rule_removes_digits() {
        let rules = vec![item(RenameRule::Clear(ClearRule {
            classes: vec!["digits".into()],
            ..Default::default()
        }))];
        assert_eq!(run("vol123.mp3", rules), "vol.mp3");
    }

    #[test]
    fn case_rule_modes() {
        let upper = vec![item(RenameRule::Case(CaseRule { mode: "upper".into(), ..Default::default() }))];
        assert_eq!(run("hello.mp3", upper), "HELLO.mp3");
        let title = vec![item(RenameRule::Case(CaseRule { mode: "title".into(), ..Default::default() }))];
        assert_eq!(run("hello world.mp3", title), "Hello World.mp3");
    }

    #[test]
    fn sequence_rule_numbers_files() {
        let rules = vec![item(RenameRule::Sequence(SequenceRule {
            start: 1,
            step: 1,
            digits: 3,
            position: "prefix".into(),
            separator: " - ".into(),
            ..Default::default()
        }))];
        assert_eq!(run("a.mp3", rules), "001 - a.mp3");
    }

    #[test]
    fn randomize_is_deterministic() {
        let rules = vec![item(RenameRule::Randomize(RandomRule {
            length: 6,
            charset: "alnum".into(),
            position: "suffix".into(),
            ..Default::default()
        }))];
        let first = run("a.mp3", rules.clone());
        let second = run("a.mp3", rules);
        assert_eq!(first, second);
        assert_eq!(first.len(), "a.mp3".len() + 6);
    }

    #[test]
    fn pad_rule_zero_fills() {
        let rules = vec![item(RenameRule::Pad(PadRule {
            length: 5,
            fill: "0".into(),
            mode: "left".into(),
            target: "whole".into(),
            scope: "stem".into(),
        }))];
        assert_eq!(run("12.mp3", rules), "00012.mp3");
    }

    #[test]
    fn cleanup_rule_removes_brackets() {
        let rules = vec![item(RenameRule::Cleanup(CleanupRule {
            remove_brackets: true,
            ..Default::default()
        }))];
        assert_eq!(run("Book (2020).epub", rules), "Book .epub");
    }

    #[test]
    fn transliterate_rule_converts_chinese() {
        let rules = vec![item(RenameRule::Transliterate(TransliterateRule {
            mode: "pinyin".into(),
            separator: "-".into(),
            ..Default::default()
        }))];
        assert_eq!(run("中文.mp3", rules), "zhong-wen.mp3");
    }

    #[test]
    fn date_format_rule_prefixes_date() {
        let mut context = ctx("a.mp3");
        context.modified = 1_700_000_000;
        let rules = vec![item(RenameRule::DateFormat(DateFormatRule {
            pattern: "%Y%m%d".into(),
            source: "modified".into(),
            position: "prefix".into(),
            ..Default::default()
        }))];
        apply_chain(&mut context, &rules).unwrap();
        assert_eq!(context.stem, "20231114a");
    }

    #[test]
    fn regex_rule_replaces_with_groups() {
        let rules = vec![item(RenameRule::Regex(RegexRule {
            pattern: r"(\d+)".into(),
            replacement: "N$1".into(),
            ..Default::default()
        }))];
        assert_eq!(run("a123.mp3", rules), "aN123.mp3");
    }

    #[test]
    fn script_rule_builds_template() {
        let rules = vec![item(RenameRule::Script(ScriptRule {
            code: "{index} - {upper(stem)}".into(),
            ..Default::default()
        }))];
        assert_eq!(run("book.mp3", rules), "1 - BOOK.mp3");
    }

    #[test]
    fn user_input_rule_applies_in_order() {
        let rules = vec![item(RenameRule::UserInput(UserInputRule {
            values: vec!["第一".into(), "第二".into()],
        }))];
        assert_eq!(run("a.mp3", rules), "第一.mp3");
    }

    #[test]
    fn mapping_rule_prefers_longest_match() {
        let rules = vec![item(RenameRule::Mapping(MappingRule {
            pairs: vec![
                MappingPair { from: "ab".into(), to: "X".into(), ignore_case: false },
                MappingPair { from: "abc".into(), to: "Y".into(), ignore_case: false },
            ],
            ..Default::default()
        }))];
        assert_eq!(run("abc.mp3", rules), "Y.mp3");
    }

    #[test]
    fn disabled_rules_are_skipped() {
        let rules = vec![RuleItem {
            enabled: false,
            rule: RenameRule::Replace(ReplaceRule {
                find: "a".into(),
                replace: "b".into(),
                ..Default::default()
            }),
        }];
        assert_eq!(run("a.mp3", rules), "a.mp3");
    }

    #[test]
    fn rule_chain_applies_in_order() {
        let rules = vec![
            item(RenameRule::Replace(ReplaceRule {
                find: "-".into(),
                replace: "_".into(),
                ..Default::default()
            })),
            item(RenameRule::Case(CaseRule { mode: "upper".into(), ..Default::default() })),
        ];
        // 先替换再转大写 → MY_FILE；若顺序颠倒会得到 MY-FILE。
        assert_eq!(run("my-file.mp3", rules), "MY_FILE.mp3");
    }

    #[test]
    fn delete_rule_blank_start_or_end_means_beginning_or_end() {
        let until = vec![item(RenameRule::Delete(DeleteRule {
            start: String::new(),
            end: "]".into(),
            ..Default::default()
        }))];
        assert_eq!(run("[book] title.epub", until), " title.epub");

        let from = vec![item(RenameRule::Delete(DeleteRule {
            start: " - ".into(),
            end: String::new(),
            ..Default::default()
        }))];
        assert_eq!(run("book - draft v2.epub", from), "book.epub");

        let none = vec![item(RenameRule::Delete(DeleteRule::default()))];
        assert_eq!(run("book.epub", none), "book.epub");

        let first = vec![item(RenameRule::Delete(DeleteRule {
            start: String::new(),
            end: "]".into(),
            occurrence: "first".into(),
            ..Default::default()
        }))];
        assert_eq!(run("[a]b]c.txt", first), "b]c.txt");
        let last = vec![item(RenameRule::Delete(DeleteRule {
            start: String::new(),
            end: "]".into(),
            occurrence: "last".into(),
            ..Default::default()
        }))];
        assert_eq!(run("[a]b]c.txt", last), "c.txt");
    }

    #[test]
    fn reorder_rule_handles_trailing_or_lone_dollar() {
        let rules = vec![item(RenameRule::Reorder(ReorderRule {
            separator: "-".into(),
            template: "$1 $".into(),
            ..Default::default()
        }))];
        assert_eq!(run("a-b.mp3", rules), "a $.mp3");
        let lone = vec![item(RenameRule::Reorder(ReorderRule {
            separator: "-".into(),
            template: "$".into(),
            ..Default::default()
        }))];
        assert_eq!(run("a-b.mp3", lone), "$.mp3");
    }

    #[test]
    fn replace_rule_expands_variables_in_replacement() {
        let rules = vec![item(RenameRule::Replace(ReplaceRule {
            find: "x".into(),
            replace: "_{index:3}_".into(),
            ..Default::default()
        }))];
        assert_eq!(run("axb.mp3", rules), "a_001_b.mp3");
    }

    #[test]
    fn sentence_case_keeps_single_capital() {
        let rules = vec![item(RenameRule::Case(CaseRule {
            mode: "sentence".into(),
            ..Default::default()
        }))];
        assert_eq!(run("HELLO WORLD. AGAIN.epub", rules), "Hello world. Again.epub");
    }
}
