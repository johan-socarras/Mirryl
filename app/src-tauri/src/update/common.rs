//! The part of updating that does not depend on the app: asking GitHub for
//! releases, reading their notes, downloading a package and checking its
//! signature, keeping the package of the version that was installed before,
//! what the person chose to skip, a copy of their data before each change of
//! version, and the report of a step back.
//!
//! Nothing is installed without the person asking for it, and nothing that
//! was not checked against the key built into the app is ever kept or run.
//!
//! This file is the same in Mirryl and in Everwall; what differs between them
//! is in `App` and in the app's own `update/mod.rs`.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use semver::Version;
use serde::{Deserialize, Serialize};

use super::signing;

/// What tells one app apart from another.
pub struct App {
    /// "Mirryl", "Everwall".
    pub name: &'static str,
    /// Where the releases are: "owner/repository".
    pub repository: &'static str,
    /// What a signature covers before the version: "mirryl-update-v1".
    pub context: &'static str,
    /// The public key of the releases, as hex.
    pub public_key: &'static str,
    /// The name of the package this computer installs for a version, if
    /// there is one for it.
    pub package: fn(&Version) -> String,
}

/// How often a running app looks for a new version.
pub const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// The biggest package that is downloaded.
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;

/// How many copies of the data are kept: one per change of version.
const KEEP_BACKUPS: usize = 2;

/// This program's version.
pub fn current() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("the package version is semver")
}

// ---------------------------------------------------------------- releases

/// A release on GitHub.
#[derive(Debug, Clone)]
pub struct Release {
    pub version: Version,
    pub notes: Notes,
    /// The package for this computer and its signature, when the release has both.
    pub package: Option<(Asset, Asset)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

/// A published release as this app sees it; `None` for drafts, prereleases
/// and tags that are not a version.
fn release(app: &App, r: GitHubRelease) -> Option<Release> {
    if r.draft || r.prerelease {
        return None;
    }
    let version = Version::parse(r.tag_name.trim_start_matches('v')).ok()?;
    let find = |name: &str| {
        r.assets
            .iter()
            .find(|a| a.name == name)
            .map(|a| Asset { name: a.name.clone(), url: a.browser_download_url.clone() })
    };
    let name = (app.package)(&version);
    let package = find(&name).zip(find(&format!("{name}.sig")));
    let notes = parse_notes(r.body.as_deref().unwrap_or(""));
    Some(Release { version, notes, package })
}

/// Whether a release is offered: newer than this program, and not one the
/// person skipped (skipping a version also skips the ones before it).
pub fn worth_offering(version: &Version, current: &Version, skipped: Option<&Version>) -> bool {
    version > current && skipped.is_none_or(|s| version > s)
}

/// Where the releases are asked. `<APP>_UPDATE_API` points at another place
/// that answers the same way, to test a release before it is published; the
/// signature is checked all the same.
fn api(app: &App) -> String {
    std::env::var(format!("{}_UPDATE_API", app.name.to_uppercase()))
        .ok()
        .filter(|u| !u.is_empty())
        .map(|u| u.trim_end_matches('/').to_string())
        .unwrap_or_else(|| format!("https://api.github.com/repos/{}/releases", app.repository))
}

fn client(app: &App, timeout: Duration) -> Result<reqwest::Client, String> {
    // GitHub's certificate is checked against the system's own (Windows'
    // store, or the distribution's): reqwest already links this verifier.
    // What protects an update is its signature, not the connection.
    use rustls_platform_verifier::BuilderVerifierExt;
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("prepare TLS: {e}"))?
        .with_platform_verifier()
        .map_err(|e| format!("prepare TLS: {e}"))?
        .with_no_client_auth();
    reqwest::Client::builder()
        .use_preconfigured_tls(tls)
        .user_agent(format!("{}/{}", app.name.to_lowercase(), env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .timeout(timeout)
        .build()
        .map_err(|e| format!("prepare the HTTP client: {e}"))
}

async fn get_json<T: serde::de::DeserializeOwned>(app: &App, url: &str) -> Result<T, String> {
    let response = client(app, Duration::from_secs(60))?
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| "could not reach GitHub".to_string())?;
    let status = response.status();
    if status.as_u16() == 404 {
        return Err("GitHub has no such release".into());
    }
    if !status.is_success() {
        return Err(format!("GitHub answered {status}"));
    }
    let body = response.bytes().await.map_err(|e| format!("read GitHub's answer: {e}"))?;
    serde_json::from_slice(&body).map_err(|_| "GitHub's answer is not a release".into())
}

/// The newest published release, whatever its version.
pub async fn latest(app: &App) -> Result<Option<Release>, String> {
    let r: GitHubRelease = get_json(app, &format!("{}/latest", api(app))).await?;
    Ok(release(app, r))
}

/// The release of one version.
pub async fn of_version(app: &App, version: &Version) -> Result<Release, String> {
    let r: GitHubRelease = get_json(app, &format!("{}/tags/v{version}", api(app))).await?;
    release(app, r).ok_or_else(|| format!("version {version} is not a published release"))
}

/// The newest release older than `version` that has a signed package for
/// this computer: where to go back to when it is not known which version was
/// installed before.
pub async fn newest_before(app: &App, version: &Version) -> Result<Option<Release>, String> {
    let all: Vec<GitHubRelease> = get_json(app, &format!("{}?per_page=50", api(app))).await?;
    Ok(all
        .into_iter()
        .filter_map(|r| release(app, r))
        .filter(|r| r.version < *version && r.package.is_some())
        .max_by(|a, b| a.version.cmp(&b.version)))
}

/// A release's package, downloaded and checked: its name, its bytes and its
/// signature. Nothing unchecked comes out of here.
pub async fn download(app: &App, release: &Release) -> Result<(String, Vec<u8>, String), String> {
    let (package, sig) = release
        .package
        .as_ref()
        .ok_or_else(|| format!("version {} has no signed package for this computer", release.version))?;
    let http = client(app, Duration::from_secs(30 * 60))?;
    let signature = http
        .get(&sig.url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| "could not download the signature".to_string())?
        .text()
        .await
        .map_err(|_| "could not download the signature".to_string())?;
    let response = http
        .get(&package.url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| format!("could not download version {}", release.version))?;
    if response.content_length().is_some_and(|n| n > MAX_PACKAGE) {
        return Err("the package is larger than one can be".into());
    }
    let bytes = response.bytes().await.map_err(|_| format!("could not download version {}", release.version))?;
    if bytes.len() as u64 > MAX_PACKAGE {
        return Err("the package is larger than one can be".into());
    }
    signing::verify(app.context, app.public_key, &release.version, &bytes, &signature)?;
    Ok((package.name.clone(), bytes.to_vec(), signature.trim().to_string()))
}

// ------------------------------------------------------------------- notes

/// What a release brings, from its notes on GitHub.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Notes {
    pub fixed: Vec<String>,
    pub changed: Vec<String>,
    pub added: Vec<String>,
    /// What comes before the first heading. Other sections (how to install,
    /// requirements) are not shown: they are on the release page.
    pub other: Vec<String>,
}

