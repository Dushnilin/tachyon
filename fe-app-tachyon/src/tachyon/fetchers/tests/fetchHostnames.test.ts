import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const rpcMocks = vi.hoisted(() => {
  const hostHints = vi.fn();
  const interfaceDump = vi.fn();
  const globals = globalThis as unknown as Record<string, unknown>;
  globals.rpc = {
    declare: (spec: { method?: string } | undefined) =>
      spec?.method === 'getHostHints' ? hostHints : interfaceDump,
  };
  globals.fs = { read: vi.fn().mockResolvedValue('router') };
  return { hostHints, interfaceDump };
});

// Every call costs two rpcd spawns on the router, so the interesting part of
// this fetcher is how often it actually reaches the wire.
async function loadFetchHostnames() {
  vi.resetModules();
  const mod = await import('../fetchHostnames');
  return mod.fetchHostnames;
}

describe('fetchHostnames', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    rpcMocks.hostHints.mockReset();
    rpcMocks.interfaceDump.mockReset();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('starts both RPCs at once, shares one in-flight call and caches the result', async () => {
    const fetchHostnames = await loadFetchHostnames();

    let resolveDump!: (value: unknown) => void;
    let resolveHints!: (value: unknown) => void;
    rpcMocks.interfaceDump.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveDump = resolve;
        }),
    );
    rpcMocks.hostHints.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveHints = resolve;
        }),
    );

    const first = fetchHostnames();
    const second = fetchHostnames();

    // Both RPCs are already in flight: the interface dump no longer gates the
    // host hints, and a concurrent caller reuses the same spawn.
    expect(rpcMocks.interfaceDump).toHaveBeenCalledTimes(1);
    expect(rpcMocks.hostHints).toHaveBeenCalledTimes(1);

    resolveDump({ interface: [] });
    resolveHints({
      'aa:bb:cc:dd:ee:ff': { name: 'tv', ipaddrs: ['192.168.1.50'] },
    });

    const [a, b] = await Promise.all([first, second]);
    expect(a).toBe(b);
    expect(a.get('192.168.1.50')).toBe('tv');
    expect(a.get('127.0.0.1')).toBe('router');

    const cached = await fetchHostnames();
    expect(cached).toBe(a);
    expect(rpcMocks.interfaceDump).toHaveBeenCalledTimes(1);
    expect(rpcMocks.hostHints).toHaveBeenCalledTimes(1);
  });

  it('refetches once the TTL expires', async () => {
    const fetchHostnames = await loadFetchHostnames();
    rpcMocks.interfaceDump.mockResolvedValue({ interface: [] });
    rpcMocks.hostHints.mockResolvedValue({});

    const first = await fetchHostnames();
    expect(rpcMocks.interfaceDump).toHaveBeenCalledTimes(1);

    vi.advanceTimersByTime(59_000);
    expect(await fetchHostnames()).toBe(first);
    expect(rpcMocks.interfaceDump).toHaveBeenCalledTimes(1);

    vi.advanceTimersByTime(2_000);
    const refreshed = await fetchHostnames();
    expect(refreshed).not.toBe(first);
    expect(rpcMocks.interfaceDump).toHaveBeenCalledTimes(2);
    expect(rpcMocks.hostHints).toHaveBeenCalledTimes(2);
  });
});
