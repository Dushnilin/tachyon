import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconGlobe, IconRefresh, IconSearch } from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { closeModal, openModal } from '../../../store/modalStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';

const PLUS_STORAGE_KEY = 'tachyon.dns-leak.plus';

function readPlusPref(): boolean {
  try {
    return typeof localStorage !== 'undefined' && localStorage.getItem(PLUS_STORAGE_KEY) === '1';
  } catch {
    return false;
  }
}

function LeakCheckModalContent({ modalId }: { modalId: string }) {
  const [plus, setPlus] = useState<boolean>(readPlusPref);
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState(0);
  const [stageText, setStageText] = useState(tr('Подготовка проверки утечек IP и DNS...', 'Initializing IP & DNS leak test...'));
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<JsonRecord | null>(null);
  const pollRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const mountedRef = useRef(true);

  const stopPolling = useCallback(() => {
    if (pollRef.current !== null) {
      clearInterval(pollRef.current);
      pollRef.current = null;
    }
  }, []);

  const startTest = useCallback(async (usePlus: boolean) => {
    stopPolling();
    setRunning(true);
    setError(null);
    setResult(null);
    setProgress(15);
    setStageText(tr('Опрос прямого канала и прокси...', 'Querying direct connection and proxy outbound...'));
    try {
      const startRes = asRecord(await endpoints.diagnostics.leakCheckStart({ plus: usePlus }));
      if (!mountedRef.current) return;
      if (startRes.data && typeof startRes.data === 'object') {
        setResult(asRecord(startRes.data));
        setProgress(100);
        setStageText(tr('Проверка завершена', 'Diagnostic check completed'));
        setRunning(false);
        return;
      }
      const jobId = asString(startRes.job_id);
      const pollOnce = async () => {
        try {
          const st = asRecord(await endpoints.diagnostics.leakCheckStatus(jobId || undefined));
          if (!mountedRef.current) return;
          const pct = asNumber(st.progress, 50);
          setProgress(Math.max(15, Math.min(100, pct)));
          const stage = asString(st.stage);
          if (stage === 'dns') setStageText(tr('Проверка вышестоящих DNS-резолверов...', 'Testing upstream DNS resolvers...'));
          else if (stage === 'ip') setStageText(tr('Опрос прямого канала и прокси...', 'Querying direct connection and proxy outbound...'));
          const status = asString(st.status).toLowerCase();
          if (status === 'done' || (!asBool(st.running, false) && st.data)) {
            stopPolling();
            setProgress(100);
            setStageText(tr('Проверка завершена', 'Diagnostic check completed'));
            setResult(asRecord(st.data ?? st));
            setRunning(false);
          } else if (status === 'error' || status === 'failed' || status === 'not_found') {
            stopPolling();
            setError(asString(st.error, tr('Проверка завершилась с ошибкой', 'Leak check failed')));
            setRunning(false);
          }
        } catch (err) {
          if (!mountedRef.current) return;
          stopPolling();
          setError(extractErrorMessage(err, tr('Ошибка получения статуса проверки', 'Failed to poll leak check')));
          setRunning(false);
        }
      };
      pollRef.current = setInterval(() => {
        void pollOnce();
      }, 900);
    } catch (err) {
      if (!mountedRef.current) return;
      setError(extractErrorMessage(err, tr('Не удалось запустить проверку утечек', 'Failed to start leak check')));
      setRunning(false);
    }
  }, [stopPolling]);

  useEffect(() => {
    mountedRef.current = true;
    void startTest(plus);
    return () => {
      mountedRef.current = false;
      stopPolling();
    };
    // Auto-run once on mount with saved preference.
  }, []);

  const handleTogglePlus = (next: boolean) => {
    setPlus(next);
    try {
      localStorage.setItem(PLUS_STORAGE_KEY, next ? '1' : '0');
    } catch {
      // ignore storage errors
    }
  };

  const ipLeak = asRecord(result?.ip_leak);
  const dnsLeak = asRecord(result?.dns_leak);
  const v6 = asRecord(result?.ipv6_leak);
  const directIpv6 = asString(v6.direct_ipv6 ?? result?.direct_ipv6 ?? ipLeak.direct_ipv6);
  const proxyIpv6 = asString(v6.proxy_ipv6 ?? result?.proxy_ipv6 ?? ipLeak.proxy_ipv6);
  const ipv6Leaked = asBool(v6.ipv6_leaked ?? result?.ipv6_leaked ?? ipLeak.ipv6_leaked, false);
  const ipv6GuardOn = asBool(v6.ipv6_leak_guard ?? result?.ipv6_leak_guard ?? ipLeak.ipv6_leak_guard, false);
  const proxyOnline = asBool(ipLeak.proxy_online, false);
  const isDirectRouting = proxyOnline && (asBool(ipLeak.leaked, false) || asString(ipLeak.direct_ip) === asString(ipLeak.proxy_ip));
  const hasIpv6Telemetry = Boolean(directIpv6 || proxyIpv6 || result?.ipv6_effective_state || typeof v6.ipv6_leaked === 'boolean');

  const proxyDns = asArray(dnsLeak.dns_servers).map(asRecord);
  const directDns = asArray(dnsLeak.direct_dns_servers).map(asRecord);
  const routerDns = asArray(dnsLeak.router_dns_servers).map(asRecord);
  const dnsRows: JsonRecord[] = [
    ...routerDns.map((s) => ({ ...s, _path: tr('Router DNS (127.0.0.1)', 'Router DNS (127.0.0.1)') })),
    ...proxyDns.map((s) => ({ ...s, _path: tr('через Proxy (HTTP)', 'via Proxy (HTTP probe)') })),
    ...directDns.map((s) => ({ ...s, _path: tr('через WAN (HTTP)', 'via WAN (HTTP probe)') })),
  ];
  const wanCap = asRecord(dnsLeak.wan_dns_capture);
  const dohProbe = asRecord(dnsLeak.doh_tls_probe);
  const configuredDns = asArray(dnsLeak.configured_dns).map(asRecord).filter((s) => {
    const tag = asString(s.tag);
    const proto = asString(s.protocol);
    return !tag.startsWith('dns-health-') && ['https', 'tls', 'quic', 'h3', 'udp', 'tcp'].includes(proto) && asString(s.server) !== '127.0.0.1';
  });

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="tachyon-health-card" style={{ flexWrap: 'wrap' }}>
        <span class="ty-muted" style={{ fontSize: '12px', flex: '1 1 280px' }}>
          {tr('Одновременная проверка публичного IP и DNS-резолверов через прямой канал и прокси.', 'Simultaneous check of public IP and DNS resolvers via direct WAN and proxy.')}
        </span>
        <label class="ty-fuzzer-chip">
          <input type="checkbox" disabled={running} checked={plus} onChange={(e) => handleTogglePlus((e.currentTarget as HTMLInputElement).checked)} />
          <span>{tr('Режим Plus', 'Plus mode')}</span>
        </label>
      </div>

      <div style={{ fontSize: '12px', color: 'var(--text2)' }}>{stageText}</div>
      {running && (
        <div class="ty-bench-progress">
          <div class="ty-bench-progress__fill" style={{ width: `${progress}%` }} />
        </div>
      )}

      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}

      {result && (
        <div class="ty-stack" style={{ gap: '12px' }}>
          <section class="card ty-stack" style={{ gap: '8px' }}>
            <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '13px' }}>
              <IconGlobe size={14} />
              {tr('Изоляция публичного IP', 'Public IP Address Isolation')}
            </b>
            <div class={`tachyon-health-card ${!proxyOnline ? '' : isDirectRouting || ipv6Leaked ? 'is-warn' : 'is-ok'}`} style={{ fontSize: '12px' }}>
              {!proxyOnline
                ? tr('Прокси-канал неактивен или не настроен для локальной проверки.', 'Proxy outbound is inactive or not configured.')
                : isDirectRouting
                  ? tr('Прямое соединение (WAN): IP совпадает с адресом провайдера.', 'Direct connection (WAN): public IP matches ISP.')
                  : ipv6Leaked
                    ? tr('Обнаружена утечка IPv6: IPv4 скрыт, но IPv6 совпадает с WAN.', 'IPv6 egress leak detected.')
                    : tr('Публичный IP скрыт за прокси-каналом.', 'Public IP is concealed behind proxy outbound.')}
            </div>
            <div class="tbl-wrap">
              <table class="ty-table" style={{ fontSize: '12px' }}>
                <thead>
                  <tr>
                    <th>{tr('Канал', 'Connection Path')}</th>
                    <th>{tr('Публичный IP', 'Observed Public IP')}</th>
                    <th>{tr('Локация', 'Location')}</th>
                    <th>{tr('Провайдер / ASN', 'ISP / Org')}</th>
                    <th style={{ textAlign: 'center' }}>{tr('Статус', 'Status')}</th>
                  </tr>
                </thead>
                <tbody>
                  <tr>
                    <td><strong>{tr('Прямой WAN (ISP)', 'Direct WAN (ISP)')}</strong></td>
                    <td><code>{asString(ipLeak.direct_ip, '—')}</code></td>
                    <td>{[asString(ipLeak.direct_country), asString(ipLeak.direct_city)].filter(Boolean).join(', ') || '—'}</td>
                    <td>{asString(ipLeak.direct_isp, '—')}</td>
                    <td style={{ textAlign: 'center' }}><span class="badge badge-off">WAN</span></td>
                  </tr>
                  <tr>
                    <td><strong>{tr('Прокси-выход', 'Proxy Outbound')}</strong></td>
                    <td><code>{asString(ipLeak.proxy_ip, '—')}</code></td>
                    <td>{[asString(ipLeak.proxy_country), asString(ipLeak.proxy_city)].filter(Boolean).join(', ') || '—'}</td>
                    <td>{asString(ipLeak.proxy_org, '—')}</td>
                    <td style={{ textAlign: 'center' }}>
                      <span class={`badge ${!proxyOnline ? 'badge-off' : isDirectRouting ? 'badge-proto' : 'badge-ok'}`}>
                        {!proxyOnline ? 'INACTIVE' : isDirectRouting ? 'DIRECT' : 'SECURE'}
                      </span>
                    </td>
                  </tr>
                </tbody>
              </table>
            </div>
            {hasIpv6Telemetry && (
              <div class="tachyon-health-card" style={{ fontSize: '11.5px', flexWrap: 'wrap' }}>
                <div style={{ display: 'flex', gap: '12px', flexWrap: 'wrap' }}>
                  {asString(result.ipv6_effective_state) && <span>IPv6: {asString(result.ipv6_effective_state)}</span>}
                  <span><strong>Direct IPv6:</strong> <code>{directIpv6 || '—'}</code></span>
                  <span><strong>Proxy IPv6:</strong> <code>{proxyIpv6 || (ipv6GuardOn ? tr('Защищён (Leak Guard)', 'Guarded (Leak Guard)') : '—')}</code></span>
                </div>
                <span class={`badge ${ipv6Leaked ? 'badge-danger' : ipv6GuardOn || (proxyIpv6 && proxyIpv6 !== directIpv6) ? 'badge-ok' : 'badge-off'}`}>
                  {ipv6Leaked ? 'IPv6 LEAKED' : ipv6GuardOn ? 'IPv6 LEAK GUARD' : proxyIpv6 ? 'IPv6 TUNNELED' : 'IPv6 N/A'}
                </span>
              </div>
            )}
          </section>

          <section class="card ty-stack" style={{ gap: '8px' }}>
            <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '13px' }}>
              <IconSearch size={14} />
              {tr('Анализ вышестоящих DNS-резолверов', 'DNS Upstream Resolver Analysis')}
            </b>
            <div class={`tachyon-health-card ${asBool(dnsLeak.leaked ?? dnsLeak.dns_leaked, false) || asString(dnsLeak.verdict) === 'plaintext_observed' ? 'is-warn' : proxyDns.length > 0 ? 'is-ok' : ''}`} style={{ fontSize: '12px' }}>
              {asString(dnsLeak.verdict) === 'plaintext_observed'
                ? tr('Тестовые DNS-запросы замечены в открытом виде на интерфейсе WAN.', 'Unencrypted DNS queries observed on WAN.')
                : proxyDns.length === 0
                  ? tr('DNS-резолверы через прокси не зафиксированы.', 'No proxy DNS resolvers captured.')
                  : asBool(dnsLeak.leaked ?? dnsLeak.dns_leaked, false)
                    ? tr('Обнаружено совпадение резолвера с настроенным WAN DNS.', 'Resolver matches a configured WAN DNS address.')
                    : tr('Совпадений с WAN DNS в пробе прокси не обнаружено.', 'No WAN DNS address observed in the proxy probe.')}
            </div>
            <div class="tbl-wrap">
              <table class="ty-table" style={{ fontSize: '12px' }}>
                <thead>
                  <tr>
                    <th>{tr('IP резолвера', 'Resolver IP')}</th>
                    <th>{tr('Страна', 'Country')}</th>
                    <th>{tr('Провайдер / ASN', 'Provider / ASN')}</th>
                    <th style={{ textAlign: 'center' }}>{tr('Вердикт', 'Verdict')}</th>
                    <th>{tr('Канал', 'Path')}</th>
                  </tr>
                </thead>
                <tbody>
                  {dnsRows.length === 0 ? (
                    <tr><td colSpan={5} style={{ textAlign: 'center', padding: '14px' }} class="ty-muted">{tr('Резолверы не зафиксированы', 'No DNS resolvers recorded')}</td></tr>
                  ) : (
                    dnsRows.map((s, idx) => (
                      <tr key={`${asString(s.ip)}-${idx}`}>
                        <td><code>{asString(s.ip, '—')}</code></td>
                        <td>{asString(s.country, '—')}</td>
                        <td>{asString(s.isp || s.organization || s.type, '—')}</td>
                        <td style={{ textAlign: 'center' }}>
                          <span class={`badge ${asBool(s.is_isp, false) ? 'badge-warn' : asString(s.verdict) === 'unknown' ? 'badge-off' : 'badge-ok'}`}>
                            {asBool(s.is_isp, false) ? 'ISP / WAN' : asString(s.verdict) === 'unknown' ? 'UNCONFIRMED' : asBool(s.is_public, false) ? 'PUBLIC DNS' : 'SAFE'}
                          </span>
                        </td>
                        <td class="ty-muted" style={{ fontSize: '11.5px' }}>{asString(s._path)}</td>
                      </tr>
                    ))
                  )}
                </tbody>
              </table>
            </div>

            {asString(result.mode) === 'plus' && (
              <div class="ty-stack" style={{ gap: '8px', borderTop: '1px solid var(--border)', paddingTop: '8px' }}>
                <b style={{ fontSize: '12.5px' }}>{tr('Plus: транспорт DNS роутера', 'Plus: router DNS and configured transport')}</b>
                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '8px' }}>
                  <div class={`tachyon-health-card ${asString(wanCap.status) === 'plaintext_observed' ? 'is-warn' : ''}`} style={{ flexDirection: 'column', alignItems: 'flex-start', fontSize: '12px' }}>
                    <strong>{tr('Открытый DNS на WAN', 'Unencrypted DNS on WAN')}</strong>
                    <span class="ty-muted">{asString(wanCap.interface, '—')} · {asNumber(wanCap.queries, 0)} queries ({asString(wanCap.status, 'n/a')})</span>
                  </div>
                  <div class={`tachyon-health-card ${asString(dohProbe.status) === 'verified' ? 'is-ok' : ''}`} style={{ flexDirection: 'column', alignItems: 'flex-start', fontSize: '12px' }}>
                    <strong>{tr('Независимая проба DoH/TLS', 'Independent DoH/TLS probe')}</strong>
                    <span class="ty-muted">{asString(dohProbe.server, '—')} ({asString(dohProbe.status, 'n/a')})</span>
                  </div>
                </div>
                {configuredDns.length > 0 && (
                  <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))', gap: '8px' }}>
                    {configuredDns.map((s) => (
                      <div key={asString(s.tag)} class="card" style={{ padding: '8px 10px', fontSize: '11.5px' }}>
                        <strong>{asString(s.tag)}</strong>
                        <div>{asString(s.server, '—')} · {asString(s.protocol).toUpperCase()}</div>
                        <div class="ty-muted">{asBool(s.encrypted, false) ? tr('Шифрованный транспорт', 'Encrypted protocol') : tr('Шифрование не подтверждено', 'Encryption not confirmed')}</div>
                        {asString(s.detour) && <div class="ty-muted">detour: {asString(s.detour)}</div>}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}
          </section>
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn btn-primary btn-sm" disabled={running} onClick={() => void startTest(plus)}>
          <IconRefresh size={13} />
          {tr('Повторить проверку', 'Re-run Leak Test')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>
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
    title: tr('Проверка утечек IP и DNS', 'Tachyon IP & DNS Leak Detection'),
    size: 'xl',
    content: <LeakCheckModalContent modalId={modalId} />,
  });
}
