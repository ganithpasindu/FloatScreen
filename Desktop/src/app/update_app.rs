use futures_util::StreamExt;
use semver::Version;
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{exit, Command};
use std::sync::mpsc::{self, Receiver, Sender};
use tokio::fs::File;
use tokio::io::AsyncWriteExt;

pub const GITHUB_OWNER: &str = "ganithpasindu";
pub const GITHUB_REPO: &str = "FloatScreen";
pub const GITHUB_PAGES_URL: &str = "https://ganithpasindu.github.io/FloatScreen/";
pub const SETUP_ASSET_NAME: &str = "FloatScreen_Setup.exe";
pub const SKIPPED_VERSION: &str = "1.0.0";

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    body: String,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ReleaseNotesSections {
    pub pc: Vec<String>,
    pub driver: Vec<String>,
}

impl ReleaseNotesSections {
    pub fn is_empty(&self) -> bool {
        self.pc.is_empty() && self.driver.is_empty()
    }

    pub fn with_defaults(mut self, version: &str) -> Self {
        if self.pc.is_empty() {
            self.pc.push(format!("Host app update v{version}"));
        }
        if self.driver.is_empty() {
            self.driver
                .push("Virtual display package included".to_string());
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppUpdateStateStore {
    pub last_seen_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_notes_sections: Option<ReleaseNotesSections>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_release_notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppUpdateStepState {
    Idle,
    Checking,
    UpdateAvailable {
        latest_version: String,
        download_url: String,
        release_notes: ReleaseNotesSections,
    },
    UpToDate,
    Downloading,
    Downloaded {
        installer_path: PathBuf,
        version: String,
    },
    Error(String),
}

#[derive(Debug, Clone)]
pub enum AppUpdateEvent {
    Status(String),
    CheckResult {
        available: bool,
        latest_version: String,
        download_url: String,
        release_notes: ReleaseNotesSections,
        status_text: String,
    },
    Progress(f32),
    Downloaded(PathBuf),
    Error(String),
}

pub struct WhatsNewStartupInfo {
    pub show_whats_new: bool,
    pub old_version: String,
    pub new_version: String,
    pub sections: ReleaseNotesSections,
}

fn is_skipped_release(tag_name: &str, assets: &[GithubAsset]) -> bool {
    let normalized_tag = tag_name.trim().trim_start_matches(['v', 'V']);
    if normalized_tag == SKIPPED_VERSION {
        return true;
    }
    assets.iter().any(|a| {
        let lower = a.name.to_ascii_lowercase();
        lower.ends_with(".exe")
            && (lower.contains("floatscreen_setup.1.0.0") || lower.contains("1.0.0"))
    })
}

fn clean_note_line(line: &str) -> String {
    line.trim()
        .trim_start_matches(['-', '*', '•', '+'])
        .trim()
        .replace("**", "")
        .replace("__", "")
        .replace('`', "")
}

pub fn parse_pc_and_driver_sections(raw_body: &str) -> ReleaseNotesSections {
    let mut current_section: Option<&'static str> = None;
    let mut saw_any_heading = false;
    let mut pc: Vec<String> = Vec::new();
    let mut driver: Vec<String> = Vec::new();
    let mut general: Vec<String> = Vec::new();

    for line in raw_body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.starts_with('#') {
            saw_any_heading = true;
            let heading = trimmed.trim_start_matches('#').trim().to_ascii_lowercase();
            if heading.contains("mobile") || heading.contains("android") {
                current_section = None;
            } else if heading.contains("driver") {
                current_section = Some("driver");
            } else if heading.contains("pc")
                || heading.contains("windows")
                || heading.contains("app")
                || heading.contains("host")
                || heading.contains("changes")
                || heading.contains("notes")
            {
                current_section = Some("pc");
            } else {
                current_section = Some("general");
            }
            continue;
        }

        let cleaned = clean_note_line(trimmed);
        if cleaned.is_empty() {
            continue;
        }

        let lower = cleaned.to_ascii_lowercase();
        if lower.starts_with("mobile:") || lower.starts_with("android:") {
            continue;
        }

        match current_section {
            Some("driver") => driver.push(cleaned),
            Some("pc") => pc.push(cleaned),
            Some("general") => general.push(cleaned),
            Some(_) | None => {
                if !saw_any_heading {
                    general.push(cleaned);
                }
            }
        }
    }

    if pc.is_empty() && driver.is_empty() && !general.is_empty() {
        pc = general;
    }

    ReleaseNotesSections { pc, driver }
}

fn state_file_path() -> PathBuf {
    std::env::temp_dir().join("floatscreen_update_state.json")
}

pub fn load_update_state() -> AppUpdateStateStore {
    let path = state_file_path();
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_update_state(state: &AppUpdateStateStore) {
    if let Ok(json) = serde_json::to_string_pretty(state) {
        let _ = std::fs::write(state_file_path(), json);
    }
}

pub struct AppUpdateController {
    tx: Sender<AppUpdateEvent>,
    rx: Receiver<AppUpdateEvent>,
    pub step: AppUpdateStepState,
    pub checking: bool,
    pub checked_once: bool,
    pub update_available: bool,
    pub available_version_str: String,
    pub status_message: String,
    pub updating: bool,
    pub downloaded_ready: bool,
    pub progress: f32,
    pending_download_url: Option<String>,
    pub pending_notes_sections: ReleaseNotesSections,
    downloaded_installer_path: Option<PathBuf>,
}

impl Default for AppUpdateController {
    fn default() -> Self {
        Self::new()
    }
}

impl AppUpdateController {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            step: AppUpdateStepState::Idle,
            checking: false,
            checked_once: false,
            update_available: false,
            available_version_str: String::new(),
            status_message: String::new(),
            updating: false,
            downloaded_ready: false,
            progress: 0.0,
            pending_download_url: None,
            pending_notes_sections: ReleaseNotesSections::default(),
            downloaded_installer_path: None,
        }
    }

    pub fn check_for_update(&mut self, rt: &tokio::runtime::Runtime) {
        if self.checking || self.updating {
            return;
        }
        self.checking = true;
        self.step = AppUpdateStepState::Checking;
        self.update_available = false;
        self.available_version_str.clear();
        self.downloaded_ready = false;
        self.downloaded_installer_path = None;
        self.progress = 0.0;
        self.status_message = "Checking for updates...".to_string();

        let tx = self.tx.clone();
        rt.spawn(async move {
            run_check_update_flow(tx).await;
        });
    }

    pub fn start_download(&mut self, rt: &tokio::runtime::Runtime) {
        if self.updating || self.checking || !self.update_available {
            return;
        }
        let Some(url) = self.pending_download_url.clone() else {
            return;
        };

        self.updating = true;
        self.downloaded_ready = false;
        self.progress = 0.0;
        self.status_message = "Downloading installer...".to_string();
        self.step = AppUpdateStepState::Downloading;

        let tx = self.tx.clone();
        rt.spawn(async move {
            run_download_update_flow(tx, url).await;
        });
    }

    pub fn install_downloaded<F>(&mut self, mut on_status: F, on_before_install: impl FnMut())
    where
        F: FnMut(String),
    {
        let Some(path) = self.downloaded_installer_path.clone() else {
            let msg = "No downloaded installer ready yet.".to_string();
            self.status_message = msg.clone();
            on_status(msg);
            return;
        };
        if !path.exists() {
            self.downloaded_ready = false;
            let msg = "Installer file not found. Please download again.".to_string();
            self.status_message = msg.clone();
            on_status(msg);
            return;
        }

        let mut store = load_update_state();
        if !self.pending_notes_sections.is_empty() {
            store.pending_notes_sections = Some(self.pending_notes_sections.clone());
            store.pending_release_notes = None;
            save_update_state(&store);
        }

        let mut before_cb = on_before_install;
        before_cb();
        if let Err(e) = launch_installer_and_exit(&path) {
            self.status_message = e.clone();
            on_status(e);
        }
    }

    pub fn poll<F>(&mut self, mut on_status: F, on_before_install: impl FnMut())
    where
        F: FnMut(String),
    {
        let mut before_cb = Some(on_before_install);
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AppUpdateEvent::Status(s) => {
                    self.status_message = s.clone();
                    on_status(s);
                }
                AppUpdateEvent::CheckResult {
                    available,
                    latest_version,
                    download_url,
                    release_notes,
                    status_text,
                } => {
                    self.checking = false;
                    self.checked_once = true;
                    self.update_available = available;
                    self.status_message = status_text.clone();
                    if available {
                        self.available_version_str = format!("v{}", latest_version);
                        self.pending_download_url = Some(download_url.clone());
                        let sections = release_notes.with_defaults(&latest_version);
                        self.pending_notes_sections = sections.clone();
                        self.step = AppUpdateStepState::UpdateAvailable {
                            latest_version,
                            download_url,
                            release_notes: sections,
                        };
                    } else {
                        self.available_version_str.clear();
                        self.pending_download_url = None;
                        self.pending_notes_sections = ReleaseNotesSections::default();
                        self.step = AppUpdateStepState::UpToDate;
                    }
                    on_status(status_text);
                }
                AppUpdateEvent::Progress(p) => {
                    self.progress = p.clamp(0.0, 1.0);
                }
                AppUpdateEvent::Downloaded(path) => {
                    self.progress = 1.0;
                    self.updating = false;
                    self.downloaded_ready = true;
                    self.downloaded_installer_path = Some(path.clone());
                    self.step = AppUpdateStepState::Downloaded {
                        installer_path: path,
                        version: self.available_version_str.clone(),
                    };
                    if let Some(mut cb) = before_cb.take() {
                        cb();
                    }
                    let msg = "Update downloaded. Ready for silent install.".to_string();
                    self.status_message = msg.clone();
                    on_status(msg);
                }
                AppUpdateEvent::Error(e) => {
                    self.checking = false;
                    self.checked_once = true;
                    self.updating = false;
                    self.status_message = e.clone();
                    self.step = AppUpdateStepState::Error(e.clone());
                    on_status(e);
                }
            }
        }
    }
}

