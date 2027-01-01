import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { tr } from '../i18n';
import { appStore } from '../store/appStore';
import { showToast } from '../store/toastStore';
import { subscribeActiveTheme } from '../theme/activeTheme';
import { loadThemeConfig } from '../theme/engine';
import {
  NY_CELEBRATED_STORAGE_PREFIX,
  consumePendingHolidayEffects,
  consumePendingHolidayFeature,
  isHolidayMuted,
  openHolidayLauncher,
  setHolidayMuted,
  subscribeHolidayEffects,
  toggleHolidayTurbo,
  triggerHolidayFireworks,
  type HolidayFeatureMode,
} from '../theme/holiday';
import {
  playChimeTick,
  playFireworkBurst,
  playFireworkLaunch,
  playMidnightChime,
} from './holidayAudio';
import { PacketDefenderGame } from './PacketDefenderGame';
import { TachyonMatrixOverlay, Traceroute2027Overlay } from './TachyonMatrixTrace';
export {
  HolidayFooterSnowman,
  HolidayGreetingButton,
  HolidaySidebarTree,
  LoginHolidayExtras,
} from './HolidayWidgets';

interface SnowballProjectile {
  x: number;
  y: number;
  vx: number;
  vy: number;
  life: number;
}

interface SnowParticle {
  x: number;
  y: number;
  r: number;
  depth: number;
  vx: number;
  vy: number;
  alpha: number;
}

type ShellType = 'chrysanthemum' | 'willow' | 'double_ring' | 'palm_crackle';

interface FireworkRocket {
  x: number;
  y: number;
  vx: number;
  vy: number;
  targetY: number;
  color: string;
  shell: ShellType;
  trail: Array<{ x: number; y: number }>;
}

interface FireworkParticle {
  x: number;
  y: number;
  vx: number;
  vy: number;
  color: string;
  alpha: number;
  decay: number;
  drag: number;
  gravity: number;
  radius: number;
  flicker?: boolean;
  crackle?: boolean;
  trailMax: number;
  trail: Array<{ x: number; y: number }>;
}

interface FireworkFlash {
  x: number;
  y: number;
  radius: number;
  color: string;
  life: number;
  maxLife: number;
}

interface SnowShelf {
  x1: number;
  x2: number;
  y: number;
  bins: Float32Array;
}

const SHELF_BIN_WIDTH = 10;
const SHELF_MAX_HEIGHT = 5.5;
const SHELF_SELECTOR = '.card, .tachyon-card, .ty-card, .kpi-card, .tachyon-panel';
const PYRO_PALETTE = [
  '#fbbf24', // gold
  '#fde68a', // champagne
  '#38bdf8', // ice blue
  '#34d399', // emerald
  '#fb7185', // coral ruby
  '#f8fafc', // silver
] as const;
const SHELL_TYPES: readonly ShellType[] = [
  'chrysanthemum',
  'willow',
  'double_ring',
  'palm_crackle',
];

const KONAMI_ARROWS = [
  'ArrowUp',
  'ArrowUp',
  'ArrowDown',
  'ArrowDown',
  'ArrowLeft',
  'ArrowRight',
  'ArrowLeft',
  'ArrowRight',
] as const;

function isReducedMotionPreferred(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  try {
    return Boolean(window.matchMedia('(prefers-reduced-motion: reduce)')?.matches);
  } catch {
    return false;
  }
}

function isLightScheme(): boolean {
  if (typeof document === 'undefined' || !document.documentElement) return false;
  const root = document.documentElement;
  return (
    root.dataset.scheme === 'light' ||
    root.getAttribute('data-tachyon-theme-scheme') === 'light'
  );
}

function makeSnowParticle(width: number, height: number, randomY: boolean): SnowParticle {
  const depth = 0.4 + Math.random() * 0.6;
  return {
    x: Math.random() * Math.max(width, 320),
    y: randomY ? Math.random() * Math.max(height, 240) : -8,
    r: 1.1 + depth * 1.7,
    depth,
    vx: (Math.random() - 0.5) * 0.35 * depth,
    vy: (0.45 + Math.random() * 0.75) * depth,
    alpha: 0.28 + depth * 0.45,
  };
}

function readRouterGreetingMeta(): {
  version: string;
  activeSections: number;
  poolNodes: number;
  proxyMode: string;
} {
  const st = appStore.getState();
  const store = (st.store || {}) as Record<string, unknown>;
  const settings = (store.settings || {}) as Record<string, unknown>;
  const live = ((st.status?.live || st.bootstrap?.live || {}) as Record<string, unknown>);
  const version = String(st.bootstrap?.version || st.meta?.version || '').trim();
  const activeSections = Array.isArray(store.sections)
    ? store.sections.filter(
        (s) => s && typeof s === 'object' && (s as Record<string, unknown>).enabled !== false,
      ).length
    : 0;
  const poolNodes = Array.isArray(live.outbound_health) && live.outbound_health.length > 0
    ? live.outbound_health.length
    : Array.isArray(store.outbound_sources)
      ? store.outbound_sources.length
      : 0;
  const rawMode = String(settings.proxy_mode || 'tproxy').trim();
  const proxyMode =
    rawMode.toLowerCase() === 'ebpf' ? 'eBPF' : rawMode ? rawMode.toUpperCase() : 'TPROXY';
  return { version, activeSections, poolNodes, proxyMode };
}

