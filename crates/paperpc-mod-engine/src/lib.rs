//! Motor nativo de mods do PaperPC.
//!
//! - `yaml`: parser/emissor YAML mínimo (manifestos e definições).
//! - `windhawk`: tradutor `.wh.cpp` -> YAML + Lua nativos.
//! - `inject`: injecao de DLL nativa (OpenProcess/VirtualAllocEx/
//!   CreateRemoteThread) e chamada remota de exportações.
//! - `runtime`: orquestracao de arranque/paragem dos mods.

pub mod inject;
pub mod runtime;
pub mod windhawk;
pub mod yaml;

pub use runtime::{
    find_host_dll, launch_hook_mod, settings_to_json, stop_hook_mod, translated_settings_json,
    LaunchReport,
};
pub use windhawk::{translate_windhawk_source, TranslatedHook, TranslatedMod};
pub use yaml::Yaml;
