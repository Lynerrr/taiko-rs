//! Self-update from the rolling GitHub releases: `latest` from `worktree-taiko-client` and
//! `dev-build` from `dev`. Switching channels installs the other channel's build.
//!
//! A build knows the commit it was built from (`GITHUB_SHA`, set by GitHub Actions) and the
//! release says which commit it was built from, so different = newer. Local builds have no
//! commit and never update themselves. Installing downloads this platform's archive, unpacks the
//! binary next to the running one and swaps it in: Linux and macOS (where the binary is the one
//! inside the .app, and the rest of the app stays as it is) rename over the running file; Windows
//! can't overwrite a running exe but can rename it, so the old one becomes `taiko-rs.exe.old`
//! (deleted on the next start). Then the game restarts itself.
//!
//! A build found by the check at launch installs by itself. One found later (a game left running,
//! a switched channel) waits for the player, with a badge: it would otherwise restart the game
//! under them.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The commit this binary was built from (CI builds only).
pub const BUILD: Option<&str> = option_env!("GITHUB_SHA");
const REPO: &str = match option_env!("GITHUB_REPOSITORY") {
    Some(r) => r,
    None => "taiko-rs/taiko-rs",
};
/// The channel this binary was built for (`TAIKO_CHANNEL` in CI). Tests always see Stable, so
/// what they draw doesn't depend on which channel's release job runs them.
pub const BUILD_CHANNEL: Channel = match option_env!("TAIKO_CHANNEL") {
    _ if cfg!(test) => Channel::Stable,
    // (`str` can't be matched in a const.)
    Some(c) if matches!(c.as_bytes(), [b'd', b'e', b'v']) => Channel::Dev,
    _ => Channel::Stable,
};
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
#[cfg(not(windows))]
const MAX_TAR_BYTES: u64 = 512 << 20;
const USER_AGENT: &str = concat!("taiko-rs/", env!("CARGO_PKG_VERSION"), " (updater)");
/// Self-hosted release mirrors tried before GitHub API/Releases, so players whose ISP blocks
/// GitHub (or who hit GitHub's unauthenticated API rate limit) still update reliably:
/// 1. `dl.auneu.space` — PL VPS behind Cloudflare CDN.
/// 2. `dl-kz.auneu.space:8444` — KZ mirror directly (bypasses Cloudflare blocks too).
const MIRRORS: &[&str] = &["https://dl.auneu.space", "https://dl-kz.auneu.space:8444"];
const MIRROR_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(windows)]
const ASSET: &str = "taiko-rs-windows-x64.zip";
#[cfg(target_os = "macos")]
const ASSET: &str = "taiko-rs-macos.tar.gz";
#[cfg(not(any(windows, target_os = "macos")))]
const ASSET: &str = "taiko-rs-linux-x64.tar.gz";
/// Where the binary is in that archive.
#[cfg(target_os = "macos")]
const ARCHIVED_BINARY: &str = "taiko-rs.app/Contents/MacOS/taiko-rs";
#[cfg(not(any(windows, target_os = "macos")))]
const ARCHIVED_BINARY: &str = "taiko-rs/taiko-rs";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Channel {
    Stable,
    Dev,
}

impl Channel {
    pub fn name(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Dev => "dev",
        }
    }

    /// The branch its builds come from.
    pub fn branch(self) -> &'static str {
        match self {
            Channel::Stable => "worktree-taiko-client",
            Channel::Dev => "dev",
        }
    }

    /// The release it's published as. Not "dev": a tag named like the `dev` branch made
    /// `git fetch origin dev` and `git log dev` pick the tag instead of the branch.
    fn tag(self) -> &'static str {
        match self {
            Channel::Stable => "latest",
            Channel::Dev => "dev-build",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// A local build, or checking is turned off.
    Off,
    Checking,
    UpToDate,
    /// A newer build (or the other channel's): its commit, what it's called (`release_name`),
    /// the archive's URLs (tried in order) and size.
    Available {
        commit: String,
        name: String,
        urls: Vec<String>,
        size: u64,
    },
    Downloading,
    /// Swapped in: restart into it.
    Installed,
    Failed(String),
}

