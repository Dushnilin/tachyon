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
          setError(extractErrorMessage(err, tr('Ошибка', 'Error')));
          setRunning(false);
        }
      };
      pollRef.current = setInterval(() => {
        void pollOnce();
      }, 900);
    } catch (err) {
      if (!mountedRef.current) return;
      setError(extractErrorMessage(err, tr('Ошибка', 'Error')));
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
  const dnsVerdict = asString(dnsLeak.verdict);
  const dnsLeaked = asBool(dnsLeak.leaked ?? dnsLeak.dns_leaked, false);
  const dnsBannerTone =
    dnsVerdict === 'plaintext_observed' || (proxyDns.length > 0 && dnsLeaked)
      ? 'is-warn'
      : proxyDns.length > 0 && dnsVerdict !== 'inconclusive'
        ? 'is-ok'
        : '';
  const wanCapStatus = asString(wanCap.status);
  const dohStatus = asString(dohProbe.status);
  const routerVerifyDisabled = asBool(dohProbe.router_verification_disabled, false);

  return (
    <div class="ty-stack ty-g12">
      <div class="tachyon-health-card ty-fw">
        <span class="ty-muted" style={{ fontSize: '12px', flex: '1 1 280px' }}>
          {tr('Проверка публичного IP и DNS через прямой WAN и прокси.', 'Check public IP and DNS via direct WAN and proxy.')}
        </span>
        <label
          class="ty-fuzzer-chip"
          title={tr(
            'Plus проверяет DNS роутера, ищет незашифрованные тестовые запросы на WAN и проверяет независимое DoH/TLS-соединение. Выберите режим и перезапустите тест.',
            'Plus tests router DNS, looks for unencrypted test queries on WAN and checks an independent DoH/TLS connection. Select the mode and re-run the test.',
          )}
        >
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

      {error && <div class="badge badge-danger ty-err-b">{error}</div>}

      {result && (
        <div class="ty-stack ty-g12">
          <section class="card ty-stack ty-g8">
            <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '13px' }}>
              <IconGlobe size={14} />
              {tr('Изоляция публичного IP', 'Public IP Address Isolation')}
            </b>
            <div class={`tachyon-health-card ${!proxyOnline ? '' : isDirectRouting || ipv6Leaked ? 'is-warn' : 'is-ok'}`} style={{ fontSize: '12px' }}>
              {!proxyOnline
                ? tr('Прокси-канал неактивен или не настроен.', 'Proxy outbound is inactive.')
                : isDirectRouting
                  ? tr('Прямой WAN: IP совпадает с провайдером.', 'Direct WAN: IP matches ISP.')
                  : ipv6Leaked
                    ? tr('Утечка IPv6: IPv6 совпадает с WAN.', 'IPv6 leak detected.')
                    : tr('Публичный IP скрыт за прокси.', 'Public IP hidden behind proxy.')}
            </div>
            <div class="tbl-wrap">
              <table class="ty-table ty-f12">
                <thead>
                  <tr>
                    <th>{tr('Канал', 'Connection Path')}</th>
                    <th>{tr('Публичный IP', 'Observed Public IP')}</th>
                    <th>{tr('Локация', 'Location')}</th>
                    <th>{tr('Провайдер / ASN', 'ISP / Org')}</th>
                    <th class="ty-tc">{tr('Статус', 'Status')}</th>
                  </tr>
                </thead>
                <tbody>
                  <tr>
                    <td><strong>{tr('Прямой WAN (ISP)', 'Direct WAN (ISP)')}</strong></td>
                    <td><code>{asString(ipLeak.direct_ip, '—')}</code></td>
                    <td>{[asString(ipLeak.direct_country), asString(ipLeak.direct_city)].filter(Boolean).join(', ') || '—'}</td>
                    <td>{asString(ipLeak.direct_isp, '—')}</td>
                    <td class="ty-tc"><span class="badge badge-off">WAN</span></td>
                  </tr>
                  <tr>
                    <td><strong>{tr('Прокси-выход', 'Proxy Outbound')}</strong></td>
                    <td><code>{asString(ipLeak.proxy_ip, '—')}</code></td>
                    <td>{[asString(ipLeak.proxy_country), asString(ipLeak.proxy_city)].filter(Boolean).join(', ') || '—'}</td>
                    <td>{asString(ipLeak.proxy_org, '—')}</td>
                    <td class="ty-tc">
                      <span class={`badge ${!proxyOnline ? 'badge-off' : isDirectRouting ? 'badge-proto' : 'badge-ok'}`}>
                        {!proxyOnline ? tr('Неактивен', 'Inactive') : isDirectRouting ? tr('Напрямую', 'Direct') : tr('Защищён', 'Secure')}
                      </span>
                    </td>
                  </tr>
                </tbody>
              </table>
            </div>
            {hasIpv6Telemetry && (
              <div class="tachyon-health-card ty-f115 ty-fw">
                <div class="ty-fx ty-g12 ty-fw">
                  {asString(result.ipv6_effective_state) && <span>IPv6: {asString(result.ipv6_effective_state)}</span>}
                  <span><strong>Direct IPv6:</strong> <code>{directIpv6 || '—'}</code></span>
                  <span><strong>Proxy IPv6:</strong> <code>{proxyIpv6 || (ipv6GuardOn ? tr('Защищён (Leak Guard)', 'Guarded (Leak Guard)') : '—')}</code></span>
                </div>
                <span class={`badge ${ipv6Leaked ? 'badge-danger' : ipv6GuardOn || (proxyIpv6 && proxyIpv6 !== directIpv6) ? 'badge-ok' : 'badge-off'}`}>
                  {ipv6Leaked ? tr('Утечка IPv6', 'IPv6 leaked') : ipv6GuardOn ? tr('Защита IPv6', 'IPv6 Leak Guard') : proxyIpv6 ? tr('IPv6 в туннеле', 'IPv6 tunneled') : tr('IPv6 н/д', 'IPv6 N/A')}
                </span>
              </div>
            )}
          </section>

          <section class="card ty-stack ty-g8">
            <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '13px' }}>
              <IconSearch size={14} />
              {tr('Анализ вышестоящих DNS-резолверов', 'DNS Upstream Resolver Analysis')}
            </b>
            <div class={`tachyon-health-card ${dnsBannerTone}`} style={{ fontSize: '12px' }}>
              {dnsVerdict === 'plaintext_observed'
                ? tr('Замечены открытые DNS-запросы на WAN.', 'Plaintext DNS observed on WAN.')
                : proxyDns.length === 0
                  ? tr('DNS через прокси не зафиксированы.', 'No proxy DNS captured.')
                  : dnsLeaked
                    ? tr('Резолвер совпадает с WAN DNS.', 'Resolver matches WAN DNS.')
                    : dnsVerdict === 'inconclusive'
                      ? tr('Владелец резолвера не подтверждён. Надёжный вердикт об утечке невозможен.', 'Resolver ownership is not confirmed. No reliable leak verdict can be made.')
                      : tr('Совпадений с WAN DNS не найдено. Владение резолвером не подтверждает шифрование DNS.', 'No configured WAN DNS address was observed in the proxy probe. Resolver ownership does not verify DNS encryption.')}
            </div>
            <div class="tbl-wrap">
              <table class="ty-table ty-f12">
                <thead>
                  <tr>
                    <th>{tr('IP резолвера', 'Resolver IP')}</th>
                    <th>{tr('Страна', 'Country')}</th>
                    <th>{tr('Провайдер / ASN', 'Provider / ASN')}</th>
                    <th class="ty-tc">{tr('Вердикт', 'Verdict')}</th>
                    <th>{tr('Канал', 'Path')}</th>
                  </tr>
                </thead>
                <tbody>
                  {dnsRows.length === 0 ? (
                    <tr><td colSpan={5} style={{ textAlign: 'center', padding: '14px' }} class="ty-muted">{tr('Резолверы не зафиксированы', 'No DNS resolvers recorded')}</td></tr>
                  ) : (
                    dnsRows.map((s, idx) => {
                      const sVerdict = asString(s.verdict);
                      const isUnconfirmed = sVerdict === 'unknown' || sVerdict === 'shared';
                      return (
                        <tr key={`${asString(s.ip)}-${idx}`}>
                          <td><code>{asString(s.ip, '—')}</code></td>
                          <td>{asString(s.country, '—')}</td>
                          <td>{asString(s.isp || s.organization || s.type, '—')}</td>
                          <td class="ty-tc">
                            <span class={`badge ${asBool(s.is_isp, false) ? 'badge-warn' : isUnconfirmed ? 'badge-off' : 'badge-ok'}`}>
                              {asBool(s.is_isp, false)
                                ? (sVerdict ? 'WAN DNS' : tr('Провайдер / WAN', 'ISP / WAN'))
                                : isUnconfirmed
                                  ? tr('Не подтверждён', 'UNCONFIRMED')
                                  : asBool(s.is_public, false)
                                    ? tr('Публичный DNS', 'PUBLIC DNS')
                                    : tr('Безопасно', 'SAFE')}
                            </span>
                          </td>
                          <td class="ty-muted ty-f115">{asString(s._path)}</td>
                        </tr>
                      );
                    })
                  )}
                </tbody>
              </table>
            </div>

            {asString(result.mode) === 'plus' && (
              <div class="ty-stack" style={{ gap: '8px', borderTop: '1px solid var(--border)', paddingTop: '8px' }}>
                <b class="ty-f125">{tr('Plus: транспорт DNS роутера', 'Plus: router DNS and configured transport')}</b>
                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '8px' }}>
                  <div class={`tachyon-health-card ${wanCapStatus === 'plaintext_observed' ? 'is-warn' : ''}`} style={{ flexDirection: 'column', alignItems: 'flex-start', gap: '4px', fontSize: '12px' }}>
                    <strong>{tr('Открытый DNS на WAN', 'Unencrypted DNS on WAN')}</strong>
                    <span class="ty-muted">
                      {wanCapStatus === 'plaintext_observed'
                        ? tr('Тестовые DNS-запросы были замечены в открытом виде на выбранном интерфейсе WAN.', 'Test DNS queries were observed unencrypted on the selected WAN interface.')
                        : wanCapStatus === 'not_observed'
                          ? tr('Тестовые DNS-имена на порту 53 WAN не зафиксированы. Само по себе это не доказывает шифрование или отсутствие других утечек.', 'No test DNS names were observed on WAN port 53. This alone does not prove encryption or absence of other leaks.')
                          : tr('Захват пакетов недоступен или неполон; открытый DNS не удалось проверить.', 'Packet capture is unavailable or incomplete; unencrypted DNS could not be checked.')}
                    </span>
                    <span class="ty-muted">{tr('Интерфейс', 'Interface')}: {asString(wanCap.interface, '—')} · {asNumber(wanCap.queries, 0)} {tr('запр.', 'queries')}</span>
                  </div>
                  <div class={`tachyon-health-card ${dohStatus === 'verified' && !routerVerifyDisabled ? 'is-ok' : ''}`} style={{ flexDirection: 'column', alignItems: 'flex-start', gap: '4px', fontSize: '12px' }}>
                    <strong>{tr('Независимая проба DoH/TLS', 'Independent DoH/TLS probe')}</strong>
                    <span class="ty-muted">
                      {dohStatus === 'verified'
                        ? tr('Получен реальный DNS-ответ по HTTPS с проверкой сертификата.', 'A real DNS answer was received over HTTPS with certificate validation.')
                        : dohStatus === 'unsupported'
                          ? tr('TLS-проба поддерживает активный DoH-сервер; другие протоколы DNS не проверяются.', 'TLS probe supports the active DoH server; other DNS protocols are not verified.')
                          : tr('TLS-сертификат или ответ DNS не удалось подтвердить.', 'The TLS certificate or DNS answer could not be verified.')}
                    </span>
                    <span class="ty-muted">{asString(dohProbe.server, '—')} ({dohStatus || 'n/a'})</span>
                    {routerVerifyDisabled && (
                      <div class="tachyon-health-card is-warn" style={{ width: '100%', padding: '6px 8px', fontSize: '11.5px', boxSizing: 'border-box' }}>
                        {tr('Проверка TLS отключена в конфигурации DNS роутера. Независимая проба не меняет эту настройку.', 'TLS verification is disabled in the router DNS configuration. The independent probe does not change this setting.')}
                      </div>
                    )}
                  </div>
                </div>
                <p class="ty-muted ty-f12" style={{ margin: 0 }}>
                  {asString(dnsLeak.router_dns_status) === 'observed'
                    ? tr('DNS-запросы роутера были зафиксированы тестовым сервисом.', 'Router DNS queries were observed by the test service.')
                    : tr('Наблюдения за DNS роутера недоступны. Это не означает, что соединение безопасно.', 'Router DNS observations are unavailable. This does not mean the connection is safe.')}
                </p>
                <p class="ty-muted ty-f115" style={{ margin: 0 }}>
                  {tr(
                    'Пути HTTP-проб не доказывают маршрутизацию DNS-пакетов. Транспорт ниже взят из сгенерированной конфигурации. Шифрование ядра в сети не проверяется независимой DoH-пробой.',
                    'HTTP probe paths do not prove DNS packet routing. Transport below is taken from the generated configuration. Engine encryption on the wire is not verified by the independent DoH probe.',
                  )}
                </p>
                {configuredDns.length > 0 && (
                  <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))', gap: '8px' }}>
                    {configuredDns.map((s) => (
                      <div key={asString(s.tag)} class="card" style={{ padding: '8px 10px', fontSize: '11.5px' }}>
                        <strong>{asString(s.tag)}</strong>
                        <div>{asString(s.server, '—')} · {asString(s.protocol).toUpperCase()}</div>
                        <div class="ty-muted">{asBool(s.encrypted, false) ? tr('Шифрованный транспорт', 'Encrypted protocol') : tr('Шифрование не подтверждено', 'Encryption not confirmed')}</div>
                        <div class="ty-muted">
                          {asString(s.detour)
                            ? `${tr('Заданный detour', 'Configured detour')}: ${asString(s.detour)}`
                            : tr('Явный detour для DNS не задан; действует стандартная маршрутизация', 'No explicit DNS detour; default routing applies')}
                        </div>
                      </div>
                    ))}
                  </div>
                )}
                <p class="ty-muted ty-f115" style={{ margin: 0 }}>
                  {tr(
                    'Незашифрованный bootstrap DNS сам по себе не доказывает утечку DNS. Secure DNS в браузере может использовать другой резолвер.',
                    'Unencrypted bootstrap DNS alone is not proof of a DNS leak. Browser Secure DNS may use a different resolver.',
                  )}
                </p>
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
