import { useCallback, useEffect, useState } from 'preact/hooks';
import { getConfigHistory, rollbackConfigHistory } from '../../api/client';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Modal } from '../../components/Modal';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import styles from '../sections/SectionsPage.module.css';

interface RevisionItem {
  id?: string;
  ts?: number;
  created_at?: string;
  summary?: string;
  trigger?: string;
  reason?: string;
}

export function ConfigHistoryModal({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  const [loading, setLoading] = useState(false);
  const [revisions, setRevisions] = useState<RevisionItem[]>([]);
  const [lkgAvailable, setLkgAvailable] = useState(false);
  const [lkgObserving, setLkgObserving] = useState(false);
  const [activeId, setActiveId] = useState('');
  const [rollingBack, setRollingBack] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await getConfigHistory();
      setRevisions(
        Array.isArray(res.revisions) ? (res.revisions as RevisionItem[]) : [],
      );
      setLkgAvailable(Boolean(res.lkg_available));
      setLkgObserving(Boolean(res.lkg_observing));
      setActiveId(
        typeof res.active_revision_id === 'string'
          ? res.active_revision_id
          : '',
      );
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (open) void load();
  }, [open, load]);

  const handleRollback = async (payload: {
    target?: 'lkg';
    id?: string;
    mode?: 'before' | 'after';
  }) => {
    if (!window.confirm(t('diagnostic.confirmRollback'))) return;
    setRollingBack(true);
    try {
      const res = await rollbackConfigHistory(payload);
      if (res.ok === false) {
        pushToast(
          typeof res.error === 'string' ? res.error : t('common.error'),
          'err',
        );
      } else {
        pushToast(t('diagnostic.rollbackDone'), 'ok');
        await load();
      }
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    } finally {
      setRollingBack(false);
    }
  };

  return (
    <Modal
      open={open}
      title={t('diagnostic.configHistory')}
      onClose={onClose}
      footer={
        <>
          {lkgAvailable && (
            <Button
              disabled={rollingBack}
              onClick={() => void handleRollback({ target: 'lkg' })}
            >
              {t('diagnostic.rollbackLkg')}
            </Button>
          )}
          <Button onClick={onClose}>{t('app.close')}</Button>
        </>
      }
    >
      <div class={styles.modalBody}>
        <div class={styles.headerActions}>
          <Badge tone={lkgAvailable ? 'ok' : 'neutral'}>
            LKG: {lkgAvailable ? t('common.on') : t('common.off')}
          </Badge>
          {lkgObserving && (
            <Badge tone="warn">{t('diagnostic.lkgObserving')}</Badge>
          )}
        </div>

        {loading && revisions.length === 0 ? (
          <p class={styles.muted}>{t('app.loading')}</p>
        ) : revisions.length === 0 ? (
          <p class={styles.muted}>{t('diagnostic.noRevisions')}</p>
        ) : (
          <div class={styles.tableWrap}>
            <table class={styles.table}>
              <thead>
                <tr>
                  <th>ID</th>
                  <th>{t('diagnostic.revisionInfo')}</th>
                  <th>{t('common.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {revisions.map((rev, idx) => {
                  const revId = rev.id || '';
                  const isActive = revId !== '' && revId === activeId;
                  const tsLabel =
                    rev.created_at ||
                    (rev.ts
                      ? new Date(rev.ts * 1000).toLocaleString()
                      : '');
                  return (
                    <tr key={revId || String(idx)}>
                      <td style={{ fontVariantNumeric: 'tabular-nums' }}>
                        {revId || '-'}{' '}
                        {isActive && (
                          <Badge tone="accent">{t('common.active')}</Badge>
                        )}
                      </td>
                      <td>
                        <div class={styles.nameCell}>
                          <span>
                            {rev.summary || rev.reason || rev.trigger || '-'}
                          </span>
                          {tsLabel && <span class={styles.muted}>{tsLabel}</span>}
                        </div>
                      </td>
                      <td>
                        {revId && (
                          <div class={styles.rowActions}>
                            <Button
                              size="sm"
                              disabled={rollingBack}
                              onClick={() =>
                                void handleRollback({
                                  id: revId,
                                  mode: 'before',
                                })
                              }
                            >
                              {t('diagnostic.rollbackBefore')}
                            </Button>
                          </div>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </Modal>
  );
}
