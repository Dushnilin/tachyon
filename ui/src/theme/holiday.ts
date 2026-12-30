import { useEffect, useState } from 'preact/hooks';
import { tr } from '../i18n';

export const HOLIDAY_MODE_STORAGE_KEY = 'tachyon_holiday_mode';
export const NY_CELEBRATED_STORAGE_PREFIX = 'tachyon_ny_celebrated_';

export type HolidayMode = 'auto' | 'on' | 'off';

export interface HolidayState {
  mode: HolidayMode;
  active: boolean;
  turbo: boolean;
}

export type HolidayEffectEvent =
  | { kind: 'fireworks'; durationMs: number }
  | { kind: 'blizzard'; durationMs: number };

let turboActive = false;
let greetingCursor = 0;
let pendingFireworksMs = 0;
let pendingBlizzardMs = 0;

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
      'С наступающим Новым годом — аптайма 99.99%, низкого пинга и чистых маршрутов.',
      'Happy New Year — 99.99% uptime, low latency, and clean routes.',
    ),
    tr(
      'С Новым годом — стабильных туннелей, точного DNS и нулевых потерь пакетов.',
      'Happy New Year — stable tunnels, accurate DNS, and zero packet loss.',
    ),
    tr(
      'Праздничный режим активен — пакеты летят по кратчайшему пути.',
      'Holiday mode active — packets flying along the shortest path.',
    ),
  ];
  const msg = messages[greetingCursor % messages.length];
  greetingCursor = (greetingCursor + 1) % messages.length;
  return msg;
}