#[derive(Clone, Copy)]
enum Section {
    Fixed,
    Changed,
    Added,
    /// Before the first heading.
    Other,
    /// Under a heading that is none of the three.
    Skip,
}

fn section_of(heading: &str) -> Section {
    let h = heading.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| h.contains(w));
    // Keep a Changelog's six headings, and the same in Spanish.
    if any(&["fix", "security", "arregl", "correg", "seguridad"]) {
        Section::Fixed
    } else if any(&["add", "new", "añad", "agreg", "nuev"]) {
        Section::Added
    } else if any(&["chang", "remov", "deprecat", "cambi", "quit", "elimin"]) {
        Section::Changed
    } else {
        Section::Skip
    }
}

/// Plain text from a line of Markdown: links keep their text, and emphasis
/// and code marks go. The window shows it as text, never as HTML.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find("](").and_then(|mid| after[mid + 2..].find(')').map(|end| (mid, mid + 2 + end))) {
            Some((mid, end)) => {
                out.push_str(&after[..mid]);
                rest = &after[end + 1..];
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace("__", "").replace('`', "").trim().to_string()
}

/// Reads release notes written with `### Fixed`, `### Changed` and `### Added`
/// headings and one `- ` line per item.
pub fn parse_notes(body: &str) -> Notes {
    const MAX_ITEMS: usize = 40;
    const MAX_ITEM: usize = 400;
    let mut notes = Notes::default();
    let mut section = Section::Other;
    // Whether the last line was an item that a following line continues.
    let mut open = false;
    let mut in_comment = false;
    let mut in_code = false;
    for raw in body.lines() {
        let line = raw.trim();
        if line.starts_with("```") {
            in_code = !in_code;
            open = false;
            continue;
        }
        if in_code {
            continue;
        }
        if in_comment {
            in_comment = !line.contains("-->");
            continue;
        }
        if line.starts_with("<!--") {
            in_comment = !line.contains("-->");
            continue;
        }
        if line.is_empty() {
            open = false;
            continue;
        }
        if line.starts_with('#') {
            section = section_of(line.trim_start_matches('#'));
            open = false;
            continue;
        }
        // GitHub's own line at the end of generated notes.
        if line.contains("Full Changelog") {
            continue;
        }
        let list = match section {
            Section::Fixed => &mut notes.fixed,
            Section::Changed => &mut notes.changed,
            Section::Added => &mut notes.added,
            Section::Other => &mut notes.other,
            Section::Skip => continue,
        };
        let item = ["- ", "* ", "+ "].iter().find_map(|b| line.strip_prefix(b));
        match item {
            Some(text) => {
                if list.len() < MAX_ITEMS {
                    list.push(plain(text));
                    open = true;
                } else {
                    open = false;
                }
            }
            None if open => {
                let last = list.last_mut().expect("an open item");
                last.push(' ');
                last.push_str(&plain(line));
            }
            None => {
                if list.len() < MAX_ITEMS {
                    list.push(plain(line));
                }
            }
        }
        if let Some(last) = list.last_mut() {
            if last.chars().count() > MAX_ITEM {
                *last = last.chars().take(MAX_ITEM).collect::<String>() + "…";
            }
        }
    }
    for list in [&mut notes.fixed, &mut notes.changed, &mut notes.added, &mut notes.other] {
        list.retain(|i| !i.is_empty());
    }
    notes
}

