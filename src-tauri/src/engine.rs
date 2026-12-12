use std::collections::HashMap;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{Mutex, Notify, RwLock};
use tokio::task::JoinSet;
use uuid::Uuid;
use walkdir::WalkDir;

use crate::fast_probe::{
    file_mtime_ms, sort_items_by_mode, try_fast_probe_mp4, ProbeCache,
};
use crate::ffmpeg::{
    build_ffmpeg_args, compute_svt_lp, describe_source, describe_target, probe_media,
    probe_media_quick, resolve_container, should_skip_already_av1, verify_encoded_file,
};
use crate::models::{
    is_video_extension, ActiveWorkerState, AfterFinishAction, AppSettings, DeleteMode,
    EncoderConfig, ItemStatus, MediaProbe, QueueItem, QueueSnapshot, QueueSortMode, RescanReport,
    SavedQueueSummary, StartupBehavior, SystemProfile, WorkerProgressEvent,
};
use crate::paths::{
    clamp_queue_name, find_renamed_in_same_dir, infer_queue_name_from_inputs, now_unix_ms,
    resolve_output_paths, stem_similarity_score, summarize_queue, AppPaths, PersistedQueue,
    QueuesIndex,
};
use crate::thumbs::ThumbManager;
use crate::win_native::{
    configure_tokio_hidden_command, execute_after_finish, free_disk_bytes, resume_process,
    set_sleep_prevention, suspend_process, JobGuard,
};

struct WorkerControl {
    pid: Option<u32>,
    paused: bool,
    paused_since: Option<Instant>,
    paused_accum_ms: u64,
    skip_requested: bool,
    stop_requested: bool,
    temp_path: Option<PathBuf>,
}

struct QueueSavePacket {
    slot: Option<(String, PersistedQueue)>,
    delete_slot_id: Option<String>,
    index: QueuesIndex,
}

impl QueueSavePacket {
    fn persist(self, paths: &AppPaths) {
        if let Some(del_id) = self.delete_slot_id {
            paths.delete_queue_slot(&del_id);
        }
        if let Some((id, payload)) = self.slot {
            let _ = paths.save_queue_slot(&id, &payload);
        }
        let _ = paths.save_queues_index(&self.index);
    }
}

struct EngineInner {
    active_queue_id: Option<String>,
    active_queue_name: String,
    active_source_folders: Vec<String>,
    saved_queues: Vec<SavedQueueSummary>,
    running: bool,
    global_paused: bool,
    stopping: bool,
    stop_after_current: bool,
    active_worker_tasks: usize,
    items: Vec<QueueItem>,
    next_seq: u64,
    next_finished_seq: u64,
    sort_mode: QueueSortMode,
    probing_remaining: usize,
    probe_generation: u64,
    workers: HashMap<usize, ActiveWorkerState>,
    controls: HashMap<usize, WorkerControl>,
    settings: AppSettings,
    system: SystemProfile,
    pending_power_action: Option<AfterFinishAction>,
    session_completed_ok: usize,
}

impl EngineInner {
    fn sync_active_to_index(&mut self, touch_timestamp: bool) -> QueueSavePacket {
        let mut delete_slot_id = None;
        let mut slot = None;

        if let Some(id) = self.active_queue_id.clone() {
            if self.items.is_empty() {
                self.saved_queues.retain(|q| q.id != id);
                self.active_queue_id = None;
                self.active_queue_name.clear();
                self.active_source_folders.clear();
                self.sort_mode = QueueSortMode::Default;
                delete_slot_id = Some(id);
            } else {
                let prev_ts = self
                    .saved_queues
                    .iter()
                    .find(|q| q.id == id)
                    .map(|q| q.updated_at_ms)
                    .unwrap_or(0);
                let ts = if touch_timestamp || prev_ts == 0 {
                    now_unix_ms()
                } else {
                    prev_ts
                };
                let summary = summarize_queue(
                    &id,
                    &self.active_queue_name,
                    self.sort_mode,
                    &self.active_source_folders,
                    &self.items,
                    ts,
                );
                if let Some(pos) = self.saved_queues.iter().position(|q| q.id == id) {
                    self.saved_queues[pos] = summary;
                } else {
                    self.saved_queues.push(summary);
                }
                self.saved_queues
                    .sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms));

                slot = Some((
                    id,
                    PersistedQueue {
                        name: self.active_queue_name.clone(),
                        sort_mode: self.sort_mode,
                        source_folders: self.active_source_folders.clone(),
                        items: self.items.clone(),
                    },
                ));
            }
        }

        let index = QueuesIndex {
            last_active_queue_id: self.active_queue_id.clone(),
            queues: self.saved_queues.clone(),
        };

        QueueSavePacket {
            slot,
            delete_slot_id,
            index,
        }
    }
}

fn normalize_loaded_items(
    items: &mut Vec<QueueItem>,
    sort_mode: QueueSortMode,
    cfg: &EncoderConfig,
    cache: &ProbeCache,
) -> (u64, u64) {
    for it in items.iter_mut() {
        if matches!(
            it.status,
            ItemStatus::Probing | ItemStatus::Encoding | ItemStatus::Verifying
        ) {
            it.status = ItemStatus::Queued;
        }
        if it.probe.is_none() {
            if let Some(hit) = cache.get(&it.input_path, it.input_size_bytes, it.mtime_ms) {
                it.probe = Some(hit);
            }
        }
    }
    if items.len() <= 200 {
        let mut occupied: std::collections::HashSet<String> = items
            .iter()
            .filter_map(|it| {
                let p = Path::new(&it.input_path);
                if p.exists() {
                    Some(it.input_path.to_ascii_lowercase())
                } else {
                    None
                }
            })
            .collect();
        for it in items.iter() {
            if let Some(ref op) = it.output_path {
                occupied.insert(op.to_ascii_lowercase());
            }
        }
        for it in items.iter_mut() {
            if it.status != ItemStatus::Queued {
                continue;
            }
            let p = Path::new(&it.input_path);
            if p.exists() {
                continue;
            }
            if let Some((new_path, new_mtime)) =
                find_renamed_in_same_dir(p, it.input_size_bytes, it.mtime_ms, &occupied)
            {
                let new_str = new_path.to_string_lossy().to_string();
                occupied.insert(new_str.to_ascii_lowercase());
                if let Some(name) = new_path.file_name().and_then(|n| n.to_str()) {
                    it.file_name = name.to_string();
                }
                it.input_path = new_str;
                it.mtime_ms = new_mtime;
            }
        }
        items.retain(|it| Path::new(&it.input_path).exists() || it.status == ItemStatus::Done);
    }
    let mut next_seq = items.iter().map(|i| i.added_seq).max().unwrap_or(0) + 1;
    for it in items.iter_mut() {
        if it.added_seq == 0 {
            it.added_seq = next_seq;
            next_seq += 1;
        }
    }
    let mut next_finished_seq = items.iter().map(|i| i.finished_seq).max().unwrap_or(0) + 1;
    for it in items.iter_mut() {
        let is_fin = matches!(
            it.status,
            ItemStatus::Done | ItemStatus::Skipped | ItemStatus::Error | ItemStatus::Cancelled
        );
        if is_fin && it.finished_seq == 0 {
            it.finished_seq = next_finished_seq;
            next_finished_seq += 1;
        }
    }
    sort_items_by_mode(items, sort_mode, cfg);
    (next_seq, next_finished_seq)
}

pub struct EngineHandle {
    inner: Arc<Mutex<EngineInner>>,
    paths: AppPaths,
    probe_cache: Arc<Mutex<ProbeCache>>,
    thumbs: Arc<ThumbManager>,
    bin_lock: Arc<RwLock<()>>,
    job_guard: Arc<JobGuard>,
    wake_workers: Arc<Notify>,
    running_flag: Arc<AtomicBool>,
    close_approved: Arc<AtomicBool>,
}

