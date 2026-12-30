use crate::encoder::color::{ColorSpace, Nv12Frame};
use crate::encoder::nvenc_dll_encoder::NvencDllEncoder;
use crate::encoder::{align_up_16, FrameEncoder};
use anyhow::{bail, Context, Result};
use std::any::Any;
use std::mem::ManuallyDrop;
use windows::core::{GUID, HRESULT, VARIANT};
use windows::Win32::Media::MediaFoundation::{
    ICodecAPI, IMFActivate, IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFTransform,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFTEnumEx,
    MFVideoFormat_H264, MFVideoFormat_NV12, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_ASYNCMFT,
    MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT,
    MFT_FRIENDLY_NAME_Attribute, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFT_REGISTER_TYPE_INFO,
};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

pub const MF_E_TRANSFORM_NEED_MORE_INPUT: HRESULT = HRESULT(0xC00D6D72_u32 as i32);

pub const CODECAPI_AV_ENC_VIDEO_FORCE_KEY_FRAME: GUID = GUID::from_values(
    0x398c1b98,
    0x4688,
    0x405f,
    [0x98, 0x26, 0x72, 0xe2, 0x59, 0xda, 0x33, 0x4f],
);
pub const CODECAPI_AV_LOW_LATENCY_MODE: GUID = GUID::from_values(
    0x9c27891a,
    0xed7a,
    0x40ba,
    [0x93, 0x5b, 0x22, 0x23, 0xd1, 0x5b, 0x8c, 0x16],
);
pub const MF_TRANSFORM_ASYNC: GUID = GUID::from_values(
    0xf81a699a,
    0x649a,
    0x497d,
    [0x8c, 0x73, 0x29, 0xf8, 0xdc, 0x6a, 0xf9, 0x37],
);
pub const MF_TRANSFORM_ASYNC_UNLOCK: GUID = GUID::from_values(
    0xe5666d32,
    0x5518,
    0x46d6,
    [0xcd, 0x7f, 0x24, 0x2f, 0x57, 0xbf, 0x90, 0xbe],
);
pub const MF_MT_MAJOR_TYPE: GUID = GUID::from_values(
    0x48eba18e,
    0xf8c9,
    0x4687,
    [0x98, 0x40, 0x46, 0x97, 0x7a, 0x1d, 0x9b, 0xbc],
);
pub const MF_MT_SUBTYPE: GUID = GUID::from_values(
    0xf7e34c9a,
    0x42e8,
    0x4714,
    [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5],
);
pub const MF_MT_FRAME_SIZE: GUID = GUID::from_values(
    0x1652c33d,
    0xd6b2,
    0x4012,
    [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d],
);
pub const MF_MT_FRAME_RATE: GUID = GUID::from_values(
    0xc459a2e8,
    0x3d2c,
    0x4e44,
    [0xb1, 0x32, 0xee, 0xe5, 0x18, 0x27, 0x94, 0x3a],
);
pub const MF_MT_AVG_BITRATE: GUID = GUID::from_values(
    0x20332624,
    0xfb0d,
    0x4d9e,
    [0xbd, 0x0d, 0xcb, 0x67, 0x86, 0xc3, 0x92, 0x37],
);
pub const MF_MT_MPEG2_PROFILE: GUID = GUID::from_values(
    0xd3268221,
    0x5323,
    0x4012,
    [0xa4, 0x3b, 0x07, 0x20, 0x80, 0x3a, 0x97, 0x6b],
);
pub const MF_MT_INTERLACE_MODE: GUID = GUID::from_values(
    0xe2724bb8,
    0xe676,
    0x4806,
    [0xb4, 0xb2, 0xa8, 0xd6, 0xef, 0xb4, 0x4c, 0xdd],
);
pub const MF_MT_VIDEO_NOMINAL_RANGE: GUID = GUID::from_values(
    0xc21b8ee8,
    0xb956,
    0x4071,
    [0x80, 0x78, 0x35, 0xa3, 0x4b, 0x58, 0x9e, 0x4d],
);
pub const MF_MT_TRANSFER_FUNCTION: GUID = GUID::from_values(
    0x6efd5079,
    0x92e3,
    0x46e6,
    [0xa9, 0x94, 0x4f, 0x61, 0xc4, 0x6b, 0x71, 0x35],
);
pub const MF_MT_VIDEO_PRIMARIES: GUID = GUID::from_values(
    0xdba33721,
    0xc96f,
    0x4f83,
    [0x98, 0x5c, 0xbe, 0xa3, 0x1f, 0x05, 0x12, 0xd7],
);

