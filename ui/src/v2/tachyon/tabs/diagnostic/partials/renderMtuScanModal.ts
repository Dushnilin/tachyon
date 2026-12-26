// @ts-nocheck
/* eslint-disable */
import { renderButton } from '../../../../partials';
import { renderRotateCcwIcon24 } from '../../../../icons';
import { TachyonShellMethods } from '../../../methods/shell';
import { showToast } from '../../../../helpers/showToast';
import { tr } from '../../../helpers/i18n';

interface MtuScanRow {
  mtu: number;
  payload_bytes: number;
  ok: boolean;
  latency_ms: number;
}

export function renderMtuScanModal(): void {
  const hostInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: '1.1.1.1',
    placeholder: '1.1.1.1',
    style: 'min-width: 180px;',
  }) as HTMLInputElement;

  const summaryEl = E(
    'div',
    { style: 'font-size: 13px;' },
    tr(
      'Проверяет фрагментацию DF-пакетами в диапазоне 1460..1280 байт.',
      'Probes DF-bit MTU sizes across 1460..1280 bytes.',
    ),
  );
  const tableEl = E('div');
  let latestRecommendedMtu = 0;

  const applyBtn = E(
    'button',
    {
      type: 'button',
      class: 'btn cbi-button-positive',
      style: 'display: none;',
      click: () => {
        if (!latestRecommendedMtu) return;
        try {
          uci.set(
            'tachyon',
            'settings',
            'tun_mtu',
            String(latestRecommendedMtu),
          );
          showToast(
            tr(
              `TUN MTU установлен на ${latestRecommendedMtu}. Сохраните/примените настройки.`,
              `TUN MTU set to ${latestRecommendedMtu}. Save/Apply settings.`,
            ),
            'info',
          );
        } catch (err) {
          showToast(String(err), 'error');
        }
      },
    },
    tr('Применить TUN MTU', 'Apply TUN MTU'),
  );

  const runScan = async () => {
    scanBtn.setAttribute('disabled', 'disabled');
    summaryEl.textContent = tr('Сканирование MTU...', 'Scanning MTU...');
    const res = await TachyonShellMethods.runMtuAutoScan(
      hostInput.value.trim() || '1.1.1.1',
    );
    scanBtn.removeAttribute('disabled');

    if (!res.success || !res.data) {
      summaryEl.textContent =
        res.error || tr('Ошибка сканирования MTU', 'MTU scan failed');
      return;
    }

    const recMtu = Number(res.data.recommended_mtu || 1280);
    const recWg = Number(res.data.recommended_wg_mtu || 1280);
    const allFailed = Boolean(
      (res.data as { all_failed?: boolean }).all_failed,
    );
    latestRecommendedMtu = allFailed ? 0 : recMtu;
    if (allFailed) {
      applyBtn.style.display = 'none';
      summaryEl.textContent = tr(
        `Узел ${res.data.target} не отвечает на ICMP DF-запросы. Попробуйте другой адрес (1.1.1.1, 8.8.8.8, 77.88.8.8).`,
        `Target ${res.data.target} did not reply to ICMP DF probes. Try another host (1.1.1.1, 8.8.8.8, 77.88.8.8).`,
      );
    } else {
      applyBtn.style.display = 'inline-block';
      applyBtn.textContent = tr(
        `Применить TUN MTU (${recMtu})`,
        `Apply TUN MTU (${recMtu})`,
      );

      summaryEl.textContent = tr(
        `Рекомендуемый MTU: ${recMtu} (WireGuard/AWG: ${recWg}) для ${res.data.target}`,
        `Recommended MTU: ${recMtu} (WireGuard/AWG: ${recWg}) for ${res.data.target}`,
      );
    }

    const rows = (res.data.results || []) as MtuScanRow[];
    tableEl.innerHTML = '';
    tableEl.appendChild(
      E(
        'table',
        {
          class: 'table',
          style: 'width: 100%; font-variant-numeric: tabular-nums;',
        },
        [
          E('tr', { class: 'tr table-titles' }, [
            E('th', { class: 'th' }, 'MTU'),
            E('th', { class: 'th' }, tr('ICMP Payload', 'ICMP Payload')),
            E('th', { class: 'th' }, tr('Статус', 'Status')),
            E('th', { class: 'th' }, tr('Задержка', 'Latency')),
          ]),
          ...rows.map((r) =>
            E('tr', { class: 'tr' }, [
              E('td', { class: 'td' }, String(r.mtu)),
              E('td', { class: 'td' }, `${r.payload_bytes} B`),
              E(
                'td',
                {
                  class: 'td',
                  style: r.ok
                    ? 'color: #16a34a; font-weight: 600;'
                    : 'color: #dc2626;',
                },
                r.ok ? 'OK' : tr('Потеря / DF', 'Drop / DF'),
              ),
              E('td', { class: 'td' }, r.ok ? `${r.latency_ms} ms` : '—'),
            ]),
          ),
        ],
      ),
    );
  };

  const scanBtn = renderButton({
    classNames: ['cbi-button-action'],
    icon: renderRotateCcwIcon24,
    text: tr('Сканировать MTU', 'Scan MTU'),
    onClick: () => {
      void runScan();
    },
  });

  ui.showModal(tr('Автоподбор MTU (1460..1280)', 'MtuAutoScan (1460..1280)'), [
    E('div', { style: 'display: flex; flex-direction: column; gap: 12px;' }, [
      E(
        'div',
        {
          style:
            'display: flex; gap: 8px; flex-wrap: wrap; align-items: center;',
        },
        [
          E(
            'label',
            { style: 'font-size: 12px;' },
            tr('Узел проверки', 'Target Host'),
          ),
          hostInput,
          scanBtn,
          applyBtn,
        ],
      ),
      summaryEl,
      tableEl,
    ]),
    E('div', { class: 'right' }, [
      E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button-neutral',
          click: () => ui.hideModal(),
        },
        _('Close'),
      ),
    ]),
  ]);
}
