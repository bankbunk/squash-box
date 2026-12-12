use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::fast_probe::file_mtime_ms;
use crate::models::CpuPriority;
use crate::win_native::configure_tokio_hidden_command;

const MAX_CACHED_THUMBS: usize = 3000;
const THUMB_CONCURRENCY_IDLE: usize = 4;
const THUMB_TIMEOUT_SECS: u64 = 10;
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub struct ThumbManager {
    cache_dir: PathBuf,
    sem: Arc<Semaphore>,
}

impl ThumbManager {
    pub fn new(cache_dir: PathBuf) -> Self {
        let dir_clone = cache_dir.clone();
        std::thread::spawn(move || {
            prune_cache_if_needed(&dir_clone, MAX_CACHED_THUMBS);
        });
        Self {
            cache_dir,
            sem: Arc::new(Semaphore::new(THUMB_CONCURRENCY_IDLE)),
        }
    }

    pub async fn get_thumbnail_data_url(
        &self,
        ffmpeg_bin: &Path,
        media_path: &Path,
        duration_sec: f64,
        is_encoding: bool,
    ) -> Result<Option<String>, String> {
        let meta = match tokio::fs::metadata(media_path).await {
            Ok(m) if m.is_file() => m,
            _ => return Ok(None),
        };
        let size = meta.len();
        let mtime = file_mtime_ms(&meta);
        let key = cache_key(media_path, size, mtime);
        let cached_file = self.cache_dir.join(format!("{key}.webp"));

        // Fast path: already cached on disk
        if let Ok(bytes) = tokio::fs::read(&cached_file).await {
            if bytes.len() > 64 {
                return Ok(Some(to_webp_data_url(&bytes)));
            }
        }

        // Throttle heavily while encoding (1 concurrent thumb worker) vs idle (4 concurrent)
        let permits = if is_encoding {
            THUMB_CONCURRENCY_IDLE as u32
        } else {
            1
        };
        let _permit = self
            .sem
            .acquire_many(permits)
            .await
            .map_err(|_| "Thumbnail worker unavailable".to_string())?;

        // Re-check cache after acquiring semaphore in case a duplicate request just populated it
        if let Ok(bytes) = tokio::fs::read(&cached_file).await {
            if bytes.len() > 64 {
                return Ok(Some(to_webp_data_url(&bytes)));
            }
        }

        let _ = tokio::fs::create_dir_all(&self.cache_dir).await;
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!("{key}.{}.{seq}.tmp.webp", std::process::id());
        let tmp_file = self.cache_dir.join(tmp_name);

        let seek_ts = compute_seek_sec(duration_sec);
        let mut ok = run_ffmpeg_thumb(ffmpeg_bin, media_path, &tmp_file, seek_ts, true).await;

        // Retry cleanly from 0s if fast keyframe seek landed past EOF or failed on short/unusual container
        if !ok && seek_ts > 0.0 {
            let _ = fs::remove_file(&tmp_file);
            ok = run_ffmpeg_thumb(ffmpeg_bin, media_path, &tmp_file, 0.0, false).await;
        }

        if !ok {
            let _ = fs::remove_file(&tmp_file);
            return Ok(None);
        }

        let bytes = match fs::read(&tmp_file) {
            Ok(b) if b.len() > 64 => b,
            _ => {
                let _ = fs::remove_file(&tmp_file);
                return Ok(None);
            }
        };

        if fs::rename(&tmp_file, &cached_file).is_err() {
            let _ = fs::copy(&tmp_file, &cached_file);
            let _ = fs::remove_file(&tmp_file);
        }

        Ok(Some(to_webp_data_url(&bytes)))
    }

