/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => {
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
      title: '',
      listeners: {} as Record<string, Array<(e: any) => void>>,
      classList: {
        add() {},
        remove() {},
      },
      addEventListener(type: string, fn: (e: any) => void) {
        if (!el.listeners[type]) el.listeners[type] = [];
        el.listeners[type].push(fn);
      },
      appendChild(child: any) {
        el.children.push(child);
        return child;
      },
      replaceChildren(...nodes: any[]) {
        el.children = nodes;
      },
      click() {
        const fakeEvent = { stopPropagation() {} };
        if (typeof el.attrs.click === 'function') {
          el.attrs.click(fakeEvent);
        }
        (el.listeners.click || []).forEach((fn: any) => fn(fakeEvent));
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
  const showModal = vi.fn();
  const hideModal = vi.fn();
  (globalThis as any).ui = { showModal, hideModal };
  return { showModal, hideModal };
});

vi.mock('../../../helpers/i18n', () => ({
  tr: (_ru: string, en: string) => en,
}));

vi.mock('../../../../helpers/copyToClipboard', () => ({
  copyToClipboard: vi.fn(async () => {}),
}));

vi.mock('../../../../helpers/showToast', () => ({
  showToast: vi.fn(),
}));

vi.mock('../quickFixClient', () => ({
  executeQuickFix: vi.fn(async () => ({
    ok: true,
    fixId: 'trim_core_memory',
    label: 'Trim core memory',
    message: 'ok',
    riskTier: 'safe',
    rolledBack: false,
    cooldownBlocked: false,
    cooldownRemainingSecs: 0,
    targetResolved: true,
    beforeFindings: 1,
    afterFindings: 0,
    durationMs: 12,
  })),
  formatFixLabel: (c: string) => c,
}));

vi.mock('../../../helpers/platformInfo', () => ({
  isFixApplicableOnPlatform: () => true,
}));

vi.mock('../../../../partials', () => ({
  renderButton: (opts: { text: string; onClick?: () => void }) => ({
    tagName: 'BUTTON',
    textContent: opts.text,
    disabled: false,
    style: {},
    classList: { add() {}, remove() {} },
    click() {
      opts.onClick?.();
    },
  }),
}));

import { renderDoctorReportModal } from '../partials/renderDoctorReportModal';

function collectText(node: any): string {
  if (!node) return '';
  if (typeof node === 'string') return node;
  let out = node.textContent || '';
  if (Array.isArray(node.children)) {
    for (const c of node.children) {
      out += ' ' + collectText(c);
    }
  }
  return out;
}

describe('renderDoctorReportModal', () => {
  beforeEach(() => {
    mocks.showModal.mockClear();
  });

  it('renders 3 tabs, config-change button, suppressed toggle, and journal entries', () => {
    renderDoctorReportModal({
      data: {
        summary: '1 issue',
        checks_passed: 9,
        checks_total: 10,
        report: '=== Report ===',
        issues: 1,
        fixed: 0,
        findings: [
          {
            id: 'low_memory',
            severity: 'warning',
            subsystem: 'memory',
            title: 'Low RAM',
            detail: 'Free 8%',
            quick_fix_id: 'trim_core_memory',
          },
          {
            id: 'dns_upstream_errors',
            severity: 'warning',
            subsystem: 'dns',
            title: 'Upstream errors',
            detail: 'Suppressed symptom',
            suppressed_by: 'wan_down',
          },
        ],
        skipped_needs_confirmation: [
          { fix_id: 'disable_flow_offloading', label: 'Disable offload' },
        ],
        incidents: [
          {
            id: 'inc-1',
            timestamp: 1700000000,
            trigger: 'auto',
            fix_id: 'trim_core_memory',
            outcome: 'verified_ok',
            before_findings: 1,
            after_findings: 0,
          },
        ],
        fixes_catalog: [{ id: 'trim_core_memory', risk_tier: 'safe' }],
      },
      onRunDoctor: async () => {},
    });

    expect(mocks.showModal).toHaveBeenCalledTimes(1);
    const root = mocks.showModal.mock.calls[0][1][0];
    const text = collectText(root);
    expect(text).toContain('Diagnostics');
    expect(text).toContain('Self-heal journal (1)');
    expect(text).toContain('Text report');
    expect(text).toContain('Apply config changes (1)');
    expect(text).toContain('Show secondary symptoms (1)');
  });
});
