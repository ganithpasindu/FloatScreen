use crate::encoder::color::{ColorSpace, Nv12Frame};
use crate::encoder::{align_up_16, FrameEncoder};
use anyhow::{bail, Context, Result};
use std::any::Any;
use std::ffi::c_void;
use std::ptr;
use windows::core::{s, w, GUID};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

// ============================================================================
// NVENC SDK 11.0 Constants (matches GTX 650 / driver 456.71 raw=0xB0)
// ============================================================================
const NVENCAPI_MAJOR_VERSION: u32 = 11;
const NVENCAPI_MINOR_VERSION: u32 = 0;
const NVENCAPI_VERSION: u32 = NVENCAPI_MAJOR_VERSION | (NVENCAPI_MINOR_VERSION << 24);

const fn nvencapi_struct_version(ver: u32) -> u32 {
    NVENCAPI_VERSION | (ver << 16) | (0x7 << 28)
}

const NV_ENCODE_API_FUNCTION_LIST_VER: u32 = nvencapi_struct_version(2);
const NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER: u32 = nvencapi_struct_version(1);
const NV_ENC_DEVICE_TYPE_DIRECTX: u32 = 0;
const NV_ENC_DEVICE_TYPE_CUDA: u32 = 1;
const NV_ENC_ERR_SUCCESS: i32 = 0;

type NvEncStatus = i32;

#[repr(C)]
struct NvEncOpenEncodeSessionExParams {
    version: u32,
    device_type: u32,
    device: *mut c_void,
    reserved: *mut c_void,
    api_version: u32,
    reserved1: [u32; 253],
    reserved2: [*mut c_void; 64],
}

#[repr(C)]
struct NvEncFunctionListSdk11 {
    version: u32,
    reserved: u32,
    nv_enc_open_encode_session: Option<unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> NvEncStatus>,
    nv_enc_get_encode_guid_count: Option<unsafe extern "system" fn(*mut c_void, *mut u32) -> NvEncStatus>,
    nv_enc_get_encode_profile_guid_count: Option<unsafe extern "system" fn(*mut c_void, GUID, *mut u32) -> NvEncStatus>,
    nv_enc_get_encode_profile_guids: Option<unsafe extern "system" fn(*mut c_void, GUID, *mut GUID, u32, *mut u32) -> NvEncStatus>,
    nv_enc_get_encode_guids: Option<unsafe extern "system" fn(*mut c_void, *mut GUID, u32, *mut u32) -> NvEncStatus>,
    nv_enc_get_input_format_count: Option<unsafe extern "system" fn(*mut c_void, GUID, *mut u32) -> NvEncStatus>,
    nv_enc_get_input_formats: Option<unsafe extern "system" fn(*mut c_void, GUID, *mut u32, u32, *mut u32) -> NvEncStatus>,
    nv_enc_get_encode_caps: Option<unsafe extern "system" fn(*mut c_void, GUID, *mut c_void, *mut i32) -> NvEncStatus>,
    nv_enc_get_encode_preset_count: Option<unsafe extern "system" fn(*mut c_void, GUID, *mut u32) -> NvEncStatus>,
    nv_enc_get_encode_preset_guids: Option<unsafe extern "system" fn(*mut c_void, GUID, *mut GUID, u32, *mut u32) -> NvEncStatus>,
    nv_enc_get_encode_preset_config: Option<unsafe extern "system" fn(*mut c_void, GUID, GUID, *mut c_void) -> NvEncStatus>,
    nv_enc_initialize_encoder: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_create_input_buffer: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_destroy_input_buffer: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_create_bitstream_buffer: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_destroy_bitstream_buffer: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_encode_picture: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_lock_bitstream: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_unlock_bitstream: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_lock_input_buffer: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_unlock_input_buffer: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_get_encode_stats: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_get_sequence_params: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_register_async_event: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_unregister_async_event: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_map_input_resource: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_unmap_input_resource: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_destroy_encoder: Option<unsafe extern "system" fn(*mut c_void) -> NvEncStatus>,
    nv_enc_invalidate_ref_frames: Option<unsafe extern "system" fn(*mut c_void, u64) -> NvEncStatus>,
    nv_enc_open_encode_session_ex: Option<unsafe extern "system" fn(*mut NvEncOpenEncodeSessionExParams, *mut *mut c_void) -> NvEncStatus>,
    nv_enc_register_resource: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_unregister_resource: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_reconfigure_encoder: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    reserved1: *mut c_void,
    nv_enc_create_mv_buffer: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_destroy_mv_buffer: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_run_motion_estimation_only: Option<unsafe extern "system" fn(*mut c_void, *mut c_void) -> NvEncStatus>,
    nv_enc_get_last_error_string: Option<unsafe extern "system" fn(*mut c_void) -> *const i8>,
    reserved2: [*mut c_void; 281],
}

