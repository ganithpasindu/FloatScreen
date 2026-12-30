use crate::control::device::GpDriver;
use crate::control::ioctl::{GP_BUFFERS_PER_DISPLAY, GP_MAX_DISPLAYS};
use crate::encoder::capture::SharedCapture;
use crate::encoder::chunker::{chunk_encoded_frame, FrameKind, NamedChunk};
use crate::encoder::color::{bgra_to_nv12, ColorSpace, Nv12Frame};
use anyhow::{bail, Context, Result};
use openh264::encoder::{Encoder as OpenH264Encoder, EncoderConfig as SwEncoderConfig};
use openh264::formats::YUVSource;
use openh264::OpenH264API;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{Interface, GUID, HRESULT, VARIANT};
use windows::Win32::Media::MediaFoundation::{
    ICodecAPI, IMFActivate, IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFTransform,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFTEnumEx,
    MFVideoFormat_H264, MFVideoFormat_NV12, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_ASYNCMFT,
    MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT,
    MFT_FRIENDLY_NAME_Attribute, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFT_REGISTER_TYPE_INFO,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

const MF_E_TRANSFORM_NEED_MORE_INPUT: HRESULT = HRESULT(0xC00D6D72_u32 as i32);

const CODECAPI_AV_ENC_VIDEO_FORCE_KEY_FRAME: GUID = GUID::from_values(
    0x398c1b98,
    0x4688,
    0x405f,
    [0x98, 0x26, 0x72, 0xe2, 0x59, 0xda, 0x33, 0x4f],
);
const MF_TRANSFORM_ASYNC: GUID = GUID::from_values(
    0xf81a699a,
    0x649a,
    0x497d,
    [0x8c, 0x73, 0x29, 0xf8, 0xdc, 0x6a, 0xf9, 0x37],
);
const MF_TRANSFORM_ASYNC_UNLOCK: GUID = GUID::from_values(
    0xe5666d32,
    0x5518,
    0x46d6,
    [0xcd, 0x7f, 0x24, 0x2f, 0x57, 0xbf, 0x90, 0xbe],
);
const MF_MT_MAJOR_TYPE: GUID = GUID::from_values(
    0x48eba18e,
    0xf8c9,
    0x4687,
    [0x98, 0x40, 0x46, 0x97, 0x7a, 0x1d, 0x9b, 0xbc],
);
const MF_MT_SUBTYPE: GUID = GUID::from_values(
    0xf7e34c9a,
    0x42e8,
    0x4714,
    [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5],
);
const MF_MT_FRAME_SIZE: GUID = GUID::from_values(
    0x1652c33d,
    0xd6b2,
    0x4012,
    [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d],
);
const MF_MT_FRAME_RATE: GUID = GUID::from_values(
    0xc459a2e8,
    0x3d2c,
    0x4e44,
    [0xb1, 0x32, 0xee, 0xe5, 0x18, 0x27, 0x94, 0x3a],
);
const MF_MT_AVG_BITRATE: GUID = GUID::from_values(
    0x20332624,
    0xfb0d,
    0x4d9e,
    [0xbd, 0x0d, 0xcb, 0x67, 0x86, 0xc3, 0x92, 0x37],
);
const MF_MT_INTERLACE_MODE: GUID = GUID::from_values(
    0xe2724bb8,
    0xe676,
    0x4806,
    [0xb4, 0xb2, 0xa8, 0xd6, 0xef, 0xb4, 0x4c, 0xdd],
);
const MFVIDEO_INTERLACE_PROGRESSIVE: u32 = 2;

pub trait ChunkSink: Send + Sync {
    fn push_chunks(&self, chunks: Vec<NamedChunk>);
}

pub trait FrameEncoder: Send {
    fn encode(&mut self, frame: &Nv12Frame, force_idr: bool) -> Result<Vec<u8>>;
}

pub struct MfH264HardwareEncoder {
    transform: IMFTransform,
    input_stream_id: u32,
    output_stream_id: u32,
    frame_duration_100ns: i64,
    pts_100ns: i64,
}

unsafe impl Send for MfH264HardwareEncoder {}

impl MfH264HardwareEncoder {
    pub fn new(width: u32, height: u32, fps: u32, bitrate_bps: u32) -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }

        let input_type_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_NV12,
        };
        let output_type_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_H264,
        };

        let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count: u32 = 0;

        unsafe {
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_HARDWARE
                    | MFT_ENUM_FLAG_ASYNCMFT
                    | MFT_ENUM_FLAG_SYNCMFT
                    | MFT_ENUM_FLAG_SORTANDFILTER,
                Some(&input_type_info),
                Some(&output_type_info),
                &mut activates,
                &mut count,
            )
            .context("MFTEnumEx H.264 encoder failed")?;
        }

        if count == 0 || activates.is_null() {
            bail!("No H.264 Media Foundation encoder found");
        }

        let aligned_w = align_up_16(width.max(16));
        let aligned_h = align_up_16(height.max(16));
        let pack_size = ((aligned_w as u64) << 32) | (aligned_h as u64);
        let fps_clamped = fps.max(1);
        let pack_fps = ((fps_clamped as u64) << 32) | 1u64;
        let bitrate = if bitrate_bps == 0 {
            2_000_000
        } else {
            bitrate_bps
        };

        let slice = unsafe { std::slice::from_raw_parts(activates, count as usize) };
        let mut last_err: Option<anyhow::Error> = None;
        let mut selected: Option<(IMFTransform, u32, u32)> = None;

        for (i, act_opt) in slice.iter().enumerate() {
            let Some(activate) = act_opt.as_ref() else {
                continue;
            };

            let name = unsafe { read_friendly_name(activate) };
            let transform: IMFTransform = match unsafe { activate.ActivateObject::<IMFTransform>() } {
                Ok(t) => t,
                Err(e) => {
                    last_err = Some(anyhow::anyhow!(
                        "MFT[{i}] ({name}) ActivateObject failed: {e}"
                    ));
                    continue;
                }
            };

            unsafe {
                if let Ok(attrs) = transform.GetAttributes() {
                    if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                        let _ = attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1);
                    }
                }
            }

            let mut input_ids = [0u32; 1];
            let mut output_ids = [0u32; 1];
            let _ = unsafe { transform.GetStreamIDs(&mut input_ids, &mut output_ids) };
            let input_stream_id = input_ids[0];
            let output_stream_id = output_ids[0];

            let init_res = unsafe {
                configure_output_type(
                    &transform,
                    output_stream_id,
                    pack_size,
                    pack_fps,
                    bitrate,
                )
                .and_then(|()| {
                    let in_type: IMFMediaType =
                        MFCreateMediaType().context("MFCreateMediaType in")?;
                    in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                    in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
                    in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_size)?;
                    in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_fps)?;
                    in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVIDEO_INTERLACE_PROGRESSIVE)?;
                    transform
                        .SetInputType(input_stream_id, &in_type, 0)
                        .context("SetInputType NV12 failed")?;

                    transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
                    transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
                    Ok(())
                })
            };

            match init_res {
                Ok(()) => {
                    eprintln!("[mf] using encoder[{i}]: {name}");
                    selected = Some((transform, input_stream_id, output_stream_id));
                    break;
                }
                Err(e) => {
                    eprintln!("[mf] skip encoder[{i}] ({name}): {e}");
                    last_err = Some(e);
                }
            }
        }

        let Some((transform, input_stream_id, output_stream_id)) = selected else {
            return Err(
                last_err.unwrap_or_else(|| anyhow::anyhow!("All MF H.264 encoders failed")),
            );
        };

        Ok(Self {
            transform,
            input_stream_id,
            output_stream_id,
            frame_duration_100ns: 10_000_000i64 / (fps_clamped as i64),
            pts_100ns: 0,
        })
    }

    fn try_force_keyframe(&self) {
        unsafe {
            if let Ok(codec_api) = self.transform.cast::<ICodecAPI>() {
                let val: VARIANT = VARIANT::from(1u32);
                let _ = codec_api.SetValue(&CODECAPI_AV_ENC_VIDEO_FORCE_KEY_FRAME, &val);
            }
        }
    }
}

