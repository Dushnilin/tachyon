// @ts-nocheck
/* eslint-disable */
import { logger } from './logger.service';

type LogFetcher = () => Promise<string> | string;

interface TachyonLogWatcherOptions {
  intervalMs?: number;
  onNewLog?: (line: string) => void;
  maxTrackedLines?: number;
  wsUrl?: string;
  skipInitialEmit?: boolean;
}

export class TachyonLogWatcher {
  private static instance: TachyonLogWatcher;
  private fetcher?: LogFetcher;
  private onNewLog?: (line: string) => void;
  private intervalMs = 5000;
  private lastLines = new Set<string>();
  private maxTrackedLines = 500;
  private skipInitialEmit = false;
  private seededInitialSnapshot = false;
  private timer?: ReturnType<typeof setInterval>;
  private running = false;
  private paused = false;
  private checking = false;
  private visibilityHandler?: () => void;
  private wsUrl = '';
  private ws: WebSocket | null = null;
  private wsConnected = false;

  private constructor() {
    if (typeof document !== 'undefined') {
      this.visibilityHandler = () => {
        if (document.hidden) this.pause();
        else this.resume();
      };
      document.addEventListener('visibilitychange', this.visibilityHandler);
    }
  }

  static getInstance(): TachyonLogWatcher {
    if (!TachyonLogWatcher.instance) {
      TachyonLogWatcher.instance = new TachyonLogWatcher();
    }
    return TachyonLogWatcher.instance;
  }

  init(fetcher: LogFetcher, options?: TachyonLogWatcherOptions): void {
    this.fetcher = fetcher;
    this.onNewLog = options?.onNewLog;
    this.intervalMs = options?.intervalMs ?? 5000;
    this.maxTrackedLines = options?.maxTrackedLines ?? 500;
    if (options && 'wsUrl' in options) {
      this.wsUrl = (options.wsUrl || '').trim();
    }
    this.skipInitialEmit = Boolean(options?.skipInitialEmit);
    this.seededInitialSnapshot = false;
    this.lastLines = new Set();
    logger.info(
      '[TachyonLogWatcher]',
      `initialized (interval: ${this.intervalMs}ms)`,
    );
  }

  private normalizeLines(raw: string): string[] {
    return raw.split('\n').filter(Boolean).slice(-this.maxTrackedLines);
  }

  async checkOnce(): Promise<void> {
    if (!this.fetcher) {
      logger.warn('[TachyonLogWatcher]', 'fetcher not found');
      return;
    }

    if (this.paused) {
      logger.debug('[TachyonLogWatcher]', 'skipped check — tab not visible');
      return;
    }

    if (this.checking) {
      logger.debug(
        '[TachyonLogWatcher]',
        'skipped check — previous check is running',
      );
      return;
    }

    this.checking = true;

    try {
      const raw = await this.fetcher();
      const lines = this.normalizeLines(raw);

      if (this.skipInitialEmit && !this.seededInitialSnapshot) {
        for (const line of lines) {
          this.lastLines.add(line);
        }
        if (this.lastLines.size > this.maxTrackedLines) {
          this.lastLines = new Set(
            Array.from(this.lastLines).slice(-this.maxTrackedLines),
          );
        }
        this.seededInitialSnapshot = true;
        return;
      }

      for (const line of lines) {
        if (this.lastLines.has(line)) {
          continue;
        }

        this.lastLines.add(line);
        this.onNewLog?.(line);
      }

      if (this.lastLines.size > this.maxTrackedLines) {
        this.lastLines = new Set(
          Array.from(this.lastLines).slice(-this.maxTrackedLines),
        );
      }
    } catch (err) {
      logger.error('[TachyonLogWatcher]', 'failed to read logs:', err);
    } finally {
      this.checking = false;
    }
  }

  setWebSocketUrl(url: string): void {
    this.wsUrl = (url || '').trim();
  }

  isWebSocketConnected(): boolean {
    return this.wsConnected;
  }