// ------------------------------------------------------------------- state

/// What the app remembers about updating, in `update.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct State {
    /// Whether it looks for new versions at all.
    #[serde(default = "yes")]
    pub check: bool,
    /// The version skipped, by the person or by going back from it: it and
    /// older ones are not offered again.
    #[serde(default)]
    pub skipped: Option<String>,
    /// When it last asked GitHub, in seconds since 1970.
    #[serde(default)]
    pub last_check: Option<u64>,
    /// The version that was installed before the last update: where going
    /// back leads. None after going back, or if it is not known.
    #[serde(default)]
    pub previous: Option<String>,
}

fn yes() -> bool {
    true
}

impl Default for State {
    fn default() -> Self {
        Self { check: true, skipped: None, last_check: None, previous: None }
    }
}

impl State {
    pub fn load(file: &Path) -> Self {
        std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Written whole to a side file first, so a crash never leaves half of it.
    pub fn save(&self, file: &Path) -> Result<(), String> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
        let side = file.with_extension("json.new");
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&side, json).map_err(|e| format!("write {}: {e}", side.display()))?;
        std::fs::rename(&side, file).map_err(|e| format!("write {}: {e}", file.display()))
    }

    pub fn skipped(&self) -> Option<Version> {
        self.skipped.as_deref().and_then(|v| Version::parse(v).ok())
    }

    pub fn previous(&self) -> Option<Version> {
        self.previous.as_deref().and_then(|v| Version::parse(v).ok())
    }

    /// Whether a daily look is due.
    pub fn due(&self) -> bool {
        self.last_check.is_none_or(|at| now().saturating_sub(at) >= CHECK_EVERY.as_secs())
    }

    pub fn checked_now(&mut self) {
        self.last_check = Some(now());
    }

    /// Skips `version` unless a newer one is skipped already.
    pub fn skip(&mut self, version: &Version) {
        if self.skipped().is_none_or(|s| *version > s) {
            self.skipped = Some(version.to_string());
        }
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ------------------------------------------------- the version kept to go back

/// Keeps the checked package of the version installed now in `dir`, with its
/// signature, so going back does not depend on GitHub. Only one is kept.
pub fn keep_previous(dir: &Path, name: &str, bytes: &[u8], signature: &str) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    std::fs::write(dir.join(name), bytes).map_err(|e| format!("keep {name}: {e}"))?;
    std::fs::write(dir.join(format!("{name}.sig")), signature).map_err(|e| format!("keep {name}.sig: {e}"))
}