unsafe fn read_friendly_name(activate: &IMFActivate) -> String {
    let Ok(attrs) = activate.cast::<IMFAttributes>() else {
        return "unknown".to_string();
    };
    let mut buf = [0u16; 256];
    let mut len = 0u32;
    if attrs
        .GetString(&MFT_FRIENDLY_NAME_Attribute, &mut buf, Some(&mut len))
        .is_ok()
    {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        "unknown".to_string()
    }
}

fn align_up_16(v: u32) -> u32 {
    v.div_ceil(16) * 16
}

unsafe fn configure_output_type(
    transform: &IMFTransform,
    output_stream_id: u32,
    pack_size: u64,
    pack_fps: u64,
    bitrate_bps: u32,
) -> Result<()> {
    for idx in 0..32u32 {
        let Ok(base) = transform.GetOutputAvailableType(output_stream_id, idx) else {
            break;
        };

        if transform.SetOutputType(output_stream_id, &base, 0).is_ok() {
            return Ok(());
        }

        let t1: IMFMediaType = MFCreateMediaType()?;
        base.CopyAllItems(&t1)?;
        t1.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t1.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
        t1.SetUINT64(&MF_MT_FRAME_SIZE, pack_size)?;
        t1.SetUINT64(&MF_MT_FRAME_RATE, pack_fps)?;
        t1.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps)?;
        if transform.SetOutputType(output_stream_id, &t1, 0).is_ok() {
            return Ok(());
        }
    }

    let out_type: IMFMediaType = MFCreateMediaType().context("MFCreateMediaType out")?;
    out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
    out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_size)?;
    out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_fps)?;
    out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps)?;
    transform
        .SetOutputType(output_stream_id, &out_type, 0)
        .context("SetOutputType H.264 failed")?;
    Ok(())
}

