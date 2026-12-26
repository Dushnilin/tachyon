// @ts-nocheck
/* eslint-disable */
import { renderButton } from '../../../../partials';
import {
  renderCircleCheckBigIcon24,
  renderDownloadIcon24,
  renderRotateCcwIcon24,
} from '../../../../icons';
import { downloadAsTxt } from '../../../../helpers/downloadAsTxt';
import { showToast } from '../../../../helpers/showToast';
import { tr } from '../../../helpers/i18n';

interface AddressProbeSnapshot {
  tcp?: boolean;
  tls?: boolean;
  control_tls?: boolean;
  ttfb_ms?: number;
  rate_kbps?: number;
  verdict?: string;
  error?: string;
}

interface AddressHealthEntry {
  host: string;
  ip: string;
  state: string;
  cause: string;
  fail_count: number;
  quarantine_cycles?: number;
  quarantine_until_ms?: number;
  probe?: AddressProbeSnapshot;
  attribution?: string;
}

interface AddressHealthCounters {
  tracked?: number;
  quarantined?: number;
  flaky?: number;
  observe_only?: number;
  fail_open?: boolean;
  fail_open_remaining_ms?: number;
  unattributed_total?: number;
  flapping_total?: number;
  false_quarantine_total?: number;
}

interface AddressHealthPayload {
  ok?: boolean;
  error?: string;
  addresses?: AddressHealthEntry[];
  counters?: AddressHealthCounters;
}

interface AddressCheckResultItem {
  host?: string;
  ip: string;
  port?: number;
  tcp?: boolean;
  tls?: boolean;
  control_tls?: boolean;
  ttfb_ms?: number;
  rate_kbps?: number;
  verdict?: string;
  cause?: string;
  error?: string;
}

function formatRemainingTime(untilMs?: number): string {
  if (!untilMs || untilMs <= Date.now()) return '—';
  const remSec = Math.max(0, Math.round((untilMs - Date.now()) / 1000));
  if (remSec < 60) return `${remSec} ${tr('с', 's')}`;
  const mins = Math.floor(remSec / 60);
  const secs = remSec % 60;
  return `${mins} ${tr('м', 'm')} ${secs} ${tr('с', 's')}`;
}