impl EngineHandle {
    pub fn new(paths: AppPaths, settings: AppSettings, system: SystemProfile) -> Self {
        let probe_cache = ProbeCache::load(&paths.probe_cache_file());
        let thumbs = Arc::new(ThumbManager::new(paths.thumbs_dir()));

        // Load multi-queue manifest (with automatic one-time migration from legacy queue.json).
        // Never auto-starts encoding on launch; only opens the last unfinished queue in idle state.
        let mut index = paths.load_queues_index_or_migrate();
        let mut active_queue_id: Option<String> = None;
        let mut active_queue_name = String::new();
        let mut active_source_folders: Vec<String> = Vec::new();
        let mut items: Vec<QueueItem> = Vec::new();
        let mut sort_mode = QueueSortMode::Default;
        let mut next_seq = 1u64;
        let mut next_finished_seq = 1u64;

        if settings.startup_behavior == StartupBehavior::OpenUnfinished {
            if let Some(last_id) = index.last_active_queue_id.clone() {
                let has_unfinished = index
                    .queues
                    .iter()
                    .find(|q| q.id == last_id)
                    .map(|q| q.queued_count > 0)
                    .unwrap_or(false);
                if has_unfinished {
                    if let Some(mut loaded) = paths.load_queue_slot(&last_id) {
                        let (ns, nfs) = normalize_loaded_items(
                            &mut loaded.items,
                            loaded.sort_mode,
                            &settings.config,
                            &probe_cache,
                        );
                        if loaded.items.is_empty() {
                            paths.delete_queue_slot(&last_id);
                            index.queues.retain(|q| q.id != last_id);
                            index.last_active_queue_id = None;
                            let _ = paths.save_queues_index(&index);
                        } else {
                            let name = if loaded.name.trim().is_empty() {
                                index
                                    .queues
                                    .iter()
                                    .find(|q| q.id == last_id)
                                    .map(|q| q.name.clone())
                                    .unwrap_or_else(|| "Previous Queue".into())
                            } else {
                                loaded.name
                            };
                            let ts = index
                                .queues
                                .iter()
                                .find(|q| q.id == last_id)
                                .map(|q| q.updated_at_ms)
                                .filter(|&t| t > 0)
                                .unwrap_or_else(now_unix_ms);
                            let summary = summarize_queue(
                                &last_id,
                                &name,
                                loaded.sort_mode,
                                &loaded.source_folders,
                                &loaded.items,
                                ts,
                            );
                            if let Some(pos) = index.queues.iter().position(|q| q.id == last_id) {
                                index.queues[pos] = summary;
                            }
                            active_queue_id = Some(last_id);
                            active_queue_name = name;
                            active_source_folders = loaded.source_folders;
                            items = loaded.items;
                            sort_mode = loaded.sort_mode;
                            next_seq = ns;
                            next_finished_seq = nfs;
                        }
                    }
                }
            }
        }

        Self {
            inner: Arc::new(Mutex::new(EngineInner {
                active_queue_id,
                active_queue_name,
                active_source_folders,
                saved_queues: index.queues,
                running: false,
                global_paused: false,
                stopping: false,
                stop_after_current: false,
                active_worker_tasks: 0,
                items,
                next_seq,
                next_finished_seq,
                sort_mode,
                probing_remaining: 0,
                probe_generation: 0,
                workers: HashMap::new(),
                controls: HashMap::new(),
                settings,
                system,
                pending_power_action: None,
                session_completed_ok: 0,
            })),
            paths,
            probe_cache: Arc::new(Mutex::new(probe_cache)),
            thumbs,
            bin_lock: Arc::new(RwLock::new(())),
            job_guard: Arc::new(JobGuard::new()),
            wake_workers: Arc::new(Notify::new()),
            running_flag: Arc::new(AtomicBool::new(false)),
            close_approved: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Resumes background probing for any unprobed items in the currently open queue (e.g. after app launch).
    pub async fn ensure_probing_started(&self, app: &AppHandle) {
        let (to_probe, probe_gen) = {
            let mut guard = self.inner.lock().await;
            if guard.probing_remaining > 0 || guard.items.is_empty() {
                return;
            }
            let missing: Vec<(String, PathBuf, u64, u64)> = guard
                .items
                .iter()
                .filter(|it| it.probe.is_none() && it.status == ItemStatus::Queued)
                .map(|it| {
                    (
                        it.id.clone(),
                        PathBuf::from(&it.input_path),
                        it.input_size_bytes,
                        it.mtime_ms,
                    )
                })
                .collect();
            if missing.is_empty() {
                return;
            }
            guard.probing_remaining = missing.len();
            (missing, guard.probe_generation)
        };

        self.emit_snapshot(app).await;
        let inner = self.inner.clone();
        let paths = self.paths.clone();
        let probe_cache = self.probe_cache.clone();
        let bin_lock = self.bin_lock.clone();
        let app_clone = app.clone();
        tokio::spawn(async move {
            run_background_probe(
                to_probe,
                probe_gen,
                inner,
                paths,
                probe_cache,
                bin_lock,
                app_clone,
            )
            .await;
        });
    }

    pub fn should_confirm_close(&self) -> bool {
        self.running_flag.load(Ordering::Relaxed) && !self.close_approved.load(Ordering::Relaxed)
    }

    pub fn approve_close(&self) {
        self.close_approved.store(true, Ordering::Relaxed);
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn bin_lock(&self) -> &Arc<RwLock<()>> {
        &self.bin_lock
    }

    pub async fn get_settings(&self) -> AppSettings {
        self.inner.lock().await.settings.clone()
    }

    pub async fn get_system(&self) -> SystemProfile {
        self.inner.lock().await.system.clone()
    }

    pub async fn refresh_system(&self) -> SystemProfile {
        let paths = self.paths.clone();
        let profile = tokio::task::spawn_blocking(move || crate::system::probe_system(&paths))
            .await
            .unwrap_or_else(|_| crate::system::probe_system(&self.paths));
        let mut guard = self.inner.lock().await;
        guard.system = profile.clone();
        profile
    }

    pub async fn is_running(&self) -> bool {
        self.inner.lock().await.running
    }

    pub async fn update_settings(&self, app: &AppHandle, settings: AppSettings) -> Result<AppSettings, String> {
        self.paths.save_settings(&settings)?;
        {
            let mut guard = self.inner.lock().await;
            guard.settings = settings.clone();
        }
        self.emit_snapshot(app).await;
        Ok(settings)
    }

    pub async fn snapshot(&self) -> QueueSnapshot {
        let guard = self.inner.lock().await;
        build_snapshot(&guard)
    }

    pub async fn add_paths(&self, app: &AppHandle, raw_paths: Vec<String>) -> Result<usize, String> {
        let raw_for_naming = raw_paths.clone();
        let (collected, added_dirs) = tokio::task::spawn_blocking(move || {
            let dirs: Vec<String> = raw_paths
                .iter()
                .filter(|p| Path::new(p).is_dir())
                .cloned()
                .collect();
            let files = collect_video_files(raw_paths);
            (files, dirs)
        })
        .await
        .map_err(|e| format!("Scan task failed: {e}"))?;

        if collected.is_empty() {
            let guard = self.inner.lock().await;
            return Ok(guard.items.len());
        }

        // Tier 0: look up instant cache hits before locking EngineInner (never nest locks!)
        let cached_lookup: Vec<(PathBuf, String, u64, u64, Option<MediaProbe>)> = {
            let cache = self.probe_cache.lock().await;
            collected
                .into_iter()
                .map(|(path, rel_dir, size, mtime)| {
                    let path_str = path.to_string_lossy();
                    let hit = cache.get(&path_str, size, mtime);
                    (path, rel_dir, size, mtime, hit)
                })
                .collect()
        };

        let mut to_probe: Vec<(String, PathBuf, u64, u64)> = Vec::new();
        let (probe_gen, total_len, save_pkt) = {
            let mut guard = self.inner.lock().await;
            let mut existing: std::collections::HashSet<String> =
                std::collections::HashSet::with_capacity(guard.items.len() * 2);
            for i in &guard.items {
                existing.insert(i.input_path.to_ascii_lowercase());
                if let Some(ref op) = i.output_path {
                    existing.insert(op.to_ascii_lowercase());
                }
            }

            if guard.active_queue_id.is_none() {
                let existing_names: Vec<String> =
                    guard.saved_queues.iter().map(|q| q.name.clone()).collect();
                let name = infer_queue_name_from_inputs(&raw_for_naming, &added_dirs, &existing_names);
                guard.active_queue_id = Some(format!(
                    "ql_{}",
                    &Uuid::new_v4().simple().to_string()[..10]
                ));
                guard.active_queue_name = name;
                guard.active_source_folders.clear();
                guard.sort_mode = QueueSortMode::Default;
            }

            for dir in added_dirs {
                let already = guard
                    .active_source_folders
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(&dir));
                if !already {
                    guard.active_source_folders.push(dir);
                }
            }

            for (path, rel_dir, meta_len, mtime_ms, cached_probe) in cached_lookup {
                let path_str = path.to_string_lossy().to_string();
                let key_low = path_str.to_ascii_lowercase();
                if existing.contains(&key_low) {
                    continue;
                }
                existing.insert(key_low);

                let file_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("video")
                    .to_string();
                let id = format!("q_{}", &Uuid::new_v4().simple().to_string()[..10]);
                let seq = guard.next_seq;
                guard.next_seq += 1;

                let needs_probe = cached_probe.is_none();
                guard.items.push(QueueItem {
                    id: id.clone(),
                    input_path: path_str,
                    file_name,
                    relative_dir: rel_dir,
                    input_size_bytes: meta_len,
                    probe: cached_probe,
                    status: ItemStatus::Queued,
                    output_path: None,
                    output_size_bytes: None,
                    saved_bytes: None,
                    saved_pct: None,
                    elapsed_sec: None,
                    verified: false,
                    original_deleted: false,
                    force_encode: false,
                    added_seq: seq,
                    finished_seq: 0,
                    mtime_ms,
                    note: None,
                    error: None,
                });
                if needs_probe {
                    to_probe.push((id, path, meta_len, mtime_ms));
                }
            }

            let mode = guard.sort_mode;
            let cfg = guard.settings.config.clone();
            sort_items_by_mode(&mut guard.items, mode, &cfg);
            guard.probing_remaining = guard.probing_remaining.saturating_add(to_probe.len());
            let pkt = guard.sync_active_to_index(true);
            (guard.probe_generation, guard.items.len(), pkt)
        };

        let paths_save = self.paths.clone();
        let _ = tokio::task::spawn_blocking(move || save_pkt.persist(&paths_save)).await;

        self.emit_snapshot(app).await;
        self.wake_workers.notify_waiters();

        // Tier 1 (in-process read-only MP4 header parser) + Tier 2 (parallel tuned ffprobe)
        if !to_probe.is_empty() {
            let inner = self.inner.clone();
            let paths = self.paths.clone();
            let probe_cache = self.probe_cache.clone();
            let bin_lock = self.bin_lock.clone();
            let app_clone = app.clone();
            tokio::spawn(async move {
                run_background_probe(
                    to_probe,
                    probe_gen,
                    inner,
                    paths,
                    probe_cache,
                    bin_lock,
                    app_clone,
                )
                .await;
            });
        }

        Ok(total_len)
    }

    pub async fn new_queue(&self, app: &AppHandle) -> Result<(), String> {
        let save_pkt = {
            let mut guard = self.inner.lock().await;
            if guard.running {
                return Err("Stop active encoding before starting a new queue.".into());
            }
            let mut pkt = guard.sync_active_to_index(false);
            guard.active_queue_id = None;
            guard.active_queue_name.clear();
            guard.active_source_folders.clear();
            guard.items.clear();
            guard.sort_mode = QueueSortMode::Default;
            guard.next_seq = 1;
            guard.next_finished_seq = 1;
            guard.probe_generation = guard.probe_generation.wrapping_add(1);
            guard.probing_remaining = 0;
            pkt.index.last_active_queue_id = None;
            pkt.index.queues = guard.saved_queues.clone();
            pkt
        };
        let paths_save = self.paths.clone();
        let _ = tokio::task::spawn_blocking(move || save_pkt.persist(&paths_save)).await;
        self.emit_snapshot(app).await;
        Ok(())
    }

    pub async fn switch_queue(&self, app: &AppHandle, target_id: &str) -> Result<(), String> {
        // Flush current active queue first and verify we're not encoding
        let (save_cur_pkt, cfg, summary_fallback_name) = {
            let mut guard = self.inner.lock().await;
            if guard.running {
                return Err("Stop active encoding before switching queues.".into());
            }
            if guard.active_queue_id.as_deref() == Some(target_id) {
                return Ok(());
            }
            let summary_name = guard
                .saved_queues
                .iter()
                .find(|q| q.id == target_id)
                .map(|q| q.name.clone())
                .ok_or_else(|| "Saved queue not found.".to_string())?;
            let pkt = guard.sync_active_to_index(false);
            (pkt, guard.settings.config.clone(), summary_name)
        };

        let paths_io = self.paths.clone();
        let target_owned = target_id.to_string();
        let loaded_opt = tokio::task::spawn_blocking(move || {
            save_cur_pkt.persist(&paths_io);
            paths_io.load_queue_slot(&target_owned)
        })
        .await
        .map_err(|e| format!("Failed loading saved queue: {e}"))?;

        let Some(mut loaded) = loaded_opt else {
            // Stale manifest entry whose file is gone — clean it up
            let idx = {
                let mut guard = self.inner.lock().await;
                guard.saved_queues.retain(|q| q.id != target_id);
                QueuesIndex {
                    last_active_queue_id: guard.active_queue_id.clone(),
                    queues: guard.saved_queues.clone(),
                }
            };
            let _ = self.paths.save_queues_index(&idx);
            self.emit_snapshot(app).await;
            return Err("Saved queue file was missing and has been removed.".into());
        };

        // Hydrate Tier 0 probe cache hits before locking EngineInner
        let (next_seq, next_finished_seq) = {
            let cache = self.probe_cache.lock().await;
            normalize_loaded_items(&mut loaded.items, loaded.sort_mode, &cfg, &cache)
        };

        let (save_next_pkt, to_probe, probe_gen) = {
            let mut guard = self.inner.lock().await;
            if guard.running {
                return Err("Stop active encoding before switching queues.".into());
            }
            guard.probe_generation = guard.probe_generation.wrapping_add(1);
            let name = if loaded.name.trim().is_empty() {
                summary_fallback_name
            } else {
                loaded.name
            };
            guard.active_queue_id = Some(target_id.to_string());
            guard.active_queue_name = name;
            guard.active_source_folders = loaded.source_folders;
            guard.items = loaded.items;
            guard.sort_mode = loaded.sort_mode;
            guard.next_seq = next_seq;
            guard.next_finished_seq = next_finished_seq;

            let missing: Vec<(String, PathBuf, u64, u64)> = guard
                .items
                .iter()
                .filter(|it| it.probe.is_none() && it.status == ItemStatus::Queued)
                .map(|it| {
                    (
                        it.id.clone(),
                        PathBuf::from(&it.input_path),
                        it.input_size_bytes,
                        it.mtime_ms,
                    )
                })
                .collect();
            guard.probing_remaining = missing.len();
            let pkt = guard.sync_active_to_index(true);
            (pkt, missing, guard.probe_generation)
        };

        let paths_save = self.paths.clone();
        let _ = tokio::task::spawn_blocking(move || save_next_pkt.persist(&paths_save)).await;

        self.emit_snapshot(app).await;

        if !to_probe.is_empty() {
            let inner = self.inner.clone();
            let paths = self.paths.clone();
            let probe_cache = self.probe_cache.clone();
            let bin_lock = self.bin_lock.clone();
            let app_clone = app.clone();
            tokio::spawn(async move {
                run_background_probe(
                    to_probe,
                    probe_gen,
                    inner,
                    paths,
                    probe_cache,
                    bin_lock,
                    app_clone,
                )
                .await;
            });
        }

        Ok(())
    }

    pub async fn rename_queue(
        &self,
        app: &AppHandle,
        id: &str,
        new_name: &str,
    ) -> Result<(), String> {
        let cleaned = clamp_queue_name(new_name);
        if cleaned.is_empty() {
            return Err("Queue name cannot be empty.".into());
        }

        let (active_pkt, bg_index_and_id) = {
            let mut guard = self.inner.lock().await;
            let Some(summary) = guard.saved_queues.iter_mut().find(|q| q.id == id) else {
                return Err("Saved queue not found.".into());
            };
            summary.name = cleaned.clone();
            if guard.active_queue_id.as_deref() == Some(id) {
                guard.active_queue_name = cleaned.clone();
                (Some(guard.sync_active_to_index(false)), None)
            } else {
                let idx = QueuesIndex {
                    last_active_queue_id: guard.active_queue_id.clone(),
                    queues: guard.saved_queues.clone(),
                };
                (None, Some((idx, id.to_string(), cleaned)))
            }
        };

        let paths_save = self.paths.clone();
        if let Some(pkt) = active_pkt {
            let _ = tokio::task::spawn_blocking(move || pkt.persist(&paths_save)).await;
        } else if let Some((idx, bg_id, new_nm)) = bg_index_and_id {
            let _ = tokio::task::spawn_blocking(move || {
                if let Some(mut loaded) = paths_save.load_queue_slot(&bg_id) {
                    loaded.name = new_nm;
                    let _ = paths_save.save_queue_slot(&bg_id, &loaded);
                }
                let _ = paths_save.save_queues_index(&idx);
            })
            .await;
        }

        self.emit_snapshot(app).await;
        Ok(())
    }

    pub async fn delete_queue(&self, app: &AppHandle, id: &str) -> Result<(), String> {
        let index = {
            let mut guard = self.inner.lock().await;
            let is_active = guard.active_queue_id.as_deref() == Some(id);
            if guard.running && is_active {
                return Err("Stop active encoding before deleting the running queue.".into());
            }
            guard.saved_queues.retain(|q| q.id != id);
            if is_active {
                guard.active_queue_id = None;
                guard.active_queue_name.clear();
                guard.active_source_folders.clear();
                guard.items.clear();
                guard.sort_mode = QueueSortMode::Default;
                guard.next_seq = 1;
                guard.next_finished_seq = 1;
                guard.probe_generation = guard.probe_generation.wrapping_add(1);
                guard.probing_remaining = 0;
            }
            QueuesIndex {
                last_active_queue_id: guard.active_queue_id.clone(),
                queues: guard.saved_queues.clone(),
            }
        };

        let paths_save = self.paths.clone();
        let del_id = id.to_string();
        let _ = tokio::task::spawn_blocking(move || {
            paths_save.delete_queue_slot(&del_id);
            let _ = paths_save.save_queues_index(&index);
        })
        .await;

        self.emit_snapshot(app).await;
        Ok(())
    }

    pub async fn clear_completed_queues(&self, app: &AppHandle) -> Result<usize, String> {
        let (removed_ids, index) = {
            let mut guard = self.inner.lock().await;
            let mut to_remove: Vec<String> = Vec::new();
            for q in &guard.saved_queues {
                let is_active = guard.active_queue_id.as_deref() == Some(q.id.as_str());
                let is_completed = q.queued_count == 0 && q.error_count == 0 && q.total_count > 0;
                if is_completed && !(guard.running && is_active) {
                    to_remove.push(q.id.clone());
                }
            }
            if to_remove.is_empty() {
                return Ok(0);
            }
            guard
                .saved_queues
                .retain(|q| !to_remove.iter().any(|r| r == &q.id));
            let active_was_removed = guard
                .active_queue_id
                .as_ref()
                .map(|aid| to_remove.iter().any(|r| r == aid))
                .unwrap_or(false);
            if active_was_removed {
                guard.active_queue_id = None;
                guard.active_queue_name.clear();
                guard.active_source_folders.clear();
                guard.items.clear();
                guard.sort_mode = QueueSortMode::Default;
                guard.next_seq = 1;
                guard.next_finished_seq = 1;
                guard.probe_generation = guard.probe_generation.wrapping_add(1);
                guard.probing_remaining = 0;
            }
            let idx = QueuesIndex {
                last_active_queue_id: guard.active_queue_id.clone(),
                queues: guard.saved_queues.clone(),
            };
            (to_remove, idx)
        };

        let removed_count = removed_ids.len();
        let paths_save = self.paths.clone();
        let _ = tokio::task::spawn_blocking(move || {
            for id in removed_ids {
                paths_save.delete_queue_slot(&id);
            }
            let _ = paths_save.save_queues_index(&index);
        })
        .await;

        self.emit_snapshot(app).await;
        Ok(removed_count)
    }

    pub async fn rescan_queue_folders(&self, app: &AppHandle) -> Result<RescanReport, String> {
        let folders = {
            let guard = self.inner.lock().await;
            guard
                .active_source_folders
                .iter()
                .filter(|d| Path::new(d).is_dir())
                .cloned()
                .collect::<Vec<String>>()
        };
        if folders.is_empty() {
            return Err("No source folders are linked to this queue.".into());
        }

        let collected = tokio::task::spawn_blocking(move || collect_video_files(folders))
            .await
            .map_err(|e| format!("Scan task failed: {e}"))?;

        let cached_lookup: Vec<(PathBuf, String, u64, u64, Option<MediaProbe>)> = {
            let cache = self.probe_cache.lock().await;
            collected
                .into_iter()
                .map(|(path, rel_dir, size, mtime)| {
                    let path_str = path.to_string_lossy();
                    let hit = cache.get(&path_str, size, mtime);
                    (path, rel_dir, size, mtime, hit)
                })
                .collect()
        };

        let disk_paths_lower: std::collections::HashSet<String> = cached_lookup
            .iter()
            .map(|(p, _, _, _, _)| p.to_string_lossy().to_ascii_lowercase())
            .collect();

        let mut to_probe: Vec<(String, PathBuf, u64, u64)> = Vec::new();
        let (report, probe_gen, save_pkt_opt) = {
            let mut guard = self.inner.lock().await;
            let mut occupied: std::collections::HashSet<String> =
                std::collections::HashSet::with_capacity(guard.items.len() * 2);

            for it in &guard.items {
                let low = it.input_path.to_ascii_lowercase();
                if disk_paths_lower.contains(&low)
                    || it.status == ItemStatus::Done
                    || Path::new(&it.input_path).is_file()
                {
                    occupied.insert(low);
                }
                if let Some(ref op) = it.output_path {
                    occupied.insert(op.to_ascii_lowercase());
                }
            }

            let mut claimed_disk = vec![false; cached_lookup.len()];
            for (idx, (p, _, _, _, _)) in cached_lookup.iter().enumerate() {
                if occupied.contains(&p.to_string_lossy().to_ascii_lowercase()) {
                    claimed_disk[idx] = true;
                }
            }

            let mut relinked = 0usize;
            let mut dead_ids: std::collections::HashSet<String> = std::collections::HashSet::new();

            // 1. Auto-relink missing queued (or missing-file error) items against renamed/moved files on disk
            for it in &mut guard.items {
                let is_missing_error = it.status == ItemStatus::Error
                    && it
                        .error
                        .as_deref()
                        .map(|e| e.contains("no longer exists") || e.contains("missing on disk"))
                        .unwrap_or(false);
                if it.status != ItemStatus::Queued && !is_missing_error {
                    continue;
                }
                let low = it.input_path.to_ascii_lowercase();
                if disk_paths_lower.contains(&low) || Path::new(&it.input_path).is_file() {
                    continue;
                }

                let old_path = Path::new(&it.input_path);
                let old_parent_low = old_path
                    .parent()
                    .map(|p| p.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();

                // Tier 1: Exact (size, mtime) match anywhere in scanned source folders (renames + subfolder moves)
                let mut best_tier1: Option<(usize, bool, f64)> = None;
                // Tier 2: Same-folder unique exact size (>= 1 MB) match
                let mut tier2_cands: Vec<(usize, f64)> = Vec::new();

                for (idx, (cand_path, _, cand_size, cand_mtime, _)) in
                    cached_lookup.iter().enumerate()
                {
                    if claimed_disk[idx] || *cand_size != it.input_size_bytes || *cand_size == 0 {
                        continue;
                    }
                    let same_parent = cand_path
                        .parent()
                        .map(|p| p.to_string_lossy().to_ascii_lowercase() == old_parent_low)
                        .unwrap_or(false);
                    let cand_name = cand_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("");
                    let sim = stem_similarity_score(&it.file_name, cand_name);

                    if it.mtime_ms > 0
                        && *cand_mtime > 0
                        && cand_mtime.abs_diff(it.mtime_ms) <= 2_000
                    {
                        let better = match best_tier1 {
                            None => true,
                            Some((_, prev_same, prev_sim)) => {
                                (same_parent && !prev_same)
                                    || (same_parent == prev_same && sim > prev_sim)
                            }
                        };
                        if better {
                            best_tier1 = Some((idx, same_parent, sim));
                        }
                    } else if same_parent && *cand_size >= 1_000_000 {
                        tier2_cands.push((idx, sim));
                    }
                }

                let matched_idx = best_tier1.map(|(i, _, _)| i).or_else(|| {
                    if tier2_cands.len() == 1 && (it.mtime_ms == 0 || tier2_cands[0].1 >= 0.45) {
                        Some(tier2_cands[0].0)
                    } else {
                        None
                    }
                });

                if let Some(idx) = matched_idx {
                    claimed_disk[idx] = true;
                    let (ref new_path, ref new_rel, _, new_mtime, _) = cached_lookup[idx];
                    let new_str = new_path.to_string_lossy().to_string();
                    occupied.insert(new_str.to_ascii_lowercase());
                    it.input_path = new_str;
                    it.file_name = new_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&it.file_name)
                        .to_string();
                    it.relative_dir = new_rel.clone();
                    it.mtime_ms = new_mtime;
                    if is_missing_error {
                        it.status = ItemStatus::Queued;
                        it.finished_seq = 0;
                        it.error = None;
                        it.note = None;
                    }
                    relinked += 1;
                } else if it.status == ItemStatus::Queued {
                    // File genuinely vanished from disk — prune stale queued row cleanly
                    dead_ids.insert(it.id.clone());
                }
            }

            let removed = dead_ids.len();
            if removed > 0 {
                guard.items.retain(|it| !dead_ids.contains(&it.id));
            }

            // 2. Add newly discovered untracked video files
            let mut added = 0usize;
            for (idx, (path, rel_dir, meta_len, mtime_ms, cached_probe)) in
                cached_lookup.into_iter().enumerate()
            {
                if claimed_disk[idx] {
                    continue;
                }
                let path_str = path.to_string_lossy().to_string();
                let key_low = path_str.to_ascii_lowercase();
                if occupied.contains(&key_low) {
                    continue;
                }
                occupied.insert(key_low);

                let file_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("video")
                    .to_string();
                let id = format!("q_{}", &Uuid::new_v4().simple().to_string()[..10]);
                let seq = guard.next_seq;
                guard.next_seq += 1;

                let needs_probe = cached_probe.is_none();
                guard.items.push(QueueItem {
                    id: id.clone(),
                    input_path: path_str,
                    file_name,
                    relative_dir: rel_dir,
                    input_size_bytes: meta_len,
                    probe: cached_probe,
                    status: ItemStatus::Queued,
                    output_path: None,
                    output_size_bytes: None,
                    saved_bytes: None,
                    saved_pct: None,
                    elapsed_sec: None,
                    verified: false,
                    original_deleted: false,
                    force_encode: false,
                    added_seq: seq,
                    finished_seq: 0,
                    mtime_ms,
                    note: None,
                    error: None,
                });
                if needs_probe {
                    to_probe.push((id, path, meta_len, mtime_ms));
                }
                added += 1;
            }

            let changed = added + relinked + removed > 0;
            let pkt = if changed {
                let mode = guard.sort_mode;
                let cfg = guard.settings.config.clone();
                sort_items_by_mode(&mut guard.items, mode, &cfg);
                guard.probing_remaining = guard.probing_remaining.saturating_add(to_probe.len());
                Some(guard.sync_active_to_index(true))
            } else {
                None
            };

            (
                RescanReport {
                    added,
                    relinked,
                    removed,
                },
                guard.probe_generation,
                pkt,
            )
        };

        if let Some(pkt) = save_pkt_opt {
            let paths_save = self.paths.clone();
            let _ = tokio::task::spawn_blocking(move || pkt.persist(&paths_save)).await;
            self.emit_snapshot(app).await;
            self.wake_workers.notify_waiters();
        }

        if !to_probe.is_empty() {
            let inner = self.inner.clone();
            let paths = self.paths.clone();
            let probe_cache = self.probe_cache.clone();
            let bin_lock = self.bin_lock.clone();
            let app_clone = app.clone();
            tokio::spawn(async move {
                run_background_probe(
                    to_probe,
                    probe_gen,
                    inner,
                    paths,
                    probe_cache,
                    bin_lock,
                    app_clone,
                )
                .await;
            });
        }

        Ok(report)
    }

    pub async fn sort_queue(&self, app: &AppHandle, mode: QueueSortMode) {
        let pkt = {
            let mut guard = self.inner.lock().await;
            guard.sort_mode = mode;
            let cfg = guard.settings.config.clone();
            sort_items_by_mode(&mut guard.items, mode, &cfg);
            guard.sync_active_to_index(false)
        };
        let paths_save = self.paths.clone();
        let _ = tokio::task::spawn_blocking(move || pkt.persist(&paths_save)).await;
        self.emit_snapshot(app).await;
    }

    pub async fn remove_already_av1(&self, app: &AppHandle) -> usize {
        let (removed, save_pkt) = {
            let mut guard = self.inner.lock().await;
            let cfg = guard.settings.config.clone();
            let before = guard.items.len();
            guard.items.retain(|it| {
                if it.status != ItemStatus::Queued {
                    return true;
                }
                match &it.probe {
                    Some(p) => should_skip_already_av1(p, &cfg).is_none(),
                    None => true,
                }
            });
            let diff = before.saturating_sub(guard.items.len());
            let pkt = if diff > 0 {
                Some(guard.sync_active_to_index(true))
            } else {
                None
            };
            (diff, pkt)
        };
        if let Some(pkt) = save_pkt {
            let paths_save = self.paths.clone();
            let _ = tokio::task::spawn_blocking(move || pkt.persist(&paths_save)).await;
        }
        if removed > 0 {
            self.emit_snapshot(app).await;
        }
        removed
    }

    pub async fn get_thumbnail(&self, item_id: &str) -> Result<Option<String>, String> {
        let (target_path, duration_sec, is_encoding) = {
            let guard = self.inner.lock().await;
            let Some(it) = guard.items.iter().find(|i| i.id == item_id) else {
                return Ok(None);
            };
            let best_path = it
                .output_path
                .as_ref()
                .filter(|op| it.status == ItemStatus::Done && Path::new(op).is_file())
                .cloned()
                .unwrap_or_else(|| it.input_path.clone());
            let dur = it.probe.as_ref().map(|p| p.duration_sec).unwrap_or(0.0);
            (PathBuf::from(best_path), dur, guard.running)
        };
        let _bin_read = self.bin_lock.read().await;
        let Some(ffmpeg_bin) = self.paths.find_binary("ffmpeg") else {
            return Ok(None);
        };
        self.thumbs
            .get_thumbnail_data_url(&ffmpeg_bin, &target_path, duration_sec, is_encoding)
            .await
    }

    pub fn clear_thumbnail_cache(&self) -> Result<usize, String> {
        self.thumbs.clear_cache()
    }

    pub async fn remove_item(&self, app: &AppHandle, id: &str) -> Result<(), String> {
        let pkt = {
            let mut guard = self.inner.lock().await;
            if let Some(it) = guard.items.iter().find(|i| i.id == id) {
                if matches!(
                    it.status,
                    ItemStatus::Probing | ItemStatus::Encoding | ItemStatus::Verifying
                ) {
                    return Err("Cannot remove an actively encoding item — skip or stop it first.".into());
                }
            }
            guard.items.retain(|i| i.id != id);
            guard.sync_active_to_index(true)
        };
        let paths_save = self.paths.clone();
        let _ = tokio::task::spawn_blocking(move || pkt.persist(&paths_save)).await;
        self.emit_snapshot(app).await;
        Ok(())
    }

    pub async fn requeue_item(&self, app: &AppHandle, id: &str) -> Result<(), String> {
        let pkt = {
            let mut guard = self.inner.lock().await;
            let Some(it) = guard.items.iter_mut().find(|i| i.id == id) else {
                return Err("Item not found".into());
            };
            if matches!(
                it.status,
                ItemStatus::Probing | ItemStatus::Encoding | ItemStatus::Verifying
            ) {
                return Ok(());
            }
            let was_skipped = it.status == ItemStatus::Skipped;
            it.status = ItemStatus::Queued;
            it.finished_seq = 0;
            it.error = None;
            it.note = None;
            it.output_path = None;
            it.output_size_bytes = None;
            it.saved_bytes = None;
            it.saved_pct = None;
            it.elapsed_sec = None;
            it.verified = false;
            it.original_deleted = false;
            it.force_encode = was_skipped;
            let mode = guard.sort_mode;
            let cfg = guard.settings.config.clone();
            sort_items_by_mode(&mut guard.items, mode, &cfg);
            guard.sync_active_to_index(true)
        };
        let paths_save = self.paths.clone();
        let _ = tokio::task::spawn_blocking(move || pkt.persist(&paths_save)).await;
        self.emit_snapshot(app).await;
        self.wake_workers.notify_waiters();
        Ok(())
    }

    pub async fn clear_finished(&self, app: &AppHandle) {
        let pkt = {
            let mut guard = self.inner.lock().await;
            guard.items.retain(|i| {
                !matches!(
                    i.status,
                    ItemStatus::Done | ItemStatus::Skipped | ItemStatus::Error | ItemStatus::Cancelled
                )
            });
            guard.sync_active_to_index(true)
        };
        let paths_save = self.paths.clone();
        let _ = tokio::task::spawn_blocking(move || pkt.persist(&paths_save)).await;
        self.emit_snapshot(app).await;
    }

    pub async fn clear_all(&self, app: &AppHandle) -> Result<(), String> {
        let pkt = {
            let mut guard = self.inner.lock().await;
            if guard.running {
                return Err("Stop active encoding before clearing the full queue.".into());
            }
            guard.items.clear();
            guard.probe_generation = guard.probe_generation.wrapping_add(1);
            guard.probing_remaining = 0;
            guard.sync_active_to_index(true)
        };
        let paths_save = self.paths.clone();
        let _ = tokio::task::spawn_blocking(move || pkt.persist(&paths_save)).await;
        self.emit_snapshot(app).await;
        Ok(())
    }

    pub async fn start_queue(&self, app: &AppHandle) -> Result<(), String> {
        let ffmpeg_bin = self
            .paths
            .find_binary("ffmpeg")
            .ok_or_else(|| "FFmpeg not found. Open Settings → Update FFmpeg to download SVT-AV1-Essential.".to_string())?;
        let ffprobe_bin = self
            .paths
            .find_binary("ffprobe")
            .ok_or_else(|| "FFprobe not found alongside FFmpeg.".to_string())?;

        let worker_count = {
            let mut guard = self.inner.lock().await;
            if guard.running {
                if guard.global_paused {
                    drop(guard);
                    self.resume_all(app).await;
                }
                return Ok(());
            }
            let has_queued = guard.items.iter().any(|i| i.status == ItemStatus::Queued);
            if !has_queued {
                return Err("No queued videos to compress.".into());
            }
            let eff = effective_concurrency(&guard.settings, &guard.system);
            guard.running = true;
            self.running_flag.store(true, Ordering::Relaxed);
            guard.global_paused = false;
            guard.stopping = false;
            guard.stop_after_current = false;
            guard.pending_power_action = None;
            guard.session_completed_ok = 0;
            guard.active_worker_tasks = eff;
            if guard.settings.prevent_sleep {
                set_sleep_prevention(true);
            }
            eff
        };

        self.emit_snapshot(app).await;

        for worker_id in 0..worker_count {
            let inner = self.inner.clone();
            let paths = self.paths.clone();
            let probe_cache = self.probe_cache.clone();
            let running_flag = self.running_flag.clone();
            let job_guard = self.job_guard.clone();
            let wake = self.wake_workers.clone();
            let app_clone = app.clone();
            let ff = ffmpeg_bin.clone();
            let fp = ffprobe_bin.clone();

            tokio::spawn(async move {
                worker_loop(
                    worker_id,
                    inner,
                    paths,
                    probe_cache,
                    running_flag,
                    job_guard,
                    wake,
                    app_clone,
                    ff,
                    fp,
                )
                .await;
            });
        }

        Ok(())
    }

    pub async fn pause_all(&self, app: &AppHandle) {
        {
            let mut guard = self.inner.lock().await;
            let g = &mut *guard;
            if !g.running {
                return;
            }
            g.global_paused = true;
            let now = Instant::now();
            for (wid, ctrl) in g.controls.iter_mut() {
                if !ctrl.paused {
                    if let Some(pid) = ctrl.pid {
                        suspend_process(pid);
                    }
                    ctrl.paused = true;
                    ctrl.paused_since = Some(now);
                    if let Some(ws) = g.workers.get_mut(wid) {
                        ws.paused = true;
                    }
                }
            }
            set_sleep_prevention(false);
        }
        self.emit_snapshot(app).await;
    }

    pub async fn resume_all(&self, app: &AppHandle) {
        {
            let mut guard = self.inner.lock().await;
            let g = &mut *guard;
            if !g.running {
                return;
            }
            g.global_paused = false;
            let now = Instant::now();
            for (wid, ctrl) in g.controls.iter_mut() {
                if ctrl.paused {
                    if let Some(pid) = ctrl.pid {
                        resume_process(pid);
                    }
                    ctrl.paused = false;
                    if let Some(since) = ctrl.paused_since.take() {
                        ctrl.paused_accum_ms += now.duration_since(since).as_millis() as u64;
                    }
                    if let Some(ws) = g.workers.get_mut(wid) {
                        ws.paused = false;
                    }
                }
            }
            if g.settings.prevent_sleep {
                set_sleep_prevention(true);
            }
        }
        self.emit_snapshot(app).await;
    }

    pub async fn toggle_worker_pause(&self, app: &AppHandle, worker_id: usize) {
        {
            let mut guard = self.inner.lock().await;
            let g = &mut *guard;
            let now = Instant::now();
            if let Some(ctrl) = g.controls.get_mut(&worker_id) {
                if ctrl.paused {
                    if let Some(pid) = ctrl.pid {
                        resume_process(pid);
                    }
                    ctrl.paused = false;
                    if let Some(since) = ctrl.paused_since.take() {
                        ctrl.paused_accum_ms += now.duration_since(since).as_millis() as u64;
                    }
                    if let Some(ws) = g.workers.get_mut(&worker_id) {
                        ws.paused = false;
                    }
                } else {
                    if let Some(pid) = ctrl.pid {
                        suspend_process(pid);
                    }
                    ctrl.paused = true;
                    ctrl.paused_since = Some(now);
                    if let Some(ws) = g.workers.get_mut(&worker_id) {
                        ws.paused = true;
                    }
                }
            }
            g.global_paused = !g.controls.is_empty() && g.controls.values().all(|c| c.paused);
        }
        self.emit_snapshot(app).await;
    }

    pub async fn skip_worker(&self, app: &AppHandle, worker_id: usize) {
        {
            let mut guard = self.inner.lock().await;
            if let Some(ctrl) = guard.controls.get_mut(&worker_id) {
                ctrl.skip_requested = true;
                if ctrl.paused {
                    if let Some(pid) = ctrl.pid {
                        resume_process(pid);
                    }
                    ctrl.paused = false;
                }
                if let Some(pid) = ctrl.pid {
                    kill_pid(pid);
                }
            }
        }
        self.emit_snapshot(app).await;
    }

    pub async fn stop_queue(&self, app: &AppHandle) {
        {
            let mut guard = self.inner.lock().await;
            guard.stopping = true;
            guard.stop_after_current = false;
            guard.global_paused = false;
            guard.pending_power_action = None;
            for ctrl in guard.controls.values_mut() {
                ctrl.stop_requested = true;
                if ctrl.paused {
                    if let Some(pid) = ctrl.pid {
                        resume_process(pid);
                    }
                    ctrl.paused = false;
                }
                if let Some(pid) = ctrl.pid {
                    kill_pid(pid);
                }
            }
            set_sleep_prevention(false);
        }
        self.wake_workers.notify_waiters();
        self.emit_snapshot(app).await;
    }

    pub async fn toggle_stop_after_current(&self, app: &AppHandle) -> bool {
        let next = {
            let mut guard = self.inner.lock().await;
            if !guard.running || guard.stopping {
                guard.stop_after_current = false;
                false
            } else {
                guard.stop_after_current = !guard.stop_after_current;
                guard.stop_after_current
            }
        };
        self.emit_snapshot(app).await;
        next
    }

    pub async fn cancel_power_action(&self, app: &AppHandle) {
        {
            let mut guard = self.inner.lock().await;
            guard.pending_power_action = None;
        }
        self.emit_snapshot(app).await;
    }

    pub async fn confirm_power_action(&self, app: &AppHandle) -> Result<(), String> {
        let action = {
            let mut guard = self.inner.lock().await;
            guard.pending_power_action.take()
        };
        self.emit_snapshot(app).await;
        if let Some(act) = action {
            execute_after_finish(&act)?;
        }
        Ok(())
    }

    pub fn cleanup_on_exit(&self) {
        set_sleep_prevention(false);
        if let Ok(guard) = self.inner.try_lock() {
            for ctrl in guard.controls.values() {
                if let Some(pid) = ctrl.pid {
                    kill_pid(pid);
                }
                if let Some(tmp) = &ctrl.temp_path {
                    let _ = std::fs::remove_file(tmp);
                }
            }
        }
    }

    pub async fn emit_snapshot(&self, app: &AppHandle) {
        let snap = self.snapshot().await;
        update_taskbar_progress(app, &snap);
        let _ = app.emit("queue-state", &snap);
    }
}

fn effective_concurrency(settings: &AppSettings, system: &SystemProfile) -> usize {
    match settings.concurrency_mode.as_str() {
        "1" => 1,
        "2" => 2,
        "3" => 3,
        "4" => 4,
        _ => system.recommended_concurrency.clamp(1, 4),
    }
}

fn compute_progress_metrics(
    guard: &EngineInner,
    workers: &[ActiveWorkerState],
) -> (f64, Option<u64>) {
    let mut weighted_done = 0.0f64;
    let mut weighted_total = 0.0f64;
    let mut queued_bytes = 0u64;

    let active_pct_map: HashMap<&str, f64> = workers
        .iter()
        .map(|w| (w.item_id.as_str(), w.progress_pct))
        .collect();

    for it in &guard.items {
        let w = (it.input_size_bytes.max(1_000_000)) as f64;
        weighted_total += w;
        match it.status {
            ItemStatus::Queued => {
                queued_bytes = queued_bytes.saturating_add(it.input_size_bytes);
            }
            ItemStatus::Done | ItemStatus::Skipped | ItemStatus::Error | ItemStatus::Cancelled => {
                weighted_done += w;
            }
            ItemStatus::Probing | ItemStatus::Encoding | ItemStatus::Verifying => {
                let pct = active_pct_map.get(it.id.as_str()).copied().unwrap_or(0.0);
                weighted_done += w * (pct / 100.0).clamp(0.0, 1.0);
            }
        }
    }

    let overall_pct = if weighted_total > 0.0 {
        ((weighted_done / weighted_total) * 1000.0).round() / 10.0
    } else {
        0.0
    };

    let batch_eta_sec = if guard.running && !workers.is_empty() {
        let active_max_eta = workers.iter().filter_map(|w| w.eta_sec).max().unwrap_or(0);
        let mut active_rate_bps = 0.0f64;
        for w in workers {
            if w.progress_pct >= 1.5 && w.elapsed_sec > 0 {
                let done_bytes = (w.input_size_bytes as f64) * (w.progress_pct / 100.0);
                active_rate_bps += done_bytes / (w.elapsed_sec as f64);
            }
        }
        if queued_bytes == 0 || guard.stop_after_current {
            Some(active_max_eta)
        } else if active_rate_bps > 1000.0 {
            Some(active_max_eta + ((queued_bytes as f64) / active_rate_bps) as u64)
        } else if active_max_eta > 0 {
            Some(active_max_eta)
        } else {
            None
        }
    } else {
        None
    };

    (overall_pct, batch_eta_sec)
}

fn build_worker_progress(guard: &EngineInner) -> WorkerProgressEvent {
    let mut workers: Vec<ActiveWorkerState> = guard.workers.values().cloned().collect();
    workers.sort_by_key(|w| w.worker_id);
    let (overall_pct, batch_eta_sec) = compute_progress_metrics(guard, &workers);
    WorkerProgressEvent {
        running: guard.running,
        paused: guard.global_paused,
        stop_after_current: guard.stop_after_current,
        workers,
        overall_pct,
        batch_eta_sec,
    }
}

fn build_snapshot(guard: &EngineInner) -> QueueSnapshot {
    let mut workers: Vec<ActiveWorkerState> = guard.workers.values().cloned().collect();
    workers.sort_by_key(|w| w.worker_id);

    let total_count = guard.items.len();
    let mut queued_count = 0usize;
    let mut done_count = 0usize;
    let mut skipped_count = 0usize;
    let mut error_count = 0usize;
    let mut total_input_bytes = 0u64;
    let mut total_saved_bytes = 0i64;

    for it in &guard.items {
        total_input_bytes = total_input_bytes.saturating_add(it.input_size_bytes);
        match it.status {
            ItemStatus::Queued => queued_count += 1,
            ItemStatus::Done => {
                done_count += 1;
                if let Some(sv) = it.saved_bytes {
                    total_saved_bytes += sv;
                }
            }
            ItemStatus::Skipped => skipped_count += 1,
            ItemStatus::Error | ItemStatus::Cancelled => error_count += 1,
            ItemStatus::Probing | ItemStatus::Encoding | ItemStatus::Verifying => {}
        }
    }

    let (overall_pct, batch_eta_sec) = compute_progress_metrics(guard, &workers);

    QueueSnapshot {
        active_queue_id: guard.active_queue_id.clone(),
        active_queue_name: guard.active_queue_name.clone(),
        active_source_folders: guard.active_source_folders.clone(),
        saved_queues: guard.saved_queues.clone(),
        running: guard.running,
        paused: guard.global_paused,
        effective_concurrency: effective_concurrency(&guard.settings, &guard.system),
        workers,
        items: guard.items.clone(),
        total_count,
        queued_count,
        done_count,
        skipped_count,
        error_count,
        overall_pct,
        total_input_bytes,
        total_saved_bytes,
        batch_eta_sec,
        pending_power_action: guard.pending_power_action.clone(),
        sort_mode: guard.sort_mode,
        probing_remaining: guard.probing_remaining,
        stop_after_current: guard.stop_after_current,
    }
}

fn update_taskbar_progress(app: &AppHandle, snap: &QueueSnapshot) {
    let error_only = !snap.running && snap.error_count > 0 && snap.done_count == 0 && snap.queued_count == 0;
    update_taskbar_progress_raw(app, snap.running, snap.paused, snap.overall_pct, error_only);
}

fn update_taskbar_progress_raw(
    app: &AppHandle,
    running: bool,
    paused: bool,
    overall_pct: f64,
    error_only: bool,
) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let state = if running {
        if paused {
            ProgressBarState {
                status: Some(ProgressBarStatus::Paused),
                progress: Some(overall_pct.round().clamp(0.0, 100.0) as u64),
            }
        } else {
            ProgressBarState {
                status: Some(ProgressBarStatus::Normal),
                progress: Some(overall_pct.round().clamp(1.0, 100.0) as u64),
            }
        }
    } else if error_only {
        ProgressBarState {
            status: Some(ProgressBarStatus::Error),
            progress: Some(100),
        }
    } else {
        ProgressBarState {
            status: Some(ProgressBarStatus::None),
            progress: None,
        }
    };
    let _ = win.set_progress_bar(state);
}

fn collect_video_files(raw_paths: Vec<String>) -> Vec<(PathBuf, String, u64, u64)> {
    let mut out = Vec::new();
    for raw in raw_paths {
        let p = PathBuf::from(&raw);
        if p.is_file() {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if is_video_extension(ext) {
                    let (sz, mt) = std::fs::metadata(&p)
                        .map(|m| (m.len(), file_mtime_ms(&m)))
                        .unwrap_or((0, 0));
                    out.push((p, String::new(), sz, mt));
                }
            }
        } else if p.is_dir() {
            let root_name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            for entry in WalkDir::new(&p).into_iter().flatten() {
                if entry.file_type().is_file() {
                    let ep = entry.path();
                    // Ignore our own temporary files
                    if ep
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.contains(".squash.tmp."))
                        .unwrap_or(false)
                    {
                        continue;
                    }
                    if let Some(ext) = ep.extension().and_then(|e| e.to_str()) {
                        if is_video_extension(ext) {
                            let rel_parent = ep
                                .parent()
                                .and_then(|par| par.strip_prefix(&p).ok())
                                .map(|r| {
                                    let s = r.to_string_lossy().to_string();
                                    if root_name.is_empty() {
                                        s
                                    } else if s.is_empty() {
                                        root_name.clone()
                                    } else {
                                        format!("{root_name}\\{s}")
                                    }
                                })
                                .unwrap_or_else(|| root_name.clone());
                            // Reuse WalkDir metadata (on Windows, FindNextFileW gives size + mtime for free!)
                            let (sz, mt) = entry
                                .metadata()
                                .map(|m| (m.len(), file_mtime_ms(&m)))
                                .unwrap_or((0, 0));
                            out.push((ep.to_path_buf(), rel_parent, sz, mt));
                        }
                    }
                }
            }
        }
    }
    out
}