pub const MFVIDEO_INTERLACE_PROGRESSIVE: u32 = 2;
pub const MF_NOMINAL_RANGE_0_255: u32 = 1;
pub const MF_NOMINAL_RANGE_16_235: u32 = 2;
pub const MF_TRANSFER_FUNC_601: u32 = 2;
pub const MF_TRANSFER_FUNC_709: u32 = 3;
pub const MF_PRIMARIES_BT601_525: u32 = 6;
pub const MF_PRIMARIES_BT709: u32 = 5;
pub const E_AV_ENC_H264_VPROFILE_BASE: u32 = 66;

struct ActivateArrayGuard {
    ptr: *mut Option<IMFActivate>,
    count: u32,
}

impl ActivateArrayGuard {
    fn as_slice(&self) -> &[Option<IMFActivate>] {
        if self.ptr.is_null() || self.count == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.ptr, self.count as usize) }
        }
    }
}

impl Drop for ActivateArrayGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let slice = std::slice::from_raw_parts_mut(self.ptr, self.count as usize);
                for item in slice.iter_mut() {
                    let _ = item.take();
                }
                CoTaskMemFree(Some(self.ptr as *const _));
            }
        }
    }
}

enum GpuEncoderImpl {
    Mf(MfEncoderCore),
    NvencDll(NvencDllEncoder),
}

pub struct GpuHardwareEncoder {
    inner: GpuEncoderImpl,
}

impl GpuHardwareEncoder {
    pub fn new(
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u32,
        color_space: ColorSpace,
    ) -> Result<Self> {
        match MfEncoderCore::new_filtered(width, height, fps, bitrate_bps, color_space, |name| {
            let lower = name.to_lowercase();
            let is_intel =
                lower.contains("intel") || lower.contains("quicksync") || lower.contains("qsv");
            let is_gpu = lower.contains("nvidia")
                || lower.contains("nvenc")
                || lower.contains("amd")
                || lower.contains("amf")
                || lower.contains("radeon");
            is_gpu && !is_intel
        }) {
            Ok(mf) => Ok(Self {
                inner: GpuEncoderImpl::Mf(mf),
            }),
            Err(mf_err) => {
                eprintln!("[gpu] MF skipped ({mf_err}), trying nvEncodeAPI64.dll...");
                match NvencDllEncoder::new(width, height, fps, bitrate_bps, color_space) {
                    Ok(dll) => Ok(Self {
                        inner: GpuEncoderImpl::NvencDll(dll),
                    }),
                    Err(dll_err) => Err(anyhow::anyhow!(
                        "GPU MF failed: {mf_err}; NVENC DLL failed: {dll_err}"
                    )),
                }
            }
        }
    }
}