export function renderAddressesModal(): void {
  const countersContainer = E('div', {
    style:
      'display: grid; grid-template-columns: repeat(auto-fit, minmax(120px, 1fr)); gap: 8px; margin-bottom: 12px;',
  });

  const hostInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    placeholder: 'rr1---sn-gvnuxaxjvh-n8me.googlevideo.com',
    style: 'width: 100%;',
  }) as HTMLInputElement;

  const ipsInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    placeholder: tr(
      'IP через запятую (необязательно)',
      'Comma-separated IPs (optional)',
    ),
    style: 'width: 100%;',
  }) as HTMLInputElement;

  const checkResultBox = E('div', {
    style: 'margin-top: 8px;',
  });

  const tableContainer = E('div', {
    style:
      'max-height: 300px; overflow-y: auto; border: 1px solid var(--border-color, #30363d); border-radius: 6px; padding: 8px;',
  });

  const statusLine = E('div', {
    style: 'font-size: 12px; opacity: 0.8; margin-bottom: 8px;',
  });

  const renderCounters = (c: AddressHealthCounters) => {
    const items: Array<[string, string | number]> = [
      [tr('На карантине', 'Quarantined'), c.quarantined ?? 0],
      [tr('Нестабильные', 'Flaky'), c.flaky ?? 0],
      [tr('Наблюдение', 'Observe Only'), c.observe_only ?? 0],
      [
        tr('Ложный карантин', 'False Quarantine'),
        c.false_quarantine_total ?? 0,
      ],
      [
        tr('Fail-Open', 'Fail-Open'),
        c.fail_open ? tr('Активен', 'Active') : tr('Выкл', 'Off'),
      ],
    ];
    countersContainer.replaceChildren(
      ...items.map(([label, val]) =>
        E(
          'div',
          {
            style:
              'padding: 8px 10px; border: 1px solid var(--border-color, #30363d); border-radius: 6px; font-variant-numeric: tabular-nums;',
          },
          [
            E('div', { style: 'font-size: 11px; opacity: 0.75;' }, label),
            E(
              'div',
              { style: 'font-size: 15px; font-weight: 600; margin-top: 2px;' },
              String(val),
            ),
          ],
        ),
      ),
    );
  };

  const runAddressCheck = async (host: string, ips: string[]) => {
    const cleanHost = host.trim();
    if (!cleanHost && ips.length === 0) {
      showToast(
        tr('Укажите домен или IP для проверки', 'Enter a host or IP to check'),
        'error',
      );
      return;
    }
    checkResultBox.replaceChildren(
      E(
        'div',
        { style: 'font-size: 12px; opacity: 0.8;' },
        tr('Выполняется проверка TCP/TLS...', 'Running TCP/TLS check...'),
      ),
    );
    try {
      const res = await fetch('/api/diagnostics/address-check', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          ...(cleanHost ? { host: cleanHost } : {}),
          ...(ips.length > 0 ? { ips } : {}),
        }),
      });
      const data = (await res.json().catch(() => null)) as {
        ok?: boolean;
        error?: string;
        results?: AddressCheckResultItem[];
      } | null;
      if (!data || data.ok === false || !Array.isArray(data.results)) {
        checkResultBox.replaceChildren(
          E(
            'div',
            { class: 'alert-message danger' },
            data?.error ||
              tr('Проверка адреса не удалась', 'Address check failed'),
          ),
        );
        return;
      }
      if (data.results.length === 0) {
        checkResultBox.replaceChildren(
          E(
            'div',
            { style: 'font-size: 12px; opacity: 0.8;' },
            tr('Адреса не найдены', 'No addresses returned'),
          ),
        );
        return;
      }
      checkResultBox.replaceChildren(
        E(
          'table',
          {
            class: 'table',
            style:
              'width: 100%; font-size: 12px; font-variant-numeric: tabular-nums;',
          },
          [
            E('tr', { class: 'tr table-titles' }, [
              E('th', { class: 'th' }, 'IP'),
              E('th', { class: 'th' }, 'TCP / TLS'),
              E('th', { class: 'th' }, 'TTFB / Rate'),
              E('th', { class: 'th' }, tr('Вердикт', 'Verdict')),
            ]),
            ...data.results.map((r) =>
              E('tr', { class: 'tr' }, [
                E('td', { class: 'td' }, E('code', {}, r.ip || '—')),
                E(
                  'td',
                  { class: 'td' },
                  `${r.tcp ? 'TCP OK' : 'TCP FAIL'} · ${r.tls ? 'TLS OK' : 'TLS FAIL'}`,
                ),
                E(
                  'td',
                  { class: 'td' },
                  `${r.ttfb_ms ?? 0} ms · ${r.rate_kbps ?? 0} KB/s`,
                ),
                E(
                  'td',
                  { class: 'td' },
                  `${r.verdict || 'unknown'}${r.cause ? ` (${r.cause})` : ''}`,
                ),
              ]),
            ),
          ],
        ),
      );
    } catch {
      checkResultBox.replaceChildren(
        E(
          'div',
          { class: 'alert-message danger' },
          tr('Сетевая ошибка при проверке', 'Network error during check'),
        ),
      );
    }
  };

  const loadAddresses = async () => {
    statusLine.textContent = tr(
      'Загрузка списка адресов...',
      'Loading addresses...',
    );
    try {
      const res = await fetch('/api/diagnostics/addresses', {
        method: 'GET',
        credentials: 'same-origin',
        cache: 'no-store',
      });
      const data = (await res
        .json()
        .catch(() => null)) as AddressHealthPayload | null;
      if (!data) {
        statusLine.textContent = tr(
          'Не удалось получить данные от ядра',
          'Failed to query core API',
        );
        return;
      }
      renderCounters(data.counters || {});
      const list = Array.isArray(data.addresses) ? data.addresses : [];
      statusLine.textContent = data.error
        ? `${tr('Ошибка', 'Error')}: ${data.error}`
        : `${tr('Отслеживаемых адресов', 'Tracked addresses')}: ${list.length}`;

      if (list.length === 0) {
        tableContainer.replaceChildren(
          E(
            'div',
            { style: 'font-size: 12px; opacity: 0.75; padding: 8px 0;' },
            tr(
              'Список проблемных или отбракованных адресов пуст.',
              'Address health table is currently empty.',
            ),
          ),
        );
        return;
      }

      tableContainer.replaceChildren(
        E(
          'table',
          {
            class: 'table',
            style:
              'width: 100%; font-size: 12px; font-variant-numeric: tabular-nums;',
          },
          [
            E('tr', { class: 'tr table-titles' }, [
              E('th', { class: 'th' }, tr('Хост', 'Host')),
              E('th', { class: 'th' }, 'IP'),
              E('th', { class: 'th' }, tr('Состояние', 'State')),
              E('th', { class: 'th' }, tr('Причина', 'Cause')),
              E('th', { class: 'th' }, tr('Отказы / Срок', 'Fails / TTL')),
              E('th', { class: 'th' }, tr('Действия', 'Actions')),
            ]),
            ...list.map((entry) => {
              const checkBtn = renderButton({
                classNames: ['cbi-button'],
                text: tr('Проверить', 'Check'),
                onClick: () => {
                  void runAddressCheck(entry.host, [entry.ip]);
                },
              });
              const releaseBtn = renderButton({
                classNames: ['cbi-button-negative'],
                text: tr('Снять', 'Release'),
                onClick: () => {
                  void (async () => {
                    await fetch(
                      `/api/diagnostics/addresses?ip=${encodeURIComponent(entry.ip)}`,
                      { method: 'DELETE', credentials: 'same-origin' },
                    );
                    await loadAddresses();
                  })();
                },
              });
              return E('tr', { class: 'tr' }, [
                E('td', { class: 'td' }, entry.host || '—'),
                E('td', { class: 'td' }, E('code', {}, entry.ip)),
                E('td', { class: 'td' }, entry.state || '—'),
                E(
                  'td',
                  { class: 'td', title: entry.attribution || '' },
                  entry.cause || '—',
                ),
                E(
                  'td',
                  { class: 'td' },
                  `${entry.fail_count ?? 0} / ${formatRemainingTime(entry.quarantine_until_ms)}`,
                ),
                E('td', { class: 'td', style: 'display: flex; gap: 4px;' }, [
                  checkBtn,
                  releaseBtn,
                ]),
              ]);
            }),
          ],
        ),
      );
    } catch {
      statusLine.textContent = tr(
        'Ошибка связи с API маршрутизатора',
        'Router API unavailable',
      );
    }
  };

  const exportFormat = async (fmt: 'hosts' | 'ipset') => {
    try {
      const res = await fetch(`/api/diagnostics/addresses?format=${fmt}`, {
        method: 'GET',
        credentials: 'same-origin',
        cache: 'no-store',
      });
      const text = await res.text();
      if (!res.ok) {
        showToast(text || tr('Ошибка выгрузки', 'Export failed'), 'error');
        return;
      }
      downloadAsTxt(text || `# empty ${fmt}\n`, `tachyon-addresses-${fmt}.txt`);
    } catch {
      showToast(
        tr('Не удалось выгрузить список', 'Failed to export list'),
        'error',
      );
    }
  };

  const checkForm = E(
    'div',
    {
      style:
        'display: grid; grid-template-columns: 1fr 1fr auto; gap: 8px; align-items: center; margin-bottom: 10px;',
    },
    [
      hostInput,
      ipsInput,
      renderButton({
        classNames: ['cbi-button-action'],
        icon: renderCircleCheckBigIcon24,
        text: tr('Проверить', 'Check'),
        onClick: () => {
          const ips = ipsInput.value
            .split(/[,\s]+/)
            .map((s) => s.trim())
            .filter(Boolean);
          void runAddressCheck(hostInput.value, ips);
        },
      }),
    ],
  );

  const modalContent = E(
    'div',
    { style: 'width: 100%; box-sizing: border-box;' },
    [
      countersContainer,
      checkForm,
      checkResultBox,
      statusLine,
      tableContainer,
      E(
        'div',
        {
          style:
            'display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 8px; margin-top: 12px;',
        },
        [
          renderButton({
            classNames: ['cbi-button'],
            icon: renderRotateCcwIcon24,
            text: tr('Обновить', 'Refresh'),
            onClick: () => void loadAddresses(),
          }),
          renderButton({
            classNames: ['cbi-button'],
            icon: renderDownloadIcon24,
            text: tr('Выгрузить hosts', 'Export hosts'),
            onClick: () => void exportFormat('hosts'),
          }),
          renderButton({
            classNames: ['cbi-button'],
            icon: renderDownloadIcon24,
            text: tr('Выгрузить ipset', 'Export ipset'),
            onClick: () => void exportFormat('ipset'),
          }),
          renderButton({
            classNames: ['cbi-button-negative'],
            text: tr('Очистить', 'Clear all'),
            onClick: () => {
              void (async () => {
                await fetch('/api/diagnostics/addresses', {
                  method: 'DELETE',
                  credentials: 'same-origin',
                });
                await loadAddresses();
              })();
            },
          }),
          renderButton({
            classNames: ['cbi-button-neutral'],
            text: _('Close'),
            onClick: () => ui.hideModal(),
          }),
        ],
      ),
    ],
  );

  ui.showModal(
    tr('Диагностика — Адреса (Address Health)', 'Diagnostics — Address Health'),
    modalContent,
  );
  void loadAddresses();
}
