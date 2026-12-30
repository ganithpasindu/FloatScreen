use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{self, null_mut};

use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiCallClassInstaller, SetupDiCreateDeviceInfoList, SetupDiCreateDeviceInfoW,
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDeviceRegistryPropertyW, SetupDiSetDeviceRegistryPropertyW,
    SetupUninstallOEMInfW, UpdateDriverForPlugAndPlayDevicesW, DICD_GENERATE_ID,
    DIF_REGISTERDEVICE, DIF_REMOVE, DIGCF_ALLCLASSES, INSTALLFLAG_FORCE, SPDRP_HARDWAREID,
    SP_DEVINFO_DATA, SUOI_FORCEDELETE,
};
use windows_sys::Win32::Foundation::{FALSE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Cryptography::{
    CertAddEncodedCertificateToStore, CertCloseStore, CertDeleteCertificateFromStore,
    CertEnumCertificatesInStore, CertFindCertificateInStore, CertFreeCertificateContext,
    CertGetCertificateContextProperty, CertOpenStore, CERT_FIND_HASH, CERT_HASH_PROP_ID,
    CERT_STORE_ADD_REPLACE_EXISTING, CERT_STORE_PROV_MEMORY, CERT_STORE_PROV_SYSTEM_W,
    CERT_SYSTEM_STORE_LOCAL_MACHINE, CRYPT_INTEGER_BLOB, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};

const EMBED_INF: &[u8] = include_bytes!("../driver/GPDisplayDriver.inf");
const EMBED_DLL: &[u8] = include_bytes!("../driver/GPDisplayDriver.dll");
const EMBED_CAT: &[u8] = include_bytes!("../driver/GPDisplayDriver.cat");
const EMBED_CER: &[u8] = include_bytes!("../driver/GPDisplayDriver.cer");

// Display Class GUID: {4D36E968-E325-11CE-BFC1-08002BE10318}
const GUID_DEVCLASS_DISPLAY: GUID = GUID {
    data1: 0x4D36E968,
    data2: 0xE325,
    data3: 0x11CE,
    data4: [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18],
};

const HARDWARE_ID: &str = "Root\\GPDisplayDriver";

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn to_multi_sz(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain([0, 0]).collect()
}

fn bytes_contain_ascii_ci(bytes: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || bytes.len() < needle.len() {
        return false;
    }
    bytes
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

fn cert_sha1_hash(cer_bytes: &[u8]) -> Result<Vec<u8>, String> {
    unsafe {
        let mem_store = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, ptr::null());
        if mem_store.is_null() {
            return Err("open memory cert store failed".into());
        }

        let mem_ok = CertAddEncodedCertificateToStore(
            mem_store,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            cer_bytes.as_ptr(),
            cer_bytes.len() as u32,
            CERT_STORE_ADD_REPLACE_EXISTING,
            null_mut(),
        );
        if mem_ok == FALSE {
            CertCloseStore(mem_store, 0);
            return Err("parse embedded certificate failed".into());
        }

        let ctx = CertEnumCertificatesInStore(mem_store, ptr::null());
        if ctx.is_null() {
            CertCloseStore(mem_store, 0);
            return Err("certificate context not found".into());
        }

        let mut hash_len = 0u32;
        let first = CertGetCertificateContextProperty(
            ctx,
            CERT_HASH_PROP_ID,
            ptr::null_mut(),
            &mut hash_len,
        );
        if first == FALSE || hash_len == 0 {
            CertFreeCertificateContext(ctx);
            CertCloseStore(mem_store, 0);
            return Err("query cert hash length failed".into());
        }

        let mut hash_buf = vec![0u8; hash_len as usize];
        let got_hash = CertGetCertificateContextProperty(
            ctx,
            CERT_HASH_PROP_ID,
            hash_buf.as_mut_ptr() as *mut _,
            &mut hash_len,
        );

        CertFreeCertificateContext(ctx);
        CertCloseStore(mem_store, 0);

        if got_hash == FALSE {
            return Err("read cert hash failed".into());
        }

        hash_buf.truncate(hash_len as usize);
        Ok(hash_buf)
    }
}

fn hex_string(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

fn cert_exists_in_store(hash_buf: &[u8], store_name: &str) -> Result<bool, String> {
    let store_w = to_wide(store_name);
    unsafe {
        let store = CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            0,
            0,
            CERT_SYSTEM_STORE_LOCAL_MACHINE,
            store_w.as_ptr() as *const _,
        );
        if store.is_null() {
            return Err(format!("open store failed: {store_name}"));
        }

        let mut hash_copy = hash_buf.to_vec();
        let blob = CRYPT_INTEGER_BLOB {
            cbData: hash_copy.len() as u32,
            pbData: hash_copy.as_mut_ptr(),
        };

        let found = CertFindCertificateInStore(
            store,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            0,
            CERT_FIND_HASH,
            &blob as *const _ as *const _,
            ptr::null(),
        );
        let exists = !found.is_null();
        if exists {
            CertFreeCertificateContext(found);
        }
        CertCloseStore(store, 0);
        Ok(exists)
    }
}

fn extract_embedded_driver() -> Result<PathBuf, String> {
    let dir = env::temp_dir().join("floatscreen_driver_extract");
    fs::create_dir_all(&dir).map_err(|e| format!("temp dir error: {e}"))?;

    let inf_path = dir.join("GPDisplayDriver.inf");
    fs::write(&inf_path, EMBED_INF).map_err(|e| format!("inf write error: {e}"))?;
    fs::write(dir.join("GPDisplayDriver.dll"), EMBED_DLL)
        .map_err(|e| format!("dll write error: {e}"))?;
    fs::write(dir.join("GPDisplayDriver.cat"), EMBED_CAT)
        .map_err(|e| format!("cat write error: {e}"))?;
    fs::write(dir.join("GP_driver.cer"), EMBED_CER)
        .map_err(|e| format!("cer write error: {e}"))?;

    Ok(inf_path)
}

fn add_cert_store(cer_bytes: &[u8], store_name: &str) -> Result<(), String> {
    let store_w = to_wide(store_name);
    unsafe {
        let store = CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            0,
            0,
            CERT_SYSTEM_STORE_LOCAL_MACHINE,
            store_w.as_ptr() as *const _,
        );
        if store.is_null() {
            return Err(format!("open store failed: {store_name}"));
        }

        let ok = CertAddEncodedCertificateToStore(
            store,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            cer_bytes.as_ptr(),
            cer_bytes.len() as u32,
            CERT_STORE_ADD_REPLACE_EXISTING,
            null_mut(),
        );
        CertCloseStore(store, 0);

        if ok == FALSE {
            return Err(format!("add cert failed: {store_name}"));
        }
    }
    Ok(())
}

