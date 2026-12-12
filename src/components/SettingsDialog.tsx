import { useId, useRef } from 'react';
import {
  ArrowDownToLine,
  FolderOpen,
  RefreshCw,
  RotateCcw,
  X,
} from 'lucide-react';
import { bridge } from '../lib/bridge';
import { formatBytes } from '../lib/format';
import { useModalDialog } from '../lib/useModalDialog';
import type {
  AfterFinishAction,
  AppSettings,
  CpuPriority,
  DeleteMode,
  FfmpegUpdateInfo,
  OutputMode,
  StartupBehavior,
  SystemProfile,
  TaskProgressEvent,
  UpdateInfo,
} from '../types';

export type SettingsTab = 'output' | 'performance' | 'updates';

interface SettingsDialogProps {
  open: boolean;
  tab: SettingsTab;
  onTabChange: (tab: SettingsTab) => void;
  settings: AppSettings;
  system: SystemProfile;
  running: boolean;
  updateInfo: UpdateInfo | null;
  checkingUpdate: boolean;
  ffmpegUpdateInfo: FfmpegUpdateInfo | null;
  checkingFfmpeg: boolean;
  appUpdateStatus: { text: string; kind: 'ok' | 'err' } | null;
  ffmpegUpdateStatus: { text: string; kind: 'ok' | 'err' } | null;
  taskProgress: TaskProgressEvent | null;
  onChange: (next: AppSettings) => void;
  onReset: () => void;
  onCheckUpdate: () => void;
  onInstallUpdate: () => void;
  onCheckFfmpeg: () => void;
  onUpdateFfmpeg: () => void;
  onClearThumbCache: () => void;
  onClose: () => void;
}

