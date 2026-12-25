import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  deleteSection,
  getStore,
  reorderSection,
  saveSection,
} from '../../api/client';
import type {
  BalancerItem,
  OutboundSource,
  RoutingSection,
} from '../../api/types';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input, Toggle } from '../../components/Controls';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import { SectionEditorModal } from './SectionEditorModal';
import styles from './SectionsPage.module.css';

export function SectionsPage() {
  const [sections, setSections] = useState<RoutingSection[]>([]);
  const [sources, setSources] = useState<OutboundSource[]>([]);
  const [balancers, setBalancers] = useState<BalancerItem[]>([]);
  const [query, setQuery] = useState('');
  const [loading, setLoading] = useState(true);
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<RoutingSection | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const store = await getStore();
      setSections(store.sections || []);
      setSources(store.outbound_sources || []);
      setBalancers(store.balancers || []);
    } catch (err) {
      pushToast(err instanceof Error ? err.message : t('sections.errSave'), 'err');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const handleToggle = async (sec: RoutingSection, next: boolean) => {
    try {
      await saveSection({ ...sec, enabled: next });
      await load();
    } catch (err) {
      pushToast(err instanceof Error ? err.message : t('sections.errSave'), 'err');
    }
  };

  const handleReorder = async (id: string, dir: number) => {
    try {
      await reorderSection({ id, dir });
      await load();
    } catch (err) {
      pushToast(err instanceof Error ? err.message : t('sections.errSave'), 'err');
    }
  };

  const handleDelete = async (sec: RoutingSection) => {
    const title = sec.label || sec.name || sec.id;
    if (!window.confirm(t('sections.confirmDelete', { name: title }))) return;
    try {
      await deleteSection(sec.id);
      pushToast(t('sections.deleted'), 'ok');
      await load();
    } catch (err) {
      pushToast(err instanceof Error ? err.message : t('sections.errSave'), 'err');
    }
  };

  const handleSave = async (payload: Partial<RoutingSection>) => {
    await saveSection(payload);
    pushToast(t('sections.saved'), 'ok');
    await load();
  };

  const filtered = sections.filter((s) => {
    const q = query.trim().toLowerCase();
    if (!q) return true;
    return `${s.label || ''} ${s.name || ''} ${s.id}`
      .toLowerCase()
      .includes(q);
  });

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.sections')}</h1>
        <div class={styles.headerActions}>
          <Input
            class={styles.search}
            placeholder={t('common.filter')}
            value={query}
            onInput={(ev) => setQuery((ev.target as HTMLInputElement).value)}
          />
          <Button
            variant="primary"
            onClick={() => {
              setEditing(null);
              setModalOpen(true);
            }}
          >
            + {t('sections.add')}
          </Button>
        </div>
      </div>

      <Card>
        {loading && sections.length === 0 ? (
          <p class={styles.muted}>{t('app.loading')}</p>
        ) : filtered.length === 0 ? (
          <p class={styles.muted}>{t('sections.empty')}</p>
        ) : (
          <div class={styles.tableWrap}>
            <table class={styles.table}>
              <thead>
                <tr>
                  <th>{t('common.status')}</th>
                  <th>{t('sections.name')}</th>
                  <th>{t('sections.mode')}</th>
                  <th>{t('sections.tabLists')}</th>
                  <th>{t('common.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {filtered.map((sec, idx) => {
                  const listsCount =
                    (sec.community_lists?.length || 0) +
                    (sec.user_domains?.length || 0) +
                    (sec.user_subnets?.length || 0);
                  return (
                    <tr key={sec.id}>
                      <td>
                        <Toggle
                          checked={sec.enabled}
                          onChange={(next) => void handleToggle(sec, next)}
                        />
                      </td>
                      <td>
                        <div class={styles.nameCell}>
                          <strong>{sec.label || sec.name || sec.id}</strong>
                          <span class={`${styles.muted} mono`}>{sec.id}</span>
                        </div>
                      </td>
                      <td>
                        <Badge tone="neutral">
                          {sec.connection_type || sec.action || 'proxy'}
                        </Badge>
                      </td>
                      <td class="tabular-nums">{listsCount}</td>
                      <td>
                        <div class={styles.rowActions}>
                          <Button
                            size="sm"
                            variant="ghost"
                            disabled={idx === 0}
                            onClick={() => void handleReorder(sec.id, -1)}
                          >
                            ↑
                          </Button>
                          <Button
                            size="sm"
                            variant="ghost"
                            disabled={idx === filtered.length - 1}
                            onClick={() => void handleReorder(sec.id, 1)}
                          >
                            ↓
                          </Button>
                          <Button
                            size="sm"
                            onClick={() => {
                              setEditing(sec);
                              setModalOpen(true);
                            }}
                          >
                            {t('common.edit')}
                          </Button>
                          <Button
                            size="sm"
                            variant="danger"
                            onClick={() => void handleDelete(sec)}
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
        <SectionEditorModal
          key={editing?.id || 'new'}
          open={modalOpen}
          initial={editing}
          sources={sources}
          balancers={balancers}
          onClose={() => setModalOpen(false)}
          onSave={handleSave}
        />
      )}
    </div>
  );
}
