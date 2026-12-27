import { useEffect, useState } from 'preact/hooks';

export type ToastKind = 'info' | 'success' | 'warn' | 'error';

export interface ToastEntry {
  id: string;
  message: string;
  kind: ToastKind;
  durationMs: number;
}

type Listener = () => void;

let nextId = 1;
let toasts: ToastEntry[] = [];
const timers = new Map<string, ReturnType<typeof setTimeout>>();
const listeners = new Set<Listener>();

function emit(): void {
  for (const listener of listeners) {
    listener();
  }
}

export function dismissToast(id: string): void {
  const timer = timers.get(id);
  if (timer !== undefined) {
    clearTimeout(timer);
    timers.delete(id);
  }
  const prevLen = toasts.length;
  toasts = toasts.filter((t) => t.id !== id);
  if (toasts.length !== prevLen) {
    emit();
  }
}

export function showToast(
  message: string,
  kind: ToastKind = 'info',
  durationMs = 4000,
): string {
  const id = `toast-${nextId++}`;
  toasts = [...toasts, { id, message, kind, durationMs }];
  emit();
  if (durationMs > 0) {
    const timer = setTimeout(() => {
      dismissToast(id);
    }, durationMs);
    timers.set(id, timer);
  }
  return id;
}

export function getToasts(): readonly ToastEntry[] {
  return toasts;
}

export function subscribeToasts(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useToasts(): readonly ToastEntry[] {
  const [list, setList] = useState<readonly ToastEntry[]>(toasts);
  useEffect(() => {
    setList(toasts);
    return subscribeToasts(() => setList(toasts));
  }, []);
  return list;
}

export const toastStore = {
  showToast,
  dismissToast,
  getToasts,
  subscribe: subscribeToasts,
};
