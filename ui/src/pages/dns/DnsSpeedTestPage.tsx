import { useState } from 'preact/hooks';
import { runDnsBenchmark, saveSettings } from '../../api/client';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import { isValidDnsServer, parseMultilineList } from '../../validators/network';
import styles from '../sections/SectionsPage.module.css';

interface BenchRow {
  server: string;
  latency_ms: number;
  ok: boolean;
  error?: string;
}

export function DnsSpeedTestPage() {
  const [extraInput, setExtraInput] = useState('');
  const [running, setRunning] = useState(false);
  const [rows, setRows] = useState<BenchRow[]>([]);

  const handleRun = async () => {
    const extra = parseMultilineList(extraInput);
    const bad = extra.find((s) => !isValidDnsServer(s));
    if (bad) {
      pushToast(`${t('settings.errBadDns')}: ${bad}`, 'err');
      return;
    }
    setRunning(true);
    try {
      const res = await runDnsBenchmark(extra);
      const raw = res.results;
      const list: BenchRow[] = Array.isArray(raw)
        ? raw
            .map((item) => {
              const r = item as Record<string, unknown>;
              return {
                server: String(r.server || r.url || r.address || ''),
                latency_ms: Number(r.latency_ms ?? r.rtt_ms ?? r.ms ?? 0),
                ok: r.ok !== false && !r.error,
                error: typeof r.error === 'string' ? r.error : undefined,
              };
            })
            .filter((r) => Boolean(r.server))
            .sort((a, b) => {
              if (a.ok !== b.ok) return a.ok ? -1 : 1;
              return a.latency_ms - b.latency_ms;
            })
        : [];
      setRows(list);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    } finally {
      setRunning(false);
    }
  };

  const applyDns = async (server: string) => {
    try {
      await saveSettings({ dns_server: server });
      pushToast(t('settings.saved'), 'ok');
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('settings.errSave'),
        'err',
      );
    }
  };

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.dnsSpeedTest')}</h1>
        <Button
          variant="primary"
          disabled={running}
          onClick={() => void handleRun()}
        >
          {running ? t('app.loading') : t('dns.run')}
        </Button>
      </div>

      <Card title={t('dns.extra')}>
        <textarea
          class={styles.textarea}
          rows={3}
          placeholder="https://1.1.1.1/dns-query&#10;tls://dns.quad9.net"
          value={extraInput}
          onInput={(ev) =>
            setExtraInput((ev.target as HTMLTextAreaElement).value)
          }
        />
      </Card>

      <Card>
        {rows.length === 0 ? (
          <p class={styles.muted}>{t('dns.empty')}</p>
        ) : (
          <div class={styles.tableWrap}>
            <table class={styles.table}>
              <thead>
                <tr>
                  <th>{t('common.status')}</th>
                  <th>DNS</th>
                  <th>Latency</th>
                  <th>{t('common.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((row) => (
                  <tr key={row.server}>
                    <td>
                      <Badge tone={row.ok ? 'ok' : 'err'}>
                        {row.ok ? 'OK' : 'ERR'}
                      </Badge>
                    </td>
                    <td class="mono">{row.server}</td>
                    <td class="tabular-nums">
                      {row.ok ? `${row.latency_ms.toFixed(0)} ms` : row.error || '—'}
                    </td>
                    <td>
                      {row.ok && (
                        <Button
                          size="sm"
                          onClick={() => void applyDns(row.server)}
                        >
                          {t('dns.apply')}
                        </Button>
                      )}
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
