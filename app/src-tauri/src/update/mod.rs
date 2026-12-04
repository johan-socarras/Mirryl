//! Keeping Mirryl up to date from its GitHub releases, only when the person
//! asks, and going back to the version installed before.
//!
//! The window looks for a new version when it opens and then once a day. If
//! there is one, it shows what it brings and asks: update now, later, or skip
//! this version. Only "update now" downloads anything, and the installer is
//! run only after its signature checks out against the key built into Mirryl
//! (`update-key.pub`; the private key never leaves its holder's computer).
//!
//! Before installing, Mirryl keeps the signed installer of the version it is
//! now (downloaded from its release and checked) and copies the person's
//! settings, so Settings › Updates can go back to it. Going back checks the
//! signature the same way, and skips the version it leaves until a newer one
//! comes out.
//!
//! Installing is only done by the Windows installer's copy, installed for
//! the current user. The Linux package is installed with apt, which needs an
//! administrator: there the window shows the command and the release page.
//! The Microsoft Store updates its own package.

mod common;
mod signing;

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
};

use semver::Version;
use serde::Serialize;

use self::common::{App, DataCheck, State};

const APP: App = App {
    name: "Mirryl",
    repository: "johan-socarras/Mirryl",
    context: "mirryl-update-v1",
    public_key: include_str!("update-key.pub"),
    package,
};

/// The package of each release that this computer installs.
fn package(version: &Version) -> String {
    if cfg!(windows) {
        format!("Mirryl_{version}_x64-setup.exe")
    } else {
        format!("Mirryl_{version}_amd64.deb")
    }
}

/// The shape of the settings in the app's data folder. Raise it only when a
/// version changes them so that the one before could no longer read them;
/// adding a field with `#[serde(default)]` does not count (see
/// `common::check_data`).
const DATA_VERSION: u32 = 1;

/// The first version that updates itself: one older than this, once gone
/// back to, does not tell of new versions any more.
const FIRST_WITH_UPDATES: &str = "1.0.13";

/// One change of version at a time, and none while one is being prepared.
static BUSY: AtomicBool = AtomicBool::new(false);
/// One read-change-write of `update.json` at a time.
static STATE: Mutex<()> = Mutex::new(());
/// What happened to the data when this copy started.
static DATA: OnceLock<DataCheck> = OnceLock::new();
/// GitHub's last answer and when it came, in seconds since 1970: the window
/// can load its page twice as it opens, and both ask; one question is enough.
static LATEST: Mutex<Option<(u64, common::Release)>> = Mutex::new(None);

fn local(sub: &str) -> Result<PathBuf, String> {
    crate::local_data_dir().map(|d| d.join(sub)).ok_or_else(|| "Mirryl's data folder is not available".into())
}

fn data_dir() -> Result<PathBuf, String> {
    crate::roaming_app_dir().ok_or_else(|| "Mirryl's settings folder is not available".into())
}

fn load() -> State {
    local("update.json").map(|f| State::load(&f)).unwrap_or_default()
}

fn change(f: impl FnOnce(&mut State)) -> Result<(), String> {
    let _guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let file = local("update.json")?;
    let mut state = State::load(&file);
    f(&mut state);
    state.save(&file)
}

