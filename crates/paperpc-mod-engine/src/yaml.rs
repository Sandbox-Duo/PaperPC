//! Parser/emissor YAML mínimo para manifestos de mods e definições Windhawk.
//!
//! Suporta o subconjunto usado pelos mods: mapas, sequências, escalares
//! (strings com aspas, inteiros, floats, booleanos, null) e comentários.

use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq)]
pub enum Yaml {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Seq(Vec<Yaml>),
    Map(Vec<(String, Yaml)>),
}

impl Yaml {
    pub fn get(&self, key: &str) -> Option<&Yaml> {
        match self {
            Self::Map(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            Self::Float(value) => Some(*value as i64),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_seq(&self) -> Option<&[Yaml]> {
        match self {
            Self::Seq(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_map(&self) -> Option<&[(String, Yaml)]> {
        match self {
            Self::Map(entries) => Some(entries),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
struct Line {
    indent: usize,
    text: String,
}

fn strip_comment(text: &str) -> String {
    let mut result = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let chars: Vec<char> = text.chars().collect();
    for (index, ch) in chars.iter().copied().enumerate() {
        if let Some(active) = quote {
            result.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' && active == '"' {
                escaped = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            result.push(ch);
        } else if ch == '#' && (index == 0 || chars[index - 1].is_whitespace()) {
            break;
        } else {
            result.push(ch);
        }
    }
    result.trim_end().to_owned()
}

fn preprocess(text: &str) -> Result<Vec<Line>, String> {
    let mut lines = Vec::new();
    for (number, raw) in text.lines().enumerate() {
        if raw.trim().is_empty() || raw.trim_start().starts_with('#') {
            continue;
        }
        let without_comment = strip_comment(raw.trim_end());
        if without_comment.trim().is_empty() {
            continue;
        }
        let indent = without_comment.len() - without_comment.trim_start_matches(' ').len();
        if without_comment[..indent].contains('\t') {
            return Err(format!("linha {}: indentação com tab inválida", number + 1));
        }
        let content = without_comment[indent..].trim_end().to_owned();
        if content.contains('\t') {
            return Err(format!("linha {}: tab em conteúdo YAML", number + 1));
        }
        lines.push(Line {
            indent,
            text: content,
        });
    }
    Ok(lines)
}

fn split_key_value(text: &str) -> Option<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut quote: Option<char> = None;
    for (index, ch) in chars.iter().copied().enumerate() {
        if let Some(active) = quote {
            if ch == active {
                quote = None;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            continue;
        }
        if ch == ':' {
            let next_is_break = chars.get(index + 1).is_none_or(|next| next.is_whitespace());
            if !next_is_break {
                continue;
            }
            let key: String = chars[..index].iter().collect();
            let key = key.trim();
            if key.is_empty()
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '$'))
            {
                return None;
            }
            let rest: String = chars[index + 1..].iter().collect();
            return Some((key.to_owned(), rest.trim().to_owned()));
        }
    }
    None
}

fn parse_scalar(text: &str) -> Result<Yaml, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Yaml::Null);
    }
    if let Some(inner) = text.strip_prefix('"') {
        if let Some(inner) = inner.strip_suffix('"') {
            let mut out = String::new();
            let mut chars = inner.chars();
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some('r') => out.push('\r'),
                        Some('"') => out.push('"'),
                        Some('\\') => out.push('\\'),
                        Some(other) => {
                            out.push('\\');
                            out.push(other);
                        }
                        None => out.push('\\'),
                    }
                } else {
                    out.push(ch);
                }
            }
            return Ok(Yaml::Str(out));
        }
    }
    if let Some(inner) = text.strip_prefix('\'') {
        if let Some(inner) = inner.strip_suffix('\'') {
            return Ok(Yaml::Str(inner.replace("''", "'")));
        }
    }
    if let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        let inner = inner.trim();
        if inner.is_empty() {
            return Ok(Yaml::Seq(Vec::new()));
        }
        let mut items = Vec::new();
        let mut current = String::new();
        let mut quote: Option<char> = None;
        let mut escaped = false;
        let mut depth = 0i32;
        for ch in inner.chars() {
            if let Some(active) = quote {
                current.push(ch);
                if escaped {
                    escaped = false;
                } else if ch == '\\' && active == '"' {
                    escaped = true;
                } else if ch == active {
                    quote = None;
                }
                continue;
            }
            match ch {
                '"' | '\'' => {
                    quote = Some(ch);
                    current.push(ch);
                }
                '[' | '{' => {
                    depth += 1;
                    current.push(ch);
                }
                ']' | '}' => {
                    depth -= 1;
                    current.push(ch);
                }
                ',' if depth == 0 => {
                    items.push(parse_scalar(current.trim())?);
                    current.clear();
                }
                _ => current.push(ch),
            }
        }
        if !current.trim().is_empty() {
            items.push(parse_scalar(current.trim())?);
        }
        return Ok(Yaml::Seq(items));
    }
    if text == "null" || text == "~" {
        return Ok(Yaml::Null);
    }
    if text == "true" {
        return Ok(Yaml::Bool(true));
    }
    if text == "false" {
        return Ok(Yaml::Bool(false));
    }
    if let Ok(value) = text.parse::<i64>() {
        return Ok(Yaml::Int(value));
    }
    if let Ok(value) = text.parse::<f64>() {
        if text.contains('.') || text.contains('e') || text.contains('E') {
            return Ok(Yaml::Float(value));
        }
    }
    Ok(Yaml::Str(text.to_owned()))
}

