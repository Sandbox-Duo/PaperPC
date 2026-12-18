//! Tradutor de mods Windhawk (`.wh.cpp`) para o formato nativo PaperPC
//! (manifesto YAML + script Lua).
//!
//! O tradutor lê o bloco `==WindhawkMod==`, o bloco YAML de definições
//! (`==WindhawkModSettings==`) e as chamadas `Wh_SetFunctionHook`. As guardas
//! simples baseadas em definições booleanas (`if (settings.x) { ... return
//! FALSE/TRUE; }`) são convertidas para Lua; o restante corpo C++ não é
//! executado e é reportado como aviso (tradução parcial).

use crate::yaml::{self, Yaml};

#[derive(Debug, Clone, PartialEq)]
pub struct SettingGuard {
    pub setting: String,
    pub negated: bool,
    pub return_value: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TranslatedHook {
    pub symbol: String,
    pub hook_function: String,
    pub guards: Vec<SettingGuard>,
    pub translated_fully: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TranslatedMod {
    pub source_id: String,
    pub package_id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub license: String,
    pub targets: Vec<String>,
    pub excluded: Vec<String>,
    pub settings: Yaml,
    pub settings_schema: Yaml,
    pub hooks: Vec<TranslatedHook>,
    pub complete: bool,
    pub warnings: Vec<String>,
    pub lua_script: String,
    pub yaml_manifest: String,
    pub windhawk_apis: Vec<String>,
}

#[derive(Debug, Default)]
struct Metadata {
    id: String,
    name: String,
    version: String,
    author: String,
    description: String,
    license: String,
    include: Vec<String>,
    exclude: Vec<String>,
    github: String,
    homepage: String,
    architecture: Vec<String>,
    compiler_options: String,
}

fn extract_block<'a>(source: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let start_index = source.find(start)? + start.len();
    let rest = &source[start_index..];
    let end_index = rest.find(end)?;
    Some(&rest[..end_index])
}

fn parse_metadata(source: &str) -> Result<Metadata, String> {
    let block =
        extract_block(source, "// ==WindhawkMod==", "// ==/WindhawkMod==").ok_or_else(|| {
            "bloco // ==WindhawkMod== ... // ==/WindhawkMod== não encontrado".to_owned()
        })?;
    let mut meta = Metadata::default();
    for raw in block.lines() {
        let line = raw.trim();
        let Some(rest) = line.strip_prefix("//") else {
            continue;
        };
        let rest = rest.trim();
        let Some(rest) = rest.strip_prefix('@') else {
            continue;
        };
        let rest = rest.strip_prefix('_').unwrap_or(rest);
        let mut parts = rest.splitn(2, char::is_whitespace);
        let key = parts.next().unwrap_or("").trim();
        // Chaves localizadas (`name:pt-PT`) usam a parte antes de `:`.
        let key = key.split(':').next().unwrap_or(key);
        let value = parts.next().unwrap_or("").trim().to_owned();
        match key {
            "id" => meta.id = value,
            "name" if meta.name.is_empty() => meta.name = value,
            "version" => meta.version = value,
            "author" if meta.author.is_empty() => meta.author = value,
            "description" if meta.description.is_empty() => meta.description = value,
            "license" => meta.license = value,
            "include" if !value.is_empty() => meta.include.push(value),
            "exclude" if !value.is_empty() => meta.exclude.push(value),
            "github" => meta.github = value,
            "homepage" => meta.homepage = value,
            "architecture" if !value.is_empty() => meta.architecture.push(value),
            "compilerOptions" => meta.compiler_options = value,
            _ => {}
        }
    }
    if meta.id.trim().is_empty() {
        return Err("metadados Windhawk sem @id".to_owned());
    }
    if meta.name.trim().is_empty() {
        meta.name = meta.id.clone();
    }
    if meta.version.trim().is_empty() {
        meta.version = "0.0.0".to_owned();
    }
    Ok(meta)
}

/// Normaliza aliases PaperPC/Ppc para as APIs Windhawk (`Wh_*`) e os blocos
/// `==PaperPCMod*==` para `==WindhawkMod*==`. O código criado com nomes
/// PaperPC e o código Windhawk original são ambos aceites.
pub fn normalize_paperpc_source(source: &str) -> String {
    let mut normalized = source
        .replace("==PaperPCModSettings==", "==WindhawkModSettings==")
        .replace("==/PaperPCModSettings==", "==/WindhawkModSettings==")
        .replace("==PaperPCModReadme==", "==WindhawkModReadme==")
        .replace("==/PaperPCModReadme==", "==/WindhawkModReadme==")
        .replace("==PaperPCMod==", "==WindhawkMod==")
        .replace("==/PaperPCMod==", "==/WindhawkMod==");
    if normalized.contains("PaperPC_") {
        normalized = normalized.replace("PaperPC_", "Wh_");
    }
    if normalized.contains("Ppc_") {
        normalized = normalized.replace("Ppc_", "Wh_");
    }
    normalized
}

/// Lista as APIs Windhawk (`Wh_*`) referenciadas pelo código-fonte.
pub fn scan_windhawk_apis(source: &str) -> Vec<String> {
    let mut apis = std::collections::BTreeSet::new();
    let bytes = source.as_bytes();
    let mut index = 0usize;
    while index + 3 <= bytes.len() {
        if &bytes[index..index + 3] == b"Wh_" {
            let start = index;
            let mut end = index + 3;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if end > start + 3 {
                if let Ok(text) = std::str::from_utf8(&bytes[start..end]) {
                    apis.insert(text.to_owned());
                }
            }
            index = end;
        } else {
            index += 1;
        }
    }
    apis.into_iter().collect()
}

fn package_id(source_id: &str) -> String {
    let mut out = String::from("wh-");
    for ch in source_id.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() || lower == '-' || lower == '_' {
            out.push(lower);
        } else {
            out.push('-');
        }
    }
    if out.len() > 64 {
        out.truncate(64);
        while out.ends_with('-') {
            out.pop();
        }
    }
    out
}

