import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconCheck } from '../../components/Icons';
import { tr } from '../../i18n';
import { appStore, useAppSelector } from '../../store/appStore';
import { showToast } from '../../store/toastStore';
import { asString } from '../dashboard/helpers';
import { makeId } from '../routes/types';

export interface InboundProtocolOption {
  id: string;
  title: string;
  badge: string;
  defaultPort: number;
  security: string;
  descRu: string;
  descEn: string;
}

export const INBOUND_PROTOCOLS: readonly InboundProtocolOption[] = [
  {
    id: 'vless',
    title: 'VLESS + Reality',
    badge: 'RECOMMENDED',
    defaultPort: 443,
    security: 'reality',
    descRu: 'Маскировка TLS 1.3 под популярный сайт без покупки домена.',
    descEn: 'TLS 1.3 masquerading as a popular site without a domain.',
  },
  {
    id: 'awg',
    title: 'AmneziaWG',
    badge: 'UDP',
    defaultPort: 51820,
    security: 'none',
    descRu: 'Совместим с приложением AmneziaWG и WireGuard с параметрами обфускации.',
    descEn: 'Compatible with AmneziaWG and WireGuard clients with obfuscation.',
  },
  {
    id: 'hysteria2',
    title: 'Hysteria2',
    badge: 'QUIC',
    defaultPort: 8443,
    security: 'tls',
    descRu: 'Высокая скорость на каналах с потерями пакетов (UDP/QUIC).',
    descEn: 'High throughput over lossy links (UDP/QUIC).',
  },
  {
    id: 'tuic',
    title: 'TUIC v5',
    badge: 'QUIC',
    defaultPort: 8444,
    security: 'tls',
    descRu: 'Мультиплексированный прокси-протокол поверх QUIC.',
    descEn: 'Multiplexed proxy protocol over QUIC.',
  },
  {
    id: 'shadowsocks',
    title: 'Shadowsocks',
    badge: 'AEAD',
    defaultPort: 8388,
    security: 'none',
    descRu: 'Лёгкий и быстрый прокси с шифрованием 2022-blake3 / AES-GCM.',
    descEn: 'Lightweight AEAD proxy server.',
  },
  {
    id: 'trojan',
    title: 'Trojan TLS',
    badge: 'TLS',
    defaultPort: 443,
    security: 'tls',
    descRu: 'Классический TLS-прокси с авторизацией по паролю.',
    descEn: 'Classic TLS proxy with password auth.',
  },
  {
    id: 'mixed',
    title: 'Mixed (HTTP + SOCKS5)',
    badge: 'LAN',
    defaultPort: 10808,
    security: 'none',
    descRu: 'Локальный HTTP/SOCKS5-прокси для устройств в домашней сети.',
    descEn: 'Local HTTP/SOCKS5 listener for LAN clients.',
  },
];

export interface InboundWizardStepsProps {
  onBackToOutbound: () => void;
  onClose: () => void;
  onApplied: () => void;
}

