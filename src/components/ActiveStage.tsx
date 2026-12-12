import { useEffect, useState } from 'react';
import {
  Check,
  ChevronRight,
  CircleStop,
  FileVideo,
  Film,
  FolderPlus,
  ListVideo,
  Pause,
  Play,
  ShieldCheck,
  SkipForward,
  Square,
  Trash2,
  Upload,
} from 'lucide-react';
import { describePipeline, formatBytes, formatDuration, formatEta } from '../lib/format';
import { getCachedThumb, requestThumb } from '../lib/thumbCache';
import {
  SORT_OPTIONS,
  type ActiveWorkerState,
  type AppSettings,
  type QueueSnapshot,
  type SavedQueueSummary,
} from '../types';

interface ActiveStageProps {
  queue: QueueSnapshot;
  settings: AppSettings;
  ffmpegAvailable: boolean;
  thumbEpoch: number;
  onAddFiles: () => void;
  onAddFolder: () => void;
  onStart: () => void;
  onPauseAll: () => void;
  onResumeAll: () => void;
  onStopAll: () => void;
  onToggleStopAfterCurrent: () => void;
  onToggleWorkerPause: (workerId: number) => void;
  onSkipWorker: (workerId: number) => void;
  onPlay: (path: string) => void;
  onSwitchQueue: (id: string) => void;
  onDeleteQueue: (id: string) => void;
  onClearCompletedQueues: () => void;
}

function WorkerThumbnail({
  itemId,
  inputSize,
  thumbEpoch,
  onPlay,
}: {
  itemId: string;
  inputSize: number;
  thumbEpoch: number;
  onPlay?: () => void;
}) {
  const key = `${thumbEpoch}:${itemId}:q:${inputSize}`;
  const [src, setSrc] = useState<string | null | undefined>(() => getCachedThumb(key));

  useEffect(() => {
    const cached = getCachedThumb(key);
    if (cached !== undefined) {
      setSrc(cached);
      return;
    }
    setSrc(undefined);
    let alive = true;
    const cancel = requestThumb(key, itemId, (url) => {
      if (alive) setSrc(url);
    });
    return () => {
      alive = false;
      cancel();
    };
  }, [key, itemId]);

  return (
    <button
      type="button"
      className="worker-thumb q-thumb-btn"
      onClick={onPlay}
      disabled={!onPlay}
      title="Play source video in default player"
      aria-label="Play source video"
    >
      {src ? (
        <img src={src} alt="" decoding="async" draggable={false} />
      ) : (
        <Film size={14} className="q-thumb-ph" />
      )}
      <span className="thumb-play-overlay" aria-hidden="true">
        <Play size={13} fill="currentColor" />
      </span>
    </button>
  );
}