fn extract_settings_yaml_text(source: &str) -> Result<Option<String>, String> {
    let Some(block) = extract_block(
        source,
        "// ==WindhawkModSettings==",
        "// ==/WindhawkModSettings==",
    ) else {
        return Ok(None);
    };
    let Some(start) = block.find("/*") else {
        return Ok(None);
    };
    let after = &block[start + 2..];
    let Some(end) = after.find("*/") else {
        return Err("bloco WindhawkModSettings sem fecho */".to_owned());
    };
    Ok(Some(after[..end].to_owned()))
}

/// Esquema original das definições (preserva `$name`, `$description`, `$options`).
pub fn parse_settings_schema(source: &str) -> Result<Yaml, String> {
    let source = normalize_paperpc_source(source);
    let Some(text) = extract_settings_yaml_text(&source)? else {
        return Ok(Yaml::Seq(Vec::new()));
    };
    yaml::parse(&text).map_err(|error| format!("definições YAML inválidas: {error}"))
}

fn extract_settings_block(source: &str) -> Result<Option<Yaml>, String> {
    let Some(yaml_text) = extract_settings_yaml_text(source)? else {
        return Ok(None);
    };
    let parsed =
        yaml::parse(&yaml_text).map_err(|error| format!("definições YAML inválidas: {error}"))?;
    Ok(Some(normalize_settings(&parsed)))
}
fn normalize_settings(value: &Yaml) -> Yaml {
    match value {
        Yaml::Map(entries) => Yaml::Map(
            entries
                .iter()
                .filter(|(key, _)| !key.starts_with('$'))
                .map(|(key, item)| (key.clone(), normalize_value(item)))
                .collect(),
        ),
        Yaml::Seq(items) => {
            let mut merged: Vec<(String, Yaml)> = Vec::new();
            let mut all_single_maps = !items.is_empty();
            for item in items {
                if let Yaml::Map(entries) = item {
                    let kept: Vec<&(String, Yaml)> = entries
                        .iter()
                        .filter(|(key, _)| !key.starts_with('$'))
                        .collect();
                    if kept.len() != 1 {
                        all_single_maps = false;
                        break;
                    }
                    let (key, item_value) = kept[0];
                    if merged.iter().any(|(existing, _)| existing == key) {
                        all_single_maps = false;
                        break;
                    }
                    merged.push((key.clone(), normalize_value(item_value)));
                } else {
                    all_single_maps = false;
                    break;
                }
            }
            if all_single_maps {
                Yaml::Map(merged)
            } else {
                let top_level_map_item = items.iter().any(|item| matches!(item, Yaml::Map(_)));
                if top_level_map_item {
                    let mut entries = Vec::new();
                    for item in items {
                        if let Yaml::Map(map_entries) = item {
                            for (key, item_value) in map_entries {
                                if key.starts_with('$') {
                                    continue;
                                }
                                entries.push((key.clone(), normalize_value(item_value)));
                            }
                        }
                    }
                    Yaml::Map(entries)
                } else {
                    Yaml::Seq(items.iter().map(normalize_value).collect())
                }
            }
        }
        other => other.clone(),
    }
}