struct Parser {
    lines: Vec<Line>,
}

impl Parser {
    fn parse_node(&mut self, index: usize, indent: usize) -> Result<(Yaml, usize), String> {
        let Some(line) = self.lines.get(index) else {
            return Ok((Yaml::Null, index));
        };
        if line.indent < indent {
            return Ok((Yaml::Null, index));
        }
        if line.text == "-" || line.text.starts_with("- ") {
            self.parse_seq(index, line.indent)
        } else if split_key_value(&line.text).is_some() {
            self.parse_map(index, line.indent)
        } else {
            let value = parse_scalar(&line.text)?;
            Ok((value, index + 1))
        }
    }

    fn parse_block_scalar(
        &mut self,
        mut index: usize,
        key_indent: usize,
        indicator: &str,
    ) -> Result<(Yaml, usize), String> {
        let folded = indicator.starts_with('>');
        let strip = indicator.ends_with('-');
        let mut pieces: Vec<String> = Vec::new();
        while let Some(line) = self.lines.get(index) {
            if line.indent <= key_indent {
                break;
            }
            pieces.push(line.text.clone());
            index += 1;
        }
        let mut text = if folded {
            pieces.join(" ")
        } else {
            pieces.join("\n")
        };
        if !strip && !text.is_empty() {
            text.push('\n');
        }
        Ok((Yaml::Str(text), index))
    }

    fn parse_value_after_key(
        &mut self,
        index: usize,
        key_indent: usize,
        inline: &str,
    ) -> Result<(Yaml, usize), String> {
        if matches!(inline, "|" | "|-" | "|+" | ">" | ">-" | ">+") {
            return self.parse_block_scalar(index, key_indent, inline);
        }
        if !inline.is_empty() {
            return Ok((parse_scalar(inline)?, index));
        }
        let Some(next) = self.lines.get(index) else {
            return Ok((Yaml::Null, index));
        };
        if next.indent > key_indent {
            let next_indent = next.indent;
            return self.parse_node(index, next_indent);
        }
        if next.indent == key_indent && (next.text == "-" || next.text.starts_with("- ")) {
            return self.parse_seq(index, key_indent);
        }
        Ok((Yaml::Null, index))
    }

