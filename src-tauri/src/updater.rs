use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tokio::sync::RwLock;

use crate::models::{FfmpegUpdateInfo, TaskProgressEvent, UpdateInfo, APP_VERSION, FFMPEG_REPO, GITHUB_REPO};
use crate::paths::AppPaths;
use crate::win_native::configure_hidden_command;

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    published_at: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    #[serde(default)]
    id: u64,
    name: String,
    size: u64,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    digest: Option<String>,
    browser_download_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct InstalledFfmpegMeta {
    asset_id: Option<u64>,
    updated_at: Option<String>,
    digest: Option<String>,
    release_name: Option<String>,
    ffmpeg_version: Option<String>,
}

/// RAII cleanup guard so aborted/failed downloads never leave staging directories behind.
struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.0.exists() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(format!("SquashBox/{APP_VERSION}"))
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))
}

pub async fn check_app_update() -> Result<UpdateInfo, String> {
    let client = http_client()?;
    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Could not reach GitHub Releases: {e}"))?;

    if resp.status().as_u16() == 404 {
        return Ok(UpdateInfo {
            current_version: APP_VERSION.into(),
            latest_version: APP_VERSION.into(),
            has_update: false,
            release_url: format!("https://github.com/{GITHUB_REPO}/releases"),
            release_notes: "No releases published yet.".into(),
            update_zip_url: None,
            update_zip_size: None,
            checksums_url: None,
        });
    }

    if !resp.status().is_success() {
        return Err(format!("GitHub API returned HTTP {}", resp.status().as_u16()));
    }

    let rel: GhRelease = resp
        .json()
        .await
        .map_err(|e| format!("Invalid GitHub release payload: {e}"))?;

    let latest_clean = rel.tag_name.trim_start_matches('v').to_string();
    let has_update = match (Version::parse(APP_VERSION), Version::parse(&latest_clean)) {
        (Ok(cur), Ok(lat)) => lat > cur,
        _ => latest_clean != APP_VERSION,
    };

    let update_asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SquashBox-update-win64.zip"));
    let checksums_asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("checksums.txt"));

    Ok(UpdateInfo {
        current_version: APP_VERSION.into(),
        latest_version: latest_clean,
        has_update,
        release_url: rel.html_url,
        release_notes: rel.body,
        update_zip_url: update_asset.map(|a| a.browser_download_url.clone()),
        update_zip_size: update_asset.map(|a| a.size),
        checksums_url: checksums_asset.map(|a| a.browser_download_url.clone()),
    })
}

