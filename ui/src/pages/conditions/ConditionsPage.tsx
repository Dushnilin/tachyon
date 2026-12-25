import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  deleteCondition,
  getStore,
  saveCondition,
  traceCondition,
} from '../../api/client';
import type { TrafficCondition } from '../../api/types';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input, Toggle } from '../../components/Controls';
import { Modal } from '../../components/Modal';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import {
  isValidCidr,
  isValidDomain,
  isValidIp,
  parseMultilineList,
} from '../../validators/network';
import styles from '../sections/SectionsPage.module.css';

export function ConditionsPage() {
  const [items, setItems] = useState<TrafficCondition[]>([]);
  const [loading, setLoading] = useState(true);
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<TrafficCondition | null>(null);

  const [name, setName] = useState('');
  const [enabled, setEnabled] = useState(true);
  const [domains, setDomains] = useState('');
  const [subnets, setSubnets] = useState('');
  const [srcIps, setSrcIps] = useState('');
  const [ports, setPorts] = useState('');
  const [saving, setSaving] = useState(false);

  const [traceTarget, setTraceTarget] = useState('');
  const [traceResult, setTraceResult] = useState<string>('');

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const store = await getStore();
      setItems((store.traffic_conditions || []) as TrafficCondition[]);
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

  const openEditor = (item: TrafficCondition | null) => {
    setEditing(item);
    setName(item?.name || '');
    setEnabled(item ? item.enabled !== false : true);
    setDomains((item?.domains || []).join('\n'));
    setSubnets((item?.subnets || []).join('\n'));
    setSrcIps((item?.source_ip_cidr || []).join('\n'));
    setPorts((item?.ports || []).join(', '));
    setModalOpen(true);
  };

  const handleSave = async () => {
    if (!name.trim()) {
      pushToast(t('sections.errNameRequired'), 'err');
      return;
    }
    const domList = parseMultilineList(domains);
    if (domList.some((d) => !isValidDomain(d))) {
      pushToast(t('sections.errBadDomain'), 'err');
      return;
    }
    const subList = parseMultilineList(subnets);
    if (subList.some((s) => !isValidCidr(s) && !isValidIp(s))) {
      pushToast(t('sections.errBadSubnet'), 'err');
      return;
    }
    const srcList = parseMultilineList(srcIps);
    if (srcList.some((s) => !isValidCidr(s) && !isValidIp(s))) {
      pushToast(t('sections.errBadSubnet'), 'err');
      return;
    }

    setSaving(true);
    try {
      await saveCondition({
        id: editing?.id || `cond_${Date.now().toString(36)}`,
        name: name.trim(),
        enabled,
        condition_type: editing?.condition_type || 'atomic',
        domains: domList,
        subnets: subList,
        source_ip_cidr: srcList,
        ports: parseMultilineList(ports),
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

  const handleDelete = async (item: TrafficCondition) => {
    if (!window.confirm(t('sections.confirmDelete', { name: item.name || item.id }))) {
      return;
    }
    try {
      await deleteCondition(item.id);
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const handleTrace = async () => {
    const target = traceTarget.trim();
    if (!target) return;
    try {
      const res = await traceCondition({ domain: target, target });
      setTraceResult(JSON.stringify(res, null, 2));
    } catch (err) {
      setTraceResult(err instanceof Error ? err.message : t('common.error'));
    }
  };

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.conditions')}</h1>
        <Button variant="primary" onClick={() => openEditor(null)}>
          + {t('conditions.add')}
        </Button>
      </div>

      <Card title={t('conditions.trace')}>
        <div class={styles.formGrid}>
          <div class={styles.headerActions}>
            <Input
              placeholder="example.com"
              value={traceTarget}
              onInput={(ev) =>
                setTraceTarget((ev.target as HTMLInputElement).value)
              }
            />
            <Button size="sm" onClick={() => void handleTrace()}>
              {t('conditions.runTrace')}
            </Button>
          </div>
          {traceResult && (
            <pre class={styles.textarea} style={{ margin: 0, overflow: 'auto' }}>
              {traceResult}
            </pre>
          )}
        </div>
      </Card>

      <Card>
        {loading && items.length === 0 ? (
          <p class={styles.muted}>{t('app.loading')}</p>
        ) : items.length === 0 ? (
          <p class={styles.muted}>{t('conditions.empty')}</p>
        ) : (
          <div class={styles.tableWrap}>
            <table class={styles.table}>
              <thead>
                <tr>
                  <th>{t('common.status')}</th>
                  <th>{t('sections.name')}</th>
                  <th>{t('outbounds.type')}</th>
                  <th>{t('sections.tabLists')}</th>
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
                          void saveCondition({ ...item, enabled: next }).then(
                            () => load(),
                          )
                        }
                      />
                    </td>
                    <td>{item.name || item.id}</td>
                    <td>
                      <Badge tone="neutral">
                        {item.condition_type || 'atomic'}
                      </Badge>
                    </td>
                    <td class="tabular-nums">
                      {(item.domains?.length || 0) +
                        (item.subnets?.length || 0) +
                        (item.ports?.length || 0)}
                    </td>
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
        title={editing ? t('common.edit') : t('conditions.add')}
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
          <Toggle
            checked={enabled}
            onChange={setEnabled}
            label={t('sections.enabled')}
          />
          <label class={styles.field}>
            <span>{t('sections.userDomains')}</span>
            <textarea
              class={styles.textarea}
              rows={3}
              value={domains}
              onInput={(ev) =>
                setDomains((ev.target as HTMLTextAreaElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('sections.userSubnets')}</span>
            <textarea
              class={styles.textarea}
              rows={3}
              value={subnets}
              onInput={(ev) =>
                setSubnets((ev.target as HTMLTextAreaElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('sections.deviceIps')}</span>
            <textarea
              class={styles.textarea}
              rows={2}
              value={srcIps}
              onInput={(ev) =>
                setSrcIps((ev.target as HTMLTextAreaElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>Ports</span>
            <Input
              placeholder="80, 443"
              value={ports}
              onInput={(ev) => setPorts((ev.target as HTMLInputElement).value)}
            />
          </label>
        </div>
      </Modal>
    </div>
  );
}
