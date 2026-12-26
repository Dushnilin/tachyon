// @ts-nocheck
/* eslint-disable */
export interface SmartDetectDomainEntry {
  domain: string;
  section: string;
  sectionLabel: string;
}

export interface SmartDetectSectionSummary {
  section: string;
  label: string;
  count: number;
}

export interface SmartDetectFilterOptions {
  section?: string;
  query?: string;
}

export const SMART_DETECT_AUTO_COLLAPSE_THRESHOLD = 12;
export const SMART_DETECT_RENDER_LIMIT = 200;

function normalizeDomainValues(raw: unknown): string[] {
  if (Array.isArray(raw)) {
    const out: string[] = [];
    for (const item of raw) {
      if (typeof item === 'string') {
        for (const token of item.split(/[\s,]+/)) {
          const trimmed = token.trim();
          if (trimmed) out.push(trimmed);
        }
      }
    }
    return out;
  }
  if (typeof raw === 'string') {
    return raw
      .split(/[\s,]+/)
      .map((token) => token.trim())
      .filter(Boolean);
  }
  return [];
}

export function collectSmartDetectDomains(
  sections: Array<Record<string, unknown>>,
): SmartDetectDomainEntry[] {
  if (!Array.isArray(sections) || sections.length === 0) return [];

  const entries: SmartDetectDomainEntry[] = [];
  const seen = new Set<string>();

  for (const s of sections) {
    if (!s || typeof s !== 'object') continue;
    const sectionName = typeof s['.name'] === 'string' ? s['.name'].trim() : '';
    if (!sectionName) continue;

    const rawLabel = typeof s.label === 'string' ? s.label.trim() : '';
    const sectionLabel =
      rawLabel && rawLabel !== sectionName ? rawLabel : sectionName;

    for (const domain of normalizeDomainValues(s.user_domains)) {
      const dedupKey = `${sectionName}\u0000${domain.toLowerCase()}`;
      if (seen.has(dedupKey)) continue;
      seen.add(dedupKey);
      entries.push({
        domain,
        section: sectionName,
        sectionLabel,
      });
    }
  }

  return entries;
}

export function summarizeSmartDetectSections(
  entries: SmartDetectDomainEntry[],
): SmartDetectSectionSummary[] {
  const bySection = new Map<string, SmartDetectSectionSummary>();
  for (const entry of entries) {
    const existing = bySection.get(entry.section);
    if (existing) {
      existing.count += 1;
    } else {
      bySection.set(entry.section, {
        section: entry.section,
        label: entry.sectionLabel,
        count: 1,
      });
    }
  }
  return Array.from(bySection.values());
}

export function filterSmartDetectDomains(
  entries: SmartDetectDomainEntry[],
  opts: SmartDetectFilterOptions = {},
): SmartDetectDomainEntry[] {
  const targetSection =
    opts.section && opts.section !== '__all__' ? opts.section : null;
  const query = (opts.query || '').trim().toLowerCase();

  return entries.filter((entry) => {
    if (targetSection && entry.section !== targetSection) {
      return false;
    }
    if (!query) {
      return true;
    }
    if (entry.domain.toLowerCase().includes(query)) {
      return true;
    }
    if (!targetSection) {
      return (
        entry.section.toLowerCase().includes(query) ||
        entry.sectionLabel.toLowerCase().includes(query)
      );
    }
    return false;
  });
}
