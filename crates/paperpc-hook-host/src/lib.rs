//! Motor nativo de hooks do PaperPC (DLL injetada no processo alvo).
//!
//! Esta DLL e carregada pelo injetor da PaperPC e recebe, atraves da exportacao
//! `PaperPcEngineInit`, o caminho de um JSON de configuracao com o script Lua
//! do mod e as definicoes. O script registra hooks com
//! `engine.hook_function(nome, callback)`; cada callback recebe uma tabela
//! `{a, b, c, d}` (primeiros quatro argumentos inteiros/ponteiros) e devolve:
//! - `nil`: chama a funcao original com os mesmos argumentos;
//! - um inteiro: devolve esse valor sem chamar a original;
//! - uma tabela `{a, b, c, d}`: chama a original com os argumentos indicados.
//!
//! O hooking usa MinHook (BSD-2-Clause, ver third_party/minhook) e a
//! resolucao de simbolos percorre os modulos carregados no proprio processo.

use std::cell::Cell;
use std::ffi::c_void;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use mlua::{Function, Lua, RegistryKey, Table, Value};
use serde::Deserialize;
use windows_sys::Win32::Foundation::{CloseHandle, HMODULE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE,
};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;

const MH_OK: i32 = 0;

#[link(name = "minhook", kind = "static")]
extern "system" {
    fn MH_Initialize() -> i32;
    fn MH_CreateHook(target: *mut c_void, detour: *mut c_void, original: *mut *mut c_void) -> i32;
    fn MH_EnableHook(target: *mut c_void) -> i32;
    fn MH_DisableHook(target: *mut c_void) -> i32;
    fn MH_Uninitialize() -> i32;
}

#[derive(Debug, Deserialize)]
struct EngineConfig {
    #[serde(default)]
    script: String,
    #[serde(default)]
    settings: serde_json::Value,
    #[serde(default)]
    log_file: Option<String>,
    /// Quando presente, carrega o tema nativo Taskbar Styler (em vez de Lua).
    #[serde(default)]
    taskbar_theme: Option<String>,
    /// Script Lua opcional de configuração do mod, editado na própria PaperPC.
    #[serde(default)]
    config_script: Option<String>,
}

extern "C" {
    fn paperpc_taskbar_init(
        theme: *const u16,
        log_path: *const u16,
        storage_dir: *const u16,
    ) -> i32;
    fn paperpc_taskbar_shutdown();
}

static TASKBAR_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct HookRecord {
    id: u64,
    target: usize,
    original: usize,
    callback: Arc<Mutex<Option<RegistryKey>>>,
    symbol: String,
}

static LUA: Mutex<Option<Lua>> = Mutex::new(None);
static ENGINE_LUA_STARTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static HOOKS: OnceLock<Mutex<Vec<HookRecord>>> = OnceLock::new();
static NEXT_HOOK_ID: AtomicU64 = AtomicU64::new(1);
static THUNK_REGION: OnceLock<Mutex<Vec<(usize, usize)>>> = OnceLock::new();
static LOG_PATH: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

thread_local! {
    static IN_HOOK: Cell<bool> = const { Cell::new(false) };
}

fn hooks() -> &'static Mutex<Vec<HookRecord>> {
    HOOKS.get_or_init(|| Mutex::new(Vec::new()))
}

fn engine_log(message: &str) {
    if let Some(path) = LOG_PATH
        .get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|guard| guard.clone())
    {
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "[paperpc-hook] {message}");
        }
    }
    let _ = message;
}

fn wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn symbol_from_cstr(name: &str) -> Vec<u8> {
    let mut bytes = name.as_bytes().to_vec();
    bytes.push(0);
    bytes
}

/// Procura um simbolo exportado pelos modulos carregados no processo atual.
fn resolve_symbol(name: &str, module_hint: Option<&str>) -> usize {
    unsafe {
        let c_name = symbol_from_cstr(name);
        if let Some(module) = module_hint {
            let mut wide = wide_null(module);
            let handle = GetModuleHandleW(wide.as_mut_ptr());
            if !handle.is_null() {
                let proc = GetProcAddress(handle, c_name.as_ptr());
                if let Some(address) = proc {
                    return address as usize;
                }
            }
        }

        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, GetCurrentProcessId());
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return 0;
        }
        let mut entry: MODULEENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
        let mut found = 0usize;
        if Module32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let base = entry.modBaseAddr as HMODULE;
                if !base.is_null() {
                    if let Some(address) = GetProcAddress(base, c_name.as_ptr()) {
                        found = address as usize;
                        break;
                    }
                }
                entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
                if Module32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        found
    }
}

