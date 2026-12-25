import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  coreAction,
  getBootstrap,
  getStore,
  selectSectionNode,
  type BootstrapResponse,
} from '../api/client';
import type {
  OutboundSource,
  RoutingSection,
  StoreData,
} from '../api/types';
import { Badge } from '../components/Badge';
import { Button } from '../components/Button';
import { Card } from '../components/Card';
import { Select } from '../components/Controls';
import { pushToast } from '../components/toastStore';
import { t } from '../i18n';
import { maskPrivateText } from '../state/privacy';
import styles from './DashboardPage.module.css';

function formatUptime(secs?: number): string {
  if (!secs || secs <= 0) return '—';
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d}d ${h}h ${m}m`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

function collectSectionNodes(
  section: RoutingSection,
  sourcesById: Map<string, OutboundSource>,
): string[] {
  const tags: string[] = [];
  const seen = new Set<string>();
  for (const ref of section.outbound_source_refs || []) {
    const src = sourcesById.get(ref);
    if (!src) continue;
    for (const node of src.cached_nodes || []) {
      const tag = node.tag?.trim();
      if (tag && !seen.has(tag)) {
        seen.add(tag);
        tags.push(tag);
      }
    }
  }
  return tags;
}

export function DashboardPage({
  bootstrap,
  onRefresh,
}: {
  bootstrap: BootstrapResponse | null;
  onRefresh?: () => void;
}) {
  const [data, setData] = useState<BootstrapResponse | null>(bootstrap);
  const [store, setStore] = useState<StoreData | null>(null);
  const [loading, setLoading] = useState(!bootstrap);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [error, setError] = useState('');

  useEffect(() => {
    setData(bootstrap);
  }, [bootstrap]);

  const reload = useCallback(async (silent = false) => {
    if (!silent) setLoading(true);
    setError('');
    try {
      const [nextBoot, nextStore] = await Promise.all([
        getBootstrap(),
        getStore(),
      ]);
      setData(nextBoot);
      setStore(nextStore);
      if (!silent) onRefresh?.();
    } catch (err) {
      if (!silent) {
        setError(err instanceof Error ? err.message : t('dashboard.error'));
      }
    } finally {
      if (!silent) setLoading(false);
    }
  }, [onRefresh]);

  useEffect(() => {
    void reload(false);
    const timer = setInterval(() => {
      if (!document.hidden) {
        void reload(true);
      }
    }, 15000);
    return () => clearInterval(timer);
  }, [reload]);

  const runCoreAction = async (
    action: 'start' | 'stop' | 'restart' | 'reload',
  ) => {
    setBusyAction(action);
    try {
      await coreAction(action);
      pushToast(t('dashboard.actionDone', { action }), 'ok');
      await reload(true);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('dashboard.error'),
        'err',
      );
    } finally {
      setBusyAction(null);
    }
  };

  const handleSelectNode = async (sectionId: string, tag: string) => {
    try {
      await selectSectionNode(sectionId, tag);
      pushToast(t('dashboard.nodeSwitched'), 'ok');
      await reload(true);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('dashboard.error'),
        'err',
      );
    }
  };

  const sections = store?.sections || [];
  const sources = store?.outbound_sources || [];
  const sourcesById = new Map(sources.map((s) => [s.id, s]));
  const totalNodes = sources.reduce(
    (sum, s) => sum + (s.cached_nodes?.length || 0),
    0,
  );
  const errorSources = sources.filter(
    (s) => Boolean(s.sub_last_error) || Boolean(s.amnezia_premium_meta?.last_error),
  );

  const coreRunning = Boolean(data?.core_running);
  const tachyonVersion = String(data?.tachyon_version || data?.version || '—');
  const coreVersion = String(data?.core_version || '—');

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <div>
          <h1 class={styles.title}>{t('nav.dashboard')}</h1>
          <p class={styles.subtitle}>{t('dashboard.subtitle')}</p>
        </div>
        <div class={styles.actions}>
          <Button size="sm" onClick={() => void reload(false)} disabled={loading}>
            {t('app.retry')}
          </Button>
          {coreRunning ? (
            <>
              <Button
                size="sm"
                onClick={() => void runCoreAction('reload')}
                disabled={busyAction !== null}
              >
                {t('dashboard.reload')}
              </Button>
              <Button
                size="sm"
                onClick={() => void runCoreAction('restart')}
                disabled={busyAction !== null}
              >
                {t('dashboard.restart')}
              </Button>
              <Button
                size="sm"
                variant="danger"
                onClick={() => void runCoreAction('stop')}
                disabled={busyAction !== null}
              >
                {t('dashboard.stop')}
              </Button>
            </>
          ) : (
            <Button
              size="sm"
              variant="primary"
              onClick={() => void runCoreAction('start')}
              disabled={busyAction !== null}
            >
              {t('dashboard.start')}
            </Button>
          )}
        </div>
      </div>

      {error && (
        <Card>
          <span class={styles.errText}>{error}</span>
        </Card>
      )}

      <div class={styles.grid}>
        <Card title={t('dashboard.coreStatus')}>
          <div class={styles.metricRow}>
            <Badge tone={coreRunning ? 'ok' : 'warn'}>
              {coreRunning
                ? t('dashboard.coreRunning')
                : t('dashboard.coreStopped')}
            </Badge>
            <span class="mono tabular-nums">{coreVersion}</span>
          </div>
        </Card>

        <Card title={t('dashboard.version')}>
          <div class={`${styles.metric} tabular-nums mono`}>
            {tachyonVersion}
          </div>
        </Card>

        <Card title={t('dashboard.sections')}>
          <div class={`${styles.metric} tabular-nums`}>
            {store ? sections.length : (data?.sections_count ?? 0)}
          </div>
        </Card>

        <Card title={t('dashboard.sources')}>
          <div class={styles.metricRow}>
            <span class={`${styles.metric} tabular-nums`}>
              {store ? sources.length : (data?.sources_count ?? 0)}
            </span>
            <span class={styles.muted}>
              {totalNodes} {t('outbounds.nodes')}
            </span>
          </div>
        </Card>

        <Card title={t('dashboard.uptime')}>
          <div class={`${styles.metric} tabular-nums`}>
            {formatUptime(data?.uptime_secs)}
          </div>
        </Card>
      </div>

      <Card
        title={t('dashboard.sections')}
        actions={
          <a href="/v2/sections" class={styles.link}>
            {t('dashboard.manage')} →
          </a>
        }
      >
        {sections.length === 0 ? (
          <p class={styles.empty}>{t('sections.empty')}</p>
        ) : (
          <div class={styles.tableWrap}>
            <table class={styles.table}>
              <thead>
                <tr>
                  <th>{t('sections.name')}</th>
                  <th>{t('sections.mode')}</th>
                  <th>{t('dashboard.activeNode')}</th>
                  <th>{t('common.status')}</th>
                </tr>
              </thead>
              <tbody>
                {sections.map((sec) => {
                  const nodes = collectSectionNodes(sec, sourcesById);
                  const mode = sec.connection_type || sec.action || 'proxy';
                  return (
                    <tr key={sec.id}>
                      <td>{sec.label || sec.name || sec.id}</td>
                      <td>
                        <Badge tone="neutral">{mode}</Badge>
                      </td>
                      <td>
                        {nodes.length >= 2 ? (
                          <Select
                            class={styles.nodeSelect}
                            value={sec.active_selected_tag || nodes[0]}
                            onChange={(ev) =>
                              void handleSelectNode(
                                sec.id,
                                (ev.target as HTMLSelectElement).value,
                              )
                            }
                          >
                            {nodes.map((tag) => (
                              <option key={tag} value={tag}>
                                {maskPrivateText(tag)}
                              </option>
                            ))}
                          </Select>
                        ) : (
                          <span class={styles.muted}>
                            {maskPrivateText(
                              sec.active_selected_tag || nodes[0] || '—',
                            )}
                          </span>
                        )}
                      </td>
                      <td>
                        <Badge tone={sec.enabled ? 'ok' : 'neutral'}>
                          {sec.enabled ? t('common.on') : t('common.off')}
                        </Badge>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </Card>

      <Card
        title={t('dashboard.sources')}
        actions={
          <div class={styles.actions}>
            <a href="/v2/wizard" class={styles.link}>
              {t('nav.wizard')}
            </a>
            <a href="/v2/outbounds" class={styles.link}>
              {t('dashboard.manage')} →
            </a>
          </div>
        }
      >
        {sources.length === 0 ? (
          <p class={styles.empty}>{t('outbounds.empty')}</p>
        ) : (
          <div class={styles.sourceSummary}>
            <Badge tone="ok">
              {sources.filter((s) => s.enabled).length} {t('common.active')}
            </Badge>
            <Badge tone="neutral">
              {totalNodes} {t('outbounds.nodes')}
            </Badge>
            {errorSources.length > 0 && (
              <Badge tone="err">
                {errorSources.length} {t('dashboard.sourceErrors')}
              </Badge>
            )}
          </div>
        )}
      </Card>
    </div>
  );
}
