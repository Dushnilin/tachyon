import { describe, expect, it } from 'vitest';
import {
  FALLBACK_SERVICE_CATALOG,
  type WarpAutoSlotStatus,
  buildDeployPayload,
  classifyServiceBadge,
  filterServiceCatalog,
  formatServiceCsv,
  formatWarpAutoErrorBanner,
  parseServiceCsv,
  summarizePoolServiceMatches,
} from '../warpAutoServiceUi';

describe('warpAutoServiceUi helpers', () => {
  it('parses, deduplicates, and formats service CSV cleanly for UCI persistence', () => {
    expect(parseServiceCsv('Telegram, discord; YouTube telegram')).toEqual([
      'telegram',
      'discord',
      'youtube',
    ]);
    expect(formatServiceCsv(['YouTube', 'Telegram', 'youtube'])).toBe(
      'youtube,telegram',
    );
  });

  it('filters catalog entries by search query and distinguishes Generic (limited) TRS badges', () => {
    const items = [
      ...FALLBACK_SERVICE_CATALOG,
      {
        id: 'slack',
        title: 'Slack',
        group: 'apps',
        tier: 'generic_trs_limited',
        confidence: 'limited_generic',
        has_deep_probes: false,
      },
    ];
    expect(filterServiceCatalog(items, 'slk', true)).toHaveLength(0);
    expect(filterServiceCatalog(items, 'slac', true).map((x) => x.id)).toEqual([
      'slack',
    ]);
    expect(filterServiceCatalog(items, 'slac', false)).toHaveLength(0);

    expect(
      classifyServiceBadge({
        service_id: 'telegram',
        status: 'verified_profile',
        profile_tier: 'service_specific_app',
        verification_scope: 'mtproto_multi_dc_and_https',
      }).label,
    ).toBe('Verified');
    expect(
      classifyServiceBadge({
        service_id: 'youtube',
        status: 'verified_profile',
        profile_tier: 'service_specific_app',
        verification_scope: 'infra_and_cdn_only',
      }).label,
    ).toBe('API & CDN (No Playback)');
    expect(
      classifyServiceBadge({
        service_id: 'youtube',
        status: 'verified_profile',
        profile_tier: 'service_specific_app',
        verification_scope: 'url_acquisition_bot_gated',
      }).label,
    ).toBe('API & CDN (No Playback)');
    expect(
      classifyServiceBadge({
        service_id: 'youtube',
        status: 'verified_profile',
        profile_tier: 'service_specific_app',
        verification_scope: 'media_transfer_verified',
      }).label,
    ).toBe('Verified');
    expect(
      classifyServiceBadge({
        service_id: 'discord',
        status: 'verified_profile',
        profile_tier: 'service_specific_app',
        verification_scope: 'app_without_voice',
      }).label,
    ).toBe('App OK (No Voice)');
    expect(
      classifyServiceBadge({
        service_id: 'slack',
        status: 'reachable_generic',
        profile_tier: 'generic_trs_limited',
        confidence: 'limited_generic',
      }).label,
    ).toBe('TRS Generic (Limited)');
    expect(
      classifyServiceBadge({ service_id: 'discord', status: 'partial' }).label,
    ).toBe('Partial');
    expect(
      classifyServiceBadge({
        service_id: 'discord',
        status: 'insufficient_data',
      }).label,
    ).toBe('Insufficient Data');
    expect(
      classifyServiceBadge({ service_id: 'youtube', status: 'not_tested' })
        .label,
    ).toBe('Not Tested');
    expect(
      classifyServiceBadge({ service_id: 'openai', status: 'stale' }).label,
    ).toBe('Stale');
    expect(
      classifyServiceBadge({ service_id: 'openai', status: 'unknown' }).label,
    ).toBe('Unknown');
    expect(
      classifyServiceBadge({ service_id: 'telegram', status: 'failed' }).label,
    ).toBe('Failed');

    const verifiedBadge = classifyServiceBadge({
      service_id: 'telegram',
      status: 'verified_profile',
      profile_tier: 'service_specific_app',
      verification_scope: 'mtproto_multi_dc_and_https',
    });
    expect(verifiedBadge.bg).toContain('var(--success-soft');
    expect(verifiedBadge.fg).toContain('var(--success');
    expect(verifiedBadge.border).toContain('var(--success-border');
  });

  it('summarizes qualified vs partial pool counts dynamically from service_evaluations and legacy flags', () => {
    const slots: WarpAutoSlotStatus[] = [
      {
        slot: 1,
        tag: 'warp-auto-w1-1',
        endpoint: '188.114.96.1:2408',
        health: 'healthy',
        service_and_matched: false,
        service_any_matched: false,
        service_evaluations: {
          telegram: {
            service_id: 'telegram',
            status: 'verified_profile',
            checked_unix: 4000,
          },
          discord: {
            service_id: 'discord',
            status: 'verified_profile',
            checked_unix: 4000,
          },
        },
      },
      {
        slot: 2,
        tag: 'warp-auto-w1-2',
        endpoint: '188.114.97.1:2408',
        health: 'healthy',
        service_and_matched: true,
        service_any_matched: true,
        service_evaluations: {
          telegram: {
            service_id: 'telegram',
            status: 'verified_profile',
            checked_unix: 4000,
          },
          discord: {
            service_id: 'discord',
            status: 'failed',
            checked_unix: 4000,
          },
        },
      },
      {
        slot: 3,
        tag: 'warp-auto-w1-3',
        endpoint: '162.159.198.1:443',
        health: 'healthy',
        service_evaluations: {
          telegram: {
            service_id: 'telegram',
            status: 'verified_profile',
            checked_unix: 100,
          },
        },
      },
    ];
    expect(
      summarizePoolServiceMatches(slots, ['telegram', 'discord'], 'and', 4100),
    ).toEqual({
      qualified: 1,
      partial: 1,
      stale: 1,
      untested: 1,
      total: 3,
    });
    expect(
      summarizePoolServiceMatches(slots, ['telegram', 'discord'], 'any', 4100),
    ).toEqual({
      qualified: 2,
      partial: 0,
      stale: 1,
      untested: 1,
      total: 3,
    });
  });

  it('builds deploy payloads for section and urltest balancer targets', () => {
    expect(
      buildDeployPayload(' wa1 ', 'balancer', ' bal_wa1 ', [1, 2]),
    ).toEqual({
      source_id: 'wa1',
      mode: 'balancer',
      target_id: 'bal_wa1',
      slots: [1, 2],
    });
    expect(buildDeployPayload('wa1', 'section', 'sec_main')).toEqual({
      source_id: 'wa1',
      mode: 'section',
      target_id: 'sec_main',
    });
  });

  it('formats short errors inline and collapses long technical stderr traces safely as text', () => {
    expect(formatWarpAutoErrorBanner('  No healthy endpoints found  ')).toEqual(
      {
        summary: 'No healthy endpoints found',
        details: '',
      },
    );

    const longTrace =
      'Scanner exited non-zero: stderr: exit 28 curl: (28) Operation timed out after 5001 ms\n' +
      'Line2 <img src=x onerror=alert(1)>';
    const res = formatWarpAutoErrorBanner(longTrace);
    expect(res.summary).toBe('Scanner exited non-zero');
    expect(res.details).toContain('Line2 <img src=x onerror=alert(1)>');
  });
});
