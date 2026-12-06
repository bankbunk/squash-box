import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open as dialogOpen } from '@tauri-apps/plugin-dialog';

import {
  PRESETS,
  type AppSettings,
  type BootstrapPayload,
  type FfmpegUpdateInfo,
  type FfmpegUpdateResult,
  type QueueSnapshot,
  type SystemProfile,
  type TaskProgressEvent,
  type UpdateInfo,
} from '../types';

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

const DEFAULT_DEMO_SETTINGS: AppSettings = {
  presetId: 'av1-essential',
  config: { ...PRESETS[0].config },
  outputMode: 'same_folder',
  subfolderName: 'Squashed',
  customOutputDir: '',
  preserveFolderTree: true,
  filenameSuffix: ' [AV1]',
  deleteOriginalAfterVerify: true,
  deleteMode: 'recycle_bin',
  neverInflate: true,
  skipAlreadyAv1: true,
  concurrencyMode: 'auto',
  cpuPriority: 'background',
  preventSleep: true,
  afterFinish: 'nothing',
  checkUpdatesOnStartup: true,
};

function buildDemoBootstrap(): BootstrapPayload {
  const mode = new URLSearchParams(window.location.search).get('demo') || 'single';
  const isDual = mode === 'dual';
  const isIdle = mode === 'idle';

  const system: SystemProfile = isDual
    ? {
        cpuName: 'Intel Core i9-12900H',
        physicalCores: 14,
        logicalCores: 20,
        totalRamGb: 32.0,
        gpuName: 'NVIDIA GeForce RTX 4070 Ti',
        recommendedConcurrency: 2,
        recommendedReason: '20 threads · 32 GB RAM → 2 workers (10t each)',
        ffmpegAvailable: true,
        ffmpegPath: 'D:\\Apps\\SquashBox\\bin\\ffmpeg.exe',
        ffmpegVersion: 'N-129528-SVT-AV1-Essential-v4.3.1',
        hasSvtAv1Essential: true,
        portableMode: true,
        dataDir: 'D:\\Apps\\SquashBox',
        appVersion: '1.0.0',
      }
    : {
        cpuName: 'Intel Core i5-10400F',
        physicalCores: 6,
        logicalCores: 12,
        totalRamGb: 16.0,
        gpuName: 'NVIDIA GeForce GTX 1650',
        recommendedConcurrency: 1,
        recommendedReason: '12 threads · 16 GB RAM → 1 worker optimal for SVT-AV1',
        ffmpegAvailable: true,
        ffmpegPath: 'D:\\Apps\\SquashBox\\bin\\ffmpeg.exe',
        ffmpegVersion: 'N-129528-SVT-AV1-Essential-v4.3.1',
        hasSvtAv1Essential: true,
        portableMode: true,
        dataDir: 'D:\\Apps\\SquashBox',
        appVersion: '1.0.0',
      };

  if (isIdle) {
    return {
      system,
      settings: { ...DEFAULT_DEMO_SETTINGS },
      queue: {
        running: false,
        paused: false,
        effectiveConcurrency: system.recommendedConcurrency,
        workers: [],
        items: [],
        totalCount: 0,
        queuedCount: 0,
        doneCount: 0,
        skippedCount: 0,
        errorCount: 0,
        overallPct: 0,
        totalInputBytes: 0,
        totalSavedBytes: 0,
        batchEtaSec: null,
        pendingPowerAction: null,
      },
    };
  }

  const workers = isDual
    ? [
        {
          workerId: 0,
          itemId: 'q_act_1',
          fileName: 'tokyo_night_walk_4k_60fps_master.mp4',
          stage: 'encoding' as const,
          progressPct: 68.4,
          fps: 41.8,
          speed: 1.39,
          outTimeSec: 1510,
          totalDurationSec: 2208,
          currentOutBytes: 289_000_000,
          estFinalBytes: 422_500_000,
          inputSizeBytes: 4_316_000_000,
          etaSec: 502,
          elapsedSec: 1086,
          paused: false,
          sourceSummary: 'H264 2160p 60fps',
          targetSummary: 'AV1 10-bit · CRF 46 · P6',
        },
        {
          workerId: 1,
          itemId: 'q_act_2',
          fileName: 'kyoto_rain_ambience_studio_capture.mkv',
          stage: 'encoding' as const,
          progressPct: 34.2,
          fps: 48.2,
          speed: 1.61,
          outTimeSec: 698,
          totalDurationSec: 2040,
          currentOutBytes: 112_000_000,
          estFinalBytes: 327_400_000,
          inputSizeBytes: 3_180_000_000,
          etaSec: 833,
          elapsedSec: 433,
          paused: false,
          sourceSummary: 'HEVC 1080p 30fps',
          targetSummary: 'AV1 10-bit · CRF 46 · P6',
        },
      ]
    : [
        {
          workerId: 0,
          itemId: 'q_act_1',
          fileName: 'tokyo_night_walk_4k_60fps_master.mp4',
          stage: 'encoding' as const,
          progressPct: 64.8,
          fps: 36.4,
          speed: 1.21,
          outTimeSec: 1431,
          totalDurationSec: 2208,
          currentOutBytes: 271_400_000,
          estFinalBytes: 418_800_000,
          inputSizeBytes: 4_316_000_000,
          etaSec: 642,
          elapsedSec: 1182,
          paused: false,
          sourceSummary: 'H264 2160p 60fps',
          targetSummary: 'AV1 10-bit · CRF 46 · P6',
        },
      ];

  const items: QueueSnapshot['items'] = [
    {
      id: 'q_done_1',
      inputPath: 'D:\\Videos\\alps_drone_cinematic_raw.mp4',
      fileName: 'alps_drone_cinematic_raw.mp4',
      relativeDir: '',
      inputSizeBytes: 3_840_000_000,
      probe: {
        durationSec: 1940,
        sizeBytes: 3_840_000_000,
        bitrateKbps: 15835,
        hasVideo: true,
        hasAudio: true,
        videoCodec: 'h264',
        width: 1920,
        height: 1080,
        fps: 60,
        pixFmt: 'yuv420p',
        audioCodec: 'aac',
        audioChannels: 2,
        audioSampleRate: 48000,
        audioBitrateKbps: 192,
        textSubtitleIndices: [],
        encodedBySquash: false,
      },
      status: 'done',
      outputPath: 'D:\\Videos\\alps_drone_cinematic_raw.mp4',
      outputSizeBytes: 382_000_000,
      savedBytes: 3_458_000_000,
      savedPct: 90.1,
      elapsedSec: 1412,
      verified: true,
      originalDeleted: true,
      note: null,
      error: null,
    },
    {
      id: 'q_done_2',
      inputPath: 'D:\\Videos\\studio_session_take04_uncompressed.mkv',
      fileName: 'studio_session_take04_uncompressed.mkv',
      relativeDir: '',
      inputSizeBytes: 2_610_000_000,
      probe: {
        durationSec: 1620,
        sizeBytes: 2_610_000_000,
        bitrateKbps: 12888,
        hasVideo: true,
        hasAudio: true,
        videoCodec: 'h264',
        width: 1920,
        height: 1080,
        fps: 30,
        pixFmt: 'yuv420p',
        audioCodec: 'aac',
        audioChannels: 2,
        audioSampleRate: 48000,
        audioBitrateKbps: 256,
        textSubtitleIndices: [],
        encodedBySquash: false,
      },
      status: 'done',
      outputPath: 'D:\\Videos\\studio_session_take04_uncompressed.mp4',
      outputSizeBytes: 294_000_000,
      savedBytes: 2_316_000_000,
      savedPct: 88.7,
      elapsedSec: 1094,
      verified: true,
      originalDeleted: true,
      note: null,
      error: null,
    },
    {
      id: 'q_act_1',
      inputPath: 'D:\\Videos\\tokyo_night_walk_4k_60fps_master.mp4',
      fileName: 'tokyo_night_walk_4k_60fps_master.mp4',
      relativeDir: '',
      inputSizeBytes: 4_316_000_000,
      probe: {
        durationSec: 2208,
        sizeBytes: 4_316_000_000,
        bitrateKbps: 15637,
        hasVideo: true,
        hasAudio: true,
        videoCodec: 'h264',
        width: 3840,
        height: 2160,
        fps: 60,
        pixFmt: 'yuv420p',
        audioCodec: 'aac',
        audioChannels: 2,
        audioSampleRate: 48000,
        audioBitrateKbps: 192,
        textSubtitleIndices: [],
        encodedBySquash: false,
      },
      status: 'encoding',
      outputPath: null,
      outputSizeBytes: null,
      savedBytes: null,
      savedPct: null,
      elapsedSec: null,
      verified: false,
      originalDeleted: false,
      note: null,
      error: null,
    },
    {
      id: 'q_act_2',
      inputPath: 'D:\\Videos\\kyoto_rain_ambience_studio_capture.mkv',
      fileName: 'kyoto_rain_ambience_studio_capture.mkv',
      relativeDir: '',
      inputSizeBytes: 3_180_000_000,
      probe: {
        durationSec: 2040,
        sizeBytes: 3_180_000_000,
        bitrateKbps: 12470,
        hasVideo: true,
        hasAudio: true,
        videoCodec: 'hevc',
        width: 1920,
        height: 1080,
        fps: 30,
        pixFmt: 'yuv420p10le',
        audioCodec: 'aac',
        audioChannels: 2,
        audioSampleRate: 48000,
        audioBitrateKbps: 192,
        textSubtitleIndices: [],
        encodedBySquash: false,
      },
      status: isDual ? 'encoding' : 'queued',
      outputPath: null,
      outputSizeBytes: null,
      savedBytes: null,
      savedPct: null,
      elapsedSec: null,
      verified: false,
      originalDeleted: false,
      note: null,
      error: null,
    },
    {
      id: 'q_wait_1',
      inputPath: 'D:\\Videos\\archive_recording_2026_12_04_part2.mp4',
      fileName: 'archive_recording_2026_12_04_part2.mp4',
      relativeDir: '',
      inputSizeBytes: 1_920_000_000,
      probe: {
        durationSec: 1510,
        sizeBytes: 1_920_000_000,
        bitrateKbps: 10172,
        hasVideo: true,
        hasAudio: true,
        videoCodec: 'h264',
        width: 1920,
        height: 1080,
        fps: 30,
        pixFmt: 'yuv420p',
        audioCodec: 'aac',
        audioChannels: 2,
        audioSampleRate: 48000,
        audioBitrateKbps: 192,
        textSubtitleIndices: [],
        encodedBySquash: false,
      },
      status: 'queued',
      outputPath: null,
      outputSizeBytes: null,
      savedBytes: null,
      savedPct: null,
      elapsedSec: null,
      verified: false,
      originalDeleted: false,
      note: null,
      error: null,
    },
    {
      id: 'q_skip_1',
      inputPath: 'D:\\Videos\\already_squashed_demo_clip.mp4',
      fileName: 'already_squashed_demo_clip.mp4',
      relativeDir: '',
      inputSizeBytes: 248_000_000,
      probe: {
        durationSec: 1800,
        sizeBytes: 248_000_000,
        bitrateKbps: 1102,
        hasVideo: true,
        hasAudio: true,
        videoCodec: 'av1',
        width: 1920,
        height: 1080,
        fps: 30,
        pixFmt: 'yuv420p10le',
        audioCodec: 'aac',
        audioChannels: 2,
        audioSampleRate: 48000,
        audioBitrateKbps: 192,
        textSubtitleIndices: [],
        encodedBySquash: true,
      },
      status: 'skipped',
      outputPath: null,
      outputSizeBytes: null,
      savedBytes: null,
      savedPct: null,
      elapsedSec: null,
      verified: false,
      originalDeleted: false,
      note: 'Already compressed by Squash Box (AV1)',
      error: null,
    },
  ];

  return {
    system,
    settings: { ...DEFAULT_DEMO_SETTINGS },
    queue: {
      running: true,
      paused: false,
      effectiveConcurrency: system.recommendedConcurrency,
      workers,
      items,
      totalCount: items.length,
      queuedCount: items.filter((i) => i.status === 'queued').length,
      doneCount: 2,
      skippedCount: 1,
      errorCount: 0,
      overallPct: isDual ? 66.8 : 59.4,
      totalInputBytes: items.reduce((acc, i) => acc + i.inputSizeBytes, 0),
      totalSavedBytes: 5_774_000_000,
      batchEtaSec: isDual ? 1120 : 1890,
      pendingPowerAction: null,
    },
  };
}