pub fn prepare_whats_new_on_startup() -> WhatsNewStartupInfo {
    let mut store = load_update_state();
    let current_ver = env!("CARGO_PKG_VERSION").to_string();
    let mut show_whats_new = false;
    let mut old_ver = String::new();

    match store.last_seen_version.clone() {
        Some(prev) if prev != current_ver => {
            show_whats_new = true;
            old_ver = prev;
        }
        Some(_) => {}
        None => {
            store.last_seen_version = Some(current_ver.clone());
            save_update_state(&store);
        }
    }

    let sections = if let Some(cached) = store.pending_notes_sections.clone() {
        if cached.is_empty() && show_whats_new {
            ReleaseNotesSections {
                pc: vec![format!("Updated to v{current_ver} (from v{old_ver})")],
                driver: vec!["Virtual display runtime ready".to_string()],
            }
        } else {
            cached
        }
    } else if let Some(legacy_notes) = store.pending_release_notes.clone() {
        let parsed = parse_pc_and_driver_sections(&legacy_notes);
        if parsed.is_empty() && show_whats_new {
            ReleaseNotesSections {
                pc: vec![format!("Updated to v{current_ver} (from v{old_ver})")],
                driver: vec!["Virtual display runtime ready".to_string()],
            }
        } else {
            parsed
        }
    } else if show_whats_new {
        ReleaseNotesSections {
            pc: vec![format!("Updated to v{current_ver} (from v{old_ver})")],
            driver: vec!["Virtual display runtime ready".to_string()],
        }
    } else {
        ReleaseNotesSections::default()
    };

    WhatsNewStartupInfo {
        show_whats_new,
        old_version: old_ver,
        new_version: current_ver,
        sections,
    }
}

