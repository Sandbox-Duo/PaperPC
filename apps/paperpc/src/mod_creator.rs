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
}
