//! Catalogo de temas nativos da barra de tarefas (Windows 11 Taskbar Styler).
//!
//! Os temas sao os embutidos no source C++ adaptado do mod GPL-3.0
//! `windows-11-taskbar-styler` (ver NOTICE); cada `id` corresponde ao valor
//! da definicao `theme` lido pelo tema nativo em `paperpc_hook_host.dll`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskbarTheme {
    pub id: &'static str,
    pub name: &'static str,
}

pub const TASKBAR_THEMES: &[TaskbarTheme] = &[
    TaskbarTheme {
        id: "TranslucentTaskbar",
        name: "TranslucentTaskbar",
    },
    TaskbarTheme {
        id: "DockLike",
        name: "DockLike",
    },
    TaskbarTheme {
        id: "SimplyTransparent",
        name: "SimplyTransparent",
    },
    TaskbarTheme {
        id: "Squircle",
        name: "Squircle",
    },
    TaskbarTheme {
        id: "Matter",
        name: "Matter",
    },
    TaskbarTheme {
        id: "WinXP",
        name: "WinXP",
    },
    TaskbarTheme {
        id: "WinXP_variant_Zune",
        name: "WinXP (Zune)",
    },
    TaskbarTheme {
        id: "Bubbles",
        name: "Bubbles",
    },
    TaskbarTheme {
        id: "RosePine",
        name: "RosePine",
    },
    TaskbarTheme {
        id: "WinVista",
        name: "WinVista",
    },
    TaskbarTheme {
        id: "CleanSlate",
        name: "CleanSlate",
    },
    TaskbarTheme {
        id: "Lucent",
        name: "Lucent (Accented Bar)",
    },
    TaskbarTheme {
        id: "Lucent_variant_Light",
        name: "Lucent (Light Bar)",
    },
    TaskbarTheme {
        id: "SunValley",
        name: "SunValley",
    },
    TaskbarTheme {
        id: "21996Taskbar",
        name: "SunValley (Legacy)",
    },
    TaskbarTheme {
        id: "BottomDensy",
        name: "BottomDensy",
    },
    TaskbarTheme {
        id: "BottomDensy_variant_NoInd",
        name: "BottomDensy (NoInd)",
    },
    TaskbarTheme {
        id: "TaskbarXII",
        name: "TaskbarXII",
    },
    TaskbarTheme {
        id: "xdark",
        name: "xdark",
    },
    TaskbarTheme {
        id: "Windows7",
        name: "Windows7",
    },
    TaskbarTheme {
        id: "Aeris",
        name: "Aeris",
    },
    TaskbarTheme {
        id: "Plasma",
        name: "Plasma",
    },
    TaskbarTheme {
        id: "WindowGlass",
        name: "WindowGlass",
    },
    TaskbarTheme {
        id: "WindowGlass_variant_Split",
        name: "WindowGlass (Split)",
    },
    TaskbarTheme {
        id: "WindowGlass_variant_FullLength",
        name: "WindowGlass (Full-Length)",
    },
    TaskbarTheme {
        id: "Surface",
        name: "Surface",
    },
    TaskbarTheme {
        id: "Oversimplified&Accentuated",
        name: "Oversimplified&Accentuated",
    },
    TaskbarTheme {
        id: "Luminosity_variant_Dock",
        name: "Luminosity (Dock)",
    },
    TaskbarTheme {
        id: "Luminosity_variant_Classic",
        name: "Luminosity (Classic)",
    },
    TaskbarTheme {
        id: "Luminosity_variant_Compact",
        name: "Luminosity (Compact)",
    },
    TaskbarTheme {
        id: "LayerMicaUI",
        name: "LayerMicaUI",
    },
    TaskbarTheme {
        id: "Fluid",
        name: "Fluid",
    },
    TaskbarTheme {
        id: "TintedGlass",
        name: "TintedGlass",
    },
    TaskbarTheme {
        id: "TaskbarToStatusbar",
        name: "TaskbarToStatusbar",
    },
    TaskbarTheme {
        id: "UltraWideFriendly",
        name: "UltraWideFriendly",
    },
    TaskbarTheme {
        id: "LiquidGlass2",
        name: "LiquidGlass",
    },
    TaskbarTheme {
        id: "LiquidGlass",
        name: "LiquidGlass (Legacy)",
    },
    TaskbarTheme {
        id: "LiquidGlass_variant_Alternate",
        name: "LiquidGlass (Legacy - Alternate)",
    },
    TaskbarTheme {
        id: "Borderless",
        name: "Borderless",
    },
    TaskbarTheme {
        id: "Command_Center",
        name: "Command Center",
    },
    TaskbarTheme {
        id: "FluentGlass",
        name: "FluentGlass",
    },
    TaskbarTheme {
        id: "OS26_Liquid_Glass_variant_ClearMacDock",
        name: "OS26 Liquid Glass (Clear MacDock)",
    },
    TaskbarTheme {
        id: "OS26_Liquid_Glass_variant_ClearMacDockCompact",
        name: "OS26 Liquid Glass (Clear MacDock Compact)",
    },
    TaskbarTheme {
        id: "OS26_Liquid_Glass_variant_ClearTaskbar",
        name: "OS26 Liquid Glass (Clear Taskbar)",
    },
    TaskbarTheme {
        id: "OS26_Liquid_Glass_variant_DarkMacDock",
        name: "OS26 Liquid Glass (Dark MacDock)",
    },
    TaskbarTheme {
        id: "OS26_Liquid_Glass_variant_DarkMacDockCompact",
        name: "OS26 Liquid Glass (Dark MacDock Compact)",
    },
    TaskbarTheme {
        id: "OS26_Liquid_Glass_variant_DarkTaskbar",
        name: "OS26 Liquid Glass (Dark Taskbar)",
    },
    TaskbarTheme {
        id: "FrostyGlass",
        name: "FrostyGlass",
    },
    TaskbarTheme {
        id: "FrostedAcrylic",
        name: "FrostedAcrylic",
    },
    TaskbarTheme {
        id: "Pills",
        name: "Pills",
    },
    TaskbarTheme {
        id: "Blob",
        name: "Blob",
    },
    TaskbarTheme {
        id: "Minecraft_Hotbar",
        name: "Minecraft Hotbar",
    },
    TaskbarTheme {
        id: "One_UI_8_5_variant_Dock",
        name: "One UI 8.5 (Dock)",
    },
    TaskbarTheme {
        id: "One_UI_8_5_variant_Taskbar",
        name: "One UI 8.5 (Taskbar)",
    },
];

pub fn find_theme(id: &str) -> Option<&'static TaskbarTheme> {
    TASKBAR_THEMES.iter().find(|theme| theme.id == id)
}

pub fn theme_name(id: &str) -> &str {
    find_theme(id).map(|theme| theme.name).unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_all_native_themes_and_unique_ids() {
        assert!(
            TASKBAR_THEMES.len() >= 40,
            "esperados os temas do guia e variantes"
        );
        let mut ids: Vec<&str> = TASKBAR_THEMES.iter().map(|theme| theme.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), before, "ids de temas duplicados");
        for expected in [
            "SimplyTransparent",
            "DockLike",
            "FluentGlass",
            "LayerMicaUI",
            "LiquidGlass2",
            "OS26_Liquid_Glass_variant_DarkTaskbar",
            "One_UI_8_5_variant_Dock",
            "Minecraft_Hotbar",
            "Command_Center",
        ] {
            assert!(find_theme(expected).is_some(), "tema em falta: {expected}");
        }
    }
}
