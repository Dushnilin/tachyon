import { describe, expect, it } from 'vitest';

import {
  getLogNotificationKey,
  getTachyonLogNotification,
  isErrorLogLine,
  LogNotificationDeduper,
} from '../logNotificationDeduper.service';

class MemoryStorage implements Storage {
  private values = new Map<string, string>();

  get length() {
    return this.values.size;
  }

  clear() {
    this.values.clear();
  }

  getItem(key: string) {
    return this.values.get(key) ?? null;
  }

  key(index: number) {
    return Array.from(this.values.keys())[index] ?? null;
  }

  removeItem(key: string) {
    this.values.delete(key);
  }

  setItem(key: string, value: string) {
    this.values.set(key, value);
  }
}

describe('LogNotificationDeduper', () => {
  it('accepts error, fatal, and component update log lines', () => {
    expect(isErrorLogLine('tachyon: [info] ok')).toBe(false);
    expect(isErrorLogLine('tachyon: [error] failed')).toBe(true);
    expect(isErrorLogLine('tachyon: [fatal] failed')).toBe(true);
    expect(
      getTachyonLogNotification(
        'tachyon: [info] [component-update] tachyon-core v1.2.3',
      ),
    ).toEqual({
      kind: 'component-update',
      line: 'tachyon: [info] [component-update] tachyon-core v1.2.3',
      component: 'tachyon-core',
      version: 'v1.2.3',
    });
    expect(getTachyonLogNotification('tachyon: [info] ok')).toBeNull();
  });

  it('suppresses transient/expected error patterns', () => {
    // Lock contention is expected — user just clicked while action was running
    expect(
      isErrorLogLine(
        'Mon Aug 10 20:56:09 2026 user.notice tachyon: [error] Updates: Another component action is already running',
      ),
    ).toBe(false);
    expect(
      isErrorLogLine(
        'tachyon: [error] another component action is already running',
      ),
    ).toBe(false);
    // DNS retry during tachyon-core restart is transient
    expect(
      isErrorLogLine(
        'tachyon: [debug] Subscription DNS resolution failed for rule; retrying in 5s (attempt 1/3)',
      ),
    ).toBe(false);
    // Transient per-node tunnel keepalive/idle exits should not spam red toasts
    expect(
      isErrorLogLine(
        '2026-11-27 13:12:11 [ERROR] openconnect[FI OpenConnect AnyConnect] stack exited: FI OpenConnect AnyConnect: websocket keepalive timeout',
      ),
    ).toBe(false);
    expect(
      isErrorLogLine(
        '2026-11-27 13:12:11 [ERROR] wireguard stack exited: tunnel closed',
      ),
    ).toBe(false);
    // Background GitHub release package resolution failure is transient noise
    expect(
      isErrorLogLine(
        'Sun Dec  6 11:53:46 2026 user.notice tachyon: [error] Updates: Failed to resolve Tachyon release packages',
      ),
    ).toBe(false);
    // Other real errors must still fire
    expect(
      isErrorLogLine('tachyon: [error] tachyon-core crashed unexpectedly'),
    ).toBe(true);
  });

  it('throttles repeated identical error bodies across different syslog timestamps', () => {
    let now = 1_000_000;
    const deduper = new LogNotificationDeduper(new MemoryStorage(), () => now);

    expect(
      deduper.shouldNotify(
        'Sun Dec  6 11:53:46 2026 user.notice tachyon: [error] Core health check failed',
      ),
    ).toBe(true);
    now += 60_000;
    expect(
      deduper.shouldNotify(
        'Sun Dec  6 11:54:46 2026 user.notice tachyon: [error] Core health check failed',
      ),
    ).toBe(false);

    now += 5 * 60 * 1000;
    expect(
      deduper.shouldNotify(
        'Sun Dec  6 11:59:46 2026 user.notice tachyon: [error] Core health check failed',
      ),
    ).toBe(true);
  });

  it('dedupes already shown log lines through session storage', () => {
    const storage = new MemoryStorage();
    const first = new LogNotificationDeduper(storage);

    expect(first.shouldNotify('tachyon: [error] failed')).toBe(true);
    expect(first.shouldNotify('tachyon: [error] failed')).toBe(false);
    expect(first.shouldNotify('tachyon: [error] another failure')).toBe(true);
    expect(
      first.shouldNotify('tachyon: [info] [component-update] tachyon 1.2.3'),
    ).toBe(true);

    const afterReload = new LogNotificationDeduper(storage);

    expect(afterReload.shouldNotify('tachyon: [error] failed')).toBe(false);
    expect(afterReload.shouldNotify('tachyon: [fatal] fatal failure')).toBe(
      true,
    );
  });

  it('keeps the full log line as the replay key', () => {
    expect(getLogNotificationKey('  Jun 06 tachyon: [error] failed  ')).toBe(
      'Jun 06 tachyon: [error] failed',
    );
  });
});