  private clearPollTimer(): void {
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = undefined;
    }
  }

  private ensurePolling(): void {
    if (!this.running || this.paused || this.timer) return;
    this.timer = setInterval(() => this.checkOnce(), this.intervalMs);
  }

  private closeWebSocket(): void {
    this.wsConnected = false;
    if (this.ws) {
      try {
        this.ws.onopen = null;
        this.ws.onmessage = null;
        this.ws.onerror = null;
        this.ws.onclose = null;
        this.ws.close();
      } catch {
        // ignore close errors
      }
      this.ws = null;
    }
  }

  private emitWsPayload(rawData: unknown): void {
    if (typeof rawData !== 'string' || !rawData.trim()) return;
    let text = rawData.trim();
    if (text.startsWith('{')) {
      try {
        const obj = JSON.parse(text) as { type?: string; payload?: string };
        if (typeof obj.payload === 'string' && obj.payload.trim()) {
          text = obj.type
            ? `[${obj.type.toUpperCase()}] ${obj.payload.trim()}`
            : obj.payload.trim();
        }
      } catch {
        // keep raw line
      }
    }
    for (const part of text.split(/\r?\n/)) {
      const line = part.trim();
      if (!line || this.lastLines.has(line)) continue;
      this.lastLines.add(line);
      if (this.lastLines.size > this.maxTrackedLines) {
        const excess = this.lastLines.size - this.maxTrackedLines;
        let dropped = 0;
        for (const oldLine of this.lastLines) {
          this.lastLines.delete(oldLine);
          dropped += 1;
          if (dropped >= excess) break;
        }
      }
      this.onNewLog?.(line);
    }
  }

  private connectWebSocket(): boolean {
    if (
      !this.wsUrl ||
      typeof WebSocket === 'undefined' ||
      !this.running ||
      this.paused
    ) {
      return false;
    }
    this.closeWebSocket();
    try {
      const ws = new WebSocket(this.wsUrl);
      this.ws = ws;
      ws.onopen = () => {
        if (this.ws !== ws || !this.running || this.paused) {
          ws.close();
          return;
        }
        this.wsConnected = true;
        this.clearPollTimer();
        logger.info('[TachyonLogWatcher]', 'websocket stream connected');
      };
      ws.onmessage = (ev) => {
        this.emitWsPayload(ev?.data);
      };
      const fallbackToPolling = () => {
        if (this.ws === ws) {
          this.ws = null;
        }
        this.wsConnected = false;
        if (this.running && !this.paused) {
          this.ensurePolling();
        }
      };
      ws.onerror = fallbackToPolling;
      ws.onclose = fallbackToPolling;
      return true;
    } catch {
      this.ws = null;
      this.wsConnected = false;
      return false;
    }
  }

  start(): void {
    if (this.running) return;
    if (!this.fetcher) {
      logger.warn('[TachyonLogWatcher]', 'attempted to start without fetcher');
      return;
    }

    this.running = true;
    void this.checkOnce();
    this.clearPollTimer();
    const wsStarted = this.connectWebSocket();
    if (!wsStarted) {
      this.ensurePolling();
    }
    logger.info(
      '[TachyonLogWatcher]',
      wsStarted
        ? `started with WebSocket stream (polling fallback: ${this.intervalMs}ms)`
        : `started (interval: ${this.intervalMs}ms)`,
    );
  }

  stop(): void {
    if (!this.running && !this.timer && !this.paused && !this.ws) return;
    this.running = false;
    this.paused = false;
    this.closeWebSocket();
    this.clearPollTimer();
    logger.info('[TachyonLogWatcher]', 'stopped');
  }

  pause(): void {
    if (!this.running || this.paused) return;
    this.paused = true;
    this.closeWebSocket();
    this.clearPollTimer();
    logger.info('[TachyonLogWatcher]', 'paused (tab not visible)');
  }

  resume(): void {
    if (!this.running || !this.paused) return;
    this.paused = false;
    if (!this.connectWebSocket()) {
      this.ensurePolling();
    }
    logger.info('[TachyonLogWatcher]', 'resumed (tab active)');
    void this.checkOnce();
  }

  reset(): void {
    this.lastLines = new Set();
    this.seededInitialSnapshot = false;
    this.skipInitialEmit = false;
    this.checking = false;
    this.closeWebSocket();
    this.wsUrl = '';
    logger.info('[TachyonLogWatcher]', 'log history reset');
  }
}
