//! Lock interprocessos e substituição atómica de ficheiros no Windows.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_LOCK_VIOLATION, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, LockFileEx, MoveFileExW, UnlockFileEx, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_DATA, LOCKFILE_EXCLUSIVE_LOCK,
    LOCKFILE_FAIL_IMMEDIATELY, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, OPEN_ALWAYS,
};
use windows_sys::Win32::System::IO::OVERLAPPED;

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Lock exclusivo associado a um ficheiro. `Drop` liberta o lock.
pub struct FileLock {
    handle: HANDLE,
}

impl Drop for FileLock {
    fn drop(&mut self) {
        if self.handle != INVALID_HANDLE_VALUE && !self.handle.is_null() {
            let mut overlapped = OVERLAPPED::default();
            unsafe {
                UnlockFileEx(self.handle, 0, u32::MAX, u32::MAX, &mut overlapped);
                CloseHandle(self.handle);
            }
        }
    }
}

/// Ficheiro auxiliar ao lado de `target` (não substitui o destino).
pub fn lock_path_for(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    target.with_file_name(name)
}

/// Tenta adquirir o lock exclusivo durante `timeout`, sem bloquear indefinidamente.
pub fn lock_file(path: &Path, timeout: Duration) -> Result<FileLock, String> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("não foi possível criar '{}': {error}", parent.display()))?;
    }

    let wide_path = wide(path);
    let handle = unsafe {
        CreateFileW(
            wide_path.as_ptr(),
            FILE_WRITE_DATA,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(format!(
            "não foi possível abrir '{}' para lock: {}",
            path.display(),
            io::Error::last_os_error()
        ));
    }

    let deadline = Instant::now() + timeout;
    loop {
        let mut overlapped = OVERLAPPED::default();
        let locked = unsafe {
            LockFileEx(
                handle,
                LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                0,
                u32::MAX,
                u32::MAX,
                &mut overlapped,
            )
        };
        if locked != 0 {
            return Ok(FileLock { handle });
        }

        let error = unsafe { GetLastError() };
        if error != ERROR_LOCK_VIOLATION {
            unsafe {
                CloseHandle(handle);
            }
            return Err(format!(
                "LockFileEx falhou: {}",
                io::Error::from_raw_os_error(error as i32)
            ));
        }
        if Instant::now() >= deadline {
            unsafe {
                CloseHandle(handle);
            }
            return Err(format!(
                "estado ativo em uso por outro processo após {:?}",
                timeout
            ));
        }
        thread::sleep(Duration::from_millis(25));
    }
}

/// Substitui `from` por `to` de forma atómica no sistema de ficheiros.
pub fn replace_file(from: &Path, to: &Path) -> Result<(), String> {
    let from_wide = wide(from);
    let to_wide = wide(to);
    let replaced = unsafe {
        MoveFileExW(
            from_wide.as_ptr(),
            to_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if replaced == 0 {
        return Err(format!(
            "MoveFileExW falhou ao substituir '{}': {}",
            to.display(),
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "paperpc-lock-{name}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn lock_is_exclusive_between_threads() {
        let dir = temp_dir("exclusive");
        let path = dir.join("state.lock");
        let first = lock_file(&path, Duration::from_millis(100)).unwrap();

        let (tx, rx) = mpsc::channel();
        let second_path = path.clone();
        let check = thread::spawn(move || {
            let result = lock_file(&second_path, Duration::from_millis(80));
            tx.send(result.map(|_| ())).unwrap();
        });
        let second = rx.recv().unwrap();
        assert!(
            second.is_err(),
            "segundo lock devia falhar enquanto o primeiro existe"
        );
        check.join().unwrap();

        drop(first);
        // Depois de libertar, o lock volta a estar disponível.
        let again = lock_file(&path, Duration::from_millis(200));
        assert!(again.is_ok());
        drop(again);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn replace_existing_file_is_atomic() {
        let dir = temp_dir("replace");
        let target = dir.join("active.conf");
        let temporary = dir.join("active.tmp");
        fs::write(&target, "old").unwrap();
        fs::write(&temporary, "new").unwrap();

        replace_file(&temporary, &target).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        assert!(!temporary.exists());
        assert!(replace_file(&temporary, &target).is_err());

        let _ = fs::remove_dir_all(dir);
    }
}