pub struct Updater {
    status: Arc<Mutex<Status>>,
    /// The channel checked and installed from.
    channel: Arc<Mutex<Channel>>,
    /// Download progress: bytes so far and in total.
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    /// When the last check started (startup counts, checked or not).
    last_check: Mutex<std::time::Instant>,
    /// The check at launch hasn't settled yet: what it finds installs by itself.
    at_launch: AtomicBool,
}

/// Short form of a commit hash for display.
pub fn short(commit: &str) -> &str {
    &commit[..commit.len().min(7)]
}

/// This build as players know it (`version_label`); None for a local build.
pub fn this_build() -> Option<String> {
    BUILD.map(|commit| version_label(env!("CARGO_PKG_VERSION"), BUILD_CHANNEL, commit))
}

/// What a CI build of `version` (Cargo.toml's) from `commit` for `channel` is called: the
/// version for a stable build (`1.0.0`), with `-dev` and the commit for a test build, which
/// several builds of the same version are (`1.0.0-dev (abc1234)`). The release notes'
/// `Version:` line says the same (release.yml).
pub fn version_label(version: &str, channel: Channel, commit: &str) -> String {
    match channel {
        Channel::Stable => version.to_string(),
        Channel::Dev => format!("{version}-dev ({})", short(commit)),
    }
}

/// What a release is called (its notes' `Version:` line, release.yml), else, for one published
/// before versions were named, its commit's short form.
fn release_name(notes: &str, commit: &str) -> String {
    notes
        .lines()
        .find_map(|line| line.trim().strip_prefix("Version:"))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map_or_else(|| short(commit).to_string(), str::to_string)
}

impl Updater {
    /// Checks for a newer build in the background when `check` (and this is a CI build).
    pub fn new(check: bool) -> Updater {
        let u = Updater {
            status: Arc::new(Mutex::new(Status::Off)),
            channel: Arc::new(Mutex::new(BUILD_CHANNEL)),
            done: Arc::default(),
            total: Arc::default(),
            last_check: Mutex::new(std::time::Instant::now()),
            at_launch: AtomicBool::new(false),
        };
        // An APK can't replace itself; Android installs updates. Local builds have no commit and
        // never update themselves.
        if check && BUILD.is_some() && !cfg!(target_os = "android") {
            u.at_launch.store(true, Ordering::Relaxed);
            u.check();
        }
        u
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    /// Download progress 0..1 while downloading.
    pub fn progress(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed).max(1);
        (self.done.load(Ordering::Relaxed) as f32 / total as f32).min(1.0)
    }

