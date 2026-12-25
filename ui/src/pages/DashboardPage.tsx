import { useEffect, useState } from 'preact/hooks';
import { getBootstrap, type BootstrapResponse } from '../api/client';
import { Badge } from '../components/Badge';
import { Button } from '../components/Button';
import { Card } from '../components/Card';
import { t } from '../i18n';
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

export function DashboardPage({
  bootstrap,
  onRefresh,
}: {
  bootstrap: BootstrapResponse | null;
  onRefresh?: () => void;
}) {
  const [data, setData] = useState<BootstrapResponse | null>(bootstrap);
  const [loading, setLoading] = useState(!bootstrap);
  const [error, setError] = useState('');

  useEffect(() => {
    setData(bootstrap);
  }, [bootstrap]);

  const reload = async () => {
    setLoading(true);
    setError('');
    try {
      const next = await getBootstrap();
      setData(next);
      onRefresh?.();
    } catch (err) {
      setError(err instanceof Error ? err.message : t('dashboard.error'));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (!bootstrap) {
      void reload();
    }
  }, []);

  const sectionsCount =
    data?.sections_count ??
    (Array.isArray(data?.routing_sections) ? data.routing_sections.length : 0);
  const sourcesCount =
    data?.sources_count ??
    (Array.isArray(data?.outbound_sources) ? data.outbound_sources.length : 0);
  const coreRunning = Boolean(data?.core_running);
  const tachyonVersion = String(
    data?.tachyon_version || data?.version || '—',
  );
  const coreVersion = String(data?.core_version || '—');

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <div>
          <h1 class={styles.title}>{t('nav.dashboard')}</h1>
          <p class={styles.subtitle}>{t('dashboard.subtitle')}</p>
        </div>
        <Button size="sm" onClick={() => void reload()} disabled={loading}>
          {t('app.retry')}
        </Button>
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
          <div class={`${styles.metric} tabular-nums`}>{sectionsCount}</div>
        </Card>

        <Card title={t('dashboard.sources')}>
          <div class={`${styles.metric} tabular-nums`}>{sourcesCount}</div>
        </Card>

        <Card title={t('dashboard.uptime')}>
          <div class={`${styles.metric} tabular-nums`}>
            {formatUptime(data?.uptime_secs)}
          </div>
        </Card>
      </div>
    </div>
  );
}
