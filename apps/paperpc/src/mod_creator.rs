//! Criação de mods PaperPC a partir do template adaptado do windhawk-vscode.
//! O código gerado usa prefixos `PaperPC_*`; o tradutor aceita também `Wh_*`.

pub const MOD_TEMPLATE: &str = include_str!("../../../mod-creator/templates/paperpc-mod.cpp");
pub const DEFAULT_ID: &str = "paperpc-new-mod";
pub const DEFAULT_NAME: &str = "PaperPC New Mod";
pub const DEFAULT_DESCRIPTION: &str = "Describe what your mod does.";
pub const DEFAULT_AUTHOR: &str = "Your Name";
pub const DEFAULT_INCLUDE: &str = "notepad.exe";

pub fn default_template() -> String {
    MOD_TEMPLATE.to_owned()
}

/// Gera o código do mod substituindo os metadados do template.
pub fn render_template(
    id: &str,
    name: &str,
    description: &str,
    author: &str,
    include: &str,
) -> String {
    let id = if id.trim().is_empty() {
        DEFAULT_ID
    } else {
        id.trim()
    };
    let name = if name.trim().is_empty() {
        DEFAULT_NAME
    } else {
        name.trim()
    };
    let description = if description.trim().is_empty() {
        DEFAULT_DESCRIPTION
    } else {
        description.trim()
    };
    let author = if author.trim().is_empty() {
        DEFAULT_AUTHOR
    } else {
        author.trim()
    };
    let include = if include.trim().is_empty() {
        DEFAULT_INCLUDE
    } else {
        include.trim()
    };
    MOD_TEMPLATE
        .replace(DEFAULT_ID, id)
        .replace(DEFAULT_NAME, name)
        .replace(DEFAULT_DESCRIPTION, description)
        .replace(DEFAULT_AUTHOR, author)
        .replace(DEFAULT_INCLUDE, include)
}

fn section_markers(source: &str, kind: &str) -> Option<(String, String, usize, usize)> {
    for prefix in ["PaperPC", "Windhawk"] {
        let start_marker = format!("=={prefix}{kind}==");
        let end_marker = format!("==/{prefix}{kind}==");
        let Some(start) = source.find(&start_marker) else {
            continue;
        };
        let body_start = source[start..]
            .find("/*")
            .map(|offset| start + offset + 2)?;
        let body_end = source[body_start..]
            .find("*/")
            .map(|offset| body_start + offset)?;
        let _ = end_marker;
        return Some((
            start_marker,
            format!("==/{prefix}{kind}=="),
            body_start,
            body_end,
        ));
    }
    None
}

/// Extrai o bloco README (Markdown) do código do mod.
pub fn extract_readme(source: &str) -> String {
    section_markers(source, "ModReadme")
        .map(|(_, _, start, end)| source[start..end].trim().to_owned())
        .unwrap_or_default()
}

/// Extrai o bloco de definições YAML do código do mod.
pub fn extract_settings(source: &str) -> String {
    section_markers(source, "ModSettings")
        .map(|(_, _, start, end)| source[start..end].trim().to_owned())
        .unwrap_or_default()
}

/// Substitui o conteúdo do bloco README mantendo o resto do código.
pub fn replace_readme(source: &str, readme: &str) -> String {
    if let Some((_, _, start, end)) = section_markers(source, "ModReadme") {
        let mut out = String::with_capacity(source.len() + readme.len());
        out.push_str(&source[..start]);
        out.push('\n');
        out.push_str(readme);
        out.push('\n');
        out.push_str(&source[end..]);
        out
    } else {
        source.to_owned()
    }
}

/// Substitui o conteúdo do bloco de definições YAML mantendo o resto do código.
pub fn replace_settings(source: &str, settings: &str) -> String {
    if let Some((_, _, start, end)) = section_markers(source, "ModSettings") {
        let mut out = String::with_capacity(source.len() + settings.len());
        out.push_str(&source[..start]);
        out.push('\n');
        out.push_str(settings);
        out.push('\n');
        out.push_str(&source[end..]);
        out
    } else {
        source.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_uses_paperpc_markers_and_apis() {
        let rendered = render_template("my-mod", "My Mod", "Does things", "Me", "explorer.exe");
        assert!(rendered.contains("==PaperPCMod=="));
        assert!(rendered.contains("@id              my-mod"));
        assert!(rendered.contains("@include         explorer.exe"));
        assert!(rendered.contains("PaperPC_SetFunctionHook"));
        let translated =
            paperpc_mod_engine::translate_windhawk_source(&rendered).expect("template válido");
        assert!(translated.targets.contains(&"explorer.exe".to_owned()));
        assert!(translated
            .windhawk_apis
            .iter()
            .any(|api| api == "Wh_SetFunctionHook"));
    }

    #[test]
    fn windhawk_prefixes_remain_accepted() {
        let rendered = render_template("my-mod", "My Mod", "Does things", "Me", "explorer.exe");
        let legacy = rendered
            .replace("PaperPC_", "Wh_")
            .replace("==PaperPCMod==", "==WindhawkMod==")
            .replace("==/PaperPCMod==", "==/WindhawkMod==");
        let translated =
            paperpc_mod_engine::translate_windhawk_source(&legacy).expect("Windhawk válido");
        assert!(translated.targets.contains(&"explorer.exe".to_owned()));
    }
    #[test]
    fn readme_and_settings_blocks_roundtrip() {
        let template = default_template();
        let readme = extract_readme(&template);
        assert!(readme.contains("# PaperPC New Mod"));
        let updated = replace_readme(&template, "# Novo README\n\nTexto");
        assert_eq!(extract_readme(&updated), "# Novo README\n\nTexto");
        assert!(updated.contains("PaperPC_SetFunctionHook"));
        let settings = extract_settings(&template);
        assert!(settings.contains("- enabled: true"));
        let updated = replace_settings(&template, "- enabled: false");
        assert_eq!(extract_settings(&updated), "- enabled: false");
    }
}
