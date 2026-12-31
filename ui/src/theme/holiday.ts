import { useEffect, useState } from 'preact/hooks';
import { tr } from '../i18n';

export const HOLIDAY_MODE_STORAGE_KEY = 'tachyon_holiday_mode';
export const HOLIDAY_GARLAND_MODE_STORAGE_KEY = 'tachyon_holiday_garland_mode';
export const NY_CELEBRATED_STORAGE_PREFIX = 'tachyon_ny_celebrated_';
export const HOLIDAY_MUTE_STORAGE_KEY = 'tachyon_holiday_muted';
export const ARCADE_BEST_STORAGE_KEY = 'tachyon_arcade_best';

export type HolidayMode = 'auto' | 'on' | 'off';
export type HolidayGarlandMode = 'steady' | 'wave' | 'sparkle';
export type HolidayFeatureMode =
  | 'none'
  | 'arcade'
  | 'fireworks_interactive'
  | 'matrix'
  | 'trace2027'
  | 'countdown'
  | 'greeting';

export interface HolidayState {
  mode: HolidayMode;
  active: boolean;
  turbo: boolean;
}

export type HolidayEffectEvent =
  | { kind: 'fireworks'; durationMs: number }
  | { kind: 'blizzard'; durationMs: number }
  | { kind: 'snowball'; x: number; y: number }
  | { kind: 'show'; syncToMidnight?: boolean }
  | { kind: 'mode'; mode: HolidayFeatureMode }
  | { kind: 'launcher'; open: boolean };

let turboActive = false;
let greetingCursor = 0;
let pendingFireworksMs = 0;
let pendingBlizzardMs = 0;
let pendingFeatureMode: HolidayFeatureMode | null = null;
let pendingLauncherOpen = false;
let pendingShow: { syncToMidnight?: boolean } | null = null;

const stateListeners = new Set<() => void>();
const effectListeners = new Set<(event: HolidayEffectEvent) => void>();

function notifyState(): void {
  for (const listener of stateListeners) {
    listener();
  }
}

export function isHolidayDateWindow(d: Date = new Date()): boolean {
  const month = d.getMonth();
  const day = d.getDate();
  return (month === 11 && day >= 20) || (month === 0 && day <= 10);
}

export function getHolidayMode(): HolidayMode {
  if (typeof localStorage === 'undefined') return 'auto';
  try {
    const raw = localStorage.getItem(HOLIDAY_MODE_STORAGE_KEY);
    if (raw === 'on' || raw === 'off' || raw === 'auto') return raw;
  } catch {
    // Ignore storage read errors.
  }
  return 'auto';
}

export function isHolidayActive(
  mode: HolidayMode = getHolidayMode(),
  now: Date = new Date(),
): boolean {
  if (mode === 'on') return true;
  if (mode === 'off') return false;
  return isHolidayDateWindow(now);
}

export function setHolidayMode(mode: HolidayMode): void {
  if (typeof localStorage !== 'undefined') {
    try {
      localStorage.setItem(HOLIDAY_MODE_STORAGE_KEY, mode);
    } catch {
      // Ignore storage quota errors.
    }
  }
  notifyState();
}

export function isHolidayTurbo(): boolean {
  return turboActive;
}

export function toggleHolidayTurbo(): boolean {
  turboActive = !turboActive;
  if (typeof document !== 'undefined' && document.documentElement) {
    if (turboActive) {
      document.documentElement.dataset.holidayTurbo = '1';
    } else {
      delete document.documentElement.dataset.holidayTurbo;
    }
  }
  notifyState();
  return turboActive;
}

export function triggerHolidayFireworks(durationMs = 3400): void {
  pendingFireworksMs = Math.max(pendingFireworksMs, durationMs);
  for (const listener of effectListeners) {
    listener({ kind: 'fireworks', durationMs });
  }
}

export function triggerHolidayBlizzard(durationMs = 10000): void {
  pendingBlizzardMs = Math.max(pendingBlizzardMs, durationMs);
  for (const listener of effectListeners) {
    listener({ kind: 'blizzard', durationMs });
  }
}

export function triggerHolidaySnowball(x: number, y: number): void {
  for (const listener of effectListeners) {
    listener({ kind: 'snowball', x, y });
  }
}

export function startHolidayShow(syncToMidnight = false): void {
  pendingShow = { syncToMidnight };
  for (const listener of effectListeners) {
    listener({ kind: 'show', syncToMidnight });
  }
}

