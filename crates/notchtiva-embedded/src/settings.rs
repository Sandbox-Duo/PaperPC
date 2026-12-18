use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NotchtivaSettings {
    pub enabled: bool,
    pub scale: f64,
    pub alignment: String,
    pub offset_x: i32,
    pub offset_y: i32,
    pub hidden_tabs: Vec<String>,
    pub tab_order: Vec<String>,
    pub bar_style: Option<String>,
    pub theme: Option<String>,
    pub app_search_enabled: bool,
    pub app_search_desktop: bool,
    pub app_search_program_files: bool,
    pub app_search_c_root: bool,
    pub app_search_background: Option<String>,
    pub app_search_text: Option<String>,
    pub app_search_accent: Option<String>,
}

impl Default for NotchtivaSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            scale: 1.0,
            alignment: "center".to_owned(),
            offset_x: 0,
            offset_y: 0,
            hidden_tabs: Vec::new(),
            tab_order: Vec::new(),
            bar_style: None,
            theme: None,
            app_search_enabled: true,
            app_search_desktop: true,
            app_search_program_files: true,
            app_search_c_root: true,
            app_search_background: None,
            app_search_text: None,
            app_search_accent: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoBarApp {
    pub id: String,
    pub name: String,
    pub target: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub builtin: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoBarSettings {
    pub enabled: bool,
    pub side: String,
    pub width: u32,
    pub height: u32,
    pub font_family: String,
    pub font_size: u32,
    pub require_fullscreen: bool,
    pub edge_trigger_px: i32,
    pub apps: Vec<NoBarApp>,
}

impl Default for NoBarSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            side: "right".to_owned(),
            width: 280,
            height: 560,
            font_family: "Segoe UI".to_owned(),
            font_size: 14,
            require_fullscreen: false,
            edge_trigger_px: 24,
            apps: vec![
                NoBarApp {
                    id: "trash".to_owned(),
                    name: "Lixeira".to_owned(),
                    target: String::new(),
                    icon: None,
                    builtin: Some("trash".to_owned()),
                },
                NoBarApp {
                    id: "taskmgr".to_owned(),
                    name: "Gestor de Tarefas".to_owned(),
                    target: "taskmgr.exe".to_owned(),
                    icon: None,
                    builtin: None,
                },
                NoBarApp {
                    id: "spotify".to_owned(),
                    name: "Spotify".to_owned(),
                    target: "spotify.exe".to_owned(),
                    icon: None,
                    builtin: None,
                },
                NoBarApp {
                    id: "last-screenshot".to_owned(),
                    name: "Última Captura".to_owned(),
                    target: String::new(),
                    icon: None,
                    builtin: Some("last_screenshot".to_owned()),
                },
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EmbeddedSettings {
    pub notchtiva: NotchtivaSettings,
    pub nobar: NoBarSettings,
}