function CountdownOverlay({
  muted,
  syncToMidnight = false,
  onToggleMute,
  onClose,
  onComplete,
}: {
  muted: boolean;
  syncToMidnight?: boolean;
  onToggleMute: () => void;
  onClose: () => void;
  onComplete: () => void;
}) {
  const getInitial = () => {
    if (!syncToMidnight) return 10;
    const now = new Date();
    const target = new Date(now.getFullYear() + (now.getMonth() === 11 ? 1 : 0), 0, 1, 0, 0, 0).getTime();
    const diff = Math.ceil((target - now.getTime()) / 1000);
    return diff > 0 && diff <= 20 ? diff : 10;
  };
  const [secondsLeft, setSecondsLeft] = useState<number>(getInitial);
  const completedRef = useRef(false);
  const lastSecRef = useRef<number>(secondsLeft);
  const onCompleteRef = useRef(onComplete);
  onCompleteRef.current = onComplete;

  useEffect(() => {
    if (syncToMidnight) {
      const now = new Date();
      const midnightMs = new Date(
        now.getFullYear() + (now.getMonth() === 11 ? 1 : 0),
        0,
        1,
        0,
        0,
        0,
      ).getTime();
      const initSec = Math.max(0, Math.min(20, Math.ceil((midnightMs - Date.now()) / 1000)));
      lastSecRef.current = initSec;
      setSecondsLeft(initSec);
      if (initSec <= 0) {
        completedRef.current = true;
        playMidnightChime();
        onCompleteRef.current();
        return;
      }
      playChimeTick(initSec);
      const timer = setInterval(() => {
        if (completedRef.current) return;
        const rem = Math.max(0, Math.ceil((midnightMs - Date.now()) / 1000));
        if (rem <= 0) {
          completedRef.current = true;
          clearInterval(timer);
          setSecondsLeft(0);
          playMidnightChime();
          onCompleteRef.current();
          return;
        }
        if (rem < lastSecRef.current) {
          lastSecRef.current = rem;
          setSecondsLeft(rem);
          playChimeTick(rem);
        }
      }, 200);
      return () => clearInterval(timer);
    }

    playChimeTick(10);
    const timer = setInterval(() => {
      setSecondsLeft((prev) => {
        if (prev <= 1) {
          if (completedRef.current) return 0;
          completedRef.current = true;
          clearInterval(timer);
          playMidnightChime();
          onCompleteRef.current();
          return 0;
        }
        const next = prev - 1;
        playChimeTick(next);
        return next;
      });
    }, 1000);
    return () => clearInterval(timer);
  }, [syncToMidnight]);

  const progress = Math.max(0, Math.min(1, secondsLeft / 10));
  const radius = 58;
  const circumference = 2 * Math.PI * radius;
  const dashOffset = circumference * (1 - progress);

  return (
    <div
      class="ty-holiday-overlay ty-holiday-countdown-wrap"
      data-holiday-overlay="countdown"
      role="dialog"
      aria-label={tr('Обратный отсчёт', 'Countdown')}
    >
      <div class="ty-holiday-countdown">
        <div class="ty-holiday-countdown__ring">
          <svg width="136" height="136" viewBox="0 0 136 136" aria-hidden="true">
            <circle
              cx="68"
              cy="68"
              r={radius}
              fill="none"
              stroke="rgba(255,255,255,0.10)"
              stroke-width="5"
            />
            <circle
              cx="68"
              cy="68"
              r={radius}
              fill="none"
              stroke="var(--accent, #38bdf8)"
              stroke-width="5"
              stroke-linecap="round"
              stroke-dasharray={circumference}
              stroke-dashoffset={dashOffset}
              transform="rotate(-90 68 68)"
            />
          </svg>
          <span class="ty-holiday-countdown__num">{secondsLeft}</span>
        </div>
        <div class="ty-holiday-countdown__label">
          {tr('Синхронизация с 2027.01.01 00:00:00', 'Syncing with 2027.01.01 00:00:00')}
        </div>
        <div class="ty-holiday-countdown__actions">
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
  );
}

