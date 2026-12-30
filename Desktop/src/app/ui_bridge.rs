use crate::app::startup_tray::{is_run_at_startup_enabled, set_run_at_startup};
use crate::app::update_app::{
    mark_whats_new_seen, prepare_whats_new_on_startup, AppUpdateController, GITHUB_PAGES_URL,
};
use crate::app::window_tray::WindowTrayController;
use crate::control::ioctl::{encode_name, GpAddDisplayRequest, GP_MAX_DISPLAYS};
use crate::control::session::SessionManager;
use crate::encoder::encoder_display_name;
use crate::transport::protocol::{DisplaySummary, PcEvent};
use crate::transport::udp_bus::UdpBus;
use slint::{ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

slint::include_modules!();

const MOBILE_ALIVE_WINDOW: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(200);
const THEME_POLL_EVERY_TICKS: u32 = 10; // ~2s

pub struct UiBridgeState {
    pub host_ip: String,
    pub mobile_name: String,
    pub mobile_connected: bool,
    pub mobile_client_id: u8,
    pub last_displays_sig: String,
}

impl UiBridgeState {
    pub fn new(host_ip: String) -> Self {
        Self {
            mobile_name: format!("IP: {host_ip}"),
            host_ip,
            mobile_connected: false,
            mobile_client_id: 1,
            last_displays_sig: String::new(),
        }
    }
}

#[cfg(windows)]
fn detect_windows_dark_theme() -> bool {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let output = Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "/v",
            "AppsUseLightTheme",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    if let Ok(out) = output {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            for line in stdout.lines() {
                if line.contains("AppsUseLightTheme") {
                    if let Some(hex_or_num) = line.split_whitespace().last() {
                        let cleaned = hex_or_num.trim_start_matches("0x").trim_start_matches("0X");
                        if let Ok(val) = u32::from_str_radix(cleaned, 16) {
                            return val == 0;
                        }
                    }
                }
            }
        }
    }
    true
}

#[cfg(not(windows))]
fn detect_windows_dark_theme() -> bool {
    true
}

fn to_string_model(items: &[String]) -> ModelRc<SharedString> {
    let vec: Vec<SharedString> = items.iter().map(|s| SharedString::from(s.as_str())).collect();
    ModelRc::from(Rc::new(VecModel::from(vec)))
}

fn take_notes_preview(items: &[String], max_items: usize) -> (Vec<String>, bool) {
    if items.len() <= max_items {
        (items.to_vec(), false)
    } else {
        (items[..max_items].to_vec(), true)
    }
}

fn broadcast_displays_refresh(bus: &UdpBus, mgr: &SessionManager) {
    if let Ok(resp) = mgr.drv.list_displays() {
        let count = (resp.count as usize).min(GP_MAX_DISPLAYS);
        let mut items = Vec::with_capacity(count);
        for i in 0..count {
            if let Some(it) = resp.read_info(i) {
                items.push(DisplaySummary {
                    slot: it.slot_index,
                    name: it.name,
                    width: it.width,
                    height: it.height,
                    fps: it.refresh_rate,
                    active: it.is_active != 0,
                    powered_on: it.is_powered_on != 0,
                    frames: it.frame_counter,
                });
            }
        }
        bus.broadcast_event(&PcEvent::Displays { items });
    }
}

fn detect_encoder_label(mgr: &SessionManager, name: &str, active: bool) -> String {
    if let Some(backend) = mgr.encoder_for_display(name) {
        return encoder_display_name(&backend).to_string();
    }
    if active {
        "Software (OpenH264)".to_string()
    } else {
        "Idle".to_string()
    }
}

fn any_display_streaming(mgr: &SessionManager) -> bool {
    if let Ok(resp) = mgr.drv.list_displays() {
        let count = (resp.count as usize).min(GP_MAX_DISPLAYS);
        for i in 0..count {
            if let Some(it) = resp.read_info(i) {
                if mgr.client_for_display(&it.name).is_some() || it.is_active != 0 {
                    return true;
                }
            }
        }
    }
    false
}

fn is_display_streaming(mgr: &SessionManager, name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    if mgr.client_for_display(trimmed).is_some() {
        return true;
    }
    if let Ok(resp) = mgr.drv.list_displays() {
        let count = (resp.count as usize).min(GP_MAX_DISPLAYS);
        for i in 0..count {
            if let Some(it) = resp.read_info(i) {
                if it.name.eq_ignore_ascii_case(trimmed) && it.is_active != 0 {
                    return true;
                }
            }
        }
    }
    false
}