fn remove_cert_from_stores(cer_bytes: &[u8]) -> Result<(), String> {
    let mut hash_buf = cert_sha1_hash(cer_bytes)?;
    let blob = CRYPT_INTEGER_BLOB {
        cbData: hash_buf.len() as u32,
        pbData: hash_buf.as_mut_ptr(),
    };

    unsafe {
        for store_name in ["TrustedPublisher", "Root"] {
            let store_w = to_wide(store_name);
            let store = CertOpenStore(
                CERT_STORE_PROV_SYSTEM_W,
                0,
                0,
                CERT_SYSTEM_STORE_LOCAL_MACHINE,
                store_w.as_ptr() as *const _,
            );
            if store.is_null() {
                continue;
            }

            let found = CertFindCertificateInStore(
                store,
                X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
                0,
                CERT_FIND_HASH,
                &blob as *const _ as *const _,
                ptr::null(),
            );
            if !found.is_null() {
                let _ = CertDeleteCertificateFromStore(found);
            }
            CertCloseStore(store, 0);
        }
    }
    Ok(())
}

fn count_device_nodes() -> usize {
    let target_hw_id = HARDWARE_ID.to_lowercase();
    let mut count = 0usize;

    unsafe {
        let dev_info_set =
            SetupDiGetClassDevsW(ptr::null(), ptr::null(), null_mut(), DIGCF_ALLCLASSES);
        if dev_info_set == INVALID_HANDLE_VALUE as isize {
            eprintln!("WARN: SetupDiGetClassDevsW failed");
            return 0;
        }

        let mut index = 0u32;
        loop {
            let mut dev_info_data: SP_DEVINFO_DATA = std::mem::zeroed();
            dev_info_data.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;

            if SetupDiEnumDeviceInfo(dev_info_set, index, &mut dev_info_data) == FALSE {
                break;
            }
            index += 1;

            let mut buf = vec![0u16; 1024];
            let mut req_size = 0u32;
            let ok = SetupDiGetDeviceRegistryPropertyW(
                dev_info_set,
                &mut dev_info_data,
                SPDRP_HARDWAREID,
                null_mut(),
                buf.as_mut_ptr() as *mut u8,
                (buf.len() * 2) as u32,
                &mut req_size,
            );
            if ok != FALSE {
                let s = String::from_utf16_lossy(&buf).to_lowercase();
                if s.contains(&target_hw_id) {
                    count += 1;
                }
            }
        }
        SetupDiDestroyDeviceInfoList(dev_info_set);
    }

    count
}

