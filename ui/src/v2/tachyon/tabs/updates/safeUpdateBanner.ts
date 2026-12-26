// @ts-nocheck
/* eslint-disable */
import { showToast } from '../../../helpers/showToast';
import { renderButton } from '../../../partials';
import { tr } from '../../helpers/i18n';
import { TachyonShellMethods } from '../../methods';

export interface SafeUpdatePendingInfo {
  component: string;
  target_version: string;
  previous_version: string;
  started_at: number;
  deadline_at: number;
  confirm_mins: number;
  status: string;
}

export interface SafeUpdatePreflightInfo {
  ready: boolean;
  has_existing_backup?: boolean;
  can_create_backup?: boolean;
  has_saved_config?: boolean;
  errors?: string[];
  warnings?: string[];
}

export interface SafeUpdateStatusSnapshot {
  loaded: boolean;
  safe_update_enabled: boolean;
  safe_update_confirm_mins: 5 | 10 | 15;
  pending: boolean;
  remaining_secs: number;
  state: SafeUpdatePendingInfo | null;
  preflight: SafeUpdatePreflightInfo | null;
}

const DEFAULT_SNAPSHOT: SafeUpdateStatusSnapshot = {
  loaded: false,
  safe_update_enabled: false,
  safe_update_confirm_mins: 10,
  pending: false,
  remaining_secs: 0,
  state: null,
  preflight: null,
};

let cachedSnapshot: SafeUpdateStatusSnapshot = { ...DEFAULT_SNAPSHOT };
let actionBusy = false;
let countdownTimer: ReturnType<typeof setInterval> | null = null;

export function normalizeSafeUpdateConfirmMins(mins: unknown): 5 | 10 | 15 {
  const num = Number(mins);
  if (!Number.isFinite(num) || num <= 0) {
    return 10;
  }
  if (num <= 7) {
    return 5;
  }
  if (num <= 12) {
    return 10;
  }
  return 15;
}

export function formatRemainingTime(remainingSecs: number): string {
  const safe = Math.max(0, Math.floor(remainingSecs));
  const mins = Math.floor(safe / 60);
  const secs = safe % 60;
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}

export function getSafeUpdateSnapshot(): SafeUpdateStatusSnapshot {
  return cachedSnapshot;
}

export function setSafeUpdateSnapshotForTest(
  next: Partial<SafeUpdateStatusSnapshot>,
): void {
  cachedSnapshot = {
    ...DEFAULT_SNAPSHOT,
    ...next,
    safe_update_confirm_mins: normalizeSafeUpdateConfirmMins(
      next.safe_update_confirm_mins ??
        DEFAULT_SNAPSHOT.safe_update_confirm_mins,
    ),
  };
}

export function resetSafeUpdateBannerState(): void {
  cachedSnapshot = { ...DEFAULT_SNAPSHOT };
  actionBusy = false;
  if (countdownTimer !== null) {
    clearInterval(countdownTimer);
    countdownTimer = null;
  }
}

export async function refreshSafeUpdateStatus(
  onRerender?: () => void,
): Promise<SafeUpdateStatusSnapshot | null> {
  try {
    const res = await TachyonShellMethods.safeUpdateStatus();
    if (!res.success) {
      return null;
    }
    const data = res.data as Record<string, unknown>;
    const rawState = data.state as SafeUpdatePendingInfo | null | undefined;
    const rawPreflight = data.preflight as
      | SafeUpdatePreflightInfo
      | null
      | undefined;

    cachedSnapshot = {
      loaded: true,
      safe_update_enabled: Boolean(data.safe_update_enabled),
      safe_update_confirm_mins: normalizeSafeUpdateConfirmMins(
        data.safe_update_confirm_mins,
      ),
      pending: Boolean(data.pending),
      remaining_secs: Math.max(0, Number(data.remaining_secs ?? 0)),
      state: rawState ?? null,
      preflight: rawPreflight ?? null,
    };

    if (cachedSnapshot.pending && cachedSnapshot.remaining_secs > 0) {
      if (countdownTimer === null) {
        countdownTimer = setInterval(() => {
          if (!cachedSnapshot.pending) {
            if (countdownTimer !== null) {
              clearInterval(countdownTimer);
              countdownTimer = null;
            }
            return;
          }
          cachedSnapshot = {
            ...cachedSnapshot,
            remaining_secs: Math.max(0, cachedSnapshot.remaining_secs - 1),
          };
          onRerender?.();
        }, 1000);
      }
    } else if (countdownTimer !== null) {
      clearInterval(countdownTimer);
      countdownTimer = null;
    }

    onRerender?.();
    return cachedSnapshot;
  } catch {
    return null;
  }
}