type NvEncodeApiCreateInstanceFn = unsafe extern "system" fn(*mut NvEncFunctionListSdk11) -> NvEncStatus;
type NvEncodeApiGetMaxSupportedVersionFn = unsafe extern "system" fn(*mut u32) -> NvEncStatus;
type CuInitFn = unsafe extern "system" fn(u32) -> i32;
type CuDeviceGetFn = unsafe extern "system" fn(*mut i32, i32) -> i32;
type CuDevicePrimaryCtxRetainFn = unsafe extern "system" fn(*mut *mut c_void, i32) -> i32;
type CuCtxSetCurrentFn = unsafe extern "system" fn(*mut c_void) -> i32;
type CuDevicePrimaryCtxReleaseFn = unsafe extern "system" fn(i32) -> i32;

pub struct NvencDllEncoder {
    module: HMODULE,
}

unsafe impl Send for NvencDllEncoder {}

impl NvencDllEncoder {
    pub fn new(
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u32,
        color_space: ColorSpace,
    ) -> Result<Self> {
        let width = align_up_16(width.max(16));
        let height = align_up_16(height.max(16));
        let fps = fps.max(1);
        let bitrate_bps = if bitrate_bps == 0 { 2_500_000 } else { bitrate_bps };

        let probe_enabled = std::env::var("FLOATSCREEN_NVENC_PROBE")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);

        let module = unsafe { LoadLibraryW(w!("nvEncodeAPI64.dll")) }
            .context("nvEncodeAPI64.dll load failed")?;

        let max_ver_raw = Self::read_max_version(module);
        if probe_enabled {
            let major = max_ver_raw >> 4;
            let minor = max_ver_raw & 0xF;
            eprintln!(
                "[nvenc-compat] raw=0x{max_ver_raw:X} (SDK {major}.{minor}), {width}x{height} @ {fps}fps {bitrate_bps}bps {color_space:?}"
            );
        }

        if !probe_enabled && max_ver_raw <= 0xB0 {
            if let Some(status) = Self::check_cuda_primary_ctx_quick(probe_enabled) {
                if status != 0 {
                    unsafe { let _ = FreeLibrary(module); }
                    bail!(
                        "NVENC DLL skipped on legacy GPU (SDK 11.0, CUDA status={status}); using fallback"
                    );
                }
            }
        }

        let create_instance: NvEncodeApiCreateInstanceFn = unsafe {
            let proc = GetProcAddress(module, s!("NvEncodeAPICreateInstance"))
                .ok_or_else(|| anyhow::anyhow!("NvEncodeAPICreateInstance missing"))?;
            std::mem::transmute(proc)
        };

        let mut fn_list = unsafe { std::mem::zeroed::<NvEncFunctionListSdk11>() };
        fn_list.version = NV_ENCODE_API_FUNCTION_LIST_VER;

        let create_status = unsafe { create_instance(&mut fn_list) };
        if create_status != NV_ENC_ERR_SUCCESS {
            unsafe { let _ = FreeLibrary(module); }
            bail!("NvEncodeAPICreateInstance failed status={create_status}");
        }