fn remove_device_nodes() {
    let target_hw_id = HARDWARE_ID.to_lowercase();
    unsafe {
        let dev_info_set =
            SetupDiGetClassDevsW(ptr::null(), ptr::null(), null_mut(), DIGCF_ALLCLASSES);
        if dev_info_set == INVALID_HANDLE_VALUE as isize {
            eprintln!("WARN: SetupDiGetClassDevsW failed");
            return;
        }

        let mut index = 0u32;
        loop {
            let mut dev_info_data: SP_DEVINFO_DATA = std::mem::zeroed();
            dev_info_data.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;

            if SetupDiEnumDeviceInfo(dev_info_set, index, &mut dev_info_data) == FALSE {
                break;
            }
            index += 1;

            let mut buf = vec![0u16; 1024];
            let mut req_size = 0u32;
            let ok = SetupDiGetDeviceRegistryPropertyW(
                dev_info_set,
                &mut dev_info_data,
                SPDRP_HARDWAREID,
                null_mut(),
                buf.as_mut_ptr() as *mut u8,
                (buf.len() * 2) as u32,
                &mut req_size,
            );
            if ok != FALSE {
                let s = String::from_utf16_lossy(&buf).to_lowercase();
                if s.contains(&target_hw_id) {
                    if SetupDiCallClassInstaller(DIF_REMOVE, dev_info_set, &mut dev_info_data)
                        == FALSE
                    {
                        eprintln!("WARN: DIF_REMOVE failed for device index {index}");
                    }
                }
            }
        }
        SetupDiDestroyDeviceInfoList(dev_info_set);
    }
}

fn find_oem_driver_packages() -> Vec<String> {
    let mut found = Vec::new();
    if let Ok(inf_entries) = fs::read_dir("C:\\Windows\\INF") {
        for inf_entry in inf_entries.flatten() {
            let inf_name = inf_entry.file_name().to_string_lossy().to_lowercase();
            if inf_name.starts_with("oem") && inf_name.ends_with(".inf") {
                if let Ok(bytes) = fs::read(inf_entry.path()) {
                    if bytes_contain_ascii_ci(&bytes, b"gpdisplaydriver.dll") {
                        found.push(inf_name);
                    }
                }
            }
        }
    }
    found
}

fn uninstall_oem_driver_packages() {
    for inf_name in find_oem_driver_packages() {
        let oem_w = to_wide(&inf_name);
        unsafe {
            if SetupUninstallOEMInfW(oem_w.as_ptr(), SUOI_FORCEDELETE, null_mut()) == FALSE {
                eprintln!("WARN: failed to uninstall {inf_name}");
            } else {
                println!("Removed OEM package: {inf_name}");
            }
        }
    }
}

