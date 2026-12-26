// @ts-nocheck
/* eslint-disable */
/**
 * Formats a UTC snapshot stamp (`YYYYMMDD-HHMMSS`) or unix timestamp (`createdAtUnix`)
 * in local time with an explicit UTC offset label.
 */
export function formatSnapshotStamp(
  stamp: string,
  createdAtUnix?: number,
): string {
  let dt: Date | null = null;
  if (
    typeof createdAtUnix === 'number' &&
    Number.isFinite(createdAtUnix) &&
    createdAtUnix > 0
  ) {
    dt = new Date(createdAtUnix * 1000);
  }
  if (!dt || Number.isNaN(dt.getTime())) {
    if (!stamp) return '';
    const match = String(stamp).match(
      /^(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})$/,
    );
    if (!match) return stamp;

    dt = new Date(
      Date.UTC(
        Number(match[1]),
        Number(match[2]) - 1,
        Number(match[3]),
        Number(match[4]),
        Number(match[5]),
        Number(match[6]),
      ),
    );
  }
  if (Number.isNaN(dt.getTime())) return stamp || '';

  const pad = (n: number): string => String(n).padStart(2, '0');
  const y = dt.getFullYear();
  const mo = pad(dt.getMonth() + 1);
  const d = pad(dt.getDate());
  const hh = pad(dt.getHours());
  const mm = pad(dt.getMinutes());

  const offsetMin = -dt.getTimezoneOffset();
  let tzLabel = 'UTC';
  if (offsetMin !== 0) {
    const sign = offsetMin > 0 ? '+' : '-';
    const abs = Math.abs(offsetMin);
    const oh = Math.floor(abs / 60);
    const om = abs % 60;
    tzLabel = om === 0 ? `UTC${sign}${oh}` : `UTC${sign}${oh}:${pad(om)}`;
  }

  return `${y}-${mo}-${d} ${hh}:${mm} (${tzLabel})`;
}
