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
  withCore: boolean,
): void {
  const targetLabel = targetEdition === 'light' ? 'Light' : 'Full';
  const currentLabel = preflight.current_edition === 'light' ? 'Light' : 'Full';
  const summaryText = withCore
    ? tr(
        `Переключить панель (${currentLabel} -> ${targetLabel}) и ядро tachyon-core на редакцию ${targetLabel}?`,
        `Switch panel (${currentLabel} -> ${targetLabel}) and tachyon-core to the ${targetLabel} edition?`,
      )
    : tr(
        `Переключить панель (${currentLabel} -> ${targetLabel}) без изменения редакции ядра tachyon-core?`,
        `Switch panel (${currentLabel} -> ${targetLabel}) while keeping the current tachyon-core edition?`,
      );

  const children: Node[] = [
    E('p', { style: 'margin:0 0 12px;line-height:1.5;' }, summaryText),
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
  ];

  if (Array.isArray(preflight.warnings) && preflight.warnings.length > 0) {
    children.push(
      E(
        'ul',
        { class: 'tachyon-edition-confirm-warnings' },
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
      void executeEditionSwitch(targetEdition, withCore);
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
  const currentBadgeLabel = state.currentEdition === 'light' ? 'Light' : 'Full';
  const coreLabel =
    state.coreEdition === 'light'
      ? 'Light'
      : state.coreEdition === 'full'
        ? 'Full'
        : state.coreEdition;

  const bodyNodes: Node[] = [
    E('div', { class: 'tachyon_updates-page__component__header' }, [
      E('div', { class: 'tachyon_updates-page__component__header-main' }, [
        E(
          'b',
          { class: 'tachyon_updates-page__component__title' },
          tr('Редакция панели и ядра', 'Panel & Core Edition'),
        ),
        E(
          'span',
          {
            class: `tachyon-badge tachyon-edition-badge tachyon-edition-badge--${state.currentEdition}`,
          },
          currentBadgeLabel,
        ),
      ]),
      E('div', { class: 'tachyon_updates-page__component__header-tools' }, [
        E(
          'span',
          { class: 'tachyon_updates-page__component__header-version' },
          `${tr('Ядро', 'Core')}: ${coreLabel}`,
        ),
      ]),
    ]),
    E(
      'div',
      { class: 'tachyon-edition-card__desc' },
      state.currentEdition === 'light'
        ? tr(
            'Клиентская редакция Light: маршрутизация, подписки, балансировщики, Split-DNS и диагностика сети без серверных входящих соединений и дополнительных сервисов.',
            'Client-only Light edition: routing, subscriptions, balancers, Split-DNS and network diagnostics without inbound server hosting or extra modules.',
          )
        : tr(
            'Полная редакция Full: клиентская маршрутизация, входящие серверы, семейные профили, Telegram-бот и расширенные модули анализа.',
            'Full edition: client routing, inbound servers, family profiles, Telegram bot and extended diagnostic modules.',
          ),
    ),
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
            disabled: Boolean(opts.disabled) || editionPreflightBusy,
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

  const withCoreCheckbox = E('input', {
    id: 'tachyon-edition-with-core',
    type: 'checkbox',
    checked: editionSwitchWithCore ? true : undefined,
    disabled: Boolean(opts.disabled) || editionPreflightBusy || undefined,
    change: (ev: Event) => {
      editionSwitchWithCore = Boolean(
        (ev.currentTarget as HTMLInputElement | null)?.checked,
      );
    },
  });
  if (
    typeof HTMLInputElement !== 'undefined' &&
    withCoreCheckbox instanceof HTMLInputElement
  ) {
    withCoreCheckbox.checked = editionSwitchWithCore;
  }

  const switchButton = renderButton({
    text:
      state.targetEdition === 'light'
        ? tr('Переключить на Light', 'Switch to Light')
        : tr('Переключить на Full', 'Switch to Full'),
    loading: editionPreflightBusy,
    disabled: Boolean(opts.disabled) || editionPreflightBusy,
    onClick: () =>
      void handleSwitchClick(
        state.targetEdition,
        editionSwitchWithCore,
        opts.onRerender,
      ),
  });

  bodyNodes.push(
    E('div', { class: 'tachyon-edition-card__controls' }, [
      E(
        'label',
        {
          class: 'tachyon-edition-card__checkbox-label',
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
      switchButton,
    ]),
  );

  return E(
    'div',
    {
      id: 'tachyon_updates-edition-card',
      class:
        'tachyon_updates-page__component tachyon_updates-page__edition-card',
    },
    bodyNodes,
  );
}
