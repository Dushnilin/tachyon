import { showToast } from '../../../helpers/showToast';
import { renderButton } from '../../../partials';
import { getBuildEdition, normalizeEditionName } from '../../helpers/edition';
import { tr } from '../../helpers/i18n';
import { TachyonShellMethods } from '../../methods';
import { store, type StoreType } from '../../services';
import type { Tachyon } from '../../types';
import {
  getActiveProgressModalController,
  setActiveProgressModalJobId,
  showUpdateProgressModal,
} from './partials/renderUpdateProgressModal';
import { safeReloadPage } from './sessionJobs';

let editionSwitchWithCore = true;
let editionPreflightBusy = false;

export interface EditionCardState {
  currentEdition: Tachyon.EditionName;
  targetEdition: Tachyon.EditionName;
  coreEdition: string;
  coreEditionMismatch: boolean;
  preservedSummaryItems: string[];
}

export function buildPreservedSummaryItems(
  preserved?: Tachyon.PreservedFullConfig | null,
): string[] {
  if (!preserved || !preserved.has_preserved) {
    return [];
  }
  const items: string[] = [];
  if (preserved.servers > 0) {
    items.push(`${tr('серверы', 'servers')}: ${preserved.servers}`);
  }
  if (preserved.profiles > 0) {
    items.push(`${tr('профили', 'profiles')}: ${preserved.profiles}`);
  }
  if (preserved.schedules > 0) {
    items.push(`${tr('расписания', 'schedules')}: ${preserved.schedules}`);
  }
  if (preserved.guest_mode_enabled) {
    items.push(tr('гостевой режим', 'guest mode'));
  }
  if (preserved.telegram_enabled) {
    items.push('Telegram');
  }
  if (preserved.hosts_lists > 0) {
    items.push(
      `${tr('списки hosts', 'hosts lists')}: ${preserved.hosts_lists}`,
    );
  }
  if ((preserved.warp_auto_sources || 0) > 0) {
    items.push(
      `${tr('источники WARP Auto', 'WARP Auto sources')}: ${preserved.warp_auto_sources}`,
    );
  }
  return items;
}

export function deriveEditionCardState(
  systemInfo: StoreType['diagnosticsSystemInfo'],
): EditionCardState {
  const currentEdition = normalizeEditionName(
    systemInfo.tachyon_edition ||
      systemInfo.edition_capabilities?.edition ||
      getBuildEdition(),
  );
  const targetEdition: Tachyon.EditionName =
    currentEdition === 'light' ? 'full' : 'light';
  const rawCore = String(systemInfo.core_edition || '')
    .trim()
    .toLowerCase();
  const coreEdition = rawCore || _('unknown');
  const coreEditionMismatch = Boolean(systemInfo.core_edition_mismatch);
  const preservedSummaryItems =
    currentEdition === 'light'
      ? buildPreservedSummaryItems(systemInfo.preserved_full_config)
      : [];

  return {
    currentEdition,
    targetEdition,
    coreEdition,
    coreEditionMismatch,
    preservedSummaryItems,
  };
}

async function executeEditionSwitch(
  targetEdition: Tachyon.EditionName,
  withCore: boolean,
): Promise<void> {
  const targetLabel = targetEdition === 'light' ? 'Light' : 'Full';
  let modalController = getActiveProgressModalController();
  if (!modalController) {
    modalController = showUpdateProgressModal({
      component: 'tachyon',
      action: 'reinstall',
      componentTitle: `Tachyon (${targetLabel})`,
    });
  }

  try {
    const startRes = await TachyonShellMethods.switchEdition(
      targetEdition,
      withCore,
    );
    if (!startRes.success) {
      modalController.completeError(
        startRes.error ||
          tr(
            'Не удалось запустить переключение редакции',
            'Failed to start edition switch',
          ),
      );
      return;
    }

    const jobId = startRes.data.job_id || '';
    if (!jobId) {
      modalController.completeSuccess(
        startRes.data.message ||
          tr(
            'Редакция переключена. Страница будет перезагружена.',
            'Edition switched. Reloading page.',
          ),
      );
      setTimeout(() => void safeReloadPage(), 1500);
      return;
    }

    setActiveProgressModalJobId(jobId);
    modalController.startLogTracking(jobId);

    const waitRes = await TachyonShellMethods.waitComponentActionJob(
      jobId,
      'tachyon',
      'reinstall',
      undefined,
      (phase: string, message?: string) => {
        modalController?.updatePhase(phase, message);
      },
    );

    if (waitRes.success) {
      modalController.completeSuccess(
        waitRes.data?.message ||
          tr(
            'Переключение редакции завершено. Страница обновляется.',
            'Edition switch complete. Reloading page.',
          ),
      );
      setTimeout(() => void safeReloadPage(), 1500);
    } else {
      modalController.completeError(
        waitRes.error ||
          tr('Ошибка переключения редакции', 'Edition switch failed'),
      );
    }
  } catch (err) {
    modalController.completeError(
      err instanceof Error
        ? err.message
        : tr('Ошибка переключения редакции', 'Edition switch failed'),
    );
  }
}

