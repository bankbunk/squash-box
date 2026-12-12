import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertCircle,
  ArrowUpDown,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  Film,
  Folder,
  FolderOpen,
  ListVideo,
  MoreVertical,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  SkipForward,
  Sparkles,
  Trash2,
  X,
} from 'lucide-react';
import {
  computeEfficiencyJs,
  formatBitrate,
  formatBytes,
  formatDuration,
} from '../lib/format';
import { getCachedThumb, requestThumb } from '../lib/thumbCache';
import { useAnchoredPopover } from '../lib/useAnchoredPopover';
import {
  SORT_OPTIONS,
  type EncoderConfig,
  type ListViewPrefs,
  type QueueItem,
  type QueueSnapshot,
  type QueueSortMode,
  type RowDensity,
  type SavedQueueSummary,
} from '../types';

interface QueueListProps {
  queue: QueueSnapshot;
  config: EncoderConfig;
  listView: ListViewPrefs;
  thumbEpoch: number;
  onChangeListView: (patch: Partial<ListViewPrefs>) => void;
  onSort: (mode: QueueSortMode) => void;
  onRemoveAlreadyAv1: () => void;
  onClearThumbCache: () => void;
  onRemove: (id: string) => void;
  onRequeue: (id: string) => void;
  onReveal: (path: string) => void;
  onPlay: (path: string) => void;
  onAddFiles: () => void;
  onClearFinished: () => void;
  onClearAll: () => void;
  onNewQueue: () => void;
  onSwitchQueue: (id: string) => void;
  onRenameQueue: (id: string, name: string) => void;
  onDeleteQueue: (id: string) => void;
  onClearCompletedQueues: () => void;
  onRescanFolders: () => void;
}

type StatusFilter = 'all' | 'done' | 'skipped' | 'error';

const ROW_HEIGHTS: Record<RowDensity, number> = {
  compact: 46,
  normal: 58,
  tall: 76,
  xl: 96,
};

const OVERSCAN = 6;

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

function RowThumbnail({
  item,
  density,
  thumbEpoch,
  onPlay,
}: {
  item: QueueItem;
  density: RowDensity;
  thumbEpoch: number;
  onPlay: () => void;
}) {
  const thumbKey = `${thumbEpoch}:${item.id}:${item.status === 'done' ? 'd' : 'q'}:${item.outputSizeBytes ?? item.inputSizeBytes}`;
  const [src, setSrc] = useState<string | null | undefined>(() => getCachedThumb(thumbKey));

  useEffect(() => {
    const cached = getCachedThumb(thumbKey);
    if (cached !== undefined) {
      setSrc(cached);
      return;
    }
    setSrc(undefined);

    let alive = true;
    let cancelReq: (() => void) | null = null;
    // Brief settle delay so fast scroll-wheel sweeps never spawn ffmpeg for rows flashing past
    const timer = window.setTimeout(() => {
      if (!alive) return;
      cancelReq = requestThumb(thumbKey, item.id, (url) => {
        if (alive) setSrc(url);
      });
    }, 35);

    return () => {
      alive = false;
      window.clearTimeout(timer);
      if (cancelReq) cancelReq();
    };
  }, [thumbKey, item.id]);

  return (
    <button
      type="button"
      className={`q-thumb q-thumb-btn ${density}`}
      onClick={onPlay}
      title="Play video in default player"
      aria-label={`Play ${item.fileName}`}
    >
      {src ? (
        <img src={src} alt="" decoding="async" draggable={false} />
      ) : (
        <Film size={density === 'compact' ? 12 : 14} className="q-thumb-ph" />
      )}
      <span className="thumb-play-overlay" aria-hidden="true">
        <Play size={density === 'compact' ? 11 : 14} fill="currentColor" />
      </span>
    </button>
  );
}

interface QueueRowProps {
  item: QueueItem;
  config: EncoderConfig;
  sortMode: QueueSortMode;
  listView: ListViewPrefs;
  thumbEpoch: number;
  rowHeight: number;
  onRemove: (id: string) => void;
  onRequeue: (id: string) => void;
  onReveal: (path: string) => void;
  onPlay: (path: string) => void;
}

