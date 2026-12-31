import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { tr } from '../i18n';
import { ARCADE_BEST_STORAGE_KEY } from '../theme/holiday';
import {
  playArcadeBoost,
  playArcadeCatch,
  playArcadeGameOver,
  playArcadeHit,
} from './holidayAudio';

type PacketKind = 'good' | 'bad' | 'boost_slow' | 'boost_desync' | 'boost_ttl';

interface FallingPacket {
  x: number;
  y: number;
  vy: number;
  w: number;
  h: number;
  label: string;
  kind: PacketKind;
  color: string;
}

interface BurstDot {
  x: number;
  y: number;
  vx: number;
  vy: number;
  color: string;
  alpha: number;
}

interface HudSnapshot {
  score: number;
  best: number;
  combo: number;
  maxCombo: number;
  wave: number;
  lives: number;
  caught: number;
  slowActive: boolean;
  gameOver: boolean;
  newRecord: boolean;
}

const GOOD_LABELS = ['VLESS', 'HY2', 'QUIC', 'DNS', 'TLS'] as const;
const BAD_LABELS = ['RST', 'DROP', 'TIMED OUT'] as const;
const MAX_LIVES = 3;
const PADDLE_WIDTH = 96;
const PADDLE_HEIGHT = 18;

function readBestScore(): number {
  if (typeof localStorage === 'undefined') return 0;
  try {
    const raw = Number(localStorage.getItem(ARCADE_BEST_STORAGE_KEY) || '0');
    return Number.isFinite(raw) && raw > 0 ? Math.floor(raw) : 0;
  } catch {
    return 0;
  }
}

function saveBestScore(score: number): void {
  if (typeof localStorage === 'undefined') return;
  try {
    localStorage.setItem(ARCADE_BEST_STORAGE_KEY, String(Math.floor(score)));
  } catch {
    // Ignore storage quota errors.
  }
}

function readAccentColors(): { accent: string; success: string; danger: string; warn: string } {
  try {
    const s = getComputedStyle(document.documentElement);
    return {
      accent: s.getPropertyValue('--accent').trim() || '#38bdf8',
      success: s.getPropertyValue('--success').trim() || '#34d399',
      danger: s.getPropertyValue('--danger').trim() || '#ef4444',
      warn: s.getPropertyValue('--warn').trim() || '#fbbf24',
    };
  } catch {
    return { accent: '#38bdf8', success: '#34d399', danger: '#ef4444', warn: '#fbbf24' };
  }
}

export interface PacketDefenderGameProps {
  muted: boolean;
  onToggleMute: () => void;
  onClose: () => void;
}

