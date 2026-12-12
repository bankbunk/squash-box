import { bridge } from './bridge';

const MAX_MEMORY_ENTRIES = 360;
const MAX_CONCURRENT_IPC = 4;

const memoryLru = new Map<string, string | null>();
const inflight = new Map<string, Array<(url: string | null) => void>>();

interface PendingJob {
  key: string;
  itemId: string;
  cb: (url: string | null) => void;
  cancelled: boolean;
}

const pendingStack: PendingJob[] = [];
let activeCount = 0;
let cacheEpoch = 0;

function touchLru(key: string, val: string | null) {
  if (memoryLru.has(key)) {
    memoryLru.delete(key);
  }
  memoryLru.set(key, val);
  if (memoryLru.size > MAX_MEMORY_ENTRIES) {
    const oldest = memoryLru.keys().next().value;
    if (oldest !== undefined) memoryLru.delete(oldest);
  }
}

function pumpQueue() {
  while (activeCount < MAX_CONCURRENT_IPC && pendingStack.length > 0) {
    // LIFO: prioritize the rows currently visible on screen after fast scrolling
    const job = pendingStack.pop()!;
    if (job.cancelled) continue;

    if (memoryLru.has(job.key)) {
      job.cb(memoryLru.get(job.key) ?? null);
      continue;
    }

    const existingWaiters = inflight.get(job.key);
    if (existingWaiters) {
      existingWaiters.push(job.cb);
      continue;
    }

    const waiters = [job.cb];
    inflight.set(job.key, waiters);
    activeCount += 1;
    const reqEpoch = cacheEpoch;

    bridge
      .getThumbnail(job.itemId)
      .then((url) => {
        if (reqEpoch !== cacheEpoch) return;
        touchLru(job.key, url);
        const list = inflight.get(job.key);
        inflight.delete(job.key);
        if (list) {
          for (const fn of list) fn(url);
        }
      })
      .catch(() => {
        if (reqEpoch !== cacheEpoch) return;
        touchLru(job.key, null);
        const list = inflight.get(job.key);
        inflight.delete(job.key);
        if (list) {
          for (const fn of list) fn(null);
        }
      })
      .finally(() => {
        activeCount = Math.max(0, activeCount - 1);
        pumpQueue();
      });
  }
}

export function getCachedThumb(key: string): string | null | undefined {
  if (!memoryLru.has(key)) return undefined;
  const val = memoryLru.get(key) ?? null;
  // Refresh recency
  memoryLru.delete(key);
  memoryLru.set(key, val);
  return val;
}

/**
 * Queues a thumbnail fetch for a visible row and returns a cancellation callback
 * called if the virtualized row unmounts before the request starts.
 */
export function requestThumb(
  key: string,
  itemId: string,
  cb: (url: string | null) => void,
): () => void {
  const cached = getCachedThumb(key);
  if (cached !== undefined) {
    cb(cached);
    return () => {};
  }

  const job: PendingJob = { key, itemId, cb, cancelled: false };
  pendingStack.push(job);
  pumpQueue();

  return () => {
    job.cancelled = true;
    const waiters = inflight.get(key);
    if (waiters) {
      const idx = waiters.indexOf(cb);
      if (idx >= 0) waiters.splice(idx, 1);
    }
  };
}

export function clearMemoryThumbCache(): number {
  cacheEpoch += 1;
  memoryLru.clear();
  inflight.clear();
  pendingStack.length = 0;
  return cacheEpoch;
}

export function getThumbCacheEpoch(): number {
  return cacheEpoch;
}
