//! Motor nativo de mods do PaperPC.
//!
//! - `yaml`: parser/emissor YAML mínimo (manifestos e definições).
//! - `windhawk`: tradutor `.wh.cpp` -> YAML + Lua nativos.
//! - `inject`: injecao de DLL nativa (OpenProcess/VirtualAllocEx/
//!   CreateRemoteThread) e chamada remota de exportações.
//! - `runtime`: orquestracao de arranque/paragem dos mods.

pub mod inject;
pub mod lua_config;
pub mod runtime;
pub mod taskbar_themes;
pub mod windhawk;
pub mod yaml;

pub use lua_config::{check_lua_syntax, config_template};
pub use runtime::{
    builtin_taskbar_data_dir, find_host_dll, launch_hook_mod, launch_hook_mod_skip,
    launch_taskbar_theme, settings_to_json, stop_hook_mod, stop_taskbar_theme,
    translated_settings_json, LaunchReport,
};
pub use taskbar_themes::{find_theme as find_taskbar_theme, TaskbarTheme, TASKBAR_THEMES};
pub use windhawk::{
    normalize_paperpc_source, parse_settings_schema, scan_windhawk_apis, translate_windhawk_source,
    TranslatedHook, TranslatedMod,
};
pub use yaml::Yaml;
