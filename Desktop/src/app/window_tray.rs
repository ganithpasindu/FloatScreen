use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Arc;
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[cfg(windows)]
use windows::core::w;
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, FindWindowW, IsWindowVisible, PostMessageW, SetForegroundWindow,
    SetWindowLongPtrW, ShowWindow, GWLP_WNDPROC, SC_MINIMIZE, SW_HIDE, SW_RESTORE, SW_SHOW,
    WM_CLOSE, WM_SYSCOMMAND,
};

#[cfg(windows)]
static ORIG_WNDPROC: AtomicIsize = AtomicIsize::new(0);

#[cfg(windows)]
unsafe extern "system" fn tray_minimize_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_SYSCOMMAND && ((wparam.0 as u32) & 0xFFF0) == SC_MINIMIZE {
        let _ = ShowWindow(hwnd, SW_HIDE);
        return LRESULT(0);
    }
    let orig = ORIG_WNDPROC.load(Ordering::Acquire);
    if orig != 0 {
        let proc_fn: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT =
            std::mem::transmute(orig as *const ());
        return CallWindowProcW(Some(proc_fn), hwnd, msg, wparam, lparam);
    }
    LRESULT(0)
}

#[cfg(windows)]
fn install_minimize_to_tray_hook(hwnd: HWND) {
    if ORIG_WNDPROC.load(Ordering::Acquire) == 0 {
        unsafe {
            let prev = SetWindowLongPtrW(
                hwnd,
                GWLP_WNDPROC,
                tray_minimize_wndproc as *const () as isize,
            );
            if prev != 0 {
                let _ = ORIG_WNDPROC.compare_exchange(
                    0,
                    prev,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
        }
    }
}

pub struct WindowTrayController {
    tray_icon: Option<TrayIcon>,
}

impl Default for WindowTrayController {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowTrayController {
    pub fn new() -> Self {
        let mut ctl = Self { tray_icon: None };
        if let Ok(icon) = load_tray_icon() {
            if let Ok(ti) = TrayIconBuilder::new()
                .with_tooltip("FloatScreen")
                .with_icon(icon)
                .build()
            {
                ctl.tray_icon = Some(ti);
            }
        }
        ctl
    }

    #[cfg(windows)]
    pub fn hide_to_tray(&self) -> bool {
        if let Some(hwnd) = find_app_hwnd() {
            install_minimize_to_tray_hook(hwnd);
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            return true;
        }
        false
    }

    #[cfg(not(windows))]
    pub fn hide_to_tray(&self) -> bool {
        true
    }

    #[cfg(windows)]
    pub fn restore_from_tray(&self) {
        if let Some(hwnd) = find_app_hwnd() {
            install_minimize_to_tray_hook(hwnd);
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    #[cfg(not(windows))]
    pub fn restore_from_tray(&self) {}

    pub fn poll_events<F: FnMut()>(
        &mut self,
        pending_restore: &Arc<AtomicBool>,
        pending_exit: &Arc<AtomicBool>,
        mut on_before_exit: F,
    ) {
        #[cfg(windows)]
        if let Some(hwnd) = find_app_hwnd() {
            install_minimize_to_tray_hook(hwnd);
        }

        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            match ev {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    pending_restore.store(true, Ordering::SeqCst);
                }
                _ => {}
            }
        }

        if pending_restore.swap(false, Ordering::SeqCst) {
            self.restore_from_tray();
        }

        if pending_exit.swap(false, Ordering::SeqCst) {
            on_before_exit();
            self.tray_icon.take();
            #[cfg(windows)]
            if let Some(hwnd) = find_app_hwnd() {
                unsafe {
                    let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            std::process::exit(0);
        }
    }
}

#[cfg(windows)]
fn find_app_hwnd() -> Option<HWND> {
    unsafe {
        let hwnd = FindWindowW(None, w!("FloatScreen")).ok()?;
        if hwnd.0.is_null() {
            None
        } else {
            Some(hwnd)
        }
    }
}

fn load_tray_icon() -> Result<tray_icon::Icon, String> {
    let ico_bytes = include_bytes!("../../assets/icon.ico");
    if let Ok(img) = image::load_from_memory_with_format(ico_bytes, image::ImageFormat::Ico) {
        let rgba = img.into_rgba8();
        let (w, h) = rgba.dimensions();
        if let Ok(icon) = tray_icon::Icon::from_rgba(rgba.into_raw(), w, h) {
            return Ok(icon);
        }
    }

    let png_bytes = include_bytes!("../../assets/icon.png");
    let img = image::load_from_memory(png_bytes)
        .map_err(|e| format!("Failed to decode icon.png: {e}"))?
        .into_rgba8();
    let (w, h) = img.dimensions();
    tray_icon::Icon::from_rgba(img.into_raw(), w, h)
        .map_err(|e| format!("Failed to build tray icon: {e}"))
}
