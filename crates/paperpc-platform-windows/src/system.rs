//! Preferências de sistema do PaperPC no registo do utilizador actual.
//!
//! Só toca em `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run` e nunca
//! pede elevação nem altera políticas de máquina.
//!
//! Os helpers `hklm_*` adaptam a lógica de acesso ao registo do Windhawk
//! (https://github.com/ramensoftware/windhawk), GPL-3.0; ver NOTICE.
//! A leitura usa apenas permissões de leitura; `hklm_set_dword` escreve um
//! valor `REG_DWORD` numa chave existente, sem criar chaves nem elevar.

use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS,
    ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, GENERIC_READ, GENERIC_WRITE,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS,
    KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_DWORD, REG_EXPAND_SZ, REG_SZ,
};

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "PaperPC";

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_run_key(access: u32) -> Result<HKEY, String> {
    let subkey = wide(RUN_SUBKEY);
    let mut key: HKEY = ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, access, &mut key) };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "RegOpenKeyExW falhou: {}",
            io::Error::from_raw_os_error(status as i32)
        ));
    }
    Ok(key)
}

fn close_key(key: HKEY) {
    unsafe {
        let _ = RegCloseKey(key);
    }
}

/// Valor de registo suportado pela leitura read-only do Windhawk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryValue {
    Text(String),
    Dword(u32),
}

fn registry_error(operation: &str, status: u32) -> String {
    format!(
        "{operation} falhou: {}",
        io::Error::from_raw_os_error(status as i32)
    )
}

/// Abre `HKLM\<subkey>` em leitura; uma chave inexistente devolve `Ok(None)`.
#[cfg(windows)]
fn open_hklm_read(subkey: &str, access: u32) -> Result<Option<HKEY>, String> {
    let wide_subkey = wide(subkey);
    let mut key: HKEY = ptr::null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            wide_subkey.as_ptr(),
            0,
            access,
            &mut key,
        )
    };
    match status {
        ERROR_SUCCESS => Ok(Some(key)),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
        other => Err(registry_error("RegOpenKeyExW", other)),
    }
}

/// Enumera subchaves de `HKLM\<subkey>`; chave inexistente -> `Ok(Vec::new())`.
#[cfg(windows)]
pub fn hklm_enum_subkeys(subkey: &str) -> Result<Vec<String>, String> {
    let access = KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | KEY_WOW64_64KEY;
    let Some(key) = open_hklm_read(subkey, access)? else {
        return Ok(Vec::new());
    };

    let mut names = Vec::new();
    let mut index: u32 = 0;
    let mut name_buf = vec![0u16; 256];
    loop {
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                key,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        match status {
            ERROR_SUCCESS => {
                names.push(String::from_utf16_lossy(&name_buf[..name_len as usize]));
                index += 1;
            }
            ERROR_NO_MORE_ITEMS => break,
            ERROR_MORE_DATA => {
                name_buf.resize(name_buf.len() * 2, 0);
            }
            other => {
                close_key(key);
                return Err(registry_error("RegEnumKeyExW", other));
            }
        }
    }
    close_key(key);
    Ok(names)
}

