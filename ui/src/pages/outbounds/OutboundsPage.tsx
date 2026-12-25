import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  deleteSource,
  getStore,
  refreshSource,
  saveSource,
  syncAmneziaPremium,
} from '../../api/client';
import type { OutboundSource } from '../../api/types';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Toggle } from '../../components/Controls';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import { maskPrivateText } from '../../state/privacy';
import { SourceEditorModal } from './SourceEditorModal';
import styles from './OutboundsPage.module.css';

function formatExpiry(src: OutboundSource): string {
  const endDate = src.amnezia_premium_meta?.end_date?.trim();
  if (endDate) {
    const match = /^(\d{4}-\d{2}-\d{2})/.exec(endDate);
    return match ? match[1] : endDate;
  }
  const exp = src.sub_expire_unix || src.amnezia_premium_meta?.expire_unix || 0;
  if (exp > 0) {
    return new Date(exp * 1000).toISOString().slice(0, 10);
  }
  return '—';
}

export function OutboundsPage() {
  const [sources, setSources] = useState<OutboundSource[]>([]);
  const [loading, setLoading] = useState(true);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<OutboundSource | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const store = await getStore();
      setSources(store.outbound_sources || []);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('outbounds.errSave'),
        'err',
      );
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const handleToggle = async (src: OutboundSource, next: boolean) => {
    try {
      await saveSource({ ...src, enabled: next });
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('outbounds.errSave'),
        'err',
      );
    }
  };

  const handleRefresh = async (src: OutboundSource) => {
    setBusyId(src.id);
    try {
      if (src.source_type === 'amnezia_premium') {
        const res = await syncAmneziaPremium({ source_id: src.id });
        if (!res.ok) {
          throw new Error(res.error || t('outbounds.errSync'));
        }
        if (res.warnings && res.warnings.length > 0) {
          pushToast(res.warnings.join('; '), 'warn', 6000);
        } else {
          pushToast(
            `${t('outbounds.synced')} (${res.node_count ?? 0})`,
            'ok',
          );
        }
      } else {
        const res = await refreshSource(src.id);
        pushToast(`${t('outbounds.synced')} (${res.accepted ?? 0})`, 'ok');
      }
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('outbounds.errSync'),
        'err',
        7000,
      );
      await load();
    } finally {
      setBusyId(null);
    }
  };

  const handleDelete = async (src: OutboundSource) => {
    if (!window.confirm(t('outbounds.confirmDelete', { name: src.name || src.id }))) {
      return;
    }
    try {
      await deleteSource(src.id);
      pushToast(t('outbounds.deleted'), 'ok');
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('outbounds.errSave'),
        'err',
      );
    }
  };

  const handleSave = async (payload: Partial<OutboundSource>) => {
    await saveSource(payload);
    pushToast(t('outbounds.saved'), 'ok');
    await load();
  };

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.outbounds')}</h1>
        <Button
          variant="primary"
          onClick={() => {
            setEditing(null);
            setModalOpen(true);
          }}
        >
          + {t('outbounds.add')}
        </Button>
      </div>

      <Card>
        {loading && sources.length === 0 ? (
          <p class={styles.muted}>{t('app.loading')}</p>
        ) : sources.length === 0 ? (
          <p class={styles.muted}>{t('outbounds.empty')}</p>
        ) : (
          <div class={styles.tableWrap}>
            <table class={styles.table}>
              <thead>
                <tr>
                  <th>{t('common.status')}</th>
                  <th>{t('outbounds.name')}</th>
                  <th>{t('outbounds.type')}</th>
                  <th>{t('outbounds.nodes')}</th>
                  <th>{t('outbounds.expiry')}</th>
                  <th>{t('common.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {sources.map((src) => {
                  const errText =
                    src.sub_last_error ||
                    src.amnezia_premium_meta?.last_error ||
                    '';
                  const canSync =
                    src.source_type === 'subscription' ||
                    src.source_type === 'amnezia_premium';
                  return (
                    <tr key={src.id}>
                      <td>
                        <Toggle
                          checked={src.enabled}
                          onChange={(next) => void handleToggle(src, next)}
                        />
                      </td>
                      <td>
                        <div class={styles.nameCell}>
                          <strong>{src.name || src.id}</strong>
                          {src.amnezia_premium_meta?.active_countries &&
                            src.amnezia_premium_meta.active_countries.length >
                              0 && (
                              <span class={styles.muted}>
                                {src.amnezia_premium_meta.active_countries.join(
                                  ', ',
                                )}
                              </span>
                            )}
                          {errText && (
                            <span class={styles.errInline}>
                              {maskPrivateText(errText)}
                            </span>
                          )}
                        </div>
                      </td>
                      <td>
                        <Badge tone="neutral">{src.source_type}</Badge>
                      </td>
                      <td class="tabular-nums">
                        {src.cached_nodes?.length || 0}
                      </td>
                      <td class="tabular-nums">{formatExpiry(src)}</td>
                      <td>
                        <div class={styles.rowActions}>
                          {canSync && (
                            <Button
                              size="sm"
                              disabled={busyId === src.id}
                              onClick={() => void handleRefresh(src)}
                            >
                              {busyId === src.id
                                ? t('app.loading')
                                : src.source_type === 'amnezia_premium'
                                  ? t('outbounds.sync')
                                  : t('outbounds.refresh')}
                            </Button>
                          )}
                          <Button
                            size="sm"
                            onClick={() => {
                              setEditing(src);
                              setModalOpen(true);
                            }}
                          >
                            {t('common.edit')}
                          </Button>
                          <Button
                            size="sm"
                            variant="danger"
                            onClick={() => void handleDelete(src)}
                          >
                            {t('common.delete')}
                          </Button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </Card>

      {modalOpen && (
        <SourceEditorModal
          key={editing?.id || 'new'}
          open={modalOpen}
          initial={editing}
          onClose={() => setModalOpen(false)}
          onSave={handleSave}
        />
      )}
    </div>
  );
}
