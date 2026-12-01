import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  executeShellCommand: vi.fn(),
}));

vi.mock('../../../../helpers', () => ({
  executeShellCommand: mocks.executeShellCommand,
  extractLastJsonValue: (raw: string) => {
    try {
      return JSON.parse(raw);
    } catch {
      return null;
    }
  },
}));

type ShellMethods = typeof import('../index').TachyonShellMethods;

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

async function flushMicrotasks() {
  await new Promise((resolve) => setTimeout(resolve, 0));
}

describe('TachyonShellMethods read coalescing', () => {
  let TachyonShellMethods: ShellMethods;

  beforeEach(async () => {
    vi.resetModules();
    mocks.executeShellCommand.mockReset();
    ({ TachyonShellMethods } = await import('../index'));
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('runs one router call for two concurrent /connections readers', async () => {
    const pending = deferred<{
      stdout: string;
      stderr: string;
      code: number;
    }>();
    mocks.executeShellCommand.mockReturnValue(pending.promise);

    const first = TachyonShellMethods.getClashApiConnections();
    const second = TachyonShellMethods.getClashApiConnections();
    await flushMicrotasks();

    expect(mocks.executeShellCommand).toHaveBeenCalledTimes(1);

    pending.resolve({
      stdout: JSON.stringify({ connections: [{ id: 'c1' }] }),
      stderr: '',
      code: 0,
    });

    await expect(first).resolves.toEqual({
      success: true,
      data: { connections: [{ id: 'c1' }] },
    });
    await expect(second).resolves.toEqual({
      success: true,
      data: { connections: [{ id: 'c1' }] },
    });
  });

  it('runs one router call for two concurrent /proxies readers', async () => {
    const pending = deferred<{
      stdout: string;
      stderr: string;
      code: number;
    }>();
    mocks.executeShellCommand.mockReturnValue(pending.promise);

    const first = TachyonShellMethods.getClashApiProxies();
    const second = TachyonShellMethods.getClashApiProxies();
    await flushMicrotasks();

    expect(mocks.executeShellCommand).toHaveBeenCalledTimes(1);

    pending.resolve({
      stdout: JSON.stringify({ proxies: { main: { name: 'main' } } }),
      stderr: '',
      code: 0,
    });

    await expect(first).resolves.toMatchObject({ success: true });
    await expect(second).resolves.toMatchObject({ success: true });
  });

  it('does not coalesce different read methods', async () => {
    mocks.executeShellCommand.mockReturnValue(
      new Promise(() => {
        // never resolves: both calls must still be started independently
      }),
    );

    void TachyonShellMethods.getClashApiConnections();
    void TachyonShellMethods.getConntrackConnections();
    await flushMicrotasks();

    expect(mocks.executeShellCommand).toHaveBeenCalledTimes(2);
  });

  it('requests fresh data after the in-flight read settles', async () => {
    mocks.executeShellCommand.mockResolvedValue({
      stdout: JSON.stringify({ connections: [] }),
      stderr: '',
      code: 0,
    });

    await TachyonShellMethods.getClashApiConnections();
    await TachyonShellMethods.getClashApiConnections();

    expect(mocks.executeShellCommand).toHaveBeenCalledTimes(2);
  });
});
