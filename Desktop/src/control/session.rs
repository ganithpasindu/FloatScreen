use crate::control::device::GpDriver;
use crate::control::ioctl::{GpRegisterClientRequest, GP_MAX_DISPLAYS};
use crate::encoder::capture::SharedCapture;
use crate::encoder::color::ColorSpace;
use crate::encoder::{
    create_encoder_with_fallback, run_encoder_pipeline, ChunkSink, EncoderConfig, EncoderControl,
    FrameEncoder,
};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

pub struct DisplaySession {
    pub client_id: u8,
    pub running: Arc<AtomicBool>,
    pub encoder_ctrl: Arc<EncoderControl>,
    join_handle: Option<JoinHandle<()>>,
}

pub struct SessionManager {
    pub drv: Arc<GpDriver>,
    pub pid: u32,
    pub sink: Arc<dyn ChunkSink>,
    pub gop_p_frames: u32,
    pub color_space: ColorSpace,
    pub bitrate_bps: u32,
    reg_state: Mutex<GpRegisterClientRequest>,
    sessions: Mutex<HashMap<String, DisplaySession>>,
    encoders: Arc<Mutex<HashMap<String, String>>>,
}

impl SessionManager {
    pub fn new(
        drv: Arc<GpDriver>,
        sink: Arc<dyn ChunkSink>,
        gop_p_frames: u32,
        color_space: ColorSpace,
        bitrate_bps: u32,
    ) -> Self {
        let pid = std::process::id();
        let mut reg = GpRegisterClientRequest::default();
        reg.client_pid = pid;
        Self {
            drv,
            pid,
            sink,
            gop_p_frames,
            color_space,
            bitrate_bps,
            reg_state: Mutex::new(reg),
            sessions: Mutex::new(HashMap::new()),
            encoders: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn turn_on(&self, name: &str, client_id: u8) -> Result<()> {
        let key = name.trim().to_lowercase();
        self.turn_off(&key, false)?;

        let list = self.drv.list_displays()?;
        let count = (list.count as usize).min(GP_MAX_DISPLAYS);
        let item = (0..count)
            .filter_map(|i| list.read_info(i))
            .find(|it| it.name.eq_ignore_ascii_case(name.trim()))
            .context("Display not found in list")?;

        if !item.is_authorized() {
            eprintln!(
                "[session] warning: display '{}' reports client_authorized=0",
                item.name
            );
        }

        let slot = (item.slot_index as usize).min(GP_MAX_DISPLAYS - 1);
        let width = item.width.max(1);
        let height = item.height.max(1);
        let fps = item.refresh_rate.max(1);

        let capture = Arc::new(SharedCapture::new(slot, width, height)?);

        // Prepare registration snapshot while holding mutex, release lock before DeviceIoControl
        let reg_snapshot = {
            let mut reg = self.reg_state.lock().unwrap();
            reg.client_pid = self.pid;
            reg.bell_event_handles[slot] = capture.bell_u64();
            reg.shared_texture_nt_handles[slot] = capture.nt_handles_u64();
            reg.bell_event_names[slot] = capture.bell_name_128();
            reg.shared_texture_names[slot] = capture.tex_names_128();
            *reg
        };
        self.drv.register_client(&reg_snapshot)?;

        let latest = self.drv.list_displays()?;
        let latest_count = (latest.count as usize).min(GP_MAX_DISPLAYS);
        let latest_item = (0..latest_count)
            .filter_map(|i| latest.read_info(i))
            .find(|it| it.name.eq_ignore_ascii_case(name.trim()))
            .unwrap_or(item);

        let needs_confirm = latest_item.requires_explicit_power_on != 0;
        let generation = latest_item.client_generation;
        if needs_confirm {
            let _ = self.drv.rearm_display(name.trim(), generation);
        }
        self.drv
            .set_power(name.trim(), true, needs_confirm, generation)?;

        let running = Arc::new(AtomicBool::new(true));
        let encoder_ctrl = Arc::new(EncoderControl::default());

        let cfg = EncoderConfig {
            display_name: name.trim().to_string(),
            client_id,
            slot: slot as u8,
            width,
            height,
            fps,
            bitrate_bps: self.bitrate_bps,
            gop_p_frames: self.gop_p_frames,
            color_space: self.color_space,
        };

        let run_t = running.clone();
        let drv_t = self.drv.clone();
        let ctrl_t = encoder_ctrl.clone();
        let sink_t = self.sink.clone();
        let encoders_t = self.encoders.clone();
        let key_t = key.clone();
        let name_owned = name.trim().to_string();

        let join_handle = thread::spawn(move || {
            let enc: Box<dyn FrameEncoder> = match create_encoder_with_fallback(
                cfg.width,
                cfg.height,
                cfg.fps,
                cfg.bitrate_bps,
                cfg.color_space,
            ) {
                Ok((encoder, backend)) => {
                    eprintln!("[encoder {name_owned}] active backend: {backend}");
                    if let Ok(mut map) = encoders_t.lock() {
                        map.insert(key_t, backend.to_string());
                    }
                    encoder
                }
                Err(err) => {
                    eprintln!("[encoder {name_owned}] All H.264 encoders failed: {err:#}");
                    return;
                }
            };

            if let Err(e) =
                run_encoder_pipeline(cfg, drv_t, capture, ctrl_t, sink_t, run_t, enc)
            {
                eprintln!("[encoder {name_owned}] Error: {e:#}");
            }
        });

        self.sessions.lock().unwrap().insert(
            key,
            DisplaySession {
                client_id,
                running,
                encoder_ctrl,
                join_handle: Some(join_handle),
            },
        );
        Ok(())
    }

    pub fn turn_off(&self, name: &str, set_driver_power: bool) -> Result<()> {
        let key = name.trim().to_lowercase();
        let existing = self.sessions.lock().unwrap().remove(&key);
        if let Ok(mut map) = self.encoders.lock() {
            map.remove(&key);
        }
        if let Some(mut sess) = existing {
            eprintln!(
                "[session] turning off '{}' (client_id={})",
                name.trim(),
                sess.client_id
            );
            sess.running.store(false, Ordering::SeqCst);
            if let Some(jh) = sess.join_handle.take() {
                let _ = jh.join();
            }
        }
        if set_driver_power {
            let generation = self
                .drv
                .list_displays()
                .ok()
                .and_then(|list| {
                    let count = (list.count as usize).min(GP_MAX_DISPLAYS);
                    (0..count)
                        .filter_map(|i| list.read_info(i))
                        .find(|it| it.name.eq_ignore_ascii_case(name.trim()))
                        .map(|it| it.client_generation)
                })
                .unwrap_or(0);
            self.drv.set_power(name.trim(), false, false, generation)?;
        }
        Ok(())
    }

    pub fn turn_off_for_client(&self, client_id: u8, set_driver_power: bool) {
        let keys: Vec<String> = self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(k, s)| if s.client_id == client_id { Some(k.clone()) } else { None })
            .collect();
        for k in keys {
            let _ = self.turn_off(&k, set_driver_power);
        }
    }

    pub fn client_for_display(&self, name: &str) -> Option<u8> {
        let key = name.trim().to_lowercase();
        self.sessions
            .lock()
            .ok()
            .and_then(|g| g.get(&key).map(|s| s.client_id))
    }

    pub fn encoder_for_display(&self, name: &str) -> Option<String> {
        let key = name.trim().to_lowercase();
        self.encoders
            .lock()
            .ok()
            .and_then(|g| g.get(&key).cloned())
    }

    pub fn request_idr(&self, name: &str) {
        let key = name.trim().to_lowercase();
        if let Some(sess) = self.sessions.lock().unwrap().get(&key) {
            eprintln!(
                "[session] IDR requested for '{}' (client_id={})",
                name.trim(),
                sess.client_id
            );
            sess.encoder_ctrl.request_idr();
        }
    }

    pub fn shutdown_all(&self, set_driver_power: bool) {
        let keys: Vec<String> = self.sessions.lock().unwrap().keys().cloned().collect();
        for k in keys {
            let _ = self.turn_off(&k, set_driver_power);
        }
        if let Ok(mut map) = self.encoders.lock() {
            map.clear();
        }
    }
}