    /// Bytes downloaded so far and total archive size (0 when unknown).
    pub fn bytes(&self) -> (u64, u64) {
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    /// True while the launch-time update check can still auto-install before entering the game.
    pub fn is_at_launch(&self) -> bool {
        self.at_launch.load(Ordering::Relaxed)
    }

    /// Drops the launch-time auto-install (e.g. player skipped or the startup check timed out).
    /// Any update found later stays on the corner badge until the player chooses to restart.
    pub fn cancel_launch_install(&self) {
        self.at_launch.store(false, Ordering::Relaxed);
    }

    pub fn channel(&self) -> Channel {
        *self.channel.lock().unwrap()
    }

    /// Switches to `channel` and looks for its build (unless one is being installed).
    pub fn set_channel(&self, channel: Channel) {
        if matches!(self.status(), Status::Downloading | Status::Installed) {
            return;
        }
        *self.channel.lock().unwrap() = channel;
        // Picking a channel only looks: installing it stays the player's call.
        self.at_launch.store(false, Ordering::Relaxed);
        if matches!(self.status(), Status::Checking) {
            // The check under way is for the other channel; let it know it's stale.
            *self.status.lock().unwrap() = Status::Off;
        }
        self.check();
    }

    /// Checks again once `every` has passed since the last check, so a game left running hears
    /// about newer builds. An update already found stays as it is (a failed look must not hide
    /// its badge).
    pub fn check_every(&self, every: Duration) {
        let found = matches!(self.status(), Status::Available { .. });
        if cfg!(target_os = "android") || found || self.last_check.lock().unwrap().elapsed() < every
        {
            return;
        }
        self.check();
    }

    pub fn check(&self) {
        let Some(build) = BUILD else { return };
        if matches!(
            self.status(),
            Status::Checking | Status::Downloading | Status::Installed
        ) {
            return;
        }
        *self.last_check.lock().unwrap() = std::time::Instant::now();
        *self.status.lock().unwrap() = Status::Checking;
        let (status, current) = (self.status.clone(), self.channel.clone());
        let channel = self.channel();
        std::thread::spawn(move || {
            let result = release(channel).map(|(commit, name, urls, size)| {
                if commit == build && channel == BUILD_CHANNEL {
                    Status::UpToDate
                } else {
                    Status::Available {
                        commit,
                        name,
                        urls,
                        size,
                    }
                }
            });
            let mut status = status.lock().unwrap();
            // The channel was switched meanwhile: that check reports instead.
            if *current.lock().unwrap() != channel {
                return;
            }
            *status = result.unwrap_or_else(|e| {
                eprintln!("update check: {e}");
                Status::Failed(e)
            });
        });
    }

    /// Starts installing what the check at launch found: what it's called, once, when it found one.
    /// Call every frame the game could take it.
    pub fn install_at_launch(&self) -> Option<String> {
        if !self.at_launch.load(Ordering::Relaxed) {
            return None;
        }
        let status = self.status();
        if status == Status::Checking {
            return None;
        }
        self.at_launch.store(false, Ordering::Relaxed);
        let Status::Available { name, .. } = status else {
            return None;
        };
        self.install();
        Some(name)
    }

    /// Downloads and swaps in the available build. Status goes to `Installed` (then call
    /// `restart`) or `Failed`.
    pub fn install(&self) {
        let Status::Available {
            urls, size, commit, ..
        } = self.status()
        else {
            return;
        };
        *self.status.lock().unwrap() = Status::Downloading;
        self.done.store(0, Ordering::Relaxed);
        self.total.store(size, Ordering::Relaxed);
        let (status, done, total) = (self.status.clone(), self.done.clone(), self.total.clone());
        std::thread::spawn(move || {
            let result = install(&urls, &commit, &done, &total);
            *status.lock().unwrap() = match result {
                Ok(()) => Status::Installed,
                Err(e) => {
                    eprintln!("update: {e}");
                    Status::Failed(e)
                }
            };
        });
    }

    #[cfg(test)]
    pub(crate) fn set_test_state(&self, status: Status, at_launch: bool, done: u64, total: u64) {
        *self.status.lock().unwrap() = status;
        self.at_launch.store(at_launch, Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }
}

/// The running binary's path, looked up once at startup: after the swap, Linux reports the
/// running file as deleted.
fn exe_path() -> Result<PathBuf, String> {
    static EXE: std::sync::OnceLock<Result<PathBuf, String>> = std::sync::OnceLock::new();
    EXE.get_or_init(|| {
        std::env::current_exe()
            .and_then(|p| p.canonicalize())
            .map_err(|e| format!("where am I: {e}"))
    })
    .clone()
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    exe.with_file_name(name)
}

/// Removes what an update leaves behind (the replaced exe on Windows, half-done downloads).
/// Call at startup.
pub fn cleanup() {
    let Ok(exe) = exe_path() else { return };
    for suffix in [".old", ".new", ".download"] {
        let _ = std::fs::remove_file(sibling(&exe, suffix));
    }
}

/// Builds the command-line arguments for a relaunch, deduplicating `--skip-splash`.
fn restart_args(
    args: impl IntoIterator<Item = std::ffi::OsString>,
    skip_splash: bool,
) -> Vec<std::ffi::OsString> {
    let mut out: Vec<std::ffi::OsString> =
        args.into_iter().filter(|a| a != "--skip-splash").collect();
    if skip_splash {
        out.push("--skip-splash".into());
    }
    out
}

/// Starts the (new) binary with the same arguments (plus `--skip-splash` when restarting from
/// inside an already-running session). The caller then quits.
pub fn restart(skip_splash: bool) -> Result<(), String> {
    let exe = exe_path()?;
    crate::offline::command(&exe)
        .args(restart_args(std::env::args_os().skip(1), skip_splash))
        .spawn()
        .map_err(|e| format!("restart: {e}"))?;
    Ok(())
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(timeout))
        .build()
        .into()
}

/// A GitHub API call about the repository (`path` after `repos/<repo>/`): the JSON it returns.
pub fn api_get(path: &str) -> Result<String, String> {
    crate::offline::internet()?;
    let url = format!("https://api.github.com/repos/{REPO}/{path}");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    agent
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())
}

