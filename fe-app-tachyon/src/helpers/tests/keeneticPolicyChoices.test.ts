/// <reference types="vite/client" />
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  createKeeneticPolicyDynamicListWidget,
  invalidateKeeneticPolicyChoices,
  needsKeeneticTproxyHint,
  normalizeKeeneticPolicyPayload,
  policyChoiceLabel,
} from '../keeneticPolicyChoices';
import { store } from '../../tachyon/services/store.service';
import keeneticSource from '../keeneticPolicyChoices.ts?raw';

describe('keeneticPolicyChoices', () => {
  beforeEach(() => {
    store.reset();
    invalidateKeeneticPolicyChoices();
    const g = globalThis as Record<string, unknown>;
    delete g.fetch;
    delete g.ui;
    delete g.document;
  });

  describe('normalizeKeeneticPolicyPayload', () => {
    it('maps policies to labeled choices', () => {
      const result = normalizeKeeneticPolicyPayload({
        token_ok: true,
        cached: false,
        error: null,
        policies: [
          { id: 'Policy1', description: 'Tachyon' },
          { id: 'Policy2', description: 'Kids' },
        ],
      });

      expect(result.tokenOk).toBe(true);
      expect(result.cached).toBe(false);
      expect(result.error).toBe('');
      expect(result.choices).toEqual({
        Policy1: 'Tachyon (Policy1)',
        Policy2: 'Kids (Policy2)',
      });
    });

    it('returns malformed for empty or malformed payloads', () => {
      expect(normalizeKeeneticPolicyPayload(null)).toEqual({
        choices: {},
        tokenOk: false,
        cached: false,
        error: 'malformed',
      });
      expect(normalizeKeeneticPolicyPayload('nope')).toEqual({
        choices: {},
        tokenOk: false,
        cached: false,
        error: 'malformed',
      });
      expect(normalizeKeeneticPolicyPayload({})).toEqual({
        choices: {},
        tokenOk: false,
        cached: false,
        error: 'malformed',
      });
    });

    it('preserves rci_token_missing error when token_ok is false', () => {
      const result = normalizeKeeneticPolicyPayload({
        token_ok: false,
        cached: true,
        error: 'rci_token_missing',
        policies: [],
      });

      expect(result.tokenOk).toBe(false);
      expect(result.cached).toBe(true);
      expect(result.error).toBe('rci_token_missing');
      expect(result.choices).toEqual({});
    });

    it('merges savedValues missing ids as bare ids', () => {
      const result = normalizeKeeneticPolicyPayload(
        {
          token_ok: true,
          cached: false,
          error: null,
          policies: [{ id: 'Policy1', description: 'Tachyon' }],
        },
        ['Policy1', 'Policy9'],
      );

      expect(result.choices).toEqual({
        Policy1: 'Tachyon (Policy1)',
        Policy9: 'Policy9',
      });
    });
  });

  describe('policyChoiceLabel', () => {
    it('appends id in parentheses when a description is present', () => {
      expect(policyChoiceLabel('Policy1', 'Tachyon')).toBe('Tachyon (Policy1)');
    });

    it('falls back to the bare id without a description', () => {
      expect(policyChoiceLabel('Policy2')).toBe('Policy2');
      expect(policyChoiceLabel('Policy2', '')).toBe('Policy2');
    });
  });

  describe('createKeeneticPolicyDynamicListWidget gating', () => {
    it('returns a hidden node without fetching or notifying on non-Keenetic', async () => {
      store.set({
        servicesInfoWidget: {
          loading: false,
          error: null,
          data: {
            platformInfo: {
              platform: 'openwrt',
              display_name: 'OpenWrt',
              firewall: 'nftables',
              is_entware: false,
              is_keenetic: false,
            },
          },
        },
      } as never);
      const fetchSpy = vi.fn();
      (globalThis as Record<string, unknown>).fetch = fetchSpy;
      const addNotification = vi.fn();
      (globalThis as Record<string, unknown>).ui = { addNotification };
      const createElement = vi.fn((tag: string) => ({
        tagName: tag.toUpperCase(),
        className: '',
      }));
      (globalThis as Record<string, unknown>).document = { createElement };

      const node = await createKeeneticPolicyDynamicListWidget({}, 'sid', [
        'Policy1',
      ]);

      expect(node.className).toBe('hide');
      expect(createElement).toHaveBeenCalledWith('div');
      expect(fetchSpy).not.toHaveBeenCalled();
      expect(addNotification).not.toHaveBeenCalled();
    });

    it('returns a hidden node without notifying when backend reports not_keenetic', async () => {
      const fetchSpy = vi.fn().mockResolvedValue({
        json: async () => ({
          ok: false,
          token_ok: false,
          cached: true,
          error: 'not_keenetic',
          policies: [],
        }),
      });
      (globalThis as Record<string, unknown>).fetch = fetchSpy;
      const addNotification = vi.fn();
      (globalThis as Record<string, unknown>).ui = { addNotification };
      const createElement = vi.fn((tag: string) => ({
        tagName: tag.toUpperCase(),
        className: '',
      }));
      (globalThis as Record<string, unknown>).document = { createElement };

      const node = await createKeeneticPolicyDynamicListWidget({}, 'sid', [
        'Policy1',
      ]);

      expect(node.className).toBe('hide');
      expect(fetchSpy).toHaveBeenCalledTimes(1);
      expect(addNotification).not.toHaveBeenCalled();
    });
  });

  it('contains the exact Keenetic token hint text', () => {
    expect(keeneticSource).toContain(
      'Создайте токен в веб-интерфейсе Keenetic: Пользователи → Токены доступа → Добавить токен, и сохраните его в /opt/etc/tachyon-rci.token',
    );
  });
});

describe('needsKeeneticTproxyHint', () => {
  it('flags non-tproxy modes with selection', () => {
    expect(needsKeeneticTproxyHint('tun', 1)).toBe(true);
    expect(needsKeeneticTproxyHint('socks', 2)).toBe(true);
    expect(needsKeeneticTproxyHint('TUN', 1)).toBe(true);
  });
  it('stays silent for tproxy / empty mode / no selection', () => {
    expect(needsKeeneticTproxyHint('tproxy', 1)).toBe(false);
    expect(needsKeeneticTproxyHint('TPROXY', 1)).toBe(false);
    expect(needsKeeneticTproxyHint('', 1)).toBe(false);
    expect(needsKeeneticTproxyHint('tun', 0)).toBe(false);
  });
});
