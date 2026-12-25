import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  assignDevice,
  getDiscovery,
  getStore,
  saveDeviceMeta,
  setDeviceLimit,
  wakeDevice,
} from '../../api/client';
import type { DeviceItem, RoutingSection } from '../../api/types';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input, Select } from '../../components/Controls';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import { maskPrivateText } from '../../state/privacy';
import styles from '../sections/SectionsPage.module.css';

export function DevicesPage() {
  const [devices, setDevices] = useState<DeviceItem[]>([]);
  const [sections, setSections] = useState<RoutingSection[]>([]);
  const [query, setQuery] = useState('');
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const [disc, store] = await Promise.all([
        getDiscovery().catch(() => ({})),
        getStore().catch(() => ({})),
      ]);
      const rawDisc = (disc as Record<string, unknown>).devices;
      const fromDisc = Array.isArray(rawDisc) ? (rawDisc as DeviceItem[]) : [];
      const fromStore = ((store as Record<string, unknown>).devices ||
        []) as DeviceItem[];
      const merged = new Map<string, DeviceItem>();
      for (const d of [...fromStore, ...fromDisc]) {
        const key = String(d.mac || d.ip || '').toLowerCase();
        if (!key) continue;
        merged.set(key, { ...(merged.get(key) || {}), ...d });
      }
      setDevices(Array.from(merged.values()));
      setSections(((store as Record<string, unknown>).sections || []) as RoutingSection[]);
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

  const handleRename = async (dev: DeviceItem) => {
    const cur = dev.custom_name || dev.hostname || '';
    const next = window.prompt(t('devices.rename'), cur);
    if (next === null) return;
    try {
      await saveDeviceMeta({
        mac: dev.mac,
        ip: dev.ip,
        custom_name: next.trim(),
      });
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const handleAssign = async (dev: DeviceItem, sectionId: string) => {
    try {
      await assignDevice({
        mac: dev.mac,
        ip: dev.ip,
        section_id: sectionId,
      });
      pushToast(t('settings.saved'), 'ok');
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const handleLimit = async (dev: DeviceItem) => {
    const curMbps = dev.limit_down_bps
      ? Math.round(dev.limit_down_bps / 1_000_000)
      : 0;
    const raw = window.prompt(t('devices.limitPrompt'), String(curMbps));
    if (raw === null) return;
    const mbps = Number(raw);
    if (!Number.isFinite(mbps) || mbps < 0) return;
    try {
      await setDeviceLimit({
        mac: dev.mac,
        ip: dev.ip,
        limit_down_bps: Math.round(mbps * 1_000_000),
      });
      pushToast(t('settings.saved'), 'ok');
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const handleWol = async (dev: DeviceItem) => {
    if (!dev.mac) return;
    try {
      await wakeDevice(dev.mac);
      pushToast(t('devices.wolSent'), 'ok');
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const filtered = devices.filter((d) => {
    const q = query.trim().toLowerCase();
    if (!q) return true;
    return `${d.custom_name || ''} ${d.hostname || ''} ${d.ip || ''} ${d.mac || ''}`
      .toLowerCase()
      .includes(q);
  });

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.devices')}</h1>
        <div class={styles.headerActions}>
          <Input
            class={styles.search}
            placeholder={t('common.filter')}
            value={query}
            onInput={(ev) => setQuery((ev.target as HTMLInputElement).value)}
          />
          <Button size="sm" onClick={() => void load()}>
            {t('app.retry')}
          </Button>
        </div>
      </div>

      <Card>
        {loading && devices.length === 0 ? (
          <p class={styles.muted}>{t('app.loading')}</p>
        ) : filtered.length === 0 ? (
          <p class={styles.muted}>{t('devices.empty')}</p>
        ) : (
          <div class={styles.tableWrap}>
            <table class={styles.table}>
              <thead>
                <tr>
                  <th>{t('common.status')}</th>
                  <th>{t('sections.name')}</th>
                  <th>IP / MAC</th>
                  <th>{t('nav.sections')}</th>
                  <th>{t('common.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {filtered.map((dev) => (
                  <tr key={dev.mac || dev.ip}>
                    <td>
                      <Badge tone={dev.online ? 'ok' : 'neutral'}>
                        {dev.online ? 'online' : 'offline'}
                      </Badge>
                    </td>
                    <td>{dev.custom_name || dev.hostname || '—'}</td>
                    <td class="mono tabular-nums">
                      <div>{maskPrivateText(dev.ip || '—')}</div>
                      <div class={styles.muted}>
                        {maskPrivateText(dev.mac || '')}
                      </div>
                    </td>
                    <td>
                      <Select
                        value={dev.section_id || ''}
                        onChange={(ev) =>
                          void handleAssign(
                            dev,
                            (ev.target as HTMLSelectElement).value,
                          )
                        }
                      >
                        <option value="">—</option>
                        {sections.map((s) => (
                          <option key={s.id} value={s.id}>
                            {s.label || s.name || s.id}
                          </option>
                        ))}
                      </Select>
                    </td>
                    <td>
                      <div class={styles.rowActions}>
                        <Button size="sm" onClick={() => void handleRename(dev)}>
                          {t('common.edit')}
                        </Button>
                        <Button size="sm" onClick={() => void handleLimit(dev)}>
                          QoS
                        </Button>
                        {dev.mac && (
                          <Button
                            size="sm"
                            variant="ghost"
                            onClick={() => void handleWol(dev)}
                          >
                            WoL
                          </Button>
                        )}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>
    </div>
  );
}
