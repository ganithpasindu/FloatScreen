use std::mem::zeroed;
use windows::core::GUID;

pub const GP_MAX_DISPLAYS: usize = 5;
pub const GP_BUFFERS_PER_DISPLAY: usize = 2;
pub const GP_NAME_LEN: usize = 64;
pub const GP_BELL_NAME_LEN: usize = 128;
pub const GP_SHARED_TEX_NAME_LEN: usize = 128;

pub const IOCTL_GPDISPLAY_REGISTER_CLIENT: u32 = 0x0022_2000;
pub const IOCTL_GPDISPLAY_ADD: u32 = 0x0022_2004;
pub const IOCTL_GPDISPLAY_UPDATE: u32 = 0x0022_2008;
pub const IOCTL_GPDISPLAY_REMOVE: u32 = 0x0022_200C;
pub const IOCTL_GPDISPLAY_REMOVE_ALL: u32 = 0x0022_2010;
pub const IOCTL_GPDISPLAY_SET_POWER: u32 = 0x0022_2014;
pub const IOCTL_GPDISPLAY_LIST: u32 = 0x0022_2018;
pub const IOCTL_GPDISPLAY_REARM_DISPLAY: u32 = 0x0022_201C;

// {8D4B7A3E-5C2F-49A1-9E6B-12F4A8C73D01}
pub const GUID_DEVINTERFACE_GPDISPLAY: GUID = GUID::from_values(
    0x8d4b7a3e,
    0x5c2f,
    0x49a1,
    [0x9e, 0x6b, 0x12, 0xf4, 0xa8, 0xc7, 0x3d, 0x01],
);

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct GpRegisterClientRequest {
    pub struct_size: u32,
    pub client_pid: u32,
    pub bell_event_handles: [u64; GP_MAX_DISPLAYS],
    pub shared_texture_nt_handles: [[u64; GP_BUFFERS_PER_DISPLAY]; GP_MAX_DISPLAYS],
    pub bell_event_names: [[u16; GP_BELL_NAME_LEN]; GP_MAX_DISPLAYS],
    pub shared_texture_names:
        [[[u16; GP_SHARED_TEX_NAME_LEN]; GP_BUFFERS_PER_DISPLAY]; GP_MAX_DISPLAYS],
}

impl Default for GpRegisterClientRequest {
    fn default() -> Self {
        let mut s: Self = unsafe { zeroed() };
        s.struct_size = std::mem::size_of::<Self>() as u32;
        s
    }
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct GpAddDisplayRequest {
    pub struct_size: u32,
    pub client_pid: u32,
    pub name: [u16; GP_NAME_LEN],
    pub refresh_rate: u32,
    pub width: u32,
    pub height: u32,
    pub initial_power_on: u8,
    pub bell_event_handle: u64,
    pub shared_texture_nt_handles: [u64; GP_BUFFERS_PER_DISPLAY],
}

impl Default for GpAddDisplayRequest {
    fn default() -> Self {
        let mut s: Self = unsafe { zeroed() };
        s.struct_size = std::mem::size_of::<Self>() as u32;
        s
    }
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct GpUpdateDisplayRequest {
    pub struct_size: u32,
    pub name: [u16; GP_NAME_LEN],
    pub refresh_rate: u32,
    pub width: u32,
    pub height: u32,
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct GpRemoveDisplayRequest {
    pub struct_size: u32,
    pub name: [u16; GP_NAME_LEN],
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct GpSetPowerRequest {
    pub struct_size: u32,
    pub name: [u16; GP_NAME_LEN],
    pub power_on: u8,
    pub confirm_restore: u8,
    pub expected_generation: u64,
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct GpRearmDisplayRequest {
    pub struct_size: u32,
    pub name: [u16; GP_NAME_LEN],
    pub expected_generation: u64,
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct GpDisplayInfoItem {
    pub slot_index: u32,
    pub is_active: u8,
    pub is_powered_on: u8,
    pub requires_explicit_power_on: u8,
    pub client_authorized: u8,
    pub client_generation: u64,
    pub name: [u16; GP_NAME_LEN],
    pub width: u32,
    pub height: u32,
    pub refresh_rate: u32,
    pub active_buffer_index: u32,
    pub frame_counter: u32,
}

impl Default for GpDisplayInfoItem {
    fn default() -> Self {
        unsafe { zeroed() }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DisplayInfo {
    pub slot_index: u32,
    pub is_active: u8,
    pub is_powered_on: u8,
    pub requires_explicit_power_on: u8,
    pub client_authorized: u8,
    pub client_generation: u64,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_rate: u32,
    pub active_buffer_index: u32,
    pub frame_counter: u32,
}

impl DisplayInfo {
    pub fn is_authorized(&self) -> bool {
        self.client_authorized != 0
    }
}

#[repr(C, packed(1))]
#[derive(Clone, Copy)]
pub struct GpListDisplaysResponse {
    pub struct_size: u32,
    pub count: u32,
    pub items: [GpDisplayInfoItem; GP_MAX_DISPLAYS],
}

impl Default for GpListDisplaysResponse {
    fn default() -> Self {
        let mut s: Self = unsafe { zeroed() };
        s.struct_size = std::mem::size_of::<Self>() as u32;
        s
    }
}

impl GpListDisplaysResponse {
    pub fn read_item(&self, idx: usize) -> Option<GpDisplayInfoItem> {
        let count = (unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(self.count)) } as usize)
            .min(GP_MAX_DISPLAYS);
        if idx >= count {
            return None;
        }
        Some(unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(self.items[idx])) })
    }

    pub fn read_info(&self, idx: usize) -> Option<DisplayInfo> {
        let it = self.read_item(idx)?;
        let slot_index = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.slot_index)) };
        let is_active = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.is_active)) };
        let is_powered_on =
            unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.is_powered_on)) };
        let requires_explicit_power_on = unsafe {
            std::ptr::read_unaligned(std::ptr::addr_of!(it.requires_explicit_power_on))
        };
        let client_authorized =
            unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.client_authorized)) };
        let client_generation =
            unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.client_generation)) };
        let name_buf = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.name)) };
        let width = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.width)) };
        let height = unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.height)) };
        let refresh_rate =
            unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.refresh_rate)) };
        let active_buffer_index =
            unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.active_buffer_index)) };
        let frame_counter =
            unsafe { std::ptr::read_unaligned(std::ptr::addr_of!(it.frame_counter)) };

        Some(DisplayInfo {
            slot_index,
            is_active,
            is_powered_on,
            requires_explicit_power_on,
            client_authorized,
            client_generation,
            name: decode_name(&name_buf),
            width,
            height,
            refresh_rate,
            active_buffer_index,
            frame_counter,
        })
    }
}

pub fn encode_name(s: &str) -> [u16; GP_NAME_LEN] {
    let mut out = [0u16; GP_NAME_LEN];
    for (dst, ch) in out.iter_mut().take(GP_NAME_LEN - 1).zip(s.encode_utf16()) {
        *dst = ch;
    }
    out
}

pub fn encode_wide_128(s: &str) -> [u16; GP_SHARED_TEX_NAME_LEN] {
    let mut out = [0u16; GP_SHARED_TEX_NAME_LEN];
    for (dst, ch) in out
        .iter_mut()
        .take(GP_SHARED_TEX_NAME_LEN - 1)
        .zip(s.encode_utf16())
    {
        *dst = ch;
    }
    out
}

pub fn decode_name(buf: &[u16; GP_NAME_LEN]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(GP_NAME_LEN);
    String::from_utf16_lossy(&buf[..end])
}