function GreetingOverlay({
  muted,
  onToggleMute,
  onSalvo,
  onClose,
}: {
  muted: boolean;
  onToggleMute: () => void;
  onSalvo: () => void;
  onClose: () => void;
}) {
  const meta = readRouterGreetingMeta();
  const titleText = tr('С Новым 2027 годом, народ! 🎄', 'Happy New Year 2027, folks! 🎄');

  return (
    <div
      class="ty-holiday-overlay ty-holiday-greeting-wrap"
      data-holiday-overlay="greeting"
      role="dialog"
      aria-label={titleText}
    >
      <div class="ty-holiday-greeting">
        <div class="ty-holiday-greeting__meta">
          <span class="ty-holiday-greeting__dot" aria-hidden="true" />
          <span>{meta.version ? `2027 · Tachyon ${meta.version}` : '2027 · Tachyon'}</span>
        </div>
        <h2 class="ty-holiday-greeting__title">{titleText}</h2>
        <div class="ty-holiday-greeting__copy">
          <p>
            {tr(
              'Куранты бьют, оливье на столе, роутеры пока живы. Отличное начало)',
              'The chimes are ringing, snacks are on the table, routers are still alive. Great start)',
            )}
          </p>
          <p>
            {tr(
              'Всего полгода назад Tachyon вылез в паблик, а нас тут уже больше 1600. Если честно, такого я не ждал 🥳',
              'Just half a year ago Tachyon went public, and there are already over 1600 of us here. Honestly, I never expected that 🥳',
            )}
          </p>
          <p>
            {tr(
              'Спасибо каждому, кто тестил, ловил баги, кидал логи, советовал, поддерживал рублём или добрым словом. И тем, кто просто тихо сидит и пользуется, тоже спасибо. Без вас всё это было бы просто кучей кода и моими разговорами в голове.',
              'Thanks to everyone who tested builds, caught bugs, sent logs, shared advice, or supported the project. And to everyone quietly using it too. Without you it would just be a pile of code and me talking to myself.',
            )}
          </p>
          <p>
            {tr(
              'Пусть в новом году пинг будет низким, конфиги заводятся с первого раза, а роутер перезагружается только тогда, когда вы сами этого захотели. Ну и чтобы в багрепортах сразу были логи, мечтать так мечтать 😁',
              'May your ping stay low in the new year, configs work on the first try, and your router reboot only when you actually ask it to. And may bug reports come with logs attached right away, a dev can dream 😁',
            )}
          </p>
          <p>
            {tr(
              'А главное, здоровья вам и вашим близким, мира в доме, денег, чтоб хватало, и людей рядом, с которыми хорошо даже без интернета. Хотя с интернетом всё-таки получше, над этим и работаем)',
              'Most importantly, wishing health to you and your loved ones, peace at home, plenty of money, and people nearby who make life great even offline. Though online is still nicer, and we are working on that)',
            )}
          </p>
          <p>
            {tr(
              'В новом году продолжаем. Проекты живут, идеи не кончились, битва с сетевыми ограничениями будет легендарной ⚡️',
              'In the new year we keep going. The projects are alive, ideas are nowhere near done, and the work against network restrictions will be legendary ⚡️',
            )}
          </p>
          <p>
            {tr(
              'Теперь закрывайте панель и телеграм и идите обнимать своих. Баги подождут до третьего числа. Наверное)',
              'Now close the router panel and Telegram and go hug your loved ones. Bugs can wait until January 3rd. Probably)',
            )}
          </p>
          <p>
            {tr(
              'С наступившим, дамы и господа! 🥂',
              'Happy New Year, ladies and gentlemen! 🥂',
            )}
          </p>
        </div>

        <div class="ty-holiday-greeting__stats">
          <div class="ty-holiday-greeting__stat">
            <span>{tr('Активных секций', 'Active sections')}</span>
            <strong>{meta.activeSections}</strong>
          </div>
          <div class="ty-holiday-greeting__stat">
            <span>{tr('Узлов в пуле', 'Pool nodes')}</span>
            <strong>{meta.poolNodes}</strong>
          </div>
          <div class="ty-holiday-greeting__stat">
            <span>{tr('Режим ядра', 'Core mode')}</span>
            <strong>{meta.proxyMode}</strong>
          </div>
        </div>

        <div class="ty-holiday-greeting__foot">
          <span class="ty-holiday-greeting__sig">Dushnilin</span>
          <div class="ty-holiday-greeting__actions">
            <button type="button" class="btn btn-sm btn-primary" onClick={onSalvo}>
              {tr('Ещё залп', 'Fire salvo')}
            </button>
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

export function HolidayCanvas({ snowOnly = false }: { snowOnly?: boolean } = {}) {
  const snowOnlyRef = useRef(snowOnly);
  snowOnlyRef.current = snowOnly;
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const launchRocketRef = useRef<(tx?: number, ty?: number) => void>(() => {});
  const launchSalvoRef = useRef<(count?: number) => void>(() => {});
  const featureModeRef = useRef<HolidayFeatureMode>('none');
  const launchSnowballRef = useRef<(x: number, y: number) => void>(() => {});
  const [featureMode, setFeatureMode] = useState<HolidayFeatureMode>('none');
  const [launcherOpen, setLauncherOpen] = useState(false);
  const [muted, setMuted] = useState<boolean>(() => isHolidayMuted());
  const [showtime, setShowtime] = useState(false);
  const [showChainToCountdown, setShowChainToCountdown] = useState(false);
  const [countdownSyncMidnight, setCountdownSyncMidnight] = useState(false);

  useEffect(() => {
    featureModeRef.current = featureMode;
    if (
      featureMode === 'greeting' ||
      featureMode === 'fireworks_interactive' ||
      featureMode === 'countdown' ||
      featureMode === 'trace2027'
    ) {
      setShowtime(true);
    }
  }, [featureMode]);

  const handleToggleMute = useCallback(() => {
    setMuted((prev) => {
      const next = !prev;
      setHolidayMuted(next);
      return next;
    });
  }, []);

  const handleCloseAll = useCallback(() => {
    setFeatureMode('none');
    setLauncherOpen(false);
    setShowChainToCountdown(false);
    setCountdownSyncMidnight(false);
  }, []);

  const handleSalvo = useCallback(() => {
    setShowtime(true);
    launchSalvoRef.current(6);
  }, []);

  const handleCountdownComplete = useCallback(() => {
    if (countdownSyncMidnight) {
      const now = new Date();
      const year = now.getMonth() === 11 ? now.getFullYear() + 1 : now.getFullYear();
      try {
        localStorage.setItem(`${NY_CELEBRATED_STORAGE_PREFIX}${year}`, '1');
      } catch {
        // Ignore storage errors.
      }
      showToast(tr('00:00! С Новым годом!', '00:00! Happy New Year!'), 'success');
    }
    setCountdownSyncMidnight(false);
    setShowChainToCountdown(false);
    setShowtime(true);
    setFeatureMode('greeting');
    launchSalvoRef.current(8);
  }, [countdownSyncMidnight]);

  const handleOpenMode = useCallback((nextMode: HolidayFeatureMode) => {
    setLauncherOpen(false);
    if (nextMode !== 'trace2027') setShowChainToCountdown(false);
    if (nextMode !== 'countdown') setCountdownSyncMidnight(false);
    setFeatureMode(nextMode);
    if (nextMode === 'fireworks_interactive') {
      setShowtime(true);
      launchSalvoRef.current(4);
    } else if (nextMode === 'greeting') {
      setShowtime(true);
      playMidnightChime();
      launchSalvoRef.current(6);
    } else if (nextMode === 'trace2027') {
      setShowtime(true);
    }
  }, []);

  // Continuous fireworks show while greeting card is open
  useEffect(() => {
    if (featureMode !== 'greeting') return;
    setShowtime(true);
    const id = setInterval(() => {
      const count = Math.random() > 0.55 ? 2 : 1;
      for (let i = 0; i < count; i++) {
        launchRocketRef.current();
      }
    }, 1100);
    return () => clearInterval(id);
  }, [featureMode]);

  useEffect(() => {
    const canvas = canvasRef.current;
    const isJsdom =
      typeof navigator !== 'undefined' && /jsdom/i.test(navigator.userAgent || '');
    const ctx = !isJsdom ? (canvas?.getContext?.('2d') ?? null) : null;

    let rafId = 0;
    let width = typeof window !== 'undefined' ? window.innerWidth || 1280 : 1280;
    let height = typeof window !== 'undefined' ? window.innerHeight || 720 : 720;
    let bgAnimEnabled = loadThemeConfig().bgAnimation;
    let fireworksUntil = 0;
    let blizzardUntil = 0;
    let snowPool: SnowParticle[] = Array.from({ length: 30 }, () =>
      makeSnowParticle(width, height, true),
    );
    const rockets: FireworkRocket[] = [];
    const snowballs: SnowballProjectile[] = [];
    const sparks: FireworkParticle[] = [];
    const flashes: FireworkFlash[] = [];
    let shelves: SnowShelf[] = [];
    const burstTimers: Array<ReturnType<typeof setTimeout>> = [];
    const pointer = { x: -9999, y: -9999, active: false };

    const syncSize = () => {
      if (!canvas) return;
      width = window.innerWidth || 1280;
      height = window.innerHeight || 720;
      canvas.width = width;
      canvas.height = height;
    };
    syncSize();

    const scanShelves = () => {
      if (isJsdom || typeof document === 'undefined') {
        shelves = [];
        return;
      }
      const next: SnowShelf[] = [];
      const nodes = document.querySelectorAll(SHELF_SELECTOR);
      for (let i = 0; i < nodes.length && next.length < 24; i++) {
        const el = nodes[i] as HTMLElement;
        const rect = el.getBoundingClientRect();
        if (
          rect.width < 80 ||
          rect.height < 36 ||
          rect.top < 24 ||
          rect.top > height - 20 ||
          rect.right < 0 ||
          rect.left > width
        ) {
          continue;
        }
        const x1 = Math.max(0, Math.round(rect.left + 8));
        const x2 = Math.min(width, Math.round(rect.right - 8));
        if (x2 - x1 < 40) continue;
        const binCount = Math.max(4, Math.ceil((x2 - x1) / SHELF_BIN_WIDTH));
        const existing = shelves.find(
          (s) => Math.abs(s.x1 - x1) < 16 && Math.abs(s.y - rect.top) < 16,
        );
        next.push({
          x1,
          x2,
          y: Math.round(rect.top),
          bins:
            existing && existing.bins.length === binCount
              ? existing.bins
              : new Float32Array(binCount),
        });
      }
      shelves = next;
    };

    const pickPyroColor = (exclude?: string): string => {
      for (let tries = 0; tries < 4; tries++) {
        const c = PYRO_PALETTE[Math.floor(Math.random() * PYRO_PALETTE.length)];
        if (c !== exclude) return c;
      }
      return PYRO_PALETTE[0];
    };

    const pushSpark = (p: Omit<FireworkParticle, 'trail'>) => {
      if (sparks.length >= 900) return;
      sparks.push({ ...p, trail: [] });
    };

    const spawnBurstAt = (cx: number, cy: number, shellType?: ShellType, forcedColor?: string) => {
      if (!ctx) return;
      const shell =
        shellType ?? SHELL_TYPES[Math.floor(Math.random() * SHELL_TYPES.length)];
      const primary = forcedColor ?? pickPyroColor();
      const secondary = pickPyroColor(primary);

      flashes.push({
        x: cx,
        y: cy,
        radius: shell === 'double_ring' ? 56 : 48,
        color: primary,
        life: 7,
        maxLife: 7,
      });

      if (shell === 'chrysanthemum') {
        const count = 68;
        for (let i = 0; i < count; i++) {
          const angle = (Math.PI * 2 * i) / count + (Math.random() - 0.5) * 0.14;
          const speed = 2.6 + Math.random() * 2.8;
          pushSpark({
            x: cx,
            y: cy,
            vx: Math.cos(angle) * speed,
            vy: Math.sin(angle) * speed,
            color: i % 4 === 0 ? secondary : primary,
            alpha: 1,
            decay: 0.014 + Math.random() * 0.008,
            drag: 0.968,
            gravity: 0.042,
            radius: 1.7 + Math.random() * 0.9,
            trailMax: 5,
          });
        }
      } else if (shell === 'willow') {
        const count = 56;
        for (let i = 0; i < count; i++) {
          const angle = (Math.PI * 2 * i) / count + (Math.random() - 0.5) * 0.18;
          const speed = 1.8 + Math.random() * 2.6;
          pushSpark({
            x: cx,
            y: cy,
            vx: Math.cos(angle) * speed,
            vy: Math.sin(angle) * speed - 0.25,
            color: i % 2 === 0 ? '#fde68a' : '#fbbf24',
            alpha: 1,
            decay: 0.009 + Math.random() * 0.006,
            drag: 0.974,
            gravity: 0.056,
            radius: 1.5,
            flicker: true,
            trailMax: 7,
          });
        }
      } else if (shell === 'double_ring') {
        const outer = 44;
        for (let i = 0; i < outer; i++) {
          const angle = (Math.PI * 2 * i) / outer + (Math.random() - 0.5) * 0.05;
          const speed = 4.3 + (Math.random() - 0.5) * 0.3;
          pushSpark({
            x: cx,
            y: cy,
            vx: Math.cos(angle) * speed,
            vy: Math.sin(angle) * speed,
            color: primary,
            alpha: 1,
            decay: 0.015 + Math.random() * 0.006,
            drag: 0.966,
            gravity: 0.036,
            radius: 1.8,
            trailMax: 5,
          });
        }
        const inner = 24;
        for (let i = 0; i < inner; i++) {
          const angle = (Math.PI * 2 * i) / inner + (Math.random() - 0.5) * 0.06;
          const speed = 2.3 + (Math.random() - 0.5) * 0.25;
          pushSpark({
            x: cx,
            y: cy,
            vx: Math.cos(angle) * speed,
            vy: Math.sin(angle) * speed,
            color: secondary,
            alpha: 1,
            decay: 0.016 + Math.random() * 0.006,
            drag: 0.964,
            gravity: 0.034,
            radius: 1.6,
            trailMax: 4,
          });
        }
      } else {
        // palm_crackle
        const arms = 16;
        for (let i = 0; i < arms; i++) {
          const angle = (Math.PI * 2 * i) / arms + (Math.random() - 0.5) * 0.2;
          const speed = 3.2 + Math.random() * 1.8;
          pushSpark({
            x: cx,
            y: cy,
            vx: Math.cos(angle) * speed,
            vy: Math.sin(angle) * speed - 0.3,
            color: i % 2 === 0 ? primary : '#fde68a',
            alpha: 1,
            decay: 0.019 + Math.random() * 0.006,
            drag: 0.968,
            gravity: 0.052,
            radius: 2.3,
            crackle: true,
            trailMax: 6,
          });
        }
      }

      playFireworkBurst();
    };

    const spawnRocket = (targetX?: number, targetY?: number) => {
      if (!ctx) return;
      const inUpperSky =
        featureModeRef.current === 'greeting' ||
        featureModeRef.current === 'trace2027';
      const tx = targetX ?? width * (0.14 + Math.random() * 0.72);
      const ty =
        targetY ??
        (inUpperSky
          ? height * (0.12 + Math.random() * 0.30)
          : height * (0.14 + Math.random() * 0.34));
      const startX = tx + (Math.random() - 0.5) * 110;
      const startY = height + 10;
      const flightFrames = 26 + Math.floor(Math.random() * 14);
      const color = pickPyroColor();
      const shell = SHELL_TYPES[Math.floor(Math.random() * SHELL_TYPES.length)];
      rockets.push({
        x: startX,
        y: startY,
        vx: (tx - startX) / flightFrames,
        vy: (ty - startY) / flightFrames,
        targetY: ty,
        color,
        shell,
        trail: [],
      });
      playFireworkLaunch();
      fireworksUntil = Math.max(fireworksUntil, Date.now() + 2600);
      setShowtime(true);
      ensureLoop();
    };

    const launchSalvo = (count = 6) => {
      fireworksUntil = Math.max(fireworksUntil, Date.now() + 4800);
      setShowtime(true);
      for (let i = 0; i < count; i++) {
        const timer = setTimeout(() => {
          spawnRocket();
        }, i * 180);
        burstTimers.push(timer);
      }
      ensureLoop();
    };

    launchRocketRef.current = spawnRocket;
    launchSalvoRef.current = launchSalvo;

    const scheduleFireworks = (durationMs: number) => {
      const now = Date.now();
      fireworksUntil = Math.max(fireworksUntil, now + durationMs);
      setShowtime(true);
      const burstCount = durationMs >= 3800 ? 6 : 4;
      const step = Math.max(380, Math.floor((durationMs - 600) / burstCount));
      spawnRocket();
      for (let i = 1; i < burstCount; i++) {
        const timer = setTimeout(() => {
          spawnRocket();
        }, i * step);
        burstTimers.push(timer);
      }
    };

    const canAnimateSnow = () => bgAnimEnabled && !isReducedMotionPreferred();

    const tick = () => {
      rafId = 0;
      if (!ctx || (typeof document !== 'undefined' && document.hidden)) return;
      const now = Date.now();
      const snowAllowed = canAnimateSnow();
      const inBlizzard = now < blizzardUntil;
      const hasPyro =
        sparks.length > 0 ||
        rockets.length > 0 ||
        flashes.length > 0 ||
        now < fireworksUntil ||
        featureModeRef.current === 'greeting' ||
        featureModeRef.current === 'fireworks_interactive';

      if (!snowAllowed && !inBlizzard && !hasPyro) {
        ctx.clearRect(0, 0, width, height);
        setShowtime(false);
        return;
      }

      ctx.clearRect(0, 0, width, height);
      const light = isLightScheme();

      if (snowAllowed || inBlizzard) {
        const targetCount = inBlizzard ? 80 : 30;
        while (snowPool.length < targetCount) {
          snowPool.push(makeSnowParticle(width, height, false));
        }
        if (snowPool.length > targetCount) {
          snowPool = snowPool.slice(0, targetCount);
        }

        const windBoost = inBlizzard ? 2.4 : 0;
        const speedMult = inBlizzard ? 2.1 : 1;
        const allowDrifts = !isReducedMotionPreferred() && featureModeRef.current === 'none';

        if (allowDrifts && pointer.active) {
          for (const shelf of shelves) {
            if (Math.abs(pointer.y - shelf.y) > 48) continue;
            if (pointer.x < shelf.x1 - 65 || pointer.x > shelf.x2 + 65) continue;
            for (let b = 0; b < shelf.bins.length; b++) {
              const bx = shelf.x1 + b * SHELF_BIN_WIDTH + SHELF_BIN_WIDTH / 2;
              const dx = bx - pointer.x;
              if (Math.abs(dx) <= 65 && shelf.bins[b] > 0.3) {
                const amount = shelf.bins[b];
                shelf.bins[b] = 0;
                if (snowPool.length < 120) {
                  snowPool.push({
                    x: bx,
                    y: shelf.y - amount,
                    r: 1.5,
                    depth: 0.7,
                    vx: (dx >= 0 ? 1 : -1) * (1.2 + Math.random() * 1.4),
                    vy: -1.4 - Math.random() * 1.2,
                    alpha: 0.65,
                  });
                }
              }
            }
          }
        }

        for (const p of snowPool) {
          p.x += p.vx * speedMult + windBoost * p.depth;
          p.y += p.vy * speedMult;

          if (pointer.active) {
            const dx = p.x - pointer.x;
            const dy = p.y - pointer.y;
            const distSq = dx * dx + dy * dy;
            if (distSq > 1 && distSq < 8100) {
              const dist = Math.sqrt(distSq);
              const force = (90 - dist) / 90;
              p.x += (dx / dist) * force * 1.9;
              p.y += (dy / dist) * force * 1.2;
            }
          }

          if (allowDrifts && p.vy > 0 && Math.random() < 0.35) {
            for (const shelf of shelves) {
              if (
                p.x >= shelf.x1 &&
                p.x <= shelf.x2 &&
                p.y >= shelf.y - 2 &&
                p.y <= shelf.y + 5
              ) {
                const idx = Math.min(
                  shelf.bins.length - 1,
                  Math.max(0, Math.floor((p.x - shelf.x1) / SHELF_BIN_WIDTH)),
                );
                if (shelf.bins[idx] < SHELF_MAX_HEIGHT) {
                  shelf.bins[idx] = Math.min(SHELF_MAX_HEIGHT, shelf.bins[idx] + 0.55);
                  p.y = -8;
                  p.x = Math.random() * width;
                  p.vx = (Math.random() - 0.5) * 0.35 * p.depth;
                  p.vy = (0.45 + Math.random() * 0.75) * p.depth;
                  break;
                }
              }
            }
          }

          if (p.y > height + 10) {
            p.y = -8;
            p.x = Math.random() * width;
            p.vx = (Math.random() - 0.5) * 0.35 * p.depth;
            p.vy = (0.45 + Math.random() * 0.75) * p.depth;
          }
          if (p.x > width + 10) p.x = -8;
          else if (p.x < -10) p.x = width + 8;

          ctx.beginPath();
          ctx.arc(p.x, p.y, p.r, 0, Math.PI * 2);
          ctx.fillStyle = light
            ? `rgba(71, 85, 105, ${p.alpha})`
            : `rgba(226, 232, 240, ${p.alpha})`;
          ctx.fill();
        }

        if (allowDrifts && shelves.length > 0) {
          ctx.fillStyle = light
            ? 'rgba(148, 163, 184, 0.55)'
            : 'rgba(226, 232, 240, 0.65)';
          for (const shelf of shelves) {
            let hasAny = false;
            for (let b = 0; b < shelf.bins.length; b++) {
              if (shelf.bins[b] > 0.25) {
                hasAny = true;
                break;
              }
            }
            if (!hasAny) continue;
            ctx.beginPath();
            ctx.moveTo(shelf.x1, shelf.y + 1);
            for (let b = 0; b < shelf.bins.length; b++) {
              const bx = shelf.x1 + b * SHELF_BIN_WIDTH + SHELF_BIN_WIDTH / 2;
              const h = shelf.bins[b];
              ctx.lineTo(bx, shelf.y + 1 - h);
            }
            ctx.lineTo(shelf.x2, shelf.y + 1);
            ctx.closePath();
            ctx.fill();
          }
        }
      }

      // Pyrotechnics layer with additive glow in dark mode
      if (rockets.length > 0 || sparks.length > 0 || flashes.length > 0) {
        ctx.save();
        if (!light) {
          ctx.globalCompositeOperation = 'lighter';
        }
        ctx.lineCap = 'round';

        // Detonation flashes
        for (let i = flashes.length - 1; i >= 0; i--) {
          const f = flashes[i];
          const k = f.life / f.maxLife;
          const r = f.radius * (1.2 - k * 0.4);
          const grad = ctx.createRadialGradient(f.x, f.y, 0, f.x, f.y, r);
          grad.addColorStop(0, `rgba(255,255,255,${(k * 0.65).toFixed(3)})`);
          grad.addColorStop(0.35, f.color);
          grad.addColorStop(1, 'rgba(0,0,0,0)');
          ctx.save();
          ctx.globalAlpha = k * 0.42;
          ctx.fillStyle = grad;
          ctx.beginPath();
          ctx.arc(f.x, f.y, r, 0, Math.PI * 2);
          ctx.fill();
          ctx.restore();
          f.life -= 1;
          if (f.life <= 0) flashes.splice(i, 1);
        }

        // Rockets with glowing trailing tail
        for (let i = rockets.length - 1; i >= 0; i--) {
          const r = rockets[i];
          r.trail.push({ x: r.x, y: r.y });
          if (r.trail.length > 10) r.trail.shift();
          r.x += r.vx;
          r.y += r.vy;

          if (r.trail.length >= 2) {
            ctx.save();
            ctx.strokeStyle = '#fde68a';
            ctx.lineWidth = 2.2;
            ctx.globalAlpha = 0.7;
            ctx.beginPath();
            ctx.moveTo(r.trail[0].x, r.trail[0].y);
            for (let t = 1; t < r.trail.length; t++) {
              ctx.lineTo(r.trail[t].x, r.trail[t].y);
            }
            ctx.lineTo(r.x, r.y);
            ctx.stroke();
            ctx.restore();
          }

          // Sparse gold sparks drifting off rocket tail
          if (Math.random() < 0.45 && sparks.length < 850) {
            pushSpark({
              x: r.x,
              y: r.y,
              vx: (Math.random() - 0.5) * 0.6,
              vy: 0.6 + Math.random() * 0.9,
              color: '#fde68a',
              alpha: 0.75,
              decay: 0.05,
              drag: 0.95,
              gravity: 0.03,
              radius: 1.0,
              trailMax: 0,
            });
          }

          ctx.fillStyle = '#ffffff';
          ctx.beginPath();
          ctx.arc(r.x, r.y, 2.3, 0, Math.PI * 2);
          ctx.fill();

          if (r.y <= r.targetY) {
            rockets.splice(i, 1);
            spawnBurstAt(r.x, r.y, r.shell, r.color);
          }
        }

        // Snowballs drifting upward and bursting into snow puffs
        for (let i = snowballs.length - 1; i >= 0; i--) {
          const sb = snowballs[i];
          sb.x += sb.vx;
          sb.y += sb.vy;
          sb.vy += 0.22;
          sb.life -= 1;
          ctx.save();
          ctx.fillStyle = '#f8fafc';
          ctx.globalAlpha = 0.92;
          ctx.beginPath();
          ctx.arc(sb.x, sb.y, 4.2, 0, Math.PI * 2);
          ctx.fill();
          ctx.restore();
          if (sb.life <= 0 || sb.vy >= 0) {
            for (let k = 0; k < 18; k++) {
              const a = (Math.PI * 2 * k) / 18 + Math.random() * 0.25;
              const spd = 1.4 + Math.random() * 2.8;
              pushSpark({
                x: sb.x,
                y: sb.y,
                vx: Math.cos(a) * spd,
                vy: Math.sin(a) * spd - 0.6,
                color: k % 2 === 0 ? '#f8fafc' : '#bae6fd',
                alpha: 0.95,
                decay: 0.028 + Math.random() * 0.015,
                drag: 0.95,
                gravity: 0.055,
                radius: 2.1,
                trailMax: 0,
              });
            }
            snowballs.splice(i, 1);
          }
        }

        // Sparks with trailing tails & flicker/crackle
        for (let i = sparks.length - 1; i >= 0; i--) {
          const s = sparks[i];
          if (s.trailMax > 0) {
            s.trail.push({ x: s.x, y: s.y });
            if (s.trail.length > s.trailMax) s.trail.shift();
          }
          s.x += s.vx;
          s.y += s.vy;
          s.vx *= s.drag;
          s.vy = s.vy * s.drag + s.gravity;
          s.alpha -= s.decay;

          if (s.alpha <= 0) {
            if (s.crackle && sparks.length < 850) {
              const miniCount = 5;
              for (let m = 0; m < miniCount; m++) {
                const a = (Math.PI * 2 * m) / miniCount + (Math.random() - 0.5) * 0.3;
                const sp = 0.8 + Math.random() * 1.1;
                pushSpark({
                  x: s.x,
                  y: s.y,
                  vx: Math.cos(a) * sp,
                  vy: Math.sin(a) * sp,
                  color: '#f8fafc',
                  alpha: 0.85,
                  decay: 0.045,
                  drag: 0.94,
                  gravity: 0.04,
                  radius: 1.1,
                  flicker: true,
                  trailMax: 0,
                });
              }
            }
            sparks.splice(i, 1);
            continue;
          }

          const flickerMul = s.flicker && Math.random() < 0.25 ? 0.45 : 1;
          const a = Math.max(0, s.alpha * flickerMul);

          if (s.trail.length >= 2) {
            ctx.save();
            ctx.globalAlpha = a * 0.72;
            ctx.strokeStyle = s.color;
            ctx.lineWidth = s.radius * 1.1;
            ctx.beginPath();
            ctx.moveTo(s.trail[0].x, s.trail[0].y);
            for (let t = 1; t < s.trail.length; t++) {
              ctx.lineTo(s.trail[t].x, s.trail[t].y);
            }
            ctx.lineTo(s.x, s.y);
            ctx.stroke();
            ctx.restore();
          }

          ctx.save();
          ctx.globalAlpha = a;
          ctx.fillStyle = s.radius >= 1.7 ? '#ffffff' : s.color;
          ctx.beginPath();
          ctx.arc(s.x, s.y, s.radius * 0.8, 0, Math.PI * 2);
          ctx.fill();
          ctx.restore();
        }

        ctx.restore();
      } else if (
        featureModeRef.current !== 'greeting' &&
        featureModeRef.current !== 'fireworks_interactive' &&
        featureModeRef.current !== 'countdown' &&
        featureModeRef.current !== 'trace2027'
      ) {
        setShowtime(false);
      }

      if (
        snowAllowed ||
        inBlizzard ||
        sparks.length > 0 ||
        rockets.length > 0 ||
        snowballs.length > 0 ||
        flashes.length > 0 ||
        now < fireworksUntil
      ) {
        rafId = requestAnimationFrame(tick);
      }
    };

    const ensureLoop = () => {
      if (!ctx || rafId !== 0) return;
      if (typeof document !== 'undefined' && document.hidden) return;
      const now = Date.now();
      if (
        canAnimateSnow() ||
        now < blizzardUntil ||
        sparks.length > 0 ||
        rockets.length > 0 ||
        snowballs.length > 0 ||
        flashes.length > 0 ||
        now < fireworksUntil
      ) {
        rafId = requestAnimationFrame(tick);
      }
    };

    launchSnowballRef.current = (x: number, y: number) => {
      snowballs.push({
        x,
        y,
        vx: (Math.random() - 0.5) * 3.2 - 1.2,
        vy: -(8.5 + Math.random() * 2.6),
        life: 32,
      });
      ensureLoop();
    };

    const unsubTheme = subscribeActiveTheme(() => {
      bgAnimEnabled = loadThemeConfig().bgAnimation;
      ensureLoop();
    });

    const unsubEffects = subscribeHolidayEffects((event) => {
      if (event.kind === 'fireworks') {
        scheduleFireworks(event.durationMs);
      } else if (event.kind === 'blizzard') {
        blizzardUntil = Math.max(blizzardUntil, Date.now() + event.durationMs);
      } else if (event.kind === 'snowball') {
        launchSnowballRef.current(event.x, event.y);
      } else if (event.kind === 'show') {
        setLauncherOpen(false);
        setShowtime(true);
        setShowChainToCountdown(true);
        setCountdownSyncMidnight(Boolean(event.syncToMidnight));
        setFeatureMode('trace2027');
      } else if (event.kind === 'mode') {
        setFeatureMode(event.mode);
        if (event.mode !== 'none') setLauncherOpen(false);
        if (event.mode !== 'trace2027') setShowChainToCountdown(false);
        if (event.mode !== 'countdown') setCountdownSyncMidnight(false);
        if (event.mode === 'fireworks_interactive') {
          launchSalvo(4);
        } else if (event.mode === 'greeting') {
          playMidnightChime();
          launchSalvo(6);
        }
      } else if (event.kind === 'launcher') {
        setLauncherOpen(event.open);
      }
      ensureLoop();
    });

    const pending = consumePendingHolidayEffects();
    if (pending.blizzardMs > 0) {
      blizzardUntil = Math.max(blizzardUntil, Date.now() + pending.blizzardMs);
    }
    if (pending.fireworksMs > 0) {
      scheduleFireworks(pending.fireworksMs);
    }
    const pendingFeature = consumePendingHolidayFeature();
    if (pendingFeature.show) {
      setShowtime(true);
      setShowChainToCountdown(true);
      setCountdownSyncMidnight(Boolean(pendingFeature.show.syncToMidnight));
      setFeatureMode('trace2027');
    } else if (pendingFeature.mode) {
      setFeatureMode(pendingFeature.mode);
    }
    if (pendingFeature.launcherOpen) {
      setLauncherOpen(true);
    }

    const onMouseMove = (ev: MouseEvent) => {
      pointer.x = ev.clientX;
      pointer.y = ev.clientY;
      pointer.active = true;
    };

    const onPointerDown = (ev: PointerEvent) => {
      const mode = featureModeRef.current;
      if (mode !== 'fireworks_interactive' && mode !== 'greeting') return;
      const target = ev.target as HTMLElement | null;
      if (target?.closest?.('.ty-holiday-hud, .ty-holiday-greeting')) return;
      spawnRocket(ev.clientX, ev.clientY);
    };

    const onVisibility = () => {
      if (document.hidden && rafId !== 0) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      } else if (!document.hidden) {
        ensureLoop();
      }
    };

    const checkMidnight = () => {
      if (snowOnlyRef.current) return;
      const now = new Date();
      // Auto full show at Dec 31 23:59:45..49 -> traceroute -> synced countdown -> greeting
      if (
        now.getMonth() === 11 &&
        now.getDate() === 31 &&
        now.getHours() === 23 &&
        now.getMinutes() === 59 &&
        now.getSeconds() >= 45 &&
        now.getSeconds() < 50
      ) {
        const nextYear = now.getFullYear() + 1;
        const key = `${NY_CELEBRATED_STORAGE_PREFIX}${nextYear}_show`;
        try {
          if (!localStorage.getItem(key)) {
            localStorage.setItem(key, '1');
            setShowtime(true);
            setShowChainToCountdown(true);
            setCountdownSyncMidnight(true);
            setFeatureMode('trace2027');
          }
        } catch {
          // Ignore storage errors.
        }
      }
      // Auto 10-second chime countdown at Dec 31 23:59:50..59 (if opened after 23:59:45)
      if (
        now.getMonth() === 11 &&
        now.getDate() === 31 &&
        now.getHours() === 23 &&
        now.getMinutes() === 59 &&
        now.getSeconds() >= 50
      ) {
        const nextYear = now.getFullYear() + 1;
        const key = `${NY_CELEBRATED_STORAGE_PREFIX}${nextYear}_cd`;
        try {
          if (!localStorage.getItem(key)) {
            localStorage.setItem(key, '1');
            setShowtime(true);
            setShowChainToCountdown(false);
            setCountdownSyncMidnight(true);
            setFeatureMode('countdown');
          }
        } catch {
          // Ignore storage errors.
        }
      }
      // Auto greeting + fireworks on Jan 1 (at 00:00 or first panel open on Jan 1..10)
      if (now.getMonth() === 0 && now.getDate() >= 1 && now.getDate() <= 10) {
        const key = `${NY_CELEBRATED_STORAGE_PREFIX}${now.getFullYear()}`;
        try {
          if (!localStorage.getItem(key)) {
            localStorage.setItem(key, '1');
            triggerHolidayFireworks(5500);
            if (now.getDate() === 1 && now.getHours() === 0 && now.getMinutes() < 5) {
              showToast(
                tr('00:00! С Новым годом!', '00:00! Happy New Year!'),
                'success',
              );
              setShowtime(true);
              playMidnightChime();
              setFeatureMode('greeting');
            } else {
              setShowtime(true);
              setShowChainToCountdown(false);
              setCountdownSyncMidnight(false);
              setFeatureMode('trace2027');
            }
          }
        } catch {
          // Ignore storage errors.
        }
      }
    };

    scanShelves();
    const shelfTimer = setInterval(scanShelves, 800);
    const midnightTimer = snowOnlyRef.current ? null : (checkMidnight(), setInterval(checkMidnight, 1000));

    let konamiIdx = 0;
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') {
        if (featureModeRef.current !== 'none') {
          setFeatureMode('none');
          return;
        }
        setLauncherOpen(false);
        return;
      }
      const target = ev.target;
      if (target instanceof HTMLElement) {
        const tag = target.tagName;
        if (
          tag === 'INPUT' ||
          tag === 'TEXTAREA' ||
          tag === 'SELECT' ||
          target.isContentEditable
        ) {
          return;
        }
      }
      const keyLower = ev.key.toLowerCase();
      let matched = false;
      if (konamiIdx < KONAMI_ARROWS.length) {
        matched = ev.key === KONAMI_ARROWS[konamiIdx];
      } else if (konamiIdx === 8) {
        matched = ev.code === 'KeyB' || keyLower === 'b';
      } else if (konamiIdx === 9) {
        matched = ev.code === 'KeyA' || keyLower === 'a';
      }

      if (matched) {
        konamiIdx += 1;
        if (konamiIdx === 10) {
          konamiIdx = 0;
          const enabled = toggleHolidayTurbo();
          triggerHolidayFireworks(3500);
          if (enabled) {
            openHolidayLauncher(true);
          }
          showToast(
            enabled
              ? tr('Турбо-поток Тахиона активирован', 'Tachyon turbo stream enabled')
              : tr('Турбо-поток Тахиона отключён', 'Tachyon turbo stream disabled'),
            'info',
          );
        }
      } else {
        konamiIdx = ev.key === KONAMI_ARROWS[0] ? 1 : 0;
      }
    };

    const onResizeOrScroll = () => {
      syncSize();
      scanShelves();
    };

    window.addEventListener('resize', onResizeOrScroll);
    window.addEventListener('scroll', scanShelves, { passive: true });
    window.addEventListener('mousemove', onMouseMove, { passive: true });
    window.addEventListener('pointerdown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    document.addEventListener('visibilitychange', onVisibility);
    ensureLoop();

    return () => {
      if (rafId !== 0) cancelAnimationFrame(rafId);
      for (const timer of burstTimers) clearTimeout(timer);
      if (midnightTimer !== null) clearInterval(midnightTimer);
      clearInterval(shelfTimer);
      unsubTheme();
      unsubEffects();
      window.removeEventListener('resize', onResizeOrScroll);
      window.removeEventListener('scroll', scanShelves);
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('pointerdown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, []);

  return (
    <>
      <canvas
        ref={canvasRef}
        class={`ty-holiday-canvas${showtime ? ' is-showtime' : ''}`}
        aria-hidden="true"
      />

      {!snowOnly && featureMode === 'arcade' && (
        <PacketDefenderGame
          muted={muted}
          onToggleMute={handleToggleMute}
          onClose={handleCloseAll}
        />
      )}

      {!snowOnly && featureMode === 'matrix' && (
        <TachyonMatrixOverlay
          muted={muted}
          onToggleMute={handleToggleMute}
          onClose={handleCloseAll}
        />
      )}

      {!snowOnly && featureMode === 'trace2027' && (
        <Traceroute2027Overlay
          muted={muted}
          onToggleMute={handleToggleMute}
          onStartCountdown={() => handleOpenMode('countdown')}
          onOpenGreeting={() => handleOpenMode('greeting')}
          nextLabel={
            showChainToCountdown
              ? tr('Переходим к курантам...', 'Starting countdown...')
              : undefined
          }
          onBurst={(count) => {
            setShowtime(true);
            launchSalvoRef.current(count);
          }}
          onAutoGreeting={() => {
            if (showChainToCountdown) {
              setShowChainToCountdown(false);
              setShowtime(true);
              setFeatureMode('countdown');
              return;
            }
            setShowtime(true);
            setFeatureMode('greeting');
            launchSalvoRef.current(6);
          }}
          onClose={handleCloseAll}
        />
      )}

      {!snowOnly && featureMode === 'countdown' && (
        <CountdownOverlay
          muted={muted}
          syncToMidnight={countdownSyncMidnight}
          onToggleMute={handleToggleMute}
          onComplete={handleCountdownComplete}
          onClose={handleCloseAll}
        />
      )}

      {!snowOnly && featureMode === 'greeting' && (
        <GreetingOverlay
          muted={muted}
          onToggleMute={handleToggleMute}
          onSalvo={handleSalvo}
          onClose={handleCloseAll}
        />
      )}

      {featureMode === 'fireworks_interactive' && (
        <div
          class="ty-holiday-hud"
          data-holiday-overlay="fireworks_interactive"
          role="toolbar"
          aria-label={tr('Режим салюта', 'Fireworks mode')}
        >
          <span class="ty-holiday-hud__text">
            {tr('Режим салюта. Кликните по экрану', 'Fireworks mode. Click anywhere')}
          </span>
          <button
            type="button"
            class="btn btn-sm btn-primary"
            onClick={() => launchSalvoRef.current(5)}
          >
            {tr('Залп', 'Salvo')}
          </button>
          <button type="button" class="btn btn-sm btn-secondary" onClick={handleToggleMute}>
            {muted ? tr('Звук: выкл', 'Sound: off') : tr('Звук: вкл', 'Sound: on')}
          </button>
          <button
            type="button"
            class="btn btn-sm btn-secondary"
            data-holiday-close="1"
            onClick={handleCloseAll}
          >
            {tr('Выход', 'Exit')}
          </button>
        </div>
      )}

      {!snowOnly && launcherOpen && featureMode === 'none' && (
        <div
          class="ty-holiday-launcher"
          data-holiday-launcher="1"
          role="dialog"
          aria-label={tr('Секретные режимы', 'Secret modes')}
        >
          <div class="ty-holiday-launcher__head">
            <span class="ty-holiday-launcher__title">
              {tr('Секретные режимы', 'Secret modes')}
            </span>
            <button
              type="button"
              class="ty-holiday-launcher__close"
              aria-label={tr('Закрыть', 'Close')}
              onClick={() => setLauncherOpen(false)}
            >
              ×
            </button>
          </div>
          <div class="ty-holiday-launcher__grid">
            <button
              type="button"
              class="btn btn-sm btn-primary"
              onClick={() => handleOpenMode('greeting')}
            >
              {tr('Поздравление 2027', 'Greeting 2027')}
            </button>
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              onClick={() => handleOpenMode('fireworks_interactive')}
            >
              {tr('Салют по клику', 'Click fireworks')}
            </button>
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              onClick={() => handleOpenMode('arcade')}
            >
              Packet Defender
            </button>
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              onClick={() => handleOpenMode('matrix')}
            >
              {tr('Matrix-поток', 'Matrix stream')}
            </button>
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              onClick={() => handleOpenMode('trace2027')}
            >
              Traceroute 2027
            </button>
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              onClick={() => handleOpenMode('countdown')}
            >
              {tr('Куранты 10с', 'Chime 10s')}
            </button>
          </div>
          <div class="ty-holiday-launcher__foot">
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              onClick={handleToggleMute}
            >
              {muted ? tr('Звук: выкл', 'Sound: off') : tr('Звук: вкл', 'Sound: on')}
            </button>
          </div>
        </div>
      )}
    </>
  );
}

export default HolidayCanvas;
