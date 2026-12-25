import { useEffect, useRef, useState } from 'preact/hooks';
import {
  applyDoctorFix,
  cancelSpeedtest,
  getServiceHealth,
  getSpeedtestStatus,
  getSupportBundle,
  runAiDoctor,
  runDesyncFuzzer,
  runDoctor,
  runLeakCheck,
  runMtuScan,
  runRouteExplain,
  runSniScan,
  runUnlockProbe,
  startSpeedtest,
} from '../../api/client';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input, Tabs } from '../../components/Controls';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import { maskPrivateText } from '../../state/privacy';
import styles from '../sections/SectionsPage.module.css';

type HistoryModalComp = typeof import('./ConfigHistoryModal').ConfigHistoryModal;

function formatJsonPreview(value: unknown): string {
  try {
    return maskPrivateText(JSON.stringify(value, null, 2));
  } catch {
    return String(value ?? '');
  }
}

export function DiagnosticPage() {
  const [tab, setTab] = useState('doctor');
  const [busy, setBusy] = useState<string | null>(null);

  const [doctorReport, setDoctorReport] = useState<Record<
    string,
    unknown
  > | null>(null);
  const [aiQuery, setAiQuery] = useState('');
  const [aiResult, setAiResult] = useState<Record<string, unknown> | null>(
    null,
  );

  const [traceDomain, setTraceDomain] = useState('www.youtube.com');
  const [traceSourceIp, setTraceSourceIp] = useState('');
  const [traceResult, setTraceResult] = useState<Record<
    string,
    unknown
  > | null>(null);

  const [mtuTarget, setMtuTarget] = useState('1.1.1.1');
  const [fuzzerTarget, setFuzzerTarget] = useState('www.youtube.com');
  const [checkOutput, setCheckOutput] = useState<{
    title: string;
    data: unknown;
  } | null>(null);

  const [speedStatus, setSpeedStatus] = useState<Record<
    string,
    unknown
  > | null>(null);
  const pollRef = useRef<number | null>(null);

  const [historyOpen, setHistoryOpen] = useState(false);
  const [HistoryModal, setHistoryModal] = useState<HistoryModalComp | null>(
    null,
  );

  const stopPolling = () => {
    if (pollRef.current !== null) {
      window.clearInterval(pollRef.current);
      pollRef.current = null;
    }
  };

  useEffect(() => {
    return () => stopPolling();
  }, []);

  const runAction = async (
    key: string,
    fn: () => Promise<unknown>,
    onData?: (data: unknown) => void,
  ) => {
    setBusy(key);
    try {
      const data = await fn();
      if (onData) onData(data);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    } finally {
      setBusy(null);
    }
  };

  const handleOpenHistory = async () => {
    if (!HistoryModal) {
      const mod = await import('./ConfigHistoryModal');
      setHistoryModal(() => mod.ConfigHistoryModal);
    }
    setHistoryOpen(true);
  };

  const handleStartSpeedtest = async () => {
    setBusy('speedtest');
    try {
      const started = await startSpeedtest({ size_mb: 25 });
      setSpeedStatus(started);
      stopPolling();
      pollRef.current = window.setInterval(() => {
        void getSpeedtestStatus()
          .then((st) => {
            setSpeedStatus(st);
            const state = String(st.status || st.state || '').toLowerCase();
            if (
              st.running === false ||
              state === 'done' ||
              state === 'completed' ||
              state === 'cancelled' ||
              state === 'error'
            ) {
              stopPolling();
              setBusy((cur) => (cur === 'speedtest' ? null : cur));
            }
          })
          .catch(() => {
            stopPolling();
            setBusy((cur) => (cur === 'speedtest' ? null : cur));
          });
      }, 1500);
    } catch (err) {
      setBusy(null);
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const handleCancelSpeedtest = async () => {
    stopPolling();
    setBusy(null);
    try {
      const st = await cancelSpeedtest();
      setSpeedStatus(st);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const handleDownloadSupportBundle = async () => {
    await runAction('bundle', async () => {
      const bundle = await getSupportBundle();
      const blob = new Blob([JSON.stringify(bundle, null, 2)], {
        type: 'application/json',
      });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = 'tachyon-support-bundle.json';
      a.click();
      URL.revokeObjectURL(url);
      pushToast(t('diagnostic.bundleReady'), 'ok');
    });
  };

  const doctorChecks = Array.isArray(doctorReport?.checks)
    ? (doctorReport.checks as Array<Record<string, unknown>>)
    : [];

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.diagnostic')}</h1>
        <div class={styles.headerActions}>
          <Button onClick={() => void handleOpenHistory()}>
            {t('diagnostic.configHistory')}
          </Button>
          <Button
            disabled={busy === 'bundle'}
            onClick={() => void handleDownloadSupportBundle()}
          >
            {t('diagnostic.supportBundle')}
          </Button>
        </div>
      </div>

      <Tabs
        activeId={tab}
        onSelect={setTab}
        items={[
          { id: 'doctor', label: t('diagnostic.tabDoctor') },
          { id: 'trace', label: t('diagnostic.tabTrace') },
          { id: 'checks', label: t('diagnostic.tabChecks') },
        ]}
      />

      {tab === 'doctor' && (
        <div class={styles.formGrid}>
          <Card
            title={t('diagnostic.doctorTitle')}
            actions={
              <div class={styles.rowActions}>
                <Button
                  variant="primary"
                  disabled={busy === 'doctor'}
                  onClick={() =>
                    void runAction('doctor', runDoctor, (data) =>
                      setDoctorReport(data as Record<string, unknown>),
                    )
                  }
                >
                  {t('diagnostic.runDoctor')}
                </Button>
                <Button
                  disabled={busy === 'doctor-fix'}
                  onClick={() =>
                    void runAction(
                      'doctor-fix',
                      () => applyDoctorFix({ allow_config: false }),
                      () => pushToast(t('diagnostic.fixApplied'), 'ok'),
                    )
                  }
                >
                  {t('diagnostic.fixSafe')}
                </Button>
              </div>
            }
          >
            {!doctorReport ? (
              <p class={styles.muted}>{t('diagnostic.doctorEmpty')}</p>
            ) : doctorChecks.length > 0 ? (
              <div class={styles.tableWrap}>
                <table class={styles.table}>
                  <thead>
                    <tr>
                      <th>{t('common.status')}</th>
                      <th>{t('sections.name')}</th>
                      <th>{t('diagnostic.detail')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {doctorChecks.map((chk, idx) => {
                      const status = String(chk.status || chk.level || 'info');
                      const tone =
                        status === 'ok' || status === 'pass'
                          ? 'ok'
                          : status === 'warn' || status === 'warning'
                            ? 'warn'
                            : status === 'error' || status === 'fail'
                              ? 'err'
                              : 'neutral';
                      return (
                        <tr key={String(chk.id || idx)}>
                          <td>
                            <Badge tone={tone}>{status}</Badge>
                          </td>
                          <td>{String(chk.title || chk.name || chk.id || '-')}</td>
                          <td>
                            {maskPrivateText(
                              String(chk.message || chk.detail || ''),
                            )}
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            ) : (
              <textarea
                class={styles.textarea}
                rows={12}
                readOnly
                value={formatJsonPreview(doctorReport)}
              />
            )}
          </Card>

          <Card title={t('diagnostic.aiDoctor')}>
            <div class={styles.formGrid}>
              <div class={styles.headerActions}>
                <Input
                  placeholder={t('diagnostic.aiPlaceholder')}
                  value={aiQuery}
                  onInput={(ev) =>
                    setAiQuery((ev.target as HTMLInputElement).value)
                  }
                />
                <Button
                  variant="primary"
                  disabled={busy === 'ai-doctor'}
                  onClick={() =>
                    void runAction(
                      'ai-doctor',
                      () => runAiDoctor(aiQuery.trim() || undefined),
                      (data) => setAiResult(data as Record<string, unknown>),
                    )
                  }
                >
                  {t('diagnostic.runAiDoctor')}
                </Button>
              </div>
              {aiResult && (
                <textarea
                  class={styles.textarea}
                  rows={10}
                  readOnly
                  value={formatJsonPreview(aiResult)}
                />
              )}
            </div>
          </Card>
        </div>
      )}

      {tab === 'trace' && (
        <Card title={t('diagnostic.tabTrace')}>
          <div class={styles.formGrid}>
            <label class={styles.field}>
              <span>{t('diagnostic.targetHost')}</span>
              <Input
                value={traceDomain}
                onInput={(ev) =>
                  setTraceDomain((ev.target as HTMLInputElement).value)
                }
              />
            </label>
            <label class={styles.field}>
              <span>{t('diagnostic.sourceIp')}</span>
              <Input
                placeholder="192.168.1.100"
                value={traceSourceIp}
                onInput={(ev) =>
                  setTraceSourceIp((ev.target as HTMLInputElement).value)
                }
              />
            </label>
            <div class={styles.rowActions}>
              <Button
                variant="primary"
                disabled={busy === 'trace'}
                onClick={() =>
                  void runAction(
                    'trace',
                    () =>
                      runRouteExplain({
                        domain: traceDomain.trim(),
                        source_ip: traceSourceIp.trim() || undefined,
                      }),
                    (data) => setTraceResult(data as Record<string, unknown>),
                  )
                }
              >
                {t('conditions.runTrace')}
              </Button>
            </div>
            {traceResult && (
              <div class={styles.formGrid}>
                <div class={styles.headerActions}>
                  <Badge tone="accent">
                    {String(
                      traceResult.matched_section ||
                        traceResult.section ||
                        'direct',
                    )}
                  </Badge>
                  <Badge tone="neutral">
                    {String(
                      traceResult.outbound || traceResult.action || '-',
                    )}
                  </Badge>
                </div>
                <textarea
                  class={styles.textarea}
                  rows={8}
                  readOnly
                  value={formatJsonPreview(traceResult)}
                />
              </div>
            )}
          </div>
        </Card>
      )}

      {tab === 'checks' && (
        <div class={styles.formGrid}>
          <Card title={t('diagnostic.tabChecks')}>
            <div class={styles.formGrid}>
              <div class={styles.headerActions}>
                <Button
                  disabled={busy === 'leak'}
                  onClick={() =>
                    void runAction('leak', runLeakCheck, (data) =>
                      setCheckOutput({ title: 'Leak Check', data }),
                    )
                  }
                >
                  Leak Check
                </Button>
                <Button
                  disabled={busy === 'health'}
                  onClick={() =>
                    void runAction('health', getServiceHealth, (data) =>
                      setCheckOutput({ title: 'Service Health', data }),
                    )
                  }
                >
                  Service Health
                </Button>
                <Button
                  disabled={busy === 'sni'}
                  onClick={() =>
                    void runAction('sni', () => runSniScan(), (data) =>
                      setCheckOutput({ title: 'SNI Scan', data }),
                    )
                  }
                >
                  SNI Scan
                </Button>
                <Button
                  disabled={busy === 'unlock'}
                  onClick={() =>
                    void runAction('unlock', runUnlockProbe, (data) =>
                      setCheckOutput({ title: 'Unlock Probe', data }),
                    )
                  }
                >
                  Unlock Probe
                </Button>
              </div>

              <div class={styles.headerActions}>
                <Input
                  placeholder="1.1.1.1"
                  value={mtuTarget}
                  onInput={(ev) =>
                    setMtuTarget((ev.target as HTMLInputElement).value)
                  }
                />
                <Button
                  disabled={busy === 'mtu'}
                  onClick={() =>
                    void runAction(
                      'mtu',
                      () => runMtuScan(mtuTarget.trim() || undefined),
                      (data) => setCheckOutput({ title: 'MTU Scan', data }),
                    )
                  }
                >
                  MTU Scan
                </Button>
              </div>

              <div class={styles.headerActions}>
                <Input
                  placeholder="www.youtube.com"
                  value={fuzzerTarget}
                  onInput={(ev) =>
                    setFuzzerTarget((ev.target as HTMLInputElement).value)
                  }
                />
                <Button
                  disabled={busy === 'fuzzer'}
                  onClick={() =>
                    void runAction(
                      'fuzzer',
                      () =>
                        runDesyncFuzzer(
                          fuzzerTarget.trim() || 'www.youtube.com',
                        ),
                      (data) =>
                        setCheckOutput({
                          title: t('diagnostic.paramProbe'),
                          data,
                        }),
                    )
                  }
                >
                  {t('diagnostic.paramProbe')}
                </Button>
              </div>

              <div class={styles.headerActions}>
                <Button
                  variant="primary"
                  disabled={busy === 'speedtest'}
                  onClick={() => void handleStartSpeedtest()}
                >
                  Speedtest
                </Button>
                {busy === 'speedtest' && (
                  <Button
                    variant="danger"
                    onClick={() => void handleCancelSpeedtest()}
                  >
                    {t('app.cancel')}
                  </Button>
                )}
              </div>
            </div>
          </Card>

          {speedStatus && (
            <Card title="Speedtest">
              <textarea
                class={styles.textarea}
                rows={6}
                readOnly
                value={formatJsonPreview(speedStatus)}
              />
            </Card>
          )}

          {checkOutput && (
            <Card title={checkOutput.title}>
              <textarea
                class={styles.textarea}
                rows={12}
                readOnly
                value={formatJsonPreview(checkOutput.data)}
              />
            </Card>
          )}
        </div>
      )}

      {HistoryModal && (
        <HistoryModal
          open={historyOpen}
          onClose={() => setHistoryOpen(false)}
        />
      )}
    </div>
  );
}
