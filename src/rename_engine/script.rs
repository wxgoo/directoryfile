//! 微型表达式求值器：支撑「脚本」规则与 `{变量}` 展开。
//!
//! 语法（写在 `{}` 里，或整串作为脚本代码）：
//! - 变量：`{name}`、`{ext}`、`{index}`、`{parent}`、`{size}`、`{date}`
//! - 元数据：`{meta:title}`、`{meta:artist}`
//! - 函数：`{upper(stem)}`、`{left(name,3)}`、`{replace(stem,'a','b')}`
//! - 字面量：`'...'`、`"..."`
//! - 带参变量：`{date:%Y%m%d}`、`{index:3}`（3 表示补零位数）

/// 变量来源：由调用方提供实际取值。
pub trait VarSource {
    fn var(&self, name: &str) -> Option<String>;
    /// 形如 `meta:title` 的复合键。
    #[allow(dead_code)]
    fn meta(&self, key: &str) -> Option<String> {
        let _ = key;
        None
    }
    /// 形如 `date:%Y` 的带参变量；`arg` 是格式串。
    #[allow(dead_code)]
    fn dated(&self, name: &str, _arg: &str) -> Option<String> {
        let _ = name;
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Literal(String),
    Var(String),
    /// `name:arg`，例如 `date:%Y%m%d`
    VarArg(String, String),
    Call(String, Vec<Expr>),
}

struct Parser<'a> {
    chars: Vec<char>,
    pos: usize,
    source: &'a str,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str) -> Self {
        Parser { chars: source.chars().collect(), pos: 0, source }
    }

    fn error(&self, message: &str) -> String {
        format!("表达式无效（{message}）：{}", self.source)
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_whitespace()) {
            self.pos += 1;
        }
    }

    fn parse_expr(&mut self, stop_at_comma: bool) -> Result<Expr, String> {
        self.skip_ws();
        match self.peek() {
            Some('\'') | Some('"') => {
                let quote = self.peek().unwrap();
                self.pos += 1;
                let mut text = String::new();
                while let Some(c) = self.peek() {
                    if c == quote {
                        self.pos += 1;
                        break;
                    }
                    text.push(c);
                    self.pos += 1;
                }
                Ok(Expr::Literal(text))
            }
            Some(c) if is_ident_start(c) => {
                let name = self.read_ident();
                match self.peek() {
                    Some('(') => {
                        self.pos += 1;
                        let mut args = vec![];
                        loop {
                            self.skip_ws();
                            if self.peek() == Some(')') {
                                self.pos += 1;
                                break;
                            }
                            args.push(self.parse_expr(true)?);
                            self.skip_ws();
                            match self.peek() {
                                Some(',') => {
                                    self.pos += 1;
                                }
                                Some(')') => {
                                    self.pos += 1;
                                    break;
                                }
                                None => return Err(self.error("括号未闭合")),
                                _ => return Err(self.error("参数之间缺少逗号")),
                            }
                        }
                        Ok(Expr::Call(name, args))
                    }
                    Some(':') => {
                        self.pos += 1;
                        let arg = self.read_raw_arg(stop_at_comma);
                        Ok(Expr::VarArg(name, arg))
                    }
                    _ => Ok(Expr::Var(name)),
                }
            }
            Some(c) if c.is_ascii_digit() => {
                let mut text = String::new();
                while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                    text.push(c);
                    self.pos += 1;
                }
                Ok(Expr::Literal(text))
            }
            _ => Err(self.error("无法识别的表达式")),
        }
    }

    fn read_ident(&mut self) -> String {
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if is_ident_char(c) {
                name.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        name
    }

    /// 读取 `:` 之后的原始参数（到逗号、右括号或结尾）。
    fn read_raw_arg(&mut self, stop_at_comma: bool) -> String {
        let mut arg = String::new();
        while let Some(c) = self.peek() {
            if stop_at_comma && c == ',' {
                break;
            }
            if c == ')' {
                break;
            }
            arg.push(c);
            self.pos += 1;
        }
        arg.trim().to_string()
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// 解析一段表达式文本（不含外层 `{}`）。
pub fn parse(source: &str) -> Result<Expr, String> {
    let mut parser = Parser::new(source);
    let expr = parser.parse_expr(false)?;
    parser.skip_ws();
    if parser.pos < parser.chars.len() {
        return Err(parser.error("表达式尾部有多余内容"));
    }
    Ok(expr)
}

/// 求值。
pub fn eval(expr: &Expr, vars: &dyn VarSource) -> Result<String, String> {
    match expr {
        Expr::Literal(text) => Ok(text.clone()),
        Expr::Var(name) => vars.var(name).ok_or_else(|| format!("未知变量：{name}")),
        Expr::VarArg(name, arg) => {
            if let Some(value) = vars.dated(name, arg) {
                return Ok(value);
            }
            // `meta:title` 这类：走元数据键表。
            if name == "meta" {
                if let Some(value) = vars.meta(arg) {
                    return Ok(value);
                }
                return Err(format!("未知元数据字段：{arg}"));
            }
            // `index:3` 这类：把数值补到指定位数。
            if name == "index" {
                if let Ok(width) = arg.parse::<usize>() {
                    let current = vars.var("index").unwrap_or_default();
                    let trimmed = current.trim_start_matches('0');
                    let padded = format!("{}{}", "0".repeat(width.saturating_sub(trimmed.len())), trimmed);
                    return Ok(padded);
                }
            }
            vars.var(name).ok_or_else(|| format!("未知变量：{name}"))
        }
        Expr::Call(name, args) => {
            let mut values = vec![];
            for arg in args {
                values.push(eval(arg, vars)?);
            }
            call(name, &values)
        }
    }
}

fn call(name: &str, args: &[String]) -> Result<String, String> {
    let first = args.first().cloned().unwrap_or_default();
    match name {
        "upper" => Ok(first.to_uppercase()),
        "lower" => Ok(first.to_lowercase()),
        "title" => Ok(title_case(&first)),
        "trim" => Ok(first.trim().to_string()),
        "len" => Ok(first.chars().count().to_string()),
        "left" => {
            let count = args.get(1).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            Ok(first.chars().take(count).collect())
        }
        "right" => {
            let count = args.get(1).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            let chars: Vec<char> = first.chars().collect();
            let start = chars.len().saturating_sub(count);
            Ok(chars[start..].iter().collect())
        }
        "mid" => {
            let start = args.get(1).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1);
            let len = args.get(2).and_then(|v| v.parse::<usize>().ok()).unwrap_or(usize::MAX);
            Ok(first.chars().skip(start).take(len).collect())
        }
        "replace" => {
            let from = args.get(1).cloned().unwrap_or_default();
            let to = args.get(2).cloned().unwrap_or_default();
            if from.is_empty() {
                return Ok(first);
            }
            Ok(first.replace(&from, &to))
        }
        "reverse" => Ok(first.chars().rev().collect()),
        "pad" | "padleft" => {
            let width = args.get(1).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            let fill = args.get(2).cloned().unwrap_or_else(|| "0".to_string());
            let fill_char = fill.chars().next().unwrap_or('0');
            let len = first.chars().count();
            if len >= width {
                return Ok(first);
            }
            let mut out = first;
            while out.chars().count() < width {
                if name == "padleft" {
                    out.insert(0, fill_char);
                } else {
                    out.push(fill_char);
                }
            }
            Ok(out)
        }
        "pinyin" => Ok(super::translit::to_pinyin(&first, "-")),
        "roman" => Ok(super::translit::to_romaji(&first)),
        "korean" => Ok(super::translit::to_korean_roman(&first)),
        "add" => {
            let a = args.first().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            let b = args.get(1).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            Ok((a + b).to_string())
        }
        "sub" => {
            let a = args.first().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            let b = args.get(1).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            Ok((a - b).to_string())
        }
        "num" => {
            let value = first.trim().parse::<f64>().unwrap_or(0.0);
            Ok(format!("{value}"))
        }
        // 回退值：第一个参数为空（或只有空白）时取第二个参数，常用于缺失标签时的模板。
        "default" | "ifempty" | "fallback" => Ok(if first.trim().is_empty() {
            args.get(1).cloned().unwrap_or_default()
        } else {
            first
        }),
        _ => Err(format!("未知函数：{name}")),
    }
}

/// 英文标题式：每个单词首字母大写。
pub fn title_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut boundary = true;
    for ch in text.chars() {
        if boundary && ch.is_alphabetic() {
            out.extend(ch.to_uppercase());
            boundary = false;
        } else {
            out.push(ch);
            if !ch.is_alphanumeric() {
                boundary = true;
            }
        }
    }
    out
}

