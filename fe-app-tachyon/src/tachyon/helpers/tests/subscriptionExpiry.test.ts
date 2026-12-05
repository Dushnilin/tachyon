import { describe, expect, it } from 'vitest';
import {
  formatLocalDateTimeWithTz,
  formatSubscriptionExpiryState,
  normalizeUnixSeconds,
} from '../subscriptionExpiry';

describe('subscriptionExpiry (#693)', () => {
  const NOW = 1_796_300_000; // 2026-12-03

  it('normalizes unix seconds and millisecond timestamps safely', () => {
    expect(normalizeUnixSeconds(1796388179)).toBe(1796388179);
    expect(normalizeUnixSeconds(1796388179000)).toBe(1796388179);
    expect(normalizeUnixSeconds(0)).toBeUndefined();
    expect(normalizeUnixSeconds(-10)).toBeUndefined();
    expect(normalizeUnixSeconds(undefined)).toBeUndefined();
  });

  it('formats local date/time with explicit UTC offset', () => {
    const formatted = formatLocalDateTimeWithTz(1796388179);
    expect(formatted).toBeDefined();
    expect(formatted).toMatch(
      /^\d{4}-\d{2}-\d{2} \d{2}:\d{2} \(UTC[+-]\d+(?::\d{2})?\)$/,
    );
  });

  it('renders valid future expiry state with last successful update time', () => {
    const res = formatSubscriptionExpiryState({
      expire: NOW + 86400 * 10,
      updatedAt: NOW - 300,
      nowSec: NOW,
      isRu: true,
    });
    expect(res.status).toBe('valid');
    expect(res.isExpired).toBe(false);
    expect(res.isWarning).toBe(false);
    expect(res.label).toBe('Истекает');
    expect(res.formattedDate).toBeDefined();
    expect(res.value).toBe(res.formattedDate);
    expect(res.updatedAtText).toBeDefined();
  });

  it('renders expired state when expiry timestamp is in the past', () => {
    const res = formatSubscriptionExpiryState({
      expire: NOW - 3600,
      updatedAt: NOW - 60,
      nowSec: NOW,
      isRu: true,
    });
    expect(res.status).toBe('expired');
    expect(res.isExpired).toBe(true);
    expect(res.isWarning).toBe(true);
    expect(res.value).toContain('Подписка истекла');
    expect(res.value).toContain(res.formattedDate!);
  });

  it('distinguishes not_provided when provider omits expiry header', () => {
    const resRu = formatSubscriptionExpiryState({
      expire: undefined,
      updatedAt: NOW - 120,
      nowSec: NOW,
      isRu: true,
    });
    expect(resRu.status).toBe('not_provided');
    expect(resRu.isExpired).toBe(false);
    expect(resRu.isWarning).toBe(false);
    expect(resRu.value).toBe('Не передан провайдером');
    expect(resRu.updatedAtText).toBeDefined();

    const resEn = formatSubscriptionExpiryState({
      expire: 0,
      nowSec: NOW,
      isRu: false,
    });
    expect(resEn.status).toBe('not_provided');
    expect(resEn.value).toBe('Not provided by provider');
  });

  it('distinguishes update_error from expired and not_provided', () => {
    const resRu = formatSubscriptionExpiryState({
      expire: NOW + 3600,
      updatedAt: NOW - 7200,
      updateError: 'HTTP 502 Bad Gateway',
      nowSec: NOW,
      isRu: true,
    });
    expect(resRu.status).toBe('update_error');
    expect(resRu.isWarning).toBe(true);
    expect(resRu.value).toBe('Не удалось обновить');
    expect(resRu.updatedAtText).toBeDefined();

    const resEn = formatSubscriptionExpiryState({
      updateError: 'timeout',
      nowSec: NOW,
      isRu: false,
    });
    expect(resEn.status).toBe('update_error');
    expect(resEn.value).toBe('Update failed');
  });
});