    fn parse_seq(&mut self, mut index: usize, indent: usize) -> Result<(Yaml, usize), String> {
        let mut items = Vec::new();
        loop {
            let Some(line) = self.lines.get(index).cloned() else {
                break;
            };
            if line.indent != indent || !(line.text == "-" || line.text.starts_with("- ")) {
                break;
            }
            let rest = line.text.strip_prefix('-').unwrap_or("").trim_start();
            if rest.is_empty() {
                index += 1;
                if let Some(next) = self.lines.get(index) {
                    if next.indent > indent {
                        let next_indent = next.indent;
                        let (value, next_index) = self.parse_node(index, next_indent)?;
                        items.push(value);
                        index = next_index;
                        continue;
                    }
                }
                items.push(Yaml::Null);
                continue;
            }
            if rest == "-" || rest.starts_with("- ") {
                let synthetic_indent = indent + 2;
                let saved = self.lines[index].clone();
                self.lines[index] = Line {
                    indent: synthetic_indent,
                    text: rest.to_owned(),
                };
                let (value, next_index) = self.parse_seq(index, synthetic_indent)?;
                self.lines[index] = saved;
                items.push(value);
                index = next_index;
                continue;
            }
            if let Some((key, inline)) = split_key_value(rest) {
                let key = key.to_owned();
                let inline = inline.to_owned();
                let key_indent = indent + 2;
                index += 1;
                let (value, next_index) = self.parse_value_after_key(index, key_indent, &inline)?;
                index = next_index;
                let mut entries = vec![(key, value)];
                // Irmãos do mesmo mapa dentro do item de sequência.
                loop {
                    let Some(next) = self.lines.get(index).cloned() else {
                        break;
                    };
                    if next.indent != key_indent || next.text.starts_with("- ") || next.text == "-"
                    {
                        break;
                    }
                    let Some((sibling_key, sibling_inline)) = split_key_value(&next.text) else {
                        break;
                    };
                    let sibling_key = sibling_key.to_owned();
                    let sibling_inline = sibling_inline.to_owned();
                    index += 1;
                    let (sibling_value, next_index) =
                        self.parse_value_after_key(index, key_indent, &sibling_inline)?;
                    index = next_index;
                    entries.push((sibling_key, sibling_value));
                }
                items.push(Yaml::Map(entries));
            } else {
                items.push(parse_scalar(rest)?);
                index += 1;
            }
        }
        Ok((Yaml::Seq(items), index))
    }

    fn parse_map(&mut self, mut index: usize, indent: usize) -> Result<(Yaml, usize), String> {
        let mut entries = Vec::new();
        loop {
            let Some(line) = self.lines.get(index).cloned() else {
                break;
            };
            if line.indent != indent || line.text.starts_with("- ") || line.text == "-" {
                break;
            }
            let Some((key, inline)) = split_key_value(&line.text) else {
                break;
            };
            let key = key.to_owned();
            let inline = inline.to_owned();
            index += 1;
            let (value, next_index) = self.parse_value_after_key(index, indent, &inline)?;
            index = next_index;
            entries.push((key, value));
        }
        Ok((Yaml::Map(entries), index))
    }
}

pub fn parse(text: &str) -> Result<Yaml, String> {
    let lines = preprocess(text)?;
    if lines.is_empty() {
        return Ok(Yaml::Null);
    }
    let first_indent = lines[0].indent;
    let mut parser = Parser { lines };
    let (value, index) = parser.parse_node(0, first_indent)?;
    if index < parser.lines.len() {
        return Err(format!(
            "conteúdo YAML inesperado na linha {}: '{}'",
            index + 1,
            parser.lines[index].text
        ));
    }
    Ok(value)
}