/// The kept package of `version`, checked again now: whatever is on the disk
/// could have been changed since it was kept.
pub fn kept(app: &App, dir: &Path, version: &Version) -> Option<PathBuf> {
    let name = (app.package)(version);
    let path = dir.join(&name);
    let bytes = std::fs::read(&path).ok()?;
    let signature = std::fs::read_to_string(dir.join(format!("{name}.sig"))).ok()?;
    signing::verify(app.context, app.public_key, version, &bytes, &signature).ok()?;
    Some(path)
}

/// Writes a checked package where it will be run from, replacing what was there.
pub fn write_package(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let path = dir.join(name);
    std::fs::write(&path, bytes).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(path)
}

// --------------------------------------------------------------------- data

/// The file in the data folder that says which shape of the data is in it.
const DATA_VERSION_FILE: &str = "data-version";

fn read_data_version(dir: &Path) -> Option<u32> {
    std::fs::read_to_string(dir.join(DATA_VERSION_FILE)).ok()?.trim().parse().ok()
}

/// The files of the data folder that are copied: the files at its top, the
/// settings, and none of its folders (caches, logs).
fn data_files(dir: &Path, skip: &[&str]) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| !skip.contains(&n)))
        .collect()
}

/// Copies the person's data before a change of version, to
/// `backups/<when>-before-<version>`, and keeps the last two copies.
pub fn back_up(data: &Path, backups: &Path, skip: &[&str], data_version: u32, to: &Version) -> Result<PathBuf, String> {
    let copy = backups.join(format!("{}-before-{to}", now()));
    std::fs::create_dir_all(&copy).map_err(|e| format!("create {}: {e}", copy.display()))?;
    for file in data_files(data, skip) {
        let name = file.file_name().expect("a file has a name");
        std::fs::copy(&file, copy.join(name)).map_err(|e| format!("copy {}: {e}", file.display()))?;
    }
    std::fs::write(copy.join(DATA_VERSION_FILE), read_data_version(data).unwrap_or(data_version).to_string())
        .map_err(|e| format!("write {}: {e}", copy.display()))?;
    let mut all: Vec<PathBuf> = std::fs::read_dir(backups)
        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    all.sort();
    while all.len() > KEEP_BACKUPS {
        let _ = std::fs::remove_dir_all(all.remove(0));
    }
    Ok(copy)
}

/// What happened to the data when this version started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataCheck {
    /// The data is in a shape this version reads.
    Fine,
    /// A newer version left the data in a shape this one cannot read, and it
    /// was put back as it was before that version was installed. Holds when
    /// that copy was made, in seconds since 1970.
    Restored(u64),
    /// The same, but there was no copy to put back: the data was left alone.
    Unreadable,
}

/// Run when the app starts, before it reads its data. The rule for the code
/// is that a new version only ever adds to the data, so an older one still
/// reads it; when that cannot be, the new version raises `data_version`, and
/// an older one that finds a number above its own puts back the copy made
/// before the newer one was installed.
pub fn check_data(data: &Path, backups: &Path, data_version: u32) -> DataCheck {
    match read_data_version(data) {
        Some(found) if found > data_version => {
            let mut copies: Vec<PathBuf> = std::fs::read_dir(backups)
                .map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect())
                .unwrap_or_default();
            copies.sort();
            let Some(copy) = copies.into_iter().rev().find(|c| read_data_version(c).is_some_and(|v| v <= data_version))
            else {
                return DataCheck::Unreadable;
            };
            for file in data_files(&copy, &[]) {
                let name = file.file_name().expect("a file has a name");
                if std::fs::copy(&file, data.join(name)).is_err() {
                    return DataCheck::Unreadable;
                }
            }
            let when = copy
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.split('-').next())
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
            DataCheck::Restored(when)
        }
        Some(found) if found == data_version => DataCheck::Fine,
        _ => {
            let _ = std::fs::create_dir_all(data);
            let _ = std::fs::write(data.join(DATA_VERSION_FILE), data_version.to_string());
            DataCheck::Fine
        }
    }
}

// ------------------------------------------------------------------ report

/// The system, for a report: its name and version, and nothing about the
/// person or the computer.
pub fn os_description() -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let ver = std::process::Command::new("cmd")
            .args(["/c", "ver"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        windows_name(&ver)
    }
    #[cfg(not(windows))]
    {
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        let name = release
            .lines()
            .find_map(|l| l.strip_prefix("PRETTY_NAME="))
            .map(|v| v.trim_matches('"').to_string())
            .unwrap_or_else(|| "Linux".into());
        format!("{name}, {}", std::env::consts::ARCH)
    }
}