impl FrameEncoder for GpuHardwareEncoder {
    fn encode(&mut self, frame: &Nv12Frame, force_idr: bool) -> Result<Vec<u8>> {
        match &mut self.inner {
            GpuEncoderImpl::Mf(mf) => mf.encode(frame, force_idr),
            GpuEncoderImpl::NvencDll(dll) => dll.encode(frame, force_idr),
        }
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub struct MfEncoderCore {
    transform: IMFTransform,
    input_stream_id: u32,
    output_stream_id: u32,
    aligned_w: usize,
    aligned_h: usize,
    frame_duration_100ns: i64,
    pts_100ns: i64,
    color_space: ColorSpace,
    last_force_idr: bool,
}

unsafe impl Send for MfEncoderCore {}

impl MfEncoderCore {
    pub fn new_filtered<F>(
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u32,
        color_space: ColorSpace,
        filter: F,
    ) -> Result<Self>
    where
        F: Fn(&str) -> bool,
    {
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
            .context("MFTEnumEx hardware encoder failed")?;
        }

        let guard = ActivateArrayGuard {
            ptr: activates,
            count,
        };

        if count == 0 || activates.is_null() {
            bail!("No hardware H.264 Media Foundation encoder found");
        }

        let aligned_w = align_up_16(width.max(16));
        let aligned_h = align_up_16(height.max(16));
        let pack_size = ((aligned_w as u64) << 32) | (aligned_h as u64);
        let fps_clamped = fps.max(1);
        let pack_fps = ((fps_clamped as u64) << 32) | 1u64;

        let bitrate = if bitrate_bps == 0 {
            2_500_000
        } else {
            bitrate_bps
        };

        let mut last_err: Option<anyhow::Error> = None;
        let mut selected: Option<(IMFTransform, u32, u32)> = None;

        for (i, act_opt) in guard.as_slice().iter().enumerate() {
            let Some(activate) = act_opt.as_ref() else {
                continue;
            };

            let name = unsafe { read_friendly_name(activate) };
            if !filter(&name) {
                continue;
            }

            let transform: IMFTransform = match unsafe { activate.ActivateObject::<IMFTransform>() } {
                Ok(t) => t,
                Err(e) => {
                    let err = anyhow::anyhow!("MFT[{i}] ({name}) ActivateObject failed: {e:?}");
                    eprintln!("[mf] {err}");
                    last_err = Some(err);
                    continue;
                }
            };

            unsafe {
                if let Ok(attrs) = transform.GetAttributes() {
                    if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                        let _ = attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1);
                    }
                }
                if let Ok(codec_api) = windows::core::Interface::cast::<ICodecAPI>(&transform) {
                    let _ = codec_api.SetValue(&CODECAPI_AV_LOW_LATENCY_MODE, &VARIANT::from(true));
                }
            }

            let (input_stream_id, output_stream_id) = unsafe { resolve_stream_ids(&transform) };

            let init_res = unsafe {
                configure_output_type(
                    &transform,
                    output_stream_id,
                    pack_size,
                    pack_fps,
                    bitrate,
                    color_space,
                )
                .and_then(|()| {
                    set_input_type_with_fallback(
                        &transform,
                        input_stream_id,
                        pack_size,
                        pack_fps,
                        color_space,
                    )?;
                    transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
                    transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
                    Ok(())
                })
            };

            match init_res {
                Ok(()) => {
                    eprintln!("[mf] using encoder[{i}]: {name} ({color_space:?})");
                    selected = Some((transform, input_stream_id, output_stream_id));
                    break;
                }
                Err(e) => {
                    let _ = unsafe { activate.ShutdownObject() };
                    eprintln!("[mf] skip encoder[{i}] ({name}): {e:?}");
                    last_err = Some(e);
                }
            }
        }

        let Some((transform, input_stream_id, output_stream_id)) = selected else {
            return Err(
                last_err.unwrap_or_else(|| anyhow::anyhow!("No matching hardware MFT encoder")),
            );
        };

