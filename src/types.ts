export type PresetId = 'av1-essential' | 'av1-tiny' | 'hevc-10bit' | 'audio-only' | 'custom';
export type OutputMode = 'same_folder' | 'subfolder' | 'custom_folder';
export type DeleteMode = 'recycle_bin' | 'permanent';
export type CpuPriority = 'background' | 'eco' | 'normal';
export type AfterFinishAction = 'nothing' | 'beep' | 'sleep' | 'shutdown';
export type StartupBehavior = 'open_unfinished' | 'drop_box';
export type RowDensity = 'compact' | 'normal' | 'tall' | 'xl';
export type QueueSortMode =
  | 'default'
  | 'most_inefficient'
  | 'most_savings'
  | 'quick_wins'
  | 'oldest_codecs'
  | 'largest_size'
  | 'smallest_size'
  | 'highest_bitrate'
  | 'longest_duration'
  | 'shortest_duration'
  | 'name_asc';
export type ItemStatus =
  | 'queued'
  | 'probing'
  | 'encoding'
  | 'verifying'
  | 'done'
  | 'skipped'
  | 'error'
  | 'cancelled';

export interface CustomPreset {
  id: string;
  name: string;
  config: EncoderConfig;
}

export interface ListViewPrefs {
  density: RowDensity;
  showThumbnails: boolean;
  showFolderPath: boolean;
  showEfficiency: boolean;
  showActiveThumb: boolean;
}

export const DEFAULT_LIST_VIEW_PREFS: ListViewPrefs = {
  density: 'normal',
  showThumbnails: true,
  showFolderPath: false,
  showEfficiency: true,
  showActiveThumb: true,
};

export interface EncoderConfig {
  videoCodec: 'libsvtav1' | 'libx265' | 'none';
  bitDepth: number;
  crf: number;
  encoderPreset: string;
  av1FilmGrain: number;
  maxResolution: string;
  maxFps: string;
  fpsMode: 'peak' | 'cfr';
  audioCodec: 'copy' | 'aac' | 'libopus' | 'none';
  audioBitrateKbps: number;
  container: 'mp4' | 'mkv' | 'm4a';
  faststart: boolean;
  keepSubtitles: boolean;
  keepChapters: boolean;
  keepMetadata: boolean;
  denoise: 'off' | 'light' | 'medium';
  deinterlace: boolean;
}

export interface AppSettings {
  presetId: PresetId;
  activeCustomPresetId: string | null;
  customPresets: CustomPreset[];
  config: EncoderConfig;
  outputMode: OutputMode;
  subfolderName: string;
  customOutputDir: string;
  preserveFolderTree: boolean;
  filenameSuffix: string;
  deleteOriginalAfterVerify: boolean;
  deleteMode: DeleteMode;
  preserveTimestamps: boolean;
  neverInflate: boolean;
  skipAlreadyAv1: boolean;
  concurrencyMode: string;
  cpuPriority: CpuPriority;
  preventSleep: boolean;
  afterFinish: AfterFinishAction;
  checkUpdatesOnStartup: boolean;
  startupBehavior: StartupBehavior;
  listView: ListViewPrefs;
}

export interface SystemProfile {
  cpuName: string;
  physicalCores: number;
  logicalCores: number;
  totalRamGb: number;
  gpuName: string | null;
  recommendedConcurrency: number;
  recommendedReason: string;
  ffmpegAvailable: boolean;
  ffmpegPath: string | null;
  ffmpegVersion: string | null;
  hasSvtAv1Essential: boolean;
  portableMode: boolean;
  dataDir: string;
  appVersion: string;
}

export interface MediaProbe {
  durationSec: number;
  sizeBytes: number;
  bitrateKbps: number;
  hasVideo: boolean;
  hasAudio: boolean;
  videoCodec: string | null;
  width: number;
  height: number;
  fps: number;
  pixFmt: string | null;
  audioCodec: string | null;
  audioChannels: number;
  audioSampleRate: number;
  audioBitrateKbps: number;
  textSubtitleIndices: number[];
  encodedBySquash: boolean;
  fastProbe?: boolean;
}

