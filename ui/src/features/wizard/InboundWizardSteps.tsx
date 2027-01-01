import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { SwitchRow } from '../../components/FormRow';
import { IconCheck, IconCopy, IconZap } from '../../components/Icons';
import { qrSvgDataUri } from '../../helpers/qr';
import { tr } from '../../i18n';
import { appStore, useAppSelector } from '../../store/appStore';
import { showToast } from '../../store/toastStore';
import { copyToClipboard } from '../clients/types';
import { asString } from '../dashboard/helpers';
import { makeId } from '../routes/types';

export interface InboundProtocolOption {
  id: string;
  apiProtocol?: string;
  awgVersion?: string;
  title: string;
  badge: string;
  defaultPort: number | string;
  security: string;
  descRu: string;
  descEn: string;
}

export const INBOUND_PROTOCOLS: readonly InboundProtocolOption[] = [
  {
    id: 'vless',
    title: 'VLESS + Reality',
    badge: 'РЕКОМЕНДУЕТСЯ',
    defaultPort: 443,
    security: 'reality',
    descRu: 'Маскировка TLS 1.3 под популярный сайт без покупки домена.',
    descEn: 'TLS 1.3 masquerading as a popular site without a domain.',
  },
  {
    id: 'awg',
    apiProtocol: 'awg',
    awgVersion: '3.1',
    title: 'AmneziaWG 3.1',
    badge: 'AWG 3.1 VPN',
    defaultPort: 51820,
    security: 'none',
    descRu: 'Версия 3.1 с защитой заголовков, паддингом и адаптивными таймерами.',
    descEn: 'AmneziaWG 3.1 with header protection, content padding and adaptive timers.',
  },
  {
    id: 'awg2',
    apiProtocol: 'awg',
    awgVersion: '2.0',
    title: 'AmneziaWG 2.0',
    badge: 'AWG 2.0 VPN',
    defaultPort: 51820,
    security: 'none',
    descRu: 'Совместимый режим AWG 2.0 для клиентов предыдущих версий.',
    descEn: 'Compatible AWG 2.0 mode for legacy clients.',
  },
  {
    id: 'hysteria2',
    title: 'Hysteria 2 (QUIC)',
    badge: 'TURBO UDP',
    defaultPort: 8443,
    security: 'tls',
    descRu: 'Высокая скорость на каналах с потерями пакетов (UDP/QUIC).',
    descEn: 'High throughput over lossy links (UDP/QUIC).',
  },
  {
    id: 'tuic',
    title: 'TUIC v5 (QUIC BBR)',
    badge: 'QUIC 0-RTT',
    defaultPort: 8443,
    security: 'tls',
    descRu: 'Низкая задержка и мультиплексирование потоков поверх QUIC с BBR.',
    descEn: 'Low-latency 0-RTT stream multiplexing over QUIC with BBR.',
  },
  {
    id: 'tewfai',
    title: 'TewFai (PQC + Shaper)',
    badge: 'PQC CORE',
    defaultPort: 8443,
    security: 'tls',
    descRu: 'Постквантовое шифрование, адаптивный шейпинг и хэндовер.',
    descEn: 'Post-quantum cryptography, adaptive traffic shaper and handover.',
  },
  {
    id: 'wdtt',
    title: 'CSQTT / WDTT v3',
    badge: 'UDP / AUDIO',
    defaultPort: 46000,
    security: 'none',
    descRu: 'Туннель поверх UDP/DTLS с профилями audio, rtp, dtls и raw.',
    descEn: 'UDP/DTLS tunnel with audio, rtp, dtls and raw framing profiles.',
  },
  {
    id: 'anytls',
    title: 'AnyTLS',
    badge: 'TLS PADDING',
    defaultPort: 443,
    security: 'tls',
    descRu: 'Гибкое выравнивание размеров пакетов поверх TLS.',
    descEn: 'Flexible packet padding scheme over TLS.',
  },
  {
    id: 'shadowtls',
    title: 'ShadowTLS v3',
    badge: 'TLS CAMOUFLAGE',
    defaultPort: 443,
    security: 'none',
    descRu: 'Маскировка под внешний TLS 1.3 handshake с выбранным SNI.',
    descEn: 'TLS 1.3 handshake camouflage paired with stream cipher.',
  },
  {
    id: 'mieru',
    title: 'Mieru Multi-Port',
    badge: 'MULTI-PORT',
    defaultPort: '2012-2022',
    security: 'none',
    descRu: 'Мультипортовый протокол (TCP/UDP) с обфускацией и мультиплексированием.',
    descEn: 'Multi-port TCP/UDP proxy with AEAD obfuscation and mux.',
  },
  {
    id: 'trusttunnel',
    title: 'TrustTunnel',
    badge: 'HTTP/2 + H3',
    defaultPort: 443,
    security: 'tls',
    descRu: 'Туннель поверх стандартного HTTPS / HTTP/3.',
    descEn: 'Tunnel over standard HTTPS / HTTP/3.',
  },
  {
    id: 'naive',
    title: 'NaiveProxy',
    badge: 'HTTPS / H3',
    defaultPort: 443,
    security: 'tls',
    descRu: 'Стандартный HTTPS/HTTP2/HTTP3 прокси с браузерным фреймингом.',
    descEn: 'Standard HTTPS/HTTP2/HTTP3 proxy with browser-like framing.',
  },
  {
    id: 'masque',
    title: 'MASQUE (Connect-IP)',
    badge: 'HTTP/3 VPN',
    defaultPort: 8443,
    security: 'tls',
    descRu: 'IP/UDP-туннель стандарта RFC 9298/9484 поверх HTTP/3 QUIC.',
    descEn: 'RFC 9298/9484 IP/UDP tunnel over HTTP/3 QUIC.',
  },
  {
    id: 'openconnect',
    title: 'OpenConnect VPN',
    badge: 'SSL VPN',
    defaultPort: 443,
    security: 'tls',
    descRu: 'Поддержка AnyConnect, GlobalProtect, Juniper NC, F5 и Fortinet.',
    descEn: 'AnyConnect, GlobalProtect, Juniper NC, F5 and Fortinet server.',
  },
  {
    id: 'fptn',
    title: 'FPTN',
    badge: 'PINNED TLS',
    defaultPort: 443,
    security: 'tls',
    descRu: 'TLS-туннель с пиннингом сертификата и доступом по токену.',
    descEn: 'TLS tunnel with certificate pinning and token access.',
  },
  {
    id: 'trojan',
    title: 'Trojan TLS',
    badge: 'CLASSIC TLS',
    defaultPort: 443,
    security: 'tls',
    descRu: 'Классический TLS-прокси с авторизацией по паролю.',
    descEn: 'Classic TLS proxy with password auth.',
  },
  {
    id: 'vmess',
    title: 'VMess (TLS / WS)',
    badge: 'WS / GRPC',
    defaultPort: 443,
    security: 'tls',
    descRu: 'Универсальный протокол с поддержкой WebSocket, gRPC и XHTTP.',
    descEn: 'Versatile proxy supporting WebSocket, gRPC and XHTTP.',
  },
  {
    id: 'shadowsocks',
    title: 'Shadowsocks 2022 / AEAD',
    badge: 'LIGHTWEIGHT',
    defaultPort: 8388,
    security: 'none',
    descRu: 'Лёгкий и быстрый прокси с шифрованием 2022-blake3 / AES-GCM.',
    descEn: 'Lightweight AEAD proxy server.',
  },
  {
    id: 'mtproto',
    title: 'MTProto (Telegram)',
    badge: 'TELEGRAM',
    defaultPort: 443,
    security: 'none',
    descRu: 'Специализированный прокси-сервер для Telegram с FakeTLS.',
    descEn: 'Dedicated Telegram proxy server with FakeTLS support.',
  },
  {
    id: 'mixed',
    title: 'Mixed (HTTP + SOCKS5)',
    badge: 'LAN / WAN',
    defaultPort: 2080,
    security: 'none',
    descRu: 'Локальный HTTP/SOCKS5-прокси на одном порту.',
    descEn: 'Combined SOCKS5 and HTTP/HTTPS proxy on a single port.',
  },
  {
    id: 'socks',
    title: 'SOCKS5 Proxy',
    badge: 'SOCKS5',
    defaultPort: 1080,
    security: 'none',
    descRu: 'Универсальный SOCKS5-прокси с авторизацией.',
    descEn: 'Universal SOCKS5 proxy with username and password auth.',
  },
  {
    id: 'http',
    title: 'HTTP / HTTPS Proxy',
    badge: 'HTTP',
    defaultPort: 8080,
    security: 'none',
    descRu: 'Классический HTTP CONNECT-прокси для браузеров и приложений.',
    descEn: 'Classic HTTP/HTTPS forward proxy for browsers and apps.',
  },
  {
    id: 'tailscale',
    title: 'Tailscale (Mesh VPN)',
    badge: 'TAILNET',
    defaultPort: 0,
    security: 'none',
    descRu: 'Узел Tailscale в вашем tailnet с поддержкой Exit Node и LAN-маршрутов.',
    descEn: 'Tailscale node with Exit Node and LAN subnet routing.',
  },
  {
    id: 'json_inbound',
    title: 'JSON Inbound',
    badge: 'CUSTOM JSON',
    defaultPort: 8444,
    security: 'none',
    descRu: 'Произвольный входящий инбаунд ядра в формате JSON.',
    descEn: 'Custom raw JSON inbound configuration for the core engine.',
  },
];

