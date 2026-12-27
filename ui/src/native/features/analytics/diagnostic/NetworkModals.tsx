import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { appStore } from '../../../store/appStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import {
  asArray,
  asBool,
  asNumber,
  asRecord,
  asString,
  extractErrorMessage,
  prettyBytes,
} from '../helpers';

/* 1. DNS Benchmark */
function DnsBenchmarkModalContent({ modalId }: { modalId: string }) {
  const [running, setRunning] = useState(false);
  const [applying, setApplying] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [recommended, setRecommended] = useState('');
  const [engineCheck, setEngineCheck] = useState<JsonRecord | null>(null);
  const [rows, setRows] = useState<
    Array<{ server: string; protocol: string; latencyMs: number; reachable: boolean }>
  >([]);

  const runBenchmark = async () => {
    setRunning(true);
    setError(null);
    try {
      const res = asRecord(await endpoints.dns.benchmark());
      setRecommended(asString(res.recommended));
      setEngineCheck(
        res.engine_dns_check && typeof res.engine_dns_check === 'object'
          ? asRecord(res.engine_dns_check)
          : null,
      );
      setRows(
        asArray(res.results).map((entry) => {
          const rec = asRecord(entry);
          return {
            server: asString(rec.server),
            protocol: asString(rec.protocol, asString(rec.server)),
            latencyMs: asNumber(rec.latency_ms, 9999),
            reachable: asBool(rec.reachable, false),
          };
        }),
      );
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка бенчмарка DNS', 'DNS benchmark failed')));
    } finally {
      setRunning(false);
    }
  };

  const applyBestDns = async () => {
    if (!recommended) return;
    setApplying(true);
    try {
      const currentStore = appStore.getState().store;
      const currentSettings = asRecord(currentStore?.settings);
      const rawExisting = currentSettings.dns_servers;
      const existingList = Array.isArray(rawExisting)
        ? rawExisting.map((v) => asString(v).trim()).filter(Boolean)
        : typeof rawExisting === 'string'
          ? rawExisting
              .split(/[\s,;]+/)
              .map((v) => v.trim())
              .filter(Boolean)
          : [];
      const seen = new Set<string>([recommended.toLowerCase()]);
      const merged = [recommended];
      for (const item of existingList) {
        const key = item.toLowerCase();
        if (!seen.has(key)) {
          seen.add(key);
          merged.push(item);
        }
      }
      await endpoints.config.saveSettings({ dns_servers: merged });
      appStore.setState({
        store: {
          ...(currentStore ?? {}),
          settings: {
            ...currentSettings,
            dns_servers: merged,
          },
        },
      });
      showToast(
        tr(
          `DNS ${recommended} установлен основным (список: ${merged.join(', ')})`,
          `DNS ${recommended} promoted to primary (${merged.join(', ')})`,
        ),
        'success',
      );
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось применить DNS', 'Failed to apply DNS')),
        'error',
      );
    } finally {
      setApplying(false);
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
        <span class="ty-muted" style={{ fontSize: '12.5px' }}>
          {tr('Параллельная проверка задержки резолверов DNS.', 'Parallel latency probe of DNS resolvers.')}
        </span>
        <button
          type="button"
          class="btn btn-primary btn-sm"
          disabled={running}
          onClick={() => void runBenchmark()}
        >
          {running ? tr('Проверка...', 'Benchmarking...') : tr('Запустить бенчмарк', 'Start benchmark')}
        </button>
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {recommended && (
        <div class="tachyon-health-card is-ok" style={{ flexWrap: 'wrap' }}>
          <div style={{ fontSize: '12.5px' }}>
            {tr('Рекомендуемый DNS', 'Recommended DNS')}: <strong>{recommended}</strong>
          </div>
          <button
            type="button"
            class="btn btn-sm"
            disabled={applying}
            onClick={() => void applyBestDns()}
          >
            {applying ? tr('Сохранение...', 'Applying...') : tr('Применить лучший', 'Apply best')}
          </button>
        </div>
      )}

      {engineCheck && (
        <div class={`tachyon-health-card ${asBool(engineCheck.ok, true) ? 'is-ok' : 'is-warn'}`}>
          <div style={{ fontSize: '12px' }}>
            <strong>{tr('Проверка DNS ядра', 'Engine DNS Check')}:</strong>{' '}
            {asString(engineCheck.domain, 'www.youtube.com')}
            {asNumber(engineCheck.latency_ms, 0) > 0 ? ` · ${asNumber(engineCheck.latency_ms, 0)} ms` : ''}
            {asString(engineCheck.error) ? ` · ${asString(engineCheck.error)}` : ''}
          </div>
          <span class={`badge ${asBool(engineCheck.ok, true) ? 'badge-ok' : 'badge-warn'}`}>
            {asBool(engineCheck.ok, true) ? 'OK' : 'WARN'}
          </span>
        </div>
      )}

      {rows.length > 0 && (
        <div class="tbl-wrap">
          <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
            <thead>
              <tr>
                <th>{tr('Провайдер', 'Provider')}</th>
                <th>{tr('Адрес', 'Server')}</th>
                <th>{tr('Статус', 'Status')}</th>
                <th style={{ textAlign: 'right' }}>{tr('Задержка', 'Latency')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <tr key={`${row.server}-${row.protocol}`}>
                  <td>{row.protocol}</td>
                  <td style={{ fontFamily: 'var(--mono)' }}>{row.server}</td>
                  <td>
                    <span class={`badge ${row.reachable ? 'badge-ok' : 'badge-danger'}`}>
                      {row.reachable ? 'OK' : tr('Недоступен', 'Unreachable')}
                    </span>
                  </td>
                  <td style={{ textAlign: 'right' }}>
                    {row.reachable ? `${row.latencyMs} ms` : '—'}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openDnsBenchmarkModal(): void {
  const modalId = 'diag-dns-benchmark';
  openModal({
    id: modalId,
    title: tr('Бенчмарк DNS', 'DNS Benchmark'),
    size: 'lg',
    content: <DnsBenchmarkModalContent modalId={modalId} />,
  });
}

/* 2. Leak Check */
function LeakCheckModalContent({ modalId }: { modalId: string }) {
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [leak, setLeak] = useState<JsonRecord | null>(null);
  const [directInfo, setDirectInfo] = useState<JsonRecord | null>(null);
  const [proxyInfo, setProxyInfo] = useState<JsonRecord | null>(null);

  const runCheck = useCallback(async () => {
    setLoading(true);
    setError(null);
    const [leakRes, ipRes, fakeipRes] = await Promise.allSettled([
      endpoints.diagnostics.leakCheck(),
      endpoints.diagnostics.ipCheck(),
      endpoints.dns.fakeipCheck(),
    ]);
    if (leakRes.status === 'fulfilled') {
      setLeak(asRecord(leakRes.value));
    } else {
      setError(extractErrorMessage(leakRes.reason, tr('Не удалось выполнить проверку утечек', 'Leak check failed')));
    }
    if (ipRes.status === 'fulfilled') {
      setDirectInfo(asRecord(ipRes.value));
    }
    if (fakeipRes.status === 'fulfilled') {
      setProxyInfo(asRecord(fakeipRes.value));
    }
    setLoading(false);
  }, []);

  useEffect(() => {
    void runCheck();
  }, [runCheck]);

  const ipv6Leaked = asBool(leak?.ipv6_leaked, false);
  const directIp = asString(directInfo?.IP ?? directInfo?.IPv4 ?? directInfo?.direct_ip);
  const directIpv6 = asString(directInfo?.IPv6 ?? leak?.direct_ipv6);
  const proxyIp = asString(
    proxyInfo?.IP ?? proxyInfo?.IPv4 ?? directInfo?.proxy_ip ?? proxyInfo?.exit_ip,
  );
  const proxyIpv6 = asString(proxyInfo?.IPv6 ?? leak?.proxy_ipv6);

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
        <span class="ty-muted" style={{ fontSize: '12.5px' }}>
          {tr('Проверка утечек DNS, FakeIP, IPv6 и WebRTC.', 'Check DNS, FakeIP, IPv6, and WebRTC leak guards.')}
        </span>
        <button
          type="button"
          class="btn btn-primary btn-sm"
          disabled={loading}
          onClick={() => void runCheck()}
        >
          {loading ? tr('Проверка...', 'Checking...') : tr('Повторить', 'Re-run')}
        </button>
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {leak && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div class={`tachyon-health-card ${ipv6Leaked ? 'is-error' : 'is-ok'}`}>
            <div style={{ fontSize: '12.5px', fontWeight: 600 }}>
              {asString(leak.verdict, tr('Проверка завершена', 'Check completed'))}
            </div>
            <span class={`badge ${ipv6Leaked ? 'badge-danger' : 'badge-ok'}`}>
              {ipv6Leaked ? tr('Риск IPv6', 'IPv6 risk') : tr('Защищено', 'Protected')}
            </span>
          </div>

          <div class="card" style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(180px, 1fr))', gap: '10px', fontSize: '12.5px' }}>
            <div>
              <div class="ty-muted">{tr('Диапазон FakeIP', 'FakeIP range')}</div>
              <div style={{ fontFamily: 'var(--mono)' }}>{asString(leak.fakeip_range, '—')}</div>
            </div>
            <div>
              <div class="ty-muted">{tr('DNS слушатель', 'DNS listener')}</div>
              <div style={{ fontFamily: 'var(--mono)' }}>{asString(leak.dns_listener, '—')}</div>
            </div>
            <div>
              <div class="ty-muted">{tr('Стратегия DNS', 'DNS strategy')}</div>
              <div>{asString(leak.dns_strategy, '—')}</div>
            </div>
            <div>
              <div class="ty-muted">{tr('Режим IPv6', 'IPv6 state')}</div>
              <div>{asString(leak.ipv6_effective_state ?? leak.ipv6_mode, '—')}</div>
            </div>
            <div>
              <div class="ty-muted">WebRTC guard</div>
              <div>{asBool(leak.webrtc_leak_protect, false) ? 'ON' : 'OFF'}</div>
            </div>
            <div>
              <div class="ty-muted">Block DoH</div>
              <div>{asBool(leak.block_doh, false) ? 'ON' : 'OFF'}</div>
            </div>
            {(directInfo || proxyInfo || directIp || proxyIp) && (
              <>
                <div>
                  <div class="ty-muted">{tr('Прямой IP', 'Direct IP')}</div>
                  <div style={{ fontFamily: 'var(--mono)' }}>
                    {directIp || '—'}
                    {directIpv6 ? ` (${directIpv6})` : ''}
                  </div>
                </div>
                <div>
                  <div class="ty-muted">{tr('IP через прокси', 'Proxy IP')}</div>
                  <div style={{ fontFamily: 'var(--mono)' }}>
                    {proxyIp || '—'}
                    {proxyIpv6 ? ` (${proxyIpv6})` : ''}
                  </div>
                </div>
              </>
            )}
          </div>
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openLeakCheckModal(): void {
  const modalId = 'diag-leak-check';
  openModal({
    id: modalId,
    title: tr('Проверка утечек IP и DNS', 'IP & DNS Leak Check'),
    size: 'lg',
    content: <LeakCheckModalContent modalId={modalId} />,
  });
}

/* 3. MTU Scan */
function MtuScanModalContent({ modalId }: { modalId: string }) {
  const [target, setTarget] = useState('1.1.1.1');
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<JsonRecord | null>(null);

  const runScan = async () => {
    setScanning(true);
    setError(null);
    try {
      const res = asRecord(await endpoints.diagnostics.mtuScan({ target: target.trim() || '1.1.1.1' }));
      setResult(res);
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка сканирования MTU', 'MTU scan failed')));
    } finally {
      setScanning(false);
    }
  };

  const recMtu = asNumber(result?.recommended_mtu, 0);
  const recWg = asNumber(result?.recommended_wg_mtu, 0);
  const allFailed = asBool(result?.all_failed, false);
  const rows = asArray(result?.results).map(asRecord);

  const applyMtu = async () => {
    if (!recMtu || allFailed) return;
    try {
      await endpoints.config.saveSettings({ tun_mtu: recMtu });
      showToast(tr(`TUN MTU установлен: ${recMtu}`, `TUN MTU saved: ${recMtu}`), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось сохранить MTU', 'Failed to save MTU')), 'error');
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 180px' }}
          value={target}
          onInput={(e) => setTarget((e.currentTarget as HTMLInputElement).value)}
          placeholder="1.1.1.1"
        />
        <button
          type="button"
          class="btn btn-primary"
          disabled={scanning}
          onClick={() => void runScan()}
        >
          {scanning ? tr('Сканирование...', 'Scanning...') : tr('Сканировать MTU', 'Scan MTU')}
        </button>
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {result && (
        <div class={`tachyon-health-card ${allFailed ? 'is-warn' : 'is-ok'}`} style={{ flexWrap: 'wrap' }}>
          <div style={{ fontSize: '12.5px', fontVariantNumeric: 'tabular-nums' }}>
            {allFailed
              ? tr('Узел не ответил на ICMP DF-запросы', 'Target did not reply to ICMP DF probes')
              : tr(
                  `Рекомендуемый MTU: ${recMtu} (WireGuard/AWG: ${recWg})`,
                  `Recommended MTU: ${recMtu} (WireGuard/AWG: ${recWg})`,
                )}
          </div>
          {!allFailed && recMtu > 0 && (
            <button type="button" class="btn btn-sm" onClick={() => void applyMtu()}>
              {tr(`Применить MTU (${recMtu})`, `Apply MTU (${recMtu})`)}
            </button>
          )}
        </div>
      )}

      {rows.length > 0 && (
        <div class="tbl-wrap">
          <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
            <thead>
              <tr>
                <th>MTU</th>
                <th>ICMP Payload</th>
                <th>{tr('Статус', 'Status')}</th>
                <th style={{ textAlign: 'right' }}>{tr('Задержка', 'Latency')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row, idx) => {
                const ok = asBool(row.ok, false);
                return (
                  <tr key={`${asNumber(row.mtu, idx)}-${idx}`}>
                    <td>{asNumber(row.mtu, 0)}</td>
                    <td>{asNumber(row.payload_bytes, 0)} B</td>
                    <td>
                      <span class={`badge ${ok ? 'badge-ok' : 'badge-danger'}`}>
                        {ok ? 'OK' : tr('Потеря / DF', 'Drop / DF')}
                      </span>
                    </td>
                    <td style={{ textAlign: 'right' }}>
                      {ok ? `${asNumber(row.latency_ms, 0)} ms` : '—'}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openMtuScanModal(): void {
  const modalId = 'diag-mtu-scan';
  openModal({
    id: modalId,
    title: tr('Автоподбор MTU (1460..1280)', 'MTU Auto Scan (1460..1280)'),
    size: 'lg',
    content: <MtuScanModalContent modalId={modalId} />,
  });
}

/* 4. Speedtest */
function SpeedtestModalContent({ modalId }: { modalId: string }) {
  const [sizeMb, setSizeMb] = useState('25');
  const [section, setSection] = useState('direct');
  const [mirror, setMirror] = useState('cloudflare');
  const [snap, setSnap] = useState<JsonRecord | null>(null);
  const [error, setError] = useState<string | null>(null);
  const pollRef = useRef<ReturnType<typeof setInterval> | null>(null);

  const stopPolling = useCallback(() => {
    if (pollRef.current !== null) {
      clearInterval(pollRef.current);
      pollRef.current = null;
    }
  }, []);

  const pollStatus = useCallback(async () => {
    try {
      const next = asRecord(await endpoints.diagnostics.speedtestStatus());
      setSnap(next);
      if (!asBool(next.running, false)) {
        stopPolling();
      }
    } catch (err) {
      stopPolling();
      setError(extractErrorMessage(err, tr('Ошибка статуса замера', 'Speedtest status error')));
    }
  }, [stopPolling]);

  useEffect(() => {
    return () => {
      stopPolling();
    };
  }, [stopPolling]);

  const startTest = async () => {
    stopPolling();
    setError(null);
    try {
      const res = asRecord(
        await endpoints.diagnostics.speedtestStart({
          size_mb: Number(sizeMb),
          section,
          mirror,
        }),
      );
      setSnap(res);
      pollRef.current = setInterval(() => {
        void pollStatus();
      }, 700);
    } catch (err) {
      setError(extractErrorMessage(err, tr('Не удалось запустить замер', 'Speedtest failed to start')));
    }
  };

  const cancelTest = async () => {
    try {
      await endpoints.diagnostics.speedtestCancel();
      stopPolling();
      await pollStatus();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка отмены', 'Cancel failed')), 'error');
    }
  };

  const running = asBool(snap?.running, false);
  const totalBytes = asNumber(snap?.total_bytes, 0);
  const downloaded = asNumber(snap?.downloaded_bytes, 0);
  const pct = totalBytes > 0 ? Math.min(100, Math.round((downloaded / totalBytes) * 100)) : 0;
  const mbps = asNumber(snap?.mbps, 0);

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(120px, 1fr))', gap: '8px' }}>
        <select
          class="ty-select"
          value={sizeMb}
          disabled={running}
          onChange={(e) => setSizeMb((e.currentTarget as HTMLSelectElement).value)}
        >
          <option value="10">10 MB</option>
          <option value="25">25 MB</option>
          <option value="50">50 MB</option>
          <option value="100">100 MB</option>
        </select>
        <select
          class="ty-select"
          value={section}
          disabled={running}
          onChange={(e) => setSection((e.currentTarget as HTMLSelectElement).value)}
        >
          <option value="direct">{tr('Прямой WAN', 'Direct WAN')}</option>
          <option value="core">{tr('Через ядро', 'Through Core')}</option>
        </select>
        <select
          class="ty-select"
          value={mirror}
          disabled={running}
          onChange={(e) => setMirror((e.currentTarget as HTMLSelectElement).value)}
        >
          <option value="cloudflare">Cloudflare</option>
          <option value="selectel">Selectel</option>
          <option value="cachefly">CacheFly</option>
        </select>
      </div>

      <div style={{ display: 'flex', gap: '8px' }}>
        <button
          type="button"
          class="btn btn-primary"
          disabled={running}
          onClick={() => void startTest()}
        >
          {running ? tr('Идёт замер...', 'Running...') : tr('Запустить замер', 'Start speedtest')}
        </button>
        {running && (
          <button type="button" class="btn btn-danger" onClick={() => void cancelTest()}>
            {tr('Отменить', 'Cancel')}
          </button>
        )}
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {snap && (
        <div class="card ty-stack" style={{ gap: '8px', fontVariantNumeric: 'tabular-nums' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
            <span style={{ fontSize: '18px', fontWeight: 700 }}>{mbps.toFixed(1)} Mbps</span>
            <span class="badge badge-proto">{pct}%</span>
          </div>
          <div class="progress">
            <div class="progress-fill" style={{ width: `${Math.max(2, pct)}%` }} />
          </div>
          <div class="ty-muted" style={{ fontSize: '12px' }}>
            {prettyBytes(downloaded)} / {prettyBytes(totalBytes)} · {asNumber(snap.elapsed_ms, 0)} ms
          </div>
          {asString(snap.error) && (
            <div class="badge badge-danger" style={{ whiteSpace: 'normal' }}>
              {asString(snap.error)}
            </div>
          )}
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openSpeedtestModal(): void {
  const modalId = 'diag-speedtest';
  openModal({
    id: modalId,
    title: tr('Замер скорости (Speedtest)', 'Speedtest'),
    size: 'md',
    content: <SpeedtestModalContent modalId={modalId} />,
  });
}

/* 5. Stability / URLTest / TLS Probe / SNI Scan */
function StabilityModalContent({ modalId }: { modalId: string }) {
  const [tab, setTab] = useState<'urltest' | 'tls' | 'sni'>('urltest');
  const [target, setTarget] = useState('www.cloudflare.com');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [latencies, setLatencies] = useState<Array<{ tag: string; ms: number }>>([]);
  const [tlsResult, setTlsResult] = useState<JsonRecord | null>(null);
  const [sniRows, setSniRows] = useState<JsonRecord[]>([]);
  const [bestSni, setBestSni] = useState('');

  const runUrltest = async () => {
    setLoading(true);
    setError(null);
    try {
      const res = asRecord(await endpoints.diagnostics.urltest({}));
      const raw = res.latencies;
      if (Array.isArray(raw)) {
        setLatencies(
          raw.map((item) => {
            const rec = asRecord(item);
            return {
              tag: asString(rec.tag ?? rec.name, 'node'),
              ms: asNumber(rec.delay_ms ?? rec.latency_ms ?? rec.ms, 0),
            };
          }),
        );
      } else {
        setLatencies(
          Object.entries(asRecord(raw)).map(([tag, val]) => ({
            tag,
            ms: asNumber(val, 0),
          })),
        );
      }
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка URL-теста', 'URL test failed')));
    } finally {
      setLoading(false);
    }
  };

  const runTlsProbe = async () => {
    setLoading(true);
    setError(null);
    try {
      const res = asRecord(
        await endpoints.diagnostics.probeTls({ target: target.trim() || 'www.cloudflare.com' }),
      );
      setTlsResult(res);
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка TLS-пробы', 'TLS probe failed')));
    } finally {
      setLoading(false);
    }
  };

  const runSniScan = async () => {
    setLoading(true);
    setError(null);
    try {
      const res = asRecord(await endpoints.diagnostics.sniScan({}));
      setBestSni(asString(res.best_sni));
      setSniRows(asArray(res.candidates ?? res.results).map(asRecord));
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка сканирования SNI', 'SNI scan failed')));
    } finally {
      setLoading(false);
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="modal-tabs" role="tablist">
        <button
          type="button"
          class={`modal-tab${tab === 'urltest' ? ' active' : ''}`}
          onClick={() => setTab('urltest')}
        >
          URL Test
        </button>
        <button
          type="button"
          class={`modal-tab${tab === 'tls' ? ' active' : ''}`}
          onClick={() => setTab('tls')}
        >
          TLS Probe
        </button>
        <button
          type="button"
          class={`modal-tab${tab === 'sni' ? ' active' : ''}`}
          onClick={() => setTab('sni')}
        >
          SNI Scan
        </button>
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {tab === 'urltest' && (
        <div class="ty-stack" style={{ gap: '10px' }}>
          <button
            type="button"
            class="btn btn-primary btn-sm"
            disabled={loading}
            onClick={() => void runUrltest()}
          >
            {loading ? tr('Измерение...', 'Probing...') : tr('Проверить узлы', 'Probe nodes')}
          </button>
          {latencies.length > 0 && (
            <div class="tbl-wrap">
              <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
                <thead>
                  <tr>
                    <th>{tr('Узел', 'Node')}</th>
                    <th style={{ textAlign: 'right' }}>RTT</th>
                  </tr>
                </thead>
                <tbody>
                  {latencies.map((item) => (
                    <tr key={item.tag}>
                      <td style={{ fontFamily: 'var(--mono)' }}>{item.tag}</td>
                      <td style={{ textAlign: 'right' }}>
                        {item.ms > 0 ? `${item.ms} ms` : '—'}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}

      {tab === 'tls' && (
        <div class="ty-stack" style={{ gap: '10px' }}>
          <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
            <input
              type="text"
              class="ty-input"
              style={{ flex: '1 1 200px' }}
              value={target}
              onInput={(e) => setTarget((e.currentTarget as HTMLInputElement).value)}
              placeholder="www.cloudflare.com"
            />
            <button
              type="button"
              class="btn btn-primary btn-sm"
              disabled={loading}
              onClick={() => void runTlsProbe()}
            >
              {loading ? tr('Проверка...', 'Probing...') : tr('Проверить TLS', 'Probe TLS')}
            </button>
          </div>
          {tlsResult && (
            <div class={`tachyon-health-card ${asBool(tlsResult.ok, false) ? 'is-ok' : 'is-error'}`}>
              <div style={{ fontSize: '12.5px', fontVariantNumeric: 'tabular-nums' }}>
                <div>
                  <strong>{asString(tlsResult.target)}</strong> · {asString(tlsResult.tls_version, '—')}
                </div>
                <div class="ty-muted">
                  TCP: {asNumber(tlsResult.tcp_ms, 0)} ms · TLS: {asNumber(tlsResult.tls_ms, 0)} ms · Total: {asNumber(tlsResult.total_ms, 0)} ms
                </div>
                {asString(tlsResult.error) && <div>{asString(tlsResult.error)}</div>}
              </div>
              <span class={`badge ${asBool(tlsResult.ok, false) ? 'badge-ok' : 'badge-danger'}`}>
                {asBool(tlsResult.ok, false) ? 'OK' : 'FAIL'}
              </span>
            </div>
          )}
        </div>
      )}

      {tab === 'sni' && (
        <div class="ty-stack" style={{ gap: '10px' }}>
          <button
            type="button"
            class="btn btn-primary btn-sm"
            disabled={loading}
            onClick={() => void runSniScan()}
          >
            {loading ? tr('Сканирование...', 'Scanning...') : tr('Сканировать SNI', 'Scan SNI')}
          </button>
          {bestSni && (
            <div class="tachyon-health-card is-ok">
              <span>
                {tr('Рекомендуемый SNI', 'Recommended SNI')}: <strong>{bestSni}</strong>
              </span>
              <span class="badge badge-ok">TLS 1.3</span>
            </div>
          )}
          {sniRows.length > 0 && (
            <div class="tbl-wrap">
              <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
                <thead>
                  <tr>
                    <th>{tr('Домен', 'Domain')}</th>
                    <th>TLS 1.3</th>
                    <th style={{ textAlign: 'right' }}>{tr('Задержка', 'Latency')}</th>
                  </tr>
                </thead>
                <tbody>
                  {sniRows.map((row) => (
                    <tr key={asString(row.domain)}>
                      <td style={{ fontFamily: 'var(--mono)' }}>{asString(row.domain)}</td>
                      <td>
                        <span class={`badge ${asBool(row.reachable, false) ? 'badge-ok' : 'badge-off'}`}>
                          {asBool(row.tls13, false) ? 'TLS 1.3' : asBool(row.reachable, false) ? 'TLS 1.2' : '—'}
                        </span>
                      </td>
                      <td style={{ textAlign: 'right' }}>
                        {asBool(row.reachable, false) ? `${asNumber(row.latency_ms, 0)} ms` : '—'}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openStabilityModal(): void {
  const modalId = 'diag-stability';
  openModal({
    id: modalId,
    title: tr('Стабильность / TLS / SNI', 'Stability / TLS / SNI'),
    size: 'lg',
    content: <StabilityModalContent modalId={modalId} />,
  });
}