export interface QueueItem {
  id: string;
  inputPath: string;
  fileName: string;
  relativeDir: string;
  inputSizeBytes: number;
  probe: MediaProbe | null;
  status: ItemStatus;
  outputPath: string | null;
  outputSizeBytes: number | null;
  savedBytes: number | null;
  savedPct: number | null;
  elapsedSec: number | null;
  verified: boolean;
  originalDeleted: boolean;
  forceEncode?: boolean;
  addedSeq?: number;
  finishedSeq?: number;
  mtimeMs?: number;
  note: string | null;
  error: string | null;
}

export interface ActiveWorkerState {
  workerId: number;
  itemId: string;
  fileName: string;
  stage: 'probing' | 'encoding' | 'verifying';
  progressPct: number;
  fps: number;
  speed: number;
  outTimeSec: number;
  totalDurationSec: number;
  currentOutBytes: number;
  estFinalBytes: number | null;
  inputSizeBytes: number;
  etaSec: number | null;
  elapsedSec: number;
  paused: boolean;
  sourceSummary: string;
  targetSummary: string;
}

export interface RescanReport {
  added: number;
  relinked: number;
  removed: number;
}

export interface SavedQueueSummary {
  id: string;
  name: string;
  sortMode: QueueSortMode;
  totalCount: number;
  queuedCount: number;
  doneCount: number;
  skippedCount: number;
  errorCount: number;
  totalInputBytes: number;
  totalSavedBytes: number;
  sourceFolders: string[];
  updatedAtMs: number;
}

export interface QueueSnapshot {
  activeQueueId: string | null;
  activeQueueName: string;
  activeSourceFolders: string[];
  savedQueues: SavedQueueSummary[];
  running: boolean;
  paused: boolean;
  effectiveConcurrency: number;
  workers: ActiveWorkerState[];
  items: QueueItem[];
  totalCount: number;
  queuedCount: number;
  doneCount: number;
  skippedCount: number;
  errorCount: number;
  overallPct: number;
  totalInputBytes: number;
  totalSavedBytes: number;
  batchEtaSec: number | null;
  pendingPowerAction: AfterFinishAction | null;
  sortMode: QueueSortMode;
  probingRemaining: number;
  stopAfterCurrent: boolean;
}

export interface WorkerProgressEvent {
  running: boolean;
  paused: boolean;
  stopAfterCurrent: boolean;
  workers: ActiveWorkerState[];
  overallPct: number;
  batchEtaSec: number | null;
}

export interface SortOptionMeta {
  id: QueueSortMode;
  label: string;
  shortLabel: string;
  desc: string;
  group: 'default' | 'smart' | 'attribute';
}

export const SORT_OPTIONS: SortOptionMeta[] = [
  {
    id: 'default',
    label: 'Default (Added Order)',
    shortLabel: 'Default',
    desc: 'Original drop / import order',
    group: 'default',
  },
  {
    id: 'most_inefficient',
    label: 'Most Inefficient First',
    shortLabel: 'Most Inefficient',
    desc: 'Worst bitrate bloat per pixel & legacy codecs',
    group: 'smart',
  },
  {
    id: 'most_savings',
    label: 'Biggest Space Savings',
    shortLabel: 'Biggest Savings',
    desc: 'Highest estimated gigabytes reclaimed first',
    group: 'smart',
  },
  {
    id: 'quick_wins',
    label: 'Best Quick Wins (GB / min)',
    shortLabel: 'Quick Wins',
    desc: 'Most GB freed per minute of encode time',
    group: 'smart',
  },
  {
    id: 'oldest_codecs',
    label: 'Legacy Codecs First',
    shortLabel: 'Legacy Codecs',
    desc: 'MPEG / WMV / H.264 ahead of HEVC & AV1',
    group: 'smart',
  },
  {
    id: 'largest_size',
    label: 'Largest File Size',
    shortLabel: 'Largest',
    desc: 'Heaviest files at the top',
    group: 'attribute',
  },
  {
    id: 'smallest_size',
    label: 'Smallest File Size',
    shortLabel: 'Smallest',
    desc: 'Fastest individual files first',
    group: 'attribute',
  },
  {
    id: 'highest_bitrate',
    label: 'Highest Bitrate',
    shortLabel: 'Highest Bitrate',
    desc: 'Highest Mbps videos first',
    group: 'attribute',
  },
  {
    id: 'longest_duration',
    label: 'Longest Duration',
    shortLabel: 'Longest',
    desc: 'Longest runtime videos first',
    group: 'attribute',
  },
  {
    id: 'shortest_duration',
    label: 'Shortest Duration',
    shortLabel: 'Shortest',
    desc: 'Shortest clips first',
    group: 'attribute',
  },
  {
    id: 'name_asc',
    label: 'Name (A → Z)',
    shortLabel: 'Name A–Z',
    desc: 'Natural alphanumeric filename order',
    group: 'attribute',
  },
];

