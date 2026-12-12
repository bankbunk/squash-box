use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::models::{AppSettings, OutputMode, QueueItem, QueueSortMode};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedQueue {
    #[serde(default)]
    pub sort_mode: QueueSortMode,
    #[serde(default)]
    pub items: Vec<QueueItem>,
}

static TMP_WRITE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub exe_dir: PathBuf,
    pub data_dir: PathBuf,
    pub portable_mode: bool,
}

impl AppPaths {
    pub fn resolve() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

        if is_dir_writable(&exe_dir) {
            Self {
                data_dir: exe_dir.clone(),
                exe_dir,
                portable_mode: true,
            }
        } else {
            let fallback = fallback_appdata_dir();
            let _ = fs::create_dir_all(&fallback);
            Self {
                exe_dir,
                data_dir: fallback,
                portable_mode: false,
            }
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn queue_file(&self) -> PathBuf {
        self.data_dir.join("queue.json")
    }

    pub fn probe_cache_file(&self) -> PathBuf {
        self.data_dir.join("cache").join("probe-cache.json")
    }

    pub fn thumbs_dir(&self) -> PathBuf {
        self.data_dir.join("cache").join("thumbs")
    }

    pub fn bin_dir(&self) -> PathBuf {
        self.exe_dir.join("bin")
    }

    pub fn updater_exe(&self) -> PathBuf {
        self.exe_dir.join("SquashBox-Updater.exe")
    }

    pub fn find_binary(&self, stem: &str) -> Option<PathBuf> {
        let file = if cfg!(windows) {
            format!("{stem}.exe")
        } else {
            stem.to_string()
        };

        let candidates = [self.exe_dir.join("bin").join(&file), self.exe_dir.join(&file)];
        for c in candidates {
            if c.is_file() {
                return Some(c);
            }
        }

        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let candidate = dir.join(&file);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        None
    }

    /// Complete a staged self-update of `SquashBox-Updater.exe` safely and clean stale staging folders.
    pub fn finalize_staged_updater(&self) {
        let staged = self.exe_dir.join("SquashBox-Updater.new.exe");
        let target = self.updater_exe();
        if staged.is_file() {
            let _ = fs::remove_file(&target);
            if fs::rename(&staged, &target).is_err() {
                if fs::copy(&staged, &target).is_ok() {
                    let _ = fs::remove_file(&staged);
                }
            }
        }
        let old_exe = self.exe_dir.join("SquashBox.exe.old");
        if old_exe.is_file() {
            let _ = fs::remove_file(&old_exe);
        }
        for stale in ["_ffmpeg_staging", "_update_staging", "bin_new", "bin_old"] {
            let d = self.exe_dir.join(stale);
            if d.is_dir() {
                let _ = fs::remove_dir_all(&d);
            }
        }
    }

    pub fn load_settings(&self) -> AppSettings {
        let path = self.settings_file();
        match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<AppSettings>(&raw).unwrap_or_default(),
            Err(_) => AppSettings::default(),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), String> {
        atomic_write_json(&self.settings_file(), settings)
    }

    pub fn load_queue_state(&self) -> (Vec<QueueItem>, QueueSortMode) {
        let path = self.queue_file();
        let Ok(raw) = fs::read_to_string(&path) else {
            return (Vec::new(), QueueSortMode::Default);
        };
        if let Ok(pq) = serde_json::from_str::<PersistedQueue>(&raw) {
            let mode = if pq.items.is_empty() {
                QueueSortMode::Default
            } else {
                pq.sort_mode
            };
            return (pq.items, mode);
        }
        // Backward compatibility with legacy v1.0–v1.1.2 array-only queue.json
        let items = serde_json::from_str::<Vec<QueueItem>>(&raw).unwrap_or_default();
        (items, QueueSortMode::Default)
    }

    pub fn save_queue_state(&self, items: &[QueueItem], sort_mode: QueueSortMode) -> Result<(), String> {
        let payload = PersistedQueue {
            sort_mode: if items.is_empty() {
                QueueSortMode::Default
            } else {
                sort_mode
            },
            items: items.to_vec(),
        };
        if items.len() > 200 {
            atomic_write_json_compact(&self.queue_file(), &payload)
        } else {
            atomic_write_json(&self.queue_file(), &payload)
        }
    }
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".squash_probe_{}.tmp", std::process::id()));
    match fs::write(&probe, b"ok") {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn fallback_appdata_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("SquashBox");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config").join("squash-box");
    }
    PathBuf::from(".")
}

fn atomic_write_json<T: Serialize + ?Sized>(path: &Path, val: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let json = serde_json::to_string_pretty(val).map_err(|e| e.to_string())?;
    write_json_str_atomic(path, &json)
}

fn atomic_write_json_compact<T: Serialize + ?Sized>(path: &Path, val: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let json = serde_json::to_string(val).map_err(|e| e.to_string())?;
    write_json_str_atomic(path, &json)
}

