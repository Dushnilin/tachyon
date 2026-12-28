export const PRIORITY_PROBE_TIMEOUT_MS = 2000;
export const PRIORITY_PROBE_CONCURRENCY = 8;

const FLAG_PAIR_RE = /[\u{1F1E6}-\u{1F1FF}]{2}/gu;

export function normalizePriorityLabel(text: string): string {
  return String(text || '')
    .replace(FLAG_PAIR_RE, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .toLowerCase();
}

/**
 * Formats the level badge for a Priority member row.
 * When a level corresponds to a single server whose name equals the node title
 * (ignoring country flags and repeated whitespace), renders `[#N]` instead of
 * duplicating the node name before itself.
 */
export function resolvePriorityLevelBadge(
  member: {
    levelName?: string;
    levelIndex?: number;
    displayName?: string;
  },
  displayTitle?: string,
): string {
  const rawLevel = String(member.levelName || '').trim();
  if (!rawLevel) return '';

  const normLevel = normalizePriorityLabel(rawLevel);
  if (!normLevel) return '';

  const normNode = normalizePriorityLabel(member.displayName || '');
  const normTitle = normalizePriorityLabel(displayTitle || '');

  if (normLevel === normNode || (normTitle && normLevel === normTitle)) {
    const levelNumber =
      typeof member.levelIndex === 'number' && Number.isFinite(member.levelIndex)
        ? Math.max(0, Math.floor(member.levelIndex)) + 1
        : 1;
    return `[#${levelNumber}]`;
  }

  return `[${rawLevel}]`;
}

/**
 * Extracts a meaningful failure reason from a probe response, ignoring the
 * generic core delay-test error that names no actual cause.
 */
export function parseFailureReason(data: unknown, fallback?: string): string {
  const generic = 'an error occurred in the delay test';
  if (data && typeof data === 'object') {
    const reason = (data as { reason?: unknown }).reason;
    if (typeof reason === 'string' && reason.trim()) return reason.trim();
    const message = (data as { message?: unknown }).message;
    if (typeof message === 'string' && message.trim()) {
      const trimmed = message.trim();
      if (trimmed.toLowerCase() !== generic) return trimmed;
    }
  }
  const rest = (fallback || '').trim();
  return rest.toLowerCase() === generic ? '' : rest;
}

/**
 * Runs async probe work over `items` with a bounded worker pool so the core
 * is never flooded with unbounded concurrent requests.
 */
export async function probeWithConcurrency<T, R>(
  items: readonly T[],
  concurrency: number,
  worker: (item: T, index: number) => Promise<R>,
): Promise<R[]> {
  const results = new Array<R>(items.length);
  if (items.length === 0) return results;
  const poolSize = Math.max(1, Math.min(concurrency, items.length));
  let cursor = 0;

  const runWorker = async () => {
    while (cursor < items.length) {
      const idx = cursor++;
      results[idx] = await worker(items[idx], idx);
    }
  };

  await Promise.all(Array.from({ length: poolSize }, runWorker));
  return results;
}
