import { afterEach } from 'vitest';

const pendingRafs = new Map<
  number,
  { timer: ReturnType<typeof setTimeout>; cb: FrameRequestCallback }
>();
let nextRafId = 1;

const rafPolyfill = (cb: FrameRequestCallback): number => {
  const id = nextRafId++;
  const timer = setTimeout(() => {
    pendingRafs.delete(id);
    cb(Date.now());
  }, 0);
  pendingRafs.set(id, { timer, cb });
  return id;
};

const cafPolyfill = (id: number): void => {
  const entry = pendingRafs.get(id);
  if (entry !== undefined) {
    clearTimeout(entry.timer);
    pendingRafs.delete(id);
  }
};

// Always install tracked RAF/CAF so preact/hooks afterPaint timers run and clear their
// companion 100ms RAF_TIMEOUT before jsdom tears down window.cancelAnimationFrame.
globalThis.requestAnimationFrame = rafPolyfill;
globalThis.cancelAnimationFrame = cafPolyfill;
if (typeof window !== 'undefined') {
  window.requestAnimationFrame = rafPolyfill;
  window.cancelAnimationFrame = cafPolyfill;
}

afterEach(() => {
  const snapshot = Array.from(pendingRafs.values());
  pendingRafs.clear();
  for (const entry of snapshot) {
    clearTimeout(entry.timer);
    entry.cb(Date.now());
  }
});
