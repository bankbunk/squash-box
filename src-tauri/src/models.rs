use serde::{Deserialize, Serialize};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO: &str = "bankbunk/squash-box";
pub const FFMPEG_REPO: &str = "nekotrix/FFmpeg-Builds-SVT-AV1-Essential";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum PresetId {
    Av1Essential,
    Av1Tiny,
    #[serde(rename = "hevc-10bit", alias = "hevc10bit")]
    Hevc10bit,
    AudioOnly,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    SameFolder,
    Subfolder,
    CustomFolder,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeleteMode {
    RecycleBin,
    Permanent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CpuPriority {
    Background,
    Eco,
    Normal,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AfterFinishAction {
    Nothing,
    Beep,
    Sleep,
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EncoderConfig {
    pub video_codec: String,     // "libsvtav1" | "libx265" | "none"
    pub bit_depth: u8,           // 10 | 8
    pub crf: u8,                 // SVT-AV1 1..63 (default 46), x265 1..51 (default 28)
    pub encoder_preset: String,  // SVT-AV1 "3".."10" (default "6"), x265 "fast"|"medium"|"slow"
    pub av1_film_grain: u8,      // 0..50 (default 0 off)
    pub max_resolution: String,  // "source" | "2160" | "1440" | "1080" | "720" | "480"
    pub max_fps: String,         // "source" | "60" | "30" | "24"
    pub fps_mode: String,        // "peak" | "cfr"
    pub audio_codec: String,     // "copy" | "aac" | "libopus" | "none"
    pub audio_bitrate_kbps: u16, // 64..320 (default 192)
    pub container: String,       // "mp4" | "mkv" | "m4a"
    pub faststart: bool,
    pub keep_subtitles: bool,
    pub keep_chapters: bool,
    pub keep_metadata: bool,
    pub denoise: String,         // "off" | "light" | "medium"
    pub deinterlace: bool,
}

impl EncoderConfig {
    pub fn for_preset(preset: &PresetId) -> Self {
        match preset {
            PresetId::Av1Essential | PresetId::Custom => Self {
                video_codec: "libsvtav1".into(),
                bit_depth: 10,
                crf: 46,
                encoder_preset: "6".into(),
                av1_film_grain: 0,
                max_resolution: "1080".into(),
                max_fps: "30".into(),
                fps_mode: "peak".into(),
                audio_codec: "copy".into(),
                audio_bitrate_kbps: 192,
                container: "mp4".into(),
                faststart: true,
                keep_subtitles: true,
                keep_chapters: true,
                keep_metadata: true,
                denoise: "off".into(),
                deinterlace: false,
            },
            PresetId::Av1Tiny => Self {
                video_codec: "libsvtav1".into(),
                bit_depth: 10,
                crf: 50,
                encoder_preset: "5".into(),
                av1_film_grain: 0,
                max_resolution: "1080".into(),
                max_fps: "30".into(),
                fps_mode: "peak".into(),
                audio_codec: "copy".into(),
                audio_bitrate_kbps: 160,
                container: "mp4".into(),
                faststart: true,
                keep_subtitles: true,
                keep_chapters: true,
                keep_metadata: true,
                denoise: "off".into(),
                deinterlace: false,
            },
            PresetId::Hevc10bit => Self {
                video_codec: "libx265".into(),
                bit_depth: 10,
                crf: 28,
                encoder_preset: "medium".into(),
                av1_film_grain: 0,
                max_resolution: "1080".into(),
                max_fps: "30".into(),
                fps_mode: "peak".into(),
                audio_codec: "copy".into(),
                audio_bitrate_kbps: 192,
                container: "mp4".into(),
                faststart: true,
                keep_subtitles: true,
                keep_chapters: true,
                keep_metadata: true,
                denoise: "off".into(),
                deinterlace: false,
            },
            PresetId::AudioOnly => Self {
                video_codec: "none".into(),
                bit_depth: 8,
                crf: 46,
                encoder_preset: "6".into(),
                av1_film_grain: 0,
                max_resolution: "source".into(),
                max_fps: "source".into(),
                fps_mode: "peak".into(),
                audio_codec: "copy".into(),
                audio_bitrate_kbps: 192,
                container: "m4a".into(),
                faststart: true,
                keep_subtitles: false,
                keep_chapters: true,
                keep_metadata: true,
                denoise: "off".into(),
                deinterlace: false,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CustomPreset {
    pub id: String,
    pub name: String,
    pub config: EncoderConfig,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum StartupBehavior {
    #[default]
    OpenUnfinished,
    DropBox,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum QueueSortMode {
    #[default]
    Default,
    MostInefficient,
    MostSavings,
    QuickWins,
    OldestCodecs,
    LargestSize,
    SmallestSize,
    HighestBitrate,
    LongestDuration,
    ShortestDuration,
    NameAsc,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ListViewPrefs {
    pub density: String, // "compact" | "normal" | "tall" | "xl"
    pub show_thumbnails: bool,
    pub show_folder_path: bool,
    pub show_efficiency: bool,
    pub show_active_thumb: bool,
}

impl Default for ListViewPrefs {
    fn default() -> Self {
        Self {
            density: "normal".into(),
            show_thumbnails: true,
            show_folder_path: false,
            show_efficiency: true,
            show_active_thumb: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub preset_id: PresetId,
    pub active_custom_preset_id: Option<String>,
    pub custom_presets: Vec<CustomPreset>,
    pub config: EncoderConfig,
    pub output_mode: OutputMode,
    pub subfolder_name: String,
    pub custom_output_dir: String,
    pub preserve_folder_tree: bool,
    pub filename_suffix: String,
    pub delete_original_after_verify: bool,
    pub delete_mode: DeleteMode,
    pub preserve_timestamps: bool,
    pub never_inflate: bool,
    pub skip_already_av1: bool,
    pub concurrency_mode: String, // "auto" | "1" | "2" | "3" | "4"
    pub cpu_priority: CpuPriority,
    pub prevent_sleep: bool,
    pub after_finish: AfterFinishAction,
    pub check_updates_on_startup: bool,
    pub startup_behavior: StartupBehavior,
    pub list_view: ListViewPrefs,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            preset_id: PresetId::Av1Essential,
            active_custom_preset_id: None,
            custom_presets: Vec::new(),
            config: EncoderConfig::for_preset(&PresetId::Av1Essential),
            output_mode: OutputMode::SameFolder,
            subfolder_name: "Squashed".into(),
            custom_output_dir: String::new(),
            preserve_folder_tree: true,
            filename_suffix: " [AV1]".into(),
            delete_original_after_verify: false,
            delete_mode: DeleteMode::RecycleBin,
            preserve_timestamps: false,
            never_inflate: true,
            skip_already_av1: true,
            concurrency_mode: "auto".into(),
            cpu_priority: CpuPriority::Background,
            prevent_sleep: true,
            after_finish: AfterFinishAction::Nothing,
            check_updates_on_startup: true,
            startup_behavior: StartupBehavior::OpenUnfinished,
            list_view: ListViewPrefs::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemProfile {
    pub cpu_name: String,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub total_ram_gb: f64,
    pub gpu_name: Option<String>,
    pub recommended_concurrency: usize,
    pub recommended_reason: String,
    pub ffmpeg_available: bool,
    pub ffmpeg_path: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub has_svt_av1_essential: bool,
    pub portable_mode: bool,
    pub data_dir: String,
    pub app_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MediaProbe {
    pub duration_sec: f64,
    pub size_bytes: u64,
    pub bitrate_kbps: u64,
    pub has_video: bool,
    pub has_audio: bool,
    pub video_codec: Option<String>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub pix_fmt: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: u16,
    pub audio_sample_rate: u32,
    pub audio_bitrate_kbps: u32,
    pub text_subtitle_indices: Vec<usize>,
    pub encoded_by_squash: bool,
    #[serde(default)]
    pub fast_probe: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    Queued,
    Probing,
    Encoding,
    Verifying,
    Done,
    Skipped,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub id: String,
    pub input_path: String,
    pub file_name: String,
    pub relative_dir: String,
    pub input_size_bytes: u64,
    pub probe: Option<MediaProbe>,
    pub status: ItemStatus,
    pub output_path: Option<String>,
    pub output_size_bytes: Option<u64>,
    pub saved_bytes: Option<i64>,
    pub saved_pct: Option<f64>,
    pub elapsed_sec: Option<f64>,
    pub verified: bool,
    pub original_deleted: bool,
    #[serde(default)]
    pub force_encode: bool,
    #[serde(default)]
    pub added_seq: u64,
    #[serde(default)]
    pub finished_seq: u64,
    #[serde(default)]
    pub mtime_ms: u64,
    pub note: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveWorkerState {
    pub worker_id: usize,
    pub item_id: String,
    pub file_name: String,
    pub stage: String, // "probing" | "encoding" | "verifying"
    pub progress_pct: f64,
    pub fps: f64,
    pub speed: f64,
    pub out_time_sec: f64,
    pub total_duration_sec: f64,
    pub current_out_bytes: u64,
    pub est_final_bytes: Option<u64>,
    pub input_size_bytes: u64,
    pub eta_sec: Option<u64>,
    pub elapsed_sec: u64,
    pub paused: bool,
    pub source_summary: String,
    pub target_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RescanReport {
    pub added: usize,
    pub relinked: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedQueueSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub sort_mode: QueueSortMode,
    pub total_count: usize,
    pub queued_count: usize,
    pub done_count: usize,
    pub skipped_count: usize,
    pub error_count: usize,
    pub total_input_bytes: u64,
    pub total_saved_bytes: i64,
    #[serde(default)]
    pub source_folders: Vec<String>,
    #[serde(default)]
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSnapshot {
    pub active_queue_id: Option<String>,
    pub active_queue_name: String,
    pub active_source_folders: Vec<String>,
    pub saved_queues: Vec<SavedQueueSummary>,
    pub running: bool,
    pub paused: bool,
    pub effective_concurrency: usize,
    pub workers: Vec<ActiveWorkerState>,
    pub items: Vec<QueueItem>,
    pub total_count: usize,
    pub queued_count: usize,
    pub done_count: usize,
    pub skipped_count: usize,
    pub error_count: usize,
    pub overall_pct: f64,
    pub total_input_bytes: u64,
    pub total_saved_bytes: i64,
    pub batch_eta_sec: Option<u64>,
    pub pending_power_action: Option<AfterFinishAction>,
    pub sort_mode: QueueSortMode,
    pub probing_remaining: usize,
    pub stop_after_current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerProgressEvent {
    pub running: bool,
    pub paused: bool,
    pub stop_after_current: bool,
    pub workers: Vec<ActiveWorkerState>,
    pub overall_pct: f64,
    pub batch_eta_sec: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapPayload {
    pub system: SystemProfile,
    pub settings: AppSettings,
    pub queue: QueueSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_url: String,
    pub release_notes: String,
    pub update_zip_url: Option<String>,
    pub update_zip_size: Option<u64>,
    pub checksums_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegUpdateInfo {
    pub installed: bool,
    pub installed_version: Option<String>,
    pub installed_date: Option<String>,
    pub latest_date: String,
    pub latest_name: String,
    pub asset_name: String,
    pub asset_size: u64,
    pub has_update: bool,
    pub bin_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegUpdateResult {
    pub system: SystemProfile,
    pub message: String,
    pub updated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskProgressEvent {
    pub kind: String, // "app_update" | "ffmpeg_update"
    pub stage: String,
    pub pct: f64,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "mov", "avi", "wmv", "flv", "webm", "m4v", "ts", "m2ts", "mts", "mpg", "mpeg",
    "vob", "ogv", "3gp", "divx", "rmvb", "asf", "f4v",
];

pub fn is_video_extension(ext: &str) -> bool {
    let low = ext.trim_start_matches('.').to_ascii_lowercase();
    VIDEO_EXTENSIONS.contains(&low.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_ids_serialize_exact_frontend_kebab_names() {
        assert_eq!(serde_json::to_string(&PresetId::Av1Essential).unwrap(), "\"av1-essential\"");
        assert_eq!(serde_json::to_string(&PresetId::Av1Tiny).unwrap(), "\"av1-tiny\"");
        assert_eq!(serde_json::to_string(&PresetId::Hevc10bit).unwrap(), "\"hevc-10bit\"");
        assert_eq!(serde_json::to_string(&PresetId::AudioOnly).unwrap(), "\"audio-only\"");
        assert_eq!(serde_json::to_string(&PresetId::Custom).unwrap(), "\"custom\"");
        assert_eq!(serde_json::from_str::<PresetId>("\"hevc-10bit\"").unwrap(), PresetId::Hevc10bit);
        assert_eq!(serde_json::from_str::<PresetId>("\"hevc10bit\"").unwrap(), PresetId::Hevc10bit);
    }
}
