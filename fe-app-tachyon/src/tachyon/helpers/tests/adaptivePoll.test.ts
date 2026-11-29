import { describe, it, expect } from 'vitest';
import { nextPollDelayMs, SLOW_POLL_THRESHOLD_MS } from '../adaptivePoll';

describe('nextPollDelayMs', () => {
  it('keeps the base cadence for cheap or unknown durations', () => {
    expect(nextPollDelayMs(0, 3000)).toBe(3000);
    expect(nextPollDelayMs(SLOW_POLL_THRESHOLD_MS, 3000)).toBe(3000);
    expect(nextPollDelayMs(NaN, 3000)).toBe(3000);
    expect(nextPollDelayMs(Infinity, 3000)).toBe(3000);
  });

  it('slows down proportionally to a slow call without exceeding the cap', () => {
    expect(nextPollDelayMs(600, 3000)).toBe(6000);
    expect(nextPollDelayMs(4000, 3000)).toBe(8000);
    expect(nextPollDelayMs(60_000, 3000)).toBe(15_000);
  });

  it('never drops below twice the base delay', () => {
    expect(nextPollDelayMs(501, 4000)).toBe(8000);
    expect(nextPollDelayMs(501, 4000)).toBeGreaterThanOrEqual(4000);
  });
});