pub fn run_slint_ui(
    rt: Arc<tokio::runtime::Runtime>,
    mgr: Arc<SessionManager>,
    bus: Arc<UdpBus>,
    ui_state: Arc<Mutex<UiBridgeState>>,
    start_hidden: bool,
) -> anyhow::Result<()> {
    let app = AppWindow::new()?;
    app.set_system_dark_theme(detect_windows_dark_theme());

    let initial_ip = ui_state
        .lock()
        .ok()
        .map(|s| s.host_ip.clone())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    app.set_host_ip(initial_ip.into());

    app.set_current_version(env!("CARGO_PKG_VERSION").into());
    app.set_run_at_startup(is_run_at_startup_enabled());

    let whats_new = prepare_whats_new_on_startup();
    if whats_new.show_whats_new {
        app.set_show_whats_new(true);
        app.set_whats_new_title(
            format!(
                "What's New (v{} -> v{})",
                whats_new.old_version, whats_new.new_version
            )
            .into(),
        );
        app.set_whats_new_pc_notes(to_string_model(&whats_new.sections.pc));
        app.set_whats_new_driver_notes(to_string_model(&whats_new.sections.driver));
    }

    let updater = Arc::new(Mutex::new(AppUpdateController::new()));
    let tray = Arc::new(Mutex::new(WindowTrayController::new()));
    let pending_restore = Arc::new(AtomicBool::new(false));
    let pending_exit = Arc::new(AtomicBool::new(false));
    let pending_initial_hide = Arc::new(AtomicBool::new(start_hidden));

    refresh_displays_model(&app, &mgr, &bus, &ui_state, true);

    // Start / Stop
    {
        let app_weak = app.as_weak();
        let mgr = mgr.clone();
        let bus = bus.clone();
        let ui_state = ui_state.clone();
        app.on_toggle_start(move |name| {
            let name_str = name.trim().to_string();
            if name_str.is_empty() {
                return;
            }
            let is_active = mgr.client_for_display(&name_str).is_some();
            if is_active {
                let _ = mgr.turn_off(&name_str, true);
                bus.notify_stream_stopped(Some(name_str.clone()), "ui_off");
                broadcast_displays_refresh(&bus, &mgr);
            } else {
                if any_display_streaming(&mgr) {
                    eprintln!("[ui] start blocked: another display is already active");
                    return;
                }

                let mobile_info = bus.latest_connected_mobile(MOBILE_ALIVE_WINDOW);
                let ui_connected = app_weak
                    .upgrade()
                    .map(|a| a.get_mobile_connected())
                    .unwrap_or(false);
                if !(mobile_info.is_some() || ui_connected) {
                    eprintln!("[ui] start blocked: no mobile connected");
                    return;
                }

                let client_id = mobile_info
                    .map(|(cid, _, _)| cid)
                    .or_else(|| ui_state.lock().ok().map(|s| s.mobile_client_id))
                    .filter(|&cid| cid != 0)
                    .unwrap_or(1u8);

                match mgr.turn_on(&name_str, client_id) {
                    Ok(()) => {
                        bus.notify_stream_started(&mgr, client_id, &name_str);
                        broadcast_displays_refresh(&bus, &mgr);
                    }
                    Err(e) => eprintln!("[ui] turn_on '{name_str}' failed: {e:#}"),
                }
            }
            if let Some(app) = app_weak.upgrade() {
                refresh_displays_model(&app, &mgr, &bus, &ui_state, true);
            }
        });
    }

    // Add / Update display
    {
        let app_weak = app.as_weak();
        let mgr = mgr.clone();
        let bus = bus.clone();
        let ui_state = ui_state.clone();
        app.on_submit_display(move |is_edit, name, w, h, fps| {
            let clean = name.trim().to_string();
            if clean.is_empty() {
                return;
            }
            let width = w.max(320) as u32;
            let height = h.max(240) as u32;
            let fps = fps.clamp(1, 240) as u32;

            if is_edit {
                if let Err(e) = mgr.drv.update_display(&clean, width, height, fps) {
                    eprintln!("[ui] update_display '{clean}' failed: {e:#}");
                } else {
                    mgr.request_idr(&clean);
                    broadcast_displays_refresh(&bus, &mgr);
                }
            } else {
                if any_display_streaming(&mgr) {
                    eprintln!("[ui] add blocked: display streaming active");
                    return;
                }
                let mut req = GpAddDisplayRequest::default();
                req.client_pid = mgr.pid;
                req.name = encode_name(&clean);
                req.width = width;
                req.height = height;
                req.refresh_rate = fps;
                if let Err(e) = mgr.drv.add_display(&req) {
                    eprintln!("[ui] add_display '{clean}' failed: {e:#}");
                } else {
                    broadcast_displays_refresh(&bus, &mgr);
                }
            }
            if let Some(app) = app_weak.upgrade() {
                refresh_displays_model(&app, &mgr, &bus, &ui_state, true);
            }
        });
    }

    // Delete / Reset All
    {
        let app_weak = app.as_weak();
        let mgr = mgr.clone();
        let bus = bus.clone();
        let ui_state = ui_state.clone();
        app.on_execute_confirm(move |action, target| {
            match action.as_str() {
                "delete" => {
                    let name = target.trim().to_string();
                    if name.is_empty() || is_display_streaming(&mgr, &name) {
                        return;
                    }
                    if let Err(e) = mgr.drv.remove_display(&name) {
                        eprintln!("[ui] remove_display '{name}' failed: {e:#}");
                    }
                    bus.notify_stream_stopped(Some(name), "ui_removed");
                    broadcast_displays_refresh(&bus, &mgr);
                }
                "reset-all" => {
                    if any_display_streaming(&mgr) {
                        return;
                    }
                    mgr.shutdown_all(true);
                    if let Err(e) = mgr.drv.remove_all() {
                        eprintln!("[ui] remove_all failed: {e:#}");
                    }
                    bus.notify_stream_stopped(None, "ui_reset_all");
                    broadcast_displays_refresh(&bus, &mgr);
                }
                _ => {}
            }
            if let Some(app) = app_weak.upgrade() {
                refresh_displays_model(&app, &mgr, &bus, &ui_state, true);
            }
        });
    }

    // Startup toggle
    {
        let app_weak = app.as_weak();
        app.on_toggle_run_at_startup(move |enabled| {
            if let Err(e) = set_run_at_startup(enabled) {
                eprintln!("[ui] startup toggle failed: {e}");
            }
            let actual = is_run_at_startup_enabled();
            if let Some(app) = app_weak.upgrade() {
                app.set_run_at_startup(actual);
            }
        });
    }

    // Update callbacks
    {
        let rt = rt.clone();
        let updater = updater.clone();
        let app_weak = app.as_weak();
        app.on_check_update(move || {
            if let Ok(mut u) = updater.lock() {
                u.check_for_update(&rt);
            }
            if let Some(app) = app_weak.upgrade() {
                sync_updater_to_ui(&app, &updater);
            }
        });
    }

    {
        let rt = rt.clone();
        let updater = updater.clone();
        let app_weak = app.as_weak();
        app.on_download_update(move || {
            if let Ok(mut u) = updater.lock() {
                u.start_download(&rt);
            }
            if let Some(app) = app_weak.upgrade() {
                sync_updater_to_ui(&app, &updater);
            }
        });
    }

    {
        let updater = updater.clone();
        let mgr = mgr.clone();
        let bus = bus.clone();
        let app_weak = app.as_weak();
        app.on_install_silent_update(move || {
            if let Ok(mut u) = updater.lock() {
                u.install_downloaded(
                    |msg| {
                        if let Some(app) = app_weak.upgrade() {
                            app.set_update_status(msg.into());
                        }
                    },
                    || {
                        bus.notify_peer_crashed("app_update_install");
                        mgr.shutdown_all(true);
                    },
                );
            }
        });
    }

    {
        let app_weak = app.as_weak();
        app.on_dismiss_whats_new(move || {
            mark_whats_new_seen();
            if let Some(app) = app_weak.upgrade() {
                app.set_show_whats_new(false);
            }
        });
    }

    app.on_open_website(|| {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = std::process::Command::new("explorer.exe")
                .arg(GITHUB_PAGES_URL)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    });

    let poll_timer = Timer::default();
    let tick_count = Arc::new(std::sync::atomic::AtomicU32::new(0));
    {
        let app_weak = app.as_weak();
        let mgr = mgr.clone();
        let bus = bus.clone();
        let ui_state = ui_state.clone();
        let updater = updater.clone();
        let tray = tray.clone();
        let pending_restore = pending_restore.clone();
        let pending_exit = pending_exit.clone();
        let pending_initial_hide = pending_initial_hide.clone();
        let tick_count = tick_count.clone();

        poll_timer.start(TimerMode::Repeated, POLL_INTERVAL, move || {
            let Some(app) = app_weak.upgrade() else {
                return;
            };

            let tick = tick_count.fetch_add(1, Ordering::Relaxed);

            if pending_initial_hide.load(Ordering::Acquire) {
                if let Ok(t) = tray.lock() {
                    if t.hide_to_tray() {
                        pending_initial_hide.store(false, Ordering::Release);
                    }
                }
            }

            if let Ok(mut t) = tray.lock() {
                t.poll_events(&pending_restore, &pending_exit, || {
                    bus.notify_peer_crashed("tray_exit");
                    mgr.shutdown_all(true);
                });
            }

            if pending_restore.swap(false, Ordering::AcqRel) {
                let _ = app.show();
            }

            if pending_exit.swap(false, Ordering::AcqRel) {
                let _ = slint::quit_event_loop();
                return;
            }

            if tick % THEME_POLL_EVERY_TICKS == 0 {
                let dark = detect_windows_dark_theme();
                if app.get_system_dark_theme() != dark {
                    app.set_system_dark_theme(dark);
                }
            }

            if let Ok(mut u) = updater.lock() {
                u.poll(|_| {}, || {});
            }
            sync_updater_to_ui(&app, &updater);

            refresh_displays_model(&app, &mgr, &bus, &ui_state, false);
        });
    }

    app.run()?;
    let _ = pending_restore.load(Ordering::Relaxed);
    bus.notify_peer_crashed("ui_closed");
    mgr.shutdown_all(true);
    Ok(())
}

