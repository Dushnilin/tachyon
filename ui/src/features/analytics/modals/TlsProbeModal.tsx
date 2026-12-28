import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { closeModal, openModal } from '../../../store/modalStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';

const FINGERPRINTS = ['chrome', 'firefox', 'safari', 'ios', 'randomized', 'default'];

function TlsProbeModalContent({ modalId }: { modalId: string }) {
  const [tab, setTab] = useState<'tls' | 'urltest' | 'sni'>('tls');
  const [target, setTarget] = useState('www.microsoft.com');
  const [sni, setSni] = useState('');
  const [fingerprint, setFingerprint] = useState('chrome');
  const [httpGet, setHttpGet] = useState('/');
  const [routingMark, setRoutingMark] = useState('');
  const [timeoutMs, setTimeoutMs] = useState('5000');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [tlsResult, setTlsResult] = useState<JsonRecord | null>(null);
  const [latencies, setLatencies] = useState<Array<{ tag: string; ms: number }>>([]);
  const [sniRows, setSniRows] = useState<JsonRecord[]>([]);
  const [bestSni, setBestSni] = useState('');

  const runTlsProbe = async () => {
    setLoading(true);
    setError(null);
    try {
      const payload: JsonRecord = {
        target: target.trim() || 'www.microsoft.com',
        fingerprint,
        timeout_ms: Math.max(500, Number(timeoutMs) || 5000),
      };
      if (sni.trim()) payload.sni = sni.trim();
      if (httpGet.trim()) payload.http_get = httpGet.trim();
      if (routingMark.trim()) payload.routing_mark = routingMark.trim();
      setTlsResult(asRecord(await endpoints.diagnostics.probeTls(payload)));
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка TLS-пробы', 'TLS probe failed')));
    } finally {
      setLoading(false);
    }
  };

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
        setLatencies(Object.entries(asRecord(raw)).map(([tag, val]) => ({ tag, ms: asNumber(val, 0) })));
      }
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка URL-теста', 'URL test failed')));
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
        <button type="button" role="tab" aria-selected={tab === 'tls'} class={`modal-tab${tab === 'tls' ? ' active' : ''}`} onClick={() => setTab('tls')}>
          TLS / Donor Probe
        </button>
        <button type="button" role="tab" aria-selected={tab === 'urltest'} class={`modal-tab${tab === 'urltest' ? ' active' : ''}`} onClick={() => setTab('urltest')}>
          URL Test
        </button>
        <button type="button" role="tab" aria-selected={tab === 'sni'} class={`modal-tab${tab === 'sni' ? ' active' : ''}`} onClick={() => setTab('sni')}>
          SNI Scan
        </button>
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {tab === 'tls' && (
        <div class="ty-stack" style={{ gap: '10px' }}>
          <div class="ty-fuzzer-grid">
            <label class="ty-fuzzer-field">
              <span class="ty-fuzzer-label">{tr('Цель (host[:port])', 'Target (host[:port])')}</span>
              <input type="text" class="ty-input" value={target} onInput={(e) => setTarget((e.currentTarget as HTMLInputElement).value)} placeholder="www.microsoft.com" />
            </label>
            <label class="ty-fuzzer-field">
              <span class="ty-fuzzer-label">SNI ({tr('необяз.', 'optional')})</span>
              <input type="text" class="ty-input" value={sni} onInput={(e) => setSni((e.currentTarget as HTMLInputElement).value)} placeholder={target} />
            </label>
            <label class="ty-fuzzer-field">
              <span class="ty-fuzzer-label">uTLS Fingerprint</span>
              <select class="ty-select" value={fingerprint} onChange={(e) => setFingerprint((e.currentTarget as HTMLSelectElement).value)}>
                {FINGERPRINTS.map((fp) => <option key={fp} value={fp}>{fp}</option>)}
              </select>
            </label>
            <label class="ty-fuzzer-field">
              <span class="ty-fuzzer-label">HTTP GET path</span>
              <input type="text" class="ty-input" value={httpGet} onInput={(e) => setHttpGet((e.currentTarget as HTMLInputElement).value)} placeholder="/" />
            </label>
            <label class="ty-fuzzer-field">
              <span class="ty-fuzzer-label">Routing Mark</span>
              <input type="text" class="ty-input" value={routingMark} onInput={(e) => setRoutingMark((e.currentTarget as HTMLInputElement).value)} placeholder="0x100" />
            </label>
            <label class="ty-fuzzer-field">
              <span class="ty-fuzzer-label">Timeout (ms)</span>
              <input type="number" class="ty-input" value={timeoutMs} min={500} max={30000} onInput={(e) => setTimeoutMs((e.currentTarget as HTMLInputElement).value)} />
            </label>
          </div>
          <button type="button" class="btn btn-primary btn-sm" disabled={loading} onClick={() => void runTlsProbe()}>
            {loading ? tr('Проверка...', 'Probing...') : tr('Проверить TLS', 'Probe TLS')}
          </button>
          {tlsResult && (() => {
            const d = asRecord(tlsResult.data ?? tlsResult);
            const cert = asRecord(d.certificate ?? d.cert);
            const sanRaw = d.san ?? cert.san ?? d.dns_names ?? cert.dns_names;
            const meta: Array<[string, string]> = [
              ['Subject', asString(d.subject ?? cert.subject)],
              ['Issuer', asString(d.issuer ?? cert.issuer)],
              ['SAN', Array.isArray(sanRaw) ? sanRaw.map(String).join(', ') : asString(sanRaw)],
              ['Cipher', asString(d.cipher ?? d.cipher_suite)],
            ];
            return (
              <div class={`tachyon-health-card ${asBool(tlsResult.ok, false) ? 'is-ok' : 'is-error'}`} style={{ flexDirection: 'column', alignItems: 'stretch', gap: '6px' }}>
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
                  <div style={{ fontSize: '12.5px', fontVariantNumeric: 'tabular-nums' }}>
                    <div>
                      <strong>{asString(tlsResult.target, target)}</strong> · {asString(tlsResult.tls_version, '—')}
                      {asString(tlsResult.alpn) ? ` · ALPN ${asString(tlsResult.alpn)}` : ''}
                      {asNumber(tlsResult.http_status, 0) > 0 ? ` · HTTP ${asNumber(tlsResult.http_status, 0)}` : ''}
                    </div>
                    <div class="ty-muted">
                      TCP: {asNumber(tlsResult.tcp_ms, 0)} ms · TLS: {asNumber(tlsResult.tls_ms, 0)} ms · Total: {asNumber(tlsResult.total_ms, 0)} ms
                    </div>
                    {meta.some(([, v]) => v) && (
                      <div class="mono ty-muted" style={{ fontSize: '11px', marginTop: '4px', wordBreak: 'break-word' }}>
                        {meta.filter(([, v]) => v).map(([k, v]) => <div key={k}>{k}: {v}</div>)}
                      </div>
                    )}
                    {asString(tlsResult.error) && <div style={{ color: 'var(--danger)' }}>{asString(tlsResult.error)}</div>}
                  </div>
                  <span class={`badge ${asBool(tlsResult.ok, false) ? 'badge-ok' : 'badge-danger'}`}>
                    {asBool(tlsResult.ok, false) ? 'OK' : 'FAIL'}
                  </span>
                </div>
                <details>
                  <summary class="ty-muted" style={{ fontSize: '11px', cursor: 'pointer' }}>JSON</summary>
                  <pre class="config-pre" style={{ maxHeight: '180px', fontSize: '11px', margin: '4px 0 0' }}>
                    {JSON.stringify(tlsResult.data ?? tlsResult, null, 2)}
                  </pre>
                </details>
              </div>
            );
          })()}
        </div>
      )}

      {tab === 'urltest' && (
        <div class="ty-stack" style={{ gap: '10px' }}>
          <button type="button" class="btn btn-primary btn-sm" disabled={loading} onClick={() => void runUrltest()}>
            {loading ? tr('Измерение...', 'Probing...') : tr('Проверить узлы', 'Probe nodes')}
          </button>
          {latencies.length > 0 && (
            <div class="ty-table-scroll">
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
                      <td style={{ textAlign: 'right' }}>{item.ms > 0 ? `${item.ms} ms` : '—'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}

      {tab === 'sni' && (
        <div class="ty-stack" style={{ gap: '10px' }}>
          <button type="button" class="btn btn-primary btn-sm" disabled={loading} onClick={() => void runSniScan()}>
            {loading ? tr('Сканирование...', 'Scanning...') : tr('Сканировать SNI', 'Scan SNI')}
          </button>
          {bestSni && (
            <div class="tachyon-health-card is-ok">
              <span>{tr('Рекомендуемый SNI', 'Recommended SNI')}: <strong>{bestSni}</strong></span>
              <span class="badge badge-ok">TLS 1.3</span>
            </div>
          )}
          {sniRows.length > 0 && (
            <div class="ty-table-scroll">
              <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
                <thead>
                  <tr>
                    <th>{tr('Домен', 'Domain')}</th>
                    <th>TLS</th>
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

export function openTlsProbeModal(): void {
  const modalId = 'diag-tls-probe';
  openModal({
    id: modalId,
    title: tr('TLS / Donor Probe · URLTest · SNI Scan', 'TLS / Donor Probe · URLTest · SNI Scan'),
    size: 'lg',
    content: <TlsProbeModalContent modalId={modalId} />,
  });
}