pub async fn install_app_update(app: &AppHandle, paths: &AppPaths) -> Result<(), String> {
    let info = check_app_update().await?;
    if !info.has_update {
        return Err(format!("Already on latest version (v{}).", info.current_version));
    }
    let zip_url = info
        .update_zip_url
        .ok_or_else(|| "Release is missing SquashBox-update-win64.zip.".to_string())?;

    let updater_exe = paths.updater_exe();
    if !updater_exe.is_file() {
        return Err(format!(
            "SquashBox-Updater.exe not found next to SquashBox.exe ({}).",
            updater_exe.display()
        ));
    }

    let staging = paths.exe_dir.join("_update_staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| format!("Cannot create staging folder: {e}"))?;
    let zip_path = staging.join("update.zip");

    let client = http_client()?;
    emit_progress(app, "app_update", "Downloading update…", 0.0, 0, info.update_zip_size.unwrap_or(0));
    if let Err(e) = download_file_with_progress(&client, &zip_url, &zip_path, app, "app_update").await {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    if let Some(cs_url) = &info.checksums_url {
        emit_progress(app, "app_update", "Verifying SHA-256 checksum…", 96.0, 0, 0);
        let cs_text = client
            .get(cs_url)
            .send()
            .await
            .map_err(|e| format!("Failed downloading checksums.txt: {e}"))?
            .text()
            .await
            .map_err(|e| format!("Failed reading checksums.txt: {e}"))?;
        if let Some(expected) = find_checksum(&cs_text, "SquashBox-update-win64.zip") {
            let actual = sha256_file(&zip_path)?;
            if !actual.eq_ignore_ascii_case(&expected) {
                let _ = fs::remove_dir_all(&staging);
                return Err("SHA-256 verification failed! Update aborted for safety.".into());
            }
        }
    }

    emit_progress(app, "app_update", "Extracting update…", 98.0, 0, 0);
    if let Err(e) = extract_update_zip(&zip_path, &staging) {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }
    let _ = fs::remove_file(&zip_path);

    if !staging.join("SquashBox.exe").is_file() {
        let _ = fs::remove_dir_all(&staging);
        return Err("Update archive did not contain SquashBox.exe.".into());
    }

    emit_progress(app, "app_update", "Restarting to apply update…", 100.0, 0, 0);

    let mut cmd = Command::new(&updater_exe);
    cmd.args([
        "--apply",
        &staging.to_string_lossy(),
        "--wait-pid",
        &std::process::id().to_string(),
        "--relaunch",
    ]);
    configure_hidden_command(&mut cmd, None);
    cmd.spawn()
        .map_err(|e| format!("Failed launching SquashBox-Updater.exe: {e}"))?;

    app.exit(0);
    Ok(())
}

fn read_installed_ffmpeg_meta(paths: &AppPaths) -> Option<InstalledFfmpegMeta> {
    let p = paths.bin_dir().join("ffmpeg-release.json");
    let raw = fs::read_to_string(p).ok()?;
    serde_json::from_str::<InstalledFfmpegMeta>(&raw).ok()
}

fn detect_installed_ffmpeg_version(paths: &AppPaths) -> Option<String> {
    let bin = paths.find_binary("ffmpeg")?;
    let mut cmd = Command::new(bin);
    cmd.arg("-version");
    configure_hidden_command(&mut cmd, None);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    txt.lines().next().map(|l| {
        l.trim()
            .strip_prefix("ffmpeg version ")
            .unwrap_or(l)
            .split(' ')
            .next()
            .unwrap_or(l)
            .to_string()
    })
}

/// Extract YYYY-MM-DD build date from version tokens like `N-129567-g09c9d50cb6-20261205` or ISO strings.
pub fn parse_build_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() >= 10 {
        let head = &s[..10];
        let b = head.as_bytes();
        if b[4] == b'-'
            && b[7] == b'-'
            && b[0..4].iter().all(|c| c.is_ascii_digit())
            && b[5..7].iter().all(|c| c.is_ascii_digit())
            && b[8..10].iter().all(|c| c.is_ascii_digit())
        {
            return Some(head.to_string());
        }
    }
    // Look for trailing 8-digit YYYYMMDD segment (e.g. -20261205)
    for tok in s.split(|c: char| !c.is_ascii_digit()) {
        if tok.len() == 8 && (tok.starts_with("202") || tok.starts_with("203")) {
            return Some(format!("{}-{}-{}", &tok[0..4], &tok[4..6], &tok[6..8]));
        }
    }
    None
}

async fn fetch_latest_ffmpeg_release(client: &reqwest::Client) -> Result<(GhRelease, GhAsset), String> {
    let url = format!("https://api.github.com/repos/{FFMPEG_REPO}/releases/latest");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Failed querying FFmpeg releases: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub returned HTTP {}", resp.status().as_u16()));
    }
    let rel: GhRelease = resp
        .json()
        .await
        .map_err(|e| format!("Invalid FFmpeg release JSON: {e}"))?;

    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("ffmpeg-master-latest-win64-gpl-shared.zip"))
        .or_else(|| {
            rel.assets
                .iter()
                .find(|a| a.name.contains("win64-gpl-shared") && a.name.ends_with(".zip"))
        })
        .ok_or_else(|| "No win64-gpl-shared.zip found in release.".to_string())?;

    let asset_cloned = GhAsset {
        id: asset.id,
        name: asset.name.clone(),
        size: asset.size,
        updated_at: asset.updated_at.clone(),
        digest: asset.digest.clone(),
        browser_download_url: asset.browser_download_url.clone(),
    };
    Ok((rel, asset_cloned))
}