export async function saveSafeUpdateSettings(
  enabled: boolean,
  confirmMins: 5 | 10 | 15,
  onRerender?: () => void,
): Promise<boolean> {
  if (actionBusy) {
    return false;
  }
  actionBusy = true;
  const normMins = normalizeSafeUpdateConfirmMins(confirmMins);
  try {
    if (typeof uci !== 'undefined' && typeof uci.set === 'function') {
      uci.set(
        'tachyon',
        'settings',
        'safe_update_enabled',
        enabled ? '1' : '0',
      );
      uci.set(
        'tachyon',
        'settings',
        'safe_update_confirm_mins',
        String(normMins),
      );
      if (typeof uci.save === 'function') {
        await Promise.resolve(uci.save());
      }
      const uciWithApply = uci as unknown as {
        apply?: () => Promise<unknown>;
      };
      if (typeof uciWithApply.apply === 'function') {
        await Promise.resolve(uciWithApply.apply());
      }
    }
    cachedSnapshot = {
      ...cachedSnapshot,
      loaded: true,
      safe_update_enabled: enabled,
      safe_update_confirm_mins: normMins,
    };
    showToast(
      enabled
        ? tr(
            `Безопасное обновление включено (${normMins} мин)`,
            `Safe update enabled (${normMins} min)`,
          )
        : tr('Безопасное обновление отключено', 'Safe update disabled'),
      'info',
    );
    onRerender?.();
    return true;
  } catch {
    showToast(
      tr(
        'Не удалось сохранить настройки безопасного обновления',
        'Failed to save safe update settings',
      ),
      'error',
    );
    return false;
  } finally {
    actionBusy = false;
  }
}

async function handleConfirmUpdate(onRerender?: () => void): Promise<void> {
  if (actionBusy) {
    return;
  }
  actionBusy = true;
  onRerender?.();
  try {
    const res = await TachyonShellMethods.safeUpdateConfirm();
    if (res.success) {
      showToast(
        tr(
          'Обновление подтверждено, откат отменён',
          'Update confirmed, rollback cancelled',
        ),
        'info',
      );
      await refreshSafeUpdateStatus(onRerender);
    } else {
      showToast(
        res.error ||
          tr('Не удалось подтвердить обновление', 'Failed to confirm update'),
        'error',
      );
    }
  } finally {
    actionBusy = false;
    onRerender?.();
  }
}

async function handleRollbackNow(onRerender?: () => void): Promise<void> {
  if (actionBusy) {
    return;
  }
  actionBusy = true;
  onRerender?.();
  try {
    const res = await TachyonShellMethods.safeUpdateRollback();
    if (res.success) {
      showToast(
        tr(
          'Выполнен откат к предыдущей версии',
          'Rolled back to previous version',
        ),
        'info',
      );
      await refreshSafeUpdateStatus(onRerender);
    } else {
      showToast(
        res.error ||
          tr('Не удалось выполнить откат', 'Failed to rollback update'),
        'error',
      );
    }
  } finally {
    actionBusy = false;
    onRerender?.();
  }
}

