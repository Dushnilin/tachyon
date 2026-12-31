import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { tr } from '../i18n';
import { appStore } from '../store/appStore';
import { triggerHolidayFireworks } from '../theme/holiday';
import { playMidnightChime, playTraceHop } from './holidayAudio';

const FALLBACK_TOKENS = [
  'youtube.com',
  'discord.com',
  'cloudflare.com',
  'VLESS',
  'QUIC',
  'TLS 1.3',
  'DESYNC midsld',
  'DOH 1.1.1.1',
  '192.168.1.1',
  '0.12 ms',
  'TTL=64',
  'HY2',
  'REALITY',
];

function collectLiveTokens(): { tokens: string[]; sectionsCount: number; nodesCount: number } {
  const st = appStore.getState();
  const store = (st.store || {}) as Record<string, unknown>;
  const live = ((st.status?.live || st.bootstrap?.live || {}) as Record<string, unknown>);
  const found: string[] = [];
  let sectionsCount = 0;
  let nodesCount = 0;

  if (Array.isArray(store.sections)) {
    for (const s of store.sections) {
      if (!s || typeof s !== 'object') continue;
      const rec = s as Record<string, unknown>;
      if (rec.enabled === false) continue;
      sectionsCount += 1;
      const label = String(rec.label || rec.id || '').trim();
      if (label) found.push(label);
      if (typeof rec.connection_type === 'string' && rec.connection_type.trim()) {
        found.push(rec.connection_type.trim().toUpperCase());
      }
      if (Array.isArray(rec.domains)) {
        for (const d of rec.domains.slice(0, 6)) {
          if (typeof d === 'string' && d.trim()) found.push(d.trim());
        }
      }
    }
  }

  if (Array.isArray(store.conditions)) {
    for (const c of store.conditions) {
      if (!c || typeof c !== 'object') continue;
      const rec = c as Record<string, unknown>;
      if (rec.enabled === false) continue;
      if (Array.isArray(rec.domains)) {
        for (const d of rec.domains.slice(0, 8)) {
          if (typeof d === 'string' && d.trim()) found.push(d.trim());
        }
      }
      if (Array.isArray(rec.community_lists)) {
        for (const l of rec.community_lists.slice(0, 5)) {
          if (typeof l === 'string' && l.trim()) found.push(`${l.trim()}.trs`);
        }
      }
    }
  }

  if (Array.isArray(live.outbound_health)) {
    for (const h of live.outbound_health) {
      if (!h || typeof h !== 'object') continue;
      nodesCount += 1;
      const rec = h as Record<string, unknown>;
      const tag = String(rec.tag || '').trim();
      const ms = Number(rec.delay_ms || rec.latency_ms || 0);
      if (tag) found.push(ms > 0 ? `${tag} ${Math.round(ms)}ms` : tag);
    }
  }

  if (Array.isArray(live.events)) {
    for (const ev of live.events.slice(-8)) {
      if (!ev || typeof ev !== 'object') continue;
      const rec = ev as Record<string, unknown>;
      if (typeof rec.subsystem === 'string' && rec.subsystem.trim()) {
        found.push(rec.subsystem.trim());
      }
    }
  }

  const dedup = Array.from(new Set([...found, ...FALLBACK_TOKENS])).slice(0, 80);
  return { tokens: dedup, sectionsCount, nodesCount };
}

interface MatrixColumn {
  x: number;
  y: number;
  speed: number;
  token: string;
  trailLen: number;
}

interface PulseWave {
  y: number;
  alpha: number;
}

export interface MatrixOverlayProps {
  muted: boolean;
  onToggleMute: () => void;
  onClose: () => void;
}