/// Run once when Mirryl starts, before anything reads its settings.
pub fn on_start() {
    let check = match (data_dir(), local("backups")) {
        (Ok(data), Ok(backups)) => common::check_data(&data, &backups, DATA_VERSION),
        _ => DataCheck::Fine,
    };
    match check {
        DataCheck::Restored(_) => crate::log_activity("update: the settings of a newer version were put back as they were before it"),
        DataCheck::Unreadable => crate::log_activity("update: the settings are from a newer version and there was no copy to put back"),
        DataCheck::Fine => {}
    }
    let _ = DATA.set(check);
    // A downloaded installer has done its work by the time Mirryl runs again.
    if let Ok(dir) = local("updates") {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten().filter(|e| e.path().is_file()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Whether this copy can install a version by itself: the Windows
/// installer's copy, installed for this user in `%LOCALAPPDATA%\Mirryl`.
fn can_install() -> bool {
    #[cfg(windows)]
    {
        if crate::is_store_package() {
            return false;
        }
        let lower = |p: PathBuf| p.to_string_lossy().to_lowercase();
        match (std::env::current_exe(), crate::local_data_dir()) {
            (Ok(exe), Some(dir)) => lower(exe).starts_with(&lower(dir)),
            _ => false,
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// On Linux: the command that installs a version, for the person to run.
fn install_command(version: &Version) -> Option<String> {
    (!cfg!(windows)).then(|| {
        format!(
            "curl -fsSL https://raw.githubusercontent.com/{}/main/install.sh | MIRRYL_VERSION=v{version} bash",
            APP.repository
        )
    })
}

fn open_url(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(windows))]
    crate::open_with_desktop(url.as_ref());
}

/// Starts the checked installer in passive mode (a progress bar, no
/// questions), which closes Mirryl, keeps its settings, and opens it again
/// when it is done (`/R`).
fn run_installer(app: &tauri::AppHandle, installer: &std::path::Path) -> Result<(), String> {
    std::process::Command::new(installer)
        .args(["/P", "/R", "/UPDATE"])
        .spawn()
        .map_err(|e| format!("could not start the installer: {e}"))?;
    app.exit(0);
    Ok(())
}

/// Clears BUSY when a change of version stops before the app closes.
struct Busy;

impl Busy {
    fn take() -> Result<Self, String> {
        BUSY.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| Busy)
            .map_err(|_| "Mirryl is already changing its version".to_string())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

fn parse(version: &str) -> Result<Version, String> {
    Version::parse(version.trim_start_matches('v')).map_err(|_| format!("{version} is not a version"))
}

// ---------------------------------------------------------------- commands

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    current: String,
    can_install: bool,
    check: bool,
    /// What happened to the settings when this version started: "restored"
    /// or "unreadable", or nothing.
    data: Option<&'static str>,
}

/// What Settings › Updates shows.
#[tauri::command]
pub fn update_status() -> Status {
    Status {
        current: common::current().to_string(),
        can_install: can_install(),
        check: load().check,
        data: match DATA.get() {
            Some(DataCheck::Restored(_)) => Some("restored"),
            Some(DataCheck::Unreadable) => Some("unreadable"),
            _ => None,
        },
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    version: String,
    current: String,
    notes: common::Notes,
    /// Whether "Update now" installs it here; if not, `command` or the page.
    can_install: bool,
    command: Option<String>,
}

/// Looks for a newer version. `reason` is "start" (the window opened),
/// "daily" (asked every hour; looks only once a day) or "manual" (the
/// person asked: it answers even when looking is off, and shows a skipped
/// version again).
#[tauri::command]
pub async fn check_for_update(reason: String) -> Result<Option<Offer>, String> {
    let manual = reason == "manual";
    let state = load();
    if !manual && (!state.check || (reason == "daily" && !state.due())) {
        return Ok(None);
    }
    let recent = if manual {
        None
    } else {
        let latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        latest.as_ref().filter(|(at, _)| common::now().saturating_sub(*at) < 60).map(|(_, r)| r.clone())
    };
    let found = match recent {
        Some(r) => Ok(Some(r)),
        None => {
            let found = common::latest(&APP).await;
            if let Ok(Some(r)) = &found {
                *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = Some((common::now(), r.clone()));
            }
            found
        }
    };
    let _ = change(|s| s.checked_now());
    let release = match found {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(None),
        Err(e) if manual => return Err(e),
        Err(e) => {
            crate::log_activity(&format!("update: could not look for a new version: {e}"));
            return Ok(None);
        }
    };
    let current = common::current();
    let skipped = if manual { None } else { state.skipped() };
    if !common::worth_offering(&release.version, &current, skipped.as_ref()) {
        return Ok(None);
    }
    Ok(Some(Offer {
        version: release.version.to_string(),
        current: current.to_string(),
        notes: release.notes,
        can_install: can_install() && release.package.is_some(),
        command: install_command(&release.version),
    }))
}

/// "Skip this version": it is not offered again until a newer one comes out.
#[tauri::command]
pub fn skip_update(version: String) -> Result<(), String> {
    let version = parse(&version)?;
    change(|s| s.skip(&version))
}

/// The "Look for updates" setting.
#[tauri::command]
pub fn set_update_check(on: bool) -> Result<(), String> {
    change(|s| s.check = on)
}

/// "Update now": downloads the version and checks it, keeps the installer of
/// the version installed now and a copy of the settings, and runs the new
/// installer, which closes Mirryl and opens it again.
#[tauri::command]
pub async fn install_update(app: tauri::AppHandle, version: String) -> Result<(), String> {
    if !can_install() {
        return Err("This copy of Mirryl cannot install a version by itself.".into());
    }
    let _busy = Busy::take()?;
    let target = parse(&version)?;
    let current = common::current();
    if target <= current {
        return Err(format!("{target} is not newer than {current}"));
    }
    // What the window passed is only a version: the release is asked again.
    let release = common::of_version(&APP, &target).await?;
    let (name, bytes, _) = common::download(&APP, &release).await?;

    // The way back. Not having it does not stop the update: going back will
    // then download it from its release.
    let previous = local("updates/previous")?;
    if common::kept(&APP, &previous, &current).is_none() {
        let kept = match common::of_version(&APP, &current).await {
            Ok(r) => match common::download(&APP, &r).await {
                Ok((n, b, s)) => common::keep_previous(&previous, &n, &b, &s),
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        };
        if let Err(e) = kept {
            crate::log_activity(&format!("update: could not keep the installer of {current}: {e}"));
        }
    }
    common::back_up(&data_dir()?, &local("backups")?, &[], DATA_VERSION, &target)?;
    change(|s| s.previous = Some(current.to_string()))?;
    let installer = common::write_package(&local("updates")?, &name, &bytes)?;
    crate::log_activity(&format!("update: installing {target} over {current}"));
    run_installer(&app, &installer)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackTarget {
    version: String,
    /// The current version, the one that would be left and skipped.
    current: String,
    can_install: bool,
    command: Option<String>,
    /// Whether that version still looks for updates.
    has_updates: bool,
}

/// Where "Go back" leads: the version installed before the last update or,
/// when that is not known, the newest older release with a signed package.
#[tauri::command]
pub async fn rollback_target() -> Result<Option<RollbackTarget>, String> {
    let current = common::current();
    let version = match load().previous().filter(|p| *p < current) {
        Some(p) => p,
        None => match common::newest_before(&APP, &current).await? {
            Some(r) => r.version,
            None => return Ok(None),
        },
    };
    Ok(Some(RollbackTarget {
        command: install_command(&version),
        has_updates: version >= Version::parse(FIRST_WITH_UPDATES).expect("a version"),
        version: version.to_string(),
        current: current.to_string(),
        can_install: can_install(),
    }))
}

/// Opens GitHub's form for a new issue in the browser, filled in with the
/// report of going back to `to`. The person reads it and sends it. Used
/// where Mirryl does not install by itself (Linux); elsewhere `roll_back`
/// opens it.
#[tauri::command]
pub fn report_rollback(to: String, what_failed: String) -> Result<(), String> {
    let to = parse(&to)?;
    open_url(&common::report_url(&APP, &common::current(), &to, &what_failed, &common::os_description()));
    Ok(())
}

/// "Go back": installs the version `to`, from the kept installer or from its
/// release, checked the same as an update, after a copy of the settings; the
/// version left is skipped until a newer one comes out. With `report`, the
/// report form opens once the installer has been checked, so a step back
/// that fails before that never reaches GitHub.
#[tauri::command]
pub async fn roll_back(app: tauri::AppHandle, to: String, report: Option<String>) -> Result<(), String> {
    if !can_install() {
        return Err("This copy of Mirryl cannot install a version by itself.".into());
    }
    let _busy = Busy::take()?;
    let target = parse(&to)?;
    let current = common::current();
    if target >= current {
        return Err(format!("{target} is not older than {current}"));
    }
    let installer = match common::kept(&APP, &local("updates/previous")?, &target) {
        Some(path) => path,
        None => {
            let release = common::of_version(&APP, &target).await?;
            let (name, bytes, _) = common::download(&APP, &release).await?;
            common::write_package(&local("updates")?, &name, &bytes)?
        }
    };
    common::back_up(&data_dir()?, &local("backups")?, &[], DATA_VERSION, &target)?;
    change(|s| {
        s.skip(&current);
        s.previous = None;
    })?;
    crate::log_activity(&format!("update: going back from {current} to {target}"));
    if let Some(what_failed) = report {
        open_url(&common::report_url(&APP, &current, &target, &what_failed, &common::os_description()));
    }
    run_installer(&app, &installer)
}

/// Opens the page of one release. The address is built here from a version,
/// so no page in the window can make Mirryl open anything else.
#[tauri::command]
pub fn open_release_page(version: String) -> Result<(), String> {
    let version = parse(&version)?;
    open_url(&format!("https://github.com/{}/releases/tag/v{version}", APP.repository));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_key_is_a_key() {
        let public: [u8; 32] = hex::decode(APP.public_key.trim()).unwrap().try_into().unwrap();
        ed25519_dalek::VerifyingKey::from_bytes(&public).unwrap();
    }
}