export function renderSafeUpdateBanner(opts: {
  disabled?: boolean;
  onRerender?: () => void;
}): HTMLElement {
  const snap = cachedSnapshot;
  const busy = Boolean(opts.disabled) || actionBusy;
  const children: HTMLElement[] = [];

  if (snap.pending && snap.state) {
    const compName = snap.state.component || 'tachyon-core';
    const verLabel = snap.state.target_version || '—';
    const prevLabel = snap.state.previous_version || '—';
    const remaining = formatRemainingTime(snap.remaining_secs);

    const confirmBtn = renderButton({
      text: tr('Подтвердить обновление', 'Confirm update'),
      classNames: ['cbi-button-apply'],
      disabled: busy,
      onClick: () => {
        void handleConfirmUpdate(opts.onRerender);
      },
    });

    const rollbackBtn = renderButton({
      text: tr('Откатить сейчас', 'Rollback now'),
      classNames: ['cbi-button-reset'],
      disabled: busy,
      onClick: () => {
        void handleRollbackNow(opts.onRerender);
      },
    });

    children.push(
      E(
        'div',
        {
          id: 'tachyon-safe-update-pending-banner',
          class: 'alert-message warning tachyon_updates-safe-banner',
        },
        [
          E('div', { class: 'tachyon_updates-safe-banner__info' }, [
            E(
              'strong',
              {},
              tr(
                'Ожидается подтверждение обновления',
                'Update confirmation pending',
              ),
            ),
            E(
              'div',
              { class: 'tachyon_updates-safe-banner__meta' },
              `${compName}: ${prevLabel} → ${verLabel} · ${tr('осталось', 'remaining')}: ${remaining}`,
            ),
          ]),
          E('div', { class: 'tachyon_updates-safe-banner__actions' }, [
            confirmBtn,
            rollbackBtn,
          ]),
        ],
      ),
    );
  }

  const toggleInput = E('input', {
    id: 'tachyon-safe-update-toggle',
    type: 'checkbox',
    checked: snap.safe_update_enabled || undefined,
    disabled: busy || undefined,
  }) as HTMLInputElement;
  toggleInput.checked = snap.safe_update_enabled;
  toggleInput.addEventListener('change', () => {
    void saveSafeUpdateSettings(
      toggleInput.checked,
      snap.safe_update_confirm_mins,
      opts.onRerender,
    );
  });

  const windowSelect = E(
    'select',
    {
      id: 'tachyon-safe-update-window',
      class: 'cbi-input-select',
      disabled: busy || undefined,
    },
    [5, 10, 15].map((mins) =>
      E(
        'option',
        {
          value: String(mins),
          selected: snap.safe_update_confirm_mins === mins || undefined,
        },
        `${mins} ${tr('мин', 'min')}`,
      ),
    ),
  ) as HTMLSelectElement;
  windowSelect.value = String(snap.safe_update_confirm_mins);
  windowSelect.addEventListener('change', () => {
    const nextMins = normalizeSafeUpdateConfirmMins(windowSelect.value);
    void saveSafeUpdateSettings(
      snap.safe_update_enabled,
      nextMins,
      opts.onRerender,
    );
  });

  const preflightErrors = snap.preflight?.errors ?? [];
  const preflightNode =
    snap.safe_update_enabled && snap.preflight && !snap.preflight.ready
      ? E(
          'div',
          {
            id: 'tachyon-safe-update-preflight-warn',
            class: 'tachyon_updates-safe-settings__warn',
          },
          preflightErrors.join('; ') ||
            tr(
              'Откат не готов к безопасному обновлению',
              'Rollback prerequisites are not met',
            ),
        )
      : null;

  children.push(
    E('div', { class: 'tachyon_updates-safe-settings' }, [
      E('div', { class: 'tachyon_updates-safe-settings__row' }, [
        E('label', { htmlFor: 'tachyon-safe-update-toggle' }, [
          toggleInput,
          ' ',
          tr(
            'Безопасное обновление (commit-confirm)',
            'Safe update (commit-confirm)',
          ),
        ]),
        E('label', { htmlFor: 'tachyon-safe-update-window' }, [
          tr('Окно подтверждения', 'Confirmation window'),
          ': ',
          windowSelect,
        ]),
      ]),
      ...(preflightNode ? [preflightNode] : []),
    ]),
  );

  return E(
    'div',
    { id: 'tachyon-safe-update-panel', class: 'tachyon_updates-panel' },
    children,
  );
}
