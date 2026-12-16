//! Preferências de sistema do PaperPC no registo do utilizador actual.
//!
//! Só toca em `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run` e nunca
//! pede elevação nem altera políticas de máquina.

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

#[cfg(not(windows))]
pub fn attach_parent_console() -> bool {
    false
}