export interface BootstrapPayload {
  system: SystemProfile;
  settings: AppSettings;
  queue: QueueSnapshot;
}

export interface UpdateInfo {
  currentVersion: string;
  latestVersion: string;
  hasUpdate: boolean;
  releaseUrl: string;
  releaseNotes: string;
  updateZipUrl: string | null;
  updateZipSize: number | null;
  checksumsUrl: string | null;
}

export interface FfmpegUpdateInfo {
  installed: boolean;
  installedVersion: string | null;
  installedDate: string | null;
  latestDate: string;
  latestName: string;
  assetName: string;
  assetSize: number;
  hasUpdate: boolean;
  binDir: string;
}

export interface FfmpegUpdateResult {
  system: SystemProfile;
  message: string;
  updated: boolean;
}

export interface TaskProgressEvent {
  kind: 'app_update' | 'ffmpeg_update';
  stage: string;
  pct: number;
  downloadedBytes: number;
  totalBytes: number;
}

export interface PresetMeta {
  id: Exclude<PresetId, 'custom'>;
  name: string;
  shortDesc: string;
  tag: string;
  config: EncoderConfig;
}

export const PRESETS: PresetMeta[] = [
  {
    id: 'av1-essential',
    name: 'AV1 Essential',
    shortDesc: 'SVT-AV1-Essential 10-bit · CRF 46 · P6 · Audio copy',
    tag: 'Recommended',
    config: {
      videoCodec: 'libsvtav1',
      bitDepth: 10,
      crf: 46,
      encoderPreset: '6',
      av1FilmGrain: 0,
      maxResolution: '1080',
      maxFps: '30',
      fpsMode: 'peak',
      audioCodec: 'copy',
      audioBitrateKbps: 192,
      container: 'mp4',
      faststart: true,
      keepSubtitles: true,
      keepChapters: true,
      keepMetadata: true,
      denoise: 'off',
      deinterlace: false,
    },
  },
  {
    id: 'av1-tiny',
    name: 'AV1 Tiny',
    shortDesc: 'SVT-AV1-Essential 10-bit · CRF 50 · P5 · Maximum squeeze',
    tag: 'Smallest',
    config: {
      videoCodec: 'libsvtav1',
      bitDepth: 10,
      crf: 50,
      encoderPreset: '5',
      av1FilmGrain: 0,
      maxResolution: '1080',
      maxFps: '30',
      fpsMode: 'peak',
      audioCodec: 'copy',
      audioBitrateKbps: 160,
      container: 'mp4',
      faststart: true,
      keepSubtitles: true,
      keepChapters: true,
      keepMetadata: true,
      denoise: 'off',
      deinterlace: false,
    },
  },
  {
    id: 'hevc-10bit',
    name: 'HEVC 10-bit',
    shortDesc: 'x265 10-bit · CRF 28 · Medium · Older Apple devices',
    tag: 'Compatible',
    config: {
      videoCodec: 'libx265',
      bitDepth: 10,
      crf: 28,
      encoderPreset: 'medium',
      av1FilmGrain: 0,
      maxResolution: '1080',
      maxFps: '30',
      fpsMode: 'peak',
      audioCodec: 'copy',
      audioBitrateKbps: 192,
      container: 'mp4',
      faststart: true,
      keepSubtitles: true,
      keepChapters: true,
      keepMetadata: true,
      denoise: 'off',
      deinterlace: false,
    },
  },
  {
    id: 'audio-only',
    name: 'Audio Only',
    shortDesc: 'Strips video · Instant untouched .m4a copy',
    tag: 'Instant',
    config: {
      videoCodec: 'none',
      bitDepth: 8,
      crf: 46,
      encoderPreset: '6',
      av1FilmGrain: 0,
      maxResolution: 'source',
      maxFps: 'source',
      fpsMode: 'peak',
      audioCodec: 'copy',
      audioBitrateKbps: 192,
      container: 'm4a',
      faststart: true,
      keepSubtitles: false,
      keepChapters: true,
      keepMetadata: true,
      denoise: 'off',
      deinterlace: false,
    },
  },
];