function showEditionConfirmModal(
  preflight: Tachyon.EditionPreflightResult,
  targetEdition: Tachyon.EditionName,
  initialWithCore: boolean,
): void {
  const targetLabel = targetEdition === 'light' ? 'Light' : 'Full';
  const currentLabel = preflight.current_edition === 'light' ? 'Light' : 'Full';
  editionSwitchWithCore = initialWithCore;

  const getSummaryText = (withCore: boolean) =>
    withCore
      ? tr(
          `Переключить панель (${currentLabel} → ${targetLabel}) и ядро tachyon-core на редакцию ${targetLabel}?`,
          `Switch panel (${currentLabel} → ${targetLabel}) and tachyon-core to the ${targetLabel} edition?`,
        )
      : tr(
          `Переключить панель (${currentLabel} → ${targetLabel}) без изменения редакции ядра tachyon-core?`,
          `Switch panel (${currentLabel} → ${targetLabel}) while keeping the current tachyon-core edition?`,
        );

  const summaryEl = E(
    'p',
    { style: 'margin:0 0 10px;line-height:1.5;' },
    getSummaryText(editionSwitchWithCore),
  );

  const withCoreCheckbox = E('input', {
    id: 'tachyon-edition-with-core',
    type: 'checkbox',
    checked: editionSwitchWithCore ? true : undefined,
    change: (ev: Event) => {
      editionSwitchWithCore = Boolean(
        (ev.currentTarget as HTMLInputElement | null)?.checked,
      );
      summaryEl.textContent = getSummaryText(editionSwitchWithCore);
    },
  });
  if (
    typeof HTMLInputElement !== 'undefined' &&
    withCoreCheckbox instanceof HTMLInputElement
  ) {
    withCoreCheckbox.checked = editionSwitchWithCore;
  }

  const children: Node[] = [
    summaryEl,
    E(
      'p',
      {
        style:
          'margin:0 0 12px;font-size:12px;color:var(--text-color-medium,#888);line-height:1.45;',
      },
      tr(
        'Конфигурация сохраняется без потерь. Обратный переход доступен в любой момент.',
        'All configuration is preserved without data loss. You can switch back at any time.',
      ),
    ),
    E(
      'label',
      {
        class: 'tachyon-edition-bar__checkbox-label',
        htmlFor: 'tachyon-edition-with-core',
      },
      [
        withCoreCheckbox,
        E(
          'span',
          {},
          tr('Также переключить tachyon-core', 'Also switch tachyon-core'),
        ),
      ],
    ),
  ];

  if (Array.isArray(preflight.warnings) && preflight.warnings.length > 0) {
    children.push(
      E(
        'ul',
        {
          class: 'tachyon-edition-confirm-warnings',
          style: 'margin-top:10px;',
        },
        preflight.warnings.map((w) => E('li', {}, w)),
      ),
    );
  }

  const cancelBtn = renderButton({
    text: _('Cancel'),
    onClick: () => ui.hideModal(),
  });
  const confirmBtn = renderButton({
    classNames: ['cbi-button-save'],
    text:
      targetEdition === 'light'
        ? tr('Переключить на Light', 'Switch to Light')
        : tr('Переключить на Full', 'Switch to Full'),
    onClick: () => {
      ui.hideModal();
      void executeEditionSwitch(targetEdition, editionSwitchWithCore);
    },
  });

  children.push(
    E(
      'div',
      {
        class: 'right',
        style: 'display:flex;justify-content:flex-end;gap:8px;margin-top:14px;',
      },
      [cancelBtn, confirmBtn],
    ),
  );

  ui.showModal(
    tr(`Редакция ${targetLabel}`, `${targetLabel} Edition`),
    E('div', { class: 'tachyon-update-confirm-modal' }, children),
  );
}

async function handleSwitchClick(
  targetEdition: Tachyon.EditionName,
  withCore: boolean,
  onRerender: () => void,
): Promise<void> {
  if (editionPreflightBusy) {
    return;
  }
  editionPreflightBusy = true;
  onRerender();

  try {
    const preflightRes = await TachyonShellMethods.editionPreflight(
      targetEdition,
      withCore,
    );
    if (!preflightRes.success) {
      showToast(
        preflightRes.error ||
          tr(
            'Не удалось проверить готовность переключения редакции',
            'Failed to check edition switch readiness',
          ),
        'error',
      );
      return;
    }
    showEditionConfirmModal(preflightRes.data, targetEdition, withCore);
  } finally {
    editionPreflightBusy = false;
    onRerender();
  }
}