export function PacketDefenderGame({
  muted,
  onToggleMute,
  onClose,
}: PacketDefenderGameProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const restartRef = useRef<() => void>(() => {});
  const [hud, setHud] = useState<HudSnapshot>(() => ({
    score: 0,
    best: readBestScore(),
    combo: 1,
    maxCombo: 1,
    wave: 1,
    lives: MAX_LIVES,
    caught: 0,
    slowActive: false,
    gameOver: false,
    newRecord: false,
  }));

  const handleRestart = useCallback(() => {
    restartRef.current();
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    const isJsdom =
      typeof navigator !== 'undefined' && /jsdom/i.test(navigator.userAgent || '');
    const ctx = !isJsdom ? (canvas?.getContext?.('2d') ?? null) : null;

    let width = 760;
    let height = 480;
    const palette = readAccentColors();

    let paddleX = width / 2;
    let moveLeft = false;
    let moveRight = false;
    let packets: FallingPacket[] = [];
    let dots: BurstDot[] = [];
    let score = 0;
    let best = readBestScore();
    let combo = 1;
    let maxCombo = 1;
    let wave = 1;
    let lives = MAX_LIVES;
    let caught = 0;
    let slowUntil = 0;
    let flashUntil = 0;
    let shakePower = 0;
    let spawnAcc = 0;
    let gameOver = false;
    let newRecord = false;
    let lastTs = performance.now();
    let rafId = 0;
    let lastHudPush = 0;

    const pushHud = (force = false) => {
      const now = performance.now();
      if (!force && now - lastHudPush < 90) return;
      lastHudPush = now;
      setHud({
        score,
        best,
        combo,
        maxCombo,
        wave,
        lives,
        caught,
        slowActive: Date.now() < slowUntil,
        gameOver,
        newRecord,
      });
    };

    const syncSize = () => {
      if (!canvas) return;
      const parent = canvas.parentElement;
      const rect = parent?.getBoundingClientRect();
      width = rect && rect.width >= 200 ? Math.round(rect.width) : 760;
      height = rect && rect.height >= 200 ? Math.round(rect.height) : 480;
      canvas.width = width;
      canvas.height = height;
      paddleX = Math.max(PADDLE_WIDTH / 2 + 8, Math.min(width - PADDLE_WIDTH / 2 - 8, paddleX));
    };
    syncSize();

    const spawnBurst = (x: number, y: number, color: string, count = 12) => {
      for (let i = 0; i < count; i++) {
        const angle = (Math.PI * 2 * i) / count + Math.random() * 0.3;
        const speed = 1.6 + Math.random() * 2.8;
        dots.push({
          x,
          y,
          vx: Math.cos(angle) * speed,
          vy: Math.sin(angle) * speed,
          color,
          alpha: 1,
        });
      }
    };

    const spawnPacket = () => {
      const roll = Math.random();
      const baseSpeed = 145 + (wave - 1) * 26;
      const speedJitter = (Math.random() - 0.3) * 55;
      let kind: PacketKind = 'good';
      let label: string = GOOD_LABELS[Math.floor(Math.random() * GOOD_LABELS.length)];
      let color = Math.random() > 0.45 ? palette.accent : palette.success;
      let w = 68;

      if (roll < 0.1) {
        const bRoll = Math.random();
        if (bRoll < 0.38) {
          kind = 'boost_slow';
          label = '0 ms';
        } else if (bRoll < 0.72) {
          kind = 'boost_desync';
          label = 'DESYNC';
        } else {
          kind = 'boost_ttl';
          label = 'TTL+1';
        }
        color = palette.warn;
        w = 72;
      } else if (roll < Math.min(0.46, 0.30 + (wave - 1) * 0.03)) {
        kind = 'bad';
        label = BAD_LABELS[Math.floor(Math.random() * BAD_LABELS.length)];
        color = palette.danger;
        w = label === 'TIMED OUT' ? 88 : 62;
      }

      const margin = Math.max(48, w / 2 + 12);
      packets.push({
        x: margin + Math.random() * Math.max(60, width - margin * 2),
        y: -26,
        vy: Math.max(105, baseSpeed + speedJitter),
        w,
        h: 24,
        label,
        kind,
        color,
      });
    };

    const resetGame = () => {
      packets = [];
      dots = [];
      score = 0;
      best = readBestScore();
      combo = 1;
      maxCombo = 1;
      wave = 1;
      lives = MAX_LIVES;
      caught = 0;
      slowUntil = 0;
      flashUntil = 0;
      shakePower = 0;
      spawnAcc = 0;
      gameOver = false;
      newRecord = false;
      lastTs = performance.now();
      pushHud(true);
      if (ctx && rafId === 0) {
        rafId = requestAnimationFrame(tick);
      }
    };
    restartRef.current = resetGame;

    const tick = (ts: number) => {
      rafId = 0;
      if (!ctx) return;
      const dt = Math.min(0.05, Math.max(0.001, (ts - lastTs) / 1000));
      lastTs = ts;

      const paddleY = height - 40;
      const keySpeed = 480;
      if (!gameOver) {
        if (moveLeft) paddleX -= keySpeed * dt;
        if (moveRight) paddleX += keySpeed * dt;
        paddleX = Math.max(
          PADDLE_WIDTH / 2 + 8,
          Math.min(width - PADDLE_WIDTH / 2 - 8, paddleX),
        );

        const spawnInterval = Math.max(0.32, 0.92 - (wave - 1) * 0.08);
        spawnAcc += dt;
        if (spawnAcc >= spawnInterval) {
          spawnAcc -= spawnInterval;
          spawnPacket();
        }
      }

      const nowMs = Date.now();
      const slowActive = nowMs < slowUntil;

      ctx.clearRect(0, 0, width, height);
      ctx.save();
      if (shakePower > 0.2) {
        ctx.translate(
          (Math.random() - 0.5) * shakePower * 2,
          (Math.random() - 0.5) * shakePower * 2,
        );
        shakePower *= 0.86;
      } else {
        shakePower = 0;
      }

      // Subtle background grid
      ctx.strokeStyle = 'rgba(148, 163, 184, 0.06)';
      ctx.lineWidth = 1;
      for (let gx = 0; gx < width; gx += 64) {
        ctx.beginPath();
        ctx.moveTo(gx, 0);
        ctx.lineTo(gx, height);
        ctx.stroke();
      }

      if (nowMs < flashUntil) {
        ctx.fillStyle = 'rgba(251, 191, 36, 0.14)';
        ctx.fillRect(0, 0, width, height);
      }

      const pLeft = paddleX - PADDLE_WIDTH / 2;
      const pRight = paddleX + PADDLE_WIDTH / 2;
      const pTop = paddleY - PADDLE_HEIGHT / 2;
      const pBottom = paddleY + PADDLE_HEIGHT / 2;

      for (let i = packets.length - 1; i >= 0; i--) {
        const pk = packets[i];
        if (!gameOver) {
          const mult = pk.kind === 'bad' && slowActive ? 0.5 : 1;
          pk.y += pk.vy * mult * dt;
        }

        const halfW = pk.w / 2;
        const halfH = pk.h / 2;
        const hitPaddle =
          !gameOver &&
          pk.x + halfW >= pLeft &&
          pk.x - halfW <= pRight &&
          pk.y + halfH >= pTop &&
          pk.y - halfH <= pBottom;

        if (hitPaddle) {
          packets.splice(i, 1);
          if (pk.kind === 'good') {
            caught += 1;
            score += 10 * combo;
            combo = Math.min(5, combo + 1);
            maxCombo = Math.max(maxCombo, combo);
            wave = 1 + Math.floor(score / 150);
            spawnBurst(pk.x, pk.y, pk.color, 10);
            playArcadeCatch(combo);
          } else if (pk.kind === 'bad') {
            lives = Math.max(0, lives - 1);
            combo = 1;
            shakePower = 10;
            spawnBurst(pk.x, pk.y, palette.danger, 16);
            playArcadeHit();
            if (lives === 0) {
              gameOver = true;
              if (score > best) {
                best = score;
                newRecord = true;
                saveBestScore(best);
              }
              playArcadeGameOver();
            }
          } else if (pk.kind === 'boost_slow') {
            slowUntil = nowMs + 5000;
            score += 25;
            spawnBurst(pk.x, pk.y, palette.warn, 14);
            playArcadeBoost();
          } else if (pk.kind === 'boost_desync') {
            flashUntil = nowMs + 220;
            score += 50;
            for (let j = packets.length - 1; j >= 0; j--) {
              if (packets[j].kind === 'bad') {
                spawnBurst(packets[j].x, packets[j].y, palette.warn, 10);
                packets.splice(j, 1);
              }
            }
            spawnBurst(pk.x, pk.y, palette.warn, 18);
            playArcadeBoost();
          } else if (pk.kind === 'boost_ttl') {
            if (lives < MAX_LIVES) {
              lives += 1;
            } else {
              score += 75;
            }
            spawnBurst(pk.x, pk.y, palette.warn, 14);
            playArcadeBoost();
          }
          if (score > best && !gameOver) {
            best = score;
            newRecord = true;
            saveBestScore(best);
          }
          wave = 1 + Math.floor(score / 150);
          pushHud(true);
          continue;
        }

        if (pk.y > height + 36) {
          packets.splice(i, 1);
          continue;
        }

        // Draw packet pill
        const rx = pk.x - halfW;
        const ry = pk.y - halfH;
        const rad = 6;
        ctx.fillStyle = 'rgba(15, 23, 42, 0.92)';
        ctx.strokeStyle = pk.color;
        ctx.lineWidth = pk.kind.startsWith('boost_') ? 2 : 1.5;
        ctx.beginPath();
        ctx.roundRect(rx, ry, pk.w, pk.h, rad);
        ctx.fill();
        ctx.stroke();

        ctx.fillStyle = pk.color;
        ctx.font = '600 11px ui-monospace, SFMono-Regular, Menlo, monospace';
        ctx.textAlign = 'center';
        ctx.textBaseline = 'middle';
        ctx.fillText(pk.label, pk.x, pk.y + 0.5);
      }

      // Draw router paddle
      ctx.fillStyle = 'rgba(15, 23, 42, 0.96)';
      ctx.strokeStyle = slowActive ? palette.warn : palette.accent;
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.roundRect(pLeft, pTop, PADDLE_WIDTH, PADDLE_HEIGHT, 6);
      ctx.fill();
      ctx.stroke();
      ctx.fillStyle = slowActive ? palette.warn : '#e2e8f0';
      ctx.font = '700 10px ui-monospace, SFMono-Regular, Menlo, monospace';
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText('TACHYON', paddleX, paddleY + 0.5);

      // Particles
      for (let i = dots.length - 1; i >= 0; i--) {
        const d = dots[i];
        d.x += d.vx;
        d.y += d.vy;
        d.vy += 0.08;
        d.alpha -= 0.032;
        if (d.alpha <= 0) {
          dots.splice(i, 1);
          continue;
        }
        ctx.save();
        ctx.globalAlpha = Math.max(0, d.alpha);
        ctx.fillStyle = d.color;
        ctx.beginPath();
        ctx.arc(d.x, d.y, 2.2, 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();
      }

      ctx.restore();
      pushHud(false);
      rafId = requestAnimationFrame(tick);
    };

    const onPointerMove = (ev: PointerEvent) => {
      if (!canvas) return;
      const rect = canvas.getBoundingClientRect();
      const localX = rect.width > 0 ? ev.clientX - rect.left : ev.clientX;
      paddleX = Math.max(
        PADDLE_WIDTH / 2 + 8,
        Math.min(width - PADDLE_WIDTH / 2 - 8, localX),
      );
    };
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === 'ArrowLeft' || ev.code === 'KeyA') moveLeft = true;
      if (ev.key === 'ArrowRight' || ev.code === 'KeyD') moveRight = true;
    };
    const onKeyUp = (ev: KeyboardEvent) => {
      if (ev.key === 'ArrowLeft' || ev.code === 'KeyA') moveLeft = false;
      if (ev.key === 'ArrowRight' || ev.code === 'KeyD') moveRight = false;
    };

    window.addEventListener('resize', syncSize);
    window.addEventListener('pointermove', onPointerMove, { passive: true });
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('keyup', onKeyUp);
    if (ctx) {
      rafId = requestAnimationFrame(tick);
    }

    return () => {
      if (rafId !== 0) cancelAnimationFrame(rafId);
      window.removeEventListener('resize', syncSize);
      window.removeEventListener('pointermove', onPointerMove);
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('keyup', onKeyUp);
    };
  }, []);

  return (
    <div
      class="ty-holiday-overlay ty-holiday-window-wrap"
      data-holiday-overlay="arcade"
      role="dialog"
      aria-label="Packet Defender"
    >
      <div class="ty-holiday-window ty-holiday-arcade-win">
        <div class="ty-holiday-arcade__hud">
          <span class="ty-holiday-arcade__title">Packet Defender</span>
          <span class="ty-holiday-arcade__stat">
            {tr('Счёт', 'Score')}: <strong>{hud.score}</strong>
          </span>
          <span class="ty-holiday-arcade__stat">
            {tr('Комбо', 'Combo')}: <strong>x{hud.combo}</strong>
          </span>
          <span class="ty-holiday-arcade__stat">
            {tr('Волна', 'Wave')}: <strong>{hud.wave}</strong>
          </span>
          <span class="ty-holiday-arcade__stat">
            {tr('Туннели', 'Tunnels')}:{' '}
            <span class="ty-holiday-arcade__lives" aria-label={`${hud.lives}/${MAX_LIVES}`}>
              {Array.from({ length: MAX_LIVES }, (_, idx) => (
                <span
                  key={idx}
                  class={`ty-holiday-arcade__life${idx < hud.lives ? ' is-active' : ''}`}
                />
              ))}
            </span>
          </span>
          <span class="ty-holiday-arcade__stat">
            {tr('Рекорд', 'Best')}: <strong>{hud.best}</strong>
          </span>
          {hud.slowActive && (
            <span class="ty-holiday-arcade__badge">0 ms</span>
          )}
          <div class="ty-holiday-arcade__actions">
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              onClick={onToggleMute}
            >
              {muted ? tr('Звук: выкл', 'Sound: off') : tr('Звук: вкл', 'Sound: on')}
            </button>
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              onClick={handleRestart}
            >
              {tr('Заново', 'Restart')}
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
        <div class="ty-holiday-arcade__stage">
          <canvas ref={canvasRef} class="ty-holiday-arcade__canvas" aria-hidden="true" />
          {hud.gameOver && (
            <div class="ty-holiday-arcade__modal" role="alertdialog" aria-label={tr('Игра окончена', 'Game over')}>
              <h3>{tr('Сессия завершена', 'Session ended')}</h3>
              <div class="ty-holiday-arcade__summary">
                <div>
                  <span>{tr('Итоговый счёт', 'Final score')}</span>
                  <strong>{hud.score}</strong>
                </div>
                <div>
                  <span>{tr('Рекорд', 'Best')}</span>
                  <strong>
                    {hud.best}
                    {hud.newRecord ? ` (${tr('новый', 'new')})` : ''}
                  </strong>
                </div>
                <div>
                  <span>{tr('Поймано пакетов', 'Packets caught')}</span>
                  <strong>{hud.caught}</strong>
                </div>
                <div>
                  <span>{tr('Макс. комбо', 'Max combo')}</span>
                  <strong>x{hud.maxCombo}</strong>
                </div>
              </div>
              <div class="ty-holiday-arcade__modal-actions">
                <button type="button" class="btn btn-primary" onClick={handleRestart}>
                  {tr('Играть снова', 'Play again')}
                </button>
                <button type="button" class="btn btn-secondary" onClick={onClose}>
                  {tr('Закрыть', 'Close')}
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