#[cfg(windows)]
fn query_hklm_value(key: HKEY, name: &str) -> Result<Option<RegistryValue>, String> {
    let wide_name = wide(name);
    let mut value_type: u32 = 0;
    let mut size: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(
            key,
            wide_name.as_ptr(),
            ptr::null(),
            &mut value_type,
            ptr::null_mut(),
            &mut size,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS {
        return Err(registry_error("RegQueryValueExW", status));
    }

    match value_type {
        REG_SZ | REG_EXPAND_SZ => {
            if size == 0 {
                return Ok(Some(RegistryValue::Text(String::new())));
            }
            let mut bytes = vec![0u8; size as usize];
            let mut data_size = size;
            let status = unsafe {
                RegQueryValueExW(
                    key,
                    wide_name.as_ptr(),
                    ptr::null(),
                    &mut value_type,
                    bytes.as_mut_ptr(),
                    &mut data_size,
                )
            };
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if status != ERROR_SUCCESS {
                return Err(registry_error("RegQueryValueExW", status));
            }
            if value_type != REG_SZ && value_type != REG_EXPAND_SZ {
                return Ok(None);
            }
            bytes.truncate(data_size as usize);
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            let end = units
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(units.len());
            Ok(Some(RegistryValue::Text(String::from_utf16_lossy(
                &units[..end],
            ))))
        }
        REG_DWORD => {
            if size != 4 {
                return Ok(None);
            }
            let mut value: u32 = 0;
            let mut data_size = 4u32;
            let status = unsafe {
                RegQueryValueExW(
                    key,
                    wide_name.as_ptr(),
                    ptr::null(),
                    &mut value_type,
                    (&mut value as *mut u32).cast::<u8>(),
                    &mut data_size,
                )
            };
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if status != ERROR_SUCCESS {
                return Err(registry_error("RegQueryValueExW", status));
            }
            if value_type != REG_DWORD || data_size != 4 {
                return Ok(None);
            }
            Ok(Some(RegistryValue::Dword(value)))
        }
        _ => Ok(None),
    }
}

/// Lê valores de `HKLM\<subkey>` (`REG_SZ`/`REG_EXPAND_SZ` -> `Text`,
/// `REG_DWORD` -> `Dword`); chave inexistente -> `Ok(Vec::new())`.
///
/// Tipos não suportados são ignorados.
#[cfg(windows)]
pub fn hklm_read_values(subkey: &str) -> Result<Vec<(String, RegistryValue)>, String> {
    let access = KEY_QUERY_VALUE | KEY_WOW64_64KEY;
    let Some(key) = open_hklm_read(subkey, access)? else {
        return Ok(Vec::new());
    };

    let mut names = Vec::new();
    let mut index: u32 = 0;
    let mut name_buf = vec![0u16; 256];
    loop {
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumValueW(
                key,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        match status {
            ERROR_SUCCESS => {
                names.push(String::from_utf16_lossy(&name_buf[..name_len as usize]));
                index += 1;
            }
            ERROR_NO_MORE_ITEMS => break,
            ERROR_MORE_DATA => {
                name_buf.resize(name_buf.len() * 2, 0);
            }
            other => {
                close_key(key);
                return Err(registry_error("RegEnumValueW", other));
            }
        }
    }

    let mut values = Vec::new();
    for name in names {
        match query_hklm_value(key, &name) {
            Ok(Some(value)) => values.push((name, value)),
            Ok(None) => {}
            Err(error) => {
                close_key(key);
                return Err(error);
            }
        }
    }
    close_key(key);
    Ok(values)
}

#[cfg(not(windows))]
pub fn hklm_enum_subkeys(_subkey: &str) -> Result<Vec<String>, String> {
    Err("leitura do registo requer Windows".to_owned())
}

#[cfg(not(windows))]
pub fn hklm_read_values(_subkey: &str) -> Result<Vec<(String, RegistryValue)>, String> {
    Err("leitura do registo requer Windows".to_owned())
}

#[cfg(windows)]
fn registry_write_error(operation: &str, status: u32) -> String {
    if status == ERROR_ACCESS_DENIED {
        format!(
            "{operation} falhou: acesso negado ao registo (HKLM exige permissões de administrador; executa o PaperPC como administrador ou usa a aplicação Windhawk)"
        )
    } else {
        registry_error(operation, status)
    }
}

/// Escreve um valor `REG_DWORD` em `HKLM\<subkey>` (chave existente).
///
/// Abre a chave com `KEY_SET_VALUE | KEY_WOW64_64KEY`, define o valor e fecha
/// a chave. Não cria chaves nem pede elevação; acesso negado devolve um erro
/// legível a mencionar permissões/administrador.
#[cfg(windows)]
pub fn hklm_set_dword(subkey: &str, name: &str, value: u32) -> Result<(), String> {
    let wide_subkey = wide(subkey);
    let mut key: HKEY = ptr::null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            wide_subkey.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(registry_write_error("RegOpenKeyExW", status));
    }

    let wide_name = wide(name);
    let bytes = value.to_le_bytes();
    let status = unsafe {
        RegSetValueExW(
            key,
            wide_name.as_ptr(),
            0,
            REG_DWORD,
            bytes.as_ptr(),
            bytes.len() as u32,
        )
    };
    close_key(key);
    if status != ERROR_SUCCESS {
        return Err(registry_write_error("RegSetValueExW", status));
    }
    Ok(())
}

/// Escreve um valor `REG_DWORD` em `HKLM\<subkey>`; requer Windows.
#[cfg(not(windows))]
pub fn hklm_set_dword(_subkey: &str, _name: &str, _value: u32) -> Result<(), String> {
    Err("escrita no registo requer Windows".to_owned())
}

/// Devolve o comando actualmente registado para o auto-arranque, se existir.
pub fn autostart_command() -> Option<String> {
    let key = open_run_key(KEY_QUERY_VALUE).ok()?;
    let value_name = wide(RUN_VALUE);
    let mut value_type = 0u32;
    let mut size = 0u32;
    let query = unsafe {
        RegQueryValueExW(
            key,
            value_name.as_ptr(),
            ptr::null(),
            &mut value_type,
            ptr::null_mut(),
            &mut size,
        )
    };
    if query != ERROR_SUCCESS || value_type != REG_SZ || size == 0 {
        close_key(key);
        return None;
    }
    let mut bytes = vec![0u8; size as usize];
    let status = unsafe {
        RegQueryValueExW(
            key,
            value_name.as_ptr(),
            ptr::null(),
            &mut value_type,
            bytes.as_mut_ptr(),
            &mut size,
        )
    };
    close_key(key);
    if status != ERROR_SUCCESS {
        return None;
    }
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let end = units
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..end]))
}