fn quote_string(text: &str) -> String {
    let needs_quotes = text.is_empty()
        || text != text.trim()
        || text == "true"
        || text == "false"
        || text == "null"
        || text == "~"
        || text.parse::<i64>().is_ok()
        || text.parse::<f64>().is_ok()
        || text.starts_with([
            '-', '?', ':', '[', ']', '{', '}', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`',
            '#',
        ])
        || text.contains(": ")
        || text.contains(" #")
        || text.contains('\n')
        || text.contains('\r')
        || text.contains('\t');
    if !needs_quotes {
        return text.to_owned();
    }
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn emit_scalar_inline(value: &Yaml) -> Option<String> {
    Some(match value {
        Yaml::Null => "null".to_owned(),
        Yaml::Bool(true) => "true".to_owned(),
        Yaml::Bool(false) => "false".to_owned(),
        Yaml::Int(number) => number.to_string(),
        Yaml::Float(number) => number.to_string(),
        Yaml::Str(text) => quote_string(text),
        Yaml::Seq(items) if items.is_empty() => "[]".to_owned(),
        Yaml::Map(entries) if entries.is_empty() => "{}".to_owned(),
        _ => return None,
    })
}

fn emit_node(out: &mut String, value: &Yaml, indent: usize) {
    let prefix = " ".repeat(indent);
    match value {
        Yaml::Map(entries) => {
            for (key, item) in entries {
                if let Some(inline) = emit_scalar_inline(item) {
                    let _ = writeln!(out, "{prefix}{}: {inline}", quote_string(key));
                } else {
                    let _ = writeln!(out, "{prefix}{}:", quote_string(key));
                    emit_node(out, item, indent + 2);
                }
            }
        }
        Yaml::Seq(items) => {
            for item in items {
                match item {
                    Yaml::Map(entries) if !entries.is_empty() => {
                        let mut first = true;
                        for (key, value) in entries {
                            let marker = if first { "-" } else { " " };
                            first = false;
                            if let Some(inline) = emit_scalar_inline(value) {
                                let _ = writeln!(
                                    out,
                                    "{prefix}{marker} {}: {inline}",
                                    quote_string(key)
                                );
                            } else {
                                let _ = writeln!(out, "{prefix}{marker} {}:", quote_string(key));
                                emit_node(out, value, indent + 4);
                            }
                        }
                    }
                    other => {
                        if let Some(inline) = emit_scalar_inline(other) {
                            let _ = writeln!(out, "{prefix}- {inline}");
                        } else {
                            let _ = writeln!(out, "{prefix}-");
                            emit_node(out, other, indent + 2);
                        }
                    }
                }
            }
        }
        other => {
            if let Some(inline) = emit_scalar_inline(other) {
                let _ = writeln!(out, "{prefix}{inline}");
            }
        }
    }
}

pub fn emit(value: &Yaml) -> String {
    let mut out = String::new();
    emit_node(&mut out, value, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windhawk_style_settings() {
        let source = r#"
# comentário
- color:
  - red: 255
  - green: 127
  - blue: 39
  $name: Custom color
  $description: Used regardless of the selected color.
- blockOpen: true
  $name: Block opening files
- label: "Hello: world"
"#;
        let value = parse(source).expect("yaml válido");
        let items = value.as_seq().expect("sequência");
        assert_eq!(items.len(), 3);
        let first = items[0].as_map().expect("mapa");
        let color = first
            .iter()
            .find(|(key, _)| key == "color")
            .and_then(|(_, value)| value.as_seq())
            .expect("color");
        assert_eq!(color.len(), 3);
        let second = items[1].as_map().expect("mapa");
        assert_eq!(
            second
                .iter()
                .find(|(key, _)| key == "blockOpen")
                .and_then(|(_, value)| value.as_bool()),
            Some(true)
        );
        let third = items[2].as_map().expect("mapa");
        assert_eq!(
            third
                .iter()
                .find(|(key, _)| key == "label")
                .and_then(|(_, value)| value.as_str()),
            Some("Hello: world")
        );
    }

    #[test]
    fn round_trips_map_and_sequence() {
        let value = Yaml::Map(vec![
            ("name".to_owned(), Yaml::Str("Mod: teste".to_owned())),
            (
                "targets".to_owned(),
                Yaml::Seq(vec![
                    Yaml::Str("explorer.exe".to_owned()),
                    Yaml::Str("notepad.exe".to_owned()),
                ]),
            ),
            (
                "settings".to_owned(),
                Yaml::Map(vec![
                    ("enabled".to_owned(), Yaml::Bool(true)),
                    ("count".to_owned(), Yaml::Int(3)),
                ]),
            ),
        ]);
        let text = emit(&value);
        let reparsed = parse(&text).expect("yaml emitido deve ser válido");
        assert_eq!(reparsed, value);
    }
}
