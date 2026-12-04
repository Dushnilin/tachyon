/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeEach, describe, expect, it, vi } from 'vitest';

const _mocks = vi.hoisted(() => {
  class MockMutationObserver {
    observe() {}
    disconnect() {}
    takeRecords() {
      return [];
    }
  }
  (globalThis as any).MutationObserver = MockMutationObserver;

  function createDummyElement(tag: string) {
    return {
      tagName: tag.toUpperCase(),
      children: [] as any[],
      style: {} as Record<string, string>,
      textContent: '',
      innerHTML: '',
      setAttribute() {},
      getAttribute() {
        return null;
      },
      addEventListener() {},
      querySelectorAll: function () {
        return [];
      },
      querySelector: function () {
        return null;
      },
      replaceChildren: function (...nodes: any[]) {
        (this as any).children = nodes;
      },
      appendChild: function (node: any) {
        (this as any).children.push(node);
      },
      append: function (...nodes: any[]) {
        nodes.forEach((node) => (this as any).children.push(node));
      },
      classList: {
        add() {},
        remove() {},
      },
    };
  }

  (globalThis as any).document = {
    body: createDummyElement('body') as any,
    createElement: (tag: string) => createDummyElement(tag) as any,
    createElementNS: (_ns: string, tag: string) =>
      createDummyElement(tag) as any,
    createTextNode: (text: string) => ({ textContent: text }),
    getElementById: () => null,
    querySelector: () => null,
    querySelectorAll: () => [],
    execCommand: vi.fn().mockReturnValue(true),
  };

  (globalThis as any).E = (tag: string, attrs?: any, children?: any) => {
    const el = (globalThis as any).document.createElement(tag);
    if (attrs) {
      const { style, ...rest } = attrs;
      Object.assign(el, rest);
      if (style && typeof style === 'string') {
        el.style.cssText = style;
      }
    }
    if (children) {
      if (Array.isArray(children)) {
        children.forEach((c) => {
          if (c) el.appendChild(typeof c === 'string' ? { textContent: c } : c);
        });
      } else {
        el.appendChild(
          typeof children === 'string' ? { textContent: children } : children,
        );
      }
    }
    return el;
  };

  (globalThis as any)._ = (msg: string) => msg;

  return {};
});

vi.mock('../../../services/tab.service', () => ({
  TabService: {
    getInstance: () => ({ isActive: () => true }),
  },
}));

import {
  FIX_LABELS,
  getAiDoctorHistory,
  getDeviceIcon,
  getFixLabel,
  renderAiDoctorModal,
  saveAiDoctorHistory,
} from '../partials/renderAiDoctorModal';
import { renderAiDoctorMarkdown } from '../partials/renderAiDoctorMarkdown';

describe('renderAiDoctorModal helpers', () => {
  let mockStorage: Record<string, string>;

  beforeEach(() => {
    mockStorage = {};
    (globalThis as unknown as { localStorage: unknown }).localStorage = {
      getItem: vi.fn((key: string) => mockStorage[key] ?? null),
      setItem: vi.fn((key: string, value: string) => {
        mockStorage[key] = value;
      }),
      removeItem: vi.fn((key: string) => {
        delete mockStorage[key];
      }),
      clear: vi.fn(() => {
        mockStorage = {};
      }),
    };
  });

  it('saves and reads history capped at 5 entries', () => {
    for (let i = 1; i <= 7; i++) {
      saveAiDoctorHistory({
        timestamp: `10:0${i}`,
        report: `Report ${i}`,
        quickFixes: [`fix_${i}`],
      });
    }

    const history = getAiDoctorHistory();
    expect(history).toHaveLength(5);
    // Most recent is entry 7
    expect(history[0].report).toBe('Report 7');
    expect(history[4].report).toBe('Report 3');
  });

  it('maps device icon based on hostname', () => {
    expect((getDeviceIcon('Samsung-TV-LivingRoom') as any)?.tagName).toBe(
      'SVG',
    );
    expect((getDeviceIcon('iPhone-15-Pro') as any)?.tagName).toBe('SVG');
    expect((getDeviceIcon('MacBook-Pro') as any)?.tagName).toBe('SVG');
    expect((getDeviceIcon('Playstation-5') as any)?.tagName).toBe('SVG');
    expect((getDeviceIcon('SmartPlug-102') as any)?.tagName).toBe('SVG');
  });

  it('has readable labels for common fixes', () => {
    expect(FIX_LABELS.doctor_fix).toBeDefined();
    expect(FIX_LABELS.start_tachyon_core).toBeDefined();
    expect(FIX_LABELS.rebuild_rules).toBeDefined();
    expect(FIX_LABELS.restore_native_internet).toBeDefined();
    expect(getFixLabel('doctor_fix')).toBe(
      'Auto-repair config & IPv6 rules (doctor --fix)',
    );
    expect(getFixLabel('start_tachyon_core')).toBe('Start Tachyon Core');
    expect(getFixLabel('restart_tachyon_core_dns')).toBe(
      'Restart Tachyon Core DNS',
    );
  });

  it('renders modal with root cause nodes and report', () => {
    const showModalMock = vi.fn();
    (globalThis as unknown as { ui: unknown }).ui = {
      showModal: showModalMock,
      hideModal: vi.fn(),
    };

    renderAiDoctorModal({
      report: 'All subsystems operational. No issues detected.',
      quickFixes: ['doctor_fix', 'start_tachyon_core'],
      backendNodes: [
        { name: 'WAN', status: 'OK' },
        { name: 'DNS', status: 'OK' },
        { name: 'Tachyon Core', status: 'OK' },
        { name: 'nftables', status: 'OK' },
      ],
    });

    expect(showModalMock).toHaveBeenCalled();
  });

  it('renders markdown report safely into structured elements without breaking snake_case', () => {
    const nodes = renderAiDoctorMarkdown(
      [
        '### Заголовок отчёта',
        '- **Ядро `tachyon-core`**: _локальный режим_',
        '- **[ПОДАВЛЕНО: dns_resolving_ok]** _Ошибок нет_',
        'Обычная <script>alert(1)</script> строка',
      ].join('\n'),
      (globalThis as any).E,
    );

    expect(nodes.some((n: any) => n.tagName === 'H3')).toBe(true);
    const list = nodes.find((n: any) => n.tagName === 'UL');
    expect(list).toBeDefined();
    expect(list.children).toHaveLength(2);
    const serialized = JSON.stringify(nodes);
    expect(serialized).toContain('dns_resolving_ok');
    expect(serialized).toContain('<script>alert(1)</script>');
    expect(nodes.every((n: any) => n.tagName !== 'SCRIPT')).toBe(true);
  });
});