#[derive(serde::Deserialize)]
struct MirrorAsset {
    path: String,
    size: u64,
}

#[derive(serde::Deserialize)]
struct MirrorManifest {
    commit: String,
    name: String,
    assets: std::collections::HashMap<String, MirrorAsset>,
}

/// Parses a mirror's `<tag>.json` manifest and builds the ordered download URL list:
/// responding mirror first, remaining mirrors next, GitHub release download URL last.
fn parse_mirror_manifest(
    text: &str,
    primary_mirror: &str,
    mirrors: &[&str],
    channel: Channel,
) -> Result<(String, String, Vec<String>, u64), String> {
    let manifest: MirrorManifest =
        serde_json::from_str(text).map_err(|e| format!("mirror manifest: {e}"))?;
    if manifest.commit.is_empty() {
        return Err("mirror manifest: empty commit".into());
    }
    let asset = manifest
        .assets
        .get(ASSET)
        .ok_or_else(|| format!("no {ASSET} in mirror {} manifest", channel.name()))?;
    let rel_path = asset.path.trim_start_matches('/');
    if rel_path.is_empty() || rel_path.contains("..") || rel_path.contains("://") {
        return Err(format!(
            "mirror manifest: invalid asset path {:?}",
            asset.path
        ));
    }
    let mut urls = Vec::with_capacity(mirrors.len() + 1);
    let push_mirror = |urls: &mut Vec<String>, base: &str| {
        let u = format!("{}/{}", base.trim_end_matches('/'), rel_path);
        if !urls.contains(&u) {
            urls.push(u);
        }
    };
    push_mirror(&mut urls, primary_mirror);
    for &m in mirrors {
        push_mirror(&mut urls, m);
    }
    urls.push(format!(
        "https://github.com/{REPO}/releases/download/{}/{ASSET}",
        channel.tag()
    ));
    let name = if manifest.name.trim().is_empty() {
        short(&manifest.commit).to_string()
    } else {
        manifest.name
    };
    Ok((manifest.commit, name, urls, asset.size))
}

fn release_from_mirror(
    mirror: &str,
    channel: Channel,
) -> Result<(String, String, Vec<String>, u64), String> {
    let url = format!("{}/{}.json", mirror.trim_end_matches('/'), channel.tag());
    let text = agent(MIRROR_CHECK_TIMEOUT)
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/json")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    parse_mirror_manifest(&text, mirror, MIRRORS, channel)
}

fn release_from_github(channel: Channel) -> Result<(String, String, Vec<String>, u64), String> {
    #[derive(serde::Deserialize)]
    struct Asset {
        name: String,
        browser_download_url: String,
        url: String,
        size: u64,
    }
    #[derive(serde::Deserialize)]
    struct Release {
        target_commitish: String,
        #[serde(default)]
        body: Option<String>,
        assets: Vec<Asset>,
    }
    let url = format!(
        "https://api.github.com/repos/{REPO}/releases/tags/{}",
        channel.tag()
    );
    let text = agent(Duration::from_secs(15))
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let release: Release = serde_json::from_str(&text).map_err(|e| format!("release: {e}"))?;
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == ASSET)
        .ok_or_else(|| format!("no {ASSET} in the {} release", channel.name()))?;
    let name = release_name(
        release.body.as_deref().unwrap_or(""),
        &release.target_commitish,
    );
    Ok((
        release.target_commitish,
        name,
        vec![asset.browser_download_url, asset.url],
        asset.size,
    ))
}

/// The channel's release: its commit, what it's called (`release_name`) and this platform's
/// archive (URLs, size).
///
/// Tries self-hosted mirrors (`MIRRORS`) first so players without GitHub API access still receive
/// updates, then falls back to the GitHub Releases API.
fn release(channel: Channel) -> Result<(String, String, Vec<String>, u64), String> {
    crate::offline::internet()?;
    for &mirror in MIRRORS {
        match release_from_mirror(mirror, channel) {
            Ok(found) => return Ok(found),
            Err(e) => eprintln!("update mirror {mirror}: {e}"),
        }
    }
    release_from_github(channel)
}

