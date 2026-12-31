import { useEffect, useRef, useState } from 'preact/hooks';
import { tr } from '../i18n';
import { appStore } from '../store/appStore';
import {
  openHolidayFeature,
  triggerHolidayFireworks,
  triggerHolidaySnowball,
} from '../theme/holiday';

const HOLIDAY_HINT_SEEN_KEY = 'tachyon_holiday_hint_seen_2027';

const SNOWMAN_LINES_RU = [
  'Потыкай по логотипу 5 раз, там кое-что спрятано',
  'Кликни по шапочке на логотипе, будет метель',
  'Нажми на звезду ёлки, если хочется салюта',
  'Три клика по мне, и в бой',
  'Двойной клик по Графику трафика откроет Матрицу',
  'Пинг ниже нуля, пакеты в пути',
] as const;

const SNOWMAN_LINES_EN = [
  'Click the logo 5 times, something is hidden there',
  'Click the cap on the logo for a blizzard',
  'Click the tree star for fireworks',
  'Three clicks on me to play',
  'Double click Traffic Chart for Matrix',
  'Ping below zero, packets on the way',
] as const;

function countActiveSections(): number {
  const sections = appStore.getState().store?.sections;
  if (!Array.isArray(sections)) return 0;
  return sections.filter((s) => (s as { enabled?: boolean })?.enabled !== false).length;
}