export interface InboundWizardStepsProps {
  subStep?: 2 | 3;
  onSubStepChange?: (step: 2 | 3) => void;
  hideStepPills?: boolean;
  onBackToOutbound: () => void;
  onClose: () => void;
  onApplied: () => void;
}

export function InboundWizardSteps({
  subStep: controlledStep,
  onSubStepChange,
  hideStepPills,
  onBackToOutbound,
  onClose,
  onApplied,
}: InboundWizardStepsProps) {
  const store = useAppSelector((s) => s.store);
  const existingSections = Array.isArray(store?.sections)
    ? (store.sections as JsonRecord[]).filter((x) => Boolean(x) && typeof x === 'object')
    : [];

  const [localStep, setLocalStep] = useState<2 | 3>(2);
  const subStep = controlledStep ?? localStep;
  const setSubStep = (next: 2 | 3) => {
    setLocalStep(next);
    onSubStepChange?.(next);
  };
  const [protocol, setProtocol] = useState<string>('vless');
  const [label, setLabel] = useState('Home VLESS Reality');
  const [listenPort, setListenPort] = useState('443');
  const [publicHost, setPublicHost] = useState('');
  const [sni, setSni] = useState('www.microsoft.com');
  const [transport, setTransport] = useState('tcp');
  const [awgVersion, setAwgVersion] = useState('3.1');
  const [tewfaiTransport, setTewfaiTransport] = useState('auto');
  const [wdttMode, setWdttMode] = useState('csqtt');
  const [mtprotoFaketls, setMtprotoFaketls] = useState('');
  const [tailscaleHostname, setTailscaleHostname] = useState('');
  const [inboundJson, setInboundJson] = useState('');
  const [routingMode, setRoutingMode] = useState<'rules' | 'direct' | 'section'>('rules');
  const [targetSection, setTargetSection] = useState(() => {
    const first = existingSections[0];
    return first ? asString(first.id) || asString(first['.name']) : '';
  });
  const [country, setCountry] = useState('RU');
  const [openFirewall, setOpenFirewall] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [createdShare, setCreatedShare] = useState<{
    id: string;
    label: string;
    uri: string;
    wgConf: string;
  } | null>(null);

  const selectedProto = INBOUND_PROTOCOLS.find((p) => p.id === protocol) ?? INBOUND_PROTOCOLS[0];
  const resolvedApiProto = selectedProto.apiProtocol ?? selectedProto.id;

  const handlePickProtocol = (opt: InboundProtocolOption) => {
    setProtocol(opt.id);
    setLabel(`Home ${opt.title}`);
    setListenPort(
      typeof opt.defaultPort === 'string'
        ? opt.defaultPort
        : opt.defaultPort > 0
          ? String(opt.defaultPort)
          : '',
    );
    if (opt.awgVersion) setAwgVersion(opt.awgVersion);
  };

  const handleCreateServer = async (draftOnly = false) => {
    const trimmedPort = listenPort.trim();
    const rangeMatch = trimmedPort.match(/^(\d+)(?:-(\d+))?$/);
    const portNum = rangeMatch ? Number(rangeMatch[1]) : NaN;
    const portEnd = rangeMatch?.[2] ? Number(rangeMatch[2]) : portNum;
    const needsPort = resolvedApiProto !== 'tailscale' && resolvedApiProto !== 'json_inbound';
    const hasPort = trimmedPort.length > 0;
    const validPort =
      Number.isInteger(portNum) &&
      portNum >= 1 &&
      portNum <= 65535 &&
      Number.isInteger(portEnd) &&
      portEnd >= portNum &&
      portEnd <= 65535;
    if ((needsPort || (resolvedApiProto === 'json_inbound' && hasPort)) && !validPort) {
      setError(tr('Укажите порт от 1 до 65535.', 'Enter a port between 1 and 65535.'));
      return;
    }
    const effectivePort = validPort ? portNum : 0;
    setSaving(true);
    setError('');
    try {
      let autoDefaults: JsonRecord = {};
      try {
        const autoRes = await endpoints.servers.autoConfigure({ protocol: resolvedApiProto });
        if (autoRes && typeof autoRes === 'object') autoDefaults = autoRes;
      } catch {
        // Fallback to manual fields if auto-configure is unavailable
      }
      const srvId = makeId('srv');
      const finalLabel = label.trim() || `Home ${selectedProto.title}`;
      const payload: JsonRecord = {
        ...autoDefaults,
        id: srvId,
        enabled: !draftOnly,
        label: finalLabel,
        protocol: resolvedApiProto,
        listen: asString(autoDefaults.listen, '0.0.0.0'),
        listen_port: effectivePort,
        public_host: publicHost.trim() || asString(autoDefaults.public_host),
        public_port: effectivePort,
        ...(effectivePort > 0 && trimmedPort.includes('-') ? { listen_port_range: trimmedPort } : {}),
        security: selectedProto.security || asString(autoDefaults.security, 'none'),
        country: country.trim().toUpperCase(),
        open_firewall_port: openFirewall,
        routing_mode: routingMode,
        routing_section: routingMode === 'section' ? targetSection : '',
      };
      if (resolvedApiProto === 'vless' || resolvedApiProto === 'vmess' || resolvedApiProto === 'trojan') {
        payload.transport = transport;
      }
      if (resolvedApiProto === 'awg') {
        payload.awg_version = awgVersion || selectedProto.awgVersion || '3.1';
      } else if (resolvedApiProto === 'tewfai') {
        payload.tewfai_inbound_transport = tewfaiTransport;
      } else if (resolvedApiProto === 'wdtt') {
        payload.wdtt_mode = wdttMode;
      } else if (resolvedApiProto === 'mtproto') {
        payload.mtproto_faketls = mtprotoFaketls.trim();
      } else if (resolvedApiProto === 'tailscale') {
        payload.tailscale_hostname = tailscaleHostname.trim();
      } else if (resolvedApiProto === 'json_inbound') {
        payload.inbound_json = inboundJson.trim();
      }
      if (selectedProto.security === 'reality') {
        payload.reality_handshake_server = sni.trim() || 'www.microsoft.com';
        payload.reality_handshake_server_port = 443;
        try {
          const keys = await endpoints.servers.cryptoKeygen({ type: 'reality' });
          if (asString(keys.private_key)) payload.reality_private_key = asString(keys.private_key);
          if (asString(keys.public_key)) payload.reality_public_key = asString(keys.public_key);
          if (asString(keys.short_id)) payload.reality_short_id = asString(keys.short_id);
          if (asString(keys.uuid)) payload.server_uuid = asString(keys.uuid);
        } catch {
          // autoDefaults already carries generated credentials if present
        }
      } else if (selectedProto.security === 'tls') {
        payload.tls_server_name = sni.trim();
      }
      delete payload.ok;
      const resp = await endpoints.servers.save(payload);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось создать сервер', 'Failed to create server')));
        return;
      }
      const snap = await endpoints.store.get();
      appStore.setState({ store: snap });
      showToast(tr('Входящий сервер создан', 'Inbound server created'), 'success');
      onApplied();
      try {
        const shareRes = await endpoints.servers.share({ id: srvId });
        const uri = asString(shareRes.uri).trim();
        const wgConf = asString(shareRes.wg_conf).trim();
        if (uri || wgConf) {
          setCreatedShare({ id: srvId, label: finalLabel, uri, wgConf });
          return;
        }
      } catch {
        // If share generation is unavailable, simply close the wizard.
      }
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  if (createdShare) {
    const qrPayload = createdShare.wgConf || createdShare.uri;
    return (
      <div class="ty-wizard__body" data-inbound-created-share>
        <div class="ty-wizard__panel ty-stack" style={{ alignItems: 'center', textAlign: 'center' }}>
          <div class="ty-wizard__section-title">
            {tr('Сервер создан и готов к подключению', 'Server created and ready')}
          </div>
          <strong>{createdShare.label}</strong>
          {qrPayload && (
            <div class="ty-qr-frame">
              <img src={qrSvgDataUri(qrPayload)} alt="QR" width={200} height={200} />
            </div>
          )}
          {createdShare.uri && (
            <div class="ty-row" style={{ gap: '6px', width: '100%' }}>
              <input type="text" class="ty-input mono" readOnly value={createdShare.uri} />
              <button
                type="button"
                class="btn btn-sm"
                onClick={() =>
                  void copyToClipboard(createdShare.uri).then((ok) =>
                    showToast(ok ? tr('Ссылка скопирована', 'URI copied') : tr('Ошибка копирования', 'Copy failed'), ok ? 'success' : 'error'),
                  )
                }
              >
                <IconCopy size={13} />
                <span>{tr('Копировать', 'Copy')}</span>
              </button>
            </div>
          )}
          {createdShare.wgConf && (
            <textarea class="ty-textarea mono" rows={5} readOnly value={createdShare.wgConf} style={{ width: '100%' }} />
          )}
        </div>
        <div class="tachyon-wizard__footer">
          <div />
          <div class="tachyon-wizard__footer-right">
            <button type="button" class="btn btn-primary" onClick={onClose}>
              {tr('Готово', 'Done')}
            </button>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div class="ty-wizard__body" data-inbound-wizard>
      {!hideStepPills && (
        <div class="tachyon-wizard__steps" role="tablist">
          <button type="button" class="tachyon-wizard__step-pill is-done" onClick={onBackToOutbound}>
            <span class="ty-wizard__step-num"><IconCheck size={11} /></span>
            <span class="ty-wizard__step-label">{tr('Тип', 'Type')}</span>
          </button>
          <button
            type="button"
            class={`tachyon-wizard__step-pill${subStep === 2 ? ' is-active' : ' is-done'}`}
            data-inbound-step="2"
            onClick={() => setSubStep(2)}
          >
            <span class="ty-wizard__step-num">{subStep > 2 ? <IconCheck size={11} /> : 2}</span>
            <span class="ty-wizard__step-label">{tr('Протокол сервера', 'Server Protocol')}</span>
          </button>
          <button
            type="button"
            class={`tachyon-wizard__step-pill${subStep === 3 ? ' is-active' : ''}`}
            data-inbound-step="3"
            onClick={() => setSubStep(3)}
          >
            <span class="ty-wizard__step-num">3</span>
            <span class="ty-wizard__step-label">{tr('Параметры запуска', 'Launch Settings')}</span>
          </button>
        </div>
      )}

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {subStep === 2 ? (
        <div class="ty-wizard__panel">
          <div class="ty-wizard__section-title">
            {tr('Выберите протокол входящего сервера', 'Choose inbound server protocol')} ({INBOUND_PROTOCOLS.length})
          </div>
          <div class="tachyon-wizard__methods-grid">
            {INBOUND_PROTOCOLS.map((opt) => (
              <button
                key={opt.id}
                type="button"
                data-inbound-proto={opt.id}
                class={`tachyon-wizard__choice-card${protocol === opt.id ? ' is-selected' : ''}`}
                onClick={() => handlePickProtocol(opt)}
              >
                <div class="tachyon-wizard__choice-head">
                  <span class="ty-wizard__method-title">{opt.title}</span>
                  <span class="tachyon-wizard__choice-badge">{opt.badge}</span>
                </div>
                <span class="ty-wizard__method-desc">{tr(opt.descRu, opt.descEn)}</span>
              </button>
            ))}
          </div>
        </div>
      ) : (
        <div class="ty-wizard__panel" data-inbound-step3>
          <div class="ty-wizard__section-title">
            {tr('Параметры сервера', 'Server settings')}: {selectedProto.title}
          </div>
          <div class="ty-wizard__row-2">
            <label class="ty-wizard__field">
              <span class="ty-wizard__label">{tr('Название', 'Label')}</span>
              <input
                type="text"
                class="ty-input"
                data-inbound-label
                value={label}
                onInput={(e) => setLabel((e.currentTarget as HTMLInputElement).value)}
              />
            </label>
            {resolvedApiProto !== 'tailscale' && (
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">{tr('Порт', 'Port')}</span>
                <input
                  type="text"
                  class="ty-input tabnum"
                  data-inbound-port
                  placeholder="443"
                  value={listenPort}
                  onInput={(e) => setListenPort((e.currentTarget as HTMLInputElement).value)}
                />
              </label>
            )}
            <label class="ty-wizard__field">
              <span class="ty-wizard__label">{tr('Внешний хост / DDNS (опц.)', 'Public host / DDNS (opt.)')}</span>
              <input
                type="text"
                class="ty-input"
                placeholder="vpn.example.com"
                value={publicHost}
                onInput={(e) => setPublicHost((e.currentTarget as HTMLInputElement).value)}
              />
            </label>
            <label class="ty-wizard__field">
              <span class="ty-wizard__label">{tr('Код страны (опц.)', 'Country code (opt.)')}</span>
              <input
                type="text"
                maxLength={2}
                class="ty-input mono"
                placeholder="NL"
                value={country}
                onInput={(e) => setCountry((e.currentTarget as HTMLInputElement).value)}
              />
            </label>
            <label class="ty-wizard__field">
              <span class="ty-wizard__label">{tr('Маршрутизация клиентов', 'Client routing')}</span>
              <select
                class="ty-select"
                value={routingMode === 'section' && existingSections.length === 0 ? 'rules' : routingMode}
                onChange={(e) => {
                  const nextMode = (e.currentTarget as HTMLSelectElement).value as 'rules' | 'direct' | 'section';
                  setRoutingMode(nextMode);
                  if (nextMode === 'section' && !targetSection && existingSections[0]) {
                    setTargetSection(asString(existingSections[0].id) || asString(existingSections[0]['.name']));
                  }
                }}
              >
                <option value="rules">{tr('По правилам роутера (rules)', 'Router rules (rules)')}</option>
                <option value="direct">{tr('Напрямую через WAN (direct)', 'Direct WAN (direct)')}</option>
                {existingSections.length > 0 && (
                  <option value="section">{tr('В выбранную секцию (section)', 'Target section (section)')}</option>
                )}
              </select>
            </label>
            {routingMode === 'section' && (
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">{tr('Целевая секция', 'Target section')}</span>
                <select
                  class="ty-select"
                  value={targetSection}
                  onChange={(e) => setTargetSection((e.currentTarget as HTMLSelectElement).value)}
                >
                  <option value="">{tr('— Выберите секцию —', '— Select section —')}</option>
                  {existingSections.map((sec) => {
                    const sid = asString(sec.id) || asString(sec['.name']);
                    return (
                      <option key={sid} value={sid}>
                        {asString(sec.label) || asString(sec.name) || sid}
                      </option>
                    );
                  })}
                </select>
              </label>
            )}
            {(selectedProto.security === 'reality' || selectedProto.security === 'tls') && (
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">SNI / Handshake</span>
                <input
                  type="text"
                  class="ty-input"
                  data-inbound-sni
                  value={sni}
                  onInput={(e) => setSni((e.currentTarget as HTMLInputElement).value)}
                />
              </label>
            )}
            {(resolvedApiProto === 'vless' || resolvedApiProto === 'vmess' || resolvedApiProto === 'trojan') && (
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">{tr('Транспорт', 'Transport')}</span>
                <select
                  class="ty-select"
                  value={transport}
                  onChange={(e) => setTransport((e.currentTarget as HTMLSelectElement).value)}
                >
                  <option value="tcp">TCP</option>
                  <option value="ws">WebSocket</option>
                  <option value="grpc">gRPC</option>
                  <option value="httpupgrade">HTTPUpgrade</option>
                  <option value="xhttp">XHTTP</option>
                </select>
              </label>
            )}
            {resolvedApiProto === 'awg' && (
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">{tr('Версия AWG', 'AWG version')}</span>
                <select
                  class="ty-select"
                  value={awgVersion}
                  onChange={(e) => setAwgVersion((e.currentTarget as HTMLSelectElement).value)}
                >
                  <option value="3.1">3.1</option>
                  <option value="3.0">3.0</option>
                  <option value="2.0">2.0</option>
                </select>
              </label>
            )}
            {resolvedApiProto === 'tewfai' && (
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">{tr('Транспорт TewFai', 'TewFai Transport')}</span>
                <select
                  class="ty-select"
                  value={tewfaiTransport}
                  onChange={(e) => setTewfaiTransport((e.currentTarget as HTMLSelectElement).value)}
                >
                  <option value="auto">auto</option>
                  <option value="quic">QUIC</option>
                  <option value="h2">HTTP/2</option>
                  <option value="tcp">TCP</option>
                </select>
              </label>
            )}
            {resolvedApiProto === 'wdtt' && (
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">{tr('Режим WDTT', 'WDTT Mode')}</span>
                <select
                  class="ty-select"
                  value={wdttMode}
                  onChange={(e) => setWdttMode((e.currentTarget as HTMLSelectElement).value)}
                >
                  <option value="csqtt">csqtt</option>
                  <option value="dtls">dtls</option>
                  <option value="raw">raw</option>
                </select>
              </label>
            )}
            {resolvedApiProto === 'mtproto' && (
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">{tr('Домен маскировки FakeTLS', 'FakeTLS domain')}</span>
                <input
                  type="text"
                  class="ty-input mono"
                  placeholder="www.cloudflare.com"
                  value={mtprotoFaketls}
                  onInput={(e) => setMtprotoFaketls((e.currentTarget as HTMLInputElement).value)}
                />
              </label>
            )}
            {resolvedApiProto === 'tailscale' && (
              <label class="ty-wizard__field">
                <span class="ty-wizard__label">{tr('Имя узла', 'Hostname')}</span>
                <input
                  type="text"
                  class="ty-input mono"
                  placeholder="tachyon-router"
                  value={tailscaleHostname}
                  onInput={(e) => setTailscaleHostname((e.currentTarget as HTMLInputElement).value)}
                />
              </label>
            )}
          </div>
          {resolvedApiProto === 'json_inbound' && (
            <label class="ty-wizard__field">
              <span class="ty-wizard__label">{tr('JSON входящего сервера', 'Inbound JSON')}</span>
              <textarea
                class="ty-textarea mono"
                rows={6}
                placeholder='{"type": "mixed", "listen": "0.0.0.0", "listen_port": 8444}'
                value={inboundJson}
                onInput={(e) => setInboundJson((e.currentTarget as HTMLTextAreaElement).value)}
              />
            </label>
          )}
          <SwitchRow
            label={tr('Открыть порт в межсетевом экране (firewall)', 'Open port in firewall')}
            desc={tr(
              'Автоматически разрешить входящие подключения на выбранном порту.',
              'Automatically allow inbound traffic on the configured port.',
            )}
            checked={openFirewall}
            onChange={setOpenFirewall}
          />
        </div>
      )}

      <div class="tachyon-wizard__footer">
        <button type="button" class="btn" disabled={saving} onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <div class="tachyon-wizard__footer-right">
          <button type="button" class="btn" onClick={subStep === 2 ? onBackToOutbound : () => setSubStep(2)}>
            {tr('← Назад', '← Back')}
          </button>
          {subStep === 2 ? (
            <button
              type="button"
              class="btn btn-primary"
              data-inbound-next
              onClick={() => setSubStep(3)}
            >
              {tr('Далее →', 'Next →')}
            </button>
          ) : (
            <>
              <button
                type="button"
                class="btn"
                disabled={saving}
                data-inbound-draft
                onClick={() => void handleCreateServer(true)}
              >
                <IconCheck size={14} />
                <span>{tr('Создать сервер (в черновик)', 'Create Server (Draft)')}</span>
              </button>
              <button
                type="button"
                class="btn btn-primary"
                disabled={saving}
                data-inbound-create
                onClick={() => void handleCreateServer(false)}
              >
                <IconZap size={14} />
                <span>{saving ? tr('Создание...', 'Creating...') : tr('Создать и запустить', 'Create & Start')}</span>
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
