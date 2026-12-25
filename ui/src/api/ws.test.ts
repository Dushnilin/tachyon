import { afterEach, describe, expect, it, vi } from 'vitest';
import { authStatus } from './client';
import { createWsChannel } from './ws';

class FakeWebSocket {
  static instances: FakeWebSocket[] = [];
  url: string;
  onopen: (() => void) | null = null;
  onmessage: ((ev: { data: string }) => void) | null = null;
  onerror: (() => void) | null = null;
  onclose: (() => void) | null = null;
  closed = false;

  constructor(url: string) {
    this.url = url;
    FakeWebSocket.instances.push(this);
  }
  close() {
    this.closed = true;
  }
}

describe('createWsChannel', () => {
  afterEach(() => {
    FakeWebSocket.instances = [];
    vi.useRealTimers();
    vi.unstubAllGlobals();
    authStatus.value = 'authenticated';
  });

  it('reconnects with exponential backoff and stops on unauthenticated state', async () => {
    vi.useFakeTimers();
    authStatus.value = 'authenticated';
    vi.stubGlobal('WebSocket', FakeWebSocket as unknown as typeof WebSocket);
    const messages: unknown[] = [];
    const channel = createWsChannel('/api/core/ws/traffic', {
      onMessage: (m) => messages.push(m),
      minBackoffMs: 1000,
      maxBackoffMs: 4000,
    });

    channel.start();
    expect(FakeWebSocket.instances).toHaveLength(1);
    FakeWebSocket.instances[0].onopen?.();
    FakeWebSocket.instances[0].onmessage?.({ data: '{"up":10}' });
    expect(messages).toEqual([{ up: 10 }]);

    FakeWebSocket.instances[0].onclose?.();
    await vi.advanceTimersByTimeAsync(999);
    expect(FakeWebSocket.instances).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(FakeWebSocket.instances).toHaveLength(2);

    // Second drop doubles backoff to 2000ms.
    FakeWebSocket.instances[1].onclose?.();
    await vi.advanceTimersByTimeAsync(1999);
    expect(FakeWebSocket.instances).toHaveLength(2);
    await vi.advanceTimersByTimeAsync(1);
    expect(FakeWebSocket.instances).toHaveLength(3);

    // Unauthenticated state halts reconnection.
    authStatus.value = 'unauthenticated';
    FakeWebSocket.instances[2].onclose?.();
    await vi.advanceTimersByTimeAsync(10000);
    expect(FakeWebSocket.instances).toHaveLength(3);
    channel.stop();
  });
});