export function SettingsDialog({
  open,
  tab,
  onTabChange,
  settings,
  system,
  running,
  updateInfo,
  checkingUpdate,
  ffmpegUpdateInfo,
  checkingFfmpeg,
  appUpdateStatus,
  ffmpegUpdateStatus,
  taskProgress,
  onChange,
  onReset,
  onCheckUpdate,
  onInstallUpdate,
  onCheckFfmpeg,
  onUpdateFfmpeg,
  onClearThumbCache,
  onClose,
}: SettingsDialogProps) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  useModalDialog(ref, open, onClose, true);

  const patch = (partial: Partial<AppSettings>) => {
    onChange({ ...settings, ...partial });
  };

  const browseOutputDir = async () => {
    const dir = await bridge.pickFolder('Select custom output folder');
    if (dir) patch({ customOutputDir: dir, outputMode: 'custom_folder' });
  };

  return (
    <dialog
      ref={ref}
      aria-labelledby={titleId}
      {...({ closedby: 'any' } as Record<string, string>)}
    >
      <div className="dlg-head">
        <h1 id={titleId} className="dlg-title">
          Settings
        </h1>
        <button
          type="button"
          className="btn btn-icon btn-ghost"
          onClick={onClose}
          aria-label="Close"
        >
          <X size={15} />
        </button>
      </div>

      <div className="dlg-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          className="dlg-tab"
          aria-selected={tab === 'output'}
          onClick={() => onTabChange('output')}
        >
          Output & Safety
        </button>
        <button
          type="button"
          role="tab"
          className="dlg-tab"
          aria-selected={tab === 'performance'}
          onClick={() => onTabChange('performance')}
        >
          Performance
        </button>
        <button
          type="button"
          role="tab"
          className="dlg-tab"
          aria-selected={tab === 'updates'}
          onClick={() => onTabChange('updates')}
        >
          Updates & System
        </button>
      </div>

      <div className="dlg-body scroller">
        {tab === 'output' && (
          <>
            <div className="form-grid">
              <label className="field">
                <span className="field-label">Output Location</span>
                <select
                  className="select"
                  value={settings.outputMode}
                  onChange={(e) => patch({ outputMode: e.target.value as OutputMode })}
                >
                  <option value="same_folder">Same folder as original</option>
                  <option value="subfolder">Subfolder inside source folder</option>
                  <option value="custom_folder">Custom output folder</option>
                </select>
              </label>

              {settings.outputMode === 'subfolder' ? (
                <label className="field">
                  <span className="field-label">Subfolder Name</span>
                  <input
                    className="input"
                    value={settings.subfolderName}
                    onChange={(e) => patch({ subfolderName: e.target.value })}
                    placeholder="Squashed"
                  />
                </label>
              ) : (
                <label className="field">
                  <span className="field-label">
                    <span>Suffix (when keeping original)</span>
                  </span>
                  <input
                    className="input mono"
                    value={settings.filenameSuffix}
                    disabled={settings.outputMode === 'same_folder' && settings.deleteOriginalAfterVerify}
                    onChange={(e) => patch({ filenameSuffix: e.target.value })}
                    placeholder=" [AV1]"
                  />
                  {settings.outputMode === 'same_folder' && settings.deleteOriginalAfterVerify && (
                    <span className="field-hint" style={{ color: '#34d399' }}>
                      Disabled during in-place replace — output keeps exact original name.
                    </span>
                  )}
                </label>
              )}
            </div>

            {settings.outputMode === 'custom_folder' && (
              <div className="field">
                <span className="field-label">Custom Folder Path</span>
                <div className="row">
                  <input
                    className="input mono"
                    value={settings.customOutputDir}
                    onChange={(e) => patch({ customOutputDir: e.target.value })}
                    placeholder="D:\Compressed Videos"
                  />
                  <button type="button" className="btn" onClick={browseOutputDir}>
                    <FolderOpen size={13} />
                    <span>Browse</span>
                  </button>
                </div>
                <label className="check-line" style={{ marginTop: 4 }}>
                  <input
                    type="checkbox"
                    checked={settings.preserveFolderTree}
                    onChange={(e) => patch({ preserveFolderTree: e.target.checked })}
                  />
                  <span>Preserve nested subfolder structure when dropping folders</span>
                </label>
              </div>
            )}

            <div className="info-card">
              <label className="check-line">
                <input
                  type="checkbox"
                  checked={settings.deleteOriginalAfterVerify}
                  onChange={(e) => patch({ deleteOriginalAfterVerify: e.target.checked })}
                />
                <span>
                  Delete original video after 6-step playability verification
                  <span className="check-desc">
                    Verifies exit code, non-empty size, ffprobe streams, duration parity, and 3-point frame decode (start, middle, end) before touching the original.
                  </span>
                </span>
              </label>

              {settings.deleteOriginalAfterVerify && (
                <>
                  {settings.outputMode === 'same_folder' && (
                    <div className="inplace-note">
                      In-place replacement active: once verified, the compressed video takes the{' '}
                      <strong>exact original filename and folder</strong> (no{' '}
                      <code>{settings.filenameSuffix.trim() || '[AV1]'}</code> suffix).
                    </div>
                  )}
                  <label className="field" style={{ marginTop: 6, paddingLeft: 23 }}>
                    <span className="field-label">Removal Method</span>
                    <select
                      className="select"
                      value={settings.deleteMode}
                      onChange={(e) => patch({ deleteMode: e.target.value as DeleteMode })}
                    >
                      <option value="recycle_bin">Move to Windows Recycle Bin (Recommended · Undoable)</option>
                      <option value="permanent">Permanent Delete (Frees disk space immediately)</option>
                    </select>
                  </label>
                </>
              )}
            </div>

            <div className="stack-sm">
              <label className="check-line">
                <input
                  type="checkbox"
                  checked={settings.preserveTimestamps}
                  onChange={(e) => patch({ preserveTimestamps: e.target.checked })}
                />
                <span>
                  Preserve original modified date
                  <span className="check-desc">Keeps the source file&apos;s Date Modified timestamp on the compressed video so folder sorting stays intact.</span>
                </span>
              </label>
              <label className="check-line">
                <input
                  type="checkbox"
                  checked={settings.neverInflate}
                  onChange={(e) => patch({ neverInflate: e.target.checked })}
                />
                <span>
                  Never inflate file size
                  <span className="check-desc">If compressed output isn&apos;t smaller than the source, discard it and keep the original untouched.</span>
                </span>
              </label>

              <label className="check-line">
                <input
                  type="checkbox"
                  checked={settings.skipAlreadyAv1}
                  onChange={(e) => patch({ skipAlreadyAv1: e.target.checked })}
                />
                <span>
                  Auto-skip already-compressed AV1 files
                  <span className="check-desc">Prevents accidental double-compression when re-dropping a folder.</span>
                </span>
              </label>
            </div>
          </>
        )}

        {tab === 'performance' && (
          <>
            <div className="info-card">
              <div className="info-row">
                <span className="info-k">Detected CPU</span>
                <span className="info-v">
                  {system.cpuName} ({system.physicalCores}c / {system.logicalCores}t)
                </span>
              </div>
              <div className="info-row">
                <span className="info-k">Memory</span>
                <span className="info-v">{system.totalRamGb.toFixed(1)} GB RAM</span>
              </div>
              {system.gpuName && (
                <div className="info-row">
                  <span className="info-k">Detected GPU</span>
                  <span className="info-v">{system.gpuName}</span>
                </div>
              )}
              <div className="info-row">
                <span className="info-k">Smart Recommendation</span>
                <span className="info-v" style={{ color: '#34d399' }}>
                  {system.recommendedReason}
                </span>
              </div>
            </div>

            <div className="form-grid">
              <label className="field">
                <span className="field-label">Parallel Workers</span>
                <select
                  className="select"
                  value={settings.concurrencyMode}
                  onChange={(e) => patch({ concurrencyMode: e.target.value })}
                >
                  <option value="auto">
                    Auto (Recommended: {system.recommendedConcurrency} worker
                    {system.recommendedConcurrency > 1 ? 's' : ''})
                  </option>
                  <option value="1">1 worker (Single encode, max per-file speed)</option>
                  <option value="2">2 workers (Pinned SVT-AV1 threads · 16t+ CPUs)</option>
                  <option value="3">3 workers (High-core workstation)</option>
                </select>
              </label>

              <label className="field">
                <span className="field-label">CPU Priority</span>
                <select
                  className="select"
                  value={settings.cpuPriority}
                  onChange={(e) => patch({ cpuPriority: e.target.value as CpuPriority })}
                >
                  <option value="background">Background (Default · Keeps PC smooth)</option>
                  <option value="eco">Eco (Idle priority · Half threads · Quiet)</option>
                  <option value="normal">Normal (Full OS priority)</option>
                </select>
              </label>
            </div>

            <div className="form-grid">
              <label className="field">
                <span className="field-label">On App Startup</span>
                <select
                  className="select"
                  value={settings.startupBehavior ?? 'open_unfinished'}
                  onChange={(e) => patch({ startupBehavior: e.target.value as StartupBehavior })}
                >
                  <option value="open_unfinished">
                    Open last unfinished queue (does not auto-start)
                  </option>
                  <option value="drop_box">
                    Always open Drop Box (show saved queues below)
                  </option>
                </select>
              </label>

              <div className="field" style={{ justifyContent: 'flex-end' }}>
                <label className="check-line">
                  <input
                    type="checkbox"
                    checked={settings.preventSleep}
                    onChange={(e) => patch({ preventSleep: e.target.checked })}
                  />
                  <span>
                    Prevent Windows sleep while encoding
                    <span className="check-desc">Allows screen to dim normally.</span>
                  </span>
                </label>
              </div>
            </div>

            <div className="form-grid">
              <label className="field">
                <span className="field-label">When Queue Finishes</span>
                <select
                  className="select"
                  value={settings.afterFinish}
                  onChange={(e) => patch({ afterFinish: e.target.value as AfterFinishAction })}
                >
                  <option value="nothing">Do nothing</option>
                  <option value="beep">Play notification chime</option>
                  <option value="sleep">Sleep PC (30s confirmation countdown)</option>
                  <option value="shutdown">Shut down PC (30s confirmation countdown)</option>
                </select>
              </label>
            </div>
          </>
        )}

        {tab === 'updates' && (
          <>
            <div className="info-card">
              <div className="row-between">
                <div>
                  <div style={{ fontWeight: 600 }}>Squash Box v{system.appVersion}</div>
                  <div className="field-hint">
                    {updateInfo
                      ? updateInfo.hasUpdate
                        ? `New version available: v${updateInfo.latestVersion}${
                            updateInfo.updateZipSize
                              ? ` (${formatBytes(updateInfo.updateZipSize)})`
                              : ''
                          }`
                        : `Up to date (latest: v${updateInfo.latestVersion})`
                      : 'Check GitHub Releases for app updates (preserves settings.json & FFmpeg).'}
                  </div>
                </div>
                <div className="row">
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={checkingUpdate || taskProgress != null}
                    onClick={onCheckUpdate}
                  >
                    <RefreshCw size={12} />
                    <span>{checkingUpdate ? 'Checking…' : 'Check'}</span>
                  </button>
                  {updateInfo?.hasUpdate && (
                    <button
                      type="button"
                      className="btn btn-sm btn-primary"
                      disabled={running || taskProgress != null}
                      onClick={onInstallUpdate}
                    >
                      <ArrowDownToLine size={12} />
                      <span>Update Now</span>
                    </button>
                  )}
                </div>
              </div>

              {taskProgress?.kind === 'app_update' && (
                <div className="stack-sm" style={{ marginTop: 8 }}>
                  <div className="row-between mono" style={{ fontSize: 11, color: '#9ba4b5' }}>
                    <span>{taskProgress.stage}</span>
                    <span>{Math.round(taskProgress.pct)}%</span>
                  </div>
                  <div className="bar-track thin">
                    <div className="bar-fill green" style={{ width: `${taskProgress.pct}%` }} />
                  </div>
                </div>
              )}

              {appUpdateStatus && (
                <div className={`update-status-msg ${appUpdateStatus.kind}`}>
                  {appUpdateStatus.text}
                </div>
              )}
            </div>

            <div className="info-card">
              <div className="row-between">
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div style={{ fontWeight: 600 }}>FFmpeg (SVT-AV1-Essential)</div>
                  <div className="field-hint mono" style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>
                    {system.ffmpegAvailable
                      ? `${system.ffmpegVersion || 'Installed'} · ${system.hasSvtAv1Essential ? 'SVT-AV1 ready' : 'Standard build'}`
                      : 'Not found in ./bin — click Download FFmpeg to install locally.'}
                  </div>
                  <div className="field-hint" style={{ marginTop: 2 }}>
                    {ffmpegUpdateInfo ? (
                      ffmpegUpdateInfo.hasUpdate ? (
                        <span style={{ color: '#fbbf24' }}>
                          Newer build available: {ffmpegUpdateInfo.latestDate} ({formatBytes(ffmpegUpdateInfo.assetSize)}) · installs into ./bin
                        </span>
                      ) : (
                        <span style={{ color: '#34d399' }}>
                          Up to date (build {ffmpegUpdateInfo.latestDate}) · stored locally in ./bin
                        </span>
                      )
                    ) : (
                      'Stored locally inside ./bin (portable — never touches system PATH).'
                    )}
                  </div>
                </div>
                <div className="row" style={{ flexShrink: 0 }}>
                  {system.ffmpegAvailable && (
                    <button
                      type="button"
                      className="btn btn-sm"
                      disabled={checkingFfmpeg || taskProgress != null}
                      onClick={onCheckFfmpeg}
                    >
                      <RefreshCw size={12} />
                      <span>{checkingFfmpeg ? 'Checking…' : 'Check'}</span>
                    </button>
                  )}
                  {(!system.ffmpegAvailable || ffmpegUpdateInfo?.hasUpdate) && (
                    <button
                      type="button"
                      className="btn btn-sm btn-primary"
                      disabled={running || taskProgress != null}
                      onClick={onUpdateFfmpeg}
                    >
                      <ArrowDownToLine size={12} />
                      <span>{system.ffmpegAvailable ? 'Update Now' : 'Download FFmpeg'}</span>
                    </button>
                  )}
                </div>
              </div>

              {taskProgress?.kind === 'ffmpeg_update' && (
                <div className="stack-sm" style={{ marginTop: 8 }}>
                  <div className="row-between mono" style={{ fontSize: 11, color: '#9ba4b5' }}>
                    <span>{taskProgress.stage}</span>
                    <span>
                      {taskProgress.totalBytes > 0
                        ? `${formatBytes(taskProgress.downloadedBytes)} / ${formatBytes(taskProgress.totalBytes)}`
                        : `${Math.round(taskProgress.pct)}%`}
                    </span>
                  </div>
                  <div className="bar-track thin">
                    <div className="bar-fill" style={{ width: `${taskProgress.pct}%` }} />
                  </div>
                </div>
              )}

              {ffmpegUpdateStatus && (
                <div className={`update-status-msg ${ffmpegUpdateStatus.kind}`}>
                  {ffmpegUpdateStatus.text}
                </div>
              )}
            </div>

            <div className="info-card">
              <div className="info-row">
                <span className="info-k">Storage Mode</span>
                <span className="info-v">
                  {system.portableMode ? 'Portable (app folder)' : 'AppData fallback'}
                </span>
              </div>
              <div className="info-row">
                <span className="info-k">Settings Folder</span>
                <span className="info-v" title={system.dataDir}>
                  {system.dataDir}
                </span>
              </div>
              <div className="info-row">
                <span className="info-k">Portable Cache</span>
                <span className="info-v">
                  ./cache (probe index &amp; WebP thumbs)
                </span>
              </div>
              <div className="row-between" style={{ marginTop: 4 }}>
                <label className="check-line">
                  <input
                    type="checkbox"
                    checked={settings.checkUpdatesOnStartup}
                    onChange={(e) => patch({ checkUpdatesOnStartup: e.target.checked })}
                  />
                  <span>Check for Squash Box updates on startup</span>
                </label>
                <div className="row">
                  <button
                    type="button"
                    className="btn btn-xs"
                    onClick={onClearThumbCache}
                    title="Delete cached WebP thumbnails from ./cache/thumbs"
                  >
                    <span>Clear Thumbs</span>
                  </button>
                  <button
                    type="button"
                    className="btn btn-xs"
                    onClick={() => bridge.revealPath(system.dataDir)}
                  >
                    <FolderOpen size={11} />
                    <span>Open Folder</span>
                  </button>
                </div>
              </div>
            </div>
          </>
        )}
      </div>

      <div className="dlg-foot">
        <button type="button" className="btn btn-sm btn-ghost" onClick={onReset}>
          <RotateCcw size={12} />
          <span>Reset Defaults</span>
        </button>
        <button type="button" className="btn btn-primary" onClick={onClose} data-autofocus>
          Done
        </button>
      </div>
    </dialog>
  );
}
