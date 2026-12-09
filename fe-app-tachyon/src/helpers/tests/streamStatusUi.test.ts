import { describe, expect, it } from 'vitest';
import {
  buildStreamWebUrl,
  formatStreamCacheSize,
  normalizeStreamPortInput,
  normalizeStreamSettingsInput,
  summarizeStreamStatus,
} from '../streamStatusUi';

describe('streamStatusUi helpers', () => {
  it('validates stream_port numbers in range 1..65535', () => {
    expect(normalizeStreamPortInput('')).toBe(8090);
    expect(normalizeStreamPortInput('8091')).toBe(8091);
    expect(normalizeStreamPortInput(1)).toBe(1);
    expect(normalizeStreamPortInput(65535)).toBe(65535);
    expect(normalizeStreamPortInput(0)).toBeNull();
    expect(normalizeStreamPortInput('70000')).toBeNull();
    expect(normalizeStreamPortInput('abc')).toBeNull();
  });

  it('validates and normalizes stream runtime settings', () => {
    const ok = normalizeStreamSettingsInput(
      {
        port: '8095',
        direct_bypass: true,
        cache_size_mb: '64',
        readahead_pieces: '12',
        connections_limit: '30',
        max_total_peers: '80',
        disconnect_timeout_secs: '60',
        enable_dht: true,
        enable_dlna: true,
        disk_cache_path: ' /mnt/sda1/cache ',
        username: ' admin ',
        password: 'pw',
      },
      true,
    );
    expect(ok.ok).toBe(true);
    if (ok.ok) {
      expect(ok.value.port).toBe(8095);
      expect(ok.value.direct_bypass).toBe(true);
      expect(ok.value.cache_size_mb).toBe(64);
      expect(ok.value.disk_cache_path).toBe('/mnt/sda1/cache');
      expect(ok.value.username).toBe('admin');
    }

    const badCache = normalizeStreamSettingsInput(
      { port: '8090', cache_size_mb: '1024' },
      true,
    );
    expect(badCache.ok).toBe(false);

    const badPort = normalizeStreamSettingsInput({ port: '99999' }, false);
    expect(badPort.ok).toBe(false);
  });

  it('formats byte counters cleanly', () => {
    expect(formatStreamCacheSize(0)).toBe('0 B');
    expect(formatStreamCacheSize(2048)).toBe('2.0 KiB');
    expect(formatStreamCacheSize(16 * 1024 * 1024)).toBe('16.0 MiB');
  });

  it('formats stream URL for IPv4, hostname, and IPv6 hosts', () => {
    expect(buildStreamWebUrl('192.168.1.1', 8090)).toBe(
      'http://192.168.1.1:8090/',
    );
    expect(buildStreamWebUrl('fd00::1', 8095)).toBe('http://[fd00::1]:8095/');
  });

  it('summarizes running, stopped, and unavailable states and button flags', () => {
    const running = summarizeStreamStatus(
      {
        available: true,
        builtin: true,
        installed: true,
        running: true,
        port: 8090,
        version: '0.1.0',
        active_torrents: 2,
        active_peers: 9,
        cached_bytes: 8 * 1024 * 1024,
      },
      true,
      '192.168.1.1',
    );
    expect(running.stateKind).toBe('running');
    expect(running.badgeLabel).toBe('Работает v0.1.0');
    expect(running.detailLine).toContain('Порт 8090');
    expect(running.detailLine).toContain('Кэш в RAM: 8.0 MiB');
    expect(running.showStart).toBe(false);
    expect(running.showRestart).toBe(true);
    expect(running.showStop).toBe(true);
    expect(running.showOpenWeb).toBe(true);
    expect(running.showSettings).toBe(true);

    const stopped = summarizeStreamStatus(
      {
        available: true,
        builtin: true,
        installed: true,
        running: false,
        port: 8090,
        version: '0.1.0',
      },
      true,
    );
    expect(stopped.stateKind).toBe('stopped');
    expect(stopped.badgeLabel).toBe('Выключен');
    expect(stopped.detailLine).toContain('Встроен в Tachyon Full');
    expect(stopped.showStart).toBe(true);
    expect(stopped.showRestart).toBe(false);
    expect(stopped.showStop).toBe(false);
    expect(stopped.showOpenWeb).toBe(false);
    expect(stopped.showSettings).toBe(true);

    const unavailable = summarizeStreamStatus({ available: false }, false);
    expect(unavailable.stateKind).toBe('unavailable');
    expect(unavailable.showStart).toBe(false);
    expect(unavailable.showSettings).toBe(false);
  });
});