const QueueRow = memo(function QueueRow({
  item,
  config,
  sortMode,
  listView,
  thumbEpoch,
  rowHeight,
  onRemove,
  onRequeue,
  onReveal,
  onPlay,
}: QueueRowProps) {
  const isActive =
    item.status === 'encoding' ||
    item.status === 'probing' ||
    item.status === 'verifying';
  const targetPath =
    item.status === 'done' && item.outputPath ? item.outputPath : item.inputPath;
  const outputFileName =
    item.status === 'done' && item.outputPath
      ? item.outputPath.split(/[/\\]/).pop() || item.fileName
      : item.fileName;
  const displayName = outputFileName;
  const renamedOnOutput =
    item.status === 'done' &&
    outputFileName.toLowerCase() !== item.fileName.toLowerCase();

  const specParts: string[] = [];
  if (item.probe?.videoCodec) specParts.push(item.probe.videoCodec.toUpperCase());
  if (item.probe?.height) specParts.push(`${item.probe.height}p`);
  if (item.probe?.fps) specParts.push(`${Math.round(item.probe.fps)}fps`);
  if (item.probe?.durationSec) specParts.push(formatDuration(item.probe.durationSec));
  if (listView.showEfficiency && item.probe?.bitrateKbps && item.status !== 'done') {
    specParts.push(formatBitrate(item.probe.bitrateKbps));
  }
  if (item.status !== 'done') specParts.push(formatBytes(item.inputSizeBytes));
  if (renamedOnOutput) {
    const srcExt = item.fileName.split('.').pop()?.toLowerCase();
    const outExt = outputFileName.split('.').pop()?.toLowerCase();
    if (srcExt && outExt && srcExt !== outExt) {
      specParts.push(`.${srcExt} → .${outExt}`);
    }
  }

  const inlineDirInSub =
    listView.showFolderPath &&
    item.relativeDir &&
    (listView.density === 'compact' || listView.density === 'normal');
  const separateDirLine =
    listView.showFolderPath &&
    item.relativeDir &&
    (listView.density === 'tall' || listView.density === 'xl');

  const baseSpec = specParts.join(' · ');
  const subText = item.error
    ? item.error
    : item.note
      ? item.note
      : inlineDirInSub
        ? `${baseSpec}${baseSpec ? ' · ' : ''}${item.relativeDir}`
        : baseSpec || item.inputPath;
  const subClass = item.error ? 'q-sub err' : item.note ? 'q-sub warn' : 'q-sub';

  // Efficiency badge for queued probed items
  let effBadge: { text: string; cls: string; title: string } | null = null;
  if (listView.showEfficiency && item.status === 'queued' && item.probe) {
    const eff = computeEfficiencyJs(item.probe, config);
    if (eff.isAlreadyAv1) {
      effBadge = {
        text: 'AV1',
        cls: 'badge',
        title: 'Already compact AV1 — will auto-skip if enabled',
      };
    } else if (
      (sortMode === 'most_inefficient' || sortMode === 'oldest_codecs') &&
      eff.bloatRatio >= 1.3
    ) {
      const cls =
        eff.bloatRatio >= 4.0
          ? 'badge rose'
          : eff.bloatRatio >= 2.2
            ? 'badge amber'
            : 'badge';
      effBadge = {
        text: `${eff.bloatRatio.toFixed(1)}× bloat`,
        cls,
        title: `~${eff.bloatRatio.toFixed(1)}× bitrate vs target AV1${
          eff.estSavableBytes > 5_000_000 ? ` · est. −${formatBytes(eff.estSavableBytes)}` : ''
        }`,
      };
    } else if (eff.estSavableBytes >= 20_000_000) {
      effBadge = {
        text: `~−${formatBytes(eff.estSavableBytes)}`,
        cls: eff.bloatRatio >= 3.0 ? 'badge amber' : 'badge green',
        title: `Estimated savings ~${formatBytes(eff.estSavableBytes)} (${eff.bloatRatio.toFixed(1)}× bloat)`,
      };
    } else if (eff.bloatRatio >= 2.5) {
      effBadge = {
        text: `${eff.bloatRatio.toFixed(1)}×`,
        cls: 'badge amber',
        title: `High bitrate per pixel (${eff.bloatRatio.toFixed(1)}× vs target AV1)`,
      };
    }
  }

  return (
    <div
      className={`q-row density-${listView.density} ${isActive ? 'active' : ''}`}
      style={{ height: rowHeight }}
    >
      <div className="q-left">
        <span className="q-status-slot">
          <StatusGlyph status={item.status} />
        </span>
        {listView.showThumbnails && (
          <RowThumbnail
            item={item}
            density={listView.density}
            thumbEpoch={thumbEpoch}
            onPlay={() => onPlay(targetPath)}
          />
        )}
        <div className="q-info">
          {listView.showThumbnails ? (
            <span
              className="q-name"
              title={renamedOnOutput ? `${targetPath}\nOriginal: ${item.fileName}` : targetPath}
            >
              {displayName}
            </span>
          ) : (
            <button
              type="button"
              className="q-name q-name-btn"
              onClick={() => onPlay(targetPath)}
              title={`Play video in default player\n${targetPath}${renamedOnOutput ? `\nOriginal: ${item.fileName}` : ''}`}
            >
              {displayName}
            </button>
          )}
          <span className={subClass} title={subText}>
            {subText}
          </span>
          {separateDirLine && (
            <span className="q-dir" title={item.relativeDir}>
              <Folder size={10} />
              <span>{item.relativeDir}</span>
            </span>
          )}
        </div>
      </div>

      <div className="q-right">
        {effBadge && (
          <span className={effBadge.cls} title={effBadge.title}>
            {effBadge.text}
          </span>
        )}

        {item.status === 'done' && item.outputSizeBytes != null && (
          <>
            <span className="q-sizes">
              {formatBytes(item.inputSizeBytes)} → {formatBytes(item.outputSizeBytes)}
            </span>
            {item.savedPct != null && item.savedPct > 0 && (
              <span className="badge green">−{item.savedPct.toFixed(1)}%</span>
            )}
            {item.originalDeleted && (
              <span className="badge" title="Original verified and replaced cleanly">
                <Trash2 size={10} />
              </span>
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

        <button
          type="button"
          className="btn btn-xs btn-ghost q-folder-btn"
          onClick={() => onReveal(targetPath)}
          title={
            item.status === 'done' && item.outputPath
              ? 'Show compressed file in Explorer'
              : 'Show video folder in Explorer'
          }
          aria-label="Open containing folder"
        >
          <FolderOpen size={13} />
        </button>

        {!isActive && (
          <button
            type="button"
            className="btn btn-xs btn-ghost q-remove-btn"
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
});

export function QueueList({
  queue,
  config,
  listView,
  thumbEpoch,
  onChangeListView,
  onSort,
  onRemoveAlreadyAv1,
  onClearThumbCache,
  onRemove,
  onRequeue,
  onReveal,
  onPlay,
  onAddFiles,
  onClearFinished,
  onClearAll,
  onNewQueue,
  onSwitchQueue,
  onRenameQueue,
  onDeleteQueue,
  onClearCompletedQueues,
  onRescanFolders,
}: QueueListProps) {
  const queuePop = useAnchoredPopover({ align: 'start' });
  const sortPop = useAnchoredPopover({ align: 'end' });
  const viewPop = useAnchoredPopover({ align: 'end' });

  const scrollerRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const renameInputRef = useRef<HTMLInputElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(360);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState<StatusFilter>('all');
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState('');
  const [completedOpen, setCompletedOpen] = useState(false);
  const [statusAnnouncement, setStatusAnnouncement] = useState('');
  const rafRef = useRef<number | null>(null);

  useEffect(() => {
    setStatusFilter('all');
    setSearchQuery('');
    setSearchOpen(false);
    if (scrollerRef.current) {
      scrollerRef.current.scrollTop = 0;
      setScrollTop(0);
    }
  }, [queue.activeQueueId]);

  useEffect(() => {
    if (!queuePop.open) {
      setRenamingId(null);
      setRenameDraft('');
      setCompletedOpen(false);
    } else {
      const currentIsCompleted = queue.savedQueues.some(
        (q) =>
          q.id === queue.activeQueueId &&
          q.queuedCount === 0 &&
          q.errorCount === 0 &&
          q.totalCount > 0,
      );
      if (currentIsCompleted) setCompletedOpen(true);
    }
  }, [queuePop.open, queue.activeQueueId, queue.savedQueues]);

  const startRename = (id: string, currentName: string) => {
    setRenamingId(id);
    setRenameDraft(currentName);
    window.setTimeout(() => {
      renameInputRef.current?.focus();
      renameInputRef.current?.select();
    }, 15);
  };

  const commitRename = () => {
    if (!renamingId) return;
    const trimmed = renameDraft.trim();
    if (trimmed) {
      onRenameQueue(renamingId, trimmed);
    }
    setRenamingId(null);
    setRenameDraft('');
  };

  useEffect(() => {
    if (statusFilter === 'done' && queue.doneCount === 0) setStatusFilter('all');
    else if (statusFilter === 'skipped' && queue.skippedCount === 0) setStatusFilter('all');
    else if (statusFilter === 'error' && queue.errorCount === 0) setStatusFilter('all');
  }, [statusFilter, queue.doneCount, queue.skippedCount, queue.errorCount]);

  const toggleStatusFilter = useCallback((next: StatusFilter) => {
    setStatusFilter((prev) => (prev === next ? 'all' : next));
    if (scrollerRef.current) {
      scrollerRef.current.scrollTop = 0;
      setScrollTop(0);
    }
  }, []);

  const rowHeight = ROW_HEIGHTS[listView.density] ?? ROW_HEIGHTS.normal;

  useEffect(() => {
    const el = scrollerRef.current;
    if (!el) return;
    setViewportHeight(el.clientHeight || 360);
    const ro = new ResizeObserver((entries) => {
      for (const entry of entries) {
        setViewportHeight(entry.contentRect.height || 360);
      }
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [queue.totalCount > 0]);

  useEffect(() => {
    return () => {
      if (rafRef.current != null) cancelAnimationFrame(rafRef.current);
    };
  }, []);

  const handleScroll = useCallback(() => {
    if (rafRef.current != null) return;
    rafRef.current = requestAnimationFrame(() => {
      rafRef.current = null;
      if (scrollerRef.current) {
        setScrollTop(scrollerRef.current.scrollTop);
      }
    });
  }, []);

  const filteredItems = useMemo(() => {
    let list = queue.items;
    if (statusFilter === 'done') {
      list = list.filter((it) => it.status === 'done');
    } else if (statusFilter === 'skipped') {
      list = list.filter((it) => it.status === 'skipped');
    } else if (statusFilter === 'error') {
      list = list.filter((it) => it.status === 'error' || it.status === 'cancelled');
    }
    const q = searchQuery.trim().toLowerCase();
    if (!q) return list;
    return list.filter(
      (it) =>
        it.fileName.toLowerCase().includes(q) ||
        (it.outputPath && it.outputPath.toLowerCase().includes(q)) ||
        it.relativeDir.toLowerCase().includes(q) ||
        (it.probe?.videoCodec && it.probe.videoCodec.toLowerCase().includes(q)),
    );
  }, [queue.items, statusFilter, searchQuery]);

  // Keep scrollTop within bounds when items shrink or row height changes
  useEffect(() => {
    const el = scrollerRef.current;
    if (!el) return;
    const maxScroll = Math.max(0, filteredItems.length * rowHeight - el.clientHeight);
    if (el.scrollTop > maxScroll) {
      el.scrollTop = maxScroll;
      setScrollTop(maxScroll);
    }
  }, [filteredItems.length, rowHeight]);

  const alreadyAv1QueuedCount = useMemo(() => {
    let n = 0;
    for (const it of queue.items) {
      if (it.status !== 'queued' || !it.probe) continue;
      if (it.probe.videoCodec?.toLowerCase() === 'av1' && (it.probe.encodedBySquash || it.probe.bitrateKbps <= 1150)) {
        n += 1;
      }
    }
    return n;
  }, [queue.items]);

  if (queue.totalCount === 0) return null;

  const hasFinished = queue.doneCount + queue.skippedCount + queue.errorCount > 0;
  const currentSortMeta = SORT_OPTIONS.find((s) => s.id === queue.sortMode) ?? SORT_OPTIONS[0];
  const isCustomSort = queue.sortMode !== 'default';

  const totalListHeight = filteredItems.length * rowHeight;
  const startIndex = Math.max(0, Math.floor(scrollTop / rowHeight) - OVERSCAN);
  const endIndex = Math.min(
    filteredItems.length,
    Math.ceil((scrollTop + viewportHeight) / rowHeight) + OVERSCAN,
  );
  const visibleItems = filteredItems.slice(startIndex, endIndex);

  const handleSelectSort = (mode: QueueSortMode) => {
    const meta = SORT_OPTIONS.find((s) => s.id === mode);
    onSort(mode);
    setStatusFilter('all');
    sortPop.close();
    if (scrollerRef.current) {
      scrollerRef.current.scrollTop = 0;
      setScrollTop(0);
    }
    if (meta) {
      setStatusAnnouncement(`Sorted queue by ${meta.label}, ${queue.totalCount} items`);
    }
  };

  return (
    <section className="queue-panel" aria-label="Video queue">
      <p role="status" className="visually-hidden">
        {statusAnnouncement}
      </p>

      <div className="queue-head">
        <div className="queue-head-left">
          {/* Queue Switcher pill + quick + New Queue button */}
          <div className="queue-switch-group">
            <div className="popover-wrap">
              <button
                ref={queuePop.triggerRef}
                id={queuePop.triggerId}
                type="button"
                popoverTarget={queuePop.popoverId}
                disabled={queue.running}
                className={`queue-switcher ${queuePop.open ? 'open' : ''}`}
                style={queuePop.triggerStyle}
                aria-expanded={queuePop.open}
                aria-controls={queuePop.popoverId}
                title={
                  queue.running
                    ? `${queue.activeQueueName || 'Queue'} — stop encoding to switch queues`
                    : `Switch, rename, or create queues (${queue.savedQueues.length} saved)`
                }
              >
                <ListVideo size={12} className="queue-switcher-ico" />
                <span className="queue-switcher-name">{queue.activeQueueName || 'Queue'}</span>
                <span className="queue-switcher-count mono">
                  {statusFilter !== 'all' || searchQuery.trim()
                    ? `${filteredItems.length.toLocaleString()}/${queue.totalCount.toLocaleString()}`
                    : queue.totalCount.toLocaleString()}
                </span>
                <ChevronDown size={11} className="queue-switcher-caret" />
              </button>

              <div
                ref={queuePop.popoverRef}
                id={queuePop.popoverId}
                popover="auto"
                className={`pop-panel queue-pop ${queuePop.alignClass}`}
                style={queuePop.popoverStyle}
                aria-labelledby={queuePop.triggerId}
              >
                <div className="pop-section-row">
                  <span className="pop-section-label" style={{ padding: 0 }}>
                    Saved Queues
                  </span>
                  <span className="pop-session-note">Auto-saved</span>
                </div>

                {(() => {
                  const isCompleted = (sq: SavedQueueSummary) =>
                    sq.queuedCount === 0 && sq.errorCount === 0 && sq.totalCount > 0;
                  const activeQueues = queue.savedQueues.filter((q) => !isCompleted(q));
                  const completedQueues = queue.savedQueues.filter(isCompleted);

                  const renderPopRow = (sq: SavedQueueSummary) => {
                    const isCurrent = sq.id === queue.activeQueueId;
                    const sortMeta = SORT_OPTIONS.find((s) => s.id === sq.sortMode);
                    const subParts: string[] = [];
                    if (sq.queuedCount > 0) subParts.push(`${sq.queuedCount.toLocaleString()} left`);
                    if (sq.doneCount > 0) subParts.push(`${sq.doneCount.toLocaleString()} done`);
                    if (sq.errorCount > 0) subParts.push(`${sq.errorCount} failed`);
                    if (sq.queuedCount === 0 && sq.errorCount === 0 && sq.doneCount > 0) {
                      subParts.push('Complete');
                    }
                    if (sq.totalSavedBytes > 0) subParts.push(`−${formatBytes(sq.totalSavedBytes)}`);
                    else if (sq.totalInputBytes > 0) subParts.push(formatBytes(sq.totalInputBytes));
                    if (sq.sortMode !== 'default' && sortMeta) subParts.push(sortMeta.shortLabel);

                    if (renamingId === sq.id) {
                      return (
                        <form
                          key={sq.id}
                          className="queue-rename-form"
                          onSubmit={(e) => {
                            e.preventDefault();
                            commitRename();
                          }}
                        >
                          <input
                            ref={renameInputRef}
                            className="input queue-rename-input"
                            value={renameDraft}
                            maxLength={48}
                            onChange={(e) => setRenameDraft(e.target.value)}
                            onKeyDown={(e) => {
                              if (e.key === 'Escape') {
                                e.preventDefault();
                                e.stopPropagation();
                                setRenamingId(null);
                                setRenameDraft('');
                              }
                            }}
                            aria-label="Queue name"
                          />
                          <button
                            type="submit"
                            className="pop-mini-btn"
                            title="Save name"
                            aria-label="Save name"
                          >
                            <Check size={12} color="#34d399" />
                          </button>
                          <button
                            type="button"
                            className="pop-mini-btn"
                            onClick={() => {
                              setRenamingId(null);
                              setRenameDraft('');
                            }}
                            title="Cancel"
                            aria-label="Cancel rename"
                          >
                            <X size={12} />
                          </button>
                        </form>
                      );
                    }

                    return (
                      <div key={sq.id} className={`pop-item-row ${isCurrent ? 'selected' : ''}`}>
                        <button
                          type="button"
                          className="pop-item"
                          onClick={() => {
                            if (!isCurrent) onSwitchQueue(sq.id);
                            queuePop.close();
                          }}
                        >
                          <span className="pop-check" aria-hidden="true">
                            {isCurrent && <Check size={13} color="#34d399" />}
                          </span>
                          <span className="pop-item-body">
                            <span className="pop-item-title">{sq.name}</span>
                            <span className="pop-item-sub mono">{subParts.join(' · ')}</span>
                          </span>
                        </button>
                        <div className="pop-item-actions">
                          <button
                            type="button"
                            className="pop-mini-btn"
                            onClick={(e) => {
                              e.stopPropagation();
                              startRename(sq.id, sq.name);
                            }}
                            title="Rename queue"
                            aria-label={`Rename ${sq.name}`}
                          >
                            <Pencil size={11} />
                          </button>
                          <button
                            type="button"
                            className="pop-mini-btn danger"
                            onClick={(e) => {
                              e.stopPropagation();
                              onDeleteQueue(sq.id);
                              if (isCurrent) queuePop.close();
                            }}
                            title="Remove saved queue list (keeps video files untouched)"
                            aria-label={`Delete queue ${sq.name}`}
                          >
                            <Trash2 size={11} />
                          </button>
                        </div>
                      </div>
                    );
                  };

                  return (
                    <>
                      {activeQueues.length > 0 && (
                        <div className="pop-list">{activeQueues.map(renderPopRow)}</div>
                      )}
                      {completedQueues.length > 0 && (
                        <>
                          {activeQueues.length > 0 && <hr className="pop-sep" aria-hidden="true" />}
                          <div className="pop-disclosure-row">
                            <button
                              type="button"
                              className="pop-disclosure-btn"
                              aria-expanded={completedOpen}
                              onClick={() => setCompletedOpen((v) => !v)}
                            >
                              <ChevronRight
                                size={11}
                                className={`disclosure-caret ${completedOpen ? 'rot' : ''}`}
                              />
                              <span>Completed ({completedQueues.length})</span>
                            </button>
                            <button
                              type="button"
                              className="pop-clear-link"
                              onClick={() => {
                                onClearCompletedQueues();
                                if (completedQueues.some((q) => q.id === queue.activeQueueId)) {
                                  queuePop.close();
                                }
                              }}
                              title="Remove all completed queue lists (keeps video files untouched)"
                            >
                              Clear
                            </button>
                          </div>
                          {completedOpen && (
                            <div className="pop-list">{completedQueues.map(renderPopRow)}</div>
                          )}
                        </>
                      )}
                    </>
                  );
                })()}

                <hr className="pop-sep" aria-hidden="true" />
                <button
                  type="button"
                  className="pop-item accent"
                  onClick={() => {
                    onNewQueue();
                    queuePop.close();
                  }}
                >
                  <span className="pop-check" aria-hidden="true">
                    <Plus size={13} />
                  </span>
                  <span className="pop-item-body">
                    <span className="pop-item-title">New Queue</span>
                    <span className="pop-item-sub">Opens Drop Box · keeps current queue saved</span>
                  </span>
                </button>
              </div>
            </div>

            {!queue.running && (
              <button
                type="button"
                className="btn btn-xs btn-ghost queue-new-btn"
                onClick={onNewQueue}
                title="New queue — opens empty Drop Box while keeping this queue saved"
                aria-label="Start new queue"
              >
                <Plus size={13} />
              </button>
            )}
          </div>

          <span className="badge">{formatBytes(queue.totalInputBytes)}</span>
          {queue.probingRemaining > 0 && (
            <span className="badge cyan" title="Inspecting video metadata in background">
              <span className="dot live" />
              <span>Scanning {queue.probingRemaining.toLocaleString()} left</span>
            </span>
          )}
          {queue.doneCount > 0 && (
            <button
              type="button"
              className={`badge green badge-btn ${statusFilter === 'done' ? 'active' : ''}`}
              aria-pressed={statusFilter === 'done'}
              onClick={() => toggleStatusFilter('done')}
              title={
                statusFilter === 'done'
                  ? 'Showing completed videos only — click to show all'
                  : 'Click to filter completed videos'
              }
            >
              <span>
                {queue.doneCount} done
                {queue.totalSavedBytes > 0 ? ` · −${formatBytes(queue.totalSavedBytes)}` : ''}
              </span>
              {statusFilter === 'done' && <X size={10} />}
            </button>
          )}
          {queue.skippedCount > 0 && (
            <button
              type="button"
              className={`badge amber badge-btn ${statusFilter === 'skipped' ? 'active' : ''}`}
              aria-pressed={statusFilter === 'skipped'}
              onClick={() => toggleStatusFilter('skipped')}
              title={
                statusFilter === 'skipped'
                  ? 'Showing skipped videos only — click to show all'
                  : 'Click to filter skipped videos'
              }
            >
              <span>{queue.skippedCount} skipped</span>
              {statusFilter === 'skipped' && <X size={10} />}
            </button>
          )}
          {queue.errorCount > 0 && (
            <button
              type="button"
              className={`badge rose badge-btn ${statusFilter === 'error' ? 'active' : ''}`}
              aria-pressed={statusFilter === 'error'}
              onClick={() => toggleStatusFilter('error')}
              title={
                statusFilter === 'error'
                  ? 'Showing failed videos only — click to show all'
                  : 'Click to filter failed videos'
              }
            >
              <span>{queue.errorCount} failed</span>
              {statusFilter === 'error' && <X size={10} />}
            </button>
          )}
        </div>

        <div className="queue-head-actions">
          {searchOpen ? (
            <div className="q-search-box">
              <Search size={11} className="q-search-ico" />
              <input
                ref={searchInputRef}
                className="q-search-input"
                value={searchQuery}
                placeholder="Filter name, folder, codec…"
                onChange={(e) => setSearchQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') {
                    setSearchQuery('');
                    setSearchOpen(false);
                  }
                }}
              />
              <button
                type="button"
                className="q-search-clear"
                onClick={() => {
                  setSearchQuery('');
                  setSearchOpen(false);
                }}
                aria-label="Close filter"
              >
                <X size={11} />
              </button>
            </div>
          ) : (
            queue.totalCount >= 8 && (
              <button
                type="button"
                className="btn btn-xs btn-ghost"
                onClick={() => {
                  setSearchOpen(true);
                  window.setTimeout(() => searchInputRef.current?.focus(), 20);
                }}
                title="Filter queue items by name, folder, or codec"
                aria-label="Filter queue"
              >
                <Search size={12} />
              </button>
            )
          )}

          {/* Sort dropdown */}
          <div className="popover-wrap">
            <button
              ref={sortPop.triggerRef}
              id={sortPop.triggerId}
              type="button"
              popoverTarget={sortPop.popoverId}
              className={`btn btn-xs ${isCustomSort ? 'btn-accent-soft' : 'btn-ghost'} ${sortPop.open ? 'open' : ''}`}
              style={sortPop.triggerStyle}
              aria-expanded={sortPop.open}
              aria-controls={sortPop.popoverId}
              title={`Queue priority order: ${currentSortMeta.label} (saved with queue · resets on Clear All · completed items untouched)`}
            >
              <ArrowUpDown size={11} />
              <span>{isCustomSort ? currentSortMeta.shortLabel : 'Sort'}</span>
            </button>

            <div
              ref={sortPop.popoverRef}
              id={sortPop.popoverId}
              popover="auto"
              className={`pop-panel sort-pop ${sortPop.alignClass}`}
              style={sortPop.popoverStyle}
              aria-labelledby={sortPop.triggerId}
            >
              <div className="pop-section-row">
                <span className="pop-section-label" style={{ padding: 0 }}>
                  Queue Order
                </span>
                <span className="pop-session-note" title="Persisted with this queue and reset to Default when cleared. Completed videos are never reordered.">
                  Saved with queue
                </span>
              </div>

              <div className="pop-list">
                {SORT_OPTIONS.filter((s) => s.group === 'default').map((s) => (
                  <button
                    key={s.id}
                    type="button"
                    className={`pop-item ${queue.sortMode === s.id ? 'selected' : ''}`}
                    onClick={() => handleSelectSort(s.id)}
                  >
                    <span className="pop-check" aria-hidden="true">
                      {queue.sortMode === s.id && <Check size={13} color="#34d399" />}
                    </span>
                    <span className="pop-item-body">
                      <span className="pop-item-title">{s.label}</span>
                      <span className="pop-item-sub">{s.desc}</span>
                    </span>
                  </button>
                ))}
              </div>

              <hr className="pop-sep" aria-hidden="true" />
              <div className="pop-section-label">
                <Sparkles size={10} style={{ display: 'inline', marginRight: 5, verticalAlign: -1 }} />
                Smart Compression Priority
              </div>
              <div className="pop-list">
                {SORT_OPTIONS.filter((s) => s.group === 'smart').map((s) => (
                  <button
                    key={s.id}
                    type="button"
                    className={`pop-item ${queue.sortMode === s.id ? 'selected' : ''}`}
                    onClick={() => handleSelectSort(s.id)}
                  >
                    <span className="pop-check" aria-hidden="true">
                      {queue.sortMode === s.id && <Check size={13} color="#34d399" />}
                    </span>
                    <span className="pop-item-body">
                      <span className="pop-item-title">{s.label}</span>
                      <span className="pop-item-sub">{s.desc}</span>
                    </span>
                  </button>
                ))}
              </div>

              <hr className="pop-sep" aria-hidden="true" />
              <div className="pop-section-label">Attributes</div>
              <div className="pop-list">
                {SORT_OPTIONS.filter((s) => s.group === 'attribute').map((s) => (
                  <button
                    key={s.id}
                    type="button"
                    className={`pop-item compact ${queue.sortMode === s.id ? 'selected' : ''}`}
                    onClick={() => handleSelectSort(s.id)}
                  >
                    <span className="pop-check" aria-hidden="true">
                      {queue.sortMode === s.id && <Check size={13} color="#34d399" />}
                    </span>
                    <span className="pop-item-title">{s.label}</span>
                  </button>
                ))}
              </div>
            </div>
          </div>

          {queue.running && (
            <button type="button" className="btn btn-xs btn-ghost" onClick={onAddFiles}>
              + Add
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

          {/* 3-dot List View Customization menu */}
          <div className="popover-wrap">
            <button
              ref={viewPop.triggerRef}
              id={viewPop.triggerId}
              type="button"
              popoverTarget={viewPop.popoverId}
              className={`btn btn-xs btn-ghost q-more-btn ${viewPop.open ? 'open' : ''}`}
              style={viewPop.triggerStyle}
              aria-expanded={viewPop.open}
              aria-controls={viewPop.popoverId}
              title="Customize list appearance & queue tools"
              aria-label="List view options"
            >
              <MoreVertical size={13} />
            </button>

            <div
              ref={viewPop.popoverRef}
              id={viewPop.popoverId}
              popover="auto"
              className={`pop-panel view-pop ${viewPop.alignClass}`}
              style={viewPop.popoverStyle}
              aria-labelledby={viewPop.triggerId}
            >
              <div className="pop-section-label">Row Height</div>
              <div className="density-seg" role="group" aria-label="Row height">
                {(
                  [
                    ['compact', 'Compact'],
                    ['normal', 'Normal'],
                    ['tall', 'Tall'],
                    ['xl', 'XL'],
                  ] as const
                ).map(([val, label]) => (
                  <button
                    key={val}
                    type="button"
                    className={`density-btn ${listView.density === val ? 'active' : ''}`}
                    aria-pressed={listView.density === val}
                    onClick={() => onChangeListView({ density: val })}
                  >
                    {label}
                  </button>
                ))}
              </div>

              <hr className="pop-sep" aria-hidden="true" />
              <div className="pop-section-label">Display</div>
              <div className="pop-list">
                <button
                  type="button"
                  className="pop-toggle-item"
                  aria-pressed={listView.showThumbnails}
                  onClick={() => onChangeListView({ showThumbnails: !listView.showThumbnails })}
                >
                  <span>Show Thumbnails</span>
                  <span className={`mini-switch ${listView.showThumbnails ? 'on' : ''}`} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="pop-toggle-item"
                  aria-pressed={listView.showFolderPath}
                  onClick={() => onChangeListView({ showFolderPath: !listView.showFolderPath })}
                >
                  <span>Show Folder Path</span>
                  <span className={`mini-switch ${listView.showFolderPath ? 'on' : ''}`} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="pop-toggle-item"
                  aria-pressed={listView.showEfficiency}
                  onClick={() => onChangeListView({ showEfficiency: !listView.showEfficiency })}
                >
                  <span>Bitrate &amp; Est. Savings</span>
                  <span className={`mini-switch ${listView.showEfficiency ? 'on' : ''}`} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="pop-toggle-item"
                  aria-pressed={listView.showActiveThumb}
                  onClick={() => onChangeListView({ showActiveThumb: !listView.showActiveThumb })}
                >
                  <span>Active Worker Preview</span>
                  <span className={`mini-switch ${listView.showActiveThumb ? 'on' : ''}`} aria-hidden="true" />
                </button>
              </div>

              <hr className="pop-sep" aria-hidden="true" />
              <div className="pop-section-label">Queue Utilities</div>
              <div className="pop-list">
                {queue.activeSourceFolders.length > 0 && (
                  <button
                    type="button"
                    className="pop-item compact"
                    onClick={() => {
                      onRescanFolders();
                      viewPop.close();
                    }}
                    title={`Scan ${queue.activeSourceFolders.join(', ')} for new videos, auto-relink renamed/moved files, and prune deleted queued entries`}
                  >
                    <span className="pop-check" aria-hidden="true">
                      <RefreshCw size={12} />
                    </span>
                    <span className="pop-item-title">Rescan &amp; Sync Folder</span>
                  </button>
                )}
                <button
                  type="button"
                  className="pop-item compact"
                  disabled={alreadyAv1QueuedCount === 0}
                  onClick={() => {
                    onRemoveAlreadyAv1();
                    viewPop.close();
                  }}
                >
                  <span className="pop-check" aria-hidden="true">
                    <SkipForward size={12} />
                  </span>
                  <span className="pop-item-title">
                    Remove Already-AV1 ({alreadyAv1QueuedCount})
                  </span>
                </button>
                <button
                  type="button"
                  className="pop-item compact"
                  onClick={() => {
                    onClearThumbCache();
                    viewPop.close();
                  }}
                >
                  <span className="pop-check" aria-hidden="true">
                    <Trash2 size={12} />
                  </span>
                  <span className="pop-item-title">Clear Thumbnail Cache</span>
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>

      <div
        ref={scrollerRef}
        className="queue-list scroller"
        onScroll={handleScroll}
      >
        {filteredItems.length === 0 ? (
          <div className="q-empty-filter">
            {searchQuery.trim()
              ? `No ${statusFilter === 'all' ? 'queue' : statusFilter} items match “${searchQuery}”`
              : `No ${statusFilter} items in queue`}
          </div>
        ) : (
          <div style={{ height: totalListHeight, position: 'relative', flexShrink: 0 }}>
            <div style={{ transform: `translateY(${startIndex * rowHeight}px)` }}>
              {visibleItems.map((item) => (
                <QueueRow
                  key={item.id}
                  item={item}
                  config={config}
                  sortMode={queue.sortMode}
                  listView={listView}
                  thumbEpoch={thumbEpoch}
                  rowHeight={rowHeight}
                  onRemove={onRemove}
                  onRequeue={onRequeue}
                  onReveal={onReveal}
                  onPlay={onPlay}
                />
              ))}
            </div>
          </div>
        )}
      </div>
    </section>
  );
}