function WorkerCard({
  worker,
  multi,
  showThumb,
  thumbEpoch,
  onPlay,
  onTogglePause,
  onSkip,
  onStop,
  stopAfterCurrent,
  showStopAfter,
  onToggleStopAfterCurrent,
}: {
  worker: ActiveWorkerState;
  multi: boolean;
  showThumb: boolean;
  thumbEpoch: number;
  onPlay?: () => void;
  onTogglePause: () => void;
  onSkip: () => void;
  onStop?: () => void;
  stopAfterCurrent?: boolean;
  showStopAfter?: boolean;
  onToggleStopAfterCurrent?: () => void;
}) {
  const isVerifying = worker.stage === 'verifying';
  const isProbing = worker.stage === 'probing';
  const cls = worker.paused
    ? 'worker-card paused'
    : isVerifying
      ? 'worker-card verifying'
      : 'worker-card';

  const fillCls = worker.paused
    ? 'bar-fill amber'
    : isVerifying
      ? 'bar-fill green'
      : 'bar-fill';

  const stageLabel = worker.paused
    ? 'Paused'
    : isVerifying
      ? 'Verifying playability'
      : isProbing
        ? 'Inspecting'
        : 'Encoding';

  const dotCls = worker.paused
    ? 'dot warn'
    : isVerifying
      ? 'dot ok'
      : 'dot live';

  const estSavingPct =
    worker.estFinalBytes != null && worker.inputSizeBytes > 0
      ? Math.round(((worker.inputSizeBytes - worker.estFinalBytes) / worker.inputSizeBytes) * 100)
      : null;

  return (
    <div className={cls}>
      <div className="worker-head">
        {showThumb && (
          <WorkerThumbnail
            itemId={worker.itemId}
            inputSize={worker.inputSizeBytes}
            thumbEpoch={thumbEpoch}
            onPlay={onPlay}
          />
        )}
        <div key={worker.itemId} className="worker-title-wrap worker-swap">
          <div className="row" style={{ gap: 7, minWidth: 0 }}>
            <span className={dotCls} />
            <span className="worker-name" title={worker.fileName}>
              {worker.fileName}
            </span>
          </div>
          <div className="worker-route">
            <span>{stageLabel}</span>
            <span>·</span>
            <span>
              {worker.sourceSummary} → {worker.targetSummary}
            </span>
          </div>
        </div>

        <div className="worker-controls">
          <button
            type="button"
            className={`btn btn-xs ${worker.paused ? 'btn-primary' : ''}`}
            onClick={onTogglePause}
            title={worker.paused ? 'Resume encoding' : 'Pause encoding (0% CPU)'}
          >
            {worker.paused ? <Play size={11} /> : <Pause size={11} />}
            {!multi && <span>{worker.paused ? 'Resume' : 'Pause'}</span>}
          </button>
          <button
            type="button"
            className="btn btn-xs"
            onClick={onSkip}
            title="Skip this video and move to next"
          >
            <SkipForward size={11} />
            {!multi && <span>Skip</span>}
          </button>
          {onStop && showStopAfter && onToggleStopAfterCurrent && (
            <button
              type="button"
              className={`btn btn-xs ${stopAfterCurrent ? 'btn-warn' : ''}`}
              aria-pressed={Boolean(stopAfterCurrent)}
              onClick={onToggleStopAfterCurrent}
              title={
                stopAfterCurrent
                  ? 'Armed: will stop queue right after this video completes (click to cancel)'
                  : 'Finish this video cleanly, then stop the queue without starting the next file'
              }
            >
              {stopAfterCurrent ? <Check size={11} /> : <CircleStop size={11} />}
              <span>{stopAfterCurrent ? 'Stopping after' : 'After this'}</span>
            </button>
          )}
          {onStop && (
            <button
              type="button"
              className="btn btn-xs btn-danger"
              onClick={onStop}
              title="Abort current encode and stop queue immediately"
            >
              <Square size={10} />
              <span>Stop</span>
            </button>
          )}
        </div>
      </div>

      <div className="progress-row">
        <div className="bar-track" role="progressbar" aria-valuenow={Math.round(worker.progressPct)} aria-valuemin={0} aria-valuemax={100}>
          <div key={worker.itemId} className={fillCls} style={{ width: `${Math.min(100, Math.max(0, worker.progressPct))}%` }} />
        </div>
        <span className="pct-big tabular">{worker.progressPct.toFixed(1)}%</span>
      </div>

      <div className="telemetry-grid">
        <div className="tel-cell">
          <span className="tel-k">Speed</span>
          <span className="tel-v">
            {worker.paused
              ? '0.00×'
              : worker.speed > 0
                ? `${worker.speed.toFixed(2)}× · ${worker.fps.toFixed(0)}fps`
                : '—'}
          </span>
        </div>

        <div className="tel-cell">
          <span className="tel-k">Projected</span>
          <span className={`tel-v ${estSavingPct != null && estSavingPct > 0 ? 'green' : ''}`}>
            {worker.estFinalBytes != null
              ? `~${formatBytes(worker.estFinalBytes)}${estSavingPct != null && estSavingPct > 0 ? ` (−${estSavingPct}%)` : ''}`
              : formatBytes(worker.inputSizeBytes)}
          </span>
        </div>

        <div className="tel-cell">
          <span className="tel-k">ETA</span>
          <span className="tel-v">{worker.paused ? 'Paused' : formatEta(worker.etaSec)}</span>
        </div>

        {!multi && (
          <>
            <div className="tel-cell">
              <span className="tel-k">Position</span>
              <span className="tel-v">
                {formatDuration(worker.outTimeSec)} / {formatDuration(worker.totalDurationSec)}
              </span>
            </div>
            <div className="tel-cell">
              <span className="tel-k">Elapsed</span>
              <span className="tel-v">{formatEta(worker.elapsedSec)}</span>
            </div>
          </>
        )}
      </div>
    </div>
  );
}