/// Activa ou desactiva o arranque automático do PaperPC com o Windows.
///
/// `minimized` acrescenta `--minimized` ao comando para abrir oculto na bandeja.
pub fn set_autostart(enabled: bool, minimized: bool) -> Result<(), String> {
    let key = open_run_key(KEY_QUERY_VALUE | KEY_SET_VALUE)?;
    let value_name = wide(RUN_VALUE);
    let result = if enabled {
        let exe = std::env::current_exe()
            .map_err(|error| format!("não foi possível obter o executável: {error}"))?;
        let command = if minimized {
            format!("\"{}\" ui --minimized", exe.display())
        } else {
            format!("\"{}\" ui", exe.display())
        };
        let mut encoded: Vec<u16> = command.encode_utf16().collect();
        encoded.push(0);
        let bytes =
            unsafe { std::slice::from_raw_parts(encoded.as_ptr() as *const u8, encoded.len() * 2) };
        let status = unsafe {
            RegSetValueExW(
                key,
                value_name.as_ptr(),
                0,
                REG_SZ,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!(
                "RegSetValueExW falhou: {}",
                io::Error::from_raw_os_error(status as i32)
            ))
        }
    } else {
        let status = unsafe { RegDeleteValueW(key, value_name.as_ptr()) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!(
                "RegDeleteValueW falhou: {}",
                io::Error::from_raw_os_error(status as i32)
            ))
        }
    };
    close_key(key);
    result
}

/// Liga a saída às consolas do processo pai quando o executável é GUI.
#[cfg(windows)]
pub fn attach_parent_console() -> bool {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
        STD_OUTPUT_HANDLE,
    };
    let name = wide("CONOUT$");
    unsafe {
        // Se stdout/stderr já foram redirecionados (pipe/ficheiro), preserva-os.
        let existing = GetStdHandle(STD_OUTPUT_HANDLE);
        if !existing.is_null() && existing != INVALID_HANDLE_VALUE {
            return true;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return false;
        }
        let handle = CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        );
        if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
            let _ = SetStdHandle(STD_OUTPUT_HANDLE, handle);
            let _ = SetStdHandle(STD_ERROR_HANDLE, handle);
            true
        } else {
            false
        }
    }
}

#[cfg(windows)]
pub fn pick_file_dialog(title: &str) -> Option<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };
    let mut buffer = vec![0u16; 32768];
    let filter: Vec<u16> = "Wallpapers (*.mp4;*.webm;*.mov;*.mkv;*.gif;*.png;*.jpg;*.bmp;*.pkg;*.tex;*.zip)\0*.mp4;*.m4v;*.mov;*.wmv;*.avi;*.mkv;*.webm;*.bmp;*.png;*.jpg;*.jpeg;*.gif;*.pkg;*.tex;*.zip\0Todos os ficheiros\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title_wide = wide(title);
    let mut dialog = OPENFILENAMEW::default();
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.nFilterIndex = 1;
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.lpstrTitle = title_wide.as_ptr();
    dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    let ok = unsafe { GetOpenFileNameW(&mut dialog) };
    if ok == 0 {
        return None;
    }
    let end = buffer.iter().position(|value| *value == 0).unwrap_or(0);
    if end == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(OsString::from_wide(
        &buffer[..end],
    )))
}

