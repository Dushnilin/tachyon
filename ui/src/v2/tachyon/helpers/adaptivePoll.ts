// @ts-nocheck
/* eslint-disable */
// A poll that costs the router real work (a spawn plus a store load) has to
// slow itself down instead of keeping a fixed cadence while the box is
// already saturated. Past the threshold the next delay doubles with the
// measured duration, capped so a widget never goes stale for long.
export const SLOW_POLL_THRESHOLD_MS = 500;
const SLOW_POLL_MAX_DELAY_MS = 15_000;

export function nextPollDelayMs(
  lastDurationMs: number,
  baseDelayMs: number,
): number {
  if (
    !Number.isFinite(lastDurationMs) ||
    lastDurationMs <= SLOW_POLL_THRESHOLD_MS
  ) {
    return baseDelayMs;
  }
  return Math.min(
    SLOW_POLL_MAX_DELAY_MS,
    Math.max(baseDelayMs * 2, Math.ceil(lastDurationMs * 2)),
  );
}
