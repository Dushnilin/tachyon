// @ts-nocheck
/* eslint-disable */
export type SubscriptionExpiryStatus =
  | 'valid'
  | 'expired'
  | 'not_provided'
  | 'update_error';

export interface SubscriptionExpiryInput {
  expire?: number | null;
  updatedAt?: number | null;
  updateError?: string | null;
  nowSec?: number;
  isRu?: boolean;
}

export interface SubscriptionExpiryDisplay {
  status: SubscriptionExpiryStatus;
  label: string;
  value: string;
  formattedDate?: string;
  isExpired: boolean;
  isWarning: boolean;
  updatedAtText?: string;
}

function pad2(n: number): string {
  return n < 10 ? `0${n}` : String(n);
}

function formatUtcOffset(date: Date): string {
  const offsetMin = -date.getTimezoneOffset();
  const sign = offsetMin >= 0 ? '+' : '-';
  const abs = Math.abs(offsetMin);
  const hh = Math.floor(abs / 60);
  const mm = abs % 60;
  return mm === 0 ? `UTC${sign}${hh}` : `UTC${sign}${hh}:${pad2(mm)}`;
}

export function normalizeUnixSeconds(
  raw?: number | string | null,
): number | undefined {
  if (raw === undefined || raw === null || raw === '') return undefined;
  const num = Number(raw);
  if (!Number.isFinite(num) || num <= 0) return undefined;
  return num > 1e12 ? Math.floor(num / 1000) : Math.floor(num);
}

export function formatLocalDateTimeWithTz(
  unixSeconds?: number | string | null,
): string | undefined {
  const sec = normalizeUnixSeconds(unixSeconds);
  if (sec === undefined) return undefined;
  const date = new Date(sec * 1000);
  if (Number.isNaN(date.getTime())) return undefined;
  const y = date.getFullYear();
  const m = pad2(date.getMonth() + 1);
  const d = pad2(date.getDate());
  const hh = pad2(date.getHours());
  const mm = pad2(date.getMinutes());
  return `${y}-${m}-${d} ${hh}:${mm} (${formatUtcOffset(date)})`;
}

export function formatSubscriptionExpiryState(
  input: SubscriptionExpiryInput,
): SubscriptionExpiryDisplay {
  const isRu = Boolean(input.isRu);
  const nowSec =
    typeof input.nowSec === 'number' && Number.isFinite(input.nowSec)
      ? input.nowSec
      : Math.floor(Date.now() / 1000);
  const expireSec = normalizeUnixSeconds(input.expire);
  const formattedDate =
    expireSec !== undefined ? formatLocalDateTimeWithTz(expireSec) : undefined;
  const updatedAtText = formatLocalDateTimeWithTz(input.updatedAt);
  const errText = String(input.updateError || '').trim();

  if (errText) {
    return {
      status: 'update_error',
      label: isRu ? 'Обновление' : 'Update',
      value: isRu ? 'Не удалось обновить' : 'Update failed',
      formattedDate,
      isExpired: expireSec !== undefined && expireSec <= nowSec,
      isWarning: true,
      updatedAtText,
    };
  }

  if (expireSec === undefined || !formattedDate) {
    return {
      status: 'not_provided',
      label: isRu ? 'Срок действия' : 'Expires',
      value: isRu ? 'Не передан провайдером' : 'Not provided by provider',
      isExpired: false,
      isWarning: false,
      updatedAtText,
    };
  }

  if (expireSec <= nowSec) {
    return {
      status: 'expired',
      label: isRu ? 'Истекла' : 'Expired',
      value: `${isRu ? 'Подписка истекла' : 'Subscription expired'} (${formattedDate})`,
      formattedDate,
      isExpired: true,
      isWarning: true,
      updatedAtText,
    };
  }

  return {
    status: 'valid',
    label: isRu ? 'Истекает' : 'Expires',
    value: formattedDate,
    formattedDate,
    isExpired: false,
    isWarning: false,
    updatedAtText,
  };
}
