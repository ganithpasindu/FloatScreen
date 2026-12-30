use crate::control::ioctl::{encode_wide_128, GP_BUFFERS_PER_DISPLAY};
use anyhow::{Context, Result};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BIND_SHADER_RESOURCE,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX, D3D11_RESOURCE_MISC_SHARED_NTHANDLE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    IDXGIKeyedMutex, IDXGIResource1, DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

pub struct SharedCapture {
    pub height: u32,
    pub context: ID3D11DeviceContext,
    pub bell_event: HANDLE,
    pub bell_name: String,
    pub nt_handles: [HANDLE; GP_BUFFERS_PER_DISPLAY],
    pub tex_names: [String; GP_BUFFERS_PER_DISPLAY],
    pub textures: Vec<ID3D11Texture2D>,
    staging_cpu: ID3D11Texture2D,
}

unsafe impl Send for SharedCapture {}
unsafe impl Sync for SharedCapture {}

impl SharedCapture {
    pub fn new(slot: usize, width: u32, height: u32) -> Result<Self> {
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .context("D3D11CreateDevice failed")?;

        let device = device.context("Missing ID3D11Device")?;
        let context: ID3D11DeviceContext = context.context("Missing ID3D11DeviceContext")?;
        let pid = std::process::id();

        let (bell_event, bell_name) = create_named_event(
            &format!("Global\\FloatScreenBell_{pid}_{slot}"),
            &format!("Local\\FloatScreenBell_{pid}_{slot}"),
        )?;

        let shared_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: (D3D11_RESOURCE_MISC_SHARED_NTHANDLE | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX)
                .0 as u32,
        };

        let mut textures = Vec::with_capacity(GP_BUFFERS_PER_DISPLAY);
        let mut nt_handles = [HANDLE::default(); GP_BUFFERS_PER_DISPLAY];
        let mut tex_names = [String::new(), String::new()];

        for i in 0..GP_BUFFERS_PER_DISPLAY {
            let mut tex = None;
            unsafe { device.CreateTexture2D(&shared_desc, None, Some(&mut tex)) }
                .with_context(|| format!("CreateTexture2D failed for buffer {i}"))?;
            let tex = tex.unwrap();
            let dxgi_res: IDXGIResource1 = tex.cast().context("Cast IDXGIResource1 failed")?;
            let (handle, name) = create_shared_tex_handle(
                &dxgi_res,
                &format!("Global\\FloatScreenTex_{pid}_{slot}_{i}"),
                &format!("Local\\FloatScreenTex_{pid}_{slot}_{i}"),
            )?;
            nt_handles[i] = handle;
            tex_names[i] = name;
            textures.push(tex);
        }

        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging_cpu = None;
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging_cpu)) }
            .context("CreateTexture2D staging failed")?;

        Ok(Self {
            height,
            context,
            bell_event,
            bell_name,
            nt_handles,
            tex_names,
            textures,
            staging_cpu: staging_cpu.unwrap(),
        })
    }

    pub fn bell_u64(&self) -> u64 {
        self.bell_event.0 as usize as u64
    }

    pub fn bell_name_128(&self) -> [u16; 128] {
        encode_wide_128(&self.bell_name)
    }

    pub fn nt_handles_u64(&self) -> [u64; GP_BUFFERS_PER_DISPLAY] {
        [
            self.nt_handles[0].0 as usize as u64,
            self.nt_handles[1].0 as usize as u64,
        ]
    }

    pub fn tex_names_128(&self) -> [[u16; 128]; GP_BUFFERS_PER_DISPLAY] {
        [
            encode_wide_128(&self.tex_names[0]),
            encode_wide_128(&self.tex_names[1]),
        ]
    }

    pub fn wait_bell(&self, timeout_ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.bell_event, timeout_ms) == WAIT_OBJECT_0 }
    }

    pub fn read_bgra_frame(&self, slot: usize, timeout_ms: u32) -> Result<Option<(Vec<u8>, usize)>> {
        let Some(src) = self.textures.get(slot) else {
            return Ok(None);
        };
        let mutex: IDXGIKeyedMutex = src.cast().context("Cast IDXGIKeyedMutex failed")?;
        if unsafe { mutex.AcquireSync(0, timeout_ms) }.is_err() {
            return Ok(None);
        }

        unsafe {
            self.context.CopyResource(&self.staging_cpu, src);
            self.context.Flush();
            let _ = mutex.ReleaseSync(0);
        }

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context
                .Map(&self.staging_cpu, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .context("Map staging texture failed")?;
        }

        let row_pitch = mapped.RowPitch as usize;
        let total_bytes = row_pitch * (self.height as usize);
        let mut out = vec![0u8; total_bytes];

        unsafe {
            std::ptr::copy_nonoverlapping(mapped.pData as *const u8, out.as_mut_ptr(), total_bytes);
            self.context.Unmap(&self.staging_cpu, 0);
        }

        Ok(Some((out, row_pitch)))
    }
}