export function getHolidayGarlandMode(): HolidayGarlandMode {
  if (typeof localStorage === 'undefined') return 'wave';
  try {
    const raw = localStorage.getItem(HOLIDAY_GARLAND_MODE_STORAGE_KEY);
    if (raw === 'steady' || raw === 'wave' || raw === 'sparkle') return raw;
  } catch {
    // Ignore storage read errors.
  }
  return 'wave';
}

export function cycleHolidayGarlandMode(): HolidayGarlandMode {
  const order: HolidayGarlandMode[] = ['steady', 'wave', 'sparkle'];
  const cur = getHolidayGarlandMode();
  const next = order[(order.indexOf(cur) + 1) % order.length];
  if (typeof localStorage !== 'undefined') {
    try {
      localStorage.setItem(HOLIDAY_GARLAND_MODE_STORAGE_KEY, next);
    } catch {
      // Ignore storage quota errors.
    }
  }
  return next;
}

export function openHolidayFeature(mode: HolidayFeatureMode): void {
  pendingFeatureMode = mode;
  for (const listener of effectListeners) {
    listener({ kind: 'mode', mode });
  }
}

export function openHolidayLauncher(open = true): void {
  pendingLauncherOpen = open;
  for (const listener of effectListeners) {
    listener({ kind: 'launcher', open });
  }
}

export function consumePendingHolidayFeature(): {
  mode: HolidayFeatureMode | null;
  launcherOpen: boolean;
  show: { syncToMidnight?: boolean } | null;
} {
  const res = {
    mode: pendingFeatureMode,
    launcherOpen: pendingLauncherOpen,
    show: pendingShow,
  };
  pendingFeatureMode = null;
  pendingLauncherOpen = false;
  pendingShow = null;
  return res;
}

export function isHolidayMuted(): boolean {
  if (typeof localStorage === 'undefined') return false;
  try {
    return localStorage.getItem(HOLIDAY_MUTE_STORAGE_KEY) === '1';
  } catch {
    return false;
  }
}

export function setHolidayMuted(muted: boolean): void {
  if (typeof localStorage === 'undefined') return;
  try {
    localStorage.setItem(HOLIDAY_MUTE_STORAGE_KEY, muted ? '1' : '0');
  } catch {
    // Ignore storage quota errors.
  }
}

export function consumePendingHolidayEffects(): {
  fireworksMs: number;
  blizzardMs: number;
} {
  const res = {
    fireworksMs: pendingFireworksMs,
    blizzardMs: pendingBlizzardMs,
  };
  pendingFireworksMs = 0;
  pendingBlizzardMs = 0;
  return res;
}

export function subscribeHoliday(listener: () => void): () => void {
  stateListeners.add(listener);
  return () => {
    stateListeners.delete(listener);
  };
}

export function subscribeHolidayEffects(
  listener: (event: HolidayEffectEvent) => void,
): () => void {
  effectListeners.add(listener);
  return () => {
    effectListeners.delete(listener);
  };
}

export function useHolidayState(): HolidayState {
  const [state, setState] = useState<HolidayState>(() => {
    const mode = getHolidayMode();
    return {
      mode,
      active: isHolidayActive(mode),
      turbo: turboActive,
    };
  });

  useEffect(() => {
    const sync = () => {
      const mode = getHolidayMode();
      setState({
        mode,
        active: isHolidayActive(mode),
        turbo: turboActive,
      });
    };
    sync();
    return subscribeHoliday(sync);
  }, []);

  return state;
}

export function nextHolidayGreeting(): string {
  const messages = [
    tr(
      'С наступающим Новым годом! Пусть в 2027 всё работает тихо и без сюрпризов.',
      'Happy New Year! Wishing you a smooth 2027 with zero surprises.',
    ),
    tr(
      'С Новым годом! Здоровья, спокойствия и поменьше поводов лезть в настройки роутера.',
      'Happy New Year! Stay healthy, get some rest, and spend less time tweaking router configs.',
    ),
    tr(
      'С праздниками! Спасибо, что пользуетесь Tachyon и тестируете новые сборки.',
      'Happy holidays! Thanks for running Tachyon and testing new builds.',
    ),
  ];
  const msg = messages[greetingCursor % messages.length];
  greetingCursor = (greetingCursor + 1) % messages.length;
  return msg;
}
