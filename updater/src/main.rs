use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const GITHUB_REPO: &str = "bankbunk/squash-box";
const FFMPEG_REPO: &str = "nekotrix/FFmpeg-Builds-SVT-AV1-Essential";
const UPDATER_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: String,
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

#[derive(Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct InstalledFfmpegMeta {
    asset_id: Option<u64>,
    updated_at: Option<String>,
    digest: Option<String>,
    release_name: Option<String>,
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    if let Some(pos) = args.iter().position(|a| a == "--apply") {
        let staging = args.get(pos + 1).map(PathBuf::from);
        let wait_pid = args
            .iter()
            .position(|a| a == "--wait-pid")
            .and_then(|p| args.get(p + 1))
            .and_then(|s| s.parse::<u32>().ok());
        let relaunch = args.iter().any(|a| a == "--relaunch");

        if let Some(st) = staging {
            if let Err(e) = apply_staged_update(&exe_dir, &st, wait_pid, relaunch) {
                eprintln!("[SquashBox-Updater] Apply failed: {e}");
                std::process::exit(1);
            }
            return;
        }
    }

    let update_ffmpeg_only = args.iter().any(|a| a == "--ffmpeg");
    let force = args.iter().any(|a| a == "--force");

    println!();
    println!("  =========================================");
    println!("    Squash Box Updater (v{UPDATER_VERSION})");
    println!("  =========================================");
    println!("  Folder: {}", exe_dir.display());
    println!();

    let result = if update_ffmpeg_only {
        run_ffmpeg_update(&exe_dir, force)
    } else {
        run_interactive_app_update(&exe_dir, force)
    };

    match result {
        Ok(should_offer_launch) => {
            if should_offer_launch {
                println!();
                print!("  Press [Enter] to launch Squash Box (or type q + Enter to exit): ");
                let _ = io::stdout().flush();
                let mut input = String::new();
                if io::stdin().read_line(&mut input).is_ok()
                    && !input.trim().eq_ignore_ascii_case("q")
                {
                    let app_exe = exe_dir.join("SquashBox.exe");
                    if app_exe.is_file() {
                        let _ = Command::new(&app_exe).spawn();
                    }
                }
            }
        }
        Err(e) => {
            println!();
            eprintln!("  [ERROR] {e}");
            println!();
            print!("  Press [Enter] to close...");
            let _ = io::stdout().flush();
            let mut buf = String::new();
            let _ = io::stdin().read_line(&mut buf);
            std::process::exit(1);
        }
    }
}

fn http_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(format!("SquashBox-Updater/{UPDATER_VERSION}"))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| format!("HTTP client init failed: {e}"))
}

fn read_local_version(exe_dir: &Path) -> String {
    fs::read_to_string(exe_dir.join("version.txt"))
        .ok()
        .map(|s| s.trim().trim_start_matches('v').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "0.0.0".into())
}

fn apply_staged_update(
    exe_dir: &Path,
    staging: &Path,
    wait_pid: Option<u32>,
    relaunch: bool,
) -> Result<(), String> {
    if let Some(pid) = wait_pid {
        wait_for_pid_exit(pid, Duration::from_secs(20));
    }

    let app_exe = exe_dir.join("SquashBox.exe");
    wait_until_writable(&app_exe, Duration::from_secs(15))?;

    let staged_app = staging.join("SquashBox.exe");
    if !staged_app.is_file() {
        return Err("Staged SquashBox.exe missing.".into());
    }

    swap_binary_atomically(&staged_app, &app_exe)?;

    let staged_ver = staging.join("version.txt");
    if staged_ver.is_file() {
        let _ = fs::copy(&staged_ver, exe_dir.join("version.txt"));
    }

    // Stage updated updater binary for SquashBox.exe to swap safely on startup
    let staged_updater = staging.join("SquashBox-Updater.exe");
    if staged_updater.is_file() {
        let _ = fs::copy(&staged_updater, exe_dir.join("SquashBox-Updater.new.exe"));
    }

    let _ = fs::remove_dir_all(staging);

    if relaunch && app_exe.is_file() {
        let _ = Command::new(&app_exe).spawn();
    }
    Ok(())
}