impl FrameEncoder for MfH264HardwareEncoder {
    fn encode(&mut self, frame: &Nv12Frame, force_idr: bool) -> Result<Vec<u8>> {
        if force_idr {
            self.try_force_keyframe();
        }

        let sample = unsafe {
            let sample = MFCreateSample().context("MFCreateSample failed")?;
            let buf: IMFMediaBuffer = MFCreateMemoryBuffer(frame.data.len() as u32)
                .context("MFCreateMemoryBuffer failed")?;

            let mut dst_ptr: *mut u8 = std::ptr::null_mut();
            let mut max_len: u32 = 0;
            let mut cur_len: u32 = 0;
            buf.Lock(&mut dst_ptr, Some(&mut max_len), Some(&mut cur_len))?;
            if (max_len as usize) < frame.data.len() {
                let _ = buf.Unlock();
                bail!("MFMediaBuffer too small for NV12 frame");
            }
            std::ptr::copy_nonoverlapping(frame.data.as_ptr(), dst_ptr, frame.data.len());
            buf.SetCurrentLength(frame.data.len() as u32)?;
            buf.Unlock()?;

            sample.AddBuffer(&buf)?;
            sample.SetSampleTime(self.pts_100ns)?;
            sample.SetSampleDuration(self.frame_duration_100ns)?;
            self.pts_100ns += self.frame_duration_100ns;
            sample
        };

        unsafe {
            self.transform
                .ProcessInput(self.input_stream_id, &sample, 0)
                .context("ProcessInput failed")?;
        }

        let mut out_bytes = Vec::new();
        loop {
            let out_sample = unsafe {
                let s = MFCreateSample()?;
                if let Ok(out_info) = self.transform.GetOutputStreamInfo(self.output_stream_id) {
                    if out_info.cbSize > 0 {
                        let b = MFCreateMemoryBuffer(out_info.cbSize)?;
                        s.AddBuffer(&b)?;
                    }
                }
                s
            };

            let mut status: u32 = 0;
            let mut out_buffers = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: self.output_stream_id,
                pSample: ManuallyDrop::new(Some(out_sample)),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];

            let hr = unsafe {
                self.transform
                    .ProcessOutput(0, &mut out_buffers, &mut status)
            };

            if let Err(err) = hr {
                unsafe {
                    ManuallyDrop::drop(&mut out_buffers[0].pSample);
                    ManuallyDrop::drop(&mut out_buffers[0].pEvents);
                }
                if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT {
                    break;
                }
                return Err(err.into());
            }

            unsafe {
                let sample_opt = ManuallyDrop::take(&mut out_buffers[0].pSample);
                if let Some(s) = sample_opt {
                    if let Ok(buf) = s.ConvertToContiguousBuffer() {
                        let mut ptr: *mut u8 = std::ptr::null_mut();
                        let mut len: u32 = 0;
                        if buf.Lock(&mut ptr, None, Some(&mut len)).is_ok()
                            && !ptr.is_null()
                            && len > 0
                        {
                            let slice = std::slice::from_raw_parts(ptr, len as usize);
                            out_bytes.extend_from_slice(slice);
                            let _ = buf.Unlock();
                        }
                    }
                }
                ManuallyDrop::drop(&mut out_buffers[0].pEvents);
            }
        }

