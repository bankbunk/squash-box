use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;

use futures_util::StreamExt;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};

use crate::models::{TaskProgressEvent, UpdateInfo, APP_VERSION, FFMPEG_REPO, GITHUB_REPO};
use crate::paths::AppPaths;
use crate::win_native::configure_hidden_command;

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    size: u64,
    browser_download_url: String,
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
    download_file_with_progress(&client, &zip_url, &zip_path, app, "app_update").await?;

    // Verify SHA-256 if checksums.txt is provided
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
    extract_update_zip(&zip_path, &staging)?;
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

pub async fn update_ffmpeg_essential(app: &AppHandle, paths: &AppPaths) -> Result<String, String> {
    let client = http_client()?;
    let url = format!("https://api.github.com/repos/{FFMPEG_REPO}/releases/latest");
    emit_progress(app, "ffmpeg_update", "Checking latest SVT-AV1-Essential build…", 2.0, 0, 0);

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

    let work_dir = paths.exe_dir.join("_ffmpeg_staging");
    let _ = fs::remove_dir_all(&work_dir);
    fs::create_dir_all(&work_dir).map_err(|e| format!("Cannot create staging dir: {e}"))?;
    let zip_path = work_dir.join("ffmpeg.zip");

    download_file_with_progress(&client, &asset.browser_download_url, &zip_path, app, "ffmpeg_update").await?;

    emit_progress(app, "ffmpeg_update", "Extracting ffmpeg, ffprobe & runtime DLLs…", 94.0, 0, 0);
    let bin_new = paths.exe_dir.join("bin_new");
    let _ = fs::remove_dir_all(&bin_new);
    fs::create_dir_all(&bin_new).map_err(|e| format!("Cannot create bin_new: {e}"))?;

    let zp = zip_path.clone();
    let bn = bin_new.clone();
    tokio::task::spawn_blocking(move || extract_ffmpeg_bin_only(&zp, &bn))
        .await
        .map_err(|e| format!("Extract task error: {e}"))??;
    let _ = fs::remove_dir_all(&work_dir);

    // Smoke-test extracted ffmpeg before swapping
    emit_progress(app, "ffmpeg_update", "Verifying SVT-AV1-Essential binary…", 97.0, 0, 0);
    let test_ff = bin_new.join("ffmpeg.exe");
    let mut test_cmd = Command::new(&test_ff);
    test_cmd.arg("-version");
    configure_hidden_command(&mut test_cmd, None);
    let out = test_cmd
        .output()
        .map_err(|e| format!("Downloaded ffmpeg failed verification: {e}"))?;
    if !out.status.success() {
        let _ = fs::remove_dir_all(&bin_new);
        return Err("Downloaded ffmpeg failed -version smoke test.".into());
    }
    let ver_line = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("ffmpeg")
        .to_string();

    // Atomic directory swap bin -> bin_old, bin_new -> bin
    let bin_live = paths.bin_dir();
    let bin_old = paths.exe_dir.join("bin_old");
    let _ = fs::remove_dir_all(&bin_old);
    if bin_live.exists() {
        fs::rename(&bin_live, &bin_old).map_err(|e| {
            format!("Cannot replace bin/ folder (is ffmpeg currently open?): {e}")
        })?;
    }
    if let Err(e) = fs::rename(&bin_new, &bin_live) {
        if bin_old.exists() {
            let _ = fs::rename(&bin_old, &bin_live);
        }
        return Err(format!("Failed activating new FFmpeg: {e}"));
    }
    let _ = fs::remove_dir_all(&bin_old);

    emit_progress(app, "ffmpeg_update", "FFmpeg updated!", 100.0, 0, 0);
    Ok(ver_line)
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
            ((downloaded as f64) / (total as f64) * 92.0).min(92.0)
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