        Ok(Self {
            transform,
            input_stream_id,
            output_stream_id,
            aligned_w: aligned_w as usize,
            aligned_h: aligned_h as usize,
            frame_duration_100ns: 10_000_000i64 / (fps_clamped as i64),
            pts_100ns: 0,
            color_space,
            last_force_idr: false,
        })
    }

    pub fn try_force_keyframe(&self) {
        unsafe {
            if let Ok(codec_api) = windows::core::Interface::cast::<ICodecAPI>(&self.transform) {
                let val: VARIANT = VARIANT::from(1u32);
                let _ = codec_api.SetValue(&CODECAPI_AV_ENC_VIDEO_FORCE_KEY_FRAME, &val);
            }
        }
    }

    fn pack_nv12_aligned(&self, frame: &Nv12Frame) -> Vec<u8> {
        let dst_y_stride = self.aligned_w;
        let dst_uv_stride = self.aligned_w;
        let dst_y_h = self.aligned_h;
        let dst_uv_h = self.aligned_h / 2;
        let y_pad = if self.color_space.is_full_range() {
            0
        } else {
            16
        };
        let mut out = vec![128u8; dst_y_stride * dst_y_h + dst_uv_stride * dst_uv_h];
        out[..dst_y_stride * dst_y_h].fill(y_pad);

        let src_y_h = (frame.height as usize).min(dst_y_h);
        let src_y_stride = frame.y_stride.max(1);
        let copy_y_w = (frame.width as usize).min(dst_y_stride);
        for row in 0..src_y_h {
            let s = row * src_y_stride;
            let d = row * dst_y_stride;
            if s + copy_y_w <= frame.data.len() {
                out[d..d + copy_y_w].copy_from_slice(&frame.data[s..s + copy_y_w]);
            }
        }

        let src_uv_offset = src_y_stride * (frame.height as usize);
        let src_uv_stride = frame.uv_stride.max(1);
        let src_uv_h = ((frame.height as usize) / 2).min(dst_uv_h);
        let copy_uv_w = ((frame.width as usize) / 2 * 2).min(dst_uv_stride);
        let dst_uv_offset = dst_y_stride * dst_y_h;
        for row in 0..src_uv_h {
            let s = src_uv_offset + row * src_uv_stride;
            let d = dst_uv_offset + row * dst_uv_stride;
            if s + copy_uv_w <= frame.data.len() {
                out[d..d + copy_uv_w].copy_from_slice(&frame.data[s..s + copy_uv_w]);
            }
        }
        out
    }

    pub fn encode(&mut self, frame: &Nv12Frame, force_idr: bool) -> Result<Vec<u8>> {
        if force_idr && !self.last_force_idr {
            self.try_force_keyframe();
        }
        self.last_force_idr = force_idr;

        let packed = self.pack_nv12_aligned(frame);

        let sample = unsafe {
            let sample = MFCreateSample().context("MFCreateSample failed")?;
            let buf: IMFMediaBuffer = MFCreateMemoryBuffer(packed.len() as u32)
                .context("MFCreateMemoryBuffer failed")?;

            let mut dst_ptr: *mut u8 = std::ptr::null_mut();
            let mut max_len: u32 = 0;
            let mut cur_len: u32 = 0;
            buf.Lock(&mut dst_ptr, Some(&mut max_len), Some(&mut cur_len))?;
            if (max_len as usize) < packed.len() {
                let _ = buf.Unlock();
                bail!("MFMediaBuffer too small for NV12 frame");
            }
            std::ptr::copy_nonoverlapping(packed.as_ptr(), dst_ptr, packed.len());
            buf.SetCurrentLength(packed.len() as u32)?;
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

impl Drop for MfEncoderCore {
    fn drop(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }
}

unsafe fn resolve_stream_ids(transform: &IMFTransform) -> (u32, u32) {
    let mut in_count = 0u32;
    let mut out_count = 0u32;
    if transform
        .GetStreamCount(&mut in_count, &mut out_count)
        .is_ok()
    {
        let mut in_ids = vec![0u32; in_count.max(1) as usize];
        let mut out_ids = vec![0u32; out_count.max(1) as usize];
        if transform.GetStreamIDs(&mut in_ids, &mut out_ids).is_ok() {
            return (in_ids[0], out_ids[0]);
        }
    }
    (0, 0)
}

unsafe fn apply_color_attrs(media_type: &IMFMediaType, color_space: ColorSpace) {
    let range = if color_space.is_full_range() {
        MF_NOMINAL_RANGE_0_255
    } else {
        MF_NOMINAL_RANGE_16_235
    };
    let (transfer, primaries) = if color_space.is_bt709() {
        (MF_TRANSFER_FUNC_709, MF_PRIMARIES_BT709)
    } else {
        (MF_TRANSFER_FUNC_601, MF_PRIMARIES_BT601_525)
    };
    let _ = media_type.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, range);
    let _ = media_type.SetUINT32(&MF_MT_TRANSFER_FUNCTION, transfer);
    let _ = media_type.SetUINT32(&MF_MT_VIDEO_PRIMARIES, primaries);
}

unsafe fn read_friendly_name(activate: &IMFActivate) -> String {
    let Ok(attrs) = windows::core::Interface::cast::<IMFAttributes>(activate) else {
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

unsafe fn apply_h264_minimal_attrs(
    media_type: &IMFMediaType,
    pack_size: u64,
    pack_fps: u64,
    bitrate_bps: u32,
) -> Result<()> {
    media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    media_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
    media_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_size)?;
    media_type.SetUINT64(&MF_MT_FRAME_RATE, pack_fps)?;
    media_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps)?;
    Ok(())
}

unsafe fn apply_h264_base_attrs(
    media_type: &IMFMediaType,
    pack_size: u64,
    pack_fps: u64,
    bitrate_bps: u32,
    color_space: ColorSpace,
) -> Result<()> {
    apply_h264_minimal_attrs(media_type, pack_size, pack_fps, bitrate_bps)?;
    media_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVIDEO_INTERLACE_PROGRESSIVE)?;
    apply_color_attrs(media_type, color_space);
    Ok(())
}

