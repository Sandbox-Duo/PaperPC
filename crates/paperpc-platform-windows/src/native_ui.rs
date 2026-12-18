//! Diálogo Win32 nativo (sem egui) para confirmação de terminação e para
//! fallback quando a interface de controlo não consegue abrir.
//!
//! É uma janela com `Static`, `BS_AUTOCHECKBOX` e botões padrão do Windows; o
//! chamador fornece todos os textos (idioma à escolha da aplicação).

use std::ffi::c_void;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetStockObject, GetSysColorBrush, COLOR_BTNFACE, DEFAULT_GUI_FONT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetDlgItem, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, LoadCursorW, RegisterClassExW,
    SendMessageW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TranslateMessage,
    BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_ARROW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WM_CLOSE,
    WM_COMMAND, WM_CREATE, WM_NCDESTROY, WM_SETFONT, WNDCLASSEXW, WS_CAPTION, WS_CHILD,
    WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
};

const CLASS_NAME: &str = "PaperPCNativeDialog";
const ERROR_CLASS_ALREADY_EXISTS: i32 = 1410;
const CHECK_ID_BASE: i32 = 100;
const BST_UNCHECKED: WPARAM = 0;
const BST_CHECKED: WPARAM = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogItem {
    pub label: String,
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogButton {
    pub label: String,
    pub id: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogResult {
    /// Estado final de cada checkbox, pela ordem fornecida.
    pub checked: Vec<bool>,
    /// ID do botão carregado, ou 0 se a janela foi fechada/cancelada.
    pub button: i32,
}

struct DialogState {
    message: String,
    items: Vec<DialogItem>,
    buttons: Vec<DialogButton>,
    checked: Vec<bool>,
    done: bool,
    chosen: i32,
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn state_ptr(hwnd: HWND) -> *mut DialogState {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState }
}

fn dialog_height(item_count: usize) -> i32 {
    76 + (item_count as i32) * 28 + 14 + 30 + 18
}

fn apply_font(control: HWND) {
    if control.is_null() {
        return;
    }
    let font = unsafe { GetStockObject(DEFAULT_GUI_FONT) };
    if !font.is_null() {
        unsafe {
            SendMessageW(control, WM_SETFONT, font as usize, 1);
        }
    }
}

unsafe extern "system" fn dialog_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_CREATE => {
            let create =
                lparam as *const windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW;
            if !create.is_null() {
                let pointer = unsafe { (*create).lpCreateParams } as *mut DialogState;
                unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, pointer as isize) };
                let state = unsafe { &mut *pointer };
                let instance = unsafe { GetModuleHandleW(std::ptr::null()) };

                let message_text = wide(&state.message);
                let message_control = unsafe {
                    CreateWindowExW(
                        0,
                        wide("Static").as_ptr() as PCWSTR,
                        message_text.as_ptr() as PCWSTR,
                        WS_CHILD | WS_VISIBLE,
                        18,
                        16,
                        444,
                        52,
                        hwnd,
                        std::ptr::null_mut(),
                        instance,
                        std::ptr::null(),
                    )
                };
                apply_font(message_control);

                for (index, item) in state.items.iter().enumerate() {
                    let label = wide(&item.label);
                    let checkbox = unsafe {
                        CreateWindowExW(
                            0,
                            wide("Button").as_ptr() as PCWSTR,
                            label.as_ptr() as PCWSTR,
                            WS_CHILD | WS_VISIBLE | BS_AUTOCHECKBOX as u32,
                            18,
                            76 + index as i32 * 28,
                            444,
                            24,
                            hwnd,
                            (CHECK_ID_BASE + index as i32) as isize as *mut c_void,
                            instance,
                            std::ptr::null(),
                        )
                    };
                    apply_font(checkbox);
                    unsafe {
                        SendMessageW(
                            checkbox,
                            BM_SETCHECK,
                            if item.checked {
                                BST_CHECKED
                            } else {
                                BST_UNCHECKED
                            },
                            0,
                        );
                    }
                }

                let button_y = 76 + state.items.len() as i32 * 28 + 14;
                for (index, button) in state.buttons.iter().enumerate() {
                    let label = wide(&button.label);
                    let style = if index == 0 {
                        WS_CHILD | WS_VISIBLE | BS_DEFPUSHBUTTON as u32
                    } else {
                        WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32
                    };
                    let button_control = unsafe {
                        CreateWindowExW(
                            0,
                            wide("Button").as_ptr() as PCWSTR,
                            label.as_ptr() as PCWSTR,
                            style,
                            18 + index as i32 * 148,
                            button_y,
                            138,
                            30,
                            hwnd,
                            button.id as isize as *mut c_void,
                            instance,
                            std::ptr::null(),
                        )
                    };
                    apply_font(button_control);
                }
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_COMMAND => {
            let id = (wparam & 0xffff) as i32;
            let code = (wparam >> 16) as u32;
            let pointer = state_ptr(hwnd);
            if pointer.is_null() {
                return 0;
            }
            if code == BN_CLICKED && id >= CHECK_ID_BASE {
                let state = unsafe { &mut *pointer };
                let index = (id - CHECK_ID_BASE) as usize;
                if let Some(checked) = state.checked.get_mut(index) {
                    let control = unsafe { GetDlgItem(hwnd, id) };
                    *checked =
                        unsafe { SendMessageW(control, BM_GETCHECK, 0, 0) } == BST_CHECKED as isize;
                }
            } else if code == BN_CLICKED {
                let is_button = unsafe { &*pointer }
                    .buttons
                    .iter()
                    .any(|button| button.id == id);
                if is_button {
                    let state = unsafe { &mut *pointer };
                    state.done = true;
                    state.chosen = id;
                    unsafe { DestroyWindow(hwnd) };
                }
            }
            0
        }
        WM_CLOSE => {
            let pointer = state_ptr(hwnd);
            if !pointer.is_null() {
                let state = unsafe { &mut *pointer };
                state.done = true;
                state.chosen = 0;
            }
            unsafe { DestroyWindow(hwnd) };
            0
        }
        WM_NCDESTROY => {
            let pointer = state_ptr(hwnd);
            if !pointer.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(pointer));
                }
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

/// Mostra um diálogo Win32 modal e devolve o estado dos checkboxes e o botão.
/// Nenhum texto é fixo na biblioteca: título, mensagem, labels e botões vêm
/// da aplicação (que escolhe o idioma).
pub fn show_dialog(
    title: &str,
    message: &str,
    items: &[DialogItem],
    buttons: &[DialogButton],
) -> DialogResult {
    if items.is_empty() || buttons.is_empty() {
        return DialogResult {
            checked: Vec::new(),
            button: 0,
        };
    }

    let title_wide = wide(title);
    let state = Box::new(DialogState {
        message: message.to_owned(),
        items: items.to_vec(),
        buttons: buttons.to_vec(),
        checked: items.iter().map(|item| item.checked).collect(),
        done: false,
        chosen: 0,
    });

    let class = wide(CLASS_NAME);
    let class_ptr = class.as_ptr() as PCWSTR;
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let mut registration: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    registration.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    registration.style = CS_HREDRAW | CS_VREDRAW;
    registration.lpfnWndProc = Some(dialog_proc);
    registration.hInstance = instance;
    registration.hCursor = unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) };
    registration.hbrBackground = unsafe { GetSysColorBrush(COLOR_BTNFACE) };
    registration.lpszClassName = class_ptr;
    let atom = unsafe { RegisterClassExW(&registration) };
    if atom == 0 {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if code != ERROR_CLASS_ALREADY_EXISTS {
            return DialogResult {
                checked: Vec::new(),
                button: 0,
            };
        }
    }

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: 480,
        bottom: dialog_height(items.len()),
    };
    unsafe {
        AdjustWindowRectEx(&mut frame, style, 0, 0);
    }
    let window_width = frame.right - frame.left;
    let window_height = frame.bottom - frame.top;
    let screen_x = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_y = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let pointer = Box::into_raw(state);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_ptr,
            title_wide.as_ptr() as PCWSTR,
            style,
            (screen_x - window_width) / 2,
            (screen_y - window_height) / 2,
            window_width,
            window_height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            pointer as *mut c_void,
        )
    };
    if hwnd.is_null() {
        unsafe { drop(Box::from_raw(pointer)) };
        return DialogResult {
            checked: Vec::new(),
            button: 0,
        };
    }

    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }

    let mut message =
        unsafe { std::mem::zeroed::<windows_sys::Win32::UI::WindowsAndMessaging::MSG>() };
    loop {
        let result = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if unsafe { &*pointer }.done {
            break;
        }
    }

    let state = unsafe { &*pointer };
    DialogResult {
        checked: state.checked.clone(),
        button: state.chosen,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_height_grows_with_items() {
        assert!(dialog_height(4) > dialog_height(0));
        assert_eq!(dialog_height(4) - dialog_height(3), 28);
    }

    #[test]
    fn empty_dialog_is_cancelled() {
        let result = show_dialog("t", "m", &[], &[]);
        assert_eq!(result.button, 0);
        assert!(result.checked.is_empty());
    }
}