pub fn mark_whats_new_seen() {
    let mut store = load_update_state();
    store.last_seen_version = Some(env!("CARGO_PKG_VERSION").to_string());
    store.pending_notes_sections = None;
    store.pending_release_notes = None;
    save_update_state(&store);
}

fn parse_version_lenient(raw: &str) -> Result<Version, semver::Error> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    Version::parse(cleaned)
}

pub fn launch_installer_and_exit(installer_path: &Path) -> Result<(), String> {
    let mut cmd = Command::new(installer_path);
    cmd.args([
        "/VERYSILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/CLOSEAPPLICATIONS",
    ]);

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.spawn()
        .map_err(|e| format!("Failed to start silent installer: {e}"))?;
    exit(0);
}

fn is_matching_setup_asset(asset_name: &str) -> bool {
    let lower_name = asset_name.trim().to_ascii_lowercase();
    if !lower_name.ends_with(".exe") || lower_name.contains("1.1.0") {
        return false;
    }
    let stem = &lower_name[..lower_name.len() - 4];
    let base_stem = SETUP_ASSET_NAME
        .trim()
        .to_ascii_lowercase()
        .trim_end_matches(".exe")
        .to_string();

    stem == base_stem
        || stem.starts_with(&format!("{base_stem}_"))
        || stem.starts_with(&format!("{base_stem}-"))
        || stem.starts_with(&format!("{base_stem} "))
}

