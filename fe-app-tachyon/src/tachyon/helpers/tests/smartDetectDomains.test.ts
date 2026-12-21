import { describe, expect, it } from 'vitest';
import {
  SMART_DETECT_AUTO_COLLAPSE_THRESHOLD,
  SMART_DETECT_RENDER_LIMIT,
  collectSmartDetectDomains,
  filterSmartDetectDomains,
  summarizeSmartDetectSections,
} from '../smartDetectDomains';

describe('smartDetectDomains helpers', () => {
  it('collects and deduplicates domains from array and string user_domains across sections', () => {
    const entries = collectSmartDetectDomains([
      {
        '.name': 'bypass',
        label: 'ByPass',
        user_domains: [
          'assets1.xboxlive.com',
          'Assets1.xboxlive.com',
          'd1.xboxlive.com d2.xboxlive.com',
        ],
      },
      {
        '.name': 'main',
        label: 'Main',
        user_domains: 'github.com\ndebian.org,  github.com ',
      },
      {
        '.name': 'empty_sec',
        user_domains: [],
      },
    ]);

    expect(entries).toEqual([
      {
        domain: 'assets1.xboxlive.com',
        section: 'bypass',
        sectionLabel: 'ByPass',
      },
      { domain: 'd1.xboxlive.com', section: 'bypass', sectionLabel: 'ByPass' },
      { domain: 'd2.xboxlive.com', section: 'bypass', sectionLabel: 'ByPass' },
      { domain: 'github.com', section: 'main', sectionLabel: 'Main' },
      { domain: 'debian.org', section: 'main', sectionLabel: 'Main' },
    ]);
    expect(SMART_DETECT_AUTO_COLLAPSE_THRESHOLD).toBe(12);
    expect(SMART_DETECT_RENDER_LIMIT).toBe(200);
  });

  it('summarizes counts per section in order', () => {
    const entries = collectSmartDetectDomains([
      {
        '.name': 'ByPass',
        user_domains: ['a.com', 'b.com'],
      },
      {
        '.name': 'main_sec',
        label: 'Main',
        user_domains: ['github.com', 'debian.org', 'example.com'],
      },
    ]);

    expect(summarizeSmartDetectSections(entries)).toEqual([
      { section: 'ByPass', label: 'ByPass', count: 2 },
      { section: 'main_sec', label: 'Main', count: 3 },
    ]);
  });

  it('filters by section, domain query, and section label query', () => {
    const entries = collectSmartDetectDomains([
      {
        '.name': 'bypass',
        label: 'ByPass',
        user_domains: ['assets1.xboxlive.com', 'd1.xboxlive.com'],
      },
      {
        '.name': 'main',
        label: 'Main',
        user_domains: ['github.com', 'xbox.com'],
      },
    ]);

    expect(filterSmartDetectDomains(entries, { section: 'main' })).toEqual([
      { domain: 'github.com', section: 'main', sectionLabel: 'Main' },
      { domain: 'xbox.com', section: 'main', sectionLabel: 'Main' },
    ]);

    expect(
      filterSmartDetectDomains(entries, { section: '__all__', query: 'XBOX' }),
    ).toHaveLength(3);

    expect(
      filterSmartDetectDomains(entries, {
        section: '__all__',
        query: 'bypass',
      }),
    ).toHaveLength(2);

    expect(
      filterSmartDetectDomains(entries, { section: 'main', query: 'git' }),
    ).toEqual([
      { domain: 'github.com', section: 'main', sectionLabel: 'Main' },
    ]);
  });
});
