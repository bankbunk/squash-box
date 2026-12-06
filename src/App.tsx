import { useCallback, useEffect, useId, useRef, useState } from 'react';
import {
  AlertTriangle,
  FolderOutput,
  ShieldCheck,
  SlidersHorizontal,
  Upload,
} from 'lucide-react';
import { ActiveStage } from './components/ActiveStage';
import { CustomizeDialog } from './components/CustomizeDialog';
import { QueueList } from './components/QueueList';
import { SettingsDialog, type SettingsTab } from './components/SettingsDialog';
import { TitleBar } from './components/TitleBar';
import { bridge } from './lib/bridge';
import { useModalDialog } from './lib/useModalDialog';
import {
  PRESETS,
  type AppSettings,
  type FfmpegUpdateInfo,
  type PresetId,
  type QueueSnapshot,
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

export function App() {
  const [system, setSystem] = useState<SystemProfile | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [queue, setQueue] = useState<QueueSnapshot | null>(null);
  const [dragging, setDragging] = useState(false);
  const [customizeOpen, setCustomizeOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>('output');
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [ffmpegUpdateInfo, setFfmpegUpdateInfo] = useState<FfmpegUpdateInfo | null>(null);
  const [checkingFfmpeg, setCheckingFfmpeg] = useState(false);
  const [taskProgress, setTaskProgress] = useState<TaskProgressEvent | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const toastId = useRef(1);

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
      setSettings(data.settings);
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

    bridge
      .onQueueState((snap) => {
        if (mounted) setQueue(snap);
      })
      .then((u) => unlisteners.push(u));

    bridge
      .onTaskProgress((ev) => {
        if (!mounted) return;
        setTaskProgress(ev.pct >= 100 ? null : ev);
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

  const selectPreset = (id: Exclude<PresetId, 'custom'>) => {
    if (!settings) return;
    const meta = PRESETS.find((p) => p.id === id);
    if (!meta) return;
    saveSettings({
      ...settings,
      presetId: id,
      config: { ...meta.config },
    });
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

  const handleStart = () => {
    bridge.startQueue().catch((e) => pushToast(String(e), 'err'));
  };

  const handleCheckUpdate = async () => {
    setCheckingUpdate(true);
    try {
      const info = await bridge.checkAppUpdate();
      setUpdateInfo(info);
      pushToast(
        info.hasUpdate
          ? `Update v${info.latestVersion} is ready to install`
          : `Squash Box v${info.currentVersion} is up to date`,
      );
    } catch (e) {
      pushToast(String(e), 'err');
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleInstallUpdate = async () => {
    try {
      await bridge.installAppUpdate();
    } catch (e) {
      setTaskProgress(null);
      pushToast(String(e), 'err');
    }
  };

  const handleCheckFfmpeg = async () => {
    setCheckingFfmpeg(true);
    try {
      const info = await bridge.checkFfmpegUpdate();
      setFfmpegUpdateInfo(info);
      pushToast(
        info.hasUpdate
          ? `New FFmpeg build available (${info.latestDate})`
          : `FFmpeg is already up to date (build ${info.latestDate})`,
      );
    } catch (e) {
      pushToast(String(e), 'err');
    } finally {
      setCheckingFfmpeg(false);
    }
  };

  const handleUpdateFfmpeg = async () => {
    try {
      const res = await bridge.updateFfmpeg(false);
      setSystem(res.system);
      setTaskProgress(null);
      setFfmpegUpdateInfo((prev) => (prev ? { ...prev, hasUpdate: false, installed: true } : prev));
      pushToast(res.message);
    } catch (e) {
      setTaskProgress(null);
      pushToast(String(e), 'err');
    }
  };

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

  const outputLabel =
    settings.outputMode === 'same_folder'
      ? 'Same folder'
      : settings.outputMode === 'subfolder'
        ? `./${settings.subfolderName || 'Squashed'}`
        : settings.customOutputDir
          ? settings.customOutputDir.split(/[/\\]/).filter(Boolean).pop() || 'Custom'
          : 'Custom folder';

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
            <div className="segmented" role="group" aria-label="Compression preset">
              {PRESETS.map((p) => (
                <button
                  key={p.id}
                  type="button"
                  className={`seg-btn ${settings.presetId === p.id ? 'active' : ''}`}
                  onClick={() => selectPreset(p.id)}
                  title={p.shortDesc}
                >
                  {p.name}
                </button>
              ))}
            </div>

            <button
              type="button"
              className={`btn btn-sm ${settings.presetId === 'custom' ? 'btn-warn' : ''}`}
              onClick={() => setCustomizeOpen(true)}
            >
              <SlidersHorizontal size={12} />
              <span>{settings.presetId === 'custom' ? 'Custom' : 'Customize'}</span>
            </button>
          </div>

          <div className="ctrl-group">
            <button
              type="button"
              className="toggle-chip"
              onClick={() => {
                setSettingsTab('output');
                setSettingsOpen(true);
              }}
              title="Configure output folder and naming"
            >
              <FolderOutput size={13} />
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
          onAddFiles={handleAddFiles}
          onAddFolder={handleAddFolder}
          onStart={handleStart}
          onPauseAll={() => bridge.pauseAll()}
          onResumeAll={() => bridge.resumeAll()}
          onStopAll={() => bridge.stopQueue()}
          onToggleWorkerPause={(wid) => bridge.toggleWorkerPause(wid)}
          onSkipWorker={(wid) => bridge.skipWorker(wid)}
        />

        <QueueList
          queue={queue}
          onRemove={(id) => bridge.removeItem(id).catch((e) => pushToast(String(e), 'err'))}
          onRequeue={(id) => bridge.requeueItem(id).catch((e) => pushToast(String(e), 'err'))}
          onReveal={(path) => bridge.revealPath(path).catch((e) => pushToast(String(e), 'err'))}
          onAddFiles={handleAddFiles}
          onClearFinished={() => bridge.clearFinished()}
          onClearAll={() => bridge.clearAll().catch((e) => pushToast(String(e), 'err'))}
        />
      </main>

      {dragging && (
        <div className="drag-overlay">
          <Upload size={34} color="#34d399" />
          <div className="drag-overlay-text">Drop videos or folders to queue</div>
          <div className="drag-overlay-sub">
            Nested folders are scanned automatically · Already-queued files are deduplicated
          </div>
        </div>
      )}

      <CustomizeDialog
        open={customizeOpen}
        settings={settings}
        onChange={saveSettings}
        onClose={() => setCustomizeOpen(false)}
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
        ffmpegUpdateInfo={ffmpegUpdateInfo}
        checkingFfmpeg={checkingFfmpeg}
        taskProgress={taskProgress}
        onChange={saveSettings}
        onReset={handleResetSettings}
        onCheckUpdate={handleCheckUpdate}
        onInstallUpdate={handleInstallUpdate}
        onCheckFfmpeg={handleCheckFfmpeg}
        onUpdateFfmpeg={handleUpdateFfmpeg}
        onClose={() => setSettingsOpen(false)}
      />

      <PowerCountdownDialog
        action={powerAction}
        onCancel={() => bridge.cancelPowerAction()}
        onProceed={() => bridge.confirmPowerAction().catch((e) => pushToast(String(e), 'err'))}
      />

      {toasts.length > 0 && (
        <div className="toast-wrap" role="status" aria-live="polite">
          {toasts.map((t) => (
            <div key={t.id} className={`toast ${t.kind}`}>
              {t.text}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