fn call_original(original: usize, a: usize, b: usize, c: usize, d: usize) -> usize {
    if original == 0 {
        return 0;
    }
    // SAFETY: `original` foi devolvido por MH_CreateHook e aponta para o
    // trampolim da funcao original, com a mesma convencao de chamada.
    let function: extern "system" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(original) };
    function(a, b, c, d)
}

extern "system" fn dispatch(id: u64, a: usize, b: usize, c: usize, d: usize) -> usize {
    let original = {
        let guard = match hooks().lock() {
            Ok(guard) => guard,
            Err(_) => return 0,
        };
        match guard.iter().find(|record| record.id == id) {
            Some(record) => record.original,
            None => return 0,
        }
    };

    let already_inside = IN_HOOK.with(|flag| flag.replace(true));
    if already_inside {
        return call_original(original, a, b, c, d);
    }

    let outcome = run_lua_callback(id, a, b, c, d);
    IN_HOOK.with(|flag| flag.set(false));

    match outcome {
        LuaOutcome::OriginalSame => call_original(original, a, b, c, d),
        LuaOutcome::Override(value) => value,
        LuaOutcome::OriginalArgs(args) => {
            call_original(original, args[0], args[1], args[2], args[3])
        }
        LuaOutcome::Failed => call_original(original, a, b, c, d),
    }
}

enum LuaOutcome {
    OriginalSame,
    Override(usize),
    OriginalArgs([usize; 4]),
    Failed,
}

fn run_lua_callback(id: u64, a: usize, b: usize, c: usize, d: usize) -> LuaOutcome {
    let (callback, symbol) = {
        let guard = match hooks().lock() {
            Ok(guard) => guard,
            Err(_) => return LuaOutcome::Failed,
        };
        match guard.iter().find(|record| record.id == id) {
            Some(record) => (Arc::clone(&record.callback), record.symbol.clone()),
            None => return LuaOutcome::Failed,
        }
    };

    let lua_guard = match LUA.lock() {
        Ok(guard) => guard,
        Err(_) => return LuaOutcome::Failed,
    };
    let Some(lua) = lua_guard.as_ref() else {
        return LuaOutcome::Failed;
    };
    let function: Function = {
        let slot = match callback.lock() {
            Ok(slot) => slot,
            Err(_) => return LuaOutcome::Failed,
        };
        let Some(key) = slot.as_ref() else {
            return LuaOutcome::Failed;
        };
        match lua.registry_value(key) {
            Ok(function) => function,
            Err(error) => {
                engine_log(&format!("callback de {symbol} indisponivel: {error}"));
                return LuaOutcome::Failed;
            }
        }
    };
    let args = match lua.create_table() {
        Ok(table) => table,
        Err(_) => return LuaOutcome::Failed,
    };
    let _ = args.set("a", a as i64);
    let _ = args.set("b", b as i64);
    let _ = args.set("c", c as i64);
    let _ = args.set("d", d as i64);
    let _ = args.set(1, a as i64);
    let _ = args.set(2, b as i64);
    let _ = args.set(3, c as i64);
    let _ = args.set(4, d as i64);

    match function.call::<Value>(args) {
        Ok(Value::Nil) => LuaOutcome::OriginalSame,
        Ok(Value::Integer(value)) => LuaOutcome::Override(value as usize),
        Ok(Value::Boolean(value)) => LuaOutcome::Override(usize::from(value)),
        Ok(Value::Table(table)) => {
            let read = |index: i64, fallback: usize| -> usize {
                table
                    .raw_get::<i64>(index)
                    .ok()
                    .or_else(|| table.get::<i64>(index).ok())
                    .map(|value| value as usize)
                    .unwrap_or(fallback)
            };
            LuaOutcome::OriginalArgs([read(1, a), read(2, b), read(3, c), read(4, d)])
        }
        Ok(_) => LuaOutcome::OriginalSame,
        Err(error) => {
            engine_log(&format!("erro no callback Lua de {symbol}: {error}"));
            LuaOutcome::OriginalSame
        }
    }
}