async fn flush_probe_batch(
    updates: &mut Vec<(String, String, u64, u64, MediaProbe)>,
    done_cnt: &mut usize,
    probe_gen: u64,
    inner: &Arc<Mutex<EngineInner>>,
    probe_cache: &Arc<Mutex<ProbeCache>>,
    app: &AppHandle,
    final_flush: bool,
) -> bool {
    let batch = std::mem::take(updates);
    let decremented = *done_cnt;
    *done_cnt = 0;

    if batch.is_empty() && decremented == 0 && !final_flush {
        return true;
    }
    if !batch.is_empty() {
        let mut cache = probe_cache.lock().await;
        for (_, path_str, size, mtime, probe) in &batch {
            cache.insert(path_str, *size, *mtime, probe.clone());
        }
    }
    let snap_opt = {
        let mut g = inner.lock().await;
        if g.probe_generation != probe_gen {
            return false;
        }
        if !batch.is_empty() {
            let mut idx_map: HashMap<String, MediaProbe> = HashMap::with_capacity(batch.len());
            for (id, _, _, _, probe) in batch {
                idx_map.insert(id, probe);
            }
            for it in &mut g.items {
                if it.probe.is_none() {
                    if let Some(p) = idx_map.remove(&it.id) {
                        it.probe = Some(p);
                    }
                }
            }
        }
        g.probing_remaining = g.probing_remaining.saturating_sub(decremented);
        if final_flush && g.sort_mode != QueueSortMode::Default {
            let mode = g.sort_mode;
            let cfg = g.settings.config.clone();
            sort_items_by_mode(&mut g.items, mode, &cfg);
        }
        Some(build_snapshot(&g))
    };
    if let Some(snap) = snap_opt {
        let _ = app.emit("queue-state", &snap);
    }
    true
}

