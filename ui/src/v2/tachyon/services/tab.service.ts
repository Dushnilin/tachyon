// @ts-nocheck
/* eslint-disable */
type TabInfo = {
  el: HTMLElement;
  id: string;
  active: boolean;
};

type TabChangeCallback = (activeId: string | null, allTabs: TabInfo[]) => void;

const NON_TAB_SUBTREE_TAGS = new Set([
  'TR',
  'TD',
  'TH',
  'TBODY',
  'THEAD',
  'TFOOT',
  'SPAN',
  'CODE',
  'STRONG',
  'EM',
  'SMALL',
  'SVG',
  'PATH',
  'CIRCLE',
  'RECT',
  'LINE',
  'POLYLINE',
  'POLYGON',
]);

class TabService {
  private static instance: TabService;
  private observer: MutationObserver | null = null;
  private callbacks = new Set<TabChangeCallback>();
  private lastActiveId: string | null = null;

  private constructor() {
    this.init();
  }

  public static getInstance(): TabService {
    if (!TabService.instance) {
      TabService.instance = new TabService();
    }
    return TabService.instance;
  }

  private init() {
    if (
      typeof MutationObserver === 'undefined' ||
      typeof document === 'undefined' ||
      !document?.body
    ) {
      return;
    }
    this.observer = new MutationObserver((mutations) =>
      this.handleMutations(mutations),
    );
    this.observer.observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['class'],
    });

    this.notify();
  }

  private isTabMutation(mutations: MutationRecord[]): boolean {
    for (const m of mutations) {
      if (m.type === 'attributes') {
        const el = m.target as HTMLElement;
        if (
          el.dataset?.tab !== undefined ||
          el.classList?.contains('cbi-tab') ||
          el.classList?.contains('cbi-tab-disabled')
        ) {
          return true;
        }
        continue;
      }
      for (let i = 0; i < m.addedNodes.length; i++) {
        const node = m.addedNodes[i];
        if (node instanceof HTMLElement) {
          if (
            node.dataset?.tab !== undefined ||
            node.classList?.contains('cbi-tab') ||
            node.classList?.contains('cbi-tab-disabled')
          ) {
            return true;
          }
          if (
            node.childElementCount > 0 &&
            !NON_TAB_SUBTREE_TAGS.has(node.tagName) &&
            node.querySelector?.('.cbi-tab, .cbi-tab-disabled') !== null
          ) {
            return true;
          }
        }
      }
    }
    return false;
  }

  private handleMutations(mutations: MutationRecord[]) {
    if (!this.isTabMutation(mutations)) {
      return;
    }
    this.notify();
  }

  private cleanTabId(tab: string | null | undefined): string | null {
    if (!tab) return null;
    return tab.replace(/^(?:cbi-tachyon-|tab-)/, '');
  }

  private isTopLevelTabElement(el: HTMLElement): boolean {
    if (
      el.closest?.(
        '.tachyon-global-subtabs, .tachyon-section-subtabs, .tachyon-clients-subtabs, #cbi-tachyon-settings .cbi-tabmenu, #cbi-tachyon-settings .cbi-section-node, #cbi-tachyon-settings .cbi-tabcontainer',
      )
    ) {
      return false;
    }
    const rawTab = el.dataset?.tab || '';
    if (rawTab.includes(':')) {
      return false;
    }
    return true;
  }

  private getTabsInfo(): TabInfo[] {
    const allTabs = Array.from(
      document.querySelectorAll<HTMLElement>('.cbi-tab, .cbi-tab-disabled'),
    );
    const topTabs = allTabs.filter((el) => this.isTopLevelTabElement(el));
    const tabs = topTabs.length > 0 ? topTabs : allTabs;
    return tabs.map((el) => ({
      el,
      id: this.cleanTabId(el.dataset.tab) || '',
      active:
        el.classList.contains('cbi-tab') &&
        !el.classList.contains('cbi-tab-disabled'),
    }));
  }

  private getActiveTabId(): string | null {
    const activeCandidates = Array.from(
      document.querySelectorAll<HTMLElement>('.cbi-tab:not(.cbi-tab-disabled)'),
    );
    const active =
      activeCandidates.find((el) => this.isTopLevelTabElement(el)) ||
      activeCandidates[0];
    return this.cleanTabId(active?.dataset.tab);
  }

  private notify() {
    const activeId = this.getActiveTabId();

    if (activeId !== this.lastActiveId) {
      this.lastActiveId = activeId;
      const tabs = this.getTabsInfo();
      for (const cb of this.callbacks) {
        cb(activeId, tabs);
      }
    }
  }

  public onChange(callback: TabChangeCallback): () => void {
    this.callbacks.add(callback);
    const activeId = this.getActiveTabId();
    const tabs = this.getTabsInfo();
    if (activeId !== this.lastActiveId) {
      this.lastActiveId = activeId;
      for (const cb of this.callbacks) {
        cb(activeId, tabs);
      }
    } else {
      callback(activeId, tabs);
    }
    return () => {
      this.callbacks.delete(callback);
    };
  }
}

export const TabServiceInstance = TabService.getInstance();

let appShellNavActivator: ((navKey: string) => boolean) | null = null;

export function registerAppShellNavActivator(
  fn: ((navKey: string) => boolean) | null,
): void {
  appShellNavActivator = fn;
}

export function activateAppShellNavKey(navKey: string): boolean {
  if (!navKey || typeof appShellNavActivator !== 'function') {
    return false;
  }
  return appShellNavActivator(navKey);
}
