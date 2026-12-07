import { describe, expect, it } from 'vitest';
import {
  buildStreamWebUrl,
  formatStreamCacheSize,
  normalizeStreamPortInput,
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

  it('summarizes running, stopped, and missing states in RU and EN', () => {
    const running = summarizeStreamStatus(
      {
        available: true,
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

    const missing = summarizeStreamStatus(
      { available: true, installed: false, running: false, port: 8090 },
      false,
    );
    expect(missing.stateKind).toBe('missing');
    expect(missing.badgeLabel).toBe('Package not installed');

    const missingInit = summarizeStreamStatus(
      {
        available: true,
        installed: false,
        running: false,
        port: 8090,
        binary_path: '/usr/bin/tachyon-stream',
        init_script: null,
      },
      false,
    );
    expect(missingInit.stateKind).toBe('missing');
    expect(missingInit.detailLine).toContain('service init script is missing');

    const stopped = summarizeStreamStatus(
      {
        available: true,
        installed: true,
        running: false,
        port: 8090,
        binary_path: '/opt/bin/tachyon-stream',
      },
      false,
    );
    expect(stopped.stateKind).toBe('stopped');
    expect(stopped.detailLine).toContain('/opt/bin/tachyon-stream');
  });
});