fn run_interactive_app_update(exe_dir: &Path, force: bool) -> Result<bool, String> {
    let local_ver = read_local_version(exe_dir);
    println!("  Installed version : v{local_ver}");
    print!("  Checking GitHub Releases ({GITHUB_REPO})... ");
    let _ = io::stdout().flush();

    let client = http_client()?;
    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("Network request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub returned HTTP {}", resp.status().as_u16()));
    }
    let rel: GhRelease = resp
        .json()
        .map_err(|e| format!("Invalid GitHub JSON: {e}"))?;
    let latest_ver = rel.tag_name.trim_start_matches('v').to_string();
    println!("v{latest_ver}");

    let has_update = match (Version::parse(&local_ver), Version::parse(&latest_ver)) {
        (Ok(cur), Ok(lat)) => lat > cur,
        _ => latest_ver != local_ver,
    };

    if !has_update && !force {
        println!();
        println!("  [OK] Squash Box is already up to date (v{latest_ver}).");
        println!("       Tip: run `SquashBox-Updater.exe --ffmpeg` to update FFmpeg (SVT-AV1-Essential).");
        return Ok(true);
    }

    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SquashBox-update-win64.zip"))
        .ok_or_else(|| "Release does not contain SquashBox-update-win64.zip.".to_string())?;
    let checksums = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("checksums.txt"));

    let app_exe = exe_dir.join("SquashBox.exe");
    if app_exe.is_file() && !is_file_unlocked(&app_exe) {
        println!();
        println!("  [!] SquashBox.exe is currently running.");
        println!("      Please close Squash Box so the update can be applied in place...");
        while !is_file_unlocked(&app_exe) {
            thread::sleep(Duration::from_millis(500));
        }
        println!("  [OK] Squash Box closed.");
    }

    let staging = exe_dir.join("_update_staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| format!("Cannot create staging folder: {e}"))?;
    let zip_path = staging.join("update.zip");

    println!();
    println!(
        "  Downloading SquashBox-update-win64.zip ({:.2} MB)...",
        asset.size as f64 / 1_048_576.0
    );
    download_with_bar(&client, &asset.browser_download_url, &zip_path, asset.size)?;

    if let Some(cs_asset) = checksums {
        print!("  Verifying SHA-256 checksum... ");
        let _ = io::stdout().flush();
        let cs_text = client
            .get(&cs_asset.browser_download_url)
            .send()
            .map_err(|e| format!("Failed downloading checksums.txt: {e}"))?
            .text()
            .map_err(|e| format!("Failed reading checksums.txt: {e}"))?;
        if let Some(expected) = find_checksum(&cs_text, "SquashBox-update-win64.zip") {
            let actual = sha256_file(&zip_path)?;
            if !actual.eq_ignore_ascii_case(&expected) {
                let _ = fs::remove_dir_all(&staging);
                return Err("SHA-256 mismatch! Update aborted.".into());
            }
            println!("VERIFIED");
        } else {
            println!("skipped (no entry)");
        }
    }

    print!("  Extracting and applying in-place... ");
    let _ = io::stdout().flush();
    extract_flat_zip(&zip_path, &staging)?;
    let _ = fs::remove_file(&zip_path);

    let staged_app = staging.join("SquashBox.exe");
    if !staged_app.is_file() {
        let _ = fs::remove_dir_all(&staging);
        return Err("Archive did not contain SquashBox.exe.".into());
    }

    swap_binary_atomically(&staged_app, &app_exe)?;
    fs::write(exe_dir.join("version.txt"), format!("{latest_ver}\n"))
        .map_err(|e| format!("Failed updating version.txt: {e}"))?;

    let staged_updater = staging.join("SquashBox-Updater.exe");
    if staged_updater.is_file() {
        let _ = fs::copy(&staged_updater, exe_dir.join("SquashBox-Updater.new.exe"));
    }

    let _ = fs::remove_dir_all(&staging);
    println!("DONE!");
    println!();
    println!("  [OK] Updated Squash Box to v{latest_ver} (settings.json and bin/ untouched).");
    Ok(true)
}

