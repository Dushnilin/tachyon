import { describe, expect, it } from 'vitest';
import {
  buildSparklinePath,
  formatBytes,
  formatSpeed,
  pushRing,
} from './formatters';

describe('monitoring formatters', () => {
  it('formats bytes and speeds', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(1536)).toBe('1.5 KB');
    expect(formatBytes(10 * 1024 * 1024)).toBe('10 MB');
    expect(formatSpeed(2048)).toBe('2.0 KB/s');
  });

  it('bounds ring buffers and builds SVG sparkline paths', () => {
    const ring = pushRing([1, 2, 3], 4, 3);
    expect(ring).toEqual([2, 3, 4]);
    const path = buildSparklinePath([0, 50, 100], 100, 40);
    expect(path.startsWith('M0.0,')).toBe(true);
    expect(path.includes('L50.0,')).toBe(true);
    expect(path.includes('L100.0,')).toBe(true);
    expect(buildSparklinePath([], 100, 40)).toBe('');
  });
});