/// Escreve um thunk x64 que reorganiza os quatro primeiros argumentos para
/// chamar `dispatch(id, a, b, c, d)`.
fn build_thunk(id: u64, dispatcher: usize) -> Option<*mut c_void> {
    let mut code: Vec<u8> = Vec::with_capacity(80);
    code.extend_from_slice(&[0x4C, 0x8B, 0xD1]); // mov r10, rcx
    code.extend_from_slice(&[0x4C, 0x8B, 0xDA]); // mov r11, rdx
    code.extend_from_slice(&[0x49, 0x8B, 0xC0]); // mov rax, r8
    code.extend_from_slice(&[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 0x28
    code.extend_from_slice(&[0x4C, 0x89, 0x4C, 0x24, 0x20]); // mov [rsp+0x20], r9
    code.extend_from_slice(&[0x49, 0x89, 0xC1]); // mov r9, rax
    code.extend_from_slice(&[0x4D, 0x89, 0xD8]); // mov r8, r11
    code.extend_from_slice(&[0x4C, 0x89, 0xD2]); // mov rdx, r10
    code.push(0x48);
    code.push(0xB9); // mov rcx, imm64
    code.extend_from_slice(&id.to_le_bytes());
    code.push(0x48);
    code.push(0xB8); // mov rax, imm64
    code.extend_from_slice(&(dispatcher as u64).to_le_bytes());
    code.extend_from_slice(&[0xFF, 0xD0]); // call rax
    code.extend_from_slice(&[0x48, 0x83, 0xC4, 0x28]); // add rsp, 0x28
    code.push(0xC3); // ret

    unsafe {
        let memory = VirtualAlloc(
            std::ptr::null(),
            code.len(),
            MEM_COMMIT | MEM_RESERVE,
            PAGE_EXECUTE_READWRITE,
        );
        if memory.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), memory as *mut u8, code.len());
        if let Ok(mut regions) = THUNK_REGION.get_or_init(|| Mutex::new(Vec::new())).lock() {
            regions.push((memory as usize, code.len()));
        }
        Some(memory)
    }
}

fn install_hook(
    lua: &Lua,
    symbol: &str,
    module: Option<&str>,
    callback: Function,
) -> mlua::Result<()> {
    let target = resolve_symbol(symbol, module);
    if target == 0 {
        engine_log(&format!("simbolo nao encontrado: {symbol}"));
        return Err(mlua::Error::RuntimeError(format!(
            "simbolo nao encontrado no processo alvo: {symbol}"
        )));
    }

    let key = lua.create_registry_value(callback)?;

    let id = NEXT_HOOK_ID.fetch_add(1, Ordering::SeqCst);
    let thunk = build_thunk(id, dispatch as *const () as usize)
        .ok_or_else(|| mlua::Error::RuntimeError("falha a alocar thunk".to_owned()))?;

    let mut original: *mut c_void = std::ptr::null_mut();
    let status = unsafe { MH_CreateHook(target as *mut c_void, thunk, &mut original) };
    if status != MH_OK {
        engine_log(&format!("MH_CreateHook({symbol}) falhou: {status}"));
        return Err(mlua::Error::RuntimeError(format!(
            "MH_CreateHook falhou para {symbol} (codigo {status})"
        )));
    }
    let status = unsafe { MH_EnableHook(target as *mut c_void) };
    if status != MH_OK {
        engine_log(&format!("MH_EnableHook({symbol}) falhou: {status}"));
        return Err(mlua::Error::RuntimeError(format!(
            "MH_EnableHook falhou para {symbol} (codigo {status})"
        )));
    }

    if let Ok(mut guard) = hooks().lock() {
        guard.push(HookRecord {
            id,
            target,
            original: original as usize,
            callback: Arc::new(Mutex::new(Some(key))),
            symbol: symbol.to_owned(),
        });
    }
    engine_log(&format!(
        "hook instalado: {symbol} em 0x{target:x} (id {id})"
    ));
    Ok(())
}

