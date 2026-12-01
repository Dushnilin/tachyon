import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  executeShellCommand: vi.fn(),
}));

vi.mock('../../../../helpers', () => ({
  executeShellCommand: mocks.executeShellCommand,
}));

import { TachyonShellMethods } from '../index';

describe('TachyonShellMethods logs fallback', () => {
  beforeEach(() => {
    mocks.executeShellCommand.mockReset();
    mocks.executeShellCommand.mockResolvedValue({
      stdout: '',
      stderr: 'method not available',
      code: 1,
    });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('opens logs from tachyon-core.log when the panel method fails without a core', async () => {
    const readPaths: string[] = [];
    vi.stubGlobal('fs', {
      read: vi.fn(async (path: string) => {
        readPaths.push(path);
        if (path === '/tmp/tachyon-core/tachyon-core.log') {
          return 'core line one\ncore line two\n';
        }
        throw new Error('ENOENT');
      }),
    });

    const res = await TachyonShellMethods.checkLogs();

    expect(res.success).toBe(true);
    expect(String((res as { data?: unknown }).data)).toContain('core line one');
    expect(String((res as { data?: unknown }).data)).toContain(
      '/tmp/tachyon-core/tachyon-core.log',
    );
    expect(readPaths[0]).toBe('/tmp/tachyon-core/tachyon-core.log');
  });

  it('reads the panel daemon log when the core log is missing', async () => {
    vi.stubGlobal('fs', {
      read: vi.fn(async (path: string) => {
        if (path === '/var/run/tachyon/daemon.log') {
          return 'panel started\npanel ready\n';
        }
        throw new Error('ENOENT');
      }),
    });

    const res = await TachyonShellMethods.checkLogs();

    expect(res.success).toBe(true);
    expect(String((res as { data?: unknown }).data)).toContain('panel started');
    expect(String((res as { data?: unknown }).data)).toContain(
      '/var/run/tachyon/daemon.log',
    );
  });

  it('keeps the CLI result when it already contains log text', async () => {
    mocks.executeShellCommand.mockResolvedValue({
      stdout: '=== Tachyon logs ===\ntachyon-core: not running\n',
      stderr: '',
      code: 0,
    });
    const read = vi.fn(async () => {
      throw new Error('must not read files');
    });
    vi.stubGlobal('fs', { read });

    const res = await TachyonShellMethods.checkLogs();

    expect(res.success).toBe(true);
    expect(String((res as { data?: unknown }).data)).toContain(
      'tachyon-core: not running',
    );
    expect(read).not.toHaveBeenCalled();
  });

  it('falls back to logread when log files are unavailable', async () => {
    vi.stubGlobal('fs', {
      read: vi.fn(async () => {
        throw new Error('ENOENT');
      }),
    });
    mocks.executeShellCommand.mockImplementation(
      async ({ command }: { command: string }) => {
        if (command === '/sbin/logread') {
          return {
            stdout: 'Jan 1 tachyon: syslog line\n',
            stderr: '',
            code: 0,
          };
        }
        return { stdout: '', stderr: 'method not available', code: 1 };
      },
    );

    const res = await TachyonShellMethods.checkLogs();

    expect(res.success).toBe(true);
    expect(String((res as { data?: unknown }).data)).toContain('syslog line');
  });
});
