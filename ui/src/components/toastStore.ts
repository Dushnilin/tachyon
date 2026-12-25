import { signal } from '@preact/signals';

export type ToastTone = 'info' | 'ok' | 'warn' | 'err';

export interface ToastItem {
  id: number;
  message: string;
  tone: ToastTone;
}

let seq = 1;
export const toasts = signal<ToastItem[]>([]);

export function pushToast(
  message: string,
  tone: ToastTone = 'info',
  durationMs = 3800,
): number {
  const id = seq++;
  toasts.value = [...toasts.value, { id, message, tone }];
  if (durationMs > 0) {
    setTimeout(() => dismissToast(id), durationMs);
  }
  return id;
}

export function dismissToast(id: number): void {
  toasts.value = toasts.value.filter((item) => item.id !== id);
}