fn normalize_value(value: &Yaml) -> Yaml {
    match value {
        Yaml::Seq(_) | Yaml::Map(_) => normalize_settings(value),
        other => other.clone(),
    }
}

fn extract_identifier_from_arg(arg: &str) -> Option<String> {
    let trimmed = arg.trim().trim_start_matches('&').trim();
    // Retira casts simples: `(void*)`, `(void *)`, `reinterpret_cast<void*>`.
    let without_casts = trimmed
        .replace("reinterpret_cast<void*>", "")
        .replace("reinterpret_cast<void *>", "");
    let mut current = without_casts.trim();
    loop {
        let previous = current;
        current = current.trim();
        if let Some(rest) = current.strip_prefix('(') {
            if let Some(close) = rest.find(')') {
                let inner = &rest[..close];
                if inner.contains('*') && !inner.contains('(') {
                    current = &rest[close + 1..];
                }
            }
        }
        if current == previous {
            break;
        }
    }
    let current = current.trim_start_matches('&').trim();
    let end = current
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == ':'))
        .unwrap_or(current.len());
    let identifier = &current[..end];
    if identifier.is_empty() {
        None
    } else {
        Some(
            identifier
                .rsplit("::")
                .next()
                .unwrap_or(identifier)
                .to_owned(),
        )
    }
}

fn split_top_level_args(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    for ch in text.chars() {
        match ch {
            '(' | '[' | '{' => {
                depth += 1;
                current.push(ch);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                current.push(ch);
                if depth < 0 {
                    break;
                }
            }
            ',' if depth == 0 => {
                args.push(current.trim().to_owned());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        args.push(current.trim().to_owned());
    }
    args
}

fn find_call_arguments<'a>(source: &'a str, marker: &str) -> Vec<&'a str> {
    let mut results = Vec::new();
    let mut offset = 0usize;
    while let Some(index) = source[offset..].find(marker) {
        let start = offset + index + marker.len();
        let bytes = source.as_bytes();
        let mut cursor = start;
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= bytes.len() || bytes[cursor] != b'(' {
            offset = start;
            continue;
        }
        let mut depth = 0i32;
        let mut end = cursor;
        while end < bytes.len() {
            match bytes[end] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            end += 1;
        }
        if end < bytes.len() {
            results.push(&source[cursor + 1..end]);
            offset = end + 1;
        } else {
            break;
        }
    }
    results
}