fn install_engine_api(lua: &Lua) -> mlua::Result<()> {
    let engine = lua.create_table()?;

    let log = lua.create_function(|_, message: mlua::Value| {
        let text = match message {
            Value::String(text) => text.to_string_lossy().to_string(),
            other => format!("{other:?}"),
        };
        engine_log(&text);
        Ok(())
    })?;
    engine.set("log", log)?;

    let hook_function = lua.create_function(
        |lua, (target, callback): (Value, Function)| -> mlua::Result<()> {
            match target {
                Value::String(symbol) => {
                    install_hook(lua, &symbol.to_string_lossy(), None, callback)
                }
                Value::Table(table) => {
                    let symbol: String = table.get("symbol")?;
                    let module: Option<String> = table.get("module").ok();
                    install_hook(lua, &symbol, module.as_deref(), callback)
                }
                _ => Err(mlua::Error::RuntimeError(
                    "hook_function espera um nome de simbolo ou uma tabela { symbol, module? }"
                        .to_owned(),
                )),
            }
        },
    )?;
    engine.set("hook_function", hook_function)?;

    let resolve = lua.create_function(|_, (symbol, module): (String, Option<String>)| {
        Ok(resolve_symbol(&symbol, module.as_deref()) as i64)
    })?;
    engine.set("resolve_symbol", resolve)?;

    lua.globals().set("engine", engine)?;

    // API compativel com as funcoes Wh_* mais usadas pelos mods Windhawk.
    let storage = lua.create_table()?;
    lua.globals().set("wh_storage", storage)?;
    let wh_log = lua.create_function(|_, message: Value| {
        let text = match message {
            Value::String(text) => text.to_string_lossy().to_string(),
            other => format!("{other:?}"),
        };
        engine_log(&text);
        Ok(())
    })?;
    lua.globals().set("wh_log", wh_log)?;
    let wh_free = lua.create_function(|_, _: Value| Ok(()))?;
    lua.globals()
        .set("wh_free_string_setting", wh_free.clone())?;
    lua.globals().set("wh_free_url_content", wh_free.clone())?;
    let wh_apply = lua.create_function(|_, ()| Ok(()))?;
    lua.globals().set("wh_apply_hook_operations", wh_apply)?;
    let storage_path = lua.create_function(|lua, ()| {
        let path = std::env::temp_dir().join("paperpc-mod-storage");
        Ok(lua.create_string(path.to_string_lossy().as_bytes())?)
    })?;
    lua.globals().set("wh_get_mod_storage_path", storage_path)?;

    let get_string = lua.create_function(|lua, (key, default): (String, Option<Value>)| {
        let settings: Table = match lua.globals().get("settings") {
            Ok(table) => table,
            Err(_) => lua.create_table()?,
        };
        match settings.get::<Value>(key.as_str()).unwrap_or(Value::Nil) {
            Value::String(text) => Ok(Value::String(text)),
            Value::Integer(number) => Ok(Value::String(lua.create_string(number.to_string())?)),
            Value::Number(number) => Ok(Value::String(lua.create_string(number.to_string())?)),
            Value::Boolean(flag) => Ok(Value::String(lua.create_string(if flag {
                "1"
            } else {
                "0"
            })?)),
            _ => Ok(default.unwrap_or(Value::Nil)),
        }
    })?;
    lua.globals().set("wh_get_string_setting", get_string)?;

    let get_int = lua.create_function(|lua, (key, default): (String, Option<i64>)| {
        let settings: Table = match lua.globals().get("settings") {
            Ok(table) => table,
            Err(_) => lua.create_table()?,
        };
        match settings.get::<Value>(key.as_str()).unwrap_or(Value::Nil) {
            Value::Integer(number) => Ok(number),
            Value::Number(number) => Ok(number as i64),
            Value::Boolean(flag) => Ok(i64::from(flag)),
            Value::String(text) => Ok(text.to_string_lossy().trim().parse::<i64>().unwrap_or(0)),
            _ => Ok(default.unwrap_or(0)),
        }
    })?;
    lua.globals().set("wh_get_int_setting", get_int)?;

    let get_bool = lua.create_function(|lua, (key, default): (String, Option<bool>)| {
        let settings: Table = match lua.globals().get("settings") {
            Ok(table) => table,
            Err(_) => lua.create_table()?,
        };
        Ok(
            match settings.get::<Value>(key.as_str()).unwrap_or(Value::Nil) {
                Value::Boolean(flag) => flag,
                Value::Integer(number) => number != 0,
                Value::String(text) => {
                    let text = text.to_string_lossy().to_ascii_lowercase();
                    text == "1" || text == "true"
                }
                _ => default.unwrap_or(false),
            },
        )
    })?;
    lua.globals().set("wh_get_bool_setting", get_bool)?;

    let get_value = lua.create_function(|lua, key: String| {
        let storage: Table = lua.globals().get("wh_storage")?;
        storage.get::<Value>(key)
    })?;
    lua.globals().set("wh_get_value", get_value.clone())?;
    lua.globals()
        .set("wh_get_string_value", get_value.clone())?;
    lua.globals().set("wh_get_int_value", get_value)?;

    let set_value = lua.create_function(|lua, (key, value): (String, Value)| {
        let storage: Table = lua.globals().get("wh_storage")?;
        storage.set(key, value)?;
        Ok(())
    })?;
    lua.globals().set("wh_set_value", set_value.clone())?;
    lua.globals()
        .set("wh_set_string_value", set_value.clone())?;
    lua.globals().set("wh_set_int_value", set_value.clone())?;
    lua.globals().set("wh_set_binary_value", set_value)?;
    let get_binary = lua.create_function(|lua, key: String| {
        let storage: Table = lua.globals().get("wh_storage")?;
        storage.get::<Value>(key)
    })?;
    lua.globals().set("wh_get_binary_value", get_binary)?;
    let delete_value = lua.create_function(|lua, key: String| {
        let storage: Table = lua.globals().get("wh_storage")?;
        storage.set(key, Value::Nil)?;
        Ok(())
    })?;
    lua.globals().set("wh_delete_value", delete_value)?;
    for wh_name in [
        "wh_log",
        "wh_free_string_setting",
        "wh_free_url_content",
        "wh_apply_hook_operations",
        "wh_get_mod_storage_path",
        "wh_get_string_setting",
        "wh_get_int_setting",
        "wh_get_bool_setting",
        "wh_get_value",
        "wh_get_string_value",
        "wh_get_int_value",
        "wh_set_value",
        "wh_set_string_value",
        "wh_set_int_value",
        "wh_set_binary_value",
        "wh_get_binary_value",
        "wh_delete_value",
    ] {
        if let Ok(value) = lua.globals().get::<Value>(wh_name) {
            let paperpc_name = wh_name.replacen("wh_", "paperpc_", 1);
            lua.globals().set(paperpc_name, value)?;
        }
    }
    Ok(())
}

