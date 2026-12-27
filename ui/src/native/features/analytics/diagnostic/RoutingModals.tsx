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

      {mode === 'device' && deviceResult && (
        <pre class="config-pre" style={{ maxHeight: '260px', fontSize: '11.5px', margin: 0 }}>
          {JSON.stringify(deviceResult, null, 2)}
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
  const [addrResult, setAddrResult] = useState<JsonRecord | null>(null);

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
    setLoading(true);
    setError(null);
    try {
      const res = asRecord(
        await endpoints.diagnostics.addressCheck({ target: addrInput.trim() || 'example.com' }),
      );
      setAddrResult(res);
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

      {addrResult && (
        <pre class="config-pre" style={{ maxHeight: '140px', fontSize: '11.5px', margin: 0 }}>
          {JSON.stringify(addrResult, null, 2)}
        </pre>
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