async fn run_background_probe(
    to_probe: Vec<(String, PathBuf, u64, u64)>,
    probe_gen: u64,
    inner: Arc<Mutex<EngineInner>>,
    paths: AppPaths,
    probe_cache: Arc<Mutex<ProbeCache>>,
    bin_lock: Arc<RwLock<()>>,
    app: AppHandle,
) {
    let ffprobe_bin = paths.find_binary("ffprobe");

    // Split MP4/MOV (fast pure-Rust header scan) vs other formats (parallel tuned ffprobe)
    let mut mp4_queue: Vec<(String, PathBuf, u64, u64)> = Vec::new();
    let mut ffprobe_queue: Vec<(String, PathBuf, u64, u64)> = Vec::new();

    for item in to_probe {
        let is_mp4 = item
            .1
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| matches!(e.to_ascii_lowercase().as_str(), "mp4" | "m4v" | "mov"))
            .unwrap_or(false);
        if is_mp4 {
            mp4_queue.push(item);
        } else {
            ffprobe_queue.push(item);
        }
    }

    let mut pending_updates: Vec<(String, String, u64, u64, MediaProbe)> = Vec::new();
    let mut pending_done_count = 0usize;
    let mut last_flush = Instant::now();

    // Phase 1: Ultra-fast parallel pure-Rust MP4 header scan (6 concurrent blocking workers)
    if !mp4_queue.is_empty() {
        let mut iter = mp4_queue.into_iter();
        let mut set: JoinSet<(String, PathBuf, u64, u64, Option<MediaProbe>)> = JoinSet::new();
        let max_fast = 6usize;

        while set.len() < max_fast {
            if let Some((id, path, size, mtime)) = iter.next() {
                set.spawn_blocking(move || {
                    let res = try_fast_probe_mp4(&path, size);
                    (id, path, size, mtime, res)
                });
            } else {
                break;
            }
        }

        let mut aborted = false;
        while let Some(joined) = set.join_next().await {
            if let Ok((id, path, size, mtime, res)) = joined {
                if let Some(probe) = res {
                    let path_str = path.to_string_lossy().to_string();
                    pending_updates.push((id, path_str, size, mtime, probe));
                    pending_done_count += 1;
                } else {
                    // Fallback to ffprobe for fragmented or unusual MP4s
                    ffprobe_queue.push((id, path, size, mtime));
                }
            } else {
                pending_done_count += 1;
            }

            if last_flush.elapsed() >= Duration::from_millis(250) || pending_done_count >= 180 {
                last_flush = Instant::now();
                let keep_going = flush_probe_batch(
                    &mut pending_updates,
                    &mut pending_done_count,
                    probe_gen,
                    &inner,
                    &probe_cache,
                    &app,
                    false,
                )
                .await;
                if !keep_going {
                    aborted = true;
                    break;
                }
            }

            if !aborted {
                if let Some((id, path, size, mtime)) = iter.next() {
                    set.spawn_blocking(move || {
                        let res = try_fast_probe_mp4(&path, size);
                        (id, path, size, mtime, res)
                    });
                }
            }
        }
        if aborted {
            set.abort_all();
            return;
        }
    }

    // Phase 2: Parallel tuned ffprobe fallback for MKV/WebM/TS/AVI and exotic MP4s
    if !ffprobe_queue.is_empty() {
        if let Some(fp_bin) = ffprobe_bin {
            let mut iter = ffprobe_queue.into_iter();
            let mut set: JoinSet<(String, PathBuf, u64, u64, Option<MediaProbe>)> = JoinSet::new();

            let mut aborted = false;
            loop {
                let target_conc = {
                    let g = inner.lock().await;
                    if g.probe_generation != probe_gen {
                        aborted = true;
                        0
                    } else if g.running {
                        1usize
                    } else {
                        (g.system.logical_cores / 2).clamp(2, 4)
                    }
                };
                if aborted {
                    set.abort_all();
                    return;
                }

                while set.len() < target_conc {
                    if let Some((id, path, size, mtime)) = iter.next() {
                        let fp = fp_bin.clone();
                        let bl = bin_lock.clone();
                        set.spawn(async move {
                            let _read_guard = bl.read().await;
                            let res = tokio::task::spawn_blocking(move || {
                                let r = probe_media_quick(&fp, &path).ok();
                                (path, r)
                            })
                            .await;
                            match res {
                                Ok((p, r)) => (id, p, size, mtime, r),
                                Err(_) => (id, PathBuf::new(), size, mtime, None),
                            }
                        });
                    } else {
                        break;
                    }
                }

                let Some(joined) = set.join_next().await else {
                    break;
                };
                pending_done_count += 1;
                if let Ok((id, path, size, mtime, Some(probe))) = joined {
                    let path_str = path.to_string_lossy().to_string();
                    pending_updates.push((id, path_str, size, mtime, probe));
                }

                if last_flush.elapsed() >= Duration::from_millis(300) || pending_done_count >= 24 {
                    last_flush = Instant::now();
                    let keep_going = flush_probe_batch(
                        &mut pending_updates,
                        &mut pending_done_count,
                        probe_gen,
                        &inner,
                        &probe_cache,
                        &app,
                        false,
                    )
                    .await;
                    if !keep_going {
                        set.abort_all();
                        return;
                    }
                }
            }
        } else {
            pending_done_count += ffprobe_queue.len();
        }
    }

    // Final flush, auto-resort if session sort is active, and persist cache + queue once
    let alive = flush_probe_batch(
        &mut pending_updates,
        &mut pending_done_count,
        probe_gen,
        &inner,
        &probe_cache,
        &app,
        true,
    )
    .await;

    if alive {
        {
            let mut cache = probe_cache.lock().await;
            cache.save_if_dirty(&paths.probe_cache_file());
        }
        let save_pkt = {
            let mut g = inner.lock().await;
            if g.probe_generation == probe_gen {
                Some(g.sync_active_to_index(false))
            } else {
                None
            }
        };
        if let Some(pkt) = save_pkt {
            let paths_save = paths.clone();
            let _ = tokio::task::spawn_blocking(move || pkt.persist(&paths_save)).await;
        }
    }
}

