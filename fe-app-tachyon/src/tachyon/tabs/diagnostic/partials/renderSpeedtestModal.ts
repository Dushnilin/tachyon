import { renderButton } from '../../../../partials';
import { renderRotateCcwIcon24, renderZapIcon } from '../../../../icons';
import { TachyonShellMethods } from '../../../methods/shell';
import { showToast } from '../../../../helpers/showToast';
import { tr } from '../../../helpers/i18n';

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

  const targetInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: 'direct',
    placeholder: 'direct / Main / section_id',
    style: 'min-width: 150px;',
  }) as HTMLInputElement;

  const mirrorSelect = E(
    'select',
    { class: 'cbi-input-select', style: 'min-width: 140px;' },
    [
      E('option', { value: 'cloudflare', selected: true }, 'Cloudflare'),
      E('option', { value: 'hetzner' }, 'Hetzner'),
      E('option', { value: 'tele2' }, 'Tele2'),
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
        const sec = targetInput.value.trim() || 'direct';
        const mirror = mirrorSelect.value || 'cloudflare';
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
          E('label', { style: 'font-size: 12px;' }, tr('Канал', 'Target')),
          targetInput,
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