/// Tries `attempt` on each URL in turn, twice round, until one works: the first error that
/// isn't followed by a success is the one reported.
fn first_working<T>(
    urls: &[String],
    mut attempt: impl FnMut(&str) -> Result<T, String>,
) -> Result<T, String> {
    let mut first_error = None;
    for round in 0..2 {
        if round > 0 {
            std::thread::sleep(RETRY_PAUSE);
        }
        for url in urls {
            match attempt(url) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    eprintln!("update: {url}: {e}");
                    first_error.get_or_insert(e);
                }
            }
        }
    }
    Err(first_error.unwrap_or_else(|| "the release has no download link".into()))
}

#[cfg(not(test))]
const RETRY_PAUSE: Duration = Duration::from_secs(3);
#[cfg(test)]
const RETRY_PAUSE: Duration = Duration::ZERO;

fn install(
    urls: &[String],
    commit: &str,
    done: &AtomicU64,
    total: &AtomicU64,
) -> Result<(), String> {
    let exe = exe_path()?;
    let download = sibling(&exe, ".download");
    let new = sibling(&exe, ".new");
    let result = (|| {
        first_working(urls, |url| {
            // A failed attempt may have counted some bytes already.
            done.store(0, Ordering::Relaxed);
            fetch(url, &download, done, total, DOWNLOAD_TIMEOUT)
        })?;
        let binary = unpack(&download)?;
        if binary.len() < 1 << 20 {
            return Err("the downloaded binary looks broken".into());
        }
        // Right after a release is published, GitHub's caches can hand out the release of one
        // build and the archive of another. Swapping that in restarts into a build that finds
        // the update again, over and over; refuse it, the next check tries again.
        if !built_from(&binary, commit) {
            return Err(format!(
                "the download isn't build {} yet; try again in a few minutes",
                short(commit)
            ));
        }
        write_executable(&new, &binary)?;
        swap(&exe, &new)
    })();
    let _ = std::fs::remove_file(&download);
    let _ = std::fs::remove_file(&new);
    result
}

fn fetch(
    url: &str,
    path: &Path,
    done: &AtomicU64,
    total: &AtomicU64,
    timeout: Duration,
) -> Result<(), String> {
    crate::offline::url(url)?;
    let mut response = agent(timeout)
        .get(url)
        .header("User-Agent", USER_AGENT)
        // The API's link answers with JSON about the file without this; the download link
        // doesn't mind it.
        .header("Accept", "application/octet-stream")
        .call()
        .map_err(|e| e.to_string())?;
    let body = response.body_mut();
    if let Some(len) = body.content_length() {
        total.store(len, Ordering::Relaxed);
    }
    let mut reader = body.with_config().limit(256 << 20).reader();
    let mut file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
    file.flush().map_err(|e| e.to_string())
}

/// The game binary out of the release archive.
#[cfg(windows)]
fn unpack(archive: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut entry = zip
        .by_name("taiko-rs.exe")
        .map_err(|e| format!("taiko-rs.exe: {e}"))?;
    let mut out = Vec::new();
    entry.read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The game binary out of the release archive (a gzipped tar).
#[cfg(not(windows))]
fn unpack(archive: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let tar = gunzip(file, MAX_TAR_BYTES)?;
    tar_file(&tar, ARCHIVED_BINARY).ok_or_else(|| format!("{ARCHIVED_BINARY} not in the archive"))
}

#[cfg(any(test, not(windows)))]
fn gunzip(input: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(input)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("gzip: {e}"))?;
    if bytes.len() as u64 > limit {
        return Err("gzip: archive exceeds the unpacked size limit".into());
    }
    Ok(bytes)
}

#[cfg_attr(windows, allow(dead_code))]
fn tar_body(body: usize, size: usize) -> Option<(std::ops::Range<usize>, usize)> {
    let end = body.checked_add(size)?;
    let padded = size.checked_add(511)? & !511;
    Some((body..end, body.checked_add(padded)?))
}