fn run_ffmpeg_update(exe_dir: &Path, force: bool) -> Result<bool, String> {
    print!("  Checking latest SVT-AV1-Essential FFmpeg ({FFMPEG_REPO})... ");
    let _ = io::stdout().flush();

    let client = http_client()?;
    let url = format!("https://api.github.com/repos/{FFMPEG_REPO}/releases/latest");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("Network request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub returned HTTP {}", resp.status().as_u16()));
    }
    let rel: GhRelease = resp.json().map_err(|e| format!("Invalid JSON: {e}"))?;
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("ffmpeg-master-latest-win64-gpl-shared.zip"))
        .or_else(|| {
            rel.assets
                .iter()
                .find(|a| a.name.contains("win64-gpl-shared") && a.name.ends_with(".zip"))
        })
        .ok_or_else(|| "No win64-gpl-shared.zip asset found.".to_string())?;
    let build_date = asset.updated_at.get(..10).unwrap_or("latest");
    println!("build {build_date}");

    let bin_live = exe_dir.join("bin");
    let meta_path = bin_live.join("ffmpeg-release.json");
    if !force && bin_live.join("ffmpeg.exe").is_file() {
        if let Ok(raw) = fs::read_to_string(&meta_path) {
            if let Ok(meta) = serde_json::from_str::<InstalledFfmpegMeta>(&raw) {
                let same_digest = match (&meta.digest, &asset.digest) {
                    (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                    _ => false,
                };
                let same_id = meta.asset_id.is_some() && meta.asset_id == Some(asset.id) && asset.id > 0;
                if same_digest || same_id {
                    println!();
                    println!("  [OK] FFmpeg is already up to date (build {build_date}).");
                    println!("       Location: {}", bin_live.display());
                    return Ok(true);
                }
            }
        }
    }

    let staging = exe_dir.join("_ffmpeg_staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| format!("Cannot create staging dir: {e}"))?;
    let zip_path = staging.join("ffmpeg.zip");

    println!(
        "  Downloading {} ({:.1} MB)...",
        asset.name,
        asset.size as f64 / 1_048_576.0
    );
    if let Err(e) = download_with_bar(&client, &asset.browser_download_url, &zip_path, asset.size) {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    if let Some(raw_digest) = &asset.digest {
        if let Some(expected_hex) = raw_digest.strip_prefix("sha256:") {
            print!("  Verifying SHA-256 checksum... ");
            let _ = io::stdout().flush();
            let actual = sha256_file(&zip_path)?;
            if !actual.eq_ignore_ascii_case(expected_hex) {
                let _ = fs::remove_dir_all(&staging);
                return Err("SHA-256 mismatch on downloaded FFmpeg zip.".into());
            }
            println!("VERIFIED");
        }
    }

    print!("  Extracting ffmpeg, ffprobe & DLLs... ");
    let _ = io::stdout().flush();
    let bin_new = exe_dir.join("bin_new");
    let _ = fs::remove_dir_all(&bin_new);
    fs::create_dir_all(&bin_new).map_err(|e| e.to_string())?;
    if let Err(e) = extract_ffmpeg_bin(&zip_path, &bin_new) {
        let _ = fs::remove_dir_all(&staging);
        let _ = fs::remove_dir_all(&bin_new);
        return Err(e);
    }
    let _ = fs::remove_dir_all(&staging);

    let meta = InstalledFfmpegMeta {
        asset_id: if asset.id > 0 { Some(asset.id) } else { None },
        updated_at: Some(asset.updated_at.clone()),
        digest: asset.digest.clone(),
        release_name: Some(rel.name.clone()),
    };
    if let Ok(raw) = serde_json::to_string_pretty(&meta) {
        let _ = fs::write(bin_new.join("ffmpeg-release.json"), raw);
    }

    let bin_old = exe_dir.join("bin_old");
    let _ = fs::remove_dir_all(&bin_old);
    if bin_live.exists() {
        if let Err(e) = fs::rename(&bin_live, &bin_old) {
            let _ = fs::remove_dir_all(&bin_new);
            return Err(format!("Cannot swap bin/ (close running FFmpeg first): {e}"));
        }
    }
    if let Err(e) = fs::rename(&bin_new, &bin_live) {
        if bin_old.exists() {
            let _ = fs::rename(&bin_old, &bin_live);
        }
        let _ = fs::remove_dir_all(&bin_new);
        return Err(format!("Failed activating bin/: {e}"));
    }
    let _ = fs::remove_dir_all(&bin_old);
    println!("DONE!");
    println!("  [OK] FFmpeg (SVT-AV1-Essential build {build_date}) updated in {}", bin_live.display());
    Ok(true)
}

fn swap_binary_atomically(staged: &Path, target: &Path) -> Result<(), String> {
    let backup = target.with_extension("exe.old");
    let _ = fs::remove_file(&backup);

    if target.is_file() {
        fs::rename(target, &backup).map_err(|e| format!("Failed backing up current exe: {e}"))?;
    }

    let install_res: io::Result<()> = fs::rename(staged, target).or_else(|_| {
        fs::copy(staged, target)?;
        let _ = fs::remove_file(staged);
        Ok(())
    });

    if let Err(e) = install_res {
        // Automatic rollback!
        if backup.is_file() {
            let _ = fs::rename(&backup, target);
        }
        return Err(format!("Failed installing new binary (rolled back): {e}"));
    }
    let _ = fs::remove_file(&backup);
    Ok(())
}

fn download_with_bar(
    client: &reqwest::blocking::Client,
    url: &str,
    dest: &Path,
    expected_size: u64,
) -> Result<(), String> {
    let mut resp = client
        .get(url)
        .send()
        .map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let total = resp.content_length().unwrap_or(expected_size);
    let mut out = File::create(dest).map_err(|e| format!("Create file failed: {e}"))?;
    let mut buf = [0u8; 65536];
    let mut done: u64 = 0;

    loop {
        let n = resp.read(&mut buf).map_err(|e| format!("Read error: {e}"))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])
            .map_err(|e| format!("Write error: {e}"))?;
        done += n as u64;
        if total > 0 {
            let pct = ((done as f64 / total as f64) * 100.0).min(100.0);
            let filled = ((pct / 100.0) * 28.0).round() as usize;
            let bar = format!("{}{}", "#".repeat(filled), "-".repeat(28 - filled));
            print!(
                "\r  [{bar}] {:5.1}% ({:.1}/{:.1} MB)",
                pct,
                done as f64 / 1_048_576.0,
                total as f64 / 1_048_576.0
            );
            let _ = io::stdout().flush();
        }
    }
    println!();
    Ok(())
}

