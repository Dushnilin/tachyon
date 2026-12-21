import { describe, expect, it } from 'vitest';
import {
  extractRawTvPairingDigits,
  formatPlaybackSeconds,
  formatTvDeviceStatus,
  normalizeTvPairingCode,
  parseChannelWhitelist,
  TV_SKIP_CATEGORIES,
} from '../tvSkipUi';

describe('tvSkipUi helpers', () => {
  it('normalizes TV pairing codes and rejects invalid lengths', () => {
    expect(normalizeTvPairingCode('123-456-789-012')).toBe('123 456 789 012');
    expect(normalizeTvPairingCode('987654321')).toBe('987 654 321');
    expect(extractRawTvPairingDigits('123 456-789 012')).toBe('123456789012');
    expect(normalizeTvPairingCode('12345')).toBeNull();
    expect(normalizeTvPairingCode('1234567890123')).toBeNull();
  });

  it('deduplicates and trims channel whitelist entries case-insensitively', () => {
    expect(
      parseChannelWhitelist(
        '  Linus Tech Tips, \n linus tech tips ; Kurzgesagt , ',
      ),
    ).toEqual(['Linus Tech Tips', 'Kurzgesagt']);
    expect(parseChannelWhitelist('   \n , ; ')).toEqual([]);
  });

  it('formats TV runtime playback status and timer', () => {
    expect(formatPlaybackSeconds(125.9)).toBe('2:05');
    expect(formatPlaybackSeconds(-1)).toBe('0:00');
    expect(
      formatTvDeviceStatus(
        {
          id: 'tv1',
          enabled: true,
          connected: true,
          video_id: 'abc123',
          playback_state: 'playing',
          current_time_secs: 65,
        },
        true,
      ),
    ).toBe('Подключён (playing) · 1:05');
    expect(
      formatTvDeviceStatus(
        {
          id: 'tv2',
          enabled: true,
          ad_playing: true,
          muted_by_us: true,
        },
        false,
      ),
    ).toBe('Ad playing (muted)');
    expect(formatTvDeviceStatus({ id: 'tv3', enabled: false }, true)).toBe(
      'Отключён',
    );
    expect(TV_SKIP_CATEGORIES.map((c) => c.id)).toContain('sponsor');
  });
});