fn evaluate_ffmpeg_update(paths: &AppPaths, rel: &GhRelease, asset: &GhAsset) -> FfmpegUpdateInfo {
    let local_bin_present = paths.bin_dir().join("ffmpeg.exe").is_file()
        && paths.bin_dir().join("ffprobe.exe").is_file();
    let installed_version = if local_bin_present {
        detect_installed_ffmpeg_version(paths)
    } else {
        None
    };
    let meta = if local_bin_present {
        read_installed_ffmpeg_meta(paths)
    } else {
        None
    };

    let latest_date = parse_build_date(&asset.updated_at)
        .or_else(|| parse_build_date(&rel.published_at))
        .or_else(|| parse_build_date(&rel.name))
        .unwrap_or_else(|| "latest".into());

    let installed_date = meta
        .as_ref()
        .and_then(|m| m.updated_at.as_deref().and_then(parse_build_date))
        .or_else(|| installed_version.as_deref().and_then(parse_build_date));

    let has_update = if !local_bin_present {
        true
    } else if let Some(m) = &meta {
        if let (Some(loc_d), Some(rem_d)) = (&m.digest, &asset.digest) {
            !loc_d.eq_ignore_ascii_case(rem_d)
        } else if let Some(loc_id) = m.asset_id {
            asset.id > 0 && loc_id != asset.id
        } else if let Some(loc_u) = &m.updated_at {
            !asset.updated_at.is_empty() && loc_u != &asset.updated_at
        } else {
            installed_date.as_deref() != Some(latest_date.as_str())
        }
    } else {
        // Backward compatibility for v1.0.0 installs without ffmpeg-release.json: compare build dates!
        match &installed_date {
            Some(inst_d) if latest_date != "latest" => latest_date.as_str() > inst_d.as_str(),
            _ => true,
        }
    };

    FfmpegUpdateInfo {
        installed: local_bin_present,
        installed_version,
        installed_date,
        latest_date,
        latest_name: if rel.name.is_empty() {
            rel.tag_name.clone()
        } else {
            rel.name.clone()
        },
        asset_name: asset.name.clone(),
        asset_size: asset.size,
        has_update,
        bin_dir: paths.bin_dir().to_string_lossy().to_string(),
    }
}

pub async fn check_ffmpeg_update(paths: &AppPaths) -> Result<FfmpegUpdateInfo, String> {
    let client = http_client()?;
    let (rel, asset) = fetch_latest_ffmpeg_release(&client).await?;
    Ok(evaluate_ffmpeg_update(paths, &rel, &asset))
}

