#[derive(Clone, Copy)]
pub struct CatalogEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
    pub requirements: &'static str,
    pub defaults: &'static [(&'static str, &'static str)],
}

pub const WIDGETS: &[CatalogEntry] = &[
    CatalogEntry {
        id: "clock",
        name: "Relógio",
        summary: "Hora local e apresentação do fuso horário.",
        requirements: "Usa o relógio local; a capacidade clock ainda não é concedida.",
        defaults: &[
            ("time_format", "24h"),
            ("timezone", "local"),
            ("show_seconds", "false"),
        ],
    },
    CatalogEntry {
        id: "calendar",
        name: "Calendário",
        summary: "Vista mensal simples, com início de semana configurável.",
        requirements: "Predefinição local; ICS/CalDAV fica por implementar.",
        defaults: &[
            ("week_starts_on", "monday"),
            ("show_week_numbers", "false"),
            ("source", "local"),
        ],
    },
    CatalogEntry {
        id: "weather",
        name: "Meteorologia",
        summary: "Resumo meteorológico com localização escolhida pelo utilizador.",
        requirements: "Localização por configurar; rede e localização permanecem desligadas.",
        defaults: &[
            ("units", "metric"),
            ("location", "not_configured"),
            ("refresh_minutes", "30"),
            ("network", "off"),
        ],
    },
    CatalogEntry {
        id: "system-monitor",
        name: "Monitor do sistema",
        summary: "Indicadores de utilização do sistema.",
        requirements: "Só CPU e memória como base; GPU/temperatura dependem do suporte do host.",
        defaults: &[("metrics", "cpu,memory"), ("refresh_seconds", "2")],
    },
    CatalogEntry {
        id: "battery-power",
        name: "Bateria e energia",
        summary: "Estado da bateria e informação de energia.",
        requirements: "Sem acções automáticas de energia.",
        defaults: &[
            ("refresh_seconds", "10"),
            ("low_battery_percent", "20"),
            ("automatic_actions", "false"),
        ],
    },
    CatalogEntry {
        id: "volume-mixer",
        name: "Misturador de volume",
        summary: "Controlos de volume por aplicação.",
        requirements: "Sem alterações automáticas nem memorização de níveis por aplicação.",
        defaults: &[
            ("scope", "active_apps"),
            ("remember_app_levels", "false"),
            ("automatic_changes", "false"),
        ],
    },
    CatalogEntry {
        id: "media-controls",
        name: "Controlos multimédia",
        summary: "Controlos para sessões multimédia do Windows.",
        requirements: "Sem reprodução automática; os controlos ainda não estão ligados.",
        defaults: &[
            ("source", "system_media_sessions"),
            ("show_album_art", "true"),
            ("autoplay", "false"),
        ],
    },
];

pub const PLUGINS: &[CatalogEntry] = &[
    CatalogEntry {
        id: "notchtiva",
        name: "Notchtiva",
        summary: "Overlay de produtividade embutido no PaperPC, com frontend React/JavaScript executado pelo WebView2.",
        requirements: "Corre no processo PaperPC numa thread Tauri/WebView2 própria, sem notchtiva.exe separado; requer WebView2 e mantém permissões normais do utilizador, sem sandbox de ficheiros/rede.",
        defaults: &[("runtime", "Tauri + React/JavaScript")],
    },
    CatalogEntry {
        id: "theme-engine",
        name: "Motor de temas",
        summary: "Organiza o tema e o destaque visual da aplicação.",
        requirements: "Apenas metadados; não altera o tema do Windows.",
        defaults: &[("mode", "system"), ("accent", "automatic")],
    },
    CatalogEntry {
        id: "liquid-glass-effects",
        name: "Efeitos Liquid Glass",
        summary: "Preset visual para superfícies e efeitos de vidro.",
        requirements: "Sem blur real ou transparência nativa; não existe renderer para o efeito.",
        defaults: &[
            ("preset", "subtle"),
            ("enabled", "false"),
            ("blur", "unavailable"),
        ],
    },
    CatalogEntry {
        id: "taskbar-customization",
        name: "Personalização da taskbar",
        summary: "Opções futuras para a barra de tarefas.",
        requirements: "Mantém as definições do Windows; não modifica a taskbar.",
        defaults: &[
            ("alignment", "system"),
            ("transparency", "off"),
            ("auto_hide", "system"),
        ],
    },
    CatalogEntry {
        id: "hotkeys-gestures",
        name: "Atalhos e gestos",
        summary: "Mapeamentos futuros de atalhos e gestos.",
        requirements: "Sem registo de atalhos globais nem captura de gestos.",
        defaults: &[
            ("hotkeys", "empty"),
            ("gestures", "empty"),
            ("global_registration", "false"),
        ],
    },
];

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
                keys.insert(*key),
                "{} has duplicate setting key: {}",
                entry.id,
                key
            );
            assert!(
                !value.trim().is_empty(),
                "{} has an empty value for {}",
                entry.id,
                key
            );
        }
    }
}
