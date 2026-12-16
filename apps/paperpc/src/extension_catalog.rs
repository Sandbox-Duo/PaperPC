#[derive(Clone, Copy)]
pub struct CatalogEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
    pub requirements: &'static str,
    pub defaults: &'static [(&'static str, &'static str)],
}

/// Catálogo de widgets com runtime real. Os widgets de demonstração
/// anteriormente listados foram removidos porque não tinham implementação.
pub const WIDGETS: &[CatalogEntry] = &[CatalogEntry {
    id: "windows-no-bar-helper",
    name: "WindowsNoBarHelper",
    summary: "Painel lateral React para lançar aplicações, arrastar ficheiros para a lixeira, esvaziar a lixeira e abrir a última captura de ecrã.",
    requirements: "Vista React no host WebView2 embutido; aparece em fullscreen/borda do ecrã, usa Shell APIs documentadas e permissões normais do utilizador.",
    defaults: &[
        ("side", "right"),
        ("width", "280"),
        ("height", "560"),
        ("font_family", "Segoe UI"),
        ("font_size", "14"),
        ("require_fullscreen", "false"),
        ("edge_trigger_px", "24"),
    ],
}];

/// Catálogo de plugins com runtime real.
pub const PLUGINS: &[CatalogEntry] = &[CatalogEntry {
    id: "notchtiva",
    name: "Notchtiva",
    summary: "Overlay de produtividade embutido no PaperPC, com frontend React/JavaScript executado pelo WebView2.",
    requirements: "Corre no processo PaperPC numa thread Tauri/WebView2 própria, sem notchtiva.exe separado; requer WebView2 e mantém permissões normais do utilizador, sem sandbox de ficheiros/rede.",
    defaults: &[("runtime", "Tauri + React/JavaScript")],
}];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{CatalogEntry, PLUGINS, WIDGETS};
    use paperpc_core::widget::WidgetId;

    #[test]
    fn catalog_ids_and_base_settings_are_valid_and_unique() {
        let mut ids = HashSet::new();
        for entry in WIDGETS.iter().chain(PLUGINS) {
            assert!(WidgetId::new(entry.id).is_ok(), "invalid id: {}", entry.id);
            assert!(ids.insert(entry.id), "duplicate id: {}", entry.id);
            assert!(!entry.name.trim().is_empty());
            assert!(!entry.summary.trim().is_empty());
            assert!(!entry.requirements.trim().is_empty());
            assert_has_unique_settings(entry);
        }
    }

    #[test]
    fn only_real_extensions_remain_in_catalog() {
        assert_eq!(
            WIDGETS.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            vec!["windows-no-bar-helper"]
        );
        assert_eq!(
            PLUGINS.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            vec!["notchtiva"]
        );
    }

    fn assert_has_unique_settings(entry: &CatalogEntry) {
        let mut keys = HashSet::new();
        assert!(
            !entry.defaults.is_empty(),
            "{} has no base settings",
            entry.id
        );
        for (key, value) in entry.defaults {
            assert!(
                !key.trim().is_empty(),
                "{} has an empty setting key",
                entry.id
            );
            assert!(
                !value.trim().is_empty(),
                "{} has an empty value for {}",
                entry.id,
                key
            );
            assert!(
                keys.insert(*key),
                "{} has duplicate setting key: {}",
                entry.id,
                key
            );
        }
    }
}