let demoState: BootstrapPayload | null = null;
function getDemo(): BootstrapPayload {
  if (!demoState) demoState = buildDemoBootstrap();
  return demoState;
}

export const bridge = {
  async getBootstrap(): Promise<BootstrapPayload> {
    if (!isTauriRuntime()) return structuredClone(getDemo());
    return invoke<BootstrapPayload>('get_bootstrap');
  },

  async addPaths(paths: string[]): Promise<number> {
    if (!isTauriRuntime()) return getDemo().queue.totalCount;
    return invoke<number>('add_paths', { paths });
  },

  async removeItem(id: string): Promise<void> {
    if (!isTauriRuntime()) {
      const d = getDemo();
      d.queue.items = d.queue.items.filter((i) => i.id !== id);
      d.queue.totalCount = d.queue.items.length;
      return;
    }
    return invoke('remove_item', { id });
  },

  async requeueItem(id: string): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('requeue_item', { id });
  },

  async clearFinished(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('clear_finished');
  },

  async clearAll(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('clear_all');
  },

  async startQueue(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('start_queue');
  },

  async pauseAll(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('pause_all');
  },

  async resumeAll(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('resume_all');
  },

  async toggleWorkerPause(workerId: number): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('toggle_worker_pause', { workerId });
  },

  async skipWorker(workerId: number): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('skip_worker', { workerId });
  },

  async stopQueue(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('stop_queue');
  },

  async updateSettings(settings: AppSettings): Promise<AppSettings> {
    if (!isTauriRuntime()) {
      getDemo().settings = structuredClone(settings);
      return settings;
    }
    return invoke<AppSettings>('update_settings', { settings });
  },

  async resetSettings(): Promise<AppSettings> {
    if (!isTauriRuntime()) {
      getDemo().settings = structuredClone(DEFAULT_DEMO_SETTINGS);
      return DEFAULT_DEMO_SETTINGS;
    }
    return invoke<AppSettings>('reset_settings');
  },

  async revealPath(path: string): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('reveal_path', { path });
  },

  async checkAppUpdate(): Promise<UpdateInfo> {
    if (!isTauriRuntime()) {
      return {
        currentVersion: '1.0.0',
        latestVersion: '1.0.0',
        hasUpdate: false,
        releaseUrl: 'https://github.com/bankbunk/squash-box/releases',
        releaseNotes: 'You are running the latest version.',
        updateZipUrl: null,
        updateZipSize: null,
        checksumsUrl: null,
      };
    }
    return invoke<UpdateInfo>('check_app_update');
  },

  async installAppUpdate(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('install_app_update');
  },

  async checkFfmpegUpdate(): Promise<FfmpegUpdateInfo> {
    if (!isTauriRuntime()) {
      return {
        installed: true,
        installedVersion: 'N-129567-g09c9d50cb6-20261205',
        installedDate: '2026-12-05',
        latestDate: '2026-12-05',
        latestName: 'Latest Auto-Build (2026-12-05)',
        assetName: 'ffmpeg-master-latest-win64-gpl-shared.zip',
        assetSize: 92_740_793,
        hasUpdate: false,
        binDir: 'D:\\Apps\\SquashBox\\bin',
      };
    }
    return invoke<FfmpegUpdateInfo>('check_ffmpeg_update');
  },

  async updateFfmpeg(force = false): Promise<FfmpegUpdateResult> {
    if (!isTauriRuntime()) {
      return {
        system: getDemo().system,
        message: 'FFmpeg is already up to date.',
        updated: false,
      };
    }
    return invoke<FfmpegUpdateResult>('update_ffmpeg', { force });
  },

  async cancelPowerAction(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('cancel_power_action');
  },

  async confirmPowerAction(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke('confirm_power_action');
  },

  async pickVideoFiles(): Promise<string[]> {
    if (!isTauriRuntime()) return [];
    const selected = await dialogOpen({
      multiple: true,
      directory: false,
      title: 'Select video files to compress',
      filters: [
        {
          name: 'Video files',
          extensions: [
            'mp4', 'mkv', 'mov', 'avi', 'wmv', 'flv', 'webm', 'm4v', 'ts', 'm2ts', 'mpg', 'mpeg',
          ],
        },
      ],
    });
    if (!selected) return [];
    return Array.isArray(selected) ? selected : [selected];
  },

  async pickFolder(title = 'Select folder'): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    const selected = await dialogOpen({
      multiple: false,
      directory: true,
      title,
    });
    return typeof selected === 'string' ? selected : null;
  },

  async onQueueState(cb: (snap: QueueSnapshot) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) return () => {};
    return listen<QueueSnapshot>('queue-state', (e) => cb(e.payload));
  },

  async onTaskProgress(cb: (ev: TaskProgressEvent) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) return () => {};
    return listen<TaskProgressEvent>('task-progress', (e) => cb(e.payload));
  },

  async onDragDrop(handlers: {
    onEnter: () => void;
    onLeave: () => void;
    onDrop: (paths: string[]) => void;
  }): Promise<UnlistenFn> {
    if (!isTauriRuntime()) return () => {};
    return getCurrentWebview().onDragDropEvent((ev) => {
      const p = ev.payload;
      if (p.type === 'enter' || p.type === 'over') {
        handlers.onEnter();
      } else if (p.type === 'leave') {
        handlers.onLeave();
      } else if (p.type === 'drop') {
        handlers.onLeave();
        if (p.paths && p.paths.length > 0) {
          handlers.onDrop(p.paths);
        }
      }
    });
  },

  windowControls: {
    minimize: () => (isTauriRuntime() ? getCurrentWindow().minimize() : Promise.resolve()),
    toggleMaximize: () => (isTauriRuntime() ? getCurrentWindow().toggleMaximize() : Promise.resolve()),
    close: () => (isTauriRuntime() ? getCurrentWindow().close() : Promise.resolve()),
  },
};