fn run_engine(config_path: &str) -> Result<(), String> {
    let config_text = std::fs::read_to_string(config_path)
        .map_err(|error| format!("nao foi possivel ler '{config_path}': {error}"))?;
    let config: EngineConfig = serde_json::from_str(&config_text)
        .map_err(|error| format!("configuracao invalida: {error}"))?;
    let log_path = config.log_file.as_ref().map(PathBuf::from);
    let _ = LOG_PATH.set(Mutex::new(log_path));
    engine_log(&format!("a iniciar motor em pid {}", unsafe {
        GetCurrentProcessId()
    }));

    if let Some(theme) = config.taskbar_theme.as_deref() {
        let log_wide = wide_null(config.log_file.as_deref().unwrap_or(""));
        let storage = PathBuf::from(config_path)
            .parent()
            .map(|parent| parent.join("taskbar-storage"))
            .unwrap_or_else(|| PathBuf::from("taskbar-storage"));
        let _ = std::fs::create_dir_all(&storage);
        let storage_wide = wide_null(&storage.to_string_lossy());
        let theme_wide = wide_null(theme);
        let result = unsafe {
            paperpc_taskbar_init(
                theme_wide.as_ptr(),
                log_wide.as_ptr(),
                storage_wide.as_ptr(),
            )
        };
        if result != 0 {
            return Err(format!(
                "taskbar styler falhou a inicializar o tema '{theme}' (codigo {result})"
            ));
        }
        TASKBAR_ACTIVE.store(true, std::sync::atomic::Ordering::SeqCst);
        return Ok(());
    }

    let status = unsafe { MH_Initialize() };
    if status != MH_OK && status != 1 {
        // 1 = MH_ERROR_ALREADY_INITIALIZED
        return Err(format!("MH_Initialize falhou: {status}"));
    }

    if ENGINE_LUA_STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Err(
            "motor Lua ja iniciado neste processo; reinicia o processo alvo para outro script Lua"
                .to_owned(),
        );
    }
    let lua = Lua::new();
    let settings_value = json_to_lua(&lua, &config.settings)
        .map_err(|error| format!("settings invalidas: {error}"))?;
    lua.globals()
        .set("settings", settings_value)
        .map_err(|error| format!("falha a definir settings: {error}"))?;
    install_engine_api(&lua).map_err(|error| format!("falha na API Lua: {error}"))?;

    match LUA.lock() {
        Ok(mut slot) => *slot = Some(lua),
        Err(_) => return Err("Lua indisponivel".to_owned()),
    }
    let script_path = PathBuf::from(&config.script);
    let source = std::fs::read_to_string(&script_path)
        .map_err(|error| format!("nao foi possivel ler '{}': {error}", script_path.display()))?;
    let result: Result<(), String> = {
        let guard = LUA.lock().map_err(|_| "Lua indisponivel".to_owned())?;
        let lua = guard
            .as_ref()
            .ok_or_else(|| "Lua indisponivel".to_owned())?;
        lua.load(&source)
            .set_name(config.script.as_str())
            .exec()
            .map_err(|error| format!("erro no script Lua: {error}"))?;
        if let Some(config_script) = config.config_script.as_deref() {
            let extra_source = std::fs::read_to_string(config_script)
                .map_err(|error| format!("não foi possível ler '{config_script}': {error}"))?;
            lua.load(&extra_source)
                .set_name(config_script)
                .exec()
                .map_err(|error| format!("erro no config.lua: {error}"))?;
        }
        Ok(())
    };
    result?;
    engine_log("motor pronto");
    Ok(())
}