export function ActiveStage({
  queue,
  settings,
  ffmpegAvailable,
  thumbEpoch,
  onAddFiles,
  onAddFolder,
  onStart,
  onPauseAll,
  onResumeAll,
  onStopAll,
  onToggleStopAfterCurrent,
  onToggleWorkerPause,
  onSkipWorker,
  onPlay,
  onSwitchQueue,
  onDeleteQueue,
  onClearCompletedQueues,
}: ActiveStageProps) {
  const [completedOpen, setCompletedOpen] = useState(false);
  const pipeline = describePipeline(
    settings.config.videoCodec,
    settings.config.crf,
    settings.config.encoderPreset,
    settings.config.maxResolution,
    settings.config.maxFps,
    settings.config.fpsMode,
    settings.config.audioCodec,
    settings.config.container,
  );

  // State A: Active encoding
  if (queue.running && queue.workers.length > 0) {
    const multi = queue.workers.length > 1;
    const finishedCount = queue.doneCount + queue.skippedCount + queue.errorCount;

    return (
      <section className="active-stage" aria-label="Active compression progress">
        <div className={`workers-grid ${multi ? 'multi' : ''}`}>
          {queue.workers.map((w) => {
            const match = queue.items.find((i) => i.id === w.itemId);
            return (
              <WorkerCard
                key={w.workerId}
                worker={w}
                multi={multi}
                showThumb={settings.listView.showActiveThumb}
                thumbEpoch={thumbEpoch}
                onPlay={match ? () => onPlay(match.inputPath) : undefined}
                onTogglePause={() => onToggleWorkerPause(w.workerId)}
                onSkip={() => onSkipWorker(w.workerId)}
                onStop={!multi ? onStopAll : undefined}
                stopAfterCurrent={queue.stopAfterCurrent}
                showStopAfter={!multi && (queue.queuedCount > 0 || queue.stopAfterCurrent)}
                onToggleStopAfterCurrent={!multi ? onToggleStopAfterCurrent : undefined}
              />
            );
          })}
        </div>

        {(queue.totalCount > 1 || multi) && (
          <div className="batch-strip">
            <div className="batch-left">
              <div className="batch-meta">
                <span>
                  Batch {finishedCount} / {queue.totalCount} processed · {queue.overallPct.toFixed(1)}%
                  {queue.totalSavedBytes > 0 ? ` · Saved ${formatBytes(queue.totalSavedBytes)}` : ''}
                </span>
                <span>
                  {queue.paused
                    ? 'Batch paused'
                    : queue.stopAfterCurrent
                      ? `Stopping after current${queue.batchEtaSec ? ` · ~${formatEta(queue.batchEtaSec)}` : ''}`
                      : queue.batchEtaSec
                        ? `Total ETA ~${formatEta(queue.batchEtaSec)}`
                        : ''}
                </span>
              </div>
              <div className="bar-track thin">
                <div
                  className={`bar-fill ${queue.paused ? 'amber' : 'green'}`}
                  style={{ width: `${Math.min(100, Math.max(0, queue.overallPct))}%` }}
                />
              </div>
            </div>

            {multi && (
              <div className="batch-actions">
                <button
                  type="button"
                  className={`btn btn-xs ${queue.paused ? 'btn-primary' : ''}`}
                  onClick={queue.paused ? onResumeAll : onPauseAll}
                >
                  {queue.paused ? <Play size={11} /> : <Pause size={11} />}
                  <span>{queue.paused ? 'Resume All' : 'Pause All'}</span>
                </button>
                {(queue.queuedCount > 0 || queue.stopAfterCurrent) && (
                  <button
                    type="button"
                    className={`btn btn-xs ${queue.stopAfterCurrent ? 'btn-warn' : ''}`}
                    aria-pressed={queue.stopAfterCurrent}
                    onClick={onToggleStopAfterCurrent}
                    title={
                      queue.stopAfterCurrent
                        ? 'Armed: will stop queue once active encodes finish (click to cancel)'
                        : 'Finish active encodes cleanly, then stop the queue'
                    }
                  >
                    {queue.stopAfterCurrent ? <Check size={11} /> : <CircleStop size={11} />}
                    <span>{queue.stopAfterCurrent ? 'Stopping after' : 'After current'}</span>
                  </button>
                )}
                <button type="button" className="btn btn-xs btn-danger" onClick={onStopAll}>
                  <Square size={10} />
                  <span>Stop All</span>
                </button>
              </div>
            )}
          </div>
        )}
      </section>
    );
  }

  // State B: Empty queue — full Drop Hero (+ Saved Queues strip underneath when parked queues exist)
  if (queue.totalCount === 0) {
    const hero = (
      <section className="drop-hero" aria-label="Drop videos or folders">
        <div className="drop-emblem" aria-hidden="true">
          <Upload size={22} />
        </div>
        <h2 className="drop-title">Drop videos or folders anywhere</h2>
        <p className="drop-sub">
          Offline SVT-AV1-Essential 10-bit compression with automatic hardware tuning and 6-step playability verification.
        </p>
        <div className="drop-actions">
          <button type="button" className="btn btn-primary" onClick={onAddFiles}>
            <FileVideo size={14} />
            <span>Add Videos</span>
          </button>
          <button type="button" className="btn" onClick={onAddFolder}>
            <FolderPlus size={14} />
            <span>Add Folder</span>
          </button>
        </div>
        <div className="pipeline-pill">
          <ShieldCheck size={13} color="#34d399" />
          <span>{pipeline}</span>
        </div>
      </section>
    );

    if (queue.savedQueues.length === 0) return hero;

    const isCompleted = (sq: SavedQueueSummary) =>
      sq.queuedCount === 0 && sq.errorCount === 0 && sq.totalCount > 0;
    const activeQueues = queue.savedQueues.filter((q) => !isCompleted(q));
    const completedQueues = queue.savedQueues.filter(isCompleted);
    const completedSavedTotal = completedQueues.reduce(
      (acc, q) => acc + Math.max(0, q.totalSavedBytes),
      0,
    );

    const renderQueueRow = (sq: SavedQueueSummary) => {
      const sortMeta = SORT_OPTIONS.find((s) => s.id === sq.sortMode);
      const metaParts: string[] = [];
      if (sq.queuedCount > 0) metaParts.push(`${sq.queuedCount.toLocaleString()} left`);
      if (sq.doneCount > 0) metaParts.push(`${sq.doneCount.toLocaleString()} done`);
      if (sq.errorCount > 0) metaParts.push(`${sq.errorCount} failed`);
      if (sq.queuedCount === 0 && sq.errorCount === 0 && sq.doneCount > 0) metaParts.push('Complete');
      if (sq.totalSavedBytes > 0) metaParts.push(`−${formatBytes(sq.totalSavedBytes)}`);
      else if (sq.totalInputBytes > 0) metaParts.push(formatBytes(sq.totalInputBytes));
      return (
        <div key={sq.id} className="saved-queue-row">
          <button
            type="button"
            className="saved-queue-main"
            onClick={() => onSwitchQueue(sq.id)}
            title={`Open "${sq.name}" (does not auto-start compression)`}
          >
            <ListVideo size={14} className="saved-queue-ico" />
            <span className="saved-queue-info">
              <span className="saved-queue-name">{sq.name}</span>
              <span className="saved-queue-meta mono">{metaParts.join(' · ')}</span>
            </span>
            {sq.sortMode !== 'default' && sortMeta && (
              <span className="badge">{sortMeta.shortLabel}</span>
            )}
            <span className="saved-queue-open">Open</span>
          </button>
          <button
            type="button"
            className="btn btn-xs btn-ghost saved-queue-del"
            onClick={() => onDeleteQueue(sq.id)}
            title="Remove saved queue list (video files on disk stay untouched)"
            aria-label={`Remove queue ${sq.name}`}
          >
            <Trash2 size={12} />
          </button>
        </div>
      );
    };

    return (
      <div className="empty-workspace">
        {hero}
        <section className="saved-queues-panel" aria-label="Saved queues">
          {activeQueues.length > 0 && (
            <>
              <div className="saved-queues-head">
                <span className="queue-title">Saved Queues ({activeQueues.length})</span>
                <span className="saved-queues-hint">Click any queue to open · never auto-starts</span>
              </div>
              <div className="saved-queues-list scroller">
                {activeQueues.map(renderQueueRow)}
              </div>
            </>
          )}

          {completedQueues.length > 0 && (
            <div className={`completed-drawer ${activeQueues.length > 0 ? 'has-above' : ''}`}>
              <div className="completed-drawer-head">
                <button
                  type="button"
                  className="pop-disclosure-btn"
                  aria-expanded={completedOpen}
                  onClick={() => setCompletedOpen((v) => !v)}
                >
                  <ChevronRight size={12} className={`disclosure-caret ${completedOpen ? 'rot' : ''}`} />
                  <span>
                    Completed Queues ({completedQueues.length})
                    {completedSavedTotal > 0 ? ` · Saved ${formatBytes(completedSavedTotal)}` : ''}
                  </span>
                </button>
                <button
                  type="button"
                  className="pop-clear-link"
                  onClick={onClearCompletedQueues}
                  title="Remove all completed queue lists (keeps video files on disk untouched)"
                >
                  Clear
                </button>
              </div>
              {completedOpen && (
                <div className="saved-queues-list scroller completed-sub-list">
                  {completedQueues.map(renderQueueRow)}
                </div>
              )}
            </div>
          )}
        </section>
      </div>
    );
  }

  // State C: Queued / Finished idle banner
  return (
    <section className="ready-stage" aria-label="Queue summary">
      <div className="ready-info">
        <span className="ready-title">
          {queue.queuedCount > 0
            ? `${queue.queuedCount} video${queue.queuedCount > 1 ? 's' : ''} ready to compress`
            : `All ${queue.doneCount} video${queue.doneCount === 1 ? '' : 's'} finished`}
          {queue.totalSavedBytes > 0 && ` · Saved ${formatBytes(queue.totalSavedBytes)}`}
        </span>
        <span className="ready-meta">
          {pipeline} · {queue.effectiveConcurrency} worker{queue.effectiveConcurrency > 1 ? 's' : ''}
        </span>
      </div>

      <div className="ready-actions">
        <button type="button" className="btn btn-sm" onClick={onAddFiles}>
          <FileVideo size={13} />
          <span>Add Videos</span>
        </button>
        <button type="button" className="btn btn-sm" onClick={onAddFolder}>
          <FolderPlus size={13} />
          <span>Folder</span>
        </button>
        <button
          type="button"
          className="btn btn-primary"
          disabled={queue.queuedCount === 0 || !ffmpegAvailable}
          onClick={onStart}
        >
          <Play size={13} />
          <span>Start Compression</span>
        </button>
      </div>
    </section>
  );
}
