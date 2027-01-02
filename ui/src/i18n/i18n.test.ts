import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createI18nExtractState, extractTrCallsInSource } from '../../scripts/i18nExtractPlugin';
import { initI18n, resetI18nForTests, setLang, tr, useLang } from './index';
import { h, render } from 'preact';

function mockJsonResponse(body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('i18n compact array runtime', () => {
  const originalFetch = globalThis.fetch;

  beforeEach(() => {
    resetI18nForTests();
  });

  afterEach(() => {
    globalThis.fetch = originalFetch;
    resetI18nForTests();
    vi.restoreAllMocks();
  });

  it('loads ru.json string array and resolves indexed and string tr() calls', async () => {
    const fetchMock = vi.fn(async () => mockJsonResponse(['Сохранить', 'Отмена']));
    globalThis.fetch = fetchMock as typeof fetch;

    await initI18n('ru');
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(String(fetchMock.mock.calls[0]?.[0] ?? '')).toMatch(/^\/i18n\/ru\.json\?v=/);

    expect(tr(0, 'Save')).toBe('Сохранить');
    expect(tr(1, 'Cancel')).toBe('Отмена');
    expect(tr(99, 'Fallback')).toBe('Fallback');
    expect(tr(-1, 'Negative')).toBe('Negative');
    expect(tr('Сохранить', 'Save')).toBe('Сохранить');

    await setLang('en');
    expect(tr(0, 'Save')).toBe('Save');
    expect(tr('Сохранить', 'Save')).toBe('Save');
  });

  it('retries ru.json fetch once after transient failure', async () => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockRejectedValueOnce(new Error('network reset'))
      .mockResolvedValueOnce(mockJsonResponse(['Готово']));
    globalThis.fetch = fetchMock;

    await initI18n('ru');
    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(tr(0, 'Done')).toBe('Готово');
  });

  it('schedules background retry after initial failures and re-renders useLang subscribers', async () => {
    vi.useFakeTimers();
    try {
      const fetchMock = vi
        .fn<typeof fetch>()
        .mockRejectedValueOnce(new Error('e1'))
        .mockRejectedValueOnce(new Error('e2'))
        .mockResolvedValueOnce(mockJsonResponse(['Система работает']));
      globalThis.fetch = fetchMock;

      function Probe() {
        useLang();
        return h('span', null, tr(0, 'System running'));
      }
      const host = document.createElement('div');
      render(h(Probe, null), host);
      expect(host.textContent).toBe('System running');

      const initPromise = initI18n('ru');
      await vi.advanceTimersByTimeAsync(300);
      await initPromise;
      expect(fetchMock).toHaveBeenCalledTimes(2);
      expect(host.textContent).toBe('System running');

      // Background retry fires at 500ms, succeeds, and re-renders subscriber
      await vi.advanceTimersByTimeAsync(600);
      await Promise.resolve();

      expect(fetchMock).toHaveBeenCalledTimes(3);
      expect(host.textContent).toBe('Система работает');
      render(null, host);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('i18n AST extraction helper', () => {
  it('rewrites static tr() first args with deduplicated indices and leaves dynamic/shadowed calls intact', () => {
    const state = createI18nExtractState();
    const source = [
      `import { tr } from '../../i18n';`,
      `export function render(x: string, obj: { tr: (a: string, b: string) => string }) {`,
      `  const a = tr('Привет', 'Hello');`,
      `  const b = tr('Привет', 'Hi again');`,
      `  const c = tr(`,
      `    'Многострочный',`,
      `    'Multiline',`,
      `  );`,
      `  const d = tr('Нельзя \\'так\\'', "Can't do that");`,
      `  const e = tr("Он сказал \\"да\\"", 'He said "yes"');`,
      `  const f = tr(\`Статичный\`, 'Static template');`,
      `  const g = tr(\`Привет \${x}\`, \`Hello \${x}\`);`,
      `  const h = obj.tr('Не трогать', 'Do not touch');`,
      `  const shadowedParam = (tr: (ru: string, en: string) => string) => tr('Параметр', 'Param');`,
      `  const shadowedLocal = () => {`,
      `    const tr = (ru: string, en: string) => en || ru;`,
      `    return tr('Локальная', 'Local');`,
      `  };`,
      `  const shadowedVar = () => {`,
      `    if (x) {`,
      `      var tr = (ru: string, en: string) => en || ru;`,
      `    }`,
      `    return tr('Хойстинг', 'Hoisted');`,
      `  };`,
      `  return [a, b, c, d, e, f, g, h, shadowedParam, shadowedLocal, shadowedVar];`,
      `}`,
    ].join('\n');

    const res = extractTrCallsInSource(source, 'src/features/demo/Demo.tsx', state);
    expect(res.changed).toBe(true);
    expect(res.extracted).toBe(6);
    expect(state.callCount).toBe(6);
    expect(state.ruStrings).toEqual([
      'Привет',
      'Многострочный',
      "Нельзя 'так'",
      'Он сказал "да"',
      'Статичный',
    ]);
    expect(res.code).toContain(`tr(0, 'Hello')`);
    expect(res.code).toContain(`tr(0, 'Hi again')`);
    expect(res.code).toContain(`tr(\n    1,\n    'Multiline',\n  )`);
    expect(res.code).toContain(`tr(2, "Can't do that")`);
    expect(res.code).toContain(`tr(3, 'He said "yes"')`);
    expect(res.code).toContain(`tr(4, 'Static template')`);
    expect(res.code).toContain('tr(`Привет ${x}`, `Hello ${x}`)');
    expect(res.code).toContain(`obj.tr('Не трогать', 'Do not touch')`);
    expect(res.code).toContain(`tr('Параметр', 'Param')`);
    expect(res.code).toContain(`tr('Локальная', 'Local')`);
    expect(res.code).toContain(`tr('Хойстинг', 'Hoisted')`);
  });

  it('skips files that do not import tr from an i18n module', () => {
    const state = createI18nExtractState();
    const source = [
      `function tr(ru: string, en: string) { return ru || en; }`,
      `export const label = tr('Локальная', 'Local');`,
    ].join('\n');

    const res = extractTrCallsInSource(source, 'src/helpers/other.ts', state);
    expect(res.changed).toBe(false);
    expect(res.extracted).toBe(0);
    expect(state.ruStrings).toEqual([]);
  });
});
