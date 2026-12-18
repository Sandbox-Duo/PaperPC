//! Preferências de sistema do PaperPC no registo do utilizador actual.
//!
//! Só toca em `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run` e nunca
//! pede elevação nem altera políticas de máquina.
//!

use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GENERIC_READ, GENERIC_WRITE,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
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
    let filter: Vec<u16> =
        "Mods PaperPC (*.json;*.wh.cpp;*.cpp)\0*.json;*.wh.cpp;*.cpp\0Todos os ficheiros\0*.*\0\0"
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

/// True se o processo atual corre com token elevado (Administrador).
pub fn is_elevated() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) == 0 {
            return false;
        }
        let mut elevation: TOKEN_ELEVATION = std::mem::zeroed();
        let mut length = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
    #[cfg(not(windows))]
    false
}

fn quote_shell_argument(argument: &str) -> String {
    if argument.is_empty() || argument.contains([' ', '\t']) {
        format!("\"{}\"", argument.replace('"', ""))
    } else {
        argument.to_owned()
    }
}

/// Reinicia o proprio executavel elevado (UAC `runas`), preservando os
/// argumentos atuais. Devolve erro se o utilizador cancelar o UAC.
pub fn relaunch_elevated() -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::UI::Shell::{
            ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let exe = std::env::current_exe()
            .map_err(|error| format!("nao foi possivel localizar o executavel: {error}"))?;
        let parameters = std::env::args_os()
            .skip(1)
            .map(|argument| quote_shell_argument(&argument.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(" ");
        let exe_wide = wide(&exe.to_string_lossy());
        let params_wide = wide(&parameters);
        let verb = wide("runas");
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = exe_wide.as_ptr();
        info.lpParameters = params_wide.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut info) == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(1223) {
                return Err("elevacao cancelada pelo utilizador (UAC)".to_owned());
            }
            return Err(format!("pedido de elevacao falhou: {error}"));
        }
        if !info.hProcess.is_null() {
            CloseHandle(info.hProcess);
        }
        Ok(())
    }
    #[cfg(not(windows))]
    Err("elevacao requer Windows".to_owned())
}

#[cfg(test)]
mod tests {
    use super::valid_web_url;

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