fn write_json_str_atomic(path: &Path, json: &str) -> Result<(), String> {
    let seq = TMP_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{}.{seq}.tmp", std::process::id()));
    fs::write(&tmp, json).map_err(|e| format!("Failed writing {}: {e}", tmp.display()))?;
    if fs::rename(&tmp, path).is_err() {
        fs::copy(&tmp, path).map_err(|e| format!("Failed saving {}: {e}", path.display()))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct ResolvedOutput {
    pub output_dir: PathBuf,
    pub temp_path: PathBuf,
    pub keep_final_path: PathBuf,
    pub replace_final_path: PathBuf,
}

/// Computes collision-safe temporary, keep-original, and replace-original paths on the target drive.
pub fn resolve_output_paths(
    input_path: &Path,
    relative_dir: &str,
    settings: &AppSettings,
    container: &str,
    job_id: &str,
) -> Result<ResolvedOutput, String> {
    let input_parent = input_path
        .parent()
        .ok_or_else(|| "Input path has no parent directory".to_string())?;
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("video");

    let output_dir = match settings.output_mode {
        OutputMode::SameFolder => input_parent.to_path_buf(),
        OutputMode::Subfolder => {
            let sub = sanitize_folder_segment(&settings.subfolder_name, "Squashed");
            input_parent.join(sub)
        }
        OutputMode::CustomFolder => {
            let base = settings.custom_output_dir.trim();
            if base.is_empty() {
                input_parent.to_path_buf()
            } else {
                let base_path = PathBuf::from(base);
                if settings.preserve_folder_tree && !relative_dir.is_empty() {
                    base_path.join(relative_dir)
                } else {
                    base_path
                }
            }
        }
    };

    fs::create_dir_all(&output_dir)
        .map_err(|e| format!("Cannot create output directory {}: {e}", output_dir.display()))?;

    let suffix = if settings.config.video_codec == "none" {
        String::new()
    } else if settings.config.video_codec == "libx265" && settings.filename_suffix == " [AV1]" {
        " [HEVC]".to_string()
    } else if settings.filename_suffix.trim().is_empty() && settings.output_mode == OutputMode::SameFolder {
        " [AV1]".to_string()
    } else {
        settings.filename_suffix.clone()
    };

    let same_dir = same_directory(input_parent, &output_dir);

    let keep_base = if same_dir {
        if !suffix.is_empty() && stem.to_ascii_lowercase().ends_with(&suffix.to_ascii_lowercase()) {
            format!("{stem}.{container}")
        } else {
            format!("{stem}{suffix}.{container}")
        }
    } else {
        format!("{stem}.{container}")
    };
    let keep_final_path = unique_path(&output_dir.join(keep_base), Some(input_path));

    let replace_candidate = output_dir.join(format!("{stem}.{container}"));
    let replace_final_path = if same_dir {
        // When replacing in the same folder: if target == input (same ext), it replaces input cleanly.
        // If target != input (e.g. .mkv -> .mp4) and .mp4 already exists, pick a unique name instead of clobbering.
        if paths_equal_case_insensitive(&replace_candidate, input_path) || !replace_candidate.exists() {
            replace_candidate
        } else {
            unique_path(&replace_candidate, None)
        }
    } else {
        unique_path(&replace_candidate, Some(input_path))
    };

    let short_id = &job_id[..job_id.len().min(8)];
    let temp_name = format!(".{stem}.{short_id}.squash.tmp.{container}");
    let temp_path = output_dir.join(temp_name);

    Ok(ResolvedOutput {
        output_dir,
        temp_path,
        keep_final_path,
        replace_final_path,
    })
}

fn sanitize_folder_segment(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        fallback.to_string()
    } else {
        cleaned
    }
}

fn same_directory(a: &Path, b: &Path) -> bool {
    let ca = fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    paths_equal_case_insensitive(&ca, &cb)
}

pub fn paths_equal_case_insensitive(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_ascii_lowercase() == b.to_string_lossy().to_ascii_lowercase()
    } else {
        a == b
    }
}

pub fn unique_path(desired: &Path, avoid: Option<&Path>) -> PathBuf {
    let conflicts = |p: &Path| -> bool {
        if let Some(av) = avoid {
            if paths_equal_case_insensitive(p, av) {
                return true;
            }
        }
        p.exists()
    };

    if !conflicts(desired) {
        return desired.to_path_buf();
    }

    let parent = desired.parent().unwrap_or_else(|| Path::new("."));
    let stem = desired.file_stem().and_then(|s| s.to_str()).unwrap_or("output");
    let ext = desired.extension().and_then(|s| s.to_str()).unwrap_or("mp4");

    for n in 2..=9999 {
        let cand = parent.join(format!("{stem} ({n}).{ext}"));
        if !conflicts(&cand) {
            return cand;
        }
    }
    desired.to_path_buf()
}