fn kill_pid(pid: u32) {
    crate::win_native::terminate_process(pid);
}

#[allow(clippy::too_many_arguments)]
async fn worker_loop(
    worker_id: usize,
    inner: Arc<Mutex<EngineInner>>,
    paths: AppPaths,
    probe_cache: Arc<Mutex<ProbeCache>>,
    running_flag: Arc<AtomicBool>,
    job_guard: Arc<JobGuard>,
    _wake: Arc<Notify>,
    app: AppHandle,
    ffmpeg_bin: PathBuf,
    ffprobe_bin: PathBuf,
) {
    let mut completed_any_in_loop = false;
    loop {
        // Atomically hand off from previous item directly to next queued item (zero empty-worker UI flash)
        let (claimed, save_pkt) = {
            let mut guard = inner.lock().await;
            let save_snapshot = if completed_any_in_loop {
                Some(guard.sync_active_to_index(true))
            } else {
                None
            };
            if guard.stopping || (completed_any_in_loop && guard.stop_after_current) {
                guard.workers.remove(&worker_id);
                guard.controls.remove(&worker_id);
                (None, save_snapshot)
            } else if let Some(it) = guard.items.iter_mut().find(|i| i.status == ItemStatus::Queued)
            {
                it.status = ItemStatus::Probing;
                it.error = None;
                it.note = None;
                let snap_item = it.clone();
                let settings = guard.settings.clone();
                let system = guard.system.clone();
                let is_paused = guard.global_paused;
                let eff_conc = effective_concurrency(&settings, &system);
                guard.workers.insert(
                    worker_id,
                    ActiveWorkerState {
                        worker_id,
                        item_id: snap_item.id.clone(),
                        file_name: snap_item.file_name.clone(),
                        stage: "probing".into(),
                        progress_pct: 0.0,
                        fps: 0.0,
                        speed: 0.0,
                        out_time_sec: 0.0,
                        total_duration_sec: snap_item
                            .probe
                            .as_ref()
                            .map(|p| p.duration_sec)
                            .unwrap_or(0.0),
                        current_out_bytes: 0,
                        est_final_bytes: None,
                        input_size_bytes: snap_item.input_size_bytes,
                        eta_sec: None,
                        elapsed_sec: 0,
                        paused: is_paused,
                        source_summary: snap_item
                            .probe
                            .as_ref()
                            .map(describe_source)
                            .unwrap_or_else(|| "Inspecting…".into()),
                        target_summary: describe_target(&settings.config),
                    },
                );
                guard.controls.insert(
                    worker_id,
                    WorkerControl {
                        pid: None,
                        paused: is_paused,
                        paused_since: if is_paused {
                            Some(Instant::now())
                        } else {
                            None
                        },
                        paused_accum_ms: 0,
                        skip_requested: false,
                        stop_requested: false,
                        temp_path: None,
                    },
                );
                (Some((snap_item, settings, system, eff_conc)), save_snapshot)
            } else {
                guard.workers.remove(&worker_id);
                guard.controls.remove(&worker_id);
                (None, save_snapshot)
            }
        };

        if let Some(pkt) = save_pkt {
            let paths_save = paths.clone();
            tokio::task::spawn_blocking(move || pkt.persist(&paths_save));
        }

        let Some((item, settings, system, eff_conc)) = claimed else {
            break;
        };

        emit_current(&inner, &app).await;

        // Wait if globally paused before spawning
        loop {
            let (paused, stop_req, skip_req) = {
                let g = inner.lock().await;
                let ctrl = g.controls.get(&worker_id);
                (
                    g.global_paused,
                    g.stopping || ctrl.map(|c| c.stop_requested).unwrap_or(false),
                    ctrl.map(|c| c.skip_requested).unwrap_or(false),
                )
            };
            if stop_req || skip_req || !paused {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }

        process_one_item(
            worker_id,
            item,
            settings,
            system,
            eff_conc,
            &inner,
            &paths,
            &probe_cache,
            &job_guard,
            &app,
            &ffmpeg_bin,
            &ffprobe_bin,
        )
        .await;

        completed_any_in_loop = true;
    }

    // Worker exiting — check if last active worker
    let (finished_action, final_save_pkt) = {
        let mut guard = inner.lock().await;
        guard.active_worker_tasks = guard.active_worker_tasks.saturating_sub(1);
        if guard.active_worker_tasks == 0 {
            guard.running = false;
            running_flag.store(false, Ordering::Relaxed);
            guard.global_paused = false;
            let was_stopped = guard.stopping || guard.stop_after_current;
            guard.stopping = false;
            guard.stop_after_current = false;
            set_sleep_prevention(false);
            let pkt = guard.sync_active_to_index(true);

            let act = if !was_stopped && guard.session_completed_ok > 0 {
                match guard.settings.after_finish {
                    AfterFinishAction::Beep => Some(AfterFinishAction::Beep),
                    AfterFinishAction::Sleep | AfterFinishAction::Shutdown => {
                        guard.pending_power_action = Some(guard.settings.after_finish.clone());
                        None
                    }
                    AfterFinishAction::Nothing => None,
                }
            } else {
                None
            };
            (act, Some(pkt))
        } else {
            (None, None)
        }
    };

    if let Some(pkt) = final_save_pkt {
        let paths_save = paths.clone();
        let _ = tokio::task::spawn_blocking(move || pkt.persist(&paths_save)).await;
    }

    if let Some(AfterFinishAction::Beep) = finished_action {
        let _ = execute_after_finish(&AfterFinishAction::Beep);
    }

    emit_current(&inner, &app).await;
}

#[allow(clippy::too_many_arguments)]
async fn process_one_item(
    worker_id: usize,
    item: QueueItem,
    settings: AppSettings,
    system: SystemProfile,
    eff_conc: usize,
    inner: &Arc<Mutex<EngineInner>>,
    paths: &AppPaths,
    probe_cache: &Arc<Mutex<ProbeCache>>,
    job_guard: &Arc<JobGuard>,
    app: &AppHandle,
    ffmpeg_bin: &Path,
    ffprobe_bin: &Path,
) {
    let mut input_path = PathBuf::from(&item.input_path);
    if !input_path.is_file() {
        // Attempt zero-false-positive automatic relink if the user renamed the file in-place in Explorer
        let occupied_lower: std::collections::HashSet<String> = {
            let g = inner.lock().await;
            let mut set = std::collections::HashSet::with_capacity(g.items.len() * 2);
            for other in &g.items {
                if other.id != item.id {
                    set.insert(other.input_path.to_ascii_lowercase());
                }
                if let Some(ref op) = other.output_path {
                    set.insert(op.to_ascii_lowercase());
                }
            }
            set
        };
        let old_p = input_path.clone();
        let exp_size = item.input_size_bytes;
        let exp_mtime = item.mtime_ms;
        let relinked = tokio::task::spawn_blocking(move || {
            find_renamed_in_same_dir(&old_p, exp_size, exp_mtime, &occupied_lower)
        })
        .await
        .ok()
        .flatten();

        if let Some((new_path, new_mtime)) = relinked {
            let new_str = new_path.to_string_lossy().to_string();
            let new_name = new_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&item.file_name)
                .to_string();
            {
                let mut g = inner.lock().await;
                if let Some(it) = g.items.iter_mut().find(|i| i.id == item.id) {
                    it.input_path = new_str;
                    it.file_name = new_name.clone();
                    it.mtime_ms = new_mtime;
                }
                if let Some(ws) = g.workers.get_mut(&worker_id) {
                    ws.file_name = new_name;
                }
            }
            input_path = new_path;
            emit_current(inner, app).await;
        } else {
            finish_item_error(
                inner,
                &item.id,
                "Source file missing on disk (moved or deleted).",
            )
            .await;
            return;
        }
    }

    // Detect if the source file was modified/replaced externally since it was probed
    let disk_meta_changed = std::fs::metadata(&input_path)
        .map(|m| {
            let disk_len = m.len();
            let disk_mtime = file_mtime_ms(&m);
            disk_len != item.input_size_bytes
                || (item.mtime_ms > 0 && disk_mtime > 0 && disk_mtime.abs_diff(item.mtime_ms) > 2_000)
        })
        .unwrap_or(false);

    // 1. Authoritative full ffprobe before encoding (upgrades any fast header-only probe or changed file)
    let probe = match item.probe.clone() {
        Some(p) if !p.fast_probe && !disk_meta_changed => p,
        _ => {
            let fp = ffprobe_bin.to_path_buf();
            let ip = input_path.clone();
            match tokio::task::spawn_blocking(move || probe_media(&fp, &ip)).await {
                Ok(Ok(p)) => p,
                Ok(Err(e)) => {
                    finish_item_error(inner, &item.id, &e).await;
                    return;
                }
                Err(e) => {
                    finish_item_error(inner, &item.id, &format!("Probe failed: {e}")).await;
                    return;
                }
            }
        }
    };

    // Update probe & summary
    {
        let mut g = inner.lock().await;
        if let Some(it) = g.items.iter_mut().find(|i| i.id == item.id) {
            it.probe = Some(probe.clone());
            it.input_size_bytes = probe.size_bytes;
        }
        if let Some(ws) = g.workers.get_mut(&worker_id) {
            ws.total_duration_sec = probe.duration_sec;
            ws.input_size_bytes = probe.size_bytes;
            ws.source_summary = describe_source(&probe);
        }
    }

    // 2. Validate stream availability & skip already-AV1 check
    if settings.config.video_codec == "none" && !probe.has_audio {
        finish_item_error(inner, &item.id, "This file has no audio track to extract.").await;
        return;
    }
    if settings.config.video_codec != "none" && !probe.has_video {
        finish_item_error(inner, &item.id, "This file has no video track.").await;
        return;
    }
    if settings.skip_already_av1 && !item.force_encode {
        if let Some(reason) = should_skip_already_av1(&probe, &settings.config) {
            finish_item_skipped(inner, &item.id, &reason).await;
            return;
        }
    }

    // 3. Resolve paths & check free disk space
    let container = resolve_container(&settings.config);
    let resolved = match resolve_output_paths(
        &input_path,
        &item.relative_dir,
        &settings,
        &container,
        &item.id,
    ) {
        Ok(r) => r,
        Err(e) => {
            finish_item_error(inner, &item.id, &e).await;
            return;
        }
    };

    if let Some(free) = free_disk_bytes(&resolved.output_dir) {
        // Require at least max(250 MB, 20% of input size) headroom before starting
        let needed = (probe.size_bytes / 5).max(250 * 1024 * 1024);
        if free < needed {
            finish_item_error(
                inner,
                &item.id,
                &format!(
                    "Low disk space on target drive ({:.1} MB free).",
                    free as f64 / 1_048_576.0
                ),
            )
            .await;
            return;
        }
    }

    // 4. Build FFmpeg command
    let svt_lp = compute_svt_lp(system.logical_cores, eff_conc, &settings.cpu_priority);
    let (ff_args, audio_note) = build_ffmpeg_args(
        &input_path,
        &resolved.temp_path,
        &probe,
        &settings.config,
        &container,
        svt_lp,
    );

    {
        let mut g = inner.lock().await;
        if let Some(it) = g.items.iter_mut().find(|i| i.id == item.id) {
            it.status = ItemStatus::Encoding;
        }
        if let Some(ws) = g.workers.get_mut(&worker_id) {
            ws.stage = "encoding".into();
        }
        if let Some(ctrl) = g.controls.get_mut(&worker_id) {
            ctrl.temp_path = Some(resolved.temp_path.clone());
        }
    }
    emit_current(inner, app).await;

    let mut cmd = tokio::process::Command::new(ffmpeg_bin);
    cmd.args(&ff_args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_tokio_hidden_command(&mut cmd, Some(&settings.cpu_priority));

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            finish_item_error(inner, &item.id, &format!("Failed starting FFmpeg: {e}")).await;
            return;
        }
    };

    if let Some(pid) = child.id() {
        job_guard.assign_pid(pid);
        let mut g = inner.lock().await;
        if let Some(ctrl) = g.controls.get_mut(&worker_id) {
            ctrl.pid = Some(pid);
            if ctrl.paused {
                suspend_process(pid);
            }
        }
    }

    let started = Instant::now();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    // Drain stderr concurrently so FFmpeg never deadlocks on full stderr pipe
    let stderr_handle = tokio::spawn(async move {
        let mut lines = Vec::new();
        if let Some(err_pipe) = stderr {
            let mut reader = BufReader::new(err_pipe).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                if lines.len() < 40 {
                    lines.push(line);
                }
            }
        }
        lines.join(" | ")
    });

    // Stream `-progress pipe:1`
    let video_active = settings.config.video_codec != "none" && probe.has_video;
    let mut cur_frame = 0u64;
    let mut cur_out_time_sec = 0.0f64;
    let mut cur_fps = 0.0f64;
    let mut cur_speed = 0.0f64;
    let mut cur_total_size = 0u64;
    let mut ema_est_bytes: Option<f64> = None;
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    if let Some(out_pipe) = stdout {
        let mut reader = BufReader::new(out_pipe).lines();
        while let Ok(Some(line)) = reader.next_line().await {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k {
                "frame" => {
                    if let Ok(fr) = v.parse::<u64>() {
                        cur_frame = cur_frame.max(fr);
                    }
                }
                "out_time_us" => {
                    if let Ok(us) = v.parse::<i64>() {
                        if us >= 0 && (!video_active || cur_frame > 0) {
                            let sec = (us as f64) / 1_000_000.0;
                            // Monotonic clamp: prevents `-c:a copy` + SVT-AV1 lookahead interleaving from moving progress backward
                            cur_out_time_sec = cur_out_time_sec.max(sec);
                        }
                    }
                }
                "fps" => {
                    if let Ok(f) = v.parse::<f64>() {
                        if f.is_finite() && f >= 0.0 {
                            cur_fps = (f * 10.0).round() / 10.0;
                        }
                    }
                }
                "speed" => {
                    if let Ok(s) = v.trim_end_matches('x').parse::<f64>() {
                        if s.is_finite() && s >= 0.0 {
                            cur_speed = (s * 100.0).round() / 100.0;
                        }
                    }
                }
                "total_size" => {
                    if let Ok(sz) = v.parse::<u64>() {
                        cur_total_size = sz;
                    }
                }
                "progress" => {
                    let should_emit = v == "end" || last_emit.elapsed() >= Duration::from_millis(240);
                    if should_emit {
                        last_emit = Instant::now();
                        let dur = probe.duration_sec;
                        let pct = if dur > 0.1 {
                            ((cur_out_time_sec / dur) * 100.0).clamp(0.0, 99.6)
                        } else {
                            0.0
                        };

                        if pct >= 2.0 && cur_total_size > 0 {
                            let raw_est = (cur_total_size as f64) / (pct / 100.0);
                            ema_est_bytes = Some(match ema_est_bytes {
                                Some(prev) => prev * 0.78 + raw_est * 0.22,
                                None => raw_est,
                            });
                        }

                        {
                            let mut g = inner.lock().await;
                            let paused_ms = g
                                .controls
                                .get(&worker_id)
                                .map(|c| {
                                    let live_p = c
                                        .paused_since
                                        .map(|s| Instant::now().duration_since(s).as_millis() as u64)
                                        .unwrap_or(0);
                                    c.paused_accum_ms + live_p
                                })
                                .unwrap_or(0);
                            let active_elapsed_sec = started
                                .elapsed()
                                .as_millis()
                                .saturating_sub(paused_ms as u128)
                                / 1000;

                            let eta_sec = if cur_speed > 0.01 && dur > cur_out_time_sec {
                                Some(((dur - cur_out_time_sec) / cur_speed).ceil() as u64)
                            } else if pct >= 2.0 && active_elapsed_sec > 1 {
                                let rem = ((active_elapsed_sec as f64) * (100.0 - pct) / pct).ceil();
                                Some(rem.max(0.0) as u64)
                            } else {
                                None
                            };

                            if let Some(ws) = g.workers.get_mut(&worker_id) {
                                let next_pct = (pct * 10.0).round() / 10.0;
                                ws.progress_pct = ws.progress_pct.max(next_pct);
                                ws.fps = cur_fps;
                                ws.speed = cur_speed;
                                ws.out_time_sec = ws.out_time_sec.max(cur_out_time_sec);
                                ws.current_out_bytes = ws.current_out_bytes.max(cur_total_size);
                                ws.est_final_bytes = ema_est_bytes.map(|b| b.round() as u64);
                                ws.eta_sec = eta_sec;
                                ws.elapsed_sec = ws.elapsed_sec.max(active_elapsed_sec as u64);
                            }
                        }
                        emit_worker_progress(inner, app).await;
                    }
                }
                _ => {}
            }
        }
    }

    let status = child.wait().await;
    let stderr_text = stderr_handle.await.unwrap_or_default();

    // Check stop / skip flags first
    let (stop_req, skip_req, paused_ms) = {
        let mut guard = inner.lock().await;
        let stopping = guard.stopping;
        if let Some(ctrl) = guard.controls.get_mut(&worker_id) {
            ctrl.pid = None;
            (ctrl.stop_requested || stopping, ctrl.skip_requested, ctrl.paused_accum_ms)
        } else {
            (stopping, false, 0)
        }
    };

    if stop_req {
        let _ = std::fs::remove_file(&resolved.temp_path);
        let mut g = inner.lock().await;
        if let Some(it) = g.items.iter_mut().find(|i| i.id == item.id) {
            it.status = ItemStatus::Queued;
        }
        return;
    }

    if skip_req {
        let _ = std::fs::remove_file(&resolved.temp_path);
        finish_item_skipped(inner, &item.id, "Skipped by user").await;
        return;
    }

    let ok_exit = status.map(|s| s.success()).unwrap_or(false);
    if !ok_exit {
        let _ = std::fs::remove_file(&resolved.temp_path);
        let msg = if stderr_text.is_empty() {
            "FFmpeg exited with an error.".into()
        } else {
            format!(
                "FFmpeg failed: {}",
                stderr_text.chars().take(240).collect::<String>()
            )
        };
        finish_item_error(inner, &item.id, &msg).await;
        return;
    }

    // 5. 6-Step Playability Verification
    {
        let mut g = inner.lock().await;
        if let Some(it) = g.items.iter_mut().find(|i| i.id == item.id) {
            it.status = ItemStatus::Verifying;
        }
        if let Some(ws) = g.workers.get_mut(&worker_id) {
            ws.stage = "verifying".into();
            ws.progress_pct = 99.7;
            ws.eta_sec = Some(1);
        }
    }
    emit_current(inner, app).await;

    let ff_v = ffmpeg_bin.to_path_buf();
    let fp_v = ffprobe_bin.to_path_buf();
    let probe_v = probe.clone();
    let tmp_v = resolved.temp_path.clone();
    let cfg_v = settings.config.clone();

    let verify_res = tokio::task::spawn_blocking(move || {
        verify_encoded_file(&ff_v, &fp_v, &probe_v, &tmp_v, &cfg_v)
    })
    .await;

    let out_probe = match verify_res {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => {
            let _ = std::fs::remove_file(&resolved.temp_path);
            finish_item_error(inner, &item.id, &e).await;
            return;
        }
        Err(e) => {
            let _ = std::fs::remove_file(&resolved.temp_path);
            finish_item_error(inner, &item.id, &format!("Verify task crashed: {e}")).await;
            return;
        }
    };

    // 6. Never Inflate protection
    if settings.never_inflate && !item.force_encode && out_probe.size_bytes >= probe.size_bytes {
        let _ = std::fs::remove_file(&resolved.temp_path);
        finish_item_skipped(
            inner,
            &item.id,
            "Compressed output was not smaller than original — original kept untouched",
        )
        .await;
        return;
    }

    // 7. Safe Deletion / Atomic Move to Final Destination
    let orig_mtime = std::fs::metadata(&input_path).and_then(|m| m.modified()).ok();
    let mut notes: Vec<String> = Vec::new();
    if let Some(n) = audio_note {
        notes.push(n);
    }

    let mut original_deleted = false;
    let final_path = if settings.delete_original_after_verify {
        let del_result = delete_file_with_retry(&input_path, &settings.delete_mode).await;

        match del_result {
            Ok(_) => {
                original_deleted = true;
                match move_file_safe_retry(&resolved.temp_path, &resolved.replace_final_path).await {
                    Ok(_) => resolved.replace_final_path.clone(),
                    Err(e) => {
                        notes.push(format!("Saved with alternate name ({e})"));
                        if let Err(mv_err) =
                            move_file_safe_retry(&resolved.temp_path, &resolved.keep_final_path).await
                        {
                            finish_item_error(
                                inner,
                                &item.id,
                                &format!("Original deleted but finalizing output failed: {mv_err}"),
                            )
                            .await;
                            return;
                        }
                        resolved.keep_final_path.clone()
                    }
                }
            }
            Err(e) => {
                // Non-destructive fallback: never lose the verified compressed output!
                notes.push(format!(
                    "Original kept (could not delete: {e}); saved separately"
                ));
                if let Err(mv_err) =
                    move_file_safe_retry(&resolved.temp_path, &resolved.keep_final_path).await
                {
                    finish_item_error(inner, &item.id, &format!("Failed finalizing output: {mv_err}"))
                        .await;
                    return;
                }
                resolved.keep_final_path.clone()
            }
        }
    } else {
        if let Err(mv_err) =
            move_file_safe_retry(&resolved.temp_path, &resolved.keep_final_path).await
        {
            finish_item_error(inner, &item.id, &format!("Failed finalizing output: {mv_err}"))
                .await;
            return;
        }
        resolved.keep_final_path.clone()
    };

    // Optionally preserve original modified timestamp for library chronological order
    if settings.preserve_timestamps {
        if let Some(mt) = orig_mtime {
            if let Ok(f) = OpenOptions::new().write(true).open(&final_path) {
                let _ = f.set_modified(mt);
            }
        }
    }

    // Update probe cache with final compressed file metadata so re-drops instantly know it's AV1
    if let Ok(meta) = std::fs::metadata(&final_path) {
        let final_str = final_path.to_string_lossy().to_string();
        let mut cache = probe_cache.lock().await;
        cache.insert(&final_str, meta.len(), file_mtime_ms(&meta), out_probe.clone());
        cache.save_if_dirty(&paths.probe_cache_file());
    }

    let elapsed_sec = ((started.elapsed().as_millis().saturating_sub(paused_ms as u128)) as f64)
        / 1000.0;
    let saved_bytes = (probe.size_bytes as i64) - (out_probe.size_bytes as i64);
    let saved_pct = if probe.size_bytes > 0 {
        ((saved_bytes as f64) / (probe.size_bytes as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };

    let mut g = inner.lock().await;
    g.session_completed_ok += 1;
    let fseq = g.next_finished_seq;
    g.next_finished_seq += 1;
    if let Some(it) = g.items.iter_mut().find(|i| i.id == item.id) {
        it.status = ItemStatus::Done;
        it.finished_seq = fseq;
        it.output_path = Some(final_path.to_string_lossy().to_string());
        it.output_size_bytes = Some(out_probe.size_bytes);
        it.saved_bytes = Some(saved_bytes);
        it.saved_pct = Some(saved_pct);
        it.elapsed_sec = Some((elapsed_sec * 10.0).round() / 10.0);
        it.verified = true;
        it.original_deleted = original_deleted;
        it.note = if notes.is_empty() {
            None
        } else {
            Some(notes.join(" · "))
        };
    }
    repartition_finished(&mut g.items);
}

async fn delete_file_with_retry(path: &Path, mode: &DeleteMode) -> Result<(), String> {
    let mut last_err = String::new();
    for attempt in 0..4u32 {
        let p = path.to_path_buf();
        let m = mode.clone();
        let res = tokio::task::spawn_blocking(move || match m {
            DeleteMode::RecycleBin => trash::delete(&p).map_err(|e| e.to_string()),
            DeleteMode::Permanent => std::fs::remove_file(&p).map_err(|e| e.to_string()),
        })
        .await
        .map_err(|e| e.to_string())?;

        match res {
            Ok(_) => return Ok(()),
            Err(e) => {
                last_err = e;
                if attempt < 3 {
                    tokio::time::sleep(Duration::from_millis(160 * (attempt as u64 + 1))).await;
                }
            }
        }
    }
    Err(last_err)
}

async fn move_file_safe_retry(from: &Path, to: &Path) -> Result<(), String> {
    let mut last_err = String::new();
    // Retry rename first (handles brief Windows Defender / Explorer / Recycle Bin handle release)
    for attempt in 0..8u32 {
        match std::fs::rename(from, to) {
            Ok(_) => return Ok(()),
            Err(e) => {
                last_err = e.to_string();
                if attempt < 7 {
                    tokio::time::sleep(Duration::from_millis(140 * (attempt as u64 + 1).min(4)))
                        .await;
                }
            }
        }
    }
    // Cross-volume or locked-rename fallback: copy + remove temp
    let from_c = from.to_path_buf();
    let to_c = to.to_path_buf();
    let copy_res = tokio::task::spawn_blocking(move || {
        std::fs::copy(&from_c, &to_c).map_err(|e| format!("Copy failed: {e}"))?;
        let _ = std::fs::remove_file(&from_c);
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| e.to_string())?;

    copy_res.map_err(|e| format!("{last_err}; {e}"))
}

/// Keeps canonical [Active, Queued (in current order), Finished (newest-finished-first)] partition
/// without re-sorting queued items or scrambling finished items.
fn repartition_finished(items: &mut Vec<QueueItem>) {
    let mut active = Vec::new();
    let mut queued = Vec::new();
    let mut finished = Vec::new();
    for it in items.drain(..) {
        match it.status {
            ItemStatus::Probing | ItemStatus::Encoding | ItemStatus::Verifying => active.push(it),
            ItemStatus::Queued => queued.push(it),
            _ => finished.push(it),
        }
    }
    finished.sort_by(|a, b| {
        b.finished_seq
            .cmp(&a.finished_seq)
            .then_with(|| a.added_seq.cmp(&b.added_seq))
    });
    items.extend(active);
    items.extend(queued);
    items.extend(finished);
}

async fn finish_item_error(inner: &Arc<Mutex<EngineInner>>, id: &str, msg: &str) {
    let mut g = inner.lock().await;
    let fseq = g.next_finished_seq;
    g.next_finished_seq += 1;
    if let Some(it) = g.items.iter_mut().find(|i| i.id == id) {
        it.status = ItemStatus::Error;
        it.finished_seq = fseq;
        it.error = Some(msg.to_string());
    }
    repartition_finished(&mut g.items);
}

async fn finish_item_skipped(inner: &Arc<Mutex<EngineInner>>, id: &str, reason: &str) {
    let mut g = inner.lock().await;
    let fseq = g.next_finished_seq;
    g.next_finished_seq += 1;
    if let Some(it) = g.items.iter_mut().find(|i| i.id == id) {
        it.status = ItemStatus::Skipped;
        it.finished_seq = fseq;
        it.note = Some(reason.to_string());
    }
    repartition_finished(&mut g.items);
}

async fn emit_worker_progress(inner: &Arc<Mutex<EngineInner>>, app: &AppHandle) {
    let ev = {
        let g = inner.lock().await;
        build_worker_progress(&g)
    };
    update_taskbar_progress_raw(app, ev.running, ev.paused, ev.overall_pct, false);
    let _ = app.emit("worker-progress", &ev);
}

async fn emit_current(inner: &Arc<Mutex<EngineInner>>, app: &AppHandle) {
    let snap = {
        let g = inner.lock().await;
        build_snapshot(&g)
    };
    update_taskbar_progress(app, &snap);
    let _ = app.emit("queue-state", &snap);
}