function formatLoginCountdown(now: Date): string {
  const target = new Date(2027, 0, 1, 0, 0, 0).getTime();
  const diff = target - now.getTime();
  if (diff <= 0) {
    return '2027.01.01 // ONLINE';
  }
  const totalSec = Math.floor(diff / 1000);
  const days = Math.floor(totalSec / 86400);
  const hrs = Math.floor((totalSec % 86400) / 3600);
  const mins = Math.floor((totalSec % 3600) / 60);
  const secs = totalSec % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${pad(days)} : ${pad(hrs)} : ${pad(mins)} : ${pad(secs)}`;
}

export function HolidaySidebarTree() {
  const clicksRef = useRef<number[]>([]);
  const sparkTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [sparkling, setSparkling] = useState(false);
  const [activeSections, setActiveSections] = useState<number>(() => countActiveSections());

  useEffect(() => {
    const unsub = appStore.subscribe(() => {
      setActiveSections(countActiveSections());
    });
    return () => {
      unsub();
      if (sparkTimerRef.current !== null) clearTimeout(sparkTimerRef.current);
    };
  }, []);

  const flash = () => {
    setSparkling(true);
    if (sparkTimerRef.current !== null) clearTimeout(sparkTimerRef.current);
    sparkTimerRef.current = setTimeout(() => {
      setSparkling(false);
      sparkTimerRef.current = null;
    }, 1400);
  };

  const handleTreeClick = () => {
    const now = Date.now();
    const recent = clicksRef.current.filter((t) => now - t <= 1500);
    recent.push(now);
    flash();
    if (recent.length >= 3) {
      clicksRef.current = [];
      openHolidayFeature('fireworks_interactive');
      return;
    }
    clicksRef.current = recent;
    triggerHolidayFireworks(1800);
  };

  const handleStarClick = (ev: MouseEvent) => {
    ev.stopPropagation();
    clicksRef.current = [];
    flash();
    openHolidayFeature('fireworks_interactive');
  };

  const bulbCount = Math.max(1, Math.min(4, activeSections || 3));
  const bulbColors = [
    'var(--accent, #38bdf8)',
    'var(--success, #34d399)',
    'var(--warn, #fbbf24)',
    '#f472b6',
  ];

  return (
    <button
      type="button"
      class={`ty-holiday-tree${sparkling ? ' is-sparkling' : ''}`}
      data-holiday-tree="1"
      title={tr('Ёлка (3 клика: салют)', 'Tree (3 clicks: fireworks)')}
      aria-label={tr('Праздничная ёлка', 'Holiday tree')}
      onClick={handleTreeClick}
    >
      <svg viewBox="0 0 36 42" width="30" height="35" aria-hidden="true">
        <path
          d="M18 8 L7 22 H13 L5 34 H31 L23 22 H29 Z"
          fill="rgba(30, 41, 59, 0.9)"
          stroke="rgba(148, 163, 184, 0.45)"
          stroke-width="1.3"
          stroke-linejoin="round"
        />
        <rect x="15.5" y="34" width="5" height="5.5" rx="1" fill="#475569" />
        <g
          data-holiday-tree-star="1"
          onClick={handleStarClick}
          style={{ cursor: 'pointer' }}
        >
          <path
            d="M18 1.5 L19.4 4.8 L23 5.1 L20.2 7.3 L21.1 10.8 L18 8.9 L14.9 10.8 L15.8 7.3 L13 5.1 L16.6 4.8 Z"
            fill="var(--warn, #fbbf24)"
          />
        </g>
        <circle
          class="ty-holiday-tree__bulb"
          cx="18"
          cy="17"
          r="1.9"
          fill={bulbCount >= 1 ? bulbColors[0] : '#475569'}
        />
        <circle
          class="ty-holiday-tree__bulb"
          cx="13.5"
          cy="25"
          r="1.8"
          fill={bulbCount >= 2 ? bulbColors[1] : '#475569'}
          style={{ animationDelay: '0.35s' }}
        />
        <circle
          class="ty-holiday-tree__bulb"
          cx="22.5"
          cy="26"
          r="1.8"
          fill={bulbCount >= 3 ? bulbColors[2] : '#475569'}
          style={{ animationDelay: '0.7s' }}
        />
        <circle
          class="ty-holiday-tree__bulb"
          cx="17.5"
          cy="30"
          r="1.8"
          fill={bulbCount >= 4 ? bulbColors[3] : bulbColors[0]}
          style={{ animationDelay: '1.05s' }}
        />
      </svg>
    </button>
  );
}

export function HolidayFooterSnowman() {
  const clicksRef = useRef<number[]>([]);
  const lineIdxRef = useRef(0);
  const hintTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const bubbleTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [bubble, setBubble] = useState('');

  useEffect(() => {
    try {
      if (!localStorage.getItem(HOLIDAY_HINT_SEEN_KEY)) {
        hintTimerRef.current = setTimeout(() => {
          hintTimerRef.current = null;
          try {
            localStorage.setItem(HOLIDAY_HINT_SEEN_KEY, '1');
          } catch {
            // Ignore storage errors.
          }
          setBubble(
            tr(
              'С праздниками! Потыкай по логотипу, ёлке или по мне, там кое-что спрятано',
              'Happy holidays! Try clicking the logo, tree, or me, something is hidden',
            ),
          );
          if (bubbleTimerRef.current !== null) clearTimeout(bubbleTimerRef.current);
          bubbleTimerRef.current = setTimeout(() => {
            setBubble('');
            bubbleTimerRef.current = null;
          }, 7000);
        }, 1800);
      }
    } catch {
      // Ignore storage errors.
    }
    return () => {
      if (hintTimerRef.current !== null) clearTimeout(hintTimerRef.current);
      if (bubbleTimerRef.current !== null) clearTimeout(bubbleTimerRef.current);
    };
  }, []);

  const dismissBubble = () => {
    if (bubbleTimerRef.current !== null) {
      clearTimeout(bubbleTimerRef.current);
      bubbleTimerRef.current = null;
    }
    setBubble('');
  };

  const handleClick = (ev: MouseEvent) => {
    if (hintTimerRef.current !== null) {
      clearTimeout(hintTimerRef.current);
      hintTimerRef.current = null;
    }
    const now = Date.now();
    const recent = clicksRef.current.filter((t) => now - t <= 1500);
    recent.push(now);
    if (recent.length >= 3) {
      clicksRef.current = [];
      dismissBubble();
      openHolidayFeature('arcade');
      return;
    }
    clicksRef.current = recent;
    const el = ev.currentTarget as HTMLElement;
    const rect = el.getBoundingClientRect();
    triggerHolidaySnowball(rect.left + rect.width / 2, rect.top);
    const idx = lineIdxRef.current % SNOWMAN_LINES_RU.length;
    lineIdxRef.current = idx + 1;
    setBubble(tr(SNOWMAN_LINES_RU[idx], SNOWMAN_LINES_EN[idx]));
    if (bubbleTimerRef.current !== null) clearTimeout(bubbleTimerRef.current);
    bubbleTimerRef.current = setTimeout(() => {
      setBubble('');
      bubbleTimerRef.current = null;
    }, 3500);
  };

  return (
    <span class="ty-holiday-snowman-wrap">
      {bubble && (
        <button
          key="bubble"
          type="button"
          class="ty-holiday-snowman__bubble"
          role="status"
          onClick={dismissBubble}
        >
          {bubble}
        </button>
      )}
      <button
        key="snowman"
        type="button"
        class="ty-holiday-snowman"
        data-holiday-snowman="1"
        title={tr('Снеговик (3 клика: Packet Defender)', 'Snowman (3 clicks: Packet Defender)')}
        aria-label={tr('Снеговик', 'Snowman')}
        onClick={handleClick}
      >
        <svg viewBox="0 0 36 42" width="28" height="32" aria-hidden="true">
          <line x1="18" y1="2" x2="18" y2="9" stroke="var(--accent, #38bdf8)" stroke-width="1.5" stroke-linecap="round" />
          <circle cx="18" cy="2.2" r="1.7" fill="var(--accent, #38bdf8)" />
          <circle cx="18" cy="14" r="6" fill="#e2e8f0" stroke="#94a3b8" stroke-width="1.1" />
          <circle cx="16" cy="13" r="0.9" fill="#0f172a" />
          <circle cx="20" cy="13" r="0.9" fill="#0f172a" />
          <path d="M18 14.5 L22 15.5 L18 16.2 Z" fill="#f97316" />
          <rect x="12.5" y="19" width="11" height="2.6" rx="1.2" fill="#dc2626" />
          <path d="M21 21 L23.5 26" stroke="#dc2626" stroke-width="2" stroke-linecap="round" />
          <circle cx="18" cy="29.5" r="8.5" fill="#e2e8f0" stroke="#94a3b8" stroke-width="1.1" />
          <circle cx="18" cy="26.5" r="1" fill="#334155" />
          <circle cx="18" cy="30.5" r="1" fill="#334155" />
          <line x1="10" y1="26" x2="4.5" y2="22" stroke="#64748b" stroke-width="1.3" stroke-linecap="round" />
          <line x1="26" y1="26" x2="31.5" y2="22" stroke="#64748b" stroke-width="1.3" stroke-linecap="round" />
        </svg>
      </button>
    </span>
  );
}

export function HolidayGreetingButton() {
  return (
    <button
      type="button"
      class="tachyon-footer__link ty-holiday-greeting-btn"
      data-holiday-greeting-btn="1"
      onClick={() => openHolidayFeature('greeting')}
    >
      <svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true">
        <path d="M8 1.5 L9.5 6.5 L14.5 8 L9.5 9.5 L8 14.5 L6.5 9.5 L1.5 8 L6.5 6.5 Z" />
      </svg>
      <span>{tr('Поздравление 2027', '2027 Greeting')}</span>
    </button>
  );
}

export function LoginHolidayExtras() {
  const [countdown, setCountdown] = useState(() => formatLoginCountdown(new Date()));

  useEffect(() => {
    const id = setInterval(() => {
      setCountdown(formatLoginCountdown(new Date()));
    }, 1000);
    return () => clearInterval(id);
  }, []);

  return (
    <div class="ty-login-holiday-extra">
      <svg
        viewBox="0 0 24 28"
        width="16"
        height="19"
        class="ty-login-holiday-extra__tree"
        aria-hidden="true"
      >
        <path
          d="M12 5 L4 15 H8.5 L3 23 H21 L15.5 15 H20 Z"
          fill="rgba(30, 41, 59, 0.9)"
          stroke="rgba(148, 163, 184, 0.5)"
          stroke-width="1.2"
          stroke-linejoin="round"
        />
        <rect x="10.2" y="23" width="3.6" height="3.5" rx="0.8" fill="#475569" />
        <circle cx="12" cy="3" r="1.8" fill="var(--warn, #fbbf24)" />
        <circle cx="10" cy="14" r="1.2" fill="var(--accent, #38bdf8)" />
        <circle cx="14.5" cy="19" r="1.2" fill="var(--success, #34d399)" />
      </svg>
      <span class="ty-login-holiday-extra__timer" data-holiday-login-countdown="1">
        {countdown}
      </span>
    </div>
  );
}