#[cfg(windows)]
pub fn pick_folder_dialog(title: &str) -> Option<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
        COINIT_DISABLE_OLE1DDE,
    };
    use windows_sys::Win32::UI::Shell::{
        SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
        BROWSEINFOW,
    };
    let initialized = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    } >= 0;
    let title_wide = wide(title);
    let mut display = vec![0u16; 260];
    let mut browse = BROWSEINFOW::default();
    browse.pszDisplayName = display.as_mut_ptr();
    browse.lpszTitle = title_wide.as_ptr();
    browse.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    let pidl = unsafe { SHBrowseForFolderW(&browse) };
    if pidl.is_null() {
        if initialized {
            unsafe { CoUninitialize() };
        }
        return None;
    }
    let mut path_buffer = vec![0u16; 32768];
    let ok = unsafe { SHGetPathFromIDListW(pidl, path_buffer.as_mut_ptr()) };
    unsafe {
        CoTaskMemFree(pidl as *const std::ffi::c_void);
    }
    if initialized {
        unsafe { CoUninitialize() };
    }
    if ok == 0 {
        return None;
    }
    let end = path_buffer
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(0);
    if end == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(OsString::from_wide(
        &path_buffer[..end],
    )))
}

#[cfg(windows)]
fn shell_execute(operation: &str, target: &str, parameters: Option<&str>) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let operation = wide(operation);
    let target_wide = wide(target);
    let parameters: Option<Vec<u16>> = parameters.map(wide);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            target_wide.as_ptr(),
            parameters
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result > 32 {
        Ok(())
    } else {
        Err(format!(
            "ShellExecuteW falhou (código {result}) para '{target}'"
        ))
    }
}

/// Valida `mod_id` e devolve o deeplink oficial `windhawk://mods/<id>`.
///
/// Aceita apenas IDs não vazios, com até 128 bytes e compostos por ASCII
/// alfanumérico, `-` ou `_`; rejeita espaços, controlos, `.`/`..` e restantes
/// caracteres.
pub fn windhawk_mod_link(mod_id: &str) -> Result<String, String> {
    if mod_id.is_empty() {
        return Err("identificador de mod inválido: está vazio".to_owned());
    }
    if mod_id.len() > 128 {
        return Err("identificador de mod inválido: excede 128 bytes".to_owned());
    }
    if !mod_id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(format!(
            "identificador de mod inválido: '{mod_id}' (apenas letras, dígitos, '-' e '_')"
        ));
    }
    Ok(format!("windhawk://mods/{mod_id}"))
}

/// Abre a página de um mod no Windhawk através do deeplink oficial.
#[cfg(windows)]
pub fn open_windhawk_mod(mod_id: &str) -> Result<(), String> {
    let link = windhawk_mod_link(mod_id)?;
    shell_execute("open", &link, None)
}

/// Abre a página de um mod no Windhawk; requer Windows.
#[cfg(not(windows))]
pub fn open_windhawk_mod(_mod_id: &str) -> Result<(), String> {
    Err("abrir o Windhawk requer Windows".to_owned())
}

/// Diálogo nativo para escolher um ficheiro de tema/configuração YAML/tema.
#[cfg(windows)]
pub fn pick_theme_file_dialog(title: &str) -> Option<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };
    let mut buffer = vec![0u16; 32768];
    let filter: Vec<u16> =
        "Temas/configurações (*.yaml;*.yml;*.txt)\0*.yaml;*.yml;*.txt\0Todos os ficheiros\0*.*\0\0"
            .encode_utf16()
            .collect();
    let title_wide = wide(title);
    let mut dialog = OPENFILENAMEW::default();
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.nFilterIndex = 1;
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.lpstrTitle = title_wide.as_ptr();
    dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    let ok = unsafe { GetOpenFileNameW(&mut dialog) };
    if ok == 0 {
        return None;
    }
    let end = buffer.iter().position(|value| *value == 0).unwrap_or(0);
    if end == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(OsString::from_wide(
        &buffer[..end],
    )))
}

