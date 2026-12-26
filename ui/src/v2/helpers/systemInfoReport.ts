// @ts-nocheck
/* eslint-disable */
export interface SystemInfoReportItem {
  key: string;
  value?: string;
  subvalue?: string;
  tag?: {
    label: string;
  };
}

export function formatSystemInfoReport(
  items: readonly SystemInfoReportItem[],
): string {
  const lines: string[] = [];
  for (const item of items) {
    const key = String(item.key || '').trim();
    const val = String(item.value || '').trim();
    const tagLabel = String(item.tag?.label || '').trim();
    const sub = String(item.subvalue || '').trim();
    if (!key) continue;

    const parts: string[] = [];
    if (val) parts.push(val);
    if (tagLabel) parts.push(`(${tagLabel})`);
    if (sub) parts.push(`[${sub}]`);
    if (parts.length === 0) continue;

    lines.push(`${key}: ${parts.join(' ')}`);
  }
  return lines.join('\n');
}