fn find_hook_body(source: &str, hook_function: &str) -> Option<(usize, usize, String)> {
    let bytes = source.as_bytes();
    let mut offset = 0usize;
    while let Some(index) = source[offset..].find(hook_function) {
        let start = offset + index;
        let mut cursor = start + hook_function.len();
        // Garante que o identificador termina aqui.
        if cursor < bytes.len() && (bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'_')
        {
            offset = cursor;
            continue;
        }
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= bytes.len() || bytes[cursor] != b'(' {
            offset = cursor.max(start + 1);
            continue;
        }
        // Salta a lista de parâmetros.
        let mut paren_depth = 0i32;
        while cursor < bytes.len() {
            match bytes[cursor] {
                b'(' => paren_depth += 1,
                b')' => {
                    paren_depth -= 1;
                    if paren_depth == 0 {
                        cursor += 1;
                        break;
                    }
                }
                _ => {}
            }
            cursor += 1;
        }
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor < bytes.len() && bytes[cursor] == b'{' {
            let body_start = cursor;
            let mut brace_depth = 0i32;
            while cursor < bytes.len() {
                match bytes[cursor] {
                    b'{' => brace_depth += 1,
                    b'}' => {
                        brace_depth -= 1;
                        if brace_depth == 0 {
                            cursor += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                cursor += 1;
            }
            return Some((body_start, cursor, source[body_start..cursor].to_owned()));
        }
        offset = cursor.max(start + 1);
    }
    None
}

fn find_matching_brace(text: &str, open_index: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    for (index, byte) in bytes.iter().enumerate().skip(open_index) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_condition(condition: &str) -> Option<(String, bool)> {
    let trimmed = condition.trim();
    let (negated, rest) = if let Some(rest) = trimmed.strip_prefix('!') {
        (true, rest.trim())
    } else {
        (false, trimmed)
    };
    let rest = rest
        .strip_prefix("settings.")
        .or_else(|| rest.strip_prefix("settings->"))
        .unwrap_or(rest);
    if let Some((name, value)) = rest.split_once("==") {
        let name = name.trim();
        let value = value.trim();
        let positive = match value {
            "true" | "1" => true,
            "false" | "0" => false,
            _ => return None,
        };
        if name.is_empty() {
            return None;
        }
        return Some((name.to_owned(), positive ^ negated));
    }
    if rest.trim().is_empty() {
        return None;
    }
    Some((rest.trim().to_owned(), !negated))
}

fn extract_guards(
    body: &str,
    warnings: &mut Vec<String>,
) -> (Vec<SettingGuard>, Vec<(usize, usize)>) {
    let bytes = body.as_bytes();
    let mut guards = Vec::new();
    let mut ranges = Vec::new();
    let mut offset = 0usize;
    while let Some(index) = body[offset..].find("if") {
        let start = offset + index;
        // Fronteira de identificador.
        if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
            offset = start + 2;
            continue;
        }
        let mut cursor = start + 2;
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= bytes.len() || bytes[cursor] != b'(' {
            offset = cursor;
            continue;
        }
        let cond_start = cursor + 1;
        let mut depth = 0i32;
        let mut cond_end = cursor;
        while cond_end < bytes.len() {
            match bytes[cond_end] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            cond_end += 1;
        }
        if cond_end >= bytes.len() {
            break;
        }
        let condition = &body[cond_start..cond_end];
        let Some((setting, active_when_true)) = parse_condition(condition) else {
            offset = cond_end + 1;
            continue;
        };
        let mut brace_cursor = cond_end + 1;
        while brace_cursor < bytes.len() && bytes[brace_cursor].is_ascii_whitespace() {
            brace_cursor += 1;
        }
        if brace_cursor >= bytes.len() || bytes[brace_cursor] != b'{' {
            offset = cond_end + 1;
            continue;
        }
        let Some(close) = find_matching_brace(body, brace_cursor) else {
            break;
        };
        let block = &body[brace_cursor + 1..close];
        let return_value = if block.contains("return FALSE") || block.contains("return 0") {
            Some(0i64)
        } else if block.contains("return TRUE") || block.contains("return 1") {
            Some(1i64)
        } else {
            None
        };
        if let Some(return_value) = return_value {
            // Só traduz guardas que não chamam a função original dentro do bloco.
            if !block.contains("_Original") {
                guards.push(SettingGuard {
                    setting,
                    negated: !active_when_true,
                    return_value,
                });
                ranges.push((start, close + 1));
                offset = close + 1;
                continue;
            } else {
                warnings.push(format!(
                    "guarda `if ({condition})` chama a original; não traduzida"
                ));
            }
        }
        offset = close + 1;
    }
    (guards, ranges)
}

fn analyze_hook(source: &str, symbol: &str, hook_function: &str) -> TranslatedHook {
    let mut warnings = Vec::new();
    let mut guards = Vec::new();
    let mut translated_fully = false;

    if let Some((_, _, body)) = find_hook_body(source, hook_function) {
        let (extracted, ranges) = extract_guards(&body, &mut warnings);
        guards = extracted;
        // Verifica chamadas no corpo que não sejam à original nem a Wh_Log.
        let original_variable = hook_function
            .strip_suffix("_Hook")
            .map(|base| format!("{base}_Original"))
            .unwrap_or_else(|| "Original".to_owned());
        let mut suspicious = Vec::new();
        let bytes = body.as_bytes();
        let mut index = 0usize;
        while index < bytes.len() {
            if bytes[index].is_ascii_alphabetic() || bytes[index] == b'_' {
                let start = index;
                while index < bytes.len()
                    && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
                {
                    index += 1;
                }
                let ident = &body[start..index];
                let mut look = index;
                while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                    look += 1;
                }
                if look < bytes.len() && bytes[look] == b'(' {
                    let allowed = matches!(
                        ident,
                        "if" | "return" | "Wh_Log" | "sizeof" | "static_cast" | "reinterpret_cast"
                    ) || ident == original_variable
                        || ident == hook_function;
                    if !allowed && !ident.ends_with("_Original") {
                        suspicious.push(ident.to_owned());
                    }
                }
            } else {
                index += 1;
            }
        }
        suspicious.sort();
        suspicious.dedup();
        if !suspicious.is_empty() {
            warnings.push(format!(
                "hook {symbol}: lógica C++ não traduzida para Lua (chamadas: {})",
                suspicious.join(", ")
            ));
        }
        let calls_original = body.contains("_Original");
        let has_unmatched_branches =
            body.matches("if").count() > ranges.len() && !guards.is_empty();
        translated_fully =
            tests_fully_translated(&body, &ranges, calls_original, has_unmatched_branches);
    } else {
        warnings.push(format!(
            "hook {symbol}: função {hook_function} não encontrada no código-fonte"
        ));
    }

    TranslatedHook {
        symbol: symbol.to_owned(),
        hook_function: hook_function.to_owned(),
        guards,
        translated_fully,
        warnings,
    }
}

fn tests_fully_translated(
    body: &str,
    ranges: &[(usize, usize)],
    calls_original: bool,
    has_unmatched_branches: bool,
) -> bool {
    if has_unmatched_branches {
        return false;
    }
    let mut remainder = body.to_owned();
    for (start, end) in ranges.iter().rev() {
        if *end <= remainder.len() && *start <= *end {
            remainder.replace_range(*start..*end, " ");
        }
    }
    loop {
        let Some(position) = remainder.find("Wh_Log") else {
            break;
        };
        let end = remainder[position..]
            .find(';')
            .map(|offset| position + offset + 1)
            .unwrap_or(remainder.len());
        remainder.replace_range(position..end, " ");
    }
    let stripped: String = remainder
        .chars()
        .filter(|ch| !ch.is_whitespace() && !matches!(ch, '{' | '}' | ';'))
        .collect();
    if ranges.is_empty() {
        return false;
    }
    // Após remover as guardas aceites, só pode restar `return<Orig>(...)`.
    if calls_original {
        stripped.starts_with("return") && stripped.contains("_Original(")
    } else {
        stripped.starts_with("return")
    }
}

fn generate_lua(
    meta: &Metadata,
    package_id: &str,
    hooks: &[TranslatedHook],
    complete: bool,
) -> String {
    let mut lua = String::new();
    lua.push_str(&format!(
        "-- Traduzido automaticamente do mod Windhawk '{}' para o motor nativo PaperPC.\n",
        meta.id
    ));
    lua.push_str(&format!(
        "-- Estado da tradução: {} (avisos detalhados em mod.yaml).\n",
        if complete { "completa" } else { "parcial" }
    ));
    lua.push_str(&format!(
        "engine.log(\"PaperPC: mod '{}' carregado\")\n",
        meta.id.replace('\\', "\\\\").replace('"', "\\\"")
    ));
    for hook in hooks {
        lua.push_str(&format!(
            "\n-- Windhawk: {} -> {}\n",
            hook.hook_function, hook.symbol
        ));
        lua.push_str(&format!(
            "engine.hook_function(\"{}\", function(args)\n",
            hook.symbol.replace('\\', "\\\\").replace('"', "\\\"")
        ));
        for guard in &hook.guards {
            if guard.negated {
                lua.push_str(&format!(
                    "  if not settings.{} then return {} end\n",
                    guard.setting, guard.return_value
                ));
            } else {
                lua.push_str(&format!(
                    "  if settings.{} then return {} end\n",
                    guard.setting, guard.return_value
                ));
            }
        }
        lua.push_str("  return nil -- chamar a função original\nend)\n");
    }
    lua.push_str(&format!(
        "engine.log(\"PaperPC: mod '{package_id}' pronto\")\n"
    ));
    lua
}

pub fn translate_windhawk_source(source: &str) -> Result<TranslatedMod, String> {
    let normalized = normalize_paperpc_source(source);
    let source = normalized.as_str();
    let meta = parse_metadata(source)?;
    let settings = extract_settings_block(source)?.unwrap_or_else(|| Yaml::Map(Vec::new()));
    let settings_schema = parse_settings_schema(source)?;

    let mut hooks: Vec<TranslatedHook> = Vec::new();
    let mut hook_calls = find_call_arguments(source, "Wh_SetFunctionHookT");
    hook_calls.extend(find_call_arguments(source, "Wh_SetFunctionHook"));
    for args_text in hook_calls {
        let args = split_top_level_args(args_text);
        if args.len() < 2 {
            continue;
        }
        let Some(symbol) = extract_identifier_from_arg(&args[0]) else {
            continue;
        };
        let Some(hook_function) = extract_identifier_from_arg(&args[1]) else {
            continue;
        };
        if hooks.iter().any(|hook| hook.symbol == symbol) {
            continue;
        }
        hooks.push(analyze_hook(source, &symbol, &hook_function));
    }

    let mut warnings: Vec<String> = Vec::new();
    for hook in &hooks {
        warnings.extend(hook.warnings.iter().cloned());
    }
    if hooks.is_empty() {
        warnings.push(
            "nenhuma chamada Wh_SetFunctionHook encontrada; mod traduzido apenas como metadados/definições"
                .to_owned(),
        );
    }
    let windhawk_apis = scan_windhawk_apis(source);
    let supported_apis = [
        "Wh_Log",
        "Wh_ModInit",
        "Wh_ModUninit",
        "Wh_ModAfterInit",
        "Wh_ModBeforeUninit",
        "Wh_ModSettingsChanged",
        "Wh_SetFunctionHook",
        "Wh_SetFunctionHookT",
        "Wh_ApplyHookOperations",
        "Wh_GetStringSetting",
        "Wh_GetIntSetting",
        "Wh_GetBoolSetting",
        "Wh_FreeStringSetting",
        "Wh_GetModStoragePath",
        "Wh_GetValue",
        "Wh_SetValue",
        "Wh_GetStringValue",
        "Wh_SetStringValue",
        "Wh_GetIntValue",
        "Wh_SetIntValue",
        "Wh_DeleteValue",
        "Wh_GetBinaryValue",
        "Wh_SetBinaryValue",
        "Wh_GetUrlContent",
        "Wh_FreeUrlContent",
    ];
    let unsupported: Vec<String> = windhawk_apis
        .iter()
        .filter(|api| !supported_apis.contains(&api.as_str()))
        .cloned()
        .collect();
    if !unsupported.is_empty() {
        warnings.push(format!(
            "APIs Windhawk não suportadas diretamente pelo motor Lua: {}",
            unsupported.join(", ")
        ));
    }
    let complete =
        !hooks.is_empty() && warnings.is_empty() && hooks.iter().all(|h| h.translated_fully);
    let package_id = package_id(&meta.id);
    let lua_script = generate_lua(&meta, &package_id, &hooks, complete);

    let manifest = Yaml::Map(vec![
        ("kind".to_owned(), Yaml::Str("paperpc-mod".to_owned())),
        ("schema_version".to_owned(), Yaml::Int(2)),
        ("id".to_owned(), Yaml::Str(package_id.clone())),
        ("name".to_owned(), Yaml::Str(meta.name.clone())),
        ("version".to_owned(), Yaml::Str(meta.version.clone())),
        ("author".to_owned(), Yaml::Str(meta.author.clone())),
        (
            "description".to_owned(),
            Yaml::Str(meta.description.clone()),
        ),
        ("license".to_owned(), Yaml::Str(meta.license.clone())),
        (
            "source".to_owned(),
            Yaml::Str("windhawk-translated".to_owned()),
        ),
        ("source_id".to_owned(), Yaml::Str(meta.id.clone())),
        (
            "translation".to_owned(),
            Yaml::Str(if complete { "complete" } else { "partial" }.to_owned()),
        ),
        (
            "targets".to_owned(),
            Yaml::Seq(meta.include.iter().cloned().map(Yaml::Str).collect()),
        ),
        (
            "exclude".to_owned(),
            Yaml::Seq(meta.exclude.iter().cloned().map(Yaml::Str).collect()),
        ),
        ("settings".to_owned(), settings.clone()),
        (
            "warnings".to_owned(),
            Yaml::Seq(warnings.iter().cloned().map(Yaml::Str).collect()),
        ),
        (
            "windhawk_apis".to_owned(),
            Yaml::Seq(windhawk_apis.iter().cloned().map(Yaml::Str).collect()),
        ),
        ("github".to_owned(), Yaml::Str(meta.github.clone())),
        ("homepage".to_owned(), Yaml::Str(meta.homepage.clone())),
        (
            "architecture".to_owned(),
            Yaml::Seq(meta.architecture.iter().cloned().map(Yaml::Str).collect()),
        ),
        (
            "compiler_options".to_owned(),
            Yaml::Str(meta.compiler_options.clone()),
        ),
        ("lua".to_owned(), Yaml::Str("mod.lua".to_owned())),
    ]);
    let yaml_manifest = yaml::emit(&manifest);

    Ok(TranslatedMod {
        source_id: meta.id,
        package_id,
        name: meta.name,
        version: meta.version,
        author: meta.author,
        description: meta.description,
        license: meta.license,
        targets: meta.include,
        excluded: meta.exclude,
        settings,
        settings_schema,
        hooks,
        complete,
        warnings,
        lua_script,
        yaml_manifest,
        windhawk_apis,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"// ==WindhawkMod==
// @id              example-mod
// @name            Example Mod
// @description     Blocks opening files
// @version         1.2.3
// @author          Tester
// @license         MIT
// @include         notepad.exe
// ==/WindhawkMod==

// ==WindhawkModSettings==
/*
- blockOpen: true
  $name: Block opening files
- color:
  - red: 255
  - green: 127
  $name: Custom color
*/
// ==/WindhawkModSettings==

BOOL WINAPI GetOpenFileNameW_Hook(LPOPENFILENAMEW params) {
    Wh_Log(L"GetOpenFileNameW_Hook");
    if (settings.blockOpen) {
        return FALSE;
    }
    return GetOpenFileNameW_Original(params);
}

BOOL Wh_ModInit() {
    Wh_SetFunctionHook((void*)GetOpenFileNameW, (void*)GetOpenFileNameW_Hook, (void**)&GetOpenFileNameW_Original);
    return TRUE;
}
"#;

    #[test]
    fn translates_metadata_settings_and_simple_guard() {
        let result = translate_windhawk_source(SAMPLE).expect("tradução válida");
        assert_eq!(result.package_id, "wh-example-mod");
        assert_eq!(result.name, "Example Mod");
        assert_eq!(result.version, "1.2.3");
        assert_eq!(result.targets, vec!["notepad.exe".to_owned()]);
        assert_eq!(result.hooks.len(), 1);
        assert_eq!(result.hooks[0].symbol, "GetOpenFileNameW");
        assert_eq!(result.hooks[0].guards.len(), 1);
        assert_eq!(result.hooks[0].guards[0].setting, "blockOpen");
        assert_eq!(result.hooks[0].guards[0].return_value, 0);
        assert!(result
            .lua_script
            .contains("engine.hook_function(\"GetOpenFileNameW\""));
        assert!(result
            .lua_script
            .contains("if settings.blockOpen then return 0 end"));
        assert!(result.yaml_manifest.contains("schema_version: 2"));
        assert!(result.yaml_manifest.contains("blockOpen: true"));
        assert!(result.yaml_manifest.contains("red: 255"));
    }

    #[test]
    fn reports_partial_when_body_has_untranslated_calls() {
        let source = r#"// ==WindhawkMod==
// @id complex-mod
// @name Complex
// @version 1.0
// @include explorer.exe
// ==/WindhawkMod==
BOOL HookFn(void* p) {
    if (settings.enabled) {
        MessageBoxW(0, L"hi", L"x", 0);
        return FALSE;
    }
    return OriginalFn(p);
}
void Init() {
    Wh_SetFunctionHook((void*)RealFn, (void*)HookFn, (void**)&OriginalFn);
}
"#;
        let result = translate_windhawk_source(source).expect("tradução");
        assert!(!result.complete);
        assert!(result
            .warnings
            .iter()
            .any(|warning| warning.contains("MessageBoxW")));
        assert!(result
            .lua_script
            .contains("if settings.enabled then return 0 end"));
    }

    #[test]
    fn rejects_source_without_metadata_block() {
        assert!(translate_windhawk_source("int main() { return 0; }").is_err());
    }
    #[test]
    fn parses_windhawk_settings_with_block_scalars_nested_lists_and_scans_apis() {
        let source = r#"// ==WindhawkMod==
// @id              nested-settings
// @name            Nested Settings
// @include         SystemSettings.exe
// @include         explorer.exe
// @exclude         helper.exe
// @architecture    x86-64
// ==/WindhawkMod==
// ==WindhawkModSettings==
/*
- theme: ""
  $name: Theme
  $description: >-
    First line
    second line
  $options:
  - "": None
  - Densy: Densy
- list: [""]
- nested:
  - - target: ""
      $name: Target
    - styles: [""]
  $name: Nested
*/
// ==/WindhawkModSettings==
void Hook() { Wh_Log(L"x"); Wh_SetFunctionHookT((void*)A, (void*)B, (void**)&C); }
"#;
        let result = translate_windhawk_source(source).expect("tradução");
        assert_eq!(result.targets, vec!["SystemSettings.exe", "explorer.exe"]);
        assert_eq!(result.excluded, vec!["helper.exe"]);
        assert_eq!(result.windhawk_apis, vec!["Wh_Log", "Wh_SetFunctionHookT"]);
        let json = crate::runtime::translated_settings_json(&result).to_string();
        assert!(json.contains("\"theme\""), "{json}");
        assert!(json.contains("\"nested\""), "{json}");
        assert!(json.contains("\"styles\""), "{json}");
    }
}