        if probe_enabled {
            if let Some(open_ex) = fn_list.nv_enc_open_encode_session_ex {
                let mut params = unsafe { std::mem::zeroed::<NvEncOpenEncodeSessionExParams>() };
                params.version = NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER;
                params.device_type = NV_ENC_DEVICE_TYPE_DIRECTX;
                params.device = ptr::null_mut();
                params.api_version = NVENCAPI_VERSION;

                let mut handle: *mut c_void = ptr::null_mut();
                let dx_status = unsafe { open_ex(&mut params, &mut handle) };
                eprintln!("[nvenc-compat] probe open_ex(DX-null)={dx_status} handle={handle:?}");
                if !handle.is_null() {
                    unsafe {
                        if let Some(destroy) = fn_list.nv_enc_destroy_encoder {
                            let _ = destroy(handle);
                        }
                    }
                }
            }
            unsafe { let _ = FreeLibrary(module); }
            bail!("NVENC probe mode finished (no encode session started)");
        }

        let _ = NV_ENC_DEVICE_TYPE_CUDA;
        unsafe { let _ = FreeLibrary(module); }
        bail!("NVENC DLL requires a valid device handle (CUDA ctx=2 / DX-null=6 on GTX 650)")
    }

    fn read_max_version(module: HMODULE) -> u32 {
        unsafe {
            if let Some(proc) = GetProcAddress(module, s!("NvEncodeAPIGetMaxSupportedVersion")) {
                let get_ver: NvEncodeApiGetMaxSupportedVersionFn = std::mem::transmute(proc);
                let mut max_ver = 0u32;
                if get_ver(&mut max_ver) == NV_ENC_ERR_SUCCESS {
                    return max_ver;
                }
            }
        }
        0
    }

    fn check_cuda_primary_ctx_quick(log_it: bool) -> Option<i32> {
        unsafe {
            let cmod = LoadLibraryW(w!("nvcuda.dll")).ok()?;
            let res = (|| -> Option<i32> {
                let init_p = GetProcAddress(cmod, s!("cuInit"))?;
                let dev_p = GetProcAddress(cmod, s!("cuDeviceGet"))?;
                let ret_p = GetProcAddress(cmod, s!("cuDevicePrimaryCtxRetain"))?;
                let set_p = GetProcAddress(cmod, s!("cuCtxSetCurrent"))?;
                let rel_p = GetProcAddress(cmod, s!("cuDevicePrimaryCtxRelease"))?;

                let cu_init: CuInitFn = std::mem::transmute(init_p);
                let cu_dev_get: CuDeviceGetFn = std::mem::transmute(dev_p);
                let retain: CuDevicePrimaryCtxRetainFn = std::mem::transmute(ret_p);
                let set_ctx: CuCtxSetCurrentFn = std::mem::transmute(set_p);
                let release: CuDevicePrimaryCtxReleaseFn = std::mem::transmute(rel_p);

                let init_st = cu_init(0);
                if init_st != 0 {
                    return Some(init_st);
                }
                let mut dev = 0i32;
                let dev_st = cu_dev_get(&mut dev, 0);
                if dev_st != 0 {
                    return Some(dev_st);
                }

                let mut pctx: *mut c_void = ptr::null_mut();
                let ret_st = retain(&mut pctx, dev);
                if ret_st != 0 || pctx.is_null() {
                    if log_it {
                        eprintln!("[nvenc-compat] pctx retain={ret_st}");
                    }
                    return Some(ret_st);
                }
                let _ = set_ctx(pctx);
                let _ = release(dev);
                Some(0)
            })();
            let _ = FreeLibrary(cmod);
            res
        }
    }
}

impl FrameEncoder for NvencDllEncoder {
    fn encode(&mut self, _frame: &Nv12Frame, _force_idr: bool) -> Result<Vec<u8>> {
        bail!("NvencDllEncoder encode path inactive; use OpenH264 fallback")
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Drop for NvencDllEncoder {
    fn drop(&mut self) {
        unsafe {
            if !self.module.is_invalid() {
                let _ = FreeLibrary(self.module);
            }
        }
    }
}
