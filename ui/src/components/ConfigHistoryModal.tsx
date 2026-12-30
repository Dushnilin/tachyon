/* @tachyon-full-only:start */
import { useCallback, useEffect, useState } from 'preact/hooks';
import { apiClient } from '../api/client';
import { endpoints } from '../api/endpoints';
import { tr } from '../i18n';
import { appStore } from '../store/appStore';
import { draftStore, useDraft } from '../store/draftStore';
import { openModal } from '../store/modalStore';
import { showToast } from '../store/toastStore';
import { confirmDialog } from './ConfirmDialog';

interface ConfigDiffEntry {
  scope: string;
  target: string;
  field: string;
  kind: string;
  before: string;
  after: string;
}

interface ConfigRevisionSummary {
  id: string;
  timestamp: number;
  source: string;
  status?: string;
  status_reason?: string;
  added: number;
  changed: number;
  removed: number;
  total_changes: number;
  truncated: number;
  changes?: ConfigDiffEntry[];
}

interface HistoryPayload {
  ok?: boolean;
  revisions?: ConfigRevisionSummary[];
  lkg_available?: boolean;
  lkg_observing?: boolean;
  lkg_remaining_secs?: number;
  active_revision_id?: string;
  last_auto_rollback_reason?: string;
  last_auto_rollback_ts?: number;
  error?: string;
}

function formatScopeLabel(scope: string): string {
  switch (scope) {
    case 'settings':
      return tr('Настройки', 'Settings');
    case 'section':
      return tr('Секция', 'Section');
    case 'outbound_source':
      return tr('Источник', 'Source');
    case 'outbound_group':
      return tr('Группа', 'Group');
    case 'condition':
      return tr('Условие', 'Condition');
    case 'balancer':
      return tr('Балансировщик', 'Balancer');
    case 'server':
      return tr('Сервер', 'Server');
    case 'profile':
      return tr('Профиль', 'Profile');
    case 'schedule':
      return tr('Расписание', 'Schedule');
    case 'guest_mode':
      return tr('Гостевой режим', 'Guest mode');
    case 'telegram':
      return 'Telegram';
    case 'device':
      return tr('Устройство', 'Device');
    default:
      return scope || tr('Конфиг', 'Config');
  }
}

function formatSourceTag(source: string): string {
  if (source === 'auto_rollback') return tr('Автооткат', 'Auto-rollback');
  if (source === 'rollback') return tr('Откат', 'Rollback');
  if (source === 'smart_detect') return 'Smart Detect';
  if (source === 'subscription') return tr('Подписки', 'Subscriptions');
  if (source === 'snapshot') return tr('Снапшот', 'Snapshot');
  if (source === 'import') return tr('Импорт', 'Import');
  if (source === 'reset') return tr('Сброс', 'Reset');
  return tr('Сохранение', 'Save');
}

function formatTimestamp(ts: number): string {
  if (!ts) return '—';
  const d = new Date(ts * 1000);
  if (Number.isNaN(d.getTime())) return '—';
  return d.toLocaleString();
}

export function isSensitiveFieldName(field: string): boolean {
  const k = String(field || '')
    .trim()
    .toLowerCase();
  if (!k) return false;
  if (k === 'awg_disable_cookies') return false;
  return (
    k === 'key' ||
    k.includes('password') ||
    k.includes('secret') ||
    k.includes('token') ||
    k.includes('private_key') ||
    k.includes('preshared_key') ||
    k.includes('header_protection_key') ||
    k.includes('psk') ||
    k.includes('uuid') ||
    k.includes('auth_key') ||
    k.includes('api_key') ||
    k.includes('cookie') ||
    k.includes('short_id')
  );
}

function maskDiffValue(field: string, value: string): string {
  if (!value) return '—';
  return isSensitiveFieldName(field) ? '***' : value;
}

export interface ConfigHistoryModalContentProps {
  initialTab?: 'unsaved' | 'revisions';
  onApplied?: () => void;
}

