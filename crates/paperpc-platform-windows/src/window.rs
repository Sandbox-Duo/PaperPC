//! Janela GDI mínima e recolha de factos de visibilidade do Windows.

use std::ffi::c_void;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use paperpc_core::visibility::{decide, PowerState, Presence, RenderingState, VisibilityInput};
use paperpc_renderer::frame_loop::RenderLoop;
pub use paperpc_renderer::stats::FrameStats;
use paperpc_renderer::surface::Surface;
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetDC, GetMonitorInfoW, MapWindowPoints, MonitorFromWindow, ReleaseDC,
    HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, FindWindowExW,
    FindWindowW, GetAncestor, GetClassNameW, GetClientRect, GetForegroundWindow, GetParent,
    GetWindowLongPtrW, GetWindowLongW, GetWindowRect, IsIconic, IsWindow, IsWindowVisible,
    PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageTimeoutW,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, CREATESTRUCTW, CS_HREDRAW,
    CS_VREDRAW, CW_USEDEFAULT, GA_ROOT, GWLP_USERDATA, GWL_EXSTYLE, GWL_STYLE, HTTRANSPARENT,
    HWND_BOTTOM, PM_REMOVE, SC_MINIMIZE, SMTO_NORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_KEYFIRST, WM_KEYLAST, WM_MOUSEFIRST, WM_MOUSELAST, WM_NCCREATE, WM_NCDESTROY, WM_NCHITTEST,
    WM_QUIT, WM_SETFOCUS, WM_SIZE, WM_SYSCOMMAND, WNDCLASSEXW, WS_CHILD, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};

use crate::image::{Fit, StaticImage};

const CLASS_NAME: &str = "PaperPCStaticWindow";
const ERROR_CLASS_ALREADY_EXISTS: i32 = 1410;
/// `WM_KILLFOCUS` não é exportado por windows-sys; valor Win32 documentado.
const WM_KILL_FOCUS_VALUE: u32 = 0x0008;
const WM_WINDOWPOSCHANGING_VALUE: u32 = 0x0046;
const WM_WINDOWPOSCHANGED_VALUE: u32 = 0x0047;
/// Erro interno: o parent do wallpaper desapareceu e o worker deve recriá-lo.
pub const WALLPAPER_PARENT_LOST: &str = "paperpc:wallpaper-parent-lost";
const PAUSED_SLEEP: Duration = Duration::from_millis(300);
const Z_ORDER_CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// Retângulo em coordenadas de ecrã.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl From<RECT> for Rect {
    fn from(value: RECT) -> Self {
        Self {
            left: value.left,
            top: value.top,
            right: value.right,
            bottom: value.bottom,
        }
    }
}

/// Dimensões positivas de um retângulo de monitor, em pixels do ecrã.
pub fn rect_dimensions(rect: Rect) -> Option<(u32, u32)> {
    let width = rect.right.checked_sub(rect.left)?;
    let height = rect.bottom.checked_sub(rect.top)?;
    Some((u32::try_from(width).ok()?, u32::try_from(height).ok()?))
        .filter(|(width, height)| *width > 0 && *height > 0)
}

