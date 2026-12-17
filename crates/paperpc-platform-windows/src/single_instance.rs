use std::io;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

const UI_MUTEX_NAME: &str = r"Local\PaperPC.SettingsUI";
const UI_WINDOW_TITLE: &str = "PaperPC";

pub struct UiInstanceGuard(HANDLE);

impl Drop for UiInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

pub fn acquire_ui_instance() -> Result<Option<UiInstanceGuard>, String> {
    let instance = acquire_named_ui_instance(UI_MUTEX_NAME)?;
    if instance.is_none() {
        activate_existing_ui();
    }
    Ok(instance)
}

fn acquire_named_ui_instance(name: &str) -> Result<Option<UiInstanceGuard>, String> {
    let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
    if handle.is_null() {
        return Err(format!(
            "CreateMutexW falhou ao garantir uma única interface: {}",
            io::Error::last_os_error()
        ));
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            CloseHandle(handle);
        }
        return Ok(None);
    }
    Ok(Some(UiInstanceGuard(handle)))
}

pub fn activate_existing_ui() -> bool {
    let title: Vec<u16> = UI_WINDOW_TITLE
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    for _ in 0..20 {
        let window = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if !window.is_null() {
            unsafe {
                ShowWindow(window, SW_RESTORE);
                SetForegroundWindow(window);
            }
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::acquire_named_ui_instance;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn only_one_process_acquires_the_same_ui_mutex() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after UNIX epoch")
            .as_nanos();
        let name = format!(
            r"Local\PaperPC.UiInstanceTest-{}-{nonce}",
            std::process::id()
        );

        let first = acquire_named_ui_instance(&name)
            .expect("first mutex acquisition should succeed")
            .expect("first process should own the UI mutex");
        assert!(
            acquire_named_ui_instance(&name)
                .expect("duplicate mutex check should succeed")
                .is_none(),
            "second process must not acquire the same UI mutex"
        );
        drop(first);
        assert!(acquire_named_ui_instance(&name)
            .expect("mutex should be reusable after owner exits")
            .is_some());
    }
}
