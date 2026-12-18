//! Injecao nativa de DLL do PaperPC (OpenProcess + VirtualAllocEx +
//! CreateRemoteThread(LoadLibraryW) + chamada remota de exportacao).
//!
//! Requer consentimento explicito na UI; nao eleva privilegios e devolve
//! erros Win32 claros quando o processo alvo nao permite acesso.

use std::ffi::c_void;
use std::path::Path;

use windows_sys::Win32::Foundation::{
    CloseHandle, FreeLibrary, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, Process32FirstW, Process32NextW,
    MODULEENTRY32W, PROCESSENTRY32W, TH32CS_SNAPMODULE, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LoadLibraryExW, DONT_RESOLVE_DLL_REFERENCES,
};
use windows_sys::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows_sys::Win32::System::Threading::{
    CreateRemoteThread, GetCurrentProcessId, GetExitCodeProcess, GetExitCodeThread, IsWow64Process,
    OpenProcess, WaitForSingleObject, PROCESS_CREATE_THREAD, PROCESS_QUERY_INFORMATION,
    PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
}

pub fn is_process_64bit(pid: u32) -> Result<bool, String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid);
        if handle.is_null() {
            return Err(format!(
                "OpenProcess({pid}) falhou: {}",
                std::io::Error::last_os_error()
            ));
        }
        let mut wow64 = 0i32;
        let ok = IsWow64Process(handle, &mut wow64);
        let error = std::io::Error::last_os_error();
        CloseHandle(handle);
        if ok == 0 {
            return Err(format!("IsWow64Process({pid}) falhou: {error}"));
        }
        Ok(wow64 == 0)
    }
}

pub fn list_processes() -> Vec<ProcessInfo> {
    let mut processes = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return processes;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let name = wide_array_to_string(&entry.szExeFile);
                if !name.is_empty() {
                    processes.push(ProcessInfo {
                        pid: entry.th32ProcessID,
                        name,
                    });
                }
                entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    processes
}

/// Encontra processos cujo nome corresponde ao alvo (sem distinguir
/// maiusculas/minusculas; aceita `*` como curinga simples).
pub fn find_processes(target: &str) -> Vec<ProcessInfo> {
    let needle = target
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(target)
        .trim()
        .to_ascii_lowercase();
    list_processes()
        .into_iter()
        .filter(|process| {
            let name = process.name.to_ascii_lowercase();
            if needle.contains('*') {
                wildcard_match(&needle, &name)
            } else {
                name == needle
            }
        })
        .collect()
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut cursor = 0usize;
    if let Some(first) = parts.first() {
        if !first.is_empty() {
            if !text[cursor..].starts_with(first) {
                return false;
            }
            cursor += first.len();
        }
    }
    let last_index = parts.len() - 1;
    for (index, part) in parts.iter().enumerate().skip(1) {
        if part.is_empty() {
            continue;
        }
        if index == last_index {
            return text[cursor..].ends_with(part);
        }
        match text[cursor..].find(part) {
            Some(position) => cursor += position + part.len(),
            None => return false,
        }
    }
    true
}

fn wide_array_to_string(buffer: &[u16]) -> String {
    let length = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..length])
}

fn wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn remote_module_base(pid: u32, file_name: &str) -> Option<usize> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return None;
        }
        let mut entry: MODULEENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
        let wanted = file_name.to_ascii_lowercase();
        let mut found = None;
        if Module32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let name = wide_array_to_string(&entry.szModule).to_ascii_lowercase();
                let path_name = wide_array_to_string(&entry.szExePath)
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if name == wanted || path_name == wanted {
                    found = Some(entry.modBaseAddr as usize);
                    break;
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

fn local_export_offset(dll_path: &Path, export_name: &str) -> Result<usize, String> {
    let wide = wide_null(&dll_path.to_string_lossy());
    unsafe {
        let module = LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            DONT_RESOLVE_DLL_REFERENCES,
        );
        if module.is_null() {
            return Err(format!(
                "LoadLibraryExW('{}') falhou: {}",
                dll_path.display(),
                std::io::Error::last_os_error()
            ));
        }
        let mut c_name = export_name.as_bytes().to_vec();
        c_name.push(0);
        let proc = GetProcAddress(module, c_name.as_ptr());
        let result = match proc {
            Some(function) => Ok(function as usize - module as usize),
            None => Err(format!(
                "exportacao '{export_name}' nao encontrada em '{}'",
                dll_path.display()
            )),
        };
        FreeLibrary(module);
        result
    }
}