export function TachyonMatrixOverlay({
  muted,
  onToggleMute,
  onClose,
}: MatrixOverlayProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [hoverTag, setHoverTag] = useState<string>('');
  const [stats, setStats] = useState(() => {
    const data = collectLiveTokens();
    return { sections: data.sectionsCount, nodes: data.nodesCount };
  });

  useEffect(() => {
    const canvas = canvasRef.current;
    const isJsdom =
      typeof navigator !== 'undefined' && /jsdom/i.test(navigator.userAgent || '');
    const ctx = !isJsdom ? (canvas?.getContext?.('2d') ?? null) : null;
    const data = collectLiveTokens();
    setStats({ sections: data.sectionsCount, nodes: data.nodesCount });
    const tokens = data.tokens;

    let width = 840;
    let height = 460;
    const colWidth = 28;
    let columns: MatrixColumn[] = [];
    const waves: PulseWave[] = [];
    let hoverIdx = -1;
    let rafId = 0;

    let accentColor = '#38bdf8';
    try {
      accentColor =
        getComputedStyle(document.documentElement).getPropertyValue('--accent').trim() ||
        '#38bdf8';
    } catch {
      // Keep default accent.
    }

    const rebuildCols = () => {
      if (!canvas) return;
      const parent = canvas.parentElement;
      const rect = parent?.getBoundingClientRect();
      width = rect && rect.width >= 200 ? Math.round(rect.width) : 840;
      height = rect && rect.height >= 200 ? Math.round(rect.height) : 460;
      canvas.width = width;
      canvas.height = height;
      const count = Math.max(8, Math.floor(width / colWidth));
      columns = Array.from({ length: count }, (_, i) => ({
        x: i * colWidth + colWidth / 2,
        y: Math.random() * height,
        speed: 1.4 + Math.random() * 2.8,
        token: tokens[Math.floor(Math.random() * tokens.length)],
        trailLen: 8 + Math.floor(Math.random() * 14),
      }));
    };
    rebuildCols();

    const tick = () => {
      rafId = 0;
      if (!ctx) return;
      ctx.fillStyle = 'rgba(9, 13, 22, 0.24)';
      ctx.fillRect(0, 0, width, height);

      ctx.font = '12px ui-monospace, SFMono-Regular, Menlo, monospace';
      ctx.textAlign = 'center';

      for (let i = 0; i < columns.length; i++) {
        const col = columns[i];
        col.y += col.speed;
        const isHovered = i === hoverIdx;
        const chars = col.token;
        for (let k = 0; k < col.trailLen; k++) {
          const cy = col.y - k * 16;
          if (cy < -20 || cy > height + 20) continue;
          const ch = chars[(chars.length - 1 - (k % chars.length)) % chars.length];
          if (k === 0) {
            ctx.fillStyle = isHovered ? '#ffffff' : '#e2e8f0';
          } else {
            const fade = Math.max(0.08, 1 - k / col.trailLen);
            ctx.save();
            ctx.globalAlpha = isHovered ? Math.min(1, fade * 1.4) : fade * 0.72;
            ctx.fillStyle = accentColor;
            ctx.fillText(ch, col.x, cy);
            ctx.restore();
            continue;
          }
          ctx.fillText(ch, col.x, cy);
        }

        if (col.y - col.trailLen * 16 > height + 20) {
          col.y = -20;
          col.speed = 1.4 + Math.random() * 2.8;
          col.token = tokens[Math.floor(Math.random() * tokens.length)];
        }
      }

      for (let i = waves.length - 1; i >= 0; i--) {
        const w = waves[i];
        w.y -= 9;
        w.alpha -= 0.025;
        if (w.alpha <= 0 || w.y < -10) {
          waves.splice(i, 1);
          continue;
        }
        ctx.save();
        ctx.globalAlpha = w.alpha;
        ctx.strokeStyle = accentColor;
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(0, w.y);
        ctx.lineTo(width, w.y);
        ctx.stroke();
        ctx.restore();
      }

      rafId = requestAnimationFrame(tick);
    };

    const onPointerMove = (ev: PointerEvent) => {
      if (!canvas) return;
      const rect = canvas.getBoundingClientRect();
      const localX = rect.width > 0 ? ev.clientX - rect.left : ev.clientX;
      const localY = rect.height > 0 ? ev.clientY - rect.top : ev.clientY;
      if (localX < 0 || localY < 0 || localX > width || localY > height) {
        hoverIdx = -1;
        setHoverTag('');
        return;
      }
      const idx = Math.floor(localX / colWidth);
      if (idx >= 0 && idx < columns.length) {
        hoverIdx = idx;
        setHoverTag(columns[idx].token);
      } else {
        hoverIdx = -1;
        setHoverTag('');
      }
    };
    const onPointerDown = (ev: PointerEvent) => {
      if (!canvas) return;
      if ((ev.target as HTMLElement | null)?.closest?.('.ty-holiday-matrix-bar')) return;
      const rect = canvas.getBoundingClientRect();
      const localX = rect.width > 0 ? ev.clientX - rect.left : ev.clientX;
      const localY = rect.height > 0 ? ev.clientY - rect.top : ev.clientY;
      if (localX < 0 || localY < 0 || localX > width || localY > height) return;
      waves.push({ y: localY, alpha: 0.9 });
      playTraceHop(Math.floor((localX / Math.max(width, 1)) * 8));
    };

    window.addEventListener('resize', rebuildCols);
    window.addEventListener('pointermove', onPointerMove, { passive: true });
    window.addEventListener('pointerdown', onPointerDown);
    if (ctx) {
      rafId = requestAnimationFrame(tick);
    }

    return () => {
      if (rafId !== 0) cancelAnimationFrame(rafId);
      window.removeEventListener('resize', rebuildCols);
      window.removeEventListener('pointermove', onPointerMove);
      window.removeEventListener('pointerdown', onPointerDown);
    };
  }, []);

  return (
    <div
      class="ty-holiday-overlay ty-holiday-window-wrap"
      data-holiday-overlay="matrix"
      role="dialog"
      aria-label="Matrix stream"
    >
      <div class="ty-holiday-window ty-holiday-matrix-win">
        <div class="ty-holiday-matrix__stage">
          <canvas ref={canvasRef} class="ty-holiday-matrix__canvas" aria-hidden="true" />
        </div>
        <div class="ty-holiday-matrix-bar">
          <span class="ty-holiday-matrix-bar__title">{tr('Matrix-поток', 'Matrix stream')}</span>
          <span class="ty-holiday-matrix-bar__stat">
            {tr('Секций', 'Sections')}: <strong>{stats.sections}</strong>
          </span>
          <span class="ty-holiday-matrix-bar__stat">
            {tr('Узлов', 'Nodes')}: <strong>{stats.nodes}</strong>
          </span>
          {hoverTag && (
            <span class="ty-holiday-matrix-bar__tag">{hoverTag}</span>
          )}
          <span class="ty-holiday-matrix-bar__hint">
            {tr('Клик: импульс маршрута', 'Click: route pulse')}
          </span>
          <div class="ty-holiday-matrix-bar__actions">
            <button type="button" class="btn btn-sm btn-secondary" onClick={onToggleMute}>
              {muted ? tr('Звук: выкл', 'Sound: off') : tr('Звук: вкл', 'Sound: on')}
            </button>
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              data-holiday-close="1"
              onClick={onClose}
            >
              {tr('Закрыть', 'Close')}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

const TRACE_HOPS = [
  '1  192.168.1.1        tachyon-core (local)          0.12 ms  0.11 ms  0.10 ms',
  '2  lo0.desync         split=midsld, oob             0.34 ms  0.31 ms  0.33 ms',
  '3  dns-doh.bootstrap  resolved (0% loss)            1.85 ms  1.79 ms  1.82 ms',
  '4  arctic-edge.gw     VLESS/REALITY (uTLS)         14.20 ms 13.95 ms 14.10 ms',
  '5  lapland-ix.transit QUIC/H3 adaptive             21.40 ms 20.90 ms 21.15 ms',
  '6  core.north-pole    anycast-router (TTL=64)       0.99 ms  0.96 ms  0.98 ms',
  '7  ntp.midnight.sync  stratum-1 clock lock          0.04 ms  0.03 ms  0.04 ms',
  '8  2027.01.01         new-year-gateway [OK]         0.01 ms  0.01 ms  0.01 ms',
] as const;

function formatCountdownTo2027(now: Date): string {
  const target = new Date(2027, 0, 1, 0, 0, 0).getTime();
  const diff = target - now.getTime();
  if (diff <= 0) {
    return '2027.01.01 // CONNECTED';
  }
  const totalSec = Math.floor(diff / 1000);
  const days = Math.floor(totalSec / 86400);
  const hrs = Math.floor((totalSec % 86400) / 3600);
  const mins = Math.floor((totalSec % 3600) / 60);
  const secs = totalSec % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${pad(days)} d  ${pad(hrs)}:${pad(mins)}:${pad(secs)}`;
}

export interface Traceroute2027OverlayProps {
  muted: boolean;
  onToggleMute: () => void;
  onStartCountdown: () => void;
  onOpenGreeting: () => void;
  onBurst?: (count: number) => void;
  onAutoGreeting?: () => void;
  nextLabel?: string;
  onClose: () => void;
}

export function Traceroute2027Overlay({
  muted,
  onToggleMute,
  onStartCountdown,
  onOpenGreeting,
  onBurst,
  onAutoGreeting,
  nextLabel,
  onClose,
}: Traceroute2027OverlayProps) {
  const [visibleHops, setVisibleHops] = useState(0);
  const [elapsedMs, setElapsedMs] = useState(0);
  const [clockLabel, setClockLabel] = useState(() => formatCountdownTo2027(new Date()));
  const [runSeed, setRunSeed] = useState(0);
  const onBurstRef = useRef(onBurst);
  const onAutoGreetingRef = useRef(onAutoGreeting);
  const autoTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  onBurstRef.current = onBurst;
  onAutoGreetingRef.current = onAutoGreeting;

  const clearAutoTimer = useCallback(() => {
    if (autoTimerRef.current !== null) {
      clearTimeout(autoTimerRef.current);
      autoTimerRef.current = null;
    }
  }, []);

  const handleRepeat = useCallback(() => {
    clearAutoTimer();
    setVisibleHops(0);
    setElapsedMs(0);
    setRunSeed((s) => s + 1);
  }, [clearAutoTimer]);

  useEffect(() => {
    const id = setInterval(() => {
      setClockLabel(formatCountdownTo2027(new Date()));
    }, 1000);
    return () => clearInterval(id);
  }, []);

  useEffect(() => {
    const startedAt = Date.now();
    const timers: Array<ReturnType<typeof setTimeout>> = [];
    let finished = false;
    onBurstRef.current?.(2);
    const elapsedTimer = setInterval(() => {
      if (!finished) {
        setElapsedMs(Date.now() - startedAt);
      }
    }, 60);
    TRACE_HOPS.forEach((_, idx) => {
      const t = setTimeout(() => {
        setVisibleHops(idx + 1);
        playTraceHop(idx);
        if (idx === 3 || idx === 6) {
          onBurstRef.current?.(2);
        }
        if (idx === TRACE_HOPS.length - 1) {
          finished = true;
          setElapsedMs(Date.now() - startedAt);
          clearInterval(elapsedTimer);
          playMidnightChime();
          onBurstRef.current?.(6);
          triggerHolidayFireworks(5000);
          if (onAutoGreetingRef.current) {
            autoTimerRef.current = setTimeout(() => {
              autoTimerRef.current = null;
              onAutoGreetingRef.current?.();
            }, 1800);
          }
        }
      }, (idx + 1) * 360);
      timers.push(t);
    });
    return () => {
      clearInterval(elapsedTimer);
      for (const t of timers) clearTimeout(t);
      clearAutoTimer();
    };
  }, [runSeed, clearAutoTimer]);

  const done = visibleHops >= TRACE_HOPS.length;
  const elapsedSec = (elapsedMs / 1000).toFixed(2);

  return (
    <div
      class="ty-holiday-overlay ty-holiday-trace-wrap"
      data-holiday-overlay="trace2027"
      role="dialog"
      aria-label="traceroute 2027.01.01"
    >
      <div class="ty-holiday-trace">
        <div class="ty-holiday-trace__head">
          <span class="ty-holiday-trace__prompt">
            tachyon@192.168.1.1:~# traceroute 2027.01.01
          </span>
          <span class="ty-holiday-trace__clock">
            {tr(`${elapsedSec} с`, `${elapsedSec} s`)} · {clockLabel}
          </span>
        </div>
        <div class="ty-holiday-trace__body">
          <div class="ty-holiday-trace__meta">
            traceroute to 2027.01.01 (20.27.01.01), 30 hops max, 60 byte packets
          </div>
          {TRACE_HOPS.slice(0, visibleHops).map((line, i) => (
            <div
              key={i}
              class={`ty-holiday-trace__line${i === TRACE_HOPS.length - 1 ? ' is-final' : ''}`}
            >
              {line}
            </div>
          ))}
          {!done && <div class="ty-holiday-trace__cursor">_</div>}
          {done && (
            <div class="ty-holiday-trace__done">
              {nextLabel
                ? `${tr(
                    `Маршрут к 2027 году установлен за ${elapsedSec} с. Потери: 0%.`,
                    `Route to 2027 established in ${elapsedSec}s. Packet loss: 0%.`,
                  )} ${nextLabel}`
                : tr(
                    `Маршрут к 2027 году установлен за ${elapsedSec} с. Потери: 0%. Открываем поздравление...`,
                    `Route to 2027 established in ${elapsedSec}s. Packet loss: 0%. Opening greeting...`,
                  )}
            </div>
          )}
        </div>
        <div class="ty-holiday-trace__actions">
          <button
            type="button"
            class="btn btn-sm btn-primary"
            onClick={() => {
              clearAutoTimer();
              onOpenGreeting();
            }}
          >
            {tr('Открыть поздравление', 'Open greeting')}
          </button>
          <button
            type="button"
            class="btn btn-sm btn-secondary"
            onClick={() => {
              clearAutoTimer();
              onStartCountdown();
            }}
          >
            {tr('Куранты 10с', 'Chime 10s')}
          </button>
          <button type="button" class="btn btn-sm btn-secondary" onClick={handleRepeat}>
            {tr('Повторить', 'Repeat')}
          </button>
          <button type="button" class="btn btn-sm btn-secondary" onClick={onToggleMute}>
            {muted ? tr('Звук: выкл', 'Sound: off') : tr('Звук: вкл', 'Sound: on')}
          </button>
          <button
            type="button"
            class="btn btn-sm btn-secondary"
            data-holiday-close="1"
            onClick={() => {
              clearAutoTimer();
              onClose();
            }}
          >
            {tr('Закрыть', 'Close')}
          </button>
        </div>
      </div>
    </div>
  );
}
