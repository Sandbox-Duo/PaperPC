//! Cálculo de regiões visíveis do monitor a partir das janelas que o cobrem.
//! As funções de subtração são puras (testáveis sem Windows).

use crate::window::Rect;

/// Remove o retângulo `cut` de cada retângulo da região.
/// Devolve retângulos disjuntos que cobrem exatamente a área restante.
pub fn subtract(region: &[Rect], cut: Rect) -> Vec<Rect> {
    let mut out = Vec::with_capacity(region.len() * 4);
    for &r in region {
        let il = r.left.max(cut.left);
        let it = r.top.max(cut.top);
        let ir = r.right.min(cut.right);
        let ib = r.bottom.min(cut.bottom);
        if il >= ir || it >= ib {
            out.push(r);
            continue;
        }
        if r.top < it {
            out.push(Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: it,
            });
        }
        if ib < r.bottom {
            out.push(Rect {
                left: r.left,
                top: ib,
                right: r.right,
                bottom: r.bottom,
            });
        }
        if r.left < il {
            out.push(Rect {
                left: r.left,
                top: it,
                right: il,
                bottom: ib,
            });
        }
        if ir < r.right {
            out.push(Rect {
                left: ir,
                top: it,
                right: r.right,
                bottom: ib,
            });
        }
    }
    out
}

/// Região visível do monitor depois de remover todas as áreas cobertas.
pub fn visible_regions(monitor: Rect, covers: &[Rect]) -> Vec<Rect> {
    covers
        .iter()
        .fold(vec![monitor], |region, &cut| subtract(&region, cut))
}

/// Área total (em píxeis) de uma lista de regiões disjuntas.
pub fn area(regions: &[Rect]) -> i64 {
    regions
        .iter()
        .map(|r| i64::from(r.right - r.left) * i64::from(r.bottom - r.top))
        .sum()
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowLongW, GetWindowRect, IsIconic, IsWindowVisible,
        GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    };

    fn class_of(hwnd: HWND) -> String {
        let mut buf = [0u16; 128];
        let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if n <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..n as usize])
    }

    /// Retângulos (coordenadas de ecrã, já recortados ao monitor) das janelas
    /// que cobrem o monitor. `own` são handles dos wallpapers do próprio
    /// processo, que nunca contam como cobertura.
    pub fn covering_rects(
        monitor: crate::window::Rect,
        own: &[HWND],
        taskbar_transparent: bool,
    ) -> Vec<crate::window::Rect> {
        struct Ctx<'a> {
            monitor: crate::window::Rect,
            own: &'a [HWND],
            taskbar_transparent: bool,
            out: Vec<crate::window::Rect>,
        }

        unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
            let ctx = unsafe { &mut *(data as *mut Ctx) };
            if ctx.own.contains(&hwnd)
                || unsafe { IsWindowVisible(hwnd) } == 0
                || unsafe { IsIconic(hwnd) } != 0
            {
                return 1;
            }
            let mut cloaked: u32 = 0;
            let _ = unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAKED as u32,
                    &mut cloaked as *mut u32 as *mut c_void,
                    std::mem::size_of::<u32>() as u32,
                )
            };
            if cloaked != 0 {
                return 1;
            }
            let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
            if ex & WS_EX_TOOLWINDOW != 0 || ex & WS_EX_LAYERED != 0 {
                return 1;
            }
            let class = class_of(hwnd);
            match class.as_str() {
                "Progman" | "WorkerW" | "SHELLDLL_DefView" => return 1,
                "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" if ctx.taskbar_transparent => return 1,
                _ => {}
            }
            let mut r = RECT::default();
            let got = unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                    &mut r as *mut RECT as *mut c_void,
                    std::mem::size_of::<RECT>() as u32,
                )
            };
            if got != 0 && unsafe { GetWindowRect(hwnd, &mut r) } == 0 {
                return 1;
            }
            let rect = crate::window::Rect::from(r);
            let il = rect.left.max(ctx.monitor.left);
            let it = rect.top.max(ctx.monitor.top);
            let ir = rect.right.min(ctx.monitor.right);
            let ib = rect.bottom.min(ctx.monitor.bottom);
            if il < ir && it < ib {
                ctx.out.push(crate::window::Rect {
                    left: il,
                    top: it,
                    right: ir,
                    bottom: ib,
                });
            }
            1
        }

        let mut ctx = Ctx {
            monitor,
            own,
            taskbar_transparent,
            out: Vec::new(),
        };
        unsafe {
            EnumWindows(Some(visit), &mut ctx as *mut Ctx as LPARAM);
        }
        ctx.out
    }
}

#[cfg(windows)]
pub use win32::covering_rects;

#[cfg(test)]
mod tests {
    use super::*;

    const MON: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn no_covers_keeps_the_whole_monitor() {
        assert_eq!(visible_regions(MON, &[]), vec![MON]);
    }

    #[test]
    fn full_cover_leaves_nothing() {
        assert_eq!(area(&visible_regions(MON, &[MON])), 0);
    }

    #[test]
    fn taskbar_strip_stays_visible_when_window_covers_above_it() {
        let cover = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let regions = visible_regions(MON, &[cover]);
        assert_eq!(area(&regions), 1920 * 40);
    }

    #[test]
    fn taskbar_transparent_keeps_the_taskbar_strip_visible() {
        // Com taskbar_transparent=true a Shell_TrayWnd não entra em covers:
        // o que sobra é a área acima da barra + a faixa inferior visível.
        let above_taskbar = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let regions = visible_regions(MON, &[above_taskbar]);
        let strip = Rect {
            left: 0,
            top: 1040,
            right: 1920,
            bottom: 1080,
        };
        assert!(regions.contains(&strip));
        assert_eq!(area(&regions), 1920 * 40);
    }

    #[test]
    fn overlapping_covers_do_not_double_count() {
        let a = Rect {
            left: 0,
            top: 0,
            right: 960,
            bottom: 1080,
        };
        let b = Rect {
            left: 480,
            top: 0,
            right: 1440,
            bottom: 1080,
        };
        assert_eq!(area(&visible_regions(MON, &[a, b])), (1920 - 1440) * 1080);
    }

    #[test]
    fn cover_outside_monitor_changes_nothing() {
        let outside = Rect {
            left: 2000,
            top: 0,
            right: 2500,
            bottom: 500,
        };
        assert_eq!(visible_regions(MON, &[outside]), vec![MON]);
    }

    #[test]
    fn subtract_produces_disjoint_rectangles() {
        let cut = Rect {
            left: 100,
            top: 100,
            right: 200,
            bottom: 200,
        };
        let regions = subtract(&[MON], cut);
        assert_eq!(area(&regions), 1920 * 1080 - 100 * 100);
        for (i, a) in regions.iter().enumerate() {
            for b in regions.iter().skip(i + 1) {
                let overlap = (a.right.min(b.right) - a.left.max(b.left)).max(0)
                    * (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0);
                assert_eq!(overlap, 0);
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn covering_rects_never_returns_own_wallpaper_window() {
        let own_rect = Rect {
            left: -20000,
            top: -20000,
            right: -19600,
            bottom: -19700,
        };
        let window = crate::window::Window::new_wallpaper(own_rect)
            .expect("janela de wallpaper deve existir");
        let covers = covering_rects(own_rect, &[window.handle()], false);
        assert!(
            !covers.contains(&own_rect),
            "o próprio wallpaper nunca pode contar como cobertura"
        );
    }
}
