import { useEffect, useRef } from 'preact/hooks';
import { tr } from '../i18n';
import { showToast } from '../store/toastStore';
import { subscribeActiveTheme } from '../theme/activeTheme';
import { loadThemeConfig } from '../theme/engine';
import {
  NY_CELEBRATED_STORAGE_PREFIX,
  consumePendingHolidayEffects,
  subscribeHolidayEffects,
  toggleHolidayTurbo,
  triggerHolidayFireworks,
} from '../theme/holiday';

interface SnowParticle {
  x: number;
  y: number;
  r: number;
  depth: number;
  vx: number;
  vy: number;
  alpha: number;
}

interface FireworkParticle {
  x: number;
  y: number;
  vx: number;
  vy: number;
  color: string;
  alpha: number;
  decay: number;
  radius: number;
}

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

function readThemePaletteColors(): string[] {
  if (typeof document === 'undefined' || !document.documentElement) {
    return ['#7dd3fc', '#34d399', '#fbbf24'];
  }
  try {
    const style = getComputedStyle(document.documentElement);
    const accent = style.getPropertyValue('--accent').trim() || '#7dd3fc';
    const success = style.getPropertyValue('--success').trim() || '#34d399';
    const warn = style.getPropertyValue('--warn').trim() || '#fbbf24';
    return [accent, success, warn];
  } catch {
    return ['#7dd3fc', '#34d399', '#fbbf24'];
  }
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

export function HolidayCanvas() {
  const canvasRef = useRef<HTMLCanvasElement>(null);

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
    const sparks: FireworkParticle[] = [];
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

    const spawnBurst = () => {
      if (!ctx) return;
      const palette = readThemePaletteColors();
      const cx = width * (0.2 + Math.random() * 0.6);
      const cy = height * (0.16 + Math.random() * 0.34);
      const count = 26;
      for (let i = 0; i < count; i++) {
        const angle = (Math.PI * 2 * i) / count + (Math.random() - 0.5) * 0.16;
        const speed = 1.6 + Math.random() * 2.8;
        sparks.push({
          x: cx,
          y: cy,
          vx: Math.cos(angle) * speed,
          vy: Math.sin(angle) * speed - 0.6,
          color: palette[i % palette.length],
          alpha: 1,
          decay: 0.016 + Math.random() * 0.012,
          radius: 1.5 + Math.random() * 1.4,
        });
      }
    };

    const scheduleFireworks = (durationMs: number) => {
      const now = Date.now();
      fireworksUntil = Math.max(fireworksUntil, now + durationMs);
      const burstCount = durationMs >= 3800 ? 5 : 3;
      const step = Math.max(450, Math.floor((durationMs - 600) / burstCount));
      spawnBurst();
      for (let i = 1; i < burstCount; i++) {
        const timer = setTimeout(() => {
          spawnBurst();
          ensureLoop();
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
      const hasFireworks = sparks.length > 0 || now < fireworksUntil;
      if (!snowAllowed && !inBlizzard && !hasFireworks) {
        ctx.clearRect(0, 0, width, height);
        return;
      }

      ctx.clearRect(0, 0, width, height);

      if (snowAllowed || inBlizzard) {
        const targetCount = inBlizzard ? 80 : 30;
        while (snowPool.length < targetCount) {
          snowPool.push(makeSnowParticle(width, height, false));
        }
        if (snowPool.length > targetCount) {
          snowPool = snowPool.slice(0, targetCount);
        }

        const light = isLightScheme();
        const windBoost = inBlizzard ? 2.4 : 0;
        const speedMult = inBlizzard ? 2.1 : 1;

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

          if (p.y > height + 10) {
            p.y = -8;
            p.x = Math.random() * width;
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
      }

      for (let i = sparks.length - 1; i >= 0; i--) {
        const s = sparks[i];
        s.x += s.vx;
        s.y += s.vy;
        s.vy += 0.055;
        s.vx *= 0.985;
        s.alpha -= s.decay;
        if (s.alpha <= 0) {
          sparks.splice(i, 1);
          continue;
        }
        ctx.save();
        ctx.globalAlpha = Math.max(0, s.alpha);
        ctx.fillStyle = s.color;
        ctx.beginPath();
        ctx.arc(s.x, s.y, s.radius, 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();
      }

      if (snowAllowed || inBlizzard || sparks.length > 0 || now < fireworksUntil) {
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
        now < fireworksUntil
      ) {
        rafId = requestAnimationFrame(tick);
      }
    };

    const unsubTheme = subscribeActiveTheme(() => {
      bgAnimEnabled = loadThemeConfig().bgAnimation;
      ensureLoop();
    });

    const unsubEffects = subscribeHolidayEffects((event) => {
      if (event.kind === 'fireworks') {
        scheduleFireworks(event.durationMs);
      } else {
        blizzardUntil = Math.max(blizzardUntil, Date.now() + event.durationMs);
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

    const onMouseMove = (ev: MouseEvent) => {
      pointer.x = ev.clientX;
      pointer.y = ev.clientY;
      pointer.active = true;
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
      const now = new Date();
      if (
        now.getMonth() === 0 &&
        now.getDate() === 1 &&
        now.getHours() === 0 &&
        now.getMinutes() === 0
      ) {
        const key = `${NY_CELEBRATED_STORAGE_PREFIX}${now.getFullYear()}`;
        try {
          if (!localStorage.getItem(key)) {
            localStorage.setItem(key, '1');
            triggerHolidayFireworks(4000);
            showToast(
              tr('00:00 — С Новым годом!', '00:00 — Happy New Year!'),
              'success',
            );
          }
        } catch {
          // Ignore storage errors.
        }
      }
    };

    checkMidnight();
    const midnightTimer = setInterval(checkMidnight, 5000);

    let konamiIdx = 0;
    const onKeyDown = (ev: KeyboardEvent) => {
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

    window.addEventListener('resize', syncSize);
    window.addEventListener('mousemove', onMouseMove, { passive: true });
    window.addEventListener('keydown', onKeyDown);
    document.addEventListener('visibilitychange', onVisibility);
    ensureLoop();

    return () => {
      if (rafId !== 0) cancelAnimationFrame(rafId);
      for (const timer of burstTimers) clearTimeout(timer);
      clearInterval(midnightTimer);
      unsubTheme();
      unsubEffects();
      window.removeEventListener('resize', syncSize);
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('keydown', onKeyDown);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, []);

  return <canvas ref={canvasRef} class="ty-holiday-canvas" aria-hidden="true" />;
}

export default HolidayCanvas;