        Ok(out_bytes)
    }
}

impl Drop for MfH264HardwareEncoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }
}

struct I420Source {
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
    width: usize,
    height: usize,
}

impl YUVSource for I420Source {
    fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn strides(&self) -> (usize, usize, usize) {
        (self.width, self.width / 2, self.width / 2)
    }

    fn y(&self) -> &[u8] {
        &self.y
    }

    fn u(&self) -> &[u8] {
        &self.u
    }

    fn v(&self) -> &[u8] {
        &self.v
    }
}

pub struct OpenH264SoftwareEncoder {
    encoder: OpenH264Encoder,
    width: usize,
    height: usize,
}

impl OpenH264SoftwareEncoder {
    pub fn new(width: u32, height: u32, fps: u32, bitrate_bps: u32) -> Result<Self> {
        let w = align_up_16(width.max(16)) as usize;
        let h = align_up_16(height.max(16)) as usize;
        let api = OpenH264API::from_source();
        let cfg = SwEncoderConfig::new()
            .set_bitrate_bps(bitrate_bps.max(250_000))
            .max_frame_rate(fps.max(1) as f32);
        let encoder = OpenH264Encoder::with_api_config(api, cfg)
            .context("OpenH264 encoder initialization failed")?;
        Ok(Self {
            encoder,
            width: w,
            height: h,
        })
    }
}

impl FrameEncoder for OpenH264SoftwareEncoder {
    fn encode(&mut self, frame: &Nv12Frame, force_idr: bool) -> Result<Vec<u8>> {
        if force_idr {
            self.encoder.force_intra_frame();
        }

        let y_src = &frame.data;
        let y_stride = frame.y_stride.max(1);
        let src_h = (y_src.len() / y_stride).min(self.height);
        let uv_offset = y_stride * src_h;
        let uv_stride = frame.uv_stride.max(1);

        let dst_y_stride = self.width;
        let dst_uv_stride = self.width / 2;
        let y_plane_len = dst_y_stride * self.height;
        let uv_plane_len = dst_uv_stride * (self.height / 2);

        let mut y = vec![16u8; y_plane_len];
        let mut u = vec![128u8; uv_plane_len];
        let mut v = vec![128u8; uv_plane_len];

        for row in 0..src_h {
            let src_start = row * y_stride;
            let dst_start = row * dst_y_stride;
            let copy_w = self.width.min(y_stride);
            if src_start + copy_w <= y_src.len() {
                y[dst_start..dst_start + copy_w]
                    .copy_from_slice(&y_src[src_start..src_start + copy_w]);
            }
        }

        let uv_rows = (src_h / 2).min(self.height / 2);
        for row in 0..uv_rows {
            let src_start = uv_offset + row * uv_stride;
            let dst_start = row * dst_uv_stride;
            let cols = (self.width / 2).min(uv_stride / 2);
            for col in 0..cols {
                let idx = src_start + col * 2;
                if idx + 1 < y_src.len() {
                    u[dst_start + col] = y_src[idx];
                    v[dst_start + col] = y_src[idx + 1];
                }
            }
        }

        let src = I420Source {
            y,
            u,
            v,
            width: self.width,
            height: self.height,
        };
        let bitstream = self
            .encoder
            .encode(&src)
            .context("OpenH264 encode failed")?;
        Ok(bitstream.to_vec())
    }
}

pub fn create_encoder_with_fallback(
    width: u32,
    height: u32,
    fps: u32,
    bitrate_bps: u32,
) -> Result<(Box<dyn FrameEncoder>, &'static str)> {
    match MfH264HardwareEncoder::new(width, height, fps, bitrate_bps) {
        Ok(mf) => Ok((Box::new(mf), "mf-h264")),
        Err(err) => {
            eprintln!("[encoder] MF init failed ({err}), falling back to OpenH264");
            let sw = OpenH264SoftwareEncoder::new(width, height, fps, bitrate_bps)?;
            Ok((Box::new(sw), "openh264-sw"))
        }
    }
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

        let nv12 = bgra_to_nv12(&bgra, row_pitch, cfg.width, cfg.height, cfg.color_space);
        let expected_nv12 =
            nv12.y_stride * (cfg.height as usize) + nv12.uv_stride * ((cfg.height as usize) / 2);
        if nv12.data.len() < expected_nv12 {
            continue;
        }
        let encoded = encoder.encode(&nv12, is_idr)?;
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