export function renderEditionCard(opts: {
  systemInfo?: StoreType['diagnosticsSystemInfo'];
  disabled?: boolean;
  onRerender: () => void;
}): HTMLElement {
  const sysInfo = opts.systemInfo || store.get().diagnosticsSystemInfo;
  const state = deriveEditionCardState(sysInfo);
  const busy = Boolean(opts.disabled) || editionPreflightBusy;
  const coreLabel =
    state.coreEdition === 'light'
      ? 'Light'
      : state.coreEdition === 'full'
        ? 'Full'
        : state.coreEdition;

  const editionOptions: Array<{
    value: Tachyon.EditionName;
    label: string;
    title: string;
  }> = [
    {
      value: 'full',
      label: 'Full',
      title: tr(
        'Полная редакция: клиентская маршрутизация, входящие серверы, семейные профили и Telegram-бот',
        'Full edition: client routing, inbound servers, family profiles and Telegram bot',
      ),
    },
    {
      value: 'light',
      label: 'Light',
      title: tr(
        'Облегчённая клиентская редакция без входящих серверов и дополнительных модулей',
        'Client-only Light edition without inbound server hosting or extra modules',
      ),
    },
  ];

  const modeSwitcher = E(
    'div',
    {
      class: 'tachyon-mode-switcher',
      role: 'group',
      'aria-label': tr('Редакция сборки', 'Build edition'),
    },
    editionOptions.map((opt) => {
      const active = state.currentEdition === opt.value;
      return E(
        'button',
        {
          type: 'button',
          class: `tachyon-mode-switcher__btn ${active ? 'is-active' : ''}`,
          title: opt.title,
          disabled: busy || undefined,
          click: () => {
            if (active || busy) return;
            void handleSwitchClick(
              opt.value,
              editionSwitchWithCore,
              opts.onRerender,
            );
          },
        },
        opt.label,
      );
    }),
  );

  const leftChildren: Node[] = [
    E(
      'span',
      { class: 'tachyon-edition-bar__label' },
      tr('Редакция', 'Edition'),
    ),
    modeSwitcher,
    E(
      'span',
      { class: 'tachyon-edition-bar__desc' },
      state.currentEdition === 'light'
        ? tr(
            'Клиентская: маршруты, подписки, балансировщики и диагностика без серверов',
            'Client-only: routing, subscriptions, balancers and diagnostics without servers',
          )
        : tr(
            'Полная: маршрутизация, входящие серверы, профили, Telegram-бот и диагностика',
            'Full: routing, inbound servers, profiles, Telegram bot and diagnostics',
          ),
    ),
  ];

  const mainRowChildren: Node[] = [
    E('div', { class: 'tachyon-edition-bar__left' }, leftChildren),
  ];

  if (state.coreEditionMismatch) {
    mainRowChildren.push(
      E(
        'span',
        { class: 'tachyon-edition-badge tachyon-edition-badge--warn' },
        `${tr('Ядро', 'Core')}: ${coreLabel}`,
      ),
    );
  }

  const bodyNodes: Node[] = [
    E('div', { class: 'tachyon-edition-bar__main' }, mainRowChildren),
  ];

  if (state.coreEditionMismatch) {
    bodyNodes.push(
      E(
        'div',
        { class: 'tachyon-edition-banner tachyon-edition-banner--warn' },
        [
          E(
            'div',
            { class: 'tachyon-edition-banner__text' },
            tr(
              'Установлена Light-версия tachyon-core при активных входящих серверах в конфигурации. Для запуска входящих серверов переключите ядро на Full.',
              'tachyon-core Light is installed while inbound servers are enabled in config. Switch tachyon-core to Full to start inbound servers.',
            ),
          ),
          renderButton({
            text: tr('Переключить ядро на Full', 'Switch core to Full'),
            disabled: busy,
            onClick: () =>
              void handleSwitchClick('full', true, opts.onRerender),
          }),
        ],
      ),
    );
  }

  if (state.preservedSummaryItems.length > 0) {
    bodyNodes.push(
      E(
        'div',
        { class: 'tachyon-edition-banner tachyon-edition-banner--info' },
        [
          E(
            'div',
            { class: 'tachyon-edition-banner__text' },
            tr(
              `Настройки полной редакции сохранены (${state.preservedSummaryItems.join(', ')}) и автоматически восстановятся при переходе на Full.`,
              `Full-edition configuration is preserved (${state.preservedSummaryItems.join(', ')}) and will restore automatically when switching back to Full.`,
            ),
          ),
        ],
      ),
    );
  }

  return E(
    'div',
    {
      id: 'tachyon_updates-edition-card',
      class: 'tachyon_updates-edition-bar',
    },
    bodyNodes,
  );
}
