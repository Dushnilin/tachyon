/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { store } from '../../../services/store.service';
import {
  FULL_EDITION_CAPABILITIES,
  LIGHT_EDITION_CAPABILITIES,
  getEditionCapabilities,
  hasEditionFeature,
  isLightEdition,
  isTabAllowedInEdition,
} from '../../../helpers/edition';
import {
  buildPreservedSummaryItems,
  deriveEditionCardState,
  renderEditionCard,
} from '../editionCard';

interface FakeElement {
  tagName: string;
  attrs: Record<string, string>;
  children: Array<FakeElement | string>;
  classList: {
    contains: (cls: string) => boolean;
    add: (cls: string) => void;
    remove: (cls: string) => void;
  };
  addEventListener: () => void;
  querySelector: (selector: string) => FakeElement | null;
}

function createFakeElement(
  tag: string,
  attrs: Record<string, unknown> | null,
  children?: unknown,
): FakeElement {
  const attrMap: Record<string, string> = {};
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === undefined || v === null || typeof v === 'function') continue;
      attrMap[k] = String(v);
    }
  }
  const list = Array.isArray(children)
    ? children
    : children !== undefined && children !== null
      ? [children]
      : [];
  const normChildren: Array<FakeElement | string> = list.filter(
    (c) => c !== undefined && c !== null,
  ) as Array<FakeElement | string>;

  const hasClass = (el: FakeElement, cls: string) =>
    String(el.attrs.class || '')
      .split(/\s+/)
      .includes(cls);

  const findBySelector = (
    el: FakeElement,
    selector: string,
  ): FakeElement | null => {
    const cls = selector.startsWith('.') ? selector.slice(1) : selector;
    if (
      selector.startsWith('.')
        ? hasClass(el, cls)
        : el.tagName === selector.toUpperCase()
    ) {
      return el;
    }
    for (const child of el.children) {
      if (child && typeof child === 'object') {
        const hit = findBySelector(child, selector);
        if (hit) return hit;
      }
    }
    return null;
  };

  const node: FakeElement = {
    tagName: tag.toUpperCase(),
    attrs: attrMap,
    children: normChildren,
    classList: {
      contains: (cls: string) => hasClass(node, cls),
      add: (cls: string) => {
        const cur = String(node.attrs.class || '')
          .split(/\s+/)
          .filter(Boolean);
        if (!cur.includes(cls)) cur.push(cls);
        node.attrs.class = cur.join(' ');
      },
      remove: (cls: string) => {
        node.attrs.class = String(node.attrs.class || '')
          .split(/\s+/)
          .filter((c) => c && c !== cls)
          .join(' ');
      },
    },
    addEventListener() {},
    querySelector: (sel: string) => findBySelector(node, sel),
  };
  return node;
}

describe('edition helpers and edition card', () => {
  beforeEach(() => {
    (globalThis as Record<string, unknown>)._ = (key: string) => key;
    (globalThis as Record<string, unknown>).E = (
      tag: string,
      attrs: Record<string, unknown> | null,
      children?: unknown,
    ) => createFakeElement(tag, attrs, children) as any;

    store.reset(['diagnosticsSystemInfo']);
  });

  it('defaults to full edition capabilities and allows all tabs', () => {
    expect(isLightEdition()).toBe(false);
    expect(getEditionCapabilities()).toEqual(FULL_EDITION_CAPABILITIES);
    expect(hasEditionFeature('server_inbounds')).toBe(true);
    expect(isTabAllowedInEdition('server')).toBe(true);
    expect(isTabAllowedInEdition('profile')).toBe(true);
    expect(isTabAllowedInEdition('telegram')).toBe(true);
  });

  it('hides full-only capabilities and tabs when runtime edition is light', () => {
    store.set({
      diagnosticsSystemInfo: {
        ...store.get().diagnosticsSystemInfo,
        tachyon_edition: 'light',
        core_edition: 'light',
        edition_capabilities: LIGHT_EDITION_CAPABILITIES,
      },
    });

    expect(isLightEdition()).toBe(true);
    expect(hasEditionFeature('server_inbounds')).toBe(false);
    expect(hasEditionFeature('ai_doctor')).toBe(false);
    expect(hasEditionFeature('fuzzer')).toBe(false);
    expect(hasEditionFeature('adguard_hosts')).toBe(false);
    expect(hasEditionFeature('warp_auto')).toBe(false);
    expect(isTabAllowedInEdition('server')).toBe(false);
    expect(isTabAllowedInEdition('profile')).toBe(false);
    expect(isTabAllowedInEdition('schedule')).toBe(false);
    expect(isTabAllowedInEdition('guest_mode')).toBe(false);
    expect(isTabAllowedInEdition('telegram')).toBe(false);
    expect(isTabAllowedInEdition('dashboard')).toBe(true);
    expect(isTabAllowedInEdition('section')).toBe(true);
    expect(isTabAllowedInEdition('settings')).toBe(true);
  });

  it('derives preserved summary and mismatch state cleanly', () => {
    const summary = buildPreservedSummaryItems({
      has_preserved: true,
      servers: 2,
      enabled_servers: 1,
      profiles: 1,
      schedules: 3,
      guest_mode_enabled: true,
      telegram_enabled: false,
      hosts_lists: 2,
      warp_auto_sources: 1,
    });
    expect(summary.length).toBe(6);

    const lightState = deriveEditionCardState({
      ...store.get().diagnosticsSystemInfo,
      tachyon_edition: 'light',
      core_edition: 'light',
      preserved_full_config: {
        has_preserved: true,
        servers: 1,
        enabled_servers: 0,
        profiles: 0,
        schedules: 0,
        guest_mode_enabled: false,
        telegram_enabled: true,
        hosts_lists: 0,
      },
    });
    expect(lightState.currentEdition).toBe('light');
    expect(lightState.targetEdition).toBe('full');
    expect(lightState.preservedSummaryItems.length).toBe(2);

    const mismatchEl = renderEditionCard({
      systemInfo: {
        ...store.get().diagnosticsSystemInfo,
        tachyon_edition: 'full',
        core_edition: 'light',
        core_edition_mismatch: true,
      },
      onRerender: vi.fn(),
    });
    expect(
      mismatchEl.querySelector('.tachyon-edition-banner--warn'),
    ).not.toBeNull();

    const lightEl = renderEditionCard({
      systemInfo: {
        ...store.get().diagnosticsSystemInfo,
        tachyon_edition: 'light',
        core_edition: 'light',
        preserved_full_config: {
          has_preserved: true,
          servers: 2,
          enabled_servers: 1,
          profiles: 0,
          schedules: 0,
          guest_mode_enabled: false,
          telegram_enabled: false,
          hosts_lists: 0,
        },
      },
      onRerender: vi.fn(),
    });
    expect(
      lightEl.querySelector('.tachyon-edition-banner--info'),
    ).not.toBeNull();
    expect(lightEl.querySelector('.tachyon-mode-switcher')).not.toBeNull();
    expect(
      lightEl.querySelector('.tachyon-edition-bar__checkbox-label'),
    ).toBeNull();
  });
});
