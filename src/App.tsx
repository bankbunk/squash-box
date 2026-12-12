import { useCallback, useEffect, useId, useRef, useState } from 'react';
import {
  AlertTriangle,
  FolderOutput,
  Replace,
  ShieldCheck,
  SlidersHorizontal,
  Upload,
} from 'lucide-react';
import { ActiveStage } from './components/ActiveStage';
import { CustomizeDialog } from './components/CustomizeDialog';
import { PresetDropdown } from './components/PresetDropdown';
import { QueueList } from './components/QueueList';
import { SettingsDialog, type SettingsTab } from './components/SettingsDialog';
import { TitleBar } from './components/TitleBar';
import { bridge } from './lib/bridge';
import { configsEqual } from './lib/format';
import { clearMemoryThumbCache, getThumbCacheEpoch } from './lib/thumbCache';
import { useModalDialog } from './lib/useModalDialog';
import {
  DEFAULT_LIST_VIEW_PREFS,
  PRESETS,
  type AppSettings,
  type CustomPreset,
  type FfmpegUpdateInfo,
  type ListViewPrefs,
  type PresetId,
  type QueueSnapshot,
  type QueueSortMode,
  type SystemProfile,
  type TaskProgressEvent,
  type UpdateInfo,
} from './types';

interface Toast {
  id: number;
  text: string;
  kind: 'ok' | 'err';
}