    pub fn clear_cache(&self) -> Result<usize, String> {
        if !self.cache_dir.is_dir() {
            return Ok(0);
        }
        let mut removed = 0usize;
        let entries = fs::read_dir(&self.cache_dir)
            .map_err(|e| format!("Could not read thumbnail cache: {e}"))?;
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() && fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

fn compute_seek_sec(duration_sec: f64) -> f64 {
    if duration_sec > 2.0 {
        (duration_sec * 0.12).clamp(0.5, 10.0)
    } else if duration_sec > 0.3 {
        duration_sec * 0.25
    } else {
        0.0
    }
}

async fn run_ffmpeg_thumb(
    ffmpeg_bin: &Path,
    media_path: &Path,
    out_path: &Path,
    seek_sec: f64,
    fast_seek: bool,
) -> bool {
    let mut cmd = tokio::process::Command::new(ffmpeg_bin);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"]);
    if seek_sec > 0.0 {
        if fast_seek {
            cmd.arg("-noaccurate_seek");
        }
        cmd.args(["-ss", &format!("{seek_sec:.2}")]);
    }
    cmd.arg("-i");
    cmd.arg(media_path);
    cmd.args([
        "-an",
        "-sn",
        "-dn",
        "-frames:v",
        "1",
        "-vf",
        "scale='min(240,iw)':'min(240,ih)':force_original_aspect_ratio=decrease:flags=fast_bilinear",
        "-c:v",
        "libwebp",
        "-quality",
        "72",
    ]);
    cmd.arg(out_path);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_tokio_hidden_command(&mut cmd, Some(&CpuPriority::Eco));

    let Ok(mut child) = cmd.spawn() else {
        return false;
    };

    let waited = tokio::time::timeout(Duration::from_secs(THUMB_TIMEOUT_SECS), child.wait()).await;
    match waited {
        Ok(Ok(status)) if status.success() => fs::metadata(out_path)
            .map(|m| m.len() > 64)
            .unwrap_or(false),
        _ => {
            let _ = child.kill().await;
            false
        }
    }
}

fn cache_key(media_path: &Path, size: u64, mtime_ms: u64) -> String {
    let mut h = Sha256::new();
    h.update(media_path.to_string_lossy().to_ascii_lowercase().as_bytes());
    h.update(b"|");
    h.update(size.to_le_bytes());
    h.update(mtime_ms.to_le_bytes());
    let digest = h.finalize();
    let mut out = String::with_capacity(20);
    for b in &digest[..10] {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn prune_cache_if_needed(dir: &Path, max_files: usize) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, SystemTime)> = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_file() {
            // Remove any stale temp thumbnails from crashed sessions
            if p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.contains(".tmp."))
                .unwrap_or(false)
            {
                let _ = fs::remove_file(&p);
                continue;
            }
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            files.push((p, mtime));
        }
    }
    if files.len() <= max_files {
        return;
    }
    files.sort_by_key(|(_, t)| *t);
    let to_remove = files.len() - max_files;
    for (p, _) in files.into_iter().take(to_remove) {
        let _ = fs::remove_file(p);
    }
}

fn to_webp_data_url(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(23 + ((bytes.len() + 2) / 3) * 4);
    s.push_str("data:image/webp;base64,");
    base64_encode_into(bytes, &mut s);
    s
}

fn base64_encode_into(input: &[u8], out: &mut String) {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | (input[i + 2] as u32);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = input.len() - i;
    if rem == 1 {
        let n = (input[i] as u32) << 16;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_encoder_matches_rfc4648() {
        let encode = |b: &[u8]| {
            let mut s = String::new();
            base64_encode_into(b, &mut s);
            s
        };
        assert_eq!(encode(b""), "");
        assert_eq!(encode(b"f"), "Zg==");
        assert_eq!(encode(b"fo"), "Zm8=");
        assert_eq!(encode(b"foo"), "Zm9v");
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(encode(b"RIFF\x00\x01\x02WEBP"), "UklGRgABAldFQlA=");
    }

    #[test]
    fn seek_timestamp_handles_short_and_long_clips() {
        assert_eq!(compute_seek_sec(0.0), 0.0);
        assert!((compute_seek_sec(1.0) - 0.25).abs() < 0.01);
        assert!((compute_seek_sec(60.0) - 7.2).abs() < 0.01);
        assert!((compute_seek_sec(1800.0) - 10.0).abs() < 0.01);
    }
}