impl Drop for SharedCapture {
    fn drop(&mut self) {
        unsafe {
            for h in self.nt_handles {
                if !h.is_invalid() && !h.0.is_null() {
                    let _ = CloseHandle(h);
                }
            }
            if !self.bell_event.is_invalid() && !self.bell_event.0.is_null() {
                let _ = CloseHandle(self.bell_event);
            }
        }
    }
}

unsafe fn dacl_sa() -> Option<(SECURITY_ATTRIBUTES, PSECURITY_DESCRIPTOR)> {
    let sddl = windows::core::w!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;AU)(A;;GA;;;IU)");
    let mut sd = PSECURITY_DESCRIPTOR::default();
    if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, SDDL_REVISION_1, &mut sd, None)
        .is_err()
        || sd.0.is_null()
    {
        return None;
    }
    Some((
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        },
        sd,
    ))
}

fn create_named_event(global_name: &str, local_name: &str) -> Result<(HANDLE, String)> {
    unsafe {
        let sa = dacl_sa();
        let sa_ptr = sa.as_ref().map(|(s, _)| s as *const _);
        let wide_g: Vec<u16> = global_name.encode_utf16().chain(Some(0)).collect();
        let res = match CreateEventW(sa_ptr, false, false, PCWSTR(wide_g.as_ptr())) {
            Ok(h) => Ok((h, global_name.to_string())),
            Err(_) => {
                let wide_l: Vec<u16> = local_name.encode_utf16().chain(Some(0)).collect();
                CreateEventW(sa_ptr, false, false, PCWSTR(wide_l.as_ptr()))
                    .map(|h| (h, local_name.to_string()))
            }
        };
        if let Some((_, sd)) = sa {
            if !sd.0.is_null() {
                let _ = LocalFree(HLOCAL(sd.0));
            }
        }
        res.context("CreateEventW failed")
    }
}

fn create_shared_tex_handle(
    dxgi_res: &IDXGIResource1,
    global_name: &str,
    local_name: &str,
) -> Result<(HANDLE, String)> {
    unsafe {
        let sa = dacl_sa();
        let sa_ptr = sa.as_ref().map(|(s, _)| s as *const _);
        let access = (DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE).0;
        let wide_g: Vec<u16> = global_name.encode_utf16().chain(Some(0)).collect();
        let res = match dxgi_res.CreateSharedHandle(sa_ptr, access, PCWSTR(wide_g.as_ptr())) {
            Ok(h) => Ok((h, global_name.to_string())),
            Err(_) => {
                let wide_l: Vec<u16> = local_name.encode_utf16().chain(Some(0)).collect();
                dxgi_res
                    .CreateSharedHandle(sa_ptr, access, PCWSTR(wide_l.as_ptr()))
                    .map(|h| (h, local_name.to_string()))
            }
        };
        if let Some((_, sd)) = sa {
            if !sd.0.is_null() {
                let _ = LocalFree(HLOCAL(sd.0));
            }
        }
        res.context("CreateSharedHandle failed")
    }
}
