import { useCallback, useEffect, useState } from 'preact/hooks';
import { deleteBalancer, getStore, saveBalancer } from '../../api/client';
import type { BalancerItem, OutboundSource } from '../../api/types';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input, Select, Toggle } from '../../components/Controls';
import { Modal } from '../../components/Modal';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import styles from '../sections/SectionsPage.module.css';

export function BalancersPage() {
  const [items, setItems] = useState<BalancerItem[]>([]);
  const [sources, setSources] = useState<OutboundSource[]>([]);
  const [loading, setLoading] = useState(true);
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<BalancerItem | null>(null);

  const [name, setName] = useState('');
  const [enabled, setEnabled] = useState(true);
  const [balType, setBalType] = useState('urltest');
  const [mode, setMode] = useState('least_test');
  const [testingUrl, setTestingUrl] = useState(
    'https://www.gstatic.com/generate_204',
  );
  const [sourceRefs, setSourceRefs] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const store = await getStore();
      setItems(store.balancers || []);
      setSources(store.outbound_sources || []);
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
    void load();
  }, [load]);

  const openEditor = (item: BalancerItem | null) => {
    setEditing(item);
    setName(item?.name || '');
    setEnabled(item ? item.enabled !== false : true);
    setBalType(item?.balancer_type || 'urltest');
    setMode(item?.mode || 'least_test');
    setTestingUrl(
      item?.testing_url || 'https://www.gstatic.com/generate_204',
    );
    setSourceRefs(item?.source_refs || []);
    setModalOpen(true);
  };

  const handleSave = async () => {
    if (!name.trim()) {
      pushToast(t('sections.errNameRequired'), 'err');
      return;
    }
    setSaving(true);
    try {
      await saveBalancer({
        id: editing?.id || `bal_${Date.now().toString(36)}`,
        name: name.trim(),
        enabled,
        balancer_type: balType,
        mode,
        testing_url: testingUrl.trim(),
        source_refs: sourceRefs,
      });
      pushToast(t('settings.saved'), 'ok');
      setModalOpen(false);
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async (item: BalancerItem) => {
    if (!window.confirm(t('sections.confirmDelete', { name: item.name || item.id }))) {
      return;
    }
    try {
      await deleteBalancer(item.id);
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.balancers')}</h1>
        <Button variant="primary" onClick={() => openEditor(null)}>
          + {t('balancers.add')}
        </Button>
      </div>

      <Card>
        {loading && items.length === 0 ? (
          <p class={styles.muted}>{t('app.loading')}</p>
        ) : items.length === 0 ? (
          <p class={styles.muted}>{t('balancers.empty')}</p>
        ) : (
          <div class={styles.tableWrap}>
            <table class={styles.table}>
              <thead>
                <tr>
                  <th>{t('common.status')}</th>
                  <th>{t('sections.name')}</th>
                  <th>{t('outbounds.type')}</th>
                  <th>{t('sections.mode')}</th>
                  <th>{t('common.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {items.map((item) => (
                  <tr key={item.id}>
                    <td>
                      <Toggle
                        checked={item.enabled !== false}
                        onChange={(next) =>
                          void saveBalancer({ ...item, enabled: next }).then(
                            () => load(),
                          )
                        }
                      />
                    </td>
                    <td>{item.name || item.id}</td>
                    <td>
                      <Badge tone="neutral">
                        {item.balancer_type || 'urltest'}
                      </Badge>
                    </td>
                    <td>{item.mode || 'least_test'}</td>
                    <td>
                      <div class={styles.rowActions}>
                        <Button size="sm" onClick={() => openEditor(item)}>
                          {t('common.edit')}
                        </Button>
                        <Button
                          size="sm"
                          variant="danger"
                          onClick={() => void handleDelete(item)}
                        >
                          {t('common.delete')}
                        </Button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>

      <Modal
        open={modalOpen}
        title={editing ? t('common.edit') : t('balancers.add')}
        onClose={() => setModalOpen(false)}
        footer={
          <>
            <Button onClick={() => setModalOpen(false)}>
              {t('app.cancel')}
            </Button>
            <Button
              variant="primary"
              disabled={saving}
              onClick={() => void handleSave()}
            >
              {t('app.save')}
            </Button>
          </>
        }
      >
        <div class={styles.formGrid}>
          <label class={styles.field}>
            <span>{t('sections.name')}</span>
            <Input
              value={name}
              onInput={(ev) => setName((ev.target as HTMLInputElement).value)}
            />
          </label>
          <label class={styles.field}>
            <span>{t('outbounds.type')}</span>
            <Select
              value={balType}
              onChange={(ev) =>
                setBalType((ev.target as HTMLSelectElement).value)
              }
            >
              <option value="urltest">urltest</option>
              <option value="priority">priority</option>
            </Select>
          </label>
          <label class={styles.field}>
            <span>{t('sections.mode')}</span>
            <Select
              value={mode}
              onChange={(ev) => setMode((ev.target as HTMLSelectElement).value)}
            >
              <option value="least_test">least_test</option>
              <option value="stability">stability</option>
              <option value="sticky">sticky</option>
              <option value="round_robin">round_robin</option>
              <option value="failover">failover</option>
              <option value="throughput">throughput</option>
            </Select>
          </label>
          <label class={styles.field}>
            <span>Probe URL</span>
            <Input
              value={testingUrl}
              onInput={(ev) =>
                setTestingUrl((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <Toggle
            checked={enabled}
            onChange={setEnabled}
            label={t('sections.enabled')}
          />
          <div class={styles.field}>
            <span>{t('nav.outbounds')}</span>
            <div class={styles.chipGrid}>
              {sources.map((src) => {
                const active = sourceRefs.includes(src.id);
                return (
                  <button
                    key={src.id}
                    type="button"
                    class={`${styles.chip} ${active ? styles.chipActive : ''}`}
                    onClick={() =>
                      setSourceRefs((prev) =>
                        prev.includes(src.id)
                          ? prev.filter((x) => x !== src.id)
                          : [...prev, src.id],
                      )
                    }
                  >
                    {src.name || src.id}
                  </button>
                );
              })}
            </div>
          </div>
        </div>
      </Modal>
    </div>
  );
}