fn extract_flat_zip(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = Path::new(entry.name()).file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.contains("..") {
            continue;
        }
        let mut out = File::create(dest.join(name)).map_err(|e| e.to_string())?;
        io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn extract_ffmpeg_bin(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let p = entry.name().replace('\\', "/");
        if !p.contains("/bin/") {
            continue;
        }
        let Some(fname) = Path::new(&p).file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let low = fname.to_ascii_lowercase();
        if low == "ffplay.exe" || !(low.ends_with(".exe") || low.ends_with(".dll")) {
            continue;
        }
        let mut out = File::create(dest.join(fname)).map_err(|e| e.to_string())?;
        io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn find_checksum(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 && parts[1].trim_start_matches('*').eq_ignore_ascii_case(filename) {
            return Some(parts[0].to_string());
        }
    }
    None
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn is_file_unlocked(path: &Path) -> bool {
    if !path.exists() {
        return true;
    }
    OpenOptions::new().write(true).open(path).is_ok()
}

fn wait_until_writable(path: &Path, timeout: Duration) -> Result<(), String> {
    let start = std::time::Instant::now();
    while start.elapsed() < timeout {
        if is_file_unlocked(path) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(200));
    }
    Err(format!("Timed out waiting for {} to close.", path.display()))
}

#[cfg(windows)]
fn wait_for_pid_exit(pid: u32, timeout: Duration) {
    use core::ffi::c_void;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    unsafe {
        let h = OpenProcess(SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, timeout.as_millis().min(u32::MAX as u128) as u32);
            CloseHandle(h);
        }
    }
    thread::sleep(Duration::from_millis(300));
}

#[cfg(not(windows))]
fn wait_for_pid_exit(_pid: u32, _timeout: Duration) {
    thread::sleep(Duration::from_millis(300));
}
