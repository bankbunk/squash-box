import {
  AlertCircle,
  CheckCircle2,
  Clock,
  FolderOpen,
  RotateCcw,
  SkipForward,
  Trash2,
  X,
} from 'lucide-react';
import { formatBytes, formatDuration } from '../lib/format';
import type { QueueItem, QueueSnapshot } from '../types';

interface QueueListProps {
  queue: QueueSnapshot;
  onRemove: (id: string) => void;
  onRequeue: (id: string) => void;
  onReveal: (path: string) => void;
  onAddFiles: () => void;
  onClearFinished: () => void;
  onClearAll: () => void;
}

function StatusGlyph({ status }: { status: QueueItem['status'] }) {
  switch (status) {
    case 'done':
      return <CheckCircle2 size={15} color="#34d399" />;
    case 'encoding':
    case 'probing':
    case 'verifying':
      return <span className="dot live" style={{ width: 8, height: 8, margin: '0 3px' }} />;
    case 'skipped':
      return <SkipForward size={14} color="#fbbf24" />;
    case 'error':
    case 'cancelled':
      return <AlertCircle size={15} color="#fda4af" />;
    default:
      return <Clock size={14} color="#646e82" />;
  }
}

export function QueueList({
  queue,
  onRemove,
  onRequeue,
  onReveal,
  onAddFiles,
  onClearFinished,
  onClearAll,
}: QueueListProps) {
  if (queue.totalCount === 0) return null;

  const hasFinished = queue.doneCount + queue.skippedCount + queue.errorCount > 0;

  return (
    <section className="queue-panel" aria-label="Video queue">
      <div className="queue-head">
        <div className="queue-head-left">
          <span className="queue-title">Queue ({queue.totalCount})</span>
          <span className="badge">{formatBytes(queue.totalInputBytes)}</span>
          {queue.doneCount > 0 && (
            <span className="badge green">
              {queue.doneCount} done
              {queue.totalSavedBytes > 0 ? ` · −${formatBytes(queue.totalSavedBytes)}` : ''}
            </span>
          )}
          {queue.skippedCount > 0 && (
            <span className="badge amber">{queue.skippedCount} skipped</span>
          )}
          {queue.errorCount > 0 && (
            <span className="badge rose">{queue.errorCount} failed</span>
          )}
        </div>

        <div className="queue-head-actions">
          {queue.running && (
            <button type="button" className="btn btn-xs btn-ghost" onClick={onAddFiles}>
              + Add Videos
            </button>
          )}
          {hasFinished && (
            <button type="button" className="btn btn-xs btn-ghost" onClick={onClearFinished}>
              Clear Finished
            </button>
          )}
          {!queue.running && (
            <button type="button" className="btn btn-xs btn-ghost" onClick={onClearAll}>
              Clear All
            </button>
          )}
        </div>
      </div>

      <div className="queue-list scroller">
        {queue.items.map((item) => {
          const isActive =
            item.status === 'encoding' ||
            item.status === 'probing' ||
            item.status === 'verifying';

          const specParts: string[] = [];
          if (item.probe?.videoCodec) specParts.push(item.probe.videoCodec.toUpperCase());
          if (item.probe?.height) specParts.push(`${item.probe.height}p`);
          if (item.probe?.fps) specParts.push(`${Math.round(item.probe.fps)}fps`);
          if (item.probe?.durationSec) specParts.push(formatDuration(item.probe.durationSec));
          if (item.status !== 'done') specParts.push(formatBytes(item.inputSizeBytes));

          const subText = item.error
            ? item.error
            : item.note
              ? item.note
              : specParts.join(' · ') || item.inputPath;
          const subClass = item.error ? 'q-sub err' : item.note ? 'q-sub warn' : 'q-sub';

          return (
            <div key={item.id} className={`q-row ${isActive ? 'active' : ''}`}>
              <div className="q-left">
                <StatusGlyph status={item.status} />
                <div className="q-info">
                  <span className="q-name" title={item.inputPath}>
                    {item.fileName}
                  </span>
                  <span className={subClass} title={subText}>
                    {subText}
                  </span>
                </div>
              </div>

              <div className="q-right">
                {item.status === 'done' && item.outputSizeBytes != null && (
                  <>
                    <span className="q-sizes">
                      {formatBytes(item.inputSizeBytes)} → {formatBytes(item.outputSizeBytes)}
                    </span>
                    {item.savedPct != null && item.savedPct > 0 && (
                      <span className="badge green">−{item.savedPct.toFixed(1)}%</span>
                    )}
                    {item.originalDeleted && (
                      <span
                        className="badge"
                        title="Original verified and safely removed"
                      >
                        <Trash2 size={10} />
                      </span>
                    )}
                    {item.outputPath && (
                      <button
                        type="button"
                        className="btn btn-xs btn-ghost"
                        onClick={() => onReveal(item.outputPath!)}
                        title="Show compressed file in Explorer"
                        aria-label="Show in Explorer"
                      >
                        <FolderOpen size={13} />
                      </button>
                    )}
                  </>
                )}

                {isActive && (
                  <span className="badge cyan">
                    {item.status === 'verifying'
                      ? 'Verifying'
                      : item.status === 'probing'
                        ? 'Probing'
                        : 'Encoding'}
                  </span>
                )}

                {(item.status === 'error' || item.status === 'skipped' || item.status === 'cancelled') && (
                  <button
                    type="button"
                    className="btn btn-xs"
                    onClick={() => onRequeue(item.id)}
                    title={
                      item.status === 'skipped'
                        ? 'Force compress this file anyway'
                        : 'Retry this video'
                    }
                  >
                    <RotateCcw size={11} />
                    <span>{item.status === 'skipped' ? 'Force' : 'Retry'}</span>
                  </button>
                )}

                {!isActive && (
                  <button
                    type="button"
                    className="btn btn-xs btn-ghost"
                    onClick={() => onRemove(item.id)}
                    title="Remove from queue"
                    aria-label="Remove item"
                  >
                    <X size={13} />
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}