export function ConfigHistoryModalContent({
  initialTab = 'unsaved',
  onApplied,
}: ConfigHistoryModalContentProps) {
  const { diffItems, dirtyCount, resetDraft, applyAll } = useDraft();
  const [tab, setTab] = useState<'unsaved' | 'revisions'>(initialTab);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [history, setHistory] = useState<HistoryPayload | null>(null);
  const [remainingSecs, setRemainingSecs] = useState(0);
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});

  const loadHistory = useCallback(async () => {
    setLoading(true);
    setError('');
    try {
      const raw = (await endpoints.history.list()) as HistoryPayload;
      if (raw.ok === false) {
        throw new Error(raw.error || tr('Не удалось загрузить историю', 'Failed to load history'));
      }
      setHistory(raw);
      const firstId = raw.revisions?.[0]?.id;
      if (firstId) {
        setExpandedIds((prev) => (Object.keys(prev).length > 0 ? prev : { [firstId]: true }));
      }
      setRemainingSecs(
        typeof raw.lkg_remaining_secs === 'number' && raw.lkg_remaining_secs > 0
          ? raw.lkg_remaining_secs
          : 0,
      );
    } catch (err) {
      setError(
        err instanceof Error
          ? err.message
          : tr('Не удалось загрузить историю', 'Failed to load history'),
      );
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (tab === 'revisions') {
      void loadHistory();
    }
  }, [tab, loadHistory]);

  useEffect(() => {
    if (!history?.lkg_observing || remainingSecs <= 0) return;
    const timer = window.setInterval(() => {
      setRemainingSecs((prev) => (prev > 0 ? prev - 1 : 0));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [history?.lkg_observing, remainingSecs > 0]);

  const handleApplyUnsaved = async () => {
    if (busy || dirtyCount === 0) return;
    setBusy(true);
    try {
      await applyAll();
      await appStore.refreshBootstrap();
      showToast(
        tr('Изменения сохранены и применены', 'Changes saved and applied'),
        'success',
      );
      onApplied?.();
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось применить изменения', 'Failed to apply changes'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const handleConfirmLkg = async () => {
    if (busy) return;
    setBusy(true);
    try {
      const res = await apiClient.post<{ ok?: boolean; error?: string }>('/api/lkg/confirm', {});
      if (res?.ok === false) {
        showToast(
          res.error || tr('Не удалось подтвердить конфиг', 'Failed to confirm working config'),
          'error',
        );
        return;
      }
      showToast(
        tr(
          'Текущий конфиг подтверждён как рабочий',
          'Current config confirmed as working',
        ),
        'success',
      );
      await loadHistory();
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось подтвердить конфиг', 'Failed to confirm working config'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const handleRollbackLkg = async () => {
    const ok = await confirmDialog({
      title: tr('Откатить к рабочему конфигу', 'Rollback to known-good config'),
      message: tr(
        'Текущая конфигурация будет заменена последней подтверждённой рабочей версией.',
        'Current configuration will be replaced with the last confirmed working revision.',
      ),
      confirmLabel: tr('Откатить', 'Rollback'),
      danger: true,
    });
    if (!ok) return;
    setBusy(true);
    try {
      const res = await endpoints.history.rollback('', 'before', 'lkg');
      if (res?.ok === false) {
        showToast(
          res.error || tr('Не удалось выполнить откат', 'Failed to rollback config'),
          'error',
        );
        return;
      }
      await appStore.refreshBootstrap();
      draftStore.initBaseline(appStore.getState().store);
      showToast(
        tr('Конфигурация откачена к рабочей версии', 'Rolled back to known-good config'),
        'success',
      );
      await loadHistory();
      onApplied?.();
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось выполнить откат', 'Failed to rollback config'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const handleRollbackRevision = async (
    revId: string,
    mode: 'before' | 'after' = 'before',
  ) => {
    const ok = await confirmDialog({
      title:
        mode === 'before'
          ? tr('Отменить последнее изменение', 'Undo latest change')
          : tr('Откат к ревизии', 'Rollback to revision'),
      message:
        mode === 'before'
          ? tr(
              `Откатить состояние перед ревизией ${revId}?`,
              `Revert configuration to the state before revision ${revId}?`,
            )
          : tr(
              `Восстановить конфигурацию из ревизии ${revId}?`,
              `Restore configuration from revision ${revId}?`,
            ),
      confirmLabel:
        mode === 'before'
          ? tr('Отменить', 'Undo')
          : tr('Откатить', 'Rollback'),
      danger: true,
    });
    if (!ok) return;
    setBusy(true);
    try {
      const res = await endpoints.history.rollback(revId, mode);
      if (res?.ok === false) {
        showToast(
          res.error || tr('Не удалось откатить конфигурацию', 'Failed to rollback config'),
          'error',
        );
        return;
      }
      await appStore.refreshBootstrap();
      draftStore.initBaseline(appStore.getState().store);
      showToast(
        tr(`Откат к ревизии ${revId} выполнен`, `Rolled back to ${revId}`),
        'success',
      );
      await loadHistory();
      onApplied?.();
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось откатить конфигурацию', 'Failed to rollback config'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const revisions = Array.isArray(history?.revisions) ? history.revisions : [];

  return (
    <div class="tachyon-history-modal ty-stack">
      <div class="modal-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={tab === 'unsaved'}
          data-history-tab="unsaved"
          class={`modal-tab${tab === 'unsaved' ? ' active' : ''}`}
          onClick={() => setTab('unsaved')}
        >
          {tr('Несохранённые', 'Unsaved')}
          {dirtyCount > 0 && (
            <span class="badge badge-warn" style={{ marginLeft: '6px' }}>
              {dirtyCount}
            </span>
          )}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === 'revisions'}
          data-history-tab="revisions"
          class={`modal-tab${tab === 'revisions' ? ' active' : ''}`}
          onClick={() => setTab('revisions')}
        >
          {tr('История ревизий', 'Revision History')}
        </button>
      </div>

      {tab === 'unsaved' ? (
        <div class="ty-stack">
          {diffItems.length === 0 ? (
            <div class="tachyon-history-empty">
              {tr('Нет несохранённых изменений', 'No unsaved changes')}
            </div>
          ) : (
            <div class="table-wrap">
              <table class="ty-table">
                <thead>
                  <tr>
                    <th>{tr('Раздел', 'Scope')}</th>
                    <th>{tr('Параметр', 'Field')}</th>
                    <th>{tr('Было', 'Before')}</th>
                    <th>{tr('Стало', 'After')}</th>
                  </tr>
                </thead>
                <tbody>
                  {diffItems.map((item) => (
                    <tr key={`${item.scope}:${item.key}`}>
                      <td>{formatScopeLabel(item.scope)}</td>
                      <td class="mono">{item.key}</td>
                      <td class="mono ty-muted">{maskDiffValue(item.key, item.beforeDisplay)}</td>
                      <td class="mono">{maskDiffValue(item.key, item.afterDisplay)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}

          <div class="ty-row ty-row--wrap" style={{ justifyContent: 'flex-end' }}>
            <button
              type="button"
              class="btn"
              disabled={busy || dirtyCount === 0}
              onClick={resetDraft}
            >
              {tr('Сбросить', 'Discard')}
            </button>
            <button
              type="button"
              class="btn btn-primary"
              disabled={busy || dirtyCount === 0}
              onClick={() => void handleApplyUnsaved()}
            >
              {busy
                ? tr('Применение...', 'Applying...')
                : tr('Сохранить и применить', 'Save & Apply')}
            </button>
          </div>
        </div>
      ) : (
        <div class="ty-stack">
          {history?.last_auto_rollback_reason && (
            <div class="tachyon-auth-warn" role="status">
              <strong>{tr('Выполнен автооткат:', 'Auto-rollback triggered:')}</strong>{' '}
              {history.last_auto_rollback_reason}
              {Boolean(history.last_auto_rollback_ts) && (
                <span class="ty-subtle ty-tabnum" style={{ marginLeft: '8px', fontSize: '11.5px' }}>
                  ({formatTimestamp(Number(history.last_auto_rollback_ts))})
                </span>
              )}
            </div>
          )}

          {history?.lkg_observing && (
            <div class="tachyon-history-lkg" role="status">
              <div>
                <strong>
                  {tr('Проверка конфигурации', 'Verifying configuration')}
                </strong>
                {remainingSecs > 0 && (
                  <span class="ty-tabnum" style={{ marginLeft: '6px' }}>
                    ({remainingSecs}
                    {tr('с', 's')})
                  </span>
                )}
              </div>
              <div class="ty-row">
                <button
                  type="button"
                  class="btn btn-primary"
                  disabled={busy}
                  onClick={() => void handleConfirmLkg()}
                >
                  {tr('Подтвердить', 'Confirm')}
                </button>
                <button
                  type="button"
                  class="btn btn-danger"
                  disabled={busy}
                  onClick={() => void handleRollbackLkg()}
                >
                  {tr('Откатить', 'Rollback')}
                </button>
              </div>
            </div>
          )}

          {!history?.lkg_observing && (history?.lkg_available || revisions.length > 0) && (
            <div class="tachyon-history-guard" role="status" style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
              {history?.lkg_available ? (
                <div class="tachyon-history-guard__text" style={{ fontSize: '12.5px' }}>
                  {tr(
                    'Автоматический откат на последний рабочий конфиг активен.',
                    'Automatic rollback to last working config is active.',
                  )}
                </div>
              ) : (
                <div />
              )}
              <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
                {history?.lkg_available && (
                  <button
                    type="button"
                    class="btn"
                    disabled={busy}
                    onClick={() => void handleRollbackLkg()}
                  >
                    {tr('Откатить к рабочей (LKG)', 'Rollback to LKG')}
                  </button>
                )}
                {revisions.length > 0 && (
                  <button
                    type="button"
                    class="btn"
                    data-undo-latest-btn="1"
                    disabled={busy}
                    onClick={() => void handleRollbackRevision(revisions[0].id, 'before')}
                  >
                    {tr('Отменить последнее изменение', 'Undo latest change')}
                  </button>
                )}
              </div>
            </div>
          )}

          {loading ? (
            <div class="tachyon-history-empty">
              {tr('Загрузка истории изменений...', 'Loading change history...')}
            </div>
          ) : error ? (
            <div class="tachyon-auth-error ty-row" role="alert" style={{ justifyContent: 'space-between', gap: '8px', flexWrap: 'wrap' }}>
              <span>{error}</span>
              <button
                type="button"
                class="btn btn-sm"
                data-history-retry-btn="1"
                onClick={() => void loadHistory()}
              >
                {tr('Повторить', 'Retry')}
              </button>
            </div>
          ) : revisions.length === 0 ? (
            <div class="tachyon-history-empty">
              {tr('Сохранённых ревизий пока нет', 'No saved revisions yet')}
            </div>
          ) : (
            <div class="tachyon-history-list">
              {revisions.map((rev, revIdx) => {
                const isActive =
                  Boolean(history?.active_revision_id) &&
                  rev.id === history?.active_revision_id;
                const isExpanded = Boolean(expandedIds[rev.id]);
                const changes = Array.isArray(rev.changes) ? rev.changes : [];
                const rollbackMode: 'before' | 'after' =
                  revIdx > 0 && rev.status === 'working' ? 'after' : 'before';
                const revStatus = String(rev.status ?? '').toLowerCase();
                const isCurrentChecking =
                  isActive || (revIdx === 0 && Boolean(history?.lkg_observing));
                const statusBadge =
                  revStatus === 'working'
                    ? { cls: 'badge-ok', label: tr('Рабочий', 'Working') }
                    : revStatus === 'failed'
                      ? { cls: 'badge-danger', label: tr('Нерабочий', 'Failed') }
                      : revStatus === 'checking' && isCurrentChecking
                        ? {
                            cls: 'badge-warn',
                            label:
                              history?.lkg_observing && remainingSecs > 0
                                ? tr(`Проверка (${remainingSecs}с)`, `Checking (${remainingSecs}s)`)
                                : tr('Проверка', 'Checking'),
                          }
                        : { cls: 'badge-off', label: tr('Не проверено', 'Unverified') };
                const rollbackBtnLabel =
                  revIdx === 0
                    ? tr('Отменить', 'Undo')
                    : revStatus === 'working'
                      ? tr('Восстановить рабочую', 'Restore working')
                      : tr('Откатить до изменения', 'Revert before');

                return (
                  <div key={rev.id} class="tachyon-history-rev">
                    <div class="tachyon-history-rev__head">
                      <div class="tachyon-history-rev__meta">
                        <span class="mono" style={{ fontWeight: 600 }}>
                          {rev.id}
                        </span>
                        <span class="badge badge-proto">
                          {formatSourceTag(rev.source)}
                        </span>
                        {statusBadge && (
                          <span class={`badge ${statusBadge.cls}`}>
                            {statusBadge.label}
                          </span>
                        )}
                        <span class="ty-subtle ty-tabnum" style={{ fontSize: '11.5px' }}>
                          {formatTimestamp(rev.timestamp)}
                        </span>
                      </div>
                      <div class="ty-row">
                        <span class="ty-tabnum ty-muted" style={{ fontSize: '11.5px' }}>
                          +{rev.added} ~{rev.changed} -{rev.removed}
                        </span>
                        {changes.length > 0 && (
                          <button
                            type="button"
                            class="btn"
                            onClick={() =>
                              setExpandedIds((prev) => ({
                                ...prev,
                                [rev.id]: !prev[rev.id],
                              }))
                            }
                          >
                            {isExpanded
                              ? tr('Скрыть', 'Hide')
                              : tr('Diff', 'Diff')}
                          </button>
                        )}
                        <button
                          type="button"
                          class="btn"
                          data-rollback-id={rev.id}
                          data-rollback-mode={rollbackMode}
                          disabled={busy}
                          onClick={() => void handleRollbackRevision(rev.id, rollbackMode)}
                        >
                          {rollbackBtnLabel}
                        </button>
                      </div>
                    </div>

                    {rev.status_reason && (
                      <div
                        class={`ty-hint${rev.status === 'failed' ? ' ty-bad' : ''}`}
                        style={{ marginTop: '4px', fontSize: '12px' }}
                        data-status-reason={rev.id}
                      >
                        {rev.status_reason}
                      </div>
                    )}

                    {isExpanded && changes.length > 0 && (
                      <div class="table-wrap" style={{ marginTop: '8px' }}>
                        <table class="ty-table">
                          <thead>
                            <tr>
                              <th>{tr('Раздел', 'Scope')}</th>
                              <th>{tr('Поле', 'Field')}</th>
                              <th>{tr('Было', 'Before')}</th>
                              <th>{tr('Стало', 'After')}</th>
                            </tr>
                          </thead>
                          <tbody>
                            {changes.map((ch, idx) => {
                              const beforeVal =
                                ch.kind === 'added'
                                  ? tr('отсутствовало', 'absent')
                                  : maskDiffValue(ch.field, ch.before);
                              const afterVal =
                                ch.kind === 'removed'
                                  ? tr('удалено', 'removed')
                                  : maskDiffValue(ch.field, ch.after);
                              return (
                                <tr key={`${rev.id}-${idx}`}>
                                  <td>{formatScopeLabel(ch.scope)}</td>
                                  <td class="mono">
                                    {ch.target ? `${ch.target}.${ch.field}` : ch.field}
                                  </td>
                                  <td class="mono ty-muted">{beforeVal}</td>
                                  <td class="mono">{afterVal}</td>
                                </tr>
                              );
                            })}
                          </tbody>
                        </table>
                        {rev.truncated > 0 && (
                          <div class="ty-subtle" style={{ padding: '6px 8px', fontSize: '11.5px' }}>
                            {tr(
                              `+ ещё ${rev.truncated} изменений скрыто`,
                              `+${rev.truncated} more changes hidden`,
                            )}
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export function openConfigHistoryModal(
  opts?: ConfigHistoryModalContentProps,
): string {
  return openModal({
    id: 'tachyon-history-modal',
    title: tr('История изменений и откат', 'Change history and rollback'),
    size: 'lg',
    content: <ConfigHistoryModalContent {...opts} />,
  });
}
/* @tachyon-full-only:end */