pub async fn update_ffmpeg_essential(
    app: &AppHandle,
    paths: &AppPaths,
    bin_lock: &Arc<RwLock<()>>,
    force: bool,
) -> Result<(String, bool), String> {
    let client = http_client()?;
    emit_progress(app, "ffmpeg_update", "Checking latest SVT-AV1-Essential build…", 2.0, 0, 0);

    let (rel, asset) = fetch_latest_ffmpeg_release(&client).await?;
    let check = evaluate_ffmpeg_update(paths, &rel, &asset);

    if !force && !check.has_update {
        // Backfill ffmpeg-release.json if v1.0.0 didn't have it yet so future checks are instant & exact
        if paths.bin_dir().is_dir() && !paths.bin_dir().join("ffmpeg-release.json").is_file() {
            let meta = InstalledFfmpegMeta {
                asset_id: if asset.id > 0 { Some(asset.id) } else { None },
                updated_at: Some(asset.updated_at.clone()),
                digest: asset.digest.clone(),
                release_name: Some(rel.name.clone()),
                ffmpeg_version: check.installed_version.clone(),
            };
            if let Ok(raw) = serde_json::to_string_pretty(&meta) {
                let _ = fs::write(paths.bin_dir().join("ffmpeg-release.json"), raw);
            }
        }
        emit_progress(app, "ffmpeg_update", "FFmpeg is already up to date!", 100.0, 0, 0);
        return Ok((
            format!("FFmpeg is already up to date (build {}).", check.latest_date),
            false,
        ));
    }

    let work_dir = paths.exe_dir.join("_ffmpeg_staging");
    let _ = fs::remove_dir_all(&work_dir);
    fs::create_dir_all(&work_dir).map_err(|e| format!("Cannot create staging dir: {e}"))?;
    let _work_guard = TempDirGuard(work_dir.clone());
    let zip_path = work_dir.join("ffmpeg.zip");

    download_file_with_progress(&client, &asset.browser_download_url, &zip_path, app, "ffmpeg_update").await?;

    // Verify SHA-256 digest provided by GitHub Releases API
    if let Some(raw_digest) = &asset.digest {
        if let Some(expected_hex) = raw_digest.strip_prefix("sha256:") {
            emit_progress(app, "ffmpeg_update", "Verifying SHA-256 checksum…", 93.0, 0, 0);
            let actual_hex = sha256_file(&zip_path)?;
            if !actual_hex.eq_ignore_ascii_case(expected_hex) {
                return Err("Downloaded FFmpeg archive failed SHA-256 verification.".into());
            }
        }
    }

    emit_progress(app, "ffmpeg_update", "Extracting ffmpeg, ffprobe & runtime DLLs…", 95.0, 0, 0);
    let bin_new = paths.exe_dir.join("bin_new");
    let _ = fs::remove_dir_all(&bin_new);
    fs::create_dir_all(&bin_new).map_err(|e| format!("Cannot create bin_new: {e}"))?;
    let _bin_new_guard = TempDirGuard(bin_new.clone());

    let zp = zip_path.clone();
    let bn = bin_new.clone();
    tokio::task::spawn_blocking(move || extract_ffmpeg_bin_only(&zp, &bn))
        .await
        .map_err(|e| format!("Extract task error: {e}"))??;

    // Smoke-test extracted ffmpeg before swapping
    emit_progress(app, "ffmpeg_update", "Verifying SVT-AV1-Essential binary…", 98.0, 0, 0);
    let test_ff = bin_new.join("ffmpeg.exe");
    let mut test_cmd = Command::new(&test_ff);
    test_cmd.arg("-version");
    configure_hidden_command(&mut test_cmd, None);
    let out = test_cmd
        .output()
        .map_err(|e| format!("Downloaded ffmpeg failed verification: {e}"))?;
    if !out.status.success() {
        return Err("Downloaded ffmpeg failed -version smoke test.".into());
    }
    let ver_line = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("ffmpeg")
        .to_string();
    let ver_short = ver_line
        .trim()
        .strip_prefix("ffmpeg version ")
        .unwrap_or(&ver_line)
        .split(' ')
        .next()
        .unwrap_or(&ver_line)
        .to_string();

    // Persist release metadata inside ./bin so future checks know exact installed build!
    let meta = InstalledFfmpegMeta {
        asset_id: if asset.id > 0 { Some(asset.id) } else { None },
        updated_at: Some(asset.updated_at.clone()),
        digest: asset.digest.clone(),
        release_name: Some(rel.name.clone()),
        ffmpeg_version: Some(ver_short),
    };
    if let Ok(raw) = serde_json::to_string_pretty(&meta) {
        let _ = fs::write(bin_new.join("ffmpeg-release.json"), raw);
    }

    // Hold exclusive bin_lock while swapping ./bin so background ffprobe & thumbnail workers pause cleanly
    emit_progress(app, "ffmpeg_update", "Waiting for background FFmpeg tasks…", 99.0, 0, 0);
    let _bin_guard = bin_lock.write().await;

    // Atomic directory swap bin -> bin_old, bin_new -> bin (with retry backoff for Windows Defender / handle release)
    let bin_live = paths.bin_dir();
    let bin_old = paths.exe_dir.join("bin_old");
    let _ = fs::remove_dir_all(&bin_old);
    if bin_live.exists() {
        rename_dir_with_retry(&bin_live, &bin_old)
            .await
            .map_err(|e| {
                format!("Cannot replace ./bin folder (is another ffmpeg/ffprobe process open?): {e}")
            })?;
    }
    if let Err(e) = rename_dir_with_retry(&bin_new, &bin_live).await {
        if bin_old.exists() {
            let _ = rename_dir_with_retry(&bin_old, &bin_live).await;
        }
        return Err(format!("Failed activating new FFmpeg: {e}"));
    }
    drop(_bin_guard);
    let _ = fs::remove_dir_all(&bin_old);

    emit_progress(app, "ffmpeg_update", "FFmpeg updated!", 100.0, 0, 0);
    Ok((format!("FFmpeg updated to build {}.", check.latest_date), true))
}