export function InboundWizardSteps({
  onBackToOutbound,
  onClose,
  onApplied,
}: InboundWizardStepsProps) {
  const store = useAppSelector((s) => s.store);
  const existingSections = Array.isArray(store?.sections)
    ? (store.sections as JsonRecord[]).filter((x) => Boolean(x) && typeof x === 'object')
    : [];

  const [subStep, setSubStep] = useState<2 | 3>(2);
  const [protocol, setProtocol] = useState<string>('vless');
  const [label, setLabel] = useState('Home VLESS Reality');
  const [listenPort, setListenPort] = useState('443');
  const [publicHost, setPublicHost] = useState('');
  const [sni, setSni] = useState('www.microsoft.com');
  const [routingMode, setRoutingMode] = useState<'rules' | 'direct' | 'section'>('rules');
  const [targetSection, setTargetSection] = useState('');
  const [country, setCountry] = useState('');
  const [openFirewall, setOpenFirewall] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const selectedProto = INBOUND_PROTOCOLS.find((p) => p.id === protocol) ?? INBOUND_PROTOCOLS[0];

  const handlePickProtocol = (opt: InboundProtocolOption) => {
    setProtocol(opt.id);
    setLabel(`Home ${opt.title}`);
    setListenPort(String(opt.defaultPort));
  };

  const handleCreateServer = async () => {
    const portNum = Number(listenPort);
    if (!Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
      setError(tr('Укажите порт от 1 до 65535.', 'Enter a port between 1 and 65535.'));
      return;
    }
    setSaving(true);
    setError('');
    try {
      let autoDefaults: JsonRecord = {};
      try {
        const autoRes = await endpoints.servers.autoConfigure({ protocol: selectedProto.id });
        if (autoRes && typeof autoRes === 'object') autoDefaults = autoRes;
      } catch {
        // Fallback to manual fields if auto-configure is unavailable
      }
      const payload: JsonRecord = {
        ...autoDefaults,
        id: makeId('srv'),
        enabled: true,
        label: label.trim() || `Home ${selectedProto.title}`,
        protocol: selectedProto.id,
        listen: asString(autoDefaults.listen, '0.0.0.0'),
        listen_port: portNum,
        public_host: publicHost.trim() || asString(autoDefaults.public_host),
        public_port: portNum,
        security: selectedProto.security || asString(autoDefaults.security, 'none'),
        country: country.trim().toUpperCase(),
        open_firewall_port: openFirewall,
        routing_mode: routingMode,
        target_section_id: routingMode === 'section' ? targetSection : '',
      };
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
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-wizard__body" data-inbound-wizard>
      <div class="tachyon-wizard__steps" role="tablist">
        <button type="button" class="tachyon-wizard__step-pill is-done" onClick={onBackToOutbound}>
          <span class="ty-wizard__step-num"><IconCheck size={11} /></span>
          <span class="ty-wizard__step-label">{tr('Шаг 1 · Направление', 'Step 1 · Direction')}</span>
        </button>
        <button
          type="button"
          class={`tachyon-wizard__step-pill${subStep === 2 ? ' is-active' : ' is-done'}`}
          data-inbound-step="2"
          onClick={() => setSubStep(2)}
        >
          <span class="ty-wizard__step-num">{subStep > 2 ? <IconCheck size={11} /> : 2}</span>
          <span class="ty-wizard__step-label">{tr('Шаг 2 · Протокол сервера', 'Step 2 · Protocol')}</span>
        </button>
        <button
          type="button"
          class={`tachyon-wizard__step-pill${subStep === 3 ? ' is-active' : ''}`}
          data-inbound-step="3"
          onClick={() => setSubStep(3)}
        >
          <span class="ty-wizard__step-num">3</span>
          <span class="ty-wizard__step-label">{tr('Шаг 3 · Параметры и запуск', 'Step 3 · Setup & Create')}</span>
        </button>
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {subStep === 2 ? (
        <div class="ty-wizard__panel">
          <div class="ty-wizard__section-title">
            {tr('Выберите протокол входящего сервера', 'Choose inbound server protocol')}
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
            <label class="ty-wizard__field">
              <span class="ty-wizard__label">{tr('Порт', 'Port')}</span>
              <input
                type="number"
                min={1}
                max={65535}
                class="ty-input tabnum"
                data-inbound-port
                value={listenPort}
                onInput={(e) => setListenPort((e.currentTarget as HTMLInputElement).value)}
              />
            </label>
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
                value={routingMode}
                onChange={(e) =>
                  setRoutingMode((e.currentTarget as HTMLSelectElement).value as 'rules' | 'direct' | 'section')
                }
              >
                <option value="rules">{tr('По правилам роутера (rules)', 'Router rules (rules)')}</option>
                <option value="direct">{tr('Напрямую через WAN (direct)', 'Direct WAN (direct)')}</option>
                <option value="section">{tr('В выбранную секцию (section)', 'Target section (section)')}</option>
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
                  value={sni}
                  onInput={(e) => setSni((e.currentTarget as HTMLInputElement).value)}
                />
              </label>
            )}
          </div>
          <div class="tachyon-wizard__toggle-box">
            <label class="tachyon-wizard__checkbox-label">
              <input
                type="checkbox"
                checked={openFirewall}
                onChange={(e) => setOpenFirewall((e.currentTarget as HTMLInputElement).checked)}
              />
              <div>
                <div class="tachyon-wizard__checkbox-title">
                  {tr('Открыть порт в межсетевом экране (firewall)', 'Open port in firewall')}
                </div>
                <div class="tachyon-wizard__checkbox-desc">
                  {tr(
                    'Автоматически разрешить входящие подключения на выбранном порту.',
                    'Automatically allow inbound traffic on the configured port.',
                  )}
                </div>
              </div>
            </label>
          </div>
        </div>
      )}

      <div class="tachyon-wizard__footer">
        <button type="button" class="btn" onClick={subStep === 2 ? onBackToOutbound : () => setSubStep(2)}>
          {tr('← Назад', '← Back')}
        </button>
        <div class="tachyon-wizard__footer-right">
          <button type="button" class="btn" disabled={saving} onClick={onClose}>
            {tr('Отмена', 'Cancel')}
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
            <button
              type="button"
              class="btn btn-primary"
              disabled={saving}
              data-inbound-create
              onClick={() => void handleCreateServer()}
            >
              {saving ? tr('Создание...', 'Creating...') : tr('Создать сервер', 'Create server')}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
