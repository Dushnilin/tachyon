// @ts-nocheck
/* eslint-disable */
import { capSetSize } from '../helpers/capCollectionSize';

const LOG_NOTIFICATION_STORAGE_KEY = 'tachyon:shown-log-error-notifications:v1';
const MAX_STORED_LOG_NOTIFICATIONS = 500;
const LOG_NOTIFICATION_BODY_COOLDOWN_MS = 5 * 60 * 1000;

export type TachyonLogNotification =
  | { kind: 'error'; line: string }
  | {
      kind: 'component-update';
      line: string;
      component: string;
      version: string;
    };

function getPersistentStorage(): Storage | null {
  if (typeof window === 'undefined') {
    return null;
  }

  try {
    if (window.localStorage) {
      return window.localStorage;
    }
  } catch {
    // Fall back to sessionStorage when localStorage is blocked
  }

  try {
    return window.sessionStorage;
  } catch {
    return null;
  }
}

function readStoredKeys(storage: Storage | null): string[] {
  if (!storage) {
    return [];
  }

  try {
    const parsed = JSON.parse(
      storage.getItem(LOG_NOTIFICATION_STORAGE_KEY) || '[]',
    );

    return Array.isArray(parsed)
      ? parsed.filter((item): item is string => typeof item === 'string')
      : [];
  } catch {
    return [];
  }
}

function writeStoredKeys(storage: Storage | null, keys: string[]) {
  if (!storage) {
    return;
  }

  try {
    storage.setItem(
      LOG_NOTIFICATION_STORAGE_KEY,
      JSON.stringify(keys.slice(-MAX_STORED_LOG_NOTIFICATIONS)),
    );
  } catch {
    // Notifications are still deduped in-memory when sessionStorage is blocked.
  }
}

// Log lines that are expected/transient and should NOT produce a toast notification.
// These are operational noise, not actionable errors for the user.
const SUPPRESSED_LOG_PATTERNS: RegExp[] = [
  /another component action is already running/i,
  /updates:\s*failed to resolve tachyon release packages/i,
  /subscription dns resolution failed for rule.*retrying in/i,
  /\bstack exited:.*\b(?:keepalive timeout|tunnel closed|idle timeout)\b/i,
];

export function isErrorLogLine(line: string) {
  const lower = line.toLowerCase();

  if (SUPPRESSED_LOG_PATTERNS.some((pattern) => pattern.test(lower))) {
    return false;
  }

  return (
    lower.includes('[error]') ||
    lower.includes('[fatal]') ||
    (lower.includes('tachyon-core') &&
      lower.includes('rule-set') &&
      /\b(error|fatal)\b/.test(lower))
  );
}

export function getTachyonLogNotification(
  line: string,
): TachyonLogNotification | null {
  if (isErrorLogLine(line)) {
    return { kind: 'error', line };
  }

  const update = line.match(
    /\[component-update\]\s+(tachyon|tachyon-core)\s+(\S+)/i,
  );

  if (!update) {
    return null;
  }

  return {
    kind: 'component-update',
    line,
    component: update[1].toLowerCase(),
    version: update[2],
  };
}

export function getLogNotificationKey(line: string) {
  return line.trim();
}

export function normalizeLogNotificationBody(line: string): string {
  return line
    .trim()
    .replace(
      /^(?:[A-Z][a-z]{2}\s+[A-Z][a-z]{2}\s+\d{1,2}\s+\d{2}:\d{2}:\d{2}\s+\d{4}\s+(?:[a-z]+\.[a-z]+\s+tachyon:\s*)?|\d{4}-\d{2}-\d{2}[T\s]\d{2}:\d{2}:\d{2}(?:\.\d+)?Z?\s*)/,
      '',
    )
    .replace(/\s+/g, ' ')
    .toLowerCase();
}

export class LogNotificationDeduper {
  private readonly storage: Storage | null;
  private readonly seenKeys: Set<string>;
  private readonly recentBodies = new Map<string, number>();
  private readonly nowFn: () => number;

  constructor(
    storage: Storage | null = getPersistentStorage(),
    nowFn: () => number = Date.now,
  ) {
    this.storage = storage;
    this.nowFn = nowFn;
    this.seenKeys = new Set(readStoredKeys(storage));
    capSetSize(this.seenKeys, MAX_STORED_LOG_NOTIFICATIONS);
  }

  shouldNotify(line: string) {
    if (!getTachyonLogNotification(line)) {
      return false;
    }

    const key = getLogNotificationKey(line);

    if (!key || this.seenKeys.has(key)) {
      return false;
    }

    const now = this.nowFn();
    const bodyKey = normalizeLogNotificationBody(line);
    if (bodyKey) {
      const lastShown = this.recentBodies.get(bodyKey);
      if (
        lastShown !== undefined &&
        now - lastShown < LOG_NOTIFICATION_BODY_COOLDOWN_MS
      ) {
        this.seenKeys.add(key);
        capSetSize(this.seenKeys, MAX_STORED_LOG_NOTIFICATIONS);
        writeStoredKeys(this.storage, Array.from(this.seenKeys));
        return false;
      }
      this.recentBodies.set(bodyKey, now);
      if (this.recentBodies.size > MAX_STORED_LOG_NOTIFICATIONS) {
        const oldest = this.recentBodies.keys().next().value;
        if (oldest !== undefined) this.recentBodies.delete(oldest);
      }
    }

    this.seenKeys.add(key);
    capSetSize(this.seenKeys, MAX_STORED_LOG_NOTIFICATIONS);
    writeStoredKeys(this.storage, Array.from(this.seenKeys));
    return true;
  }
}