unsafe fn alloc_remote_string(process: HANDLE, text: &str) -> Result<*mut c_void, String> {
    let wide = wide_null(text);
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    let memory = VirtualAllocEx(
        process,
        std::ptr::null(),
        byte_len,
        MEM_COMMIT | MEM_RESERVE,
        PAGE_READWRITE,
    );
    if memory.is_null() {
        return Err(format!(
            "VirtualAllocEx falhou: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut written = 0usize;
    let ok = WriteProcessMemory(
        process,
        memory,
        wide.as_ptr() as *const c_void,
        byte_len,
        &mut written,
    );
    if ok == 0 || written != byte_len {
        let error = std::io::Error::last_os_error();
        VirtualFreeEx(process, memory, 0, MEM_RELEASE);
        return Err(format!("WriteProcessMemory falhou: {error}"));
    }
    Ok(memory)
}

unsafe fn run_remote_thread(
    process: HANDLE,
    start: usize,
    parameter: *const c_void,
    timeout_ms: u32,
) -> Result<u32, String> {
    let thread = CreateRemoteThread(
        process,
        std::ptr::null(),
        0,
        Some(std::mem::transmute::<
            usize,
            unsafe extern "system" fn(*mut c_void) -> u32,
        >(start)),
        parameter,
        0,
        std::ptr::null_mut(),
    );
    if thread.is_null() {
        return Err(format!(
            "CreateRemoteThread falhou: {}",
            std::io::Error::last_os_error()
        ));
    }
    let wait = WaitForSingleObject(thread, timeout_ms);
    let mut exit_code = 0u32;
    let read_ok = if wait == WAIT_OBJECT_0 {
        GetExitCodeThread(thread, &mut exit_code)
    } else {
        0
    };
    let wait_error = std::io::Error::last_os_error();
    CloseHandle(thread);
    if wait != WAIT_OBJECT_0 {
        return Err(format!(
            "thread remota nao terminou em {timeout_ms} ms ({wait_error})"
        ));
    }
    if read_ok == 0 {
        return Err(format!(
            "GetExitCodeThread falhou: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(exit_code)
}

/// Injeta `host_dll` no processo `pid` e chama `PaperPcEngineInit` com o
/// caminho `config_path` (UTF-8 no sistema local).
pub fn inject_host(
    pid: u32,
    host_dll: &Path,
    config_path: &Path,
    timeout_ms: u32,
) -> Result<(), String> {
    if pid == std::process::id() {
        return Err("recusado: injetar no proprio processo PaperPC".to_owned());
    }
    if !host_dll.is_file() {
        return Err(format!(
            "DLL do motor nao encontrada: '{}'",
            host_dll.display()
        ));
    }
    if !is_process_64bit(pid)? {
        return Err(format!(
            "processo {pid} e 32-bit; o motor PaperPC actual so suporta x64"
        ));
    }

    let dll_text = host_dll.to_string_lossy().to_string();
    let config_text = config_path.to_string_lossy().to_string();
    let file_name = host_dll
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "nome de DLL invalido".to_owned())?
        .to_owned();
    let export_offset = local_export_offset(host_dll, "PaperPcEngineInit")?;

    unsafe {
        let access = PROCESS_CREATE_THREAD
            | PROCESS_QUERY_INFORMATION
            | PROCESS_VM_OPERATION
            | PROCESS_VM_WRITE
            | PROCESS_VM_READ;
        let process = OpenProcess(access, 0, pid);
        if process.is_null() {
            return Err(format!(
                "OpenProcess({pid}) falhou ({}); processos elevados exigem execucao elevada e consentimento",
                std::io::Error::last_os_error()
            ));
        }

        let result = (|| -> Result<(), String> {
            let dll_remote = alloc_remote_string(process, &dll_text)?;
            let config_remote = alloc_remote_string(process, &config_text)?;

            let kernel32 = GetModuleHandleW(wide_null("kernel32.dll").as_ptr());
            let mut load_name = b"LoadLibraryW\0".to_vec();
            let load_library = GetProcAddress(kernel32, load_name.as_mut_ptr())
                .map(|function| function as usize)
                .ok_or_else(|| "LoadLibraryW nao resolvido".to_owned())?;
            let load_exit = run_remote_thread(process, load_library, dll_remote, timeout_ms)?;
            VirtualFreeEx(process, dll_remote, 0, MEM_RELEASE);

            // O codigo de saida de CreateRemoteThread e DWORD: o HMODULE x64
            // pode chegar truncado a 0. Confirma sempre pelo snapshot de modulos.
            let module_base = remote_module_base(pid, &file_name).ok_or_else(|| {
                format!(
                    "LoadLibraryW remoto falhou (codigo {load_exit}): modulo '{file_name}' nao carregado no processo {pid}"
                )
            })?;
            let init_address = module_base + export_offset;
            let init_exit = run_remote_thread(process, init_address, config_remote, timeout_ms)?;
            VirtualFreeEx(process, config_remote, 0, MEM_RELEASE);
            if init_exit != 0 {
                return Err(format!(
                    "PaperPcEngineInit devolveu erro {init_exit}; ver o log do motor"
                ));
            }
            Ok(())
        })();

        CloseHandle(process);
        result
    }
}

/// Chama `PaperPcEngineShutdown` no processo alvo se a DLL do motor estiver
/// carregada.
pub fn shutdown_host(pid: u32, host_dll: &Path, timeout_ms: u32) -> Result<(), String> {
    if pid == std::process::id() {
        return Ok(());
    }
    if !is_process_64bit(pid)? {
        return Ok(());
    }
    let file_name = host_dll
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "nome de DLL invalido".to_owned())?
        .to_owned();
    let Some(module_base) = remote_module_base(pid, &file_name) else {
        return Ok(());
    };
    let export_offset = local_export_offset(host_dll, "PaperPcEngineShutdown")?;
    unsafe {
        let access = PROCESS_CREATE_THREAD | PROCESS_QUERY_INFORMATION | PROCESS_VM_OPERATION;
        let process = OpenProcess(access, 0, pid);
        if process.is_null() {
            return Err(format!(
                "OpenProcess({pid}) falhou: {}",
                std::io::Error::last_os_error()
            ));
        }
        let result = run_remote_thread(
            process,
            module_base + export_offset,
            std::ptr::null(),
            timeout_ms,
        )
        .map(|_| ());
        if result.is_ok() {
            // Depois de desligar hooks/Lua, tenta libertar a DLL do processo
            // para não ficar presa (se o COM ainda a referenciar, fica apenas
            // inerte até o processo terminar).
            let kernel32 = GetModuleHandleW(wide_null("kernel32.dll").as_ptr());
            let mut free_name = b"FreeLibrary\0".to_vec();
            if let Some(free_library) = GetProcAddress(kernel32, free_name.as_mut_ptr()) {
                let _ = run_remote_thread(
                    process,
                    free_library as usize,
                    module_base as *const c_void,
                    timeout_ms,
                );
            }
        }
        CloseHandle(process);
        result
    }
}

/// Desliga os hooks e tenta libertar a DLL do alvo, pedindo elevação (UAC).
pub fn shutdown_host_elevated(pid: u32, host_dll: &Path, timeout_ms: u32) -> Result<(), String> {
    let arguments = vec![
        "--elevated-shutdown".to_owned(),
        pid.to_string(),
        host_dll.to_string_lossy().into_owned(),
        timeout_ms.to_string(),
    ];
    match run_elevated_self(&arguments)? {
        0 => Ok(()),
        2 => {
            let detail =
                std::fs::read_to_string(host_dll.with_file_name("elevated-shutdown-error.txt"))
                    .unwrap_or_default();
            if detail.trim().is_empty() {
                Err("o processo elevado nao conseguiu desligar o motor no processo alvo".to_owned())
            } else {
                Err(detail.trim().to_owned())
            }
        }
        other => Err(format!("o helper elevado terminou com codigo {other}")),
    }
}

fn quote_argument(argument: &str) -> String {
    if argument.contains('"') {
        return format!("\"{}\"", argument.replace('"', ""));
    }
    if argument.is_empty() || argument.contains([' ', '\t']) {
        format!("\"{argument}\"")
    } else {
        argument.to_owned()
    }
}

/// Executa o proprio executavel elevado (UAC `runas`) com os argumentos
/// indicados, escondido, e devolve o codigo de saida.
fn run_elevated_self(arguments: &[String]) -> Result<u32, String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("nao foi possivel localizar o executavel PaperPC: {error}"))?;
    let parameters = arguments
        .iter()
        .map(|argument| quote_argument(argument))
        .collect::<Vec<_>>()
        .join(" ");
    let verb = wide_null("runas");
    let file = wide_null(&exe.to_string_lossy());
    let params = wide_null(&parameters);
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = SW_HIDE;
        if ShellExecuteExW(&mut info) == 0 {
            let error = std::io::Error::last_os_error();
            let code = error.raw_os_error().unwrap_or(0);
            if code == 1223 {
                return Err("elevacao cancelada pelo utilizador (UAC)".to_owned());
            }
            return Err(format!("pedido de elevacao falhou: {error}"));
        }
        if info.hProcess.is_null() {
            return Err("ShellExecuteExW nao devolveu o processo elevado".to_owned());
        }
        let wait = WaitForSingleObject(info.hProcess, 120_000);
        let mut exit_code = 0u32;
        let read_ok = GetExitCodeProcess(info.hProcess, &mut exit_code);
        CloseHandle(info.hProcess);
        if wait != WAIT_OBJECT_0 {
            return Err("o processo elevado nao terminou dentro do tempo previsto".to_owned());
        }
        if read_ok == 0 {
            return Err(format!(
                "GetExitCodeProcess falhou: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(exit_code)
    }
}

/// Injeta a DLL do motor pedindo elevacao (UAC) antes de tocar no processo
/// alvo. O proprio executavel PaperPC arranca elevado em modo helper.
pub fn inject_host_elevated(
    pid: u32,
    host_dll: &Path,
    config_path: &Path,
    timeout_ms: u32,
) -> Result<(), String> {
    let arguments = vec![
        "--elevated-inject".to_owned(),
        pid.to_string(),
        host_dll.to_string_lossy().into_owned(),
        config_path.to_string_lossy().into_owned(),
        timeout_ms.to_string(),
    ];
    match run_elevated_self(&arguments)? {
        0 => Ok(()),
        2 => {
            let detail =
                std::fs::read_to_string(config_path.with_file_name("elevated-inject-error.txt"))
                    .unwrap_or_default();
            if detail.trim().is_empty() {
                Err("o processo elevado nao conseguiu injetar o motor no processo alvo".to_owned())
            } else {
                Err(detail.trim().to_owned())
            }
        }
        other => Err(format!("o helper elevado terminou com codigo {other}")),
    }
}

pub fn current_process_id() -> u32 {
    unsafe { GetCurrentProcessId() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_current_process() {
        let processes = list_processes();
        assert!(processes
            .iter()
            .any(|process| process.pid == current_process_id()));
    }

    #[test]
    fn wildcard_matching() {
        assert!(wildcard_match("explorer.exe", "explorer.exe"));
        assert!(wildcard_match("*.exe", "notepad.exe"));
        assert!(wildcard_match("note*", "notepad.exe"));
        assert!(!wildcard_match("note*", "explorer.exe"));
    }

    #[test]
    fn rejects_self_injection() {
        let result = inject_host(
            current_process_id(),
            Path::new("nao_existe.dll"),
            Path::new("x"),
            100,
        );
        assert!(result.is_err());
    }
}