async fn fetch_latest_release() -> Result<GithubRelease, Box<dyn std::error::Error + Send + Sync>> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()?;

    let api_url = format!(
        "https://api.github.com/repos/{}/{}/releases/latest",
        GITHUB_OWNER, GITHUB_REPO
    );

    let release: GithubRelease = client
        .get(&api_url)
        .header(
            "User-Agent",
            format!("{}/{}", GITHUB_REPO, env!("CARGO_PKG_VERSION")),
        )
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    Ok(release)
}

pub async fn run_check_update_flow(tx: Sender<AppUpdateEvent>) {
    match inner_check_update().await {
        Ok(ev) => {
            let _ = tx.send(ev);
        }
        Err(err) => {
            let _ = tx.send(AppUpdateEvent::Error(format!("Update check failed: {err}")));
        }
    }
}

async fn inner_check_update() -> Result<AppUpdateEvent, Box<dyn std::error::Error + Send + Sync>> {
    let release = fetch_latest_release().await?;
    let latest_ver = parse_version_lenient(&release.tag_name)?;
    let current_ver = parse_version_lenient(env!("CARGO_PKG_VERSION"))?;

    if is_skipped_release(&release.tag_name, &release.assets) {
        return Ok(AppUpdateEvent::CheckResult {
            available: false,
            latest_version: latest_ver.to_string(),
            download_url: String::new(),
            release_notes: ReleaseNotesSections::default(),
            status_text: format!("Skipped v{} (FloatScreen_Setup.1.1.0).", SKIPPED_VERSION),
        });
    }

    if latest_ver <= current_ver {
        return Ok(AppUpdateEvent::CheckResult {
            available: false,
            latest_version: latest_ver.to_string(),
            download_url: String::new(),
            release_notes: ReleaseNotesSections::default(),
            status_text: "You are up to date.".to_string(),
        });
    }

    let asset = release
        .assets
        .into_iter()
        .find(|a| is_matching_setup_asset(&a.name))
        .ok_or_else(|| {
            format!(
                "Asset starting with '{}' not found in release {}",
                SETUP_ASSET_NAME.trim_end_matches(".exe"),
                release.tag_name
            )
        })?;

    let sections = parse_pc_and_driver_sections(&release.body);

    Ok(AppUpdateEvent::CheckResult {
        available: true,
        latest_version: latest_ver.to_string(),
        download_url: asset.browser_download_url,
        release_notes: sections,
        status_text: format!("Update v{} available.", latest_ver),
    })
}

pub async fn run_download_update_flow(tx: Sender<AppUpdateEvent>, download_url: String) {
    if let Err(err) = inner_download_update(&tx, &download_url).await {
        let _ = tx.send(AppUpdateEvent::Error(format!("App download failed: {err}")));
    }
}

async fn inner_download_update(
    tx: &Sender<AppUpdateEvent>,
    download_url: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _ = tx.send(AppUpdateEvent::Status("Downloading installer...".into()));

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;

    let resp = client
        .get(download_url)
        .header(
            "User-Agent",
            format!("{}/{}", GITHUB_REPO, env!("CARGO_PKG_VERSION")),
        )
        .send()
        .await?
        .error_for_status()?;

    let total_size = resp.content_length().unwrap_or(0);
    let mut downloaded: u64 = 0;

    let temp_dir = std::env::temp_dir();
    let final_path = temp_dir.join(SETUP_ASSET_NAME);
    let part_path = temp_dir.join(format!("{SETUP_ASSET_NAME}.part"));

    let mut file = File::create(&part_path).await?;
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res?;
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;
        if total_size > 0 {
            let _ = tx.send(AppUpdateEvent::Progress(
                (downloaded as f32 / total_size as f32).clamp(0.0, 1.0),
            ));
        }
    }

    file.flush().await?;
    drop(file);

    if final_path.exists() {
        let _ = tokio::fs::remove_file(&final_path).await;
    }
    tokio::fs::rename(&part_path, &final_path).await?;

    let _ = tx.send(AppUpdateEvent::Downloaded(final_path));
    Ok(())
}