/// A regular file's contents out of an (uncompressed, ustar) tar.
#[cfg_attr(windows, allow(dead_code))]
fn tar_file(tar: &[u8], wanted: &str) -> Option<Vec<u8>> {
    let mut at = 0usize;
    loop {
        let body = at.checked_add(512)?;
        let header = tar.get(at..body)?;
        if header.iter().all(|&b| b == 0) {
            return None;
        }
        let field = |range: std::ops::Range<usize>| {
            let raw = &header[range];
            String::from_utf8_lossy(&raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len())])
                .into_owned()
        };
        let name = field(0..100);
        let prefix = field(345..500);
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let size = usize::from_str_radix(field(124..136).trim(), 8).ok()?;
        let (contents, next) = tar_body(body, size)?;
        if path.trim_start_matches("./") == wanted && matches!(header[156], b'0' | 0) {
            return tar.get(contents).map(<[u8]>::to_vec);
        }
        at = next;
    }
}

fn write_executable(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Puts `new` where `exe` is while `exe` is running.
fn swap(exe: &Path, new: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let old = sibling(exe, ".old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(exe, &old).map_err(|e| format!("moving the old exe aside: {e}"))?;
        if let Err(e) = std::fs::rename(new, exe) {
            let _ = std::fs::rename(&old, exe);
            return Err(format!("putting the new exe in place: {e}"));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    std::fs::rename(new, exe).map_err(|e| format!("replacing {}: {e}", exe.display()))
}

/// Whether a CI binary was built from `commit`: it carries its `GITHUB_SHA` as text (`BUILD`).
fn built_from(binary: &[u8], commit: &str) -> bool {
    !commit.is_empty() && binary.windows(commit.len()).any(|w| w == commit.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_updater_times_out_when_the_response_body_stalls() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/asset", listener.local_addr().unwrap());
        let (release, waiting) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = std::io::BufReader::new(&stream);
            let mut line = String::new();
            use std::io::BufRead as _;
            loop {
                line.clear();
                if request.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\na")
                .unwrap();
            let _ = waiting.recv_timeout(Duration::from_secs(2));
        });
        let file = std::env::temp_dir().join(format!("taiko-update-stall-{}", std::process::id()));
        let done = AtomicU64::new(0);
        let total = AtomicU64::new(0);
        let result = fetch(&url, &file, &done, &total, Duration::from_millis(150));
        let _ = release.send(());
        server.join().unwrap();
        let _ = std::fs::remove_file(&file);
        assert_eq!(total.load(Ordering::Relaxed), 4);
        let error = result.unwrap_err().to_lowercase();
        assert!(
            error.contains("timeout") || error.contains("timed out"),
            "{error}"
        );
    }

    #[test]
    fn tar_entry_offsets_reject_overflow() {
        assert_eq!(tar_body(512, 600), Some((512..1112, 1536)));
        assert_eq!(tar_body(usize::MAX - 10, 11), None);
        assert_eq!(tar_body(512, usize::MAX - 513), None);
    }

    #[test]
    fn gzip_stops_at_the_unpacked_limit_before_reading_a_bad_tail() {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(&[42; 8192]).unwrap();
        let mut archive = encoder.finish().unwrap();
        assert_eq!(gunzip(archive.as_slice(), 8192).unwrap(), [42; 8192]);
        archive.pop();
        assert_eq!(
            gunzip(archive.as_slice(), 1024).unwrap_err(),
            "gzip: archive exceeds the unpacked size limit",
        );
    }

    #[test]
    fn a_download_counts_only_when_it_carries_the_release_commit() {
        let binary = b"\x7fELF...0fa40e3d7d197bc80a5c826b311bcc1e18c81cc5...".as_slice();
        assert!(built_from(
            binary,
            "0fa40e3d7d197bc80a5c826b311bcc1e18c81cc5"
        ));
        assert!(!built_from(
            binary,
            "c28158901397236a391c9889d471f0c3667d885e"
        ));
        assert!(!built_from(binary, ""));
    }

    #[test]
    fn a_stable_build_is_called_by_its_version_and_a_test_build_by_its_commit_too() {
        let commit = "0123456789abcdef";
        assert_eq!(version_label("1.0.0", Channel::Stable, commit), "1.0.0");
        assert_eq!(
            version_label("1.0.0", Channel::Dev, commit),
            "1.0.0-dev (0123456)"
        );
    }

    #[test]
    fn a_release_is_called_by_its_notes_version_line_else_by_its_commit() {
        let commit = "0123456789abcdef";
        let notes = "Version: 1.2.0\n\nBuild of 0123456789abcdef.\n";
        assert_eq!(release_name(notes, commit), "1.2.0");
        assert_eq!(
            release_name("Version: 1.3.0-dev (0123456)\r\n\nTest build", commit),
            "1.3.0-dev (0123456)"
        );
        // Published before versions were named, or with the line left empty.
        assert_eq!(
            release_name("Build of 0123456789abcdef.", commit),
            "0123456"
        );
        assert_eq!(release_name("Version:  \nBuild", commit), "0123456");
    }

    #[test]
    fn tests_see_a_stable_build_whatever_channel_ci_builds() {
        // The dev release job builds with TAIKO_CHANNEL=dev; the settings goldens show the
        // channel, so they would differ there.
        assert_eq!(BUILD_CHANNEL, Channel::Stable);
        assert_eq!(Updater::new(false).channel(), Channel::Stable);
    }

    #[test]
    fn default_repo_points_to_org() {
        let expected = option_env!("GITHUB_REPOSITORY").unwrap_or("taiko-rs/taiko-rs");
        assert_eq!(REPO, expected);
    }

    /// An updater whose check at launch is under way, whatever this build is.
    fn launching() -> Updater {
        let u = Updater::new(false);
        u.at_launch.store(true, Ordering::Relaxed);
        *u.status.lock().unwrap() = Status::Checking;
        u
    }

    fn found(u: &Updater) {
        *u.status.lock().unwrap() = Status::Available {
            commit: "abc".into(),
            name: "1.0.1".into(),
            // Nothing listens there: the install fails at once, without the network.
            urls: vec!["http://127.0.0.1:1/x".into()],
            size: 1,
        };
    }

    #[test]
    fn the_check_at_launch_installs_what_it_finds_once() {
        let u = launching();
        assert_eq!(u.install_at_launch(), None);
        found(&u);
        assert_eq!(
            u.install_at_launch().as_deref(),
            Some("1.0.1"),
            "by its name"
        );
        assert_ne!(u.status(), Status::Checking);
        found(&u);
        assert_eq!(u.install_at_launch(), None);
    }

    #[test]
    fn a_later_check_only_shows_the_badge() {
        let u = launching();
        *u.status.lock().unwrap() = Status::UpToDate;
        assert_eq!(u.install_at_launch(), None);
        found(&u);
        assert_eq!(u.install_at_launch(), None);
        assert!(matches!(u.status(), Status::Available { .. }));
    }

    #[test]
    fn nothing_installs_without_the_check_at_launch() {
        let u = Updater::new(false);
        found(&u);
        assert_eq!(u.install_at_launch(), None);
    }

    #[test]
    fn switching_channel_during_the_launch_check_doesnt_install() {
        let u = launching();
        u.set_channel(Channel::Dev);
        found(&u);
        assert_eq!(u.install_at_launch(), None);
    }

    #[test]
    fn a_failing_download_link_falls_back_to_the_api_one() {
        let urls = vec!["download".to_string(), "api".to_string()];
        let mut tried = vec![];
        let got = first_working(&urls, |url| {
            tried.push(url.to_string());
            if url == "api" {
                Ok(url.to_string())
            } else {
                Err("504".to_string())
            }
        });
        assert_eq!(got.as_deref(), Ok("api"));
        assert_eq!(tried, ["download", "api"]);
    }

    #[test]
    fn every_link_is_tried_twice_and_the_first_error_is_reported() {
        let urls = vec!["download".to_string(), "api".to_string()];
        let mut tries = 0;
        let got: Result<(), String> = first_working(&urls, |url| {
            tries += 1;
            Err(format!("{url} {tries}"))
        });
        assert_eq!(got, Err("download 1".to_string()));
        assert_eq!(tries, 4);
    }

    #[test]
    fn finds_a_file_in_a_tar() {
        // A tar with one directory entry and one file, built by hand.
        fn header(name: &str, size: usize, kind: u8) -> Vec<u8> {
            let mut h = vec![0u8; 512];
            h[..name.len()].copy_from_slice(name.as_bytes());
            let size = format!("{size:011o}\0");
            h[124..136].copy_from_slice(size.as_bytes());
            h[156] = kind;
            h
        }
        let mut tar = header("taiko-rs/", 0, b'5');
        tar.extend(header("taiko-rs/README.md", 3, b'0'));
        tar.extend(b"hi\n");
        tar.resize(tar.len().div_ceil(512) * 512, 0);
        tar.extend(header("taiko-rs/taiko-rs", 5, b'0'));
        tar.extend(b"\x7fELF!");
        tar.resize(tar.len().div_ceil(512) * 512 + 1024, 0);
        assert_eq!(
            super::tar_file(&tar, "taiko-rs/taiko-rs").as_deref(),
            Some(&b"\x7fELF!"[..])
        );
        assert_eq!(super::tar_file(&tar, "taiko-rs/missing"), None);
    }

    #[test]
    fn restart_args_adds_and_deduplicates_skip_splash() {
        let base: Vec<std::ffi::OsString> = vec!["--auto".into(), "songs".into()];
        assert_eq!(
            super::restart_args(base.clone(), false),
            vec![
                std::ffi::OsString::from("--auto"),
                std::ffi::OsString::from("songs")
            ]
        );
        let with = super::restart_args(base, true);
        assert_eq!(
            with,
            vec![
                std::ffi::OsString::from("--auto"),
                std::ffi::OsString::from("songs"),
                std::ffi::OsString::from("--skip-splash"),
            ]
        );
        // Relaunching again doesn't stack duplicate --skip-splash flags, and false strips it.
        assert_eq!(super::restart_args(with.clone(), true), with);
        assert_eq!(
            super::restart_args(with, false),
            vec![
                std::ffi::OsString::from("--auto"),
                std::ffi::OsString::from("songs")
            ]
        );
    }

    #[test]
    fn parses_real_mirror_manifest_and_orders_download_urls() {
        // Real response shape from https://dl.auneu.space/latest.json.
        let manifest = r#"{
          "commit": "365ea36e7962b896457fa1b98bbe31b5bd4b6731",
          "name": "1.5.2",
          "assets": {
            "taiko-rs-windows-x64.zip": {
              "path": "builds/365ea36e7962b896457fa1b98bbe31b5bd4b6731/taiko-rs-windows-x64.zip",
              "size": 12079523,
              "sha256": "b588e426472ea5089e3de5bd00bf0798f6abcb4d75d7200b4ddb87a1bc36f1ea"
            },
            "taiko-rs-linux-x64.tar.gz": {
              "path": "builds/365ea36e7962b896457fa1b98bbe31b5bd4b6731/taiko-rs-linux-x64.tar.gz",
              "size": 13979584,
              "sha256": "ab1a8d04f9670c81900514309501bb989623badcea145f5ed55473d7596dbeac"
            },
            "taiko-rs-macos.tar.gz": {
              "path": "builds/365ea36e7962b896457fa1b98bbe31b5bd4b6731/taiko-rs-macos.tar.gz",
              "size": 21855774,
              "sha256": "ac4f4bedb65d9dc5f0e4f7eb9fa716940be67f4a5641b45052024fe0ad3cb667"
            }
          }
        }"#;
        let mirrors = &["https://dl.auneu.space", "https://dl-kz.auneu.space:8444"];
        let (commit, name, urls, size) = super::parse_mirror_manifest(
            manifest,
            "https://dl-kz.auneu.space:8444",
            mirrors,
            Channel::Stable,
        )
        .unwrap();
        assert_eq!(commit, "365ea36e7962b896457fa1b98bbe31b5bd4b6731");
        assert_eq!(name, "1.5.2");
        assert!(size > 10_000_000);
        // The responding mirror is first, followed by the other mirror, then GitHub fallback.
        assert_eq!(urls.len(), 3);
        assert!(urls[0].starts_with("https://dl-kz.auneu.space:8444/builds/365ea36"));
        assert!(urls[1].starts_with("https://dl.auneu.space/builds/365ea36"));
        assert!(
            urls[2].starts_with("https://github.com/taiko-rs/taiko-rs/releases/download/latest/")
        );
    }

    #[test]
    fn mirror_manifest_rejects_unsafe_asset_paths() {
        let bad = format!(
            r#"{{"commit":"abc1234","name":"1.0","assets":{{"{}":{{"path":"../evil","size":1}}}}}}"#,
            super::ASSET
        );
        assert!(
            super::parse_mirror_manifest(
                &bad,
                "https://dl.auneu.space",
                super::MIRRORS,
                Channel::Stable
            )
            .is_err()
        );
    }
}