async fn rename_dir_with_retry(from: &Path, to: &Path) -> Result<(), String> {
    let mut last_err = String::new();
    for attempt in 0..16u32 {
        match fs::rename(from, to) {
            Ok(_) => return Ok(()),
            Err(e) => {
                last_err = e.to_string();
                if attempt < 15 {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
    }
    Err(last_err)
}

async fn download_file_with_progress(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    app: &AppHandle,
    kind: &str,
) -> Result<(), String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download returned HTTP {}", resp.status().as_u16()));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut file = File::create(dest).map_err(|e| format!("Cannot create temp file: {e}"))?;
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_pct: f64 = -1.0;

    while let Some(chunk) = stream.next().await {
        let data = chunk.map_err(|e| format!("Stream read error: {e}"))?;
        file.write_all(&data)
            .map_err(|e| format!("Disk write error: {e}"))?;
        downloaded += data.len() as u64;
        let pct = if total > 0 {
            ((downloaded as f64) / (total as f64) * 91.0).min(91.0)
        } else {
            50.0
        };
        if (pct - last_pct).abs() >= 1.0 {
            last_pct = pct;
            emit_progress(app, kind, "Downloading…", pct, downloaded, total);
        }
    }
    file.flush().map_err(|e| format!("Flush error: {e}"))?;
    Ok(())
}

fn extract_update_zip(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| format!("Open zip failed: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Invalid zip: {e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = Path::new(entry.name()).file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.contains("..") || name.contains('/') || name.contains('\\') {
            continue;
        }
        let target = dest.join(name);
        let mut out = File::create(&target).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn extract_ffmpeg_bin_only(zip_path: &Path, bin_dest: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| format!("Open FFmpeg zip failed: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Invalid FFmpeg zip: {e}"))?;
    let mut count = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let entry_name = entry.name().replace('\\', "/");
        if !entry_name.contains("/bin/") {
            continue;
        }
        let Some(fname) = Path::new(&entry_name).file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let low = fname.to_ascii_lowercase();
        if low == "ffplay.exe" {
            continue;
        }
        if !(low.ends_with(".exe") || low.ends_with(".dll")) {
            continue;
        }
        let target = bin_dest.join(fname);
        let mut out = File::create(&target).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        count += 1;
    }
    if count == 0 {
        return Err("Archive contained no bin/*.exe or *.dll files.".into());
    }
    Ok(())
}

fn find_checksum(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            let name = parts[1].trim_start_matches('*');
            if name.eq_ignore_ascii_case(filename) {
                return Some(parts[0].to_string());
            }
        }
    }
    None
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("Cannot read file for hash: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

fn emit_progress(app: &AppHandle, kind: &str, stage: &str, pct: f64, downloaded: u64, total: u64) {
    let _ = app.emit(
        "task-progress",
        TaskProgressEvent {
            kind: kind.into(),
            stage: stage.into(),
            pct,
            downloaded_bytes: downloaded,
            total_bytes: total,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffmpeg_and_iso_build_dates() {
        assert_eq!(
            parse_build_date("N-129567-g09c9d50cb6-20261205"),
            Some("2026-12-05".into())
        );
        assert_eq!(
            parse_build_date("2026-12-05T20:53:23Z"),
            Some("2026-12-05".into())
        );
    }
}
