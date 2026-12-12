use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::models::{
    is_video_extension, AppSettings, ItemStatus, OutputMode, QueueItem, QueueSortMode,
    SavedQueueSummary,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedQueue {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub sort_mode: QueueSortMode,
    #[serde(default)]
    pub source_folders: Vec<String>,
    #[serde(default)]
    pub items: Vec<QueueItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueuesIndex {
    #[serde(default)]
    pub last_active_queue_id: Option<String>,
    #[serde(default)]
    pub queues: Vec<SavedQueueSummary>,
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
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

    pub fn queues_dir(&self) -> PathBuf {
        self.data_dir.join("queues")
    }

    pub fn queues_index_file(&self) -> PathBuf {
        self.queues_dir().join("index.json")
    }

    pub fn queue_slot_file(&self, id: &str) -> PathBuf {
        let safe = sanitize_folder_segment(id, "queue");
        self.queues_dir().join(format!("{safe}.json"))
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

    pub fn load_queues_index_or_migrate(&self) -> QueuesIndex {
        let index_path = self.queues_index_file();
        if index_path.is_file() {
            if let Ok(raw) = fs::read_to_string(&index_path) {
                if let Ok(mut idx) = serde_json::from_str::<QueuesIndex>(&raw) {
                    idx.queues.retain(|q| !q.id.is_empty() && self.queue_slot_file(&q.id).is_file());
                    idx.queues.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms));
                    if let Some(ref last) = idx.last_active_queue_id {
                        if !idx.queues.iter().any(|q| &q.id == last) {
                            idx.last_active_queue_id = None;
                        }
                    }
                    return idx;
                }
            }
        }

        // One-time seamless migration from legacy single queue.json (v1.0–v1.1.3)
        let legacy_path = self.queue_file();
        if legacy_path.is_file() {
            let (items, sort_mode) = self.load_legacy_queue_file(&legacy_path);
            if !items.is_empty() {
                let (name, source_folders) = infer_queue_name_and_roots_from_items(&items);
                let id = "ql_migrated".to_string();
                let payload = PersistedQueue {
                    name: name.clone(),
                    sort_mode,
                    source_folders: source_folders.clone(),
                    items: items.clone(),
                };
                if self.save_queue_slot(&id, &payload).is_ok() {
                    let summary = summarize_queue(
                        &id,
                        &name,
                        sort_mode,
                        &source_folders,
                        &items,
                        now_unix_ms(),
                    );
                    let idx = QueuesIndex {
                        last_active_queue_id: Some(id),
                        queues: vec![summary],
                    };
                    if self.save_queues_index(&idx).is_ok() {
                        let _ = fs::remove_file(&legacy_path);
                    }
                    return idx;
                }
            } else {
                let empty = QueuesIndex::default();
                let _ = self.save_queues_index(&empty);
                let _ = fs::remove_file(&legacy_path);
            }
        }

        QueuesIndex::default()
    }

    fn load_legacy_queue_file(&self, path: &Path) -> (Vec<QueueItem>, QueueSortMode) {
        let Ok(raw) = fs::read_to_string(path) else {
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
        let items = serde_json::from_str::<Vec<QueueItem>>(&raw).unwrap_or_default();
        (items, QueueSortMode::Default)
    }

    pub fn save_queues_index(&self, index: &QueuesIndex) -> Result<(), String> {
        atomic_write_json(&self.queues_index_file(), index)
    }

    pub fn load_queue_slot(&self, id: &str) -> Option<PersistedQueue> {
        let path = self.queue_slot_file(id);
        let raw = fs::read_to_string(&path).ok()?;
        serde_json::from_str::<PersistedQueue>(&raw).ok()
    }

    pub fn save_queue_slot(&self, id: &str, payload: &PersistedQueue) -> Result<(), String> {
        let path = self.queue_slot_file(id);
        if payload.items.len() > 200 {
            atomic_write_json_compact(&path, payload)
        } else {
            atomic_write_json(&path, payload)
        }
    }

    pub fn delete_queue_slot(&self, id: &str) {
        let _ = fs::remove_file(self.queue_slot_file(id));
    }
}

pub fn summarize_queue(
    id: &str,
    name: &str,
    sort_mode: QueueSortMode,
    source_folders: &[String],
    items: &[QueueItem],
    updated_at_ms: u64,
) -> SavedQueueSummary {
    let mut queued_count = 0usize;
    let mut done_count = 0usize;
    let mut skipped_count = 0usize;
    let mut error_count = 0usize;
    let mut total_input_bytes = 0u64;
    let mut total_saved_bytes = 0i64;

    for it in items {
        total_input_bytes = total_input_bytes.saturating_add(it.input_size_bytes);
        match it.status {
            ItemStatus::Queued | ItemStatus::Probing | ItemStatus::Encoding | ItemStatus::Verifying => {
                queued_count += 1;
            }
            ItemStatus::Done => {
                done_count += 1;
                if let Some(sb) = it.saved_bytes {
                    total_saved_bytes = total_saved_bytes.saturating_add(sb);
                }
            }
            ItemStatus::Skipped => skipped_count += 1,
            ItemStatus::Error | ItemStatus::Cancelled => error_count += 1,
        }
    }

    SavedQueueSummary {
        id: id.to_string(),
        name: name.to_string(),
        sort_mode,
        total_count: items.len(),
        queued_count,
        done_count,
        skipped_count,
        error_count,
        total_input_bytes,
        total_saved_bytes,
        source_folders: source_folders.to_vec(),
        updated_at_ms,
    }
}

pub fn make_unique_queue_name(base: &str, existing_names: &[String]) -> String {
    let cleaned = clamp_queue_name(base);
    let root = if cleaned.is_empty() {
        "Quick Batch".to_string()
    } else {
        cleaned
    };
    let exists = |cand: &str| existing_names.iter().any(|e| e.eq_ignore_ascii_case(cand));
    if !exists(&root) {
        return root;
    }
    for n in 2..=999 {
        let cand = format!("{root} ({n})");
        if !exists(&cand) {
            return cand;
        }
    }
    root
}

pub fn clamp_queue_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= 48 {
        trimmed.to_string()
    } else {
        let s: String = trimmed.chars().take(47).collect();
        format!("{}…", s.trim_end())
    }
}

pub fn infer_queue_name_from_inputs(
    raw_paths: &[String],
    added_dirs: &[String],
    existing_names: &[String],
) -> String {
    let base = if !added_dirs.is_empty() {
        let first_name = Path::new(&added_dirs[0])
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Folder");
        if added_dirs.len() == 1 {
            first_name.to_string()
        } else {
            format!("{first_name} + {}", added_dirs.len() - 1)
        }
    } else if raw_paths.len() == 1 {
        Path::new(&raw_paths[0])
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Quick Batch")
            .to_string()
    } else {
        // Multiple loose files: if all share the same non-root parent folder, use its name
        let parents: Vec<String> = raw_paths
            .iter()
            .filter_map(|p| Path::new(p).parent())
            .filter_map(|d| d.file_name().and_then(|n| n.to_str()))
            .map(|s| s.to_string())
            .collect();
        if !parents.is_empty()
            && parents.len() == raw_paths.len()
            && parents.iter().all(|p| p.eq_ignore_ascii_case(&parents[0]))
        {
            parents[0].clone()
        } else {
            "Quick Batch".to_string()
        }
    };
    make_unique_queue_name(&base, existing_names)
}

pub fn infer_queue_name_and_roots_from_items(items: &[QueueItem]) -> (String, Vec<String>) {
    if items.is_empty() {
        return ("Quick Batch".to_string(), Vec::new());
    }
    if items.len() == 1 {
        let stem = Path::new(&items[0].input_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Previous Queue");
        return (clamp_queue_name(stem), Vec::new());
    }

    let mut common: Option<Vec<Component<'_>>> = None;
    for it in items {
        let Some(parent) = Path::new(&it.input_path).parent() else {
            common = Some(Vec::new());
            break;
        };
        let comps: Vec<Component<'_>> = parent.components().collect();
        match &mut common {
            None => common = Some(comps),
            Some(prefix) => {
                let mut keep = 0usize;
                for (a, b) in prefix.iter().zip(comps.iter()) {
                    let eq = a
                        .as_os_str()
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy());
                    if eq {
                        keep += 1;
                    } else {
                        break;
                    }
                }
                prefix.truncate(keep);
            }
        }
    }

    if let Some(prefix) = common {
        let has_normal = prefix.iter().any(|c| matches!(c, Component::Normal(_)));
        if has_normal {
            let mut pb = PathBuf::new();
            for c in &prefix {
                pb.push(c.as_os_str());
            }
            if let Some(name) = pb.file_name().and_then(|s| s.to_str()) {
                let roots = if items.len() >= 3 && pb.is_dir() {
                    vec![pb.to_string_lossy().to_string()]
                } else {
                    Vec::new()
                };
                return (clamp_queue_name(name), roots);
            }
        }
    }

    ("Previous Queue".to_string(), Vec::new())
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

pub fn stem_similarity_score(a_name: &str, b_name: &str) -> f64 {
    let norm = |s: &str| -> String {
        let stem = Path::new(s)
            .file_stem()
            .and_then(|x| x.to_str())
            .unwrap_or(s);
        stem.chars()
            .map(|c| {
                if c.is_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    ' '
                }
            })
            .collect::<String>()
    };
    let na = norm(a_name);
    let nb = norm(b_name);
    let ca: String = na.chars().filter(|c| !c.is_whitespace()).collect();
    let cb: String = nb.chars().filter(|c| !c.is_whitespace()).collect();
    if ca.is_empty() || cb.is_empty() {
        return 0.0;
    }
    if ca == cb {
        return 1.0;
    }
    if ca.contains(&cb) || cb.contains(&ca) {
        let min_l = ca.len().min(cb.len()) as f64;
        let max_l = ca.len().max(cb.len()) as f64;
        return (min_l / max_l).max(0.75);
    }
    let ta: HashSet<&str> = na.split_whitespace().collect();
    let tb: HashSet<&str> = nb.split_whitespace().collect();
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let inter = ta.intersection(&tb).count() as f64;
    let union = ta.union(&tb).count() as f64;
    inter / union
}

/// Searches ONLY `old_path`'s parent folder for an untracked video matching the missing file's
/// fingerprint (`size` + `mtime`, or unique `size >= 1 MB` + stem similarity) so in-place renames
/// like `foo.m4v.m4v` -> `foo.m4v` self-heal with zero false positives.
pub fn find_renamed_in_same_dir(
    old_path: &Path,
    expected_size: u64,
    expected_mtime_ms: u64,
    occupied_lower: &HashSet<String>,
) -> Option<(PathBuf, u64)> {
    if expected_size == 0 {
        return None;
    }
    let parent = old_path.parent()?;
    let read_dir = fs::read_dir(parent).ok()?;
    let old_lower = old_path.to_string_lossy().to_ascii_lowercase();
    let old_name = old_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let mut exact_size_and_mtime: Vec<(PathBuf, u64, f64)> = Vec::new();
    let mut exact_size_only: Vec<(PathBuf, u64, f64)> = Vec::new();

    for entry in read_dir.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !is_video_extension(ext) {
            continue;
        }
        let p_low = p.to_string_lossy().to_ascii_lowercase();
        if p_low == old_lower || occupied_lower.contains(&p_low) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.len() != expected_size {
            continue;
        }
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let cand_name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let sim = stem_similarity_score(old_name, cand_name);

        if expected_mtime_ms > 0 && mtime_ms > 0 && mtime_ms.abs_diff(expected_mtime_ms) <= 2_000 {
            exact_size_and_mtime.push((p, mtime_ms, sim));
        } else {
            exact_size_only.push((p, mtime_ms, sim));
        }
    }

    if !exact_size_and_mtime.is_empty() {
        exact_size_and_mtime.sort_by(|a, b| {
            b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal)
        });
        let best = exact_size_and_mtime.remove(0);
        return Some((best.0, best.1));
    }

    // Tier 2 fallback: unique same-folder exact byte-size match (>= 1 MB) when mtime wasn't stored
    // or was touched, provided the filename is also plausibly related.
    if exact_size_only.len() == 1 && expected_size >= 1_000_000 {
        let cand = exact_size_only.remove(0);
        if expected_mtime_ms == 0 || cand.2 >= 0.45 {
            return Some((cand.0, cand.1));
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_item(path: &str, status: ItemStatus) -> QueueItem {
        QueueItem {
            id: "q_1".into(),
            input_path: path.into(),
            file_name: "a.mp4".into(),
            relative_dir: String::new(),
            input_size_bytes: 1_000_000,
            probe: None,
            status,
            output_path: None,
            output_size_bytes: None,
            saved_bytes: None,
            saved_pct: None,
            elapsed_sec: None,
            verified: false,
            original_deleted: false,
            force_encode: false,
            added_seq: 1,
            finished_seq: 0,
            mtime_ms: 0,
            note: None,
            error: None,
        }
    }

    #[test]
    fn infers_common_folder_name_and_dedupes_names() {
        let items = vec![
            dummy_item("I:\\Dream Box\\ASMR\\sub1\\a.mp4", ItemStatus::Queued),
            dummy_item("I:\\Dream Box\\ASMR\\b.mp4", ItemStatus::Done),
        ];
        let (name, _) = infer_queue_name_and_roots_from_items(&items);
        assert_eq!(name, "ASMR");

        let existing = vec!["ASMR".to_string(), "ASMR (2)".to_string()];
        assert_eq!(make_unique_queue_name("ASMR", &existing), "ASMR (3)");
        assert_eq!(make_unique_queue_name("  ", &existing), "Quick Batch");
    }

    #[test]
    fn migrates_legacy_queue_json_once_into_queues_dir() {
        let root = std::env::temp_dir().join(format!(
            "squash_box_mig_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let paths = AppPaths {
            exe_dir: root.clone(),
            data_dir: root.clone(),
            portable_mode: true,
        };

        let legacy_items = vec![
            dummy_item("I:\\Videos\\Clips\\a.mp4", ItemStatus::Queued),
            dummy_item("I:\\Videos\\Clips\\b.mp4", ItemStatus::Done),
        ];
        let legacy_json = serde_json::to_string(&legacy_items).unwrap();
        fs::write(paths.queue_file(), legacy_json).unwrap();

        let idx = paths.load_queues_index_or_migrate();
        assert_eq!(idx.queues.len(), 1);
        assert_eq!(idx.queues[0].name, "Clips");
        assert_eq!(idx.queues[0].queued_count, 1);
        assert_eq!(idx.queues[0].done_count, 1);
        assert!(!paths.queue_file().exists());
        assert!(paths.queues_index_file().is_file());
        assert!(paths.load_queue_slot(&idx.queues[0].id).is_some());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn finds_renamed_file_in_same_folder_by_size_and_mtime() {
        let root = std::env::temp_dir().join(format!(
            "squash_box_rename_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let renamed = root.join("Stress Relief ASMR.m4v");
        let other = root.join("Unrelated Clip.mp4");
        fs::write(&renamed, vec![42u8; 4096]).unwrap();
        fs::write(&other, vec![7u8; 2048]).unwrap();

        let meta = fs::metadata(&renamed).unwrap();
        let mtime = meta
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;

        let old_path = root.join("Stress Relief ASMR.m4v.m4v");
        let occupied = HashSet::new();
        let found = find_renamed_in_same_dir(&old_path, 4096, mtime, &occupied);
        assert_eq!(found.as_ref().map(|(p, _)| p.clone()), Some(renamed.clone()));

        // Already-tracked file must never be stolen by another missing entry
        let mut occupied2 = HashSet::new();
        occupied2.insert(renamed.to_string_lossy().to_ascii_lowercase());
        assert!(find_renamed_in_same_dir(&old_path, 4096, mtime, &occupied2).is_none());

        // Different size must never match
        assert!(find_renamed_in_same_dir(&old_path, 9999, mtime, &occupied).is_none());

        let _ = fs::remove_dir_all(&root);
    }
}
