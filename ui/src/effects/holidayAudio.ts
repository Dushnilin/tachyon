import { isHolidayMuted } from '../theme/holiday';

let audioCtx: AudioContext | null = null;
let noiseBuffer: AudioBuffer | null = null;

function getCtx(): AudioContext | null {
  if (isHolidayMuted()) return null;
  if (typeof window === 'undefined') return null;
  if (typeof navigator !== 'undefined' && /jsdom/i.test(navigator.userAgent || '')) {
    return null;
  }
  const Ctor =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctor) return null;
  try {
    if (!audioCtx) {
      audioCtx = new Ctor();
    }
    if (audioCtx.state === 'suspended') {
      void audioCtx.resume().catch(() => {});
    }
    return audioCtx;
  } catch {
    return null;
  }
}

function getNoiseBuffer(ctx: AudioContext): AudioBuffer | null {
  if (noiseBuffer && noiseBuffer.sampleRate === ctx.sampleRate) {
    return noiseBuffer;
  }
  try {
    const length = Math.floor(ctx.sampleRate * 0.3);
    const buffer = ctx.createBuffer(1, length, ctx.sampleRate);
    const data = buffer.getChannelData(0);
    for (let i = 0; i < length; i++) {
      data[i] = Math.random() * 2 - 1;
    }
    noiseBuffer = buffer;
    return buffer;
  } catch {
    return null;
  }
}

function playTone(
  type: OscillatorType,
  freqStart: number,
  freqEnd: number,
  durationSec: number,
  gainPeak: number,
  delaySec = 0,
): void {
  const ctx = getCtx();
  if (!ctx) return;
  try {
    const now = ctx.currentTime + delaySec;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = type;
    osc.frequency.setValueAtTime(freqStart, now);
    if (freqEnd !== freqStart) {
      osc.frequency.exponentialRampToValueAtTime(Math.max(20, freqEnd), now + durationSec);
    }
    gain.gain.setValueAtTime(0.0001, now);
    gain.gain.linearRampToValueAtTime(gainPeak, now + 0.01);
    gain.gain.exponentialRampToValueAtTime(0.0001, now + durationSec);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now);
    osc.stop(now + durationSec + 0.02);
  } catch {
    // Ignore autoplay/audio device errors.
  }
}

export function playFireworkLaunch(): void {
  playTone('sine', 320, 880, 0.22, 0.05);
}

export function playFireworkBurst(): void {
  const ctx = getCtx();
  if (!ctx) return;
  try {
    const now = ctx.currentTime;
    const buffer = getNoiseBuffer(ctx);
    if (buffer) {
      const src = ctx.createBufferSource();
      src.buffer = buffer;
      const filter = ctx.createBiquadFilter();
      filter.type = 'lowpass';
      filter.frequency.setValueAtTime(1200, now);
      filter.frequency.exponentialRampToValueAtTime(260, now + 0.25);
      const gain = ctx.createGain();
      gain.gain.setValueAtTime(0.09, now);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.26);
      src.connect(filter);
      filter.connect(gain);
      gain.connect(ctx.destination);
      src.start(now);
      src.stop(now + 0.28);
    }
    playTone('sine', 95, 36, 0.2, 0.08);
  } catch {
    // Ignore audio errors.
  }
}

export function playArcadeCatch(combo: number): void {
  const freq = 520 + Math.min(Math.max(combo, 0), 8) * 55;
  playTone('triangle', freq, freq * 1.15, 0.07, 0.06);
}

export function playArcadeBoost(): void {
  playTone('triangle', 523.25, 523.25, 0.09, 0.06, 0);
  playTone('triangle', 659.25, 659.25, 0.09, 0.06, 0.065);
  playTone('triangle', 783.99, 783.99, 0.14, 0.07, 0.13);
}

export function playArcadeHit(): void {
  playTone('sawtooth', 180, 75, 0.15, 0.065);
}

export function playArcadeGameOver(): void {
  playTone('triangle', 392.0, 392.0, 0.13, 0.06, 0);
  playTone('triangle', 329.63, 329.63, 0.13, 0.06, 0.12);
  playTone('triangle', 261.63, 246.94, 0.22, 0.065, 0.24);
}

export function playChimeTick(secondsLeft: number): void {
  const base = secondsLeft <= 3 ? 587.33 : 440.0;
  playTone('sine', base, base, 0.28, 0.065, 0);
  playTone('sine', base * 2, base * 2, 0.18, 0.025, 0);
}

export function playMidnightChime(): void {
  const phrase = [
    { freq: 659.25, t: 0.0, dur: 0.42 },
    { freq: 523.25, t: 0.28, dur: 0.42 },
    { freq: 587.33, t: 0.56, dur: 0.42 },
    { freq: 392.0, t: 0.84, dur: 0.72 },
  ];
  for (const n of phrase) {
    playTone('sine', n.freq, n.freq, n.dur, 0.065, n.t);
    playTone('triangle', n.freq * 2, n.freq * 2, n.dur * 0.55, 0.02, n.t);
  }
  playTone('sine', 196.0, 195.2, 1.35, 0.085, 1.28);
  playTone('triangle', 392.0, 390.5, 0.95, 0.032, 1.28);
  playTone('sine', 587.33, 586.0, 0.55, 0.016, 1.28);
}

export function playTraceHop(hopIndex: number): void {
  const freq = 440 + Math.min(Math.max(hopIndex, 0), 10) * 35;
  playTone('sine', freq, freq * 1.03, 0.045, 0.035);
}