/// Diálogo de ficheiro de tema; requer Windows.
#[cfg(not(windows))]
pub fn pick_theme_file_dialog(_title: &str) -> Option<std::path::PathBuf> {
    None
}

/// Diálogo nativo para escolher um ficheiro de mod PaperPC ou tema/configuração.
#[cfg(windows)]
pub fn pick_mod_file_dialog(title: &str) -> Option<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };
    let mut buffer = vec![0u16; 32768];
    let filter: Vec<u16> = "Mods e temas (*.json;*.yaml;*.yml;*.txt;*.cpp)\0*.json;*.yaml;*.yml;*.txt;*.cpp\0Todos os ficheiros\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title_wide = wide(title);
    let mut dialog = OPENFILENAMEW::default();
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.nFilterIndex = 1;
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.lpstrTitle = title_wide.as_ptr();
    dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    let ok = unsafe { GetOpenFileNameW(&mut dialog) };
    if ok == 0 {
        return None;
    }
    let end = buffer.iter().position(|value| *value == 0).unwrap_or(0);
    if end == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(OsString::from_wide(
        &buffer[..end],
    )))
}

/// Diálogo de ficheiro de mod/tema; requer Windows.
#[cfg(not(windows))]
pub fn pick_mod_file_dialog(_title: &str) -> Option<std::path::PathBuf> {
    None
}

fn valid_web_url(url: &str) -> bool {
    let url = url.trim();
    (url.starts_with("https://") || url.starts_with("http://"))
        && url.len() <= 2048
        && !url.chars().any(char::is_control)
}

/// Abre um URL http/https no navegador predefinido do utilizador.
#[cfg(windows)]
pub fn open_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if !valid_web_url(url) {
        return Err(
            "apenas URLs http/https válidos são permitidos (máx. 2048 caracteres)".to_owned(),
        );
    }
    shell_execute("open", url, None)
}

/// Abre um ficheiro local com a aplicação predefinida; para `.lua` tenta o
/// editor associado e recorre ao Notepad se não houver associação.
#[cfg(windows)]
pub fn open_file(path: &std::path::Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("ficheiro inexistente: '{}'", path.display()));
    }
    let text = path
        .to_str()
        .ok_or_else(|| "o caminho do ficheiro não é UTF-8 válido".to_owned())?;
    if shell_execute("open", text, None).is_ok() {
        return Ok(());
    }
    let quoted = format!("\"{}\"", text.replace('"', "\\\""));
    shell_execute("open", "notepad.exe", Some(&quoted))
}

#[cfg(not(windows))]
pub fn open_url(_url: &str) -> Result<(), String> {
    Err("abrir URLs requer Windows".to_owned())
}

#[cfg(not(windows))]
pub fn open_file(_path: &std::path::Path) -> Result<(), String> {
    Err("abrir ficheiros requer Windows".to_owned())
}

#[cfg(not(windows))]
pub fn attach_parent_console() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::{valid_web_url, windhawk_mod_link};

    #[test]
    fn windhawk_mod_link_builds_official_deeplink() {
        assert_eq!(
            windhawk_mod_link("windows-11-taskbar-styler").unwrap(),
            "windhawk://mods/windows-11-taskbar-styler"
        );
        assert_eq!(
            windhawk_mod_link("mod_1-A").unwrap(),
            "windhawk://mods/mod_1-A"
        );
    }

    #[test]
    fn windhawk_mod_link_rejects_invalid_ids() {
        for invalid in [
            "",
            ".",
            "..",
            "../x",
            "a/b",
            "a\\b",
            "a b",
            "a?b",
            "a\nb",
            "a:b",
            "café",
            &"a".repeat(129),
        ] {
            assert!(
                windhawk_mod_link(invalid).is_err(),
                "esperava erro para '{invalid}'"
            );
        }
        assert!(windhawk_mod_link(&"a".repeat(128)).is_ok());
    }

    #[test]
    fn web_url_validation_rejects_unsafe_schemes() {
        assert!(valid_web_url("https://moewalls.com/"));
        assert!(valid_web_url("http://motionbgs.com"));
        assert!(!valid_web_url("javascript:alert(1)"));
        assert!(!valid_web_url("file:///C:/Windows/System32/calc.exe"));
        assert!(!valid_web_url("https://example.com/\nmalicious"));
        assert!(!valid_web_url(""));
    }
}