/// "Windows 11 (build 26100)" from what `ver` prints.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_name(ver: &str) -> String {
    let build = ver
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|p| p.starts_with("10.0."))
        .and_then(|p| p.split('.').nth(2))
        .and_then(|b| b.parse::<u32>().ok());
    match build {
        Some(b) if b >= 22000 => format!("Windows 11 (build {b}), {}", std::env::consts::ARCH),
        Some(b) => format!("Windows 10 (build {b}), {}", std::env::consts::ARCH),
        None => format!("Windows, {}", std::env::consts::ARCH),
    }
}

/// The address of GitHub's form for a new issue, filled in with the report
/// of a step back. The person sees it in their browser and sends it
/// themselves: the app holds no token and sends nothing.
pub fn report_url(app: &App, from: &Version, to: &Version, what_failed: &str, os: &str) -> String {
    const MAX_TEXT: usize = 4000;
    let text: String = what_failed.trim().chars().take(MAX_TEXT).collect();
    let title = format!("Rollback from {from} to {to}");
    let what = if text.is_empty() { "(no description)".to_string() } else { text };
    let body = format!(
        "**What went wrong in {from}**\n\n{what}\n\n---\n\
         Went back from {from} to {to} from inside {name}.\n\n\
         - From: {from}\n- To: {to}\n- System: {os}\n",
        name = app.name
    );
    format!(
        "https://github.com/{}/issues/new?labels=rollback&title={}&body={}",
        app.repository,
        percent_encode(&title),
        percent_encode(&body)
    )
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App {
            name: "Test",
            repository: "owner/Test",
            context: "test-update-v1",
            public_key: "00",
            package: |v| format!("Test_{v}_setup.exe"),
        }
    }

    /// A stand-in for GitHub on 127.0.0.1: releases 1.2.1 (newest), 1.2.0,
    /// 1.1.0 (no signature) and 1.3.0-bad (a signature of other bytes), and
    /// their files. Answers every request on its own thread until the test ends.
    fn fake_github(secret: &[u8; 32]) -> String {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let files = base.clone();
        let secret = *secret;
        let release = move |tag: &str, signed: bool| {
            let v = tag.trim_start_matches('v');
            let mut assets = vec![format!(
                r#"{{"name":"Test_{v}_setup.exe","browser_download_url":"{files}/files/Test_{v}_setup.exe"}}"#
            )];
            if signed {
                assets.push(format!(
                    r#"{{"name":"Test_{v}_setup.exe.sig","browser_download_url":"{files}/files/Test_{v}_setup.exe.sig"}}"#
                ));
            }
            format!(
                r####"{{"tag_name":"{tag}","html_url":"x","draft":false,"prerelease":false,"body":"### Fixed\n- Fixed in {v}\n\n## Install\n- not shown","assets":[{}]}}"####,
                assets.join(",")
            )
        };
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut line = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                reader.read_line(&mut line).unwrap();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) <= 2 {
                        break;
                    }
                }
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                let package = |v: &str| format!("the package of {v}").into_bytes();
                let (status, body): (&str, Vec<u8>) = match path.as_str() {
                    "/releases/latest" | "/releases/tags/v1.2.1" => ("200 OK", release("v1.2.1", true).into_bytes()),
                    "/releases/tags/v1.2.0" => ("200 OK", release("v1.2.0", true).into_bytes()),
                    "/releases/tags/v1.3.0" => ("200 OK", release("v1.3.0", true).into_bytes()),
                    "/releases?per_page=50" => (
                        "200 OK",
                        format!("[{},{},{}]", release("v1.2.1", true), release("v1.2.0", true), release("v1.1.0", false))
                            .into_bytes(),
                    ),
                    p if p.starts_with("/files/Test_") && p.ends_with(".sig") => {
                        let v = p.trim_start_matches("/files/Test_").trim_end_matches("_setup.exe.sig");
                        let signed_bytes = if v == "1.3.0" { b"other bytes".to_vec() } else { package(v) };
                        ("200 OK", signing::sign("test-update-v1", &secret, &Version::parse(v).unwrap(), &signed_bytes).into_bytes())
                    }
                    p if p.starts_with("/files/Test_") => {
                        ("200 OK", package(p.trim_start_matches("/files/Test_").trim_end_matches("_setup.exe")))
                    }
                    _ => ("404 Not Found", b"{}".to_vec()),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(&body);
            }
        });
        base
    }

    #[test]
    fn releases_are_asked_downloaded_and_checked() {
        let secret = [42u8; 32];
        let base = fake_github(&secret);
        // Only this test sets it, so tests running at the same time do not race.
        std::env::set_var("TEST_UPDATE_API", format!("{base}/releases"));
        let app = App { public_key: Box::leak(signing::public_key_of(&secret).into_boxed_str()), ..app() };
        let v = |s: &str| Version::parse(s).unwrap();
        tauri::async_runtime::block_on(async {
            let newest = latest(&app).await.unwrap().unwrap();
            assert_eq!(newest.version, v("1.2.1"));
            assert_eq!(newest.notes.fixed, vec!["Fixed in 1.2.1"]);
            assert!(newest.notes.other.is_empty(), "the Install section is not shown");
            let (name, bytes, _) = download(&app, &newest).await.unwrap();
            assert_eq!((name.as_str(), bytes.as_slice()), ("Test_1.2.1_setup.exe", b"the package of 1.2.1".as_slice()));

            // Going back: the newest older release with a signed package.
            let before = newest_before(&app, &v("1.2.1")).await.unwrap().unwrap();
            assert_eq!(before.version, v("1.2.0"));
            assert!(download(&app, &before).await.is_ok());
            assert!(newest_before(&app, &v("1.2.0")).await.unwrap().is_none(), "1.1.0 has no signature");

            // A signature of other bytes, or of another version, is refused.
            let bad = of_version(&app, &v("1.3.0")).await.unwrap();
            assert!(download(&app, &bad).await.unwrap_err().contains("not signed"));
            let mut renamed = of_version(&app, &v("1.2.0")).await.unwrap();
            renamed.version = v("1.2.2");
            assert!(download(&app, &renamed).await.is_err());
            assert!(of_version(&app, &v("9.9.9")).await.is_err());

            // The kept package is checked again when it is used.
            let dir = std::env::temp_dir().join(format!("update-kept-test-{}", now()));
            let (n, b, s) = download(&app, &before).await.unwrap();
            keep_previous(&dir, &n, &b, &s).unwrap();
            assert!(kept(&app, &dir, &v("1.2.0")).is_some());
            std::fs::write(dir.join(&n), b"changed on the disk").unwrap();
            assert!(kept(&app, &dir, &v("1.2.0")).is_none());
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    fn github(tag: &str, assets: &[&str]) -> GitHubRelease {
        GitHubRelease {
            tag_name: tag.into(),
            body: Some("### Fixed\n- one".into()),
            draft: false,
            prerelease: false,
            assets: assets
                .iter()
                .map(|n| GitHubAsset { name: n.to_string(), browser_download_url: format!("https://example.test/{n}") })
                .collect(),
        }
    }

    #[test]
    fn a_release_needs_its_package_and_its_signature() {
        let app = app();
        let r = release(&app, github("v1.2.1", &["Test_1.2.1_setup.exe", "Test_1.2.1_setup.exe.sig", "other.deb"])).unwrap();
        assert_eq!(r.version, Version::parse("1.2.1").unwrap());
        let (p, s) = r.package.unwrap();
        assert_eq!((p.name.as_str(), s.name.as_str()), ("Test_1.2.1_setup.exe", "Test_1.2.1_setup.exe.sig"));
        assert!(release(&app, github("v1.2.1", &["Test_1.2.1_setup.exe"])).unwrap().package.is_none());
        assert!(release(&app, github("not-a-version", &[])).is_none());
        let mut pre = github("v1.3.0", &[]);
        pre.prerelease = true;
        assert!(release(&app, pre).is_none());
    }

    #[test]
    fn only_newer_versions_that_were_not_skipped_are_offered() {
        let v = |s: &str| Version::parse(s).unwrap();
        assert!(worth_offering(&v("1.2.1"), &v("1.2.0"), None));
        assert!(!worth_offering(&v("1.2.0"), &v("1.2.0"), None));
        assert!(!worth_offering(&v("1.1.9"), &v("1.2.0"), None));
        // Went back from 1.2.1: it is not offered again, a newer one is.
        assert!(!worth_offering(&v("1.2.1"), &v("1.2.0"), Some(&v("1.2.1"))));
        assert!(worth_offering(&v("1.2.2"), &v("1.2.0"), Some(&v("1.2.1"))));
    }

    #[test]
    fn skipping_never_lowers_what_is_skipped() {
        let mut s = State::default();
        s.skip(&Version::parse("1.2.1").unwrap());
        s.skip(&Version::parse("1.2.0").unwrap());
        assert_eq!(s.skipped.as_deref(), Some("1.2.1"));
    }

    #[test]
    fn notes_are_read_by_heading() {
        let body = "Intro line\n\n### Fixed\n- A crash when **two** phones connect\n  at once\n* Second fix\n\n\
                    ## Changed\n- The [guide](https://x.test) is shorter\n\n### Added\n- `Dark` theme\n\n\
                    ### Security\n- Safer pairing\n\n### Removed\n- Old menu\n\n<!-- hidden\nstill hidden -->\n\
                    ## Install\n\n```powershell\n- irm x | iex\n```\nRun it.\n\n\
                    **Full Changelog**: https://github.com/a/b/compare/v1...v2\n";
        let n = parse_notes(body);
        assert_eq!(n.fixed, vec!["A crash when two phones connect at once", "Second fix", "Safer pairing"]);
        assert_eq!(n.changed, vec!["The guide is shorter", "Old menu"]);
        assert_eq!(n.added, vec!["Dark theme"]);
        assert_eq!(n.other, vec!["Intro line"]);
        assert_eq!(parse_notes(""), Notes::default());
    }

    #[test]
    fn the_report_carries_versions_system_and_text_only() {
        let v = |s: &str| Version::parse(s).unwrap();
        let url = report_url(&app(), &v("1.2.1"), &v("1.2.0"), "It froze & crashed", "Windows 11 (build 26100), x86_64");
        assert!(url.starts_with("https://github.com/owner/Test/issues/new?labels=rollback&title=Rollback%20from%201.2.1%20to%201.2.0&body="));
        assert!(url.contains("It%20froze%20%26%20crashed"));
        assert!(url.contains("Windows%2011"));
        assert!(report_url(&app(), &v("1.2.1"), &v("1.2.0"), "  ", "x").contains("%28no%20description%29"));
    }

    #[test]
    fn windows_is_named_by_its_build() {
        assert_eq!(windows_name("\r\nMicrosoft Windows [Version 10.0.26100.2605]\r\n"), format!("Windows 11 (build 26100), {}", std::env::consts::ARCH));
        assert_eq!(windows_name("Microsoft Windows [Version 10.0.19045.1]"), format!("Windows 10 (build 19045), {}", std::env::consts::ARCH));
        assert_eq!(windows_name(""), format!("Windows, {}", std::env::consts::ARCH));
    }

    #[test]
    fn data_from_a_newer_shape_is_put_back_from_the_copy() {
        let root = std::env::temp_dir().join(format!("update-core-test-{}", now()));
        let data = root.join("data");
        let backups = root.join("backups");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("settings.json"), "old").unwrap();
        std::fs::create_dir_all(data.join("cache")).unwrap();
        assert_eq!(check_data(&data, &backups, 1), DataCheck::Fine);
        // Updating to a version whose data is shape 2: copied first.
        back_up(&data, &backups, &[], 1, &Version::parse("2.0.0").unwrap()).unwrap();
        std::fs::write(data.join("settings.json"), "new shape").unwrap();
        std::fs::write(data.join(DATA_VERSION_FILE), "2").unwrap();
        // The newer version itself is fine with it; going back puts the copy back.
        assert_eq!(check_data(&data, &backups, 2), DataCheck::Fine);
        assert!(matches!(check_data(&data, &backups, 1), DataCheck::Restored(_)));
        assert_eq!(std::fs::read_to_string(data.join("settings.json")).unwrap(), "old");
        assert_eq!(read_data_version(&data), Some(1));
        // Only two copies are kept.
        for v in ["2.0.1", "2.0.2", "2.0.3"] {
            std::thread::sleep(Duration::from_millis(1100));
            back_up(&data, &backups, &[], 1, &Version::parse(v).unwrap()).unwrap();
        }
        assert_eq!(std::fs::read_dir(&backups).unwrap().count(), KEEP_BACKUPS);
        let _ = std::fs::remove_dir_all(&root);
    }
}
