// @ts-nocheck
/* eslint-disable */
import { renderButton } from '../../../../partials';
import { renderRotateCcwIcon24, renderZapIcon } from '../../../../icons';
import { TachyonShellMethods } from '../../../methods/shell';
import { getConfigSections } from '../../../methods/custom/getConfigSections';
import { showToast } from '../../../../helpers/showToast';
import { tr } from '../../../helpers/i18n';
import { TACHYON_UCI_PACKAGE } from '../../../../constants';

interface SpeedtestSnapshot {
  running?: boolean;
  done?: boolean;
  cancelled?: boolean;
  size_mb?: number;
  total_bytes?: number;
  downloaded_bytes?: number;
  elapsed_ms?: number;
  mbps?: number;
  mode?: string;
  section?: string;
  mirror?: string;
  error?: string;
}

export function renderSpeedtestModal(): void {
  const sizeSelect = E(
    'select',
    { class: 'cbi-input-select', style: 'min-width: 110px;' },
    [
      E('option', { value: '10' }, '10 MB'),
      E('option', { value: '25', selected: true }, '25 MB'),
      E('option', { value: '50' }, '50 MB'),
      E('option', { value: '100' }, '100 MB'),
    ],
  ) as HTMLSelectElement;

  const targetSelect = E(
    'select',
    { class: 'cbi-input-select', style: 'min-width: 190px;' },
    [
      E(
        'option',
        { value: 'direct', selected: true },
        tr('Прямой WAN (без прокси)', 'Direct WAN (no proxy)'),
      ),
      E(
        'option',
        { value: 'core' },
        tr('Маршрутизация Tachyon Core', 'Tachyon Core Routing'),
      ),
    ],
  ) as HTMLSelectElement;

  const appendRoutingSectionOptions = (rawSections: unknown[]) => {
    const existing = new Set(
      Array.from(targetSelect.options).map((o) => o.value),
    );
    for (const item of rawSections) {
      if (!item || typeof item !== 'object') continue;
      const sec = item as Record<string, unknown>;
      if (sec['.type'] !== 'section' || sec.enabled === '0') continue;
      const id = String(sec['.name'] || '').trim();
      if (!id || id === 'global' || id === 'default' || existing.has(id)) {
        continue;
      }
      existing.add(id);
      const label = String(sec.label || sec.name || id).trim() || id;
      const mixedPort =
        sec.mixed_proxy_enabled === '1' && sec.mixed_proxy_port
          ? ` (:${String(sec.mixed_proxy_port)})`
          : '';
      targetSelect.appendChild(
        E('option', { value: id }, `${label}${mixedPort}`),
      );
    }
  };

  try {
    if (typeof uci !== 'undefined' && typeof uci.sections === 'function') {
      const cached = uci.sections(TACHYON_UCI_PACKAGE, 'section');
      if (Array.isArray(cached) && cached.length > 0) {
        appendRoutingSectionOptions(cached);
      } else {
        void getConfigSections()
          .then((list) => appendRoutingSectionOptions(list))
          .catch(() => {});
      }
    }
  } catch {
    // ignore missing UCI context in tests
  }

  const mirrorSelect = E(
    'select',
    { class: 'cbi-input-select', style: 'min-width: 150px;' },
    [
      E('option', { value: 'selectel', selected: true }, 'Selectel (RU)'),
      E('option', { value: 'cachefly' }, 'CacheFly (CDN)'),
      E('option', { value: 'cloudflare' }, 'Cloudflare'),
      E('option', { value: 'hetzner' }, 'Hetzner (DE)'),
    ],
  ) as HTMLSelectElement;

  const progressFill = E('div', {
    style:
      'height: 100%; width: 0%; background: var(--tachyon-accent, #3b82f6); border-radius: 999px; transition: width 0.2s ease;',
  });
  const progressBar = E(
    'div',
    {
      style:
        'width: 100%; height: 10px; border-radius: 999px; background: rgba(148,163,184,0.2); overflow: hidden;',
    },
    [progressFill],
  );
  const statusEl = E(
    'div',
    { style: 'font-size: 13px; font-variant-numeric: tabular-nums;' },
    tr('Готов к запуску.', 'Ready to start.'),
  );

  let pollTimer: number | null = null;
  let running = false;

  const stopPolling = () => {
    if (pollTimer !== null) {
      window.clearInterval(pollTimer);
      pollTimer = null;
    }
  };

  const renderSnap = (snap: SpeedtestSnapshot) => {
    const total = Math.max(1, Number(snap.total_bytes || 1));
    const dl = Number(snap.downloaded_bytes || 0);
    const pct = Math.min(100, Math.round((dl / total) * 100));
    progressFill.style.width = `${pct}%`;

    const mbps = Number(snap.mbps || 0).toFixed(2);
    const dlMb = (dl / (1024 * 1024)).toFixed(1);
    const totMb = Number(snap.size_mb || 25);

    if (snap.running) {
      statusEl.textContent = `${dlMb} / ${totMb} MB (${pct}%) · ${mbps} Mbps`;
      return;
    }
    running = false;
    stopPolling();
    startBtn.removeAttribute('disabled');
    cancelBtn.setAttribute('disabled', 'disabled');

    if (snap.error) {
      statusEl.textContent = `${tr('Ошибка', 'Error')}: ${snap.error}`;
    } else if (snap.cancelled) {
      statusEl.textContent = `${tr('Отменено', 'Cancelled')} · ${dlMb} MB · ${mbps} Mbps`;
    } else if (snap.done) {
      statusEl.textContent = `${tr('Завершено', 'Completed')}: ${mbps} Mbps (${dlMb} MB, ${snap.elapsed_ms || 0} ms)`;
    }
  };

  const pollOnce = async () => {
    const res = await TachyonShellMethods.getSpeedtestStatus();
    if (res.success && res.data) {
      renderSnap(res.data);
    }
  };

  const startBtn = renderButton({
    classNames: ['cbi-button-action'],
    icon: renderZapIcon,
    text: tr('Запустить', 'Start'),
    onClick: () => {
      void (async () => {
        running = true;
        startBtn.setAttribute('disabled', 'disabled');
        cancelBtn.removeAttribute('disabled');
        progressFill.style.width = '0%';
        statusEl.textContent = tr('Запуск замера...', 'Starting speedtest...');
        const sizeMb = Number.parseInt(sizeSelect.value, 10) || 25;
        const sec = targetSelect.value.trim() || 'direct';
        const mirror = mirrorSelect.value || 'selectel';
        const res = await TachyonShellMethods.startSpeedtest(
          sizeMb,
          sec,
          mirror,
        );
        if (!res.success) {
          running = false;
          startBtn.removeAttribute('disabled');
          cancelBtn.setAttribute('disabled', 'disabled');
          showToast(
            res.error || tr('Не удалось запустить тест', 'Failed'),
            'error',
          );
          return;
        }
        if (res.data) renderSnap(res.data);
        stopPolling();
        pollTimer = window.setInterval(() => {
          void pollOnce();
        }, 500);
      })();
    },
  });

  const cancelBtn = renderButton({
    classNames: ['cbi-button-reset'],
    icon: renderRotateCcwIcon24,
    text: tr('Отмена', 'Cancel'),
    disabled: true,
    onClick: () => {
      void (async () => {
        await TachyonShellMethods.cancelSpeedtest();
        await pollOnce();
      })();
    },
  });

  const body = E(
    'div',
    { style: 'display: flex; flex-direction: column; gap: 12px;' },
    [
      E(
        'div',
        {
          style:
            'display: flex; gap: 8px; flex-wrap: wrap; align-items: center;',
        },
        [
          E('label', { style: 'font-size: 12px;' }, tr('Размер', 'Size')),
          sizeSelect,
          E('label', { style: 'font-size: 12px;' }, tr('Канал', 'Channel')),
          targetSelect,
          E('label', { style: 'font-size: 12px;' }, tr('Зеркало', 'Mirror')),
          mirrorSelect,
        ],
      ),
      progressBar,
      statusEl,
      E('div', { style: 'display: flex; gap: 8px;' }, [startBtn, cancelBtn]),
    ],
  );

  ui.showModal(
    tr(
      'Потоковый спидтест канала (10–100 МБ)',
      'Streaming Speedtest (10–100 MB)',
    ),
    [
      body,
      E('div', { class: 'right' }, [
        E(
          'button',
          {
            type: 'button',
            class: 'btn cbi-button-neutral',
            click: () => {
              if (running) {
                void TachyonShellMethods.cancelSpeedtest();
              }
              stopPolling();
              ui.hideModal();
            },
          },
          _('Close'),
        ),
      ]),
    ],
  );
}