function PowerCountdownDialog({
  action,
  onCancel,
  onProceed,
}: {
  action: 'sleep' | 'shutdown' | null;
  onCancel: () => void;
  onProceed: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const [secondsLeft, setSecondsLeft] = useState(30);

  useModalDialog(ref, action != null, onCancel, false);

  useEffect(() => {
    if (!action) {
      setSecondsLeft(30);
      return;
    }
    setSecondsLeft(30);
    const id = window.setInterval(() => {
      setSecondsLeft((prev) => {
        if (prev <= 1) {
          window.clearInterval(id);
          onProceed();
          return 0;
        }
        return prev - 1;
      });
    }, 1000);
    return () => window.clearInterval(id);
  }, [action, onProceed]);

  const verb = action === 'shutdown' ? 'Shutting down PC' : 'Putting PC to sleep';

  return (
    <dialog
      ref={ref}
      className="power-dialog"
      style={{ width: 'min(480px, calc(100vw - 32px))' }}
      aria-labelledby={titleId}
      {...({ closedby: 'closerequest' } as Record<string, string>)}
    >
      <div className="dlg-head">
        <h1 id={titleId} className="dlg-title">
          Queue Complete
        </h1>
      </div>
      <div className="dlg-body">
        <p style={{ margin: 0, color: '#eef1f6' }}>
          All videos finished encoding. <strong>{verb}</strong> in{' '}
          <span className="mono" style={{ color: '#fbbf24' }}>
            {secondsLeft}s
          </span>
          .
        </p>
      </div>
      <div className="dlg-foot">
        <button type="button" className="btn btn-warn" onClick={onProceed}>
          {action === 'shutdown' ? 'Shut Down Now' : 'Sleep Now'}
        </button>
        <button type="button" className="btn btn-primary" onClick={onCancel} data-autofocus>
          Cancel
        </button>
      </div>
    </dialog>
  );
}

function CloseConfirmDialog({
  open,
  queue,
  onKeepEncoding,
  onStopAfterCurrent,
  onQuitAbort,
}: {
  open: boolean;
  queue: QueueSnapshot;
  onKeepEncoding: () => void;
  onStopAfterCurrent: () => void;
  onQuitAbort: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  useModalDialog(ref, open, onKeepEncoding, true);

  const primaryWorker = queue.workers[0];
  const canStopAfter = queue.queuedCount > 0 && !queue.stopAfterCurrent;

  return (
    <dialog
      ref={ref}
      className="power-dialog"
      style={{ width: 'min(480px, calc(100vw - 32px))' }}
      aria-labelledby={titleId}
      {...({ closedby: 'any' } as Record<string, string>)}
    >
      <div className="dlg-head">
        <h1 id={titleId} className="dlg-title">
          Encoding in Progress
        </h1>
      </div>
      <div className="dlg-body">
        <p style={{ margin: 0, color: '#eef1f6', lineHeight: 1.5 }}>
          {primaryWorker ? (
            <>
              <strong>{primaryWorker.fileName}</strong> is currently at{' '}
              <span className="mono" style={{ color: '#38bdf8' }}>
                {primaryWorker.progressPct.toFixed(1)}%
              </span>
              {queue.workers.length > 1 ? ` (+${queue.workers.length - 1} other active worker)` : ''}.
            </>
          ) : (
            'Compression is currently active.'
          )}{' '}
          Closing now will abort active encodes and discard unfinished temporary files.
        </p>
      </div>
      <div className="dlg-foot">
        <button type="button" className="btn btn-sm btn-danger" onClick={onQuitAbort}>
          Quit &amp; Abort
        </button>
        <div className="row">
          {canStopAfter && (
            <button type="button" className="btn btn-sm btn-warn" onClick={onStopAfterCurrent}>
              Stop After Current
            </button>
          )}
          <button
            type="button"
            className="btn btn-sm btn-primary"
            onClick={onKeepEncoding}
            data-autofocus
          >
            Keep Encoding
          </button>
        </div>
      </div>
    </dialog>
  );
}

export function App() {
  const [system, setSystem] = useState<SystemProfile | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [queue, setQueue] = useState<QueueSnapshot | null>(null);
  const [dragging, setDragging] = useState(false);
  const [customizeOpen, setCustomizeOpen] = useState(false);
  const [customizeStartSave, setCustomizeStartSave] = useState(false);
  const [closeConfirmOpen, setCloseConfirmOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>('output');
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [appUpdateStatus, setAppUpdateStatus] = useState<{ text: string; kind: 'ok' | 'err' } | null>(null);
  const [ffmpegUpdateInfo, setFfmpegUpdateInfo] = useState<FfmpegUpdateInfo | null>(null);
  const [checkingFfmpeg, setCheckingFfmpeg] = useState(false);
  const [ffmpegUpdateStatus, setFfmpegUpdateStatus] = useState<{ text: string; kind: 'ok' | 'err' } | null>(null);
  const [taskProgress, setTaskProgress] = useState<TaskProgressEvent | null>(null);
  const [thumbEpoch, setThumbEpoch] = useState(() => getThumbCacheEpoch());
  const [toasts, setToasts] = useState<Toast[]>([]);
  const toastWrapRef = useRef<HTMLDivElement>(null);
  const toastId = useRef(1);

  useEffect(() => {
    const el = toastWrapRef.current;
    if (!el || typeof el.showPopover !== 'function') return;
    try {
      if (toasts.length > 0) {
        if (el.matches(':popover-open')) el.hidePopover();
        el.showPopover();
      } else if (el.matches(':popover-open')) {
        el.hidePopover();
      }
    } catch {
      // Fallback for runtimes without popover="manual"
    }
  }, [toasts]);

  const pushToast = useCallback((text: string, kind: 'ok' | 'err' = 'ok') => {
    const id = toastId.current++;
    setToasts((prev) => [...prev.slice(-2), { id, text, kind }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 3600);
  }, []);

  useEffect(() => {
    let mounted = true;
    const unlisteners: Array<() => void> = [];

    bridge.getBootstrap().then((data) => {
      if (!mounted) return;
      setSystem(data.system);
      setSettings({
        ...data.settings,
        customPresets: data.settings.customPresets ?? [],
        activeCustomPresetId: data.settings.activeCustomPresetId ?? null,
        preserveTimestamps: data.settings.preserveTimestamps ?? false,
        startupBehavior: data.settings.startupBehavior ?? 'open_unfinished',
        listView: { ...DEFAULT_LIST_VIEW_PREFS, ...(data.settings.listView ?? {}) },
      });
      setQueue(data.queue);

      // Optional demo auto-open for documentation screenshots
      const demoModal = new URLSearchParams(window.location.search).get('modal');
      if (demoModal === 'settings') {
        setSettingsTab('performance');
        setSettingsOpen(true);
      } else if (demoModal === 'customize') {
        setCustomizeOpen(true);
      }

      if (data.settings.checkUpdatesOnStartup) {
        bridge
          .checkAppUpdate()
          .then((u) => {
            if (mounted && u.hasUpdate) setUpdateInfo(u);
          })
          .catch(() => {});
      }
    });

    const mergeMonotonicWorkers = (
      prev: QueueSnapshot | null,
      nextWorkers: QueueSnapshot['workers'],
    ) => {
      if (!prev || prev.workers.length === 0) return nextWorkers;
      return nextWorkers.map((nw) => {
        const pw = prev.workers.find((w) => w.workerId === nw.workerId && w.itemId === nw.itemId);
        if (!pw) return nw;
        return {
          ...nw,
          progressPct: Math.max(pw.progressPct, nw.progressPct),
          outTimeSec: Math.max(pw.outTimeSec, nw.outTimeSec),
          elapsedSec: Math.max(pw.elapsedSec, nw.elapsedSec),
        };
      });
    };

    bridge
      .onQueueState((snap) => {
        if (!mounted) return;
        setQueue((prev) => ({
          ...snap,
          workers: mergeMonotonicWorkers(prev, snap.workers),
        }));
      })
      .then((u) => unlisteners.push(u));

    bridge
      .onWorkerProgress((ev) => {
        if (!mounted) return;
        setQueue((prev) =>
          prev
            ? {
                ...prev,
                running: ev.running,
                paused: ev.paused,
                stopAfterCurrent: ev.stopAfterCurrent,
                workers: mergeMonotonicWorkers(prev, ev.workers),
                overallPct: ev.overallPct,
                batchEtaSec: ev.batchEtaSec,
              }
            : prev,
        );
      })
      .then((u) => unlisteners.push(u));

    bridge
      .onTaskProgress((ev) => {
        if (!mounted) return;
        setTaskProgress(ev.pct >= 100 ? null : ev);
      })
      .then((u) => unlisteners.push(u));

    bridge
      .onCloseRequested(() => {
        if (mounted) setCloseConfirmOpen(true);
      })
      .then((u) => unlisteners.push(u));

    bridge
      .onDragDrop({
        onEnter: () => setDragging(true),
        onLeave: () => setDragging(false),
        onDrop: (paths) => {
          bridge
            .addPaths(paths)
            .catch((e) => pushToast(String(e), 'err'));
        },
      })
      .then((u) => unlisteners.push(u));

    return () => {
      mounted = false;
      for (const u of unlisteners) u();
    };
  }, [pushToast]);

  const saveSettings = useCallback(
    (next: AppSettings) => {
      setSettings(next);
      bridge.updateSettings(next).catch((e) => pushToast(String(e), 'err'));
    },
    [pushToast],
  );

  const selectBuiltinPreset = (id: Exclude<PresetId, 'custom'>) => {
    if (!settings) return;
    const meta = PRESETS.find((p) => p.id === id);
    if (!meta) return;
    saveSettings({
      ...settings,
      presetId: id,
      activeCustomPresetId: null,
      config: { ...meta.config },
    });
  };

  const selectCustomPreset = (preset: CustomPreset) => {
    if (!settings) return;
    saveSettings({
      ...settings,
      presetId: 'custom',
      activeCustomPresetId: preset.id,
      config: { ...preset.config },
    });
  };

  const editCustomPreset = (preset: CustomPreset) => {
    selectCustomPreset(preset);
    setCustomizeStartSave(false);
    setCustomizeOpen(true);
  };

  const deleteCustomPreset = (preset: CustomPreset) => {
    if (!settings) return;
    const nextList = settings.customPresets.filter((p) => p.id !== preset.id);
    const wasActive = settings.activeCustomPresetId === preset.id;
    saveSettings({
      ...settings,
      activeCustomPresetId: wasActive ? null : settings.activeCustomPresetId,
      customPresets: nextList,
    });
    pushToast(`Deleted preset "${preset.name}"`);
  };

  const updateListView = useCallback(
    (patch: Partial<ListViewPrefs>) => {
      if (!settings) return;
      saveSettings({
        ...settings,
        listView: { ...settings.listView, ...patch },
      });
    },
    [settings, saveSettings],
  );

  const handleSortQueue = (mode: QueueSortMode) => {
    bridge.sortQueue(mode).catch((e) => pushToast(String(e), 'err'));
  };

  const handleRemoveAlreadyAv1 = async () => {
    try {
      const removed = await bridge.removeAlreadyAv1();
      pushToast(
        removed > 0
          ? `Removed ${removed.toLocaleString()} already-AV1 item${removed === 1 ? '' : 's'} from queue`
          : 'No already-AV1 queued items found',
      );
    } catch (e) {
      pushToast(String(e), 'err');
    }
  };

  const handleClearThumbCache = async () => {
    try {
      const removed = await bridge.clearThumbnailCache();
      setThumbEpoch(clearMemoryThumbCache());
      pushToast(
        removed > 0
          ? `Cleared ${removed.toLocaleString()} cached thumbnail${removed === 1 ? '' : 's'}`
          : 'Thumbnail cache is already empty',
      );
    } catch (e) {
      pushToast(String(e), 'err');
    }
  };

  const handleAddFiles = async () => {
    const paths = await bridge.pickVideoFiles();
    if (paths.length > 0) {
      await bridge.addPaths(paths).catch((e) => pushToast(String(e), 'err'));
    }
  };

  const handleAddFolder = async () => {
    const dir = await bridge.pickFolder('Select folder containing videos');
    if (dir) {
      await bridge.addPaths([dir]).catch((e) => pushToast(String(e), 'err'));
    }
  };

  const handleNewQueue = () => {
    bridge.newQueue().catch((e) => pushToast(String(e), 'err'));
  };

  const handleSwitchQueue = (id: string) => {
    bridge.switchQueue(id).catch((e) => pushToast(String(e), 'err'));
  };

  const handleRenameQueue = (id: string, name: string) => {
    bridge.renameQueue(id, name).catch((e) => pushToast(String(e), 'err'));
  };

  const handleDeleteQueue = (id: string) => {
    bridge.deleteQueue(id).catch((e) => pushToast(String(e), 'err'));
  };

  const handleClearCompletedQueues = async () => {
    try {
      const removed = await bridge.clearCompletedQueues();
      if (removed > 0) {
        pushToast(`Cleared ${removed} completed queue${removed === 1 ? '' : 's'}.`);
      }
    } catch (e) {
      pushToast(String(e), 'err');
    }
  };

  const handleRescanFolders = async () => {
    try {
      const rep = await bridge.rescanQueueFolders();
      const parts: string[] = [];
      if (rep.added > 0) parts.push(`${rep.added} added`);
      if (rep.relinked > 0) parts.push(`${rep.relinked} renamed/relinked`);
      if (rep.removed > 0) parts.push(`${rep.removed} missing removed`);
      pushToast(
        parts.length > 0
          ? `Folder synced: ${parts.join(' · ')}.`
          : 'Folder is up to date — no changes found.',
      );
    } catch (e) {
      pushToast(String(e), 'err');
    }
  };

  const handleStart = () => {
    bridge.startQueue().catch((e) => pushToast(String(e), 'err'));
  };

  const handleCheckUpdate = async () => {
    setCheckingUpdate(true);
    setAppUpdateStatus(null);
    try {
      const info = await bridge.checkAppUpdate();
      setUpdateInfo(info);
      const msg = info.hasUpdate
        ? `Update v${info.latestVersion} is ready to install`
        : `Squash Box v${info.currentVersion} is up to date`;
      setAppUpdateStatus({ text: msg, kind: 'ok' });
      pushToast(msg);
    } catch (e) {
      const msg = String(e);
      setAppUpdateStatus({ text: msg, kind: 'err' });
      pushToast(msg, 'err');
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleInstallUpdate = async () => {
    setAppUpdateStatus(null);
    try {
      await bridge.installAppUpdate();
    } catch (e) {
      setTaskProgress(null);
      const msg = String(e);
      setAppUpdateStatus({ text: msg, kind: 'err' });
      pushToast(msg, 'err');
    }
  };

  const handleCheckFfmpeg = async () => {
    setCheckingFfmpeg(true);
    setFfmpegUpdateStatus(null);
    try {
      const info = await bridge.checkFfmpegUpdate();
      setFfmpegUpdateInfo(info);
      const msg = info.hasUpdate
        ? `New FFmpeg build available (${info.latestDate})`
        : `FFmpeg is already up to date (build ${info.latestDate})`;
      setFfmpegUpdateStatus({ text: msg, kind: 'ok' });
      pushToast(msg);
    } catch (e) {
      const msg = String(e);
      setFfmpegUpdateStatus({ text: msg, kind: 'err' });
      pushToast(msg, 'err');
    } finally {
      setCheckingFfmpeg(false);
    }
  };

  const handleUpdateFfmpeg = async () => {
    setFfmpegUpdateStatus(null);
    try {
      const res = await bridge.updateFfmpeg(false);
      setSystem(res.system);
      setTaskProgress(null);
      setFfmpegUpdateInfo((prev) =>
        prev
          ? {
              ...prev,
              hasUpdate: false,
              installed: true,
              installedVersion: res.system.ffmpegVersion,
              installedDate: prev.latestDate,
            }
          : prev,
      );
      setFfmpegUpdateStatus({ text: res.message, kind: 'ok' });
      pushToast(res.message);
    } catch (e) {
      setTaskProgress(null);
      const msg = String(e);
      setFfmpegUpdateStatus({ text: msg, kind: 'err' });
      pushToast(msg, 'err');
    }
  };

  const handlePlayFile = useCallback(
    (path: string) => {
      bridge.openFile(path).catch((e) => pushToast(String(e), 'err'));
    },
    [pushToast],
  );

  const handleResetSettings = async () => {
    try {
      const reset = await bridge.resetSettings();
      setSettings(reset);
      pushToast('Settings reset to defaults');
    } catch (e) {
      pushToast(String(e), 'err');
    }
  };

  if (!system || !settings || !queue) {
    return <div className="app-frame" />;
  }

  const isReplaceInPlace =
    settings.outputMode === 'same_folder' && settings.deleteOriginalAfterVerify;

  const outputLabel = isReplaceInPlace
    ? 'Replace in place'
    : settings.outputMode === 'same_folder'
      ? 'Same folder'
      : settings.outputMode === 'subfolder'
        ? `./${settings.subfolderName || 'Squashed'}`
        : settings.customOutputDir
          ? settings.customOutputDir.split(/[/\\]/).filter(Boolean).pop() || 'Custom'
          : 'Custom folder';

  const activeSavedPreset =
    settings.presetId === 'custom' && settings.activeCustomPresetId
      ? settings.customPresets.find((p) => p.id === settings.activeCustomPresetId) ?? null
      : null;
  const hasUnsavedCustomEdits =
    settings.presetId === 'custom' &&
    (!activeSavedPreset || !configsEqual(settings.config, activeSavedPreset.config));

  const powerAction =
    queue.pendingPowerAction === 'sleep' || queue.pendingPowerAction === 'shutdown'
      ? queue.pendingPowerAction
      : null;

  return (
    <div className="app-frame">
      <TitleBar
        system={system}
        effectiveConcurrency={queue.effectiveConcurrency}
        updateInfo={updateInfo}
        onOpenSettings={(tab) => {
          if (tab) setSettingsTab(tab);
          setSettingsOpen(true);
        }}
      />

      <main className="workspace">
        {!system.ffmpegAvailable && (
          <div className="alert-bar err">
            <span className="row">
              <AlertTriangle size={14} />
              <span>
                FFmpeg (SVT-AV1-Essential) was not found in <code>./bin</code>. Download it with one click to start compressing.
              </span>
            </span>
            <button
              type="button"
              className="btn btn-sm btn-primary"
              onClick={() => {
                setSettingsTab('updates');
                setSettingsOpen(true);
              }}
            >
              Download FFmpeg
            </button>
          </div>
        )}

        <div className="control-bar">
          <div className="ctrl-group">
            <PresetDropdown
              settings={settings}
              onSelectBuiltin={selectBuiltinPreset}
              onSelectCustom={selectCustomPreset}
              onEditCustom={editCustomPreset}
              onDeleteCustom={deleteCustomPreset}
              onOpenCustomize={(startSave) => {
                setCustomizeStartSave(Boolean(startSave));
                setCustomizeOpen(true);
              }}
            />

            <button
              type="button"
              className={`btn btn-sm ${hasUnsavedCustomEdits ? 'btn-warn' : ''}`}
              onClick={() => {
                setCustomizeStartSave(false);
                setCustomizeOpen(true);
              }}
              title="Customize codec, CRF, resolution, FPS, and manage saved presets"
            >
              <SlidersHorizontal size={12} />
              <span>Customize</span>
            </button>
          </div>

          <div className="ctrl-group">
            <button
              type="button"
              className={`toggle-chip ${isReplaceInPlace ? 'inplace' : ''}`}
              onClick={() => {
                setSettingsTab('output');
                setSettingsOpen(true);
              }}
              title={
                isReplaceInPlace
                  ? 'Replaces each verified video with the exact original filename in the exact original folder (no [AV1] suffix)'
                  : 'Configure output folder and naming'
              }
            >
              {isReplaceInPlace ? <Replace size={13} color="#34d399" /> : <FolderOutput size={13} />}
              <span>{outputLabel}</span>
            </button>

            <button
              type="button"
              className={`toggle-chip ${settings.deleteOriginalAfterVerify ? 'on' : ''}`}
              aria-pressed={settings.deleteOriginalAfterVerify}
              onClick={() =>
                saveSettings({
                  ...settings,
                  deleteOriginalAfterVerify: !settings.deleteOriginalAfterVerify,
                })
              }
              title={
                settings.deleteOriginalAfterVerify
                  ? `Enabled (${settings.deleteMode === 'recycle_bin' ? 'Recycle Bin' : 'Permanent'}) — only after 6-step playability verification passes`
                  : 'Keep original video files intact'
              }
            >
              <ShieldCheck size={13} />
              <span>Delete original after verify</span>
              <span className="toggle-switch" aria-hidden="true" />
            </button>
          </div>
        </div>

        <ActiveStage
          queue={queue}
          settings={settings}
          ffmpegAvailable={system.ffmpegAvailable}
          thumbEpoch={thumbEpoch}
          onAddFiles={handleAddFiles}
          onAddFolder={handleAddFolder}
          onStart={handleStart}
          onPauseAll={() => bridge.pauseAll()}
          onResumeAll={() => bridge.resumeAll()}
          onStopAll={() => bridge.stopQueue()}
          onToggleStopAfterCurrent={() =>
            bridge.toggleStopAfterCurrent().catch((e) => pushToast(String(e), 'err'))
          }
          onToggleWorkerPause={(wid) => bridge.toggleWorkerPause(wid)}
          onSkipWorker={(wid) => bridge.skipWorker(wid)}
          onPlay={handlePlayFile}
          onSwitchQueue={handleSwitchQueue}
          onDeleteQueue={handleDeleteQueue}
          onClearCompletedQueues={handleClearCompletedQueues}
        />

        <QueueList
          queue={queue}
          config={settings.config}
          listView={settings.listView}
          thumbEpoch={thumbEpoch}
          onChangeListView={updateListView}
          onSort={handleSortQueue}
          onRemoveAlreadyAv1={handleRemoveAlreadyAv1}
          onClearThumbCache={handleClearThumbCache}
          onRemove={(id) => bridge.removeItem(id).catch((e) => pushToast(String(e), 'err'))}
          onRequeue={(id) => bridge.requeueItem(id).catch((e) => pushToast(String(e), 'err'))}
          onReveal={(path) => bridge.revealPath(path).catch((e) => pushToast(String(e), 'err'))}
          onPlay={handlePlayFile}
          onAddFiles={handleAddFiles}
          onClearFinished={() => bridge.clearFinished()}
          onClearAll={() => bridge.clearAll().catch((e) => pushToast(String(e), 'err'))}
          onNewQueue={handleNewQueue}
          onSwitchQueue={handleSwitchQueue}
          onRenameQueue={handleRenameQueue}
          onDeleteQueue={handleDeleteQueue}
          onClearCompletedQueues={handleClearCompletedQueues}
          onRescanFolders={handleRescanFolders}
        />
      </main>

      {dragging && (
        <div className="drag-overlay">
          <Upload size={34} color="#34d399" />
          <div className="drag-overlay-text">
            {queue.activeQueueName
              ? `Drop to add to “${queue.activeQueueName}”`
              : 'Drop videos or folders to start a new queue'}
          </div>
          <div className="drag-overlay-sub">
            {queue.activeQueueName
              ? 'Nested folders scan automatically · Click + beside the queue name first for a separate list'
              : 'Nested folders are scanned automatically · Existing saved queues stay untouched'}
          </div>
        </div>
      )}

      <CustomizeDialog
        open={customizeOpen}
        startSaveMode={customizeStartSave}
        settings={settings}
        onChange={saveSettings}
        onNotify={pushToast}
        onClose={() => {
          setCustomizeOpen(false);
          setCustomizeStartSave(false);
        }}
      />

      <SettingsDialog
        open={settingsOpen}
        tab={settingsTab}
        onTabChange={setSettingsTab}
        settings={settings}
        system={system}
        running={queue.running}
        updateInfo={updateInfo}
        checkingUpdate={checkingUpdate}
        appUpdateStatus={appUpdateStatus}
        ffmpegUpdateInfo={ffmpegUpdateInfo}
        checkingFfmpeg={checkingFfmpeg}
        ffmpegUpdateStatus={ffmpegUpdateStatus}
        taskProgress={taskProgress}
        onChange={saveSettings}
        onReset={handleResetSettings}
        onCheckUpdate={handleCheckUpdate}
        onInstallUpdate={handleInstallUpdate}
        onCheckFfmpeg={handleCheckFfmpeg}
        onUpdateFfmpeg={handleUpdateFfmpeg}
        onClearThumbCache={handleClearThumbCache}
        onClose={() => setSettingsOpen(false)}
      />

      <PowerCountdownDialog
        action={powerAction}
        onCancel={() => bridge.cancelPowerAction()}
        onProceed={() => bridge.confirmPowerAction().catch((e) => pushToast(String(e), 'err'))}
      />

      <CloseConfirmDialog
        open={closeConfirmOpen && queue.running}
        queue={queue}
        onKeepEncoding={() => setCloseConfirmOpen(false)}
        onStopAfterCurrent={() => {
          setCloseConfirmOpen(false);
          bridge.toggleStopAfterCurrent().catch((e) => pushToast(String(e), 'err'));
        }}
        onQuitAbort={() => {
          setCloseConfirmOpen(false);
          bridge.confirmCloseApp().catch((e) => pushToast(String(e), 'err'));
        }}
      />

      <div
        ref={toastWrapRef}
        popover="manual"
        className={`toast-wrap ${toasts.length === 0 ? 'empty' : ''}`}
        role="status"
        aria-live="polite"
      >
        {toasts.map((t) => (
          <div key={t.id} className={`toast ${t.kind}`}>
            {t.text}
          </div>
        ))}
      </div>
    </div>
  );
}
