import { describe, expect, it } from 'vitest';
import {
  FALLBACK_SERVICE_CATALOG,
  WARP_AUTO_AWG20_DEFAULTS,
  WARP_AUTO_AWG31_DEFAULTS,
  WARP_AUTO_DEFAULT_AWG_I1,
  WARP_AUTO_DEFAULT_MASQUE_SNI,
  WARP_AUTO_OVERRIDE_OPTION_KEYS,
  type WarpAutoSlotStatus,
  buildDeployPayload,
  classifyServiceBadge,
  filterServiceCatalog,
  formatServiceCsv,
  formatWarpAutoAwgDefaultsSummary,
  formatWarpAutoErrorBanner,
  getWarpAutoAwgPlaceholders,
  getWarpAutoTransportVisibility,
  normalizeWarpAutoProtocol,
  parseServiceCsv,
  summarizePoolServiceMatches,
  validateWarpAutoAwgHInput,
  validateWarpAutoHostname,
  validateWarpAutoOverrideInt,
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

  it('normalizes legacy and modern WARP Auto protocol names consistently', () => {
    expect(normalizeWarpAutoProtocol('')).toBe('auto');
    expect(normalizeWarpAutoProtocol('awg')).toBe('awg31');
    expect(normalizeWarpAutoProtocol('AWG31')).toBe('awg31');
    expect(normalizeWarpAutoProtocol('awg2')).toBe('awg20');
    expect(normalizeWarpAutoProtocol('awg2.0')).toBe('awg20');
    expect(normalizeWarpAutoProtocol('amneziawg20')).toBe('awg20');
    expect(normalizeWarpAutoProtocol('masque-h3')).toBe('masque');
    expect(normalizeWarpAutoProtocol('h2')).toBe('masque-h2');
    expect(normalizeWarpAutoProtocol('wireguard')).toBe('wg');
  });

  it('computes conditional Advanced tab transport visibility across all modes', () => {
    expect(getWarpAutoTransportVisibility('masque')).toEqual({
      protocol: 'masque',
      showMasque: true,
      showAwgBase: false,
      showAwg31: false,
      showDualSeparator: false,
    });
    expect(getWarpAutoTransportVisibility('masque-h2')).toEqual({
      protocol: 'masque-h2',
      showMasque: true,
      showAwgBase: false,
      showAwg31: false,
      showDualSeparator: false,
    });
    expect(getWarpAutoTransportVisibility('awg20')).toEqual({
      protocol: 'awg20',
      showMasque: false,
      showAwgBase: true,
      showAwg31: false,
      showDualSeparator: false,
    });
    expect(getWarpAutoTransportVisibility('awg31')).toEqual({
      protocol: 'awg31',
      showMasque: false,
      showAwgBase: true,
      showAwg31: true,
      showDualSeparator: false,
    });
    expect(getWarpAutoTransportVisibility('auto')).toEqual({
      protocol: 'auto',
      showMasque: true,
      showAwgBase: true,
      showAwg31: true,
      showDualSeparator: true,
    });
    expect(getWarpAutoTransportVisibility('wg')).toEqual({
      protocol: 'wg',
      showMasque: false,
      showAwgBase: false,
      showAwg31: false,
      showDualSeparator: false,
    });
  });

  it('exposes upstream AWG 2.0 / 3.1 presets and summaries matching Rust core defaults', () => {
    expect(WARP_AUTO_OVERRIDE_OPTION_KEYS).toHaveLength(21);
    expect(WARP_AUTO_DEFAULT_MASQUE_SNI).toBe(
      'consumer-masque.cloudflareclient.com',
    );
    expect(WARP_AUTO_DEFAULT_AWG_I1).toBe(
      '<r 2><b 0x858000010001000000000669636c6f756403636f6d0000010001c00c000100010000105a00044d583737>',
    );
    expect(getWarpAutoAwgPlaceholders('awg20')).toEqual(
      WARP_AUTO_AWG20_DEFAULTS,
    );
    expect(getWarpAutoAwgPlaceholders('awg31')).toEqual(
      WARP_AUTO_AWG31_DEFAULTS,
    );
    expect(getWarpAutoAwgPlaceholders('auto').jc).toBe('16');
    expect(getWarpAutoAwgPlaceholders('awg20').jc).toBe('4');
    expect(getWarpAutoAwgPlaceholders('awg20').jmax).toBe('70');
    expect(getWarpAutoAwgPlaceholders('awg31').jmax).toBe('120');
    expect(formatWarpAutoAwgDefaultsSummary('awg20')).toContain('Jc 4');
    expect(formatWarpAutoAwgDefaultsSummary('awg31')).toContain('Jc 16');
  });

  it('validates optional integer, H1-H4 range, and MASQUE SNI inputs while allowing empty defaults', () => {
    expect(validateWarpAutoOverrideInt('', 0, 128)).toBe(true);
    expect(validateWarpAutoOverrideInt('0', 0, 128)).toBe(true);
    expect(validateWarpAutoOverrideInt('128', 0, 128)).toBe(true);
    expect(validateWarpAutoOverrideInt('129', 0, 128)).toBe(false);
    expect(validateWarpAutoOverrideInt('abc', 0, 128)).toBe(false);

    expect(validateWarpAutoAwgHInput('')).toBe(true);
    expect(validateWarpAutoAwgHInput('1')).toBe(true);
    expect(validateWarpAutoAwgHInput('100-200')).toBe(true);
    expect(validateWarpAutoAwgHInput('0')).toBe(false);
    expect(validateWarpAutoAwgHInput('200-100')).toBe(false);
    expect(validateWarpAutoAwgHInput('not-a-num')).toBe(false);

    expect(validateWarpAutoHostname('')).toBe(true);
    expect(
      validateWarpAutoHostname('consumer-masque.cloudflareclient.com'),
    ).toBe(true);
    expect(validateWarpAutoHostname('bad host')).toBe(false);
    expect(validateWarpAutoHostname('singlelabel')).toBe(false);
  });
});
