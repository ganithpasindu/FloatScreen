#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::Command;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "FloatScreen";
const STARTUP_ARG: &str = "--background";

pub fn is_run_at_startup_enabled() -> bool {
    #[cfg(not(windows))]
    {
        false
    }
    #[cfg(windows)]
    {
        let mut cmd = Command::new("reg");
        cmd.args(["query", RUN_KEY, "/v", VALUE_NAME]);
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.output().map(|o| o.status.success()).unwrap_or(false)
    }
}

pub fn set_run_at_startup(enabled: bool) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Ok(())
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = Command::new("reg");

        if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let command_value = format!("\"{}\" {}", exe.display(), STARTUP_ARG);
            cmd.args([
                "add",
                RUN_KEY,
                "/v",
                VALUE_NAME,
                "/t",
                "REG_SZ",
                "/d",
                &command_value,
                "/f",
            ]);
        } else {
            if !is_run_at_startup_enabled() {
                return Ok(());
            }
            cmd.args(["delete", RUN_KEY, "/v", VALUE_NAME, "/f"]);
        }

        cmd.creation_flags(CREATE_NO_WINDOW);
        let out = cmd
            .output()
            .map_err(|e| format!("Failed to run reg.exe: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if err.is_empty() {
                "Registry update failed".to_string()
            } else {
                err
            })
        }
    }
}

#[allow(dead_code)]
pub fn is_background_launch() -> bool {
    std::env::args().skip(1).any(|arg| arg == STARTUP_ARG)
}
