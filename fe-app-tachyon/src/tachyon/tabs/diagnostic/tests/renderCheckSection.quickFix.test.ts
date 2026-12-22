/* eslint-disable @typescript-eslint/no-explicit-any */
import { describe, expect, it, vi } from 'vitest';

vi.hoisted(() => {
  function makeEl(
    tag: string,
    attrs?: Record<string, any>,
    children?: any,
  ): any {
    const el: any = {
      tagName: tag.toUpperCase(),
      attrs: attrs || {},
      style: {} as Record<string, string>,
      children: [] as any[],
      textContent: '',
      disabled: false,
      className: attrs?.class || '',
      listeners: {} as Record<string, Array<(e: any) => void>>,
      classList: {
        classes: new Set<string>(
          String(attrs?.class || '')
            .split(/\s+/)
            .filter(Boolean),
        ),
        add(c: string) {
          el.classList.classes.add(c);
        },
        remove(c: string) {
          el.classList.classes.delete(c);
        },
        contains(c: string) {
          return el.classList.classes.has(c);
        },
      },
      addEventListener(type: string, fn: (e: any) => void) {
        if (!el.listeners[type]) el.listeners[type] = [];
        el.listeners[type].push(fn);
      },
      appendChild(child: any) {
        el.children.push(child);
        return child;
      },
      querySelector(sel: string): any {
        const cls = sel.startsWith('.') ? sel.slice(1) : sel;
        if (el.classList.contains(cls)) return el;
        for (const c of el.children) {
          if (c && typeof c.querySelector === 'function') {
            const found = c.querySelector(sel);
            if (found) return found;
          }
        }
        return null;
      },
      click(e?: any) {
        const evt = e || { stopPropagation: vi.fn() };
        if (typeof el.attrs.click === 'function') {
          el.attrs.click(evt);
        }
        (el.listeners.click || []).forEach((fn: any) => fn(evt));
        return evt;
      },
    };
    const arr = Array.isArray(children)
      ? children
      : children !== undefined && children !== null
        ? [children]
        : [];
    for (const c of arr) {
      if (typeof c === 'string' || typeof c === 'number') {
        el.textContent += String(c);
      } else if (c) {
        el.children.push(c);
      }
    }
    return el;
  }

  (globalThis as any)._ = (s: string) => s;
  (globalThis as any).E = makeEl;
});

vi.mock('../../../../icons', () => {
  const icon = () => ({
    tagName: 'SVG',
    children: [],
    classList: { add() {}, remove() {}, contains: () => false },
  });
  return {
    renderCheckIcon24: icon,
    renderCircleAlertIcon24: icon,
    renderCircleCheckIcon24: icon,
    renderCircleSlashIcon24: icon,
    renderCircleXIcon24: icon,
    renderLoaderCircleIcon24: icon,
    renderTriangleAlertIcon24: icon,
    renderXIcon24: icon,
  };
});

vi.mock('../../../helpers/i18n', () => ({
  tr: (_ru: string, en: string) => en,
}));

import {
  clearExpandedCheckCards,
  renderCheckSection,
} from '../partials/renderCheckSection';

describe('renderCheckSection quick-fix button', () => {
  it('calls onQuickFix and stops event propagation on click', () => {
    clearExpandedCheckCards();
    const onQuickFix = vi.fn();
    const card = renderCheckSection({
      order: 1,
      code: 'dns',
      title: 'DNS',
      description: 'Failed',
      state: 'error',
      quickFix: {
        id: 'restart_core_dns',
        label: 'Restart DNS',
        riskTier: 'disruptive',
      },
      items: [
        {
          state: 'error',
          key: 'DNS on router',
          value: 'Not responding',
          quickFix: { id: 'restart_core_dns', label: 'Restart DNS' },
        },
      ],
      onQuickFix,
    }) as any;

    const btn = card.querySelector('.tachyon_diagnostic_alert__fix-btn');
    expect(btn).toBeTruthy();
    const stopPropagation = vi.fn();
    btn.click({ stopPropagation });
    expect(stopPropagation).toHaveBeenCalledTimes(1);
    expect(onQuickFix).toHaveBeenCalledWith(
      { id: 'restart_core_dns', label: 'Restart DNS', riskTier: 'disruptive' },
      'dns',
    );
  });
});
