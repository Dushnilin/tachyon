import { describe, expect, it } from 'vitest';
import { formatSnapshotStamp } from '../formatSnapshotStamp';

describe('formatSnapshotStamp', () => {
  it('returns empty string for empty input and passes unknown stamps through', () => {
    expect(formatSnapshotStamp('')).toBe('');
    expect(formatSnapshotStamp('custom-backup')).toBe('custom-backup');
  });

  it('converts YYYYMMDD-HHMMSS from UTC to local time with explicit UTC offset label', () => {
    const stamp = '20261203-141906';
    const dt = new Date(Date.UTC(2026, 11, 3, 14, 19, 6));
    const pad = (n: number) => String(n).padStart(2, '0');
    const offsetMin = -dt.getTimezoneOffset();
    const expectedTz =
      offsetMin === 0
        ? 'UTC'
        : `UTC${offsetMin > 0 ? '+' : '-'}${Math.floor(Math.abs(offsetMin) / 60)}${Math.abs(offsetMin) % 60 ? ':' + pad(Math.abs(offsetMin) % 60) : ''}`;
    const expected = `${dt.getFullYear()}-${pad(dt.getMonth() + 1)}-${pad(dt.getDate())} ${pad(dt.getHours())}:${pad(dt.getMinutes())} (${expectedTz})`;

    expect(formatSnapshotStamp(stamp)).toBe(expected);
  });

  it('formats fractional hour timezones with minutes (e.g. UTC+5:30)', () => {
    const orig = Date.prototype.getTimezoneOffset;
    Date.prototype.getTimezoneOffset = () => -330;
    try {
      const out = formatSnapshotStamp('20261203-141906');
      expect(out).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2} \(UTC\+5:30\)$/);
    } finally {
      Date.prototype.getTimezoneOffset = orig;
    }
  });

  it('prefers explicit createdAtUnix when provided', () => {
    const unixSec = Math.floor(Date.UTC(2026, 11, 3, 14, 19, 6) / 1000);
    expect(formatSnapshotStamp('custom-or-local-stamp', unixSec)).toBe(
      formatSnapshotStamp('20261203-141906'),
    );
  });
});
