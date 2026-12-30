use crate::control::ioctl::{
    encode_name, GpAddDisplayRequest, GpListDisplaysResponse, GpRearmDisplayRequest,
    GpRegisterClientRequest, GpRemoveDisplayRequest, GpSetPowerRequest, GpUpdateDisplayRequest,
    GUID_DEVINTERFACE_GPDISPLAY, IOCTL_GPDISPLAY_ADD, IOCTL_GPDISPLAY_LIST,
    IOCTL_GPDISPLAY_REARM_DISPLAY, IOCTL_GPDISPLAY_REGISTER_CLIENT, IOCTL_GPDISPLAY_REMOVE,
    IOCTL_GPDISPLAY_REMOVE_ALL, IOCTL_GPDISPLAY_SET_POWER, IOCTL_GPDISPLAY_UPDATE,
};
use anyhow::{Context, Result};
use std::ffi::c_void;
use std::mem::size_of;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;

pub struct GpDriver {
    handle: HANDLE,
}

unsafe impl Send for GpDriver {}
unsafe impl Sync for GpDriver {}

impl GpDriver {
    pub fn open() -> Result<Self> {
        let path = find_device_interface_path()?;
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe {
            CreateFileW(
                PWSTR(wide.as_ptr() as *mut u16),
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .context("CreateFileW on GPDisplay interface failed")?;

        if handle == INVALID_HANDLE_VALUE {
            anyhow::bail!("Invalid GPDisplay device handle");
        }
        Ok(Self { handle })
    }

    fn ioctl_in<T>(&self, code: u32, req: &T) -> Result<()> {
        let mut bytes_returned = 0u32;
        unsafe {
            DeviceIoControl(
                self.handle,
                code,
                Some(req as *const T as *const c_void),
                size_of::<T>() as u32,
                None,
                0,
                Some(&mut bytes_returned),
                None,
            )
        }
        .context("DeviceIoControl input failed")
    }

    fn ioctl_empty(&self, code: u32) -> Result<()> {
        let mut bytes_returned = 0u32;
        unsafe {
            DeviceIoControl(
                self.handle,
                code,
                None,
                0,
                None,
                0,
                Some(&mut bytes_returned),
                None,
            )
        }
        .context("DeviceIoControl empty failed")
    }

    pub fn register_client(&self, req: &GpRegisterClientRequest) -> Result<()> {
        self.ioctl_in(IOCTL_GPDISPLAY_REGISTER_CLIENT, req)
    }

    pub fn add_display(&self, req: &GpAddDisplayRequest) -> Result<()> {
        self.ioctl_in(IOCTL_GPDISPLAY_ADD, req)
    }

    pub fn update_display(
        &self,
        name: &str,
        width: u32,
        height: u32,
        refresh_rate: u32,
    ) -> Result<()> {
        let req = GpUpdateDisplayRequest {
            struct_size: size_of::<GpUpdateDisplayRequest>() as u32,
            name: encode_name(name),
            refresh_rate,
            width,
            height,
        };
        self.ioctl_in(IOCTL_GPDISPLAY_UPDATE, &req)
    }

    pub fn remove_display(&self, name: &str) -> Result<()> {
        let req = GpRemoveDisplayRequest {
            struct_size: size_of::<GpRemoveDisplayRequest>() as u32,
            name: encode_name(name),
        };
        self.ioctl_in(IOCTL_GPDISPLAY_REMOVE, &req)
    }

    pub fn remove_all(&self) -> Result<()> {
        self.ioctl_empty(IOCTL_GPDISPLAY_REMOVE_ALL)
    }

    pub fn set_power(
        &self,
        name: &str,
        power_on: bool,
        confirm_restore: bool,
        expected_generation: u64,
    ) -> Result<()> {
        let req = GpSetPowerRequest {
            struct_size: size_of::<GpSetPowerRequest>() as u32,
            name: encode_name(name),
            power_on: u8::from(power_on),
            confirm_restore: u8::from(confirm_restore),
            expected_generation,
        };
        self.ioctl_in(IOCTL_GPDISPLAY_SET_POWER, &req)
    }

    pub fn rearm_display(&self, name: &str, expected_generation: u64) -> Result<()> {
        let req = GpRearmDisplayRequest {
            struct_size: size_of::<GpRearmDisplayRequest>() as u32,
            name: encode_name(name),
            expected_generation,
        };
        self.ioctl_in(IOCTL_GPDISPLAY_REARM_DISPLAY, &req)
    }

    pub fn list_displays(&self) -> Result<GpListDisplaysResponse> {
        let mut resp = GpListDisplaysResponse::default();
        let mut bytes_returned = 0u32;
        unsafe {
            DeviceIoControl(
                self.handle,
                IOCTL_GPDISPLAY_LIST,
                None,
                0,
                Some(&mut resp as *mut _ as *mut c_void),
                size_of::<GpListDisplaysResponse>() as u32,
                Some(&mut bytes_returned),
                None,
            )
        }
        .context("DeviceIoControl LIST failed")?;
        Ok(resp)
    }
}

impl Drop for GpDriver {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

fn find_device_interface_path() -> Result<String> {
    #[repr(C)]
    struct SP_DEVICE_INTERFACE_DATA {
        cb_size: u32,
        interface_class_guid: windows::core::GUID,
        flags: u32,
        reserved: usize,
    }

    const DIGCF_PRESENT: u32 = 0x0000_0002;
    const DIGCF_DEVICE_INTERFACE: u32 = 0x0000_0010;

    #[link(name = "setupapi")]
    extern "system" {
        fn SetupDiGetClassDevsW(
            class_guid: *const windows::core::GUID,
            enumerator: *const u16,
            hwnd_parent: isize,
            flags: u32,
        ) -> isize;
        fn SetupDiEnumDeviceInterfaces(
            device_info_set: isize,
            device_info_data: *mut c_void,
            interface_class_guid: *const windows::core::GUID,
            member_index: u32,
            device_interface_data: *mut SP_DEVICE_INTERFACE_DATA,
        ) -> i32;
        fn SetupDiGetDeviceInterfaceDetailW(
            device_info_set: isize,
            device_interface_data: *const SP_DEVICE_INTERFACE_DATA,
            device_interface_detail_data: *mut c_void,
            device_interface_detail_data_size: u32,
            required_size: *mut u32,
            device_info_data: *mut c_void,
        ) -> i32;
        fn SetupDiDestroyDeviceInfoList(device_info_set: isize) -> i32;
    }

    unsafe {
        let set = SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_GPDISPLAY,
            std::ptr::null(),
            0,
            DIGCF_PRESENT | DIGCF_DEVICE_INTERFACE,
        );
        if set == -1 || set == 0 {
            anyhow::bail!("SetupDiGetClassDevsW failed for GPDisplay");
        }

        let mut if_data = SP_DEVICE_INTERFACE_DATA {
            cb_size: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            interface_class_guid: GUID_DEVINTERFACE_GPDISPLAY,
            flags: 0,
            reserved: 0,
        };

        let ok = SetupDiEnumDeviceInterfaces(
            set,
            std::ptr::null_mut(),
            &GUID_DEVINTERFACE_GPDISPLAY,
            0,
            &mut if_data,
        );
        if ok == 0 {
            SetupDiDestroyDeviceInfoList(set);
            anyhow::bail!("GPDisplay device interface not found");
        }

        let mut req_size = 0u32;
        let _ = SetupDiGetDeviceInterfaceDetailW(
            set,
            &if_data,
            std::ptr::null_mut(),
            0,
            &mut req_size,
            std::ptr::null_mut(),
        );
        if req_size < 6 {
            SetupDiDestroyDeviceInfoList(set);
            anyhow::bail!("SetupDiGetDeviceInterfaceDetailW returned invalid size");
        }

        let mut buf = vec![0u8; req_size as usize];
        let cb_size: u32 = if size_of::<usize>() == 8 { 8 } else { 6 };
        buf[..4].copy_from_slice(&cb_size.to_ne_bytes());

        let ok = SetupDiGetDeviceInterfaceDetailW(
            set,
            &if_data,
            buf.as_mut_ptr() as *mut c_void,
            req_size,
            &mut req_size,
            std::ptr::null_mut(),
        );
        SetupDiDestroyDeviceInfoList(set);

        if ok == 0 {
            anyhow::bail!("SetupDiGetDeviceInterfaceDetailW failed");
        }

        let wide: Vec<u16> = buf[4..]
            .chunks_exact(2)
            .map(|c| u16::from_ne_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        Ok(String::from_utf16_lossy(&wide))
    }
}
