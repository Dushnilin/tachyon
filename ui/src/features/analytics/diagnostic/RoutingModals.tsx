import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import {
  asArray,
  asBool,
  asNumber,
  asRecord,
  asString,
  downloadBlobFile,
  downloadBugReportYaml,
  extractErrorMessage,
} from '../helpers';

/* 6. Route Explain & Device Trace */
function RouteExplainModalContent({ modalId }: { modalId: string }) {
  const [mode, setMode] = useState<'route' | 'device'>('route');
  const [clientIp, setClientIp] = useState('192.168.1.100');
  const [target, setTarget] = useState('youtube.com');
  const [port, setPort] = useState('443');
  const [protocol, setProtocol] = useState<'tcp' | 'udp'>('tcp');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [routeResult, setRouteResult] = useState<JsonRecord | null>(null);
  const [deviceResult, setDeviceResult] = useState<JsonRecord | null>(null);

  const runTrace = async () => {
    setLoading(true);
    setError(null);
    try {
      if (mode === 'route') {
        const res = asRecord(
          await endpoints.diagnostics.routeExplain({
            client_ip: clientIp.trim() || '192.168.1.100',
            target: target.trim(),
            port: Number(port) || 443,
            protocol,
          }),
        );
        setRouteResult(res);
      } else {
        const res = asRecord(
          await endpoints.diagnostics.deviceTrace({ ip: clientIp.trim() }),
        );
        setDeviceResult(res);
      }
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка трассировки', 'Trace failed')));
    } finally {
      setLoading(false);
    }
  };

  const steps = asArray(routeResult?.trace_steps ?? routeResult?.steps).map((s) => asString(s));

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="modal-tabs" role="tablist">
        <button
          type="button"
          class={`modal-tab${mode === 'route' ? ' active' : ''}`}
          onClick={() => setMode('route')}
        >
          {tr('Маршрут пакета', 'Route Explain')}
        </button>
        <button
          type="button"
          class={`modal-tab${mode === 'device' ? ' active' : ''}`}
          onClick={() => setMode('device')}
        >
          {tr('Трассировка устройства', 'Device Trace')}
        </button>
      </div>

      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(140px, 1fr))', gap: '8px' }}>
        <input
          type="text"
          class="ty-input"
          value={clientIp}
          onInput={(e) => setClientIp((e.currentTarget as HTMLInputElement).value)}
          placeholder="192.168.1.100"
        />
        {mode === 'route' && (
          <>
            <input
              type="text"
              class="ty-input"
              value={target}
              onInput={(e) => setTarget((e.currentTarget as HTMLInputElement).value)}
              placeholder="youtube.com"
            />
            <input
              type="text"
              class="ty-input"
              value={port}
              onInput={(e) => setPort((e.currentTarget as HTMLInputElement).value)}
              placeholder="443"
            />
            <select
              class="ty-select"
              value={protocol}
              onChange={(e) => setProtocol((e.currentTarget as HTMLSelectElement).value as 'tcp' | 'udp')}
            >
              <option value="tcp">TCP</option>
              <option value="udp">UDP</option>
            </select>
          </>
        )}
      </div>

      <button
        type="button"
        class="btn btn-primary btn-sm"
        disabled={loading}
        onClick={() => void runTrace()}
      >
        {loading ? tr('Трассировка...', 'Tracing...') : tr('Проверить маршрут', 'Explain route')}
      </button>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {mode === 'route' && routeResult && (
        <div class="card ty-stack" style={{ gap: '8px', fontSize: '12.5px' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
            <strong>
              {asString(routeResult.matched_section_label ?? routeResult.matched_section, 'direct')}
            </strong>
            <span class="badge badge-proto">
              {asString(routeResult.resolved_outbound ?? routeResult.selected_outbound, 'direct')}
            </span>
          </div>
          <div class="ty-muted">{asString(routeResult.matched_reason, '—')}</div>
          <div>
            DNS: <code>{asString(routeResult.dns_strategy, '—')}</code> · {tr('Тип', 'Type')}:{' '}
            <code>{asString(routeResult.connection_type, '—')}</code>
          </div>
          {steps.length > 0 && (
            <ol style={{ margin: '4px 0 0 18px', padding: 0, display: 'flex', flexDirection: 'column', gap: '4px' }}>
              {steps.map((step, idx) => (
                <li key={`${idx}-${step}`}>{step}</li>
              ))}
            </ol>
          )}
        </div>
      )}

      {mode === 'device' && deviceResult && (() => {
        const dev = asRecord(deviceResult.device);
        const qos = asRecord(deviceResult.qos);
        const conns = asRecord(deviceResult.connections);
        const matchedSections = asArray(deviceResult.matched_sections).map(asRecord);
        const byOutbound = Object.entries(asRecord(conns.by_outbound));
        const byOutboundLabels = asRecord(conns.by_outbound_labels);
        const sample = asArray(conns.sample).map(asRecord);
        const events = asArray(deviceResult.events).map(asRecord);
        return (
          <div class="ty-stack" style={{ gap: '10px', fontSize: '12.5px' }}>
            <div class="card" style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: '8px' }}>
              <div>
                <div class="ty-muted">{tr('Устройство', 'Device')}</div>
                <strong>
                  {asString(dev.custom_name || dev.hostname || deviceResult.ip, '—')}
                </strong>
                {asString(dev.mac) && (
                  <div class="ty-muted" style={{ fontSize: '11.5px', fontFamily: 'var(--mono)' }}>
                    {asString(dev.mac)}
                  </div>
                )}
              </div>
              <div>
                <div class="ty-muted">IP</div>
                <div style={{ fontFamily: 'var(--mono)' }}>{asString(deviceResult.ip, '—')}</div>
              </div>
              <div>
                <div class="ty-muted">QoS</div>
                <span class={`badge ${asBool(qos.active ?? qos.enabled, false) ? 'badge-ok' : 'badge-off'}`}>
                  {asString(qos.profile || qos.tier || qos.status, asBool(qos.active ?? qos.enabled, false) ? 'ON' : 'OFF')}
                </span>
              </div>
              <div>
                <div class="ty-muted">{tr('Соединения', 'Connections')}</div>
                <div style={{ fontVariantNumeric: 'tabular-nums' }}>
                  <strong>{asNumber(conns.total, 0)}</strong>{' '}
                  <span class="ty-muted">
                    (TCP {asNumber(conns.tcp_count, 0)} · UDP {asNumber(conns.udp_count, 0)})
                  </span>
                </div>
              </div>
            </div>

            {matchedSections.length > 0 && (
              <div class="ty-stack" style={{ gap: '4px' }}>
                <b style={{ fontSize: '12px' }}>{tr('Подходящие секции', 'Matched sections')}</b>
                <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
                  {matchedSections.map((sec, idx) => (
                    <span key={asString(sec.id, String(idx))} class="badge badge-proto">
                      {asString(sec.label || sec.name || sec.id)}
                    </span>
                  ))}
                </div>
              </div>
            )}

            {byOutbound.length > 0 && (
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
                {byOutbound.map(([tag, count]) => (
                  <span key={tag} class="badge badge-ok">
                    {asString(byOutboundLabels[tag], tag)}: {asNumber(count, 0)}
                  </span>
                ))}
              </div>
            )}

            {sample.length > 0 && (
              <div class="tbl-wrap" style={{ maxHeight: '200px', overflowY: 'auto' }}>
                <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
                  <thead>
                    <tr>
                      <th>{tr('Хост', 'Host')}</th>
                      <th>{tr('Протокол', 'Proto')}</th>
                      <th>{tr('Маршрут', 'Outbound')}</th>
                      <th>{tr('Правило', 'Rule')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {sample.map((row, idx) => (
                      <tr key={asString(row.id, String(idx))}>
                        <td>{asString(row.host || row.dst_ip, '—')}</td>
                        <td>{asString(row.network, 'tcp').toUpperCase()}</td>
                        <td>{asString(row.outbound_label || row.outbound, '—')}</td>
                        <td class="ty-muted">{asString(row.rule, '—')}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}

            {events.length > 0 && (
              <div class="ty-stack" style={{ gap: '4px' }}>
                <b style={{ fontSize: '12px' }}>{tr('Последние события', 'Recent events')}</b>
                <div class="logs-box" style={{ maxHeight: '110px', fontSize: '11.5px' }}>
                  {events
                    .slice(0, 8)
                    .map((ev) => `[${asString(ev.level, 'info')}] ${asString(ev.message, '—')}`)
                    .join('\n')}
                </div>
              </div>
            )}
          </div>
        );
      })()}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openRouteExplainModal(): void {
  const modalId = 'diag-route-explain';
  openModal({
    id: modalId,
    title: tr('Трассировка маршрута', 'Route Decision Explainer'),
    size: 'lg',
    content: <RouteExplainModalContent modalId={modalId} />,
  });
}

/* 7. Service Check (Unlock Probe + Address Check) */
function ServiceCheckModalContent({ modalId }: { modalId: string }) {
  const [loading, setLoading] = useState(false);
  const [addrInput, setAddrInput] = useState('example.com');
  const [error, setError] = useState<string | null>(null);
  const [services, setServices] = useState<JsonRecord[]>([]);
  const [addrRows, setAddrRows] = useState<JsonRecord[]>([]);
  const [addrMeta, setAddrMeta] = useState<string>('');

  const runServiceProbe = async () => {
    setLoading(true);
    setError(null);
    try {
      const res = asRecord(await endpoints.diagnostics.unlockProbe({}));
      setServices(asArray(res.services ?? res.results).map(asRecord));
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка проверки сервисов', 'Service check failed')));
    } finally {
      setLoading(false);
    }
  };

  const runAddressCheck = async () => {
    const cleanHost = addrInput.trim();
    if (!cleanHost) {
      setError(tr('Укажите домен или IP для проверки', 'Enter a host or IP to check'));
      return;
    }
    setLoading(true);
    setError(null);
    setAddrMeta('');
    try {
      const res = asRecord(
        await endpoints.diagnostics.addressCheck({ host: cleanHost }),
      );
      if (res.ok === false) {
        setAddrRows([]);
        setError(asString(res.error, tr('Проверка адреса не удалась', 'Address check failed')));
      } else {
        const list = asArray(res.results).map(asRecord);
        setAddrRows(list);
        if (list.length === 0) {
          setAddrMeta(tr('Адреса не найдены', 'No addresses returned'));
        }
      }
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка проверки адреса', 'Address check failed')));
    } finally {
      setLoading(false);
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
        <span class="ty-muted" style={{ fontSize: '12.5px' }}>
          {tr('Проверка доступности сервисов и одиночного адреса.', 'Check service availability and single address health.')}
        </span>
        <button
          type="button"
          class="btn btn-primary btn-sm"
          disabled={loading}
          onClick={() => void runServiceProbe()}
        >
          {loading ? tr('Проверка...', 'Checking...') : tr('Проверить сервисы', 'Check services')}
        </button>
      </div>

      <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 200px' }}
          value={addrInput}
          onInput={(e) => setAddrInput((e.currentTarget as HTMLInputElement).value)}
          placeholder="example.com"
        />
        <button
          type="button"
          class="btn btn-sm"
          disabled={loading}
          onClick={() => void runAddressCheck()}
        >
          {tr('Проверить адрес', 'Check address')}
        </button>
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {addrMeta && (
        <div class="ty-muted" style={{ fontSize: '12px' }}>
          {addrMeta}
        </div>
      )}

      {addrRows.length > 0 && (
        <div class="tbl-wrap" style={{ maxHeight: '220px', overflowY: 'auto' }}>
          <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
            <thead>
              <tr>
                <th>{tr('Хост / IP', 'Host / IP')}</th>
                <th>TCP / TLS</th>
                <th style={{ textAlign: 'right' }}>TTFB / {tr('Скорость', 'Rate')}</th>
                <th>{tr('Вердикт', 'Verdict')}</th>
              </tr>
            </thead>
            <tbody>
              {addrRows.map((row, idx) => {
                const tcpOk = asBool(row.tcp, false);
                const tlsOk = asBool(row.tls, false);
                const ttfb = asNumber(row.ttfb_ms, 0);
                const rate = asNumber(row.rate_kbps, 0);
                return (
                  <tr key={`${asString(row.ip)}-${idx}`}>
                    <td>
                      <div style={{ fontWeight: 500 }}>{asString(row.host || addrInput, '—')}</div>
                      <div class="ty-muted" style={{ fontSize: '11.5px', fontFamily: 'var(--mono)' }}>
                        {asString(row.ip, '—')}
                        {asNumber(row.port, 0) > 0 ? `:${asNumber(row.port, 0)}` : ''}
                      </div>
                    </td>
                    <td>
                      <span class={`badge ${tcpOk ? 'badge-ok' : 'badge-danger'}`} style={{ marginRight: '4px' }}>
                        TCP
                      </span>
                      <span class={`badge ${tlsOk ? 'badge-ok' : 'badge-danger'}`}>
                        TLS
                      </span>
                    </td>
                    <td style={{ textAlign: 'right', whiteSpace: 'nowrap' }}>
                      {ttfb > 0 ? `${ttfb} ms` : '—'}
                      {rate > 0 ? ` · ${rate} kbps` : ''}
                    </td>
                    <td>
                      {asString(row.verdict || row.cause || row.error, tcpOk && tlsOk ? 'OK' : 'FAIL')}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      {services.length > 0 && (
        <div class="tbl-wrap" style={{ maxHeight: '280px', overflowY: 'auto' }}>
          <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
            <thead>
              <tr>
                <th>{tr('Сервис', 'Service')}</th>
                <th>{tr('Категория', 'Category')}</th>
                <th>{tr('Статус', 'Status')}</th>
                <th style={{ textAlign: 'right' }}>{tr('Задержка', 'Latency')}</th>
              </tr>
            </thead>
            <tbody>
              {services.map((svc) => {
                const ok = asBool(svc.reachable, false);
                return (
                  <tr key={asString(svc.host ?? svc.service)}>
                    <td>{asString(svc.service)}</td>
                    <td class="ty-muted">{asString(svc.category)}</td>
                    <td>
                      <span class={`badge ${ok ? 'badge-ok' : 'badge-danger'}`}>
                        {ok ? 'OK' : tr('Нет ответа', 'Down')}
                      </span>
                    </td>
                    <td style={{ textAlign: 'right' }}>
                      {ok ? `${asNumber(svc.latency_ms, 0)} ms` : '—'}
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

export function openServiceCheckModal(): void {
  const modalId = 'diag-service-check';
  openModal({
    id: modalId,
    title: tr('Проверка доступности сервисов', 'Service Check'),
    size: 'lg',
    content: <ServiceCheckModalContent modalId={modalId} />,
  });
}

/* 8. Support Bundle & Blackbox */
function SupportModalContent({ modalId }: { modalId: string }) {
  const [loading, setLoading] = useState(false);
  const [bundle, setBundle] = useState<JsonRecord | null>(null);
  const [blackboxes, setBlackboxes] = useState<JsonRecord[]>([]);
  const [error, setError] = useState<string | null>(null);

  const loadSupportBundle = async () => {
    setLoading(true);
    setError(null);
    try {
      const [bundleRes, bbRes] = await Promise.all([
        endpoints.diagnostics.supportBundle(),
        endpoints.diagnostics.blackbox(),
      ]);
      setBundle(asRecord(bundleRes));
      setBlackboxes(asArray(asRecord(bbRes).items).map(asRecord));
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка загрузки пакета поддержки', 'Failed to load support bundle')));
    } finally {
      setLoading(false);
    }
  };

  const handleCapture = async () => {
    setLoading(true);
    try {
      await endpoints.diagnostics.blackboxCapture({ reason: 'manual' });
      const bbRes = asRecord(await endpoints.diagnostics.blackbox());
      setBlackboxes(asArray(bbRes.items).map(asRecord));
      showToast(tr('Снимок Blackbox сохранён', 'Blackbox captured'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось снять Blackbox', 'Capture failed')), 'error');
    } finally {
      setLoading(false);
    }
  };

  const handleBugreportDownload = async () => {
    try {
      await downloadBugReportYaml();
      showToast(tr('YAML баг-репорт скачан', 'YAML bug report downloaded'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка генерации баг-репорта', 'Failed')), 'error');
    }
  };

  const handleBundleDownload = () => {
    if (!bundle) return;
    downloadBlobFile(
      JSON.stringify(bundle, null, 2),
      'tachyon-support-bundle.json',
      'application/json;charset=utf-8',
    );
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
        <button
          type="button"
          class="btn btn-primary btn-sm"
          disabled={loading}
          onClick={() => void loadSupportBundle()}
        >
          {loading ? tr('Сбор...', 'Collecting...') : tr('Собрать Support Bundle', 'Collect Support Bundle')}
        </button>
        <button
          type="button"
          class="btn btn-sm"
          disabled={loading}
          onClick={() => void handleCapture()}
        >
          {tr('Снять Blackbox', 'Capture Blackbox')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => void handleBugreportDownload()}>
          {tr('Скачать YAML баг-репорт', 'Download YAML Bugreport')}
        </button>
        {bundle && (
          <button type="button" class="btn btn-sm" onClick={handleBundleDownload}>
            {tr('Скачать JSON', 'Download JSON')}
          </button>
        )}
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {blackboxes.length > 0 && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <b style={{ fontSize: '12.5px' }}>Blackbox ({blackboxes.length})</b>
          {blackboxes.slice(0, 6).map((item, idx) => (
            <div key={asString(item.id, String(idx))} class="tachyon-health-card">
              <span style={{ fontFamily: 'var(--mono)', fontSize: '12px' }}>
                {asString(item.id, `bb-${idx}`)}
              </span>
              <span class="ty-muted" style={{ fontSize: '12px' }}>
                {asString(item.reason, 'manual')}
              </span>
            </div>
          ))}
        </div>
      )}

      {bundle && (
        <pre class="config-pre" style={{ maxHeight: '240px', fontSize: '11.5px', margin: 0 }}>
          {JSON.stringify(bundle, null, 2)}
        </pre>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openSupportModal(): void {
  const modalId = 'diag-support-bundle';
  openModal({
    id: modalId,
    title: tr('Пакет поддержки и Blackbox', 'Support Bundle & Blackbox'),
    size: 'lg',
    content: <SupportModalContent modalId={modalId} />,
  });
}