/// Usa coordenadas físicas por thread para que monitores com DPI diferente
/// recebam janelas com o tamanho e a posição corretos.
pub fn set_per_monitor_dpi_awareness() -> Result<(), String> {
    let previous =
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if previous.is_null() {
        return Err(format!(
            "SetThreadDpiAwarenessContext falhou: {}",
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

/// Verdadeiro quando a janela de primeiro plano cobre quase todo o monitor.
pub fn fullscreen_from_rects(foreground: Rect, monitor: Rect) -> bool {
    let monitor_area =
        i64::from(monitor.right - monitor.left) * i64::from(monitor.bottom - monitor.top);
    if monitor_area <= 0 {
        return false;
    }
    let left = foreground.left.max(monitor.left);
    let top = foreground.top.max(monitor.top);
    let right = foreground.right.min(monitor.right);
    let bottom = foreground.bottom.min(monitor.bottom);
    let overlap = i64::from((right - left).max(0)) * i64::from((bottom - top).max(0));
    overlap * 100 >= monitor_area * 95
}

/// Conta como "coberto" uma janela de primeiro plano no mesmo monitor que
/// cobre quase todo o monitor (>=95%), com ou sem moldura. Usado para pausar o
/// wallpaper (descodificação/upload/áudio) e poupar GPU/CPU/RAM; o loop continua
/// a sondar para retomar quando o desktop/outra janela volta a ficar à frente.
pub fn fullscreen_for_window(same_monitor: bool, foreground: Rect, monitor: Rect) -> bool {
    same_monitor && fullscreen_from_rects(foreground, monitor)
}

/// Monitor associado a uma janela.
#[derive(Debug, Clone, Copy)]
pub struct Monitor {
    pub handle: HMONITOR,
    pub rect: Rect,
}

fn monitor_info(handle: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFO::default();
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if unsafe { GetMonitorInfoW(handle, &mut info) } == 0 {
        return None;
    }
    Some(Monitor {
        handle,
        rect: info.rcMonitor.into(),
    })
}

/// Lista os monitores visíveis para a sessão atual.
pub fn monitors() -> Result<Vec<Monitor>, String> {
    unsafe extern "system" fn enumerate(
        handle: HMONITOR,
        _hdc: windows_sys::Win32::Graphics::Gdi::HDC,
        _clip: *mut RECT,
        data: LPARAM,
    ) -> windows_sys::core::BOOL {
        let found = data as *mut Vec<Monitor>;
        if let Some(monitor) = monitor_info(handle) {
            (*found).push(monitor);
        }
        1
    }

    let mut found = Vec::new();
    let ok = unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(enumerate),
            &mut found as *mut Vec<Monitor> as LPARAM,
        )
    };
    if ok == 0 {
        return Err(format!(
            "EnumDisplayMonitors falhou: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(found)
}

/// Retângulo atual do monitor identificado por `handle` (convertido de
/// `HMONITOR` para `usize` ao atravessar threads). Devolve `None` quando o
/// monitor já não existe, por exemplo após ser removido.
pub fn monitor_rect_from_handle(handle: usize) -> Option<Rect> {
    let handle = handle as HMONITOR;
    if handle.is_null() {
        None
    } else {
        monitor_info(handle).map(|monitor| monitor.rect)
    }
}

/// Monitor onde a janela está, ou o mais próximo.
pub fn monitor_for_window(hwnd: HWND) -> Option<Monitor> {
    let handle = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if handle.is_null() {
        None
    } else {
        monitor_info(handle)
    }
}

const BATTERY_FLAG_LOW: u8 = 2;
const BATTERY_FLAG_CRITICAL: u8 = 4;

/// Converte os flags de energia do Windows num estado da política.
pub fn power_from_status(_ac_line: u8, battery_flag: u8, system_status: u8) -> PowerState {
    // Estar a bateria (`ac_line == 0`) não implica poupança; só o modo
    // poupança ou uma bateria baixa/crítica reduzem o trabalho gráfico.
    if system_status != 0 || matches!(battery_flag, BATTERY_FLAG_LOW | BATTERY_FLAG_CRITICAL) {
        PowerState::LowPower
    } else {
        PowerState::Normal
    }
}

static POWER_CACHE: std::sync::Mutex<Option<(Instant, PowerState)>> = std::sync::Mutex::new(None);

fn collect_power_uncached() -> PowerState {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return PowerState::Normal;
    }
    power_from_status(
        status.ACLineStatus,
        status.BatteryFlag,
        status.SystemStatusFlag,
    )
}

/// Lê o estado de energia real com cache de 1 s; falhas da API são Normal.
pub fn collect_power() -> PowerState {
    let mut cache = POWER_CACHE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some((checked_at, state)) = *cache {
        if checked_at.elapsed() < Duration::from_secs(1) {
            return state;
        }
    }
    let state = collect_power_uncached();
    *cache = Some((Instant::now(), state));
    state
}

fn window_class_name(hwnd: HWND) -> Option<String> {
    if hwnd.is_null() {
        return None;
    }
    let mut buffer = [0u16; 64];
    let length = unsafe { GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    if length <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}

/// Classes do ambiente de trabalho (ícones/fundo) que não devem contar como
/// uma aplicação em fullscreen.
pub fn is_desktop_class(class: Option<&str>) -> bool {
    matches!(
        class,
        Some("Progman" | "WorkerW" | "SHELLDLL_DefView" | "SysListView32")
    )
}

/// Classes de shell que cobrem o ecrã sem serem uma aplicação em fullscreen
/// (ex.: Win+D, Start, Centro de Notificações, Task View).
pub fn is_shell_overlay_class(class: Option<&str>) -> bool {
    is_desktop_class(class)
        || matches!(
            class,
            Some(
                "XamlExplorerHostIslandWindow"
                    | "Windows.UI.Core.CoreWindow"
                    | "MultitaskingViewFrame"
            )
        )
}

/// Regra pura: a janela de primeiro plano deve pausar o wallpaper?
pub fn foreground_covers_monitor(
    foreground_class: Option<&str>,
    foreground_visible: bool,
    foreground_iconic: bool,
    same_monitor: bool,
    foreground: Rect,
    monitor: Rect,
) -> bool {
    if !foreground_visible || foreground_iconic || is_shell_overlay_class(foreground_class) {
        return false;
    }
    fullscreen_for_window(same_monitor, foreground, monitor)
}

/// Regra pura: o wallpaper deve estar oculto? Quando é filho do desktop,
/// exige que o parent exista e esteja visível.
pub fn wallpaper_hidden(
    is_child: bool,
    window_visible: bool,
    parent_valid: bool,
    parent_visible: bool,
) -> bool {
    !window_visible || (is_child && (!parent_valid || !parent_visible))
}

fn root_window_class(hwnd: HWND) -> Option<String> {
    if hwnd.is_null() {
        return None;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let root = if root.is_null() { hwnd } else { root };
    window_class_name(root)
}

fn is_shell_overlay(hwnd: HWND) -> bool {
    is_shell_overlay_class(root_window_class(hwnd).as_deref())
}

fn is_taskbar_window_class(class: Option<&str>) -> bool {
    matches!(class, Some("Shell_TrayWnd" | "Shell_SecondaryTrayWnd"))
}

#[allow(dead_code)]
fn taskbar_window_anchor(window: HWND) -> Result<Option<HWND>, String> {
    struct TaskbarSearch {
        monitor: HMONITOR,
        windows: Vec<HWND>,
    }

    unsafe extern "system" fn enumerate(hwnd: HWND, data: LPARAM) -> windows_sys::core::BOOL {
        let search = unsafe { &mut *(data as *mut TaskbarSearch) };
        if is_taskbar_window_class(window_class_name(hwnd).as_deref())
            && unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) } == search.monitor
        {
            search.windows.push(hwnd);
        }
        1
    }

    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null() {
        return Ok(None);
    }
    let mut search = TaskbarSearch {
        monitor,
        windows: Vec::new(),
    };
    if unsafe { EnumWindows(Some(enumerate), &mut search as *mut _ as LPARAM) } == 0 {
        return Err(format!(
            "EnumWindows falhou ao localizar a taskbar: {}",
            io::Error::last_os_error()
        ));
    }
    Ok(search.windows.first().copied())
}

fn is_wallpaper_window(hwnd: HWND) -> bool {
    let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    let mask = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    ex & mask == mask
}

/// Encontra o `WorkerW` que desenha o fundo do ambiente de trabalho (abaixo
/// do `SHELLDLL_DefView` dos ícones). O wallpaper como filho deste WorkerW em
/// `HWND_BOTTOM` fica sempre atrás de ícones, taskbar, widgets e plugins, e
/// continua visível em Win+D.
fn desktop_wallpaper_parent() -> Option<HWND> {
    fn find_defview_top() -> Option<HWND> {
        struct Search {
            top: HWND,
        }
        unsafe extern "system" fn enumerate(top: HWND, data: LPARAM) -> windows_sys::core::BOOL {
            let search = unsafe { &mut *(data as *mut Search) };
            let defview = unsafe {
                FindWindowExW(
                    top,
                    std::ptr::null_mut(),
                    wide("SHELLDLL_DefView").as_ptr() as PCWSTR,
                    std::ptr::null(),
                )
            };
            if defview.is_null() {
                return 1;
            }
            search.top = top;
            0
        }
        let mut search = Search {
            top: std::ptr::null_mut(),
        };
        unsafe {
            EnumWindows(Some(enumerate), &mut search as *mut _ as LPARAM);
        }
        (!search.top.is_null()).then_some(search.top)
    }

    fn worker_after(top: HWND) -> Option<HWND> {
        let worker = unsafe {
            FindWindowExW(
                std::ptr::null_mut(),
                top,
                wide("WorkerW").as_ptr() as PCWSTR,
                std::ptr::null(),
            )
        };
        if worker.is_null() || unsafe { IsWindowVisible(worker) } == 0 {
            // Existem WorkerW ocultos de outras aplicações; nunca usar um
            // parent invisível (o wallpaper ficaria escondido com ele).
            return None;
        }
        Some(worker)
    }

    fn visible_worker_child(top: HWND) -> Option<HWND> {
        let worker = unsafe {
            FindWindowExW(
                top,
                std::ptr::null_mut(),
                wide("WorkerW").as_ptr() as PCWSTR,
                std::ptr::null(),
            )
        };
        if worker.is_null() || unsafe { IsWindowVisible(worker) } == 0 {
            return None;
        }
        Some(worker)
    }

    // Reutiliza o WorkerW de fundo já existente sem voltar a pedir ao Progman
    // para o recriar (evita piscar/travar o shell ao aplicar wallpapers).
    // No Windows 11 recente o WorkerW de fundo é filho do Progman (por baixo
    // do SHELLDLL_DefView); nas versões anteriores é top-level atrás dele.
    let top = find_defview_top()?;
    if let Some(worker) = visible_worker_child(top).or_else(|| worker_after(top)) {
        return Some(worker);
    }
    unsafe {
        let progman = FindWindowW(wide("Progman").as_ptr() as PCWSTR, std::ptr::null());
        if !progman.is_null() {
            let mut result = 0usize;
            let _ = SendMessageTimeoutW(progman, 0x052C, 0, 0, SMTO_NORMAL, 500, &mut result);
        }
    }
    let top = find_defview_top()?;
    Some(
        visible_worker_child(top)
            .or_else(|| worker_after(top))
            .unwrap_or(top),
    )
}

struct WindowFlags {
    geometry: AtomicBool,
    z_order: AtomicBool,
}

impl WindowFlags {
    fn new() -> Self {
        Self {
            geometry: AtomicBool::new(false),
            z_order: AtomicBool::new(false),
        }
    }
}

fn window_flags(hwnd: HWND) -> Option<&'static WindowFlags> {
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WindowFlags;
    if pointer.is_null() {
        None
    } else {
        // O valor foi criado com `Box::into_raw` neste módulo e só é libertado
        // em `WM_NCDESTROY`, enquanto a janela existir.
        Some(unsafe { &*pointer })
    }
}

fn alloc_window_flags() -> *mut c_void {
    Box::into_raw(Box::new(WindowFlags::new())) as *mut c_void
}
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn client_width(rect: &RECT) -> u32 {
    (rect.right - rect.left).max(0) as u32
}

fn client_height(rect: &RECT) -> u32 {
    (rect.bottom - rect.top).max(0) as u32
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_NCCREATE => {
            let create = lparam as *const CREATESTRUCTW;
            if !create.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, unsafe { (*create).lpCreateParams }
                    as isize);
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_NCDESTROY => {
            let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowFlags;
            if !pointer.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(pointer));
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        // O wallpaper é apenas visuals: nunca recebe rato nem teclado.
        WM_NCHITTEST if is_wallpaper_window(hwnd) => HTTRANSPARENT as LRESULT,
        message
            if is_wallpaper_window(hwnd)
                && (message == WM_SETFOCUS || message == WM_KILL_FOCUS_VALUE) =>
        {
            0
        }
        message
            if is_wallpaper_window(hwnd)
                && ((WM_KEYFIRST..=WM_KEYLAST).contains(&message)
                    || (WM_MOUSEFIRST..=WM_MOUSELAST).contains(&message)) =>
        {
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        WM_SYSCOMMAND
            if is_wallpaper_window(hwnd) && (wparam as u32 & 0xFFF0) == (SC_MINIMIZE & 0xFFF0) =>
        {
            // Manter o wallpaper visível em "Mostrar área de trabalho"/minimizar tudo.
            0
        }
        WM_WINDOWPOSCHANGING_VALUE | WM_WINDOWPOSCHANGED_VALUE => {
            if is_wallpaper_window(hwnd) {
                if let Some(flags) = window_flags(hwnd) {
                    flags.z_order.store(true, Ordering::Release);
                }
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_DISPLAYCHANGE | WM_SIZE => {
            if let Some(flags) = window_flags(hwnd) {
                flags.geometry.store(true, Ordering::Release);
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

/// Pede à janela para fechar no seu próprio thread de mensagens.
pub fn request_close_window(hwnd: HWND) -> Result<(), String> {
    if hwnd.is_null() {
        return Ok(());
    }
    let posted = unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    if posted == 0 {
        return Err(format!(
            "PostMessageW(WM_CLOSE) falhou: {}",
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

/// Variante que aceita o handle como `usize`, para coordenadores que guardam
/// janelas noutras threads.
pub fn request_close_window_handle(handle: usize) -> Result<(), String> {
    if handle == 0 {
        return Ok(());
    }
    request_close_window(handle as HWND)
}

/// Recolhe os factos que a política de visibilidade precisa.
pub fn collect_visibility(hwnd: HWND) -> VisibilityInput {
    collect_visibility_with_pause(hwnd, false)
}

/// Recolhe os factos de visibilidade, preservando a preferência manual de
/// pausa separada das condições automáticas (fullscreen, energia).
fn wallpaper_window_is_hidden(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return true;
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let is_child = style & WS_CHILD != 0;
    let window_visible = unsafe { IsWindowVisible(hwnd) } != 0;
    let parent = unsafe { GetParent(hwnd) };
    let parent_valid = !parent.is_null() && unsafe { IsWindow(parent) } != 0;
    let parent_visible = parent_valid && unsafe { IsWindowVisible(parent) } != 0;
    wallpaper_hidden(is_child, window_visible, parent_valid, parent_visible)
}

pub fn collect_visibility_with_pause(hwnd: HWND, user_paused: bool) -> VisibilityInput {
    let presence = if wallpaper_window_is_hidden(hwnd) {
        Presence::Hidden
    } else {
        let foreground = unsafe { GetForegroundWindow() };
        let mut rect = RECT::default();
        let fullscreen =
            if foreground.is_null() || foreground == hwnd || is_shell_overlay(foreground) {
                false
            } else if unsafe { GetWindowRect(foreground, &mut rect) } == 0 {
                false
            } else {
                let class = root_window_class(foreground);
                let visible = unsafe { IsWindowVisible(foreground) } != 0;
                let iconic = unsafe { IsIconic(foreground) } != 0;
                match (monitor_for_window(hwnd), monitor_for_window(foreground)) {
                    (Some(own), Some(other)) => foreground_covers_monitor(
                        class.as_deref(),
                        visible,
                        iconic,
                        own.handle == other.handle,
                        Rect::from(rect),
                        own.rect,
                    ),
                    _ => false,
                }
            };
        if fullscreen {
            Presence::Fullscreen
        } else {
            Presence::Visible
        }
    };

    VisibilityInput {
        presence,
        power: collect_power(),
        user_paused,
    }
}
/// Janela simples para o protótipo de imagem estática.
pub struct Window {
    hwnd: HWND,
    is_wallpaper: bool,
}

impl Window {
    pub fn new(width: i32, height: i32, title: &str, visible: bool) -> Result<Self, String> {
        let class = wide(CLASS_NAME);
        let class_name = class.as_ptr() as PCWSTR;
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };

        let mut registration = WNDCLASSEXW::default();
        registration.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        registration.style = CS_HREDRAW | CS_VREDRAW;
        registration.lpfnWndProc = Some(window_proc);
        registration.hInstance = instance;
        registration.lpszClassName = class_name;

        let atom = unsafe { RegisterClassExW(&registration) };
        if atom == 0 {
            let code = io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if code != ERROR_CLASS_ALREADY_EXISTS {
                return Err(format!(
                    "RegisterClassExW falhou: {}",
                    io::Error::last_os_error()
                ));
            }
        }

        let window_title = wide(title);
        let style = WS_OVERLAPPEDWINDOW | if visible { WS_VISIBLE } else { 0 };
        let window_flags = alloc_window_flags();
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name,
                window_title.as_ptr() as PCWSTR,
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                width,
                height,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                window_flags,
            )
        };
        if hwnd.is_null() {
            return Err(format!(
                "CreateWindowExW falhou: {}",
                io::Error::last_os_error()
            ));
        }

        Ok(Self {
            hwnd,
            is_wallpaper: false,
        })
    }

    pub fn handle(&self) -> HWND {
        self.hwnd
    }

    /// Consome apenas o sinal de geometria desta janela (`WM_DISPLAYCHANGE`
    /// ou `WM_SIZE`). Cada janela tem o seu próprio sinal, pelo que um worker
    /// não pode consumir a alteração de outro monitor.
    pub fn take_geometry_change(&self) -> bool {
        window_flags(self.hwnd).is_some_and(|flags| flags.geometry.swap(false, Ordering::AcqRel))
    }

    /// Sinal de alteração de ordem Z (para repor o wallpaper no fundo sem
    /// chamar SetWindowPos em cada frame).
    pub fn take_z_order_change(&self) -> bool {
        window_flags(self.hwnd).is_some_and(|flags| flags.z_order.swap(false, Ordering::AcqRel))
    }

    /// True quando a janela é filha e o parent desapareceu.
    pub fn parent_lost(&self) -> bool {
        if !self.is_wallpaper {
            return false;
        }
        let style = unsafe { GetWindowLongW(self.hwnd, GWL_STYLE) } as u32;
        if style & WS_CHILD == 0 {
            return false;
        }
        let parent = unsafe { GetParent(self.hwnd) };
        parent.is_null() || unsafe { IsWindow(parent) } == 0
    }

    /// Pede o fecho desta janela no seu thread de mensagens.
    pub fn request_close(&self) -> Result<(), String> {
        request_close_window(self.hwnd)
    }

    /// Retângulo actual do monitor associado a esta janela, em coordenadas
    /// físicas. Devolve `None` se o monitor já não puder ser consultado.
    pub fn current_monitor_rect(&self) -> Option<Rect> {
        monitor_for_window(self.hwnd).map(|monitor| monitor.rect)
    }

    /// Reposiciona e redimensiona a janela para acompanhar o retângulo actual
    /// do monitor (mudança de resolução ou de disposição de monitores).
    pub fn fit_to_monitor(&self, rect: Rect) -> Result<(), String> {
        let (width, height) =
            rect_dimensions(rect).ok_or_else(|| "dimensões do monitor inválidas".to_owned())?;
        let width = i32::try_from(width)
            .map_err(|_| "largura do monitor excede o limite do Windows".to_owned())?;
        let height = i32::try_from(height)
            .map_err(|_| "altura do monitor excede o limite do Windows".to_owned())?;
        let (x, y) = Self::screen_to_parent(self.hwnd, rect.left, rect.top);
        let placed = unsafe {
            SetWindowPos(
                self.hwnd,
                std::ptr::null_mut(),
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        if placed == 0 {
            return Err(format!(
                "SetWindowPos falhou ao ajustar o wallpaper: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    /// Converte coordenadas de ecrã para coordenadas de cliente do parent.
    fn map_screen_to_parent(parent: HWND, x: i32, y: i32) -> (i32, i32) {
        if parent.is_null() {
            return (x, y);
        }
        unsafe {
            let mut point = POINT { x, y };
            MapWindowPoints(std::ptr::null_mut(), parent, &mut point, 1);
            (point.x, point.y)
        }
    }

    /// Converte coordenadas de ecrã para coordenadas relativas ao parent
    /// (quando o wallpaper é filho do WorkerW do desktop).
    fn screen_to_parent(hwnd: HWND, x: i32, y: i32) -> (i32, i32) {
        Self::map_screen_to_parent(unsafe { GetParent(hwnd) }, x, y)
    }

    /// Janela de wallpaper sem moldura que cobre um monitor.
    ///
    /// Não altera a configuração de ambiente de trabalho do Windows: é uma
    /// janela `WS_POPUP` no fundo da ordem Z, sem aparecer na taskbar.
    pub fn new_wallpaper(rect: Rect) -> Result<Self, String> {
        let (width, height) =
            rect_dimensions(rect).ok_or_else(|| "dimensões do monitor inválidas".to_owned())?;
        let width = i32::try_from(width)
            .map_err(|_| "largura do monitor excede o limite do Windows".to_owned())?;
        let height = i32::try_from(height)
            .map_err(|_| "altura do monitor excede o limite do Windows".to_owned())?;
        let class = wide(CLASS_NAME);
        let class_name = class.as_ptr() as PCWSTR;
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };

        let mut registration = WNDCLASSEXW::default();
        registration.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        registration.style = CS_HREDRAW | CS_VREDRAW;
        registration.lpfnWndProc = Some(window_proc);
        registration.hInstance = instance;
        registration.lpszClassName = class_name;

        let atom = unsafe { RegisterClassExW(&registration) };
        if atom == 0 {
            let code = io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if code != ERROR_CLASS_ALREADY_EXISTS {
                return Err(format!(
                    "RegisterClassExW falhou: {}",
                    io::Error::last_os_error()
                ));
            }
        }

        let title = wide("PaperPC - wallpaper");
        let window_flags = alloc_window_flags();
        // O wallpaper tem de ser criado como WS_CHILD do WorkerW do desktop:
        // um SetParent numa janela WS_POPUP só mudaria o owner e a janela
        // continuaria top-level (ficando atrás do WorkerW/Progman e invisível).
        let parent = desktop_wallpaper_parent();
        let (mut x, mut y) = match parent {
            Some(parent) => Self::map_screen_to_parent(parent, rect.left, rect.top),
            None => (rect.left, rect.top),
        };
        let mut style = if parent.is_some() { WS_CHILD } else { WS_POPUP };
        let mut hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                class_name,
                title.as_ptr() as PCWSTR,
                style,
                x,
                y,
                width,
                height,
                parent.unwrap_or(std::ptr::null_mut()),
                std::ptr::null_mut(),
                instance,
                window_flags,
            )
        };
        if hwnd.is_null() && parent.is_some() {
            // O shell pode ter recriado o WorkerW; tenta top-level em vez de falhar.
            style = WS_POPUP;
            x = rect.left;
            y = rect.top;
            hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                    class_name,
                    title.as_ptr() as PCWSTR,
                    style,
                    x,
                    y,
                    width,
                    height,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    instance,
                    window_flags,
                )
            };
        }
        if hwnd.is_null() {
            return Err(format!(
                "CreateWindowExW falhou ao criar o wallpaper: {}",
                io::Error::last_os_error()
            ));
        }
        if unsafe {
            SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        } == 0
        {
            let error = io::Error::last_os_error();
            unsafe {
                DestroyWindow(hwnd);
            }
            return Err(format!(
                "SetWindowPos falhou ao posicionar o wallpaper: {error}"
            ));
        }
        unsafe {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(Self {
            hwnd,
            is_wallpaper: true,
        })
    }

    /// Mantém o wallpaper no fundo da ordem Z do seu parent (WorkerW) ou do
    /// ambiente de trabalho. Nunca sobe acima da taskbar/janelas.
    fn place_at_bottom(&self) -> Result<(), String> {
        if !self.is_wallpaper {
            return Ok(());
        }
        if unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        } == 0
        {
            return Err(format!(
                "SetWindowPos falhou ao repor o wallpaper no fundo: {}",
                io::Error::last_os_error()
            ));
        }
        // O próprio SetWindowPos gera WM_WINDOWPOSCHANGED; consumir a flag
        // evita um ciclo de reposições a cada frame.
        let _ = self.take_z_order_change();
        Ok(())
    }

    fn paint_with(&self, image: &StaticImage, fit: Fit) -> Result<(), String> {
        let dc = unsafe { GetDC(self.hwnd) };
        if dc.is_null() {
            return Err("GetDC falhou ao desenhar".to_owned());
        }
        let mut client = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut client) } == 0 {
            unsafe {
                ReleaseDC(self.hwnd, dc);
            }
            return Err("GetClientRect falhou ao desenhar".to_owned());
        }
        let result = image.draw_fitted(
            dc,
            client.right - client.left,
            client.bottom - client.top,
            fit,
        );
        unsafe {
            ReleaseDC(self.hwnd, dc);
        }
        result
    }

    /// Processa mensagens e desenha apenas quando a política de visibilidade permite.
    pub fn run(&self, image: &StaticImage, duration: Duration) -> Result<(), String> {
        self.run_with_fit(image, duration, Fit::Cover)
    }

    /// Variante com o modo de ajuste escolhido pela configuração ativa.
    pub fn run_with_fit(
        &self,
        image: &StaticImage,
        duration: Duration,
        fit: Fit,
    ) -> Result<(), String> {
        let stats = self.run_with_report(image, duration, fit)?;
        match stats.last_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Mesma pré-visualização, mas devolve contadores e tempos do ciclo.
    pub fn run_with_report(
        &self,
        image: &StaticImage,
        duration: Duration,
        fit: Fit,
    ) -> Result<FrameStats, String> {
        self.run_with_renderer(duration, collect_visibility, || self.paint_with(image, fit))
    }

    /// Tamanho da área de cliente da janela, em pixels lógicos.
    pub fn client_size(&self) -> (u32, u32) {
        let mut client = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut client) } == 0 {
            return (0, 0);
        }
        (client_width(&client), client_height(&client))
    }

    /// Ciclo com superfície observável e desenho injectado. Serve para o
    /// adaptador GDI e para backends externos como `wgpu`; falhas de desenho
    /// ficam registadas e não impedem os ticks seguintes.
    pub fn run_with_renderer<F, P>(
        &self,
        duration: Duration,
        facts: F,
        paint: P,
    ) -> Result<FrameStats, String>
    where
        F: Fn(HWND) -> VisibilityInput,
        P: FnMut() -> Result<(), String>,
    {
        self.run_loop(
            Some(duration),
            Duration::from_millis(16),
            facts,
            || Ok(true),
            paint,
        )
    }

    /// Corre o ciclo até receber `WM_QUIT`; usado pelo wallpaper persistente.
    pub fn run_with_renderer_forever<F, P>(&self, facts: F, paint: P) -> Result<FrameStats, String>
    where
        F: Fn(HWND) -> VisibilityInput,
        P: FnMut() -> Result<(), String>,
    {
        self.run_loop(None, Duration::from_millis(16), facts, || Ok(true), paint)
    }

    /// Variante controlada: `prepare` corre fora do tempo de desenho antes de
    /// cada tick e pode terminar o ciclo devolvendo `Ok(false)` (por exemplo,
    /// quando o monitor do worker deixou de existir).
    pub fn run_with_renderer_controlled<F, P, Q>(
        &self,
        duration: Option<Duration>,
        facts: F,
        prepare: Q,
        paint: P,
    ) -> Result<FrameStats, String>
    where
        F: Fn(HWND) -> VisibilityInput,
        P: FnMut() -> Result<(), String>,
        Q: FnMut() -> Result<bool, String>,
    {
        self.run_loop(duration, Duration::from_millis(16), facts, prepare, paint)
    }

    /// Variante controlada com intervalo mínimo entre ticks (limite de FPS).
    pub fn run_with_renderer_controlled_timed<F, P, Q>(
        &self,
        duration: Option<Duration>,
        frame_interval: Duration,
        facts: F,
        prepare: Q,
        paint: P,
    ) -> Result<FrameStats, String>
    where
        F: Fn(HWND) -> VisibilityInput,
        P: FnMut() -> Result<(), String>,
        Q: FnMut() -> Result<bool, String>,
    {
        self.run_loop(duration, frame_interval, facts, prepare, paint)
    }

    fn run_loop<F, P, Q>(
        &self,
        duration: Option<Duration>,
        frame_interval: Duration,
        facts: F,
        mut prepare: Q,
        mut paint: P,
    ) -> Result<FrameStats, String>
    where
        F: Fn(HWND) -> VisibilityInput,
        P: FnMut() -> Result<(), String>,
        Q: FnMut() -> Result<bool, String>,
    {
        let mut client = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut client) } == 0 {
            return Err("GetClientRect falhou ao criar a superfície".to_owned());
        }
        let surface = Surface::new(client_width(&client), client_height(&client))
            .ok_or_else(|| "área de cliente inválida".to_owned())?;
        let mut cycle = RenderLoop::new(surface);

        let started = Instant::now();
        let deadline = duration
            .map(|duration| {
                started
                    .checked_add(duration)
                    .ok_or_else(|| "duração do ciclo excede o limite do relógio".to_owned())
            })
            .transpose()?;
        let mut message = windows_sys::Win32::UI::WindowsAndMessaging::MSG::default();
        let mut last_z_order_check = Instant::now();
        let mut was_paused = false;

        loop {
            while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0
            {
                if message.message == WM_QUIT {
                    return Ok(cycle.into_stats(started.elapsed()));
                }
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            if self.parent_lost() {
                return Err(WALLPAPER_PARENT_LOST.to_owned());
            }

            let now = Instant::now();
            if deadline.is_some_and(|deadline| now >= deadline) {
                return Ok(cycle.into_stats(started.elapsed()));
            }
            let state = decide(facts(self.hwnd));
            if state == RenderingState::Paused {
                if !was_paused {
                    // Áudio/presença reagem uma vez ao entrar em pausa; depois
                    // o loop dorme em vez de correr a 60 Hz.
                    if !prepare()? {
                        return Ok(cycle.into_stats(started.elapsed()));
                    }
                    was_paused = true;
                }
                let _ = cycle.tick(state, now, || Ok(()));
                if last_z_order_check.elapsed() >= Z_ORDER_CHECK_INTERVAL {
                    self.place_at_bottom()?;
                    last_z_order_check = Instant::now();
                }
                let remaining = deadline
                    .map(|deadline| deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or(PAUSED_SLEEP);
                let sleep_for = PAUSED_SLEEP.min(remaining);
                if !sleep_for.is_zero() {
                    thread::sleep(sleep_for);
                }
                continue;
            }
            was_paused = false;

            if self.take_z_order_change() || last_z_order_check.elapsed() >= Z_ORDER_CHECK_INTERVAL
            {
                self.place_at_bottom()?;
                last_z_order_check = Instant::now();
            }
            if !prepare()? {
                return Ok(cycle.into_stats(started.elapsed()));
            }
            let now = Instant::now();
            if deadline.is_some_and(|deadline| now >= deadline) {
                return Ok(cycle.into_stats(started.elapsed()));
            }
            if unsafe { GetClientRect(self.hwnd, &mut client) } != 0 {
                let _ = cycle
                    .surface_mut()
                    .resize(client_width(&client), client_height(&client));
            }
            let tick_started = Instant::now();
            let _ = cycle.tick(state, now, || paint());
            if let Some(remaining) = frame_interval.checked_sub(tick_started.elapsed()) {
                thread::sleep(remaining);
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;

    #[test]
    fn taskbar_anchor_only_accepts_windows_shell_taskbars() {
        assert!(is_taskbar_window_class(Some("Shell_TrayWnd")));
        assert!(is_taskbar_window_class(Some("Shell_SecondaryTrayWnd")));
        assert!(!is_taskbar_window_class(Some("Progman")));
        assert!(!is_taskbar_window_class(None));
    }

    #[test]
    fn fullscreen_requires_near_total_coverage() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert!(fullscreen_from_rects(monitor, monitor));
        assert!(!fullscreen_from_rects(
            Rect {
                left: 0,
                top: 0,
                right: 960,
                bottom: 1080,
            },
            monitor
        ));
        assert!(!fullscreen_from_rects(
            Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            monitor
        ));
    }

    #[test]
    fn monitor_rect_dimensions_support_common_resolutions_and_negative_origins() {
        for (width, height) in [(1920, 1080), (2560, 1440), (3840, 2160)] {
            let rect = Rect {
                left: -width,
                top: 0,
                right: 0,
                bottom: height,
            };
            assert_eq!(rect_dimensions(rect), Some((width as u32, height as u32)));
        }
        assert_eq!(
            rect_dimensions(Rect {
                left: 100,
                top: 100,
                right: 100,
                bottom: 200,
            }),
            None
        );
    }

    #[test]
    fn fullscreen_only_counts_on_the_same_monitor() {
        let monitor_a = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let monitor_b = Rect {
            left: 1920,
            top: 0,
            right: 3840,
            bottom: 1080,
        };
        assert!(fullscreen_for_window(true, monitor_a, monitor_a));
        assert!(!fullscreen_for_window(false, monitor_a, monitor_a));
        assert!(!fullscreen_for_window(false, monitor_a, monitor_b));
    }

    #[test]
    fn covered_window_with_frame_pauses_rendering() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        // Uma janela maximizada com moldura que cobre o monitor também pausa o
        // wallpaper (poupa GPU/CPU/RAM); retoma quando o desktop volta à frente.
        assert!(fullscreen_for_window(true, monitor, monitor));
        // Uma janela mais pequena (não cobre 95%) não pausa.
        let partial = Rect {
            left: 0,
            top: 0,
            right: 1600,
            bottom: 900,
        };
        assert!(!fullscreen_for_window(true, partial, monitor));
    }

    #[test]
    fn enumerates_at_least_one_monitor() {
        let found = monitors().expect("EnumDisplayMonitors deve funcionar no Windows");
        assert!(!found.is_empty());
        assert!(found
            .iter()
            .all(|monitor| monitor.rect.right > monitor.rect.left
                && monitor.rect.bottom > monitor.rect.top));
    }

    #[test]
    fn hidden_window_can_be_created_and_destroyed() {
        let window =
            Window::new(64, 48, "PaperPC teste", false).expect("janela oculta deve existir");
        assert!(!window.handle().is_null());
    }

    #[test]
    fn wallpaper_window_has_a_client_area() {
        let rect = Rect {
            left: 0,
            top: 0,
            right: 320,
            bottom: 240,
        };
        let window = Window::new_wallpaper(rect).expect("janela de wallpaper deve existir");
        let (width, height) = window.client_size();
        assert!(width > 0 && height > 0);
    }

    #[test]
    fn wallpaper_window_is_click_through_and_never_takes_focus() {
        use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

        let window = Window::new_wallpaper(Rect {
            left: 0,
            top: 0,
            right: 320,
            bottom: 240,
        })
        .expect("janela de wallpaper deve existir");
        let ex = unsafe { GetWindowLongW(window.handle(), GWL_EXSTYLE) } as u32;
        for flag in [WS_EX_TRANSPARENT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW] {
            assert_ne!(
                ex & flag,
                0,
                "falta a flag de segurança do wallpaper: {flag:?}"
            );
        }
        let hit = unsafe { SendMessageW(window.handle(), WM_NCHITTEST, 0, 0) };
        assert_eq!(hit, HTTRANSPARENT as LRESULT);
    }

    #[test]
    fn wallpaper_window_can_reposition_to_a_monitor_rect() {
        let window = Window::new_wallpaper(Rect {
            left: 0,
            top: 0,
            right: 200,
            bottom: 150,
        })
        .expect("janela de wallpaper deve existir");

        let target = Rect {
            left: 10,
            top: 20,
            right: 330,
            bottom: 260,
        };
        window.fit_to_monitor(target).expect("deve reposicionar");
        let mut found = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.handle(), &mut found) }, 0);
        assert_eq!(
            (found.left, found.top, found.right, found.bottom),
            (10, 20, 330, 260)
        );
        assert!(window.current_monitor_rect().is_some());
        assert_eq!(window.client_size(), (320, 240));

        assert!(window
            .fit_to_monitor(Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            })
            .is_err());
    }

    #[test]
    fn geometry_change_signal_is_isolated_per_window_and_consumed_once() {
        use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

        let first = Window::new_wallpaper(Rect {
            left: 0,
            top: 0,
            right: 320,
            bottom: 240,
        })
        .expect("primeira janela deve existir");
        let second = Window::new_wallpaper(Rect {
            left: 320,
            top: 0,
            right: 640,
            bottom: 240,
        })
        .expect("segunda janela deve existir");

        let _ = first.take_geometry_change();
        let _ = second.take_geometry_change();
        assert!(!first.take_geometry_change());
        assert!(!second.take_geometry_change());

        unsafe {
            SendMessageW(first.handle(), WM_DISPLAYCHANGE, 0, 0);
        }
        assert!(first.take_geometry_change());
        assert!(!first.take_geometry_change());
        assert!(
            !second.take_geometry_change(),
            "a segunda janela não pode consumir o evento da primeira"
        );

        unsafe {
            SendMessageW(second.handle(), WM_SIZE, 0, 0);
        }
        assert!(!first.take_geometry_change());
        assert!(second.take_geometry_change());
        assert!(!second.take_geometry_change());
    }

    #[test]
    fn close_request_ends_the_renderer_loop() {
        let window = Window::new_wallpaper(Rect {
            left: 0,
            top: 0,
            right: 200,
            bottom: 150,
        })
        .expect("janela de wallpaper deve existir");
        window.request_close().expect("deve pedir fecho");
        let stats = window
            .run_with_renderer_forever(
                |_| VisibilityInput {
                    presence: Presence::Visible,
                    power: PowerState::Normal,
                    user_paused: false,
                },
                || Ok(()),
            )
            .expect("o ciclo deve terminar com WM_QUIT");
        assert_eq!(stats.frames_drawn, 0);
    }

    #[test]
    fn manual_pause_is_kept_separate_from_automatic_visibility() {
        let window =
            Window::new(64, 48, "PaperPC pausa manual", false).expect("janela oculta deve existir");
        let input = collect_visibility_with_pause(window.handle(), true);
        assert!(input.user_paused);
        assert_eq!(
            decide(input),
            paperpc_core::visibility::RenderingState::Paused
        );
        let automatic = collect_visibility_with_pause(window.handle(), false);
        assert!(!automatic.user_paused);
    }

    #[test]
    fn power_flags_map_to_low_power() {
        assert_eq!(power_from_status(1, 1, 0), PowerState::Normal);
        assert_eq!(power_from_status(0, 1, 0), PowerState::Normal);
        assert_eq!(power_from_status(1, 1, 1), PowerState::LowPower);
        assert_eq!(power_from_status(1, 2, 0), PowerState::LowPower);
        assert_eq!(power_from_status(1, 4, 0), PowerState::LowPower);
    }

    fn run_with_presence(presence: Presence) -> usize {
        let window =
            Window::new(64, 48, "PaperPC pausa", false).expect("janela oculta deve existir");
        let stats = window
            .run_with_renderer(
                Duration::from_millis(80),
                move |_| VisibilityInput {
                    presence,
                    power: PowerState::Normal,
                    user_paused: false,
                },
                || Ok(()),
            )
            .expect("loop deve terminar sem erro");
        stats.frames_drawn as usize
    }

    #[test]
    fn hidden_window_does_not_paint() {
        assert_eq!(run_with_presence(Presence::Hidden), 0);
    }

    #[test]
    fn fullscreen_window_does_not_paint() {
        assert_eq!(run_with_presence(Presence::Fullscreen), 0);
    }

    #[test]
    fn visible_window_paints() {
        assert!(run_with_presence(Presence::Visible) > 0);
    }

    #[test]
    fn reduced_state_records_limited_frames() {
        let window =
            Window::new(64, 48, "PaperPC reduzido", false).expect("janela oculta deve existir");
        let stats = window
            .run_with_renderer(
                Duration::from_millis(260),
                |_| VisibilityInput {
                    presence: Presence::Visible,
                    power: PowerState::LowPower,
                    user_paused: false,
                },
                || Ok(()),
            )
            .expect("loop reduzido deve terminar");

        assert!(stats.frames_drawn >= 1);
        assert_eq!(stats.reduced_draws, stats.frames_drawn);
        assert!(stats.throttled_skips > 0);
        assert_eq!(stats.paused_skips, 0);
        assert!(stats.fps() > 0.0);
    }

    #[test]
    fn controlled_loop_stops_when_prepare_reports_removed_monitor() {
        let window = Window::new(64, 48, "PaperPC monitor removido", false)
            .expect("janela oculta deve existir");
        let stats = window
            .run_with_renderer_controlled(
                None,
                |_| VisibilityInput {
                    presence: Presence::Visible,
                    power: PowerState::Normal,
                    user_paused: false,
                },
                || Ok(false),
                || Ok(()),
            )
            .expect("o preparador deve terminar o ciclo");
        assert_eq!(stats.frames_drawn, 0);
    }

    #[test]
    fn shell_overlay_foreground_does_not_pause() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        for class in [
            "XamlExplorerHostIslandWindow",
            "Windows.UI.Core.CoreWindow",
            "MultitaskingViewFrame",
            "Progman",
            "WorkerW",
            "SHELLDLL_DefView",
            "SysListView32",
        ] {
            assert!(
                !foreground_covers_monitor(Some(class), true, false, true, monitor, monitor),
                "classe de shell '{class}' não deve pausar o wallpaper"
            );
        }
        assert!(is_shell_overlay_class(Some("XamlExplorerHostIslandWindow")));
        assert!(is_shell_overlay_class(Some("Windows.UI.Core.CoreWindow")));
        assert!(is_shell_overlay_class(Some("MultitaskingViewFrame")));
        assert!(is_desktop_class(Some("Progman")));
        assert!(!is_shell_overlay_class(Some("Chrome_WidgetWin_1")));
    }

    #[test]
    fn real_fullscreen_window_pauses_only_when_visible_and_not_minimized() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert!(foreground_covers_monitor(
            Some("Chrome_WidgetWin_1"),
            true,
            false,
            true,
            monitor,
            monitor
        ));
        assert!(!foreground_covers_monitor(
            Some("Chrome_WidgetWin_1"),
            true,
            false,
            false,
            monitor,
            monitor
        ));
        assert!(!foreground_covers_monitor(
            Some("Chrome_WidgetWin_1"),
            false,
            false,
            true,
            monitor,
            monitor
        ));
        assert!(!foreground_covers_monitor(
            Some("Chrome_WidgetWin_1"),
            true,
            true,
            true,
            monitor,
            monitor
        ));
        let partial = Rect {
            left: 0,
            top: 0,
            right: 960,
            bottom: 1080,
        };
        assert!(!foreground_covers_monitor(
            Some("Chrome_WidgetWin_1"),
            true,
            false,
            true,
            partial,
            monitor
        ));
    }

    #[test]
    fn invisible_or_missing_parent_marks_wallpaper_hidden() {
        assert!(wallpaper_hidden(true, true, true, false));
        assert!(wallpaper_hidden(true, true, false, false));
        assert!(wallpaper_hidden(true, false, true, true));
        assert!(!wallpaper_hidden(true, true, true, true));
        // Janela top-level (sem parent) só depende da própria visibilidade.
        assert!(!wallpaper_hidden(false, true, false, false));
        assert!(wallpaper_hidden(false, false, false, false));
    }

    #[test]
    fn paint_failure_is_contained_and_reported() {
        let window =
            Window::new(64, 48, "PaperPC falha", false).expect("janela oculta deve existir");
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let stats = window
            .run_with_renderer(
                Duration::from_millis(80),
                |_| VisibilityInput {
                    presence: Presence::Visible,
                    power: PowerState::Normal,
                    user_paused: false,
                },
                move || {
                    counter.fetch_add(1, Ordering::SeqCst);
                    Err("falha injectada".to_owned())
                },
            )
            .expect("uma falha de desenho não deve abortar o ciclo");

        assert!(calls.load(Ordering::SeqCst) > 1);
        assert_eq!(stats.failed_draws, calls.load(Ordering::SeqCst) as u64);
        assert_eq!(stats.last_error.as_deref(), Some("falha injectada"));
    }
}