/// 展开文本里的 `{...}` 占位符；`{}` 内部是表达式。
pub fn expand(text: &str, vars: &dyn VarSource) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '{' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        // 找到配对的 '}'（支持嵌套）
        let mut depth = 0;
        let mut end = None;
        for (offset, ch) in chars.iter().enumerate().skip(i) {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(offset);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            // 未闭合的花括号按字面量处理。
            out.push('{');
            i += 1;
            continue;
        };
        let inner: String = chars[i + 1..end].iter().collect();
        if inner.trim().is_empty() {
            out.push('{');
            out.push('}');
            i = end + 1;
            continue;
        }
        let expr = parse(&inner)?;
        out.push_str(&eval(&expr, vars)?);
        i = end + 1;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Vars(HashMap<String, String>);

    impl VarSource for Vars {
        fn var(&self, name: &str) -> Option<String> {
            self.0.get(name).cloned()
        }
        fn meta(&self, key: &str) -> Option<String> {
            self.0.get(&format!("meta:{key}")).cloned()
        }
    }

    fn vars() -> Vars {
        let mut map = HashMap::new();
        map.insert("name".to_string(), "hello world".to_string());
        map.insert("ext".to_string(), "mp3".to_string());
        map.insert("index".to_string(), "7".to_string());
        map.insert("meta:title".to_string(), "Song".to_string());
        Vars(map)
    }

    #[test]
    fn parses_variables_and_calls() {
        let vars = vars();
        assert_eq!(expand("{name}", &vars).unwrap(), "hello world");
        assert_eq!(expand("{upper(name)}", &vars).unwrap(), "HELLO WORLD");
        assert_eq!(expand("{left(name,5)}", &vars).unwrap(), "hello");
        assert_eq!(expand("{meta:title}", &vars).unwrap(), "Song");
        assert_eq!(expand("{index:3}", &vars).unwrap(), "007");
    }

    #[test]
    fn supports_nested_expressions() {
        let vars = vars();
        assert_eq!(expand("{upper(left(name,5))}", &vars).unwrap(), "HELLO");
    }

    #[test]
    fn keeps_literal_text_around_placeholders() {
        let vars = vars();
        assert_eq!(expand("第{index}集 - {name}", &vars).unwrap(), "第7集 - hello world");
    }

    #[test]
    fn rejects_unknown_function() {
        let vars = vars();
        assert!(expand("{nope(name)}", &vars).is_err());
    }

    #[test]
    fn default_function_falls_back_on_empty_first_arg() {
        let vars = vars();
        assert_eq!(expand("{default('', 'fallback')}", &vars).unwrap(), "fallback");
        assert_eq!(expand("{default(meta:title, 'none')}", &vars).unwrap(), "Song");
        assert_eq!(expand("{default(name, 'none')}", &vars).unwrap(), "hello world");
    }
}