fn sync_updater_to_ui(app: &AppWindow, updater: &Arc<Mutex<AppUpdateController>>) {
    if let Ok(u) = updater.lock() {
        let (pc_short, pc_has_more) = take_notes_preview(&u.pending_notes_sections.pc, 3);
        let (drv_short, drv_has_more) = take_notes_preview(&u.pending_notes_sections.driver, 3);
        let has_more = pc_has_more || drv_has_more;

        let status = if u.downloaded_ready {
            String::new()
        } else {
            u.status_message.clone()
        };
        app.set_update_status(status.into());
        app.set_update_available(u.update_available);
        app.set_downloaded_ready(u.downloaded_ready);
        app.set_is_downloading(u.updating);
        app.set_download_progress(u.progress);
        app.set_release_pc_notes_short(to_string_model(&pc_short));
        app.set_release_pc_notes_full(to_string_model(&u.pending_notes_sections.pc));
        app.set_release_driver_notes_short(to_string_model(&drv_short));
        app.set_release_driver_notes_full(to_string_model(&u.pending_notes_sections.driver));
        app.set_release_notes_has_more(has_more);
    }
}

fn refresh_displays_model(
    app: &AppWindow,
    mgr: &Arc<SessionManager>,
    bus: &Arc<UdpBus>,
    ui_state: &Arc<Mutex<UiBridgeState>>,
    force: bool,
) {
    let mut rows = Vec::new();
    let mut any_streaming = false;
    let mut active_display_name = String::new();
    let mut sig = String::new();

    if let Ok(resp) = mgr.drv.list_displays() {
        let count = (resp.count as usize).min(GP_MAX_DISPLAYS);
        for i in 0..count {
            if let Some(it) = resp.read_info(i) {
                let active = mgr.client_for_display(&it.name).is_some() || it.is_active != 0;
                if active {
                    any_streaming = true;
                    if active_display_name.is_empty() {
                        active_display_name = it.name.clone();
                    }
                }
                let enc = detect_encoder_label(mgr, &it.name, active);
                sig.push_str(&format!(
                    "{}:{}x{}@{}Hz:{}:{};",
                    it.name, it.width, it.height, it.refresh_rate, active, enc
                ));
                rows.push(DisplayItemUi {
                    name: it.name.into(),
                    width: it.width as i32,
                    height: it.height as i32,
                    fps: it.refresh_rate as i32,
                    active,
                    encoder: enc.into(),
                });
            }
        }
    }

    let host_ip = ui_state
        .lock()
        .ok()
        .map(|s| s.host_ip.clone())
        .unwrap_or_else(|| "127.0.0.1".to_string());

    let (mobile_label, mobile_connected, client_id) =
        if let Some((cid, device_name, ip)) = bus.latest_connected_mobile(MOBILE_ALIVE_WINDOW) {
            let label = if device_name.is_empty() {
                format!("Android ({ip})")
            } else {
                device_name
            };
            (label, true, cid)
        } else {
            (String::new(), false, 1u8)
        };

    sig.push_str(&format!(
        "|ip:{host_ip}|m:{mobile_label}:{mobile_connected}:{client_id}|s:{any_streaming}|a:{active_display_name}"
    ));

    let should_push = force || {
        ui_state
            .lock()
            .ok()
            .map(|mut st| {
                st.mobile_name = mobile_label.clone();
                st.mobile_connected = mobile_connected;
                st.mobile_client_id = client_id;
                if st.last_displays_sig == sig {
                    false
                } else {
                    st.last_displays_sig = sig.clone();
                    true
                }
            })
            .unwrap_or(true)
    };

    if should_push {
        app.set_host_ip(host_ip.into());
        app.set_mobile_name(mobile_label.into());
        app.set_mobile_connected(mobile_connected);
        let model = Rc::new(VecModel::from(rows));
        app.set_displays(ModelRc::from(model));
        app.set_any_streaming(any_streaming);
        app.set_active_display_name(active_display_name.into());
    }
}