unsafe fn configure_output_type(
    transform: &IMFTransform,
    output_stream_id: u32,
    pack_size: u64,
    pack_fps: u64,
    bitrate_bps: u32,
    color_space: ColorSpace,
) -> Result<()> {
    for idx in 0..32u32 {
        let Ok(base) = transform.GetOutputAvailableType(output_stream_id, idx) else {
            break;
        };
        let t0: IMFMediaType = MFCreateMediaType()?;
        base.CopyAllItems(&t0)?;
        apply_h264_minimal_attrs(&t0, pack_size, pack_fps, bitrate_bps)?;
        if transform.SetOutputType(output_stream_id, &t0, 0).is_ok() {
            return Ok(());
        }
    }

    for idx in 0..32u32 {
        let Ok(base) = transform.GetOutputAvailableType(output_stream_id, idx) else {
            break;
        };
        let t1: IMFMediaType = MFCreateMediaType()?;
        base.CopyAllItems(&t1)?;
        apply_h264_base_attrs(&t1, pack_size, pack_fps, bitrate_bps, color_space)?;
        if transform.SetOutputType(output_stream_id, &t1, 0).is_ok() {
            return Ok(());
        }
    }

    for idx in 0..32u32 {
        let Ok(base) = transform.GetOutputAvailableType(output_stream_id, idx) else {
            break;
        };
        let t2: IMFMediaType = MFCreateMediaType()?;
        base.CopyAllItems(&t2)?;
        apply_h264_base_attrs(&t2, pack_size, pack_fps, bitrate_bps, color_space)?;
        let _ = t2.SetUINT32(&MF_MT_MPEG2_PROFILE, E_AV_ENC_H264_VPROFILE_BASE);
        if transform.SetOutputType(output_stream_id, &t2, 0).is_ok() {
            return Ok(());
        }
    }

    let out_min: IMFMediaType = MFCreateMediaType().context("MFCreateMediaType out_min")?;
    apply_h264_minimal_attrs(&out_min, pack_size, pack_fps, bitrate_bps)?;
    let _ = out_min.SetUINT32(&MF_MT_MPEG2_PROFILE, E_AV_ENC_H264_VPROFILE_BASE);
    if transform.SetOutputType(output_stream_id, &out_min, 0).is_ok() {
        return Ok(());
    }

    let out_type: IMFMediaType = MFCreateMediaType().context("MFCreateMediaType out")?;
    apply_h264_base_attrs(&out_type, pack_size, pack_fps, bitrate_bps, color_space)?;
    let _ = out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, E_AV_ENC_H264_VPROFILE_BASE);
    transform
        .SetOutputType(output_stream_id, &out_type, 0)
        .context("SetOutputType H.264 failed")?;
    Ok(())
}

unsafe fn set_input_type_with_fallback(
    transform: &IMFTransform,
    input_stream_id: u32,
    pack_size: u64,
    pack_fps: u64,
    color_space: ColorSpace,
) -> Result<()> {
    let in_type: IMFMediaType = MFCreateMediaType().context("MFCreateMediaType in")?;
    in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
    in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_size)?;
    in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_fps)?;
    in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVIDEO_INTERLACE_PROGRESSIVE)?;
    apply_color_attrs(&in_type, color_space);
    if transform.SetInputType(input_stream_id, &in_type, 0).is_ok() {
        return Ok(());
    }

    let in_min: IMFMediaType = MFCreateMediaType().context("MFCreateMediaType in_min")?;
    in_min.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    in_min.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
    in_min.SetUINT64(&MF_MT_FRAME_SIZE, pack_size)?;
    in_min.SetUINT64(&MF_MT_FRAME_RATE, pack_fps)?;
    transform
        .SetInputType(input_stream_id, &in_min, 0)
        .context("SetInputType NV12 failed")?;
    Ok(())
}
