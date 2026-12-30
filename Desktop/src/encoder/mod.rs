pub mod capture;
pub mod chunker;
pub mod color;
pub mod gpu_encoder;
pub mod intel_encoder;
pub mod nvenc_dll_encoder;
pub mod software_encoder;

use crate::control::device::GpDriver;
use crate::control::ioctl::{GP_BUFFERS_PER_DISPLAY, GP_MAX_DISPLAYS};
use crate::encoder::capture::SharedCapture;
use crate::encoder::chunker::{chunk_encoded_frame, FrameKind, NamedChunk};
use crate::encoder::color::{bgra_to_nv12, ColorSpace, Nv12Frame};
use crate::encoder::gpu_encoder::GpuHardwareEncoder;
use crate::encoder::intel_encoder::IntelHardwareEncoder;
use crate::encoder::software_encoder::OpenH264SoftwareEncoder;
use anyhow::Result;
use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub trait ChunkSink: Send + Sync {
    fn push_chunks(&self, chunks: Vec<NamedChunk>);
}

pub trait FrameEncoder: Send {
    fn encode(&mut self, frame: &Nv12Frame, force_idr: bool) -> Result<Vec<u8>>;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

pub fn align_up_16(v: u32) -> u32 {
    v.div_ceil(16) * 16
}

pub fn encoder_display_name(backend: &str) -> &'static str {
    match backend {
        "gpu-hardware" => "GPU Hardware",
        "gpu-nvenc-dll" => "GPU Hardware (NVENC DLL)",
        "intel-hardware" => "Intel Hardware",
        _ => "Software (OpenH264)",
    }
}

/// Priority chain:
/// 1. Dedicated Graphics Card (MF HW MFT -> nvEncodeAPI64.dll fallback inside GpuHardwareEncoder)
/// 2. Intel Hardware Encoder (Intel Quick Sync / Intel MFT)
/// 3. Software Encoder (OpenH264 CPU)
pub fn create_encoder_with_fallback(
    width: u32,
    height: u32,
    fps: u32,
    bitrate_bps: u32,
    color_space: ColorSpace,
) -> Result<(Box<dyn FrameEncoder>, &'static str)> {
    match GpuHardwareEncoder::new(width, height, fps, bitrate_bps, color_space) {
        Ok(gpu) => return Ok((Box::new(gpu), "gpu-hardware")),
        Err(err) => eprintln!("[encoder] GPU hardware encoder unavailable: {err}"),
    }

    match IntelHardwareEncoder::new(width, height, fps, bitrate_bps, color_space) {
        Ok(intel) => return Ok((Box::new(intel), "intel-hardware")),
        Err(err) => eprintln!("[encoder] Intel hardware encoder unavailable: {err}"),
    }

    eprintln!("[encoder] falling back to OpenH264 software encoder");
    let sw = OpenH264SoftwareEncoder::new(width, height, fps, bitrate_bps, color_space)?;
    Ok((Box::new(sw), "software-openh264"))
}

#[derive(Clone, Debug)]
pub struct EncoderConfig {
    pub display_name: String,
    pub client_id: u8,
    pub slot: u8,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_bps: u32,
    pub gop_p_frames: u32,
    pub color_space: ColorSpace,
}

pub struct EncoderControl {
    pub force_idr: AtomicBool,
}

impl Default for EncoderControl {
    fn default() -> Self {
        Self {
            force_idr: AtomicBool::new(true),
        }
    }
}

impl EncoderControl {
    pub fn request_idr(&self) {
        self.force_idr.store(true, Ordering::Release);
    }
}

pub fn run_encoder_pipeline(
    cfg: EncoderConfig,
    drv: Arc<GpDriver>,
    capture: Arc<SharedCapture>,
    ctrl: Arc<EncoderControl>,
    sink: Arc<dyn ChunkSink>,
    running: Arc<AtomicBool>,
    mut encoder: Box<dyn FrameEncoder>,
) -> Result<()> {
    let mut p_count: u32 = 0;
    let mut frame_id: u32 = 0;
    let mut last_counter: u32 = 0;
    let period = Duration::from_secs_f64(1.0 / (cfg.fps.max(1) as f64));
    let mut last_tick = Instant::now() - period;

    while running.load(Ordering::SeqCst) {
        let signaled = capture.wait_bell(25);
        if !signaled && last_tick.elapsed() < period {
            continue;
        }
        last_tick = Instant::now();

        let mut active_slot = 0usize;
        let mut counter_changed = false;
        let mut current_counter = last_counter;

        if let Ok(list) = drv.list_displays() {
            let count = (list.count as usize).min(GP_MAX_DISPLAYS);
            for i in 0..count {
                if let Some(it) = list.read_info(i) {
                    if it.name.eq_ignore_ascii_case(&cfg.display_name) {
                        active_slot = (it.active_buffer_index as usize) % GP_BUFFERS_PER_DISPLAY;
                        current_counter = it.frame_counter;
                        counter_changed = current_counter != last_counter;
                        break;
                    }
                }
            }
        }

        if !signaled && !counter_changed {
            continue;
        }

        let Some((bgra, row_pitch)) = capture.read_bgra_frame(active_slot, 16)? else {
            continue;
        };

        last_counter = current_counter;
        frame_id = frame_id.wrapping_add(1);

        let requested = ctrl.force_idr.swap(false, Ordering::AcqRel);
        let is_idr = requested || p_count >= cfg.gop_p_frames;
        if is_idr {
            p_count = 0;
        } else {
            p_count += 1;
        }

        let encoded = if let Some(sw) = encoder
            .as_any_mut()
            .downcast_mut::<OpenH264SoftwareEncoder>()
        {
            sw.encode_bgra(&bgra, row_pitch, cfg.width, cfg.height, is_idr)?
        } else {
            let nv12 = bgra_to_nv12(&bgra, row_pitch, cfg.width, cfg.height, cfg.color_space);
            let expected_nv12 =
                nv12.y_stride * (cfg.height as usize) + nv12.uv_stride * ((cfg.height as usize) / 2);
            if nv12.data.len() < expected_nv12 {
                continue;
            }
            encoder.encode(&nv12, is_idr)?
        };

        if encoded.is_empty() {
            continue;
        }

        let kind = if is_idr { FrameKind::Idr } else { FrameKind::P };
        let chunks = chunk_encoded_frame(
            &cfg.display_name,
            cfg.client_id,
            cfg.slot,
            frame_id,
            kind,
            &encoded,
        );
        sink.push_chunks(chunks);
    }

    Ok(())
}