fn install_device_and_driver(inf_path: &PathBuf) -> Result<bool, String> {
    let hw_id_w = to_wide(HARDWARE_ID);
    let hw_id_multi = to_multi_sz(HARDWARE_ID);
    let inf_path_w = to_wide(&inf_path.to_string_lossy());
    let class_name_w = to_wide("Display");

    let mut reboot_required = FALSE;

    unsafe {
        let dev_info_set = SetupDiCreateDeviceInfoList(&GUID_DEVCLASS_DISPLAY, null_mut());
        if dev_info_set == INVALID_HANDLE_VALUE as isize {
            return Err("SetupDiCreateDeviceInfoList failed".into());
        }

        let mut dev_info_data: SP_DEVINFO_DATA = std::mem::zeroed();
        dev_info_data.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;

        let created = SetupDiCreateDeviceInfoW(
            dev_info_set,
            class_name_w.as_ptr(),
            &GUID_DEVCLASS_DISPLAY,
            ptr::null(),
            null_mut(),
            DICD_GENERATE_ID,
            &mut dev_info_data,
        );
        if created != FALSE {
            let prop_ok = SetupDiSetDeviceRegistryPropertyW(
                dev_info_set,
                &mut dev_info_data,
                SPDRP_HARDWAREID,
                hw_id_multi.as_ptr() as *const u8,
                (hw_id_multi.len() * 2) as u32,
            );
            if prop_ok != FALSE {
                let _ = SetupDiCallClassInstaller(DIF_REGISTERDEVICE, dev_info_set, &mut dev_info_data);
            }
        }
        SetupDiDestroyDeviceInfoList(dev_info_set);

        let updated = UpdateDriverForPlugAndPlayDevicesW(
            null_mut(),
            hw_id_w.as_ptr(),
            inf_path_w.as_ptr(),
            INSTALLFLAG_FORCE,
            &mut reboot_required,
        );
        if updated == FALSE {
            return Err("UpdateDriverForPlugAndPlayDevicesW failed".into());
        }
    }

    Ok(reboot_required != FALSE)
}

fn print_usage() {
    eprintln!("Usage: driver_helper <install|update|uninstall|test|status>");
}

fn run() -> Result<(), i32> {
    let mode = env::args().nth(1).unwrap_or_default();

    match mode.as_str() {
        "install" => {
            add_cert_store(EMBED_CER, "Root").map_err(|e| {
                eprintln!("ERROR: {e}");
                2
            })?;
            add_cert_store(EMBED_CER, "TrustedPublisher").map_err(|e| {
                eprintln!("ERROR: {e}");
                2
            })?;

            let inf_path = extract_embedded_driver().map_err(|e| {
                eprintln!("ERROR: {e}");
                3
            })?;
            let reboot = install_device_and_driver(&inf_path).map_err(|e| {
                eprintln!("ERROR: {e}");
                4
            })?;
            println!("Install OK (reboot_required={reboot})");
            Ok(())
        }
        "update" => {
            remove_device_nodes();
            uninstall_oem_driver_packages();

            let inf_path = extract_embedded_driver().map_err(|e| {
                eprintln!("ERROR: {e}");
                3
            })?;
            let reboot = install_device_and_driver(&inf_path).map_err(|e| {
                eprintln!("ERROR: {e}");
                4
            })?;
            println!("Update OK (reboot_required={reboot})");
            Ok(())
        }
        "uninstall" => {
            remove_device_nodes();
            uninstall_oem_driver_packages();
            remove_cert_from_stores(EMBED_CER).map_err(|e| {
                eprintln!("ERROR: {e}");
                5
            })?;
            println!("Uninstall OK");
            Ok(())
        }
        "test" | "status" => {
            let hash = cert_sha1_hash(EMBED_CER).map_err(|e| {
                eprintln!("ERROR: {e}");
                2
            })?;
            let root_ok = cert_exists_in_store(&hash, "Root").map_err(|e| {
                eprintln!("ERROR: {e}");
                2
            })?;
            let pub_ok = cert_exists_in_store(&hash, "TrustedPublisher").map_err(|e| {
                eprintln!("ERROR: {e}");
                2
            })?;
            let oem_pkgs = find_oem_driver_packages();
            let dev_count = count_device_nodes();

            println!("Cert SHA1          : {}", hex_string(&hash));
            println!("LocalMachine\\Root  : {}", if root_ok { "PRESENT" } else { "MISSING" });
            println!(
                "TrustedPublisher   : {}",
                if pub_ok { "PRESENT" } else { "MISSING" }
            );
            println!(
                "OEM Packages       : {}",
                if oem_pkgs.is_empty() {
                    "NONE".to_string()
                } else {
                    oem_pkgs.join(", ")
                }
            );
            println!("Device Nodes       : {dev_count}");

            if root_ok && pub_ok {
                Ok(())
            } else {
                Err(6)
            }
        }
        _ => {
            print_usage();
            Err(1)
        }
    }
}

fn main() {
    if let Err(code) = run() {
        std::process::exit(code);
    }
}