fn json_to_lua(lua: &Lua, value: &serde_json::Value) -> mlua::Result<Value> {
    Ok(match value {
        serde_json::Value::Null => Value::Nil,
        serde_json::Value::Bool(value) => Value::Boolean(*value),
        serde_json::Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                Value::Integer(integer)
            } else {
                Value::Number(number.as_f64().unwrap_or(0.0))
            }
        }
        serde_json::Value::String(text) => Value::String(lua.create_string(text)?),
        serde_json::Value::Array(items) => {
            let table = lua.create_table()?;
            for (index, item) in items.iter().enumerate() {
                table.set(index + 1, json_to_lua(lua, item)?)?;
            }
            Value::Table(table)
        }
        serde_json::Value::Object(map) => {
            let table: Table = lua.create_table()?;
            for (key, item) in map {
                table.set(key.as_str(), json_to_lua(lua, item)?)?;
            }
            Value::Table(table)
        }
    })
}

fn shutdown_engine() {
    if TASKBAR_ACTIVE.swap(false, std::sync::atomic::Ordering::SeqCst) {
        unsafe {
            paperpc_taskbar_shutdown();
        }
        engine_log("taskbar styler terminado");
        return;
    }
    let targets: Vec<usize> = hooks()
        .lock()
        .map(|guard| guard.iter().map(|record| record.target).collect())
        .unwrap_or_default();
    for target in targets {
        unsafe {
            let _ = MH_DisableHook(target as *mut c_void);
        }
    }
    unsafe {
        let _ = MH_Uninitialize();
    }
    if let Ok(mut guard) = hooks().lock() {
        guard.clear();
    }
    if let Ok(mut slot) = LUA.lock() {
        *slot = None;
    }
    ENGINE_LUA_STARTED.store(false, std::sync::atomic::Ordering::SeqCst);
    engine_log("motor terminado");
}

/// Exportacao chamada pelo injetor com um ponteiro para o caminho UTF-16 do
/// JSON de configuracao. Devolve 0 em sucesso e um codigo diferente de zero
/// em erro.
#[no_mangle]
pub extern "system" fn PaperPcEngineInit(config_path: *const u16) -> i32 {
    if config_path.is_null() {
        return 1;
    }
    let text = unsafe {
        let mut length = 0usize;
        while *config_path.add(length) != 0 {
            length += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(config_path, length))
    };
    match std::panic::catch_unwind(|| run_engine(&text)) {
        Ok(Ok(())) => 0,
        Ok(Err(error)) => {
            engine_log(&format!("falha na inicializacao: {error}"));
            2
        }
        Err(_) => 3,
    }
}

/// Exportacao chamada pelo injetor para desativar todos os hooks.
#[no_mangle]
pub extern "system" fn PaperPcEngineShutdown() -> i32 {
    let _ = std::panic::catch_unwind(shutdown_engine);
    0
}
