import { tr } from '../../../i18n';
import {
  asText,
  isTruthy,
  validateHttpUrl,
  validateRange,
  type SettingsFieldSpec,
} from './types';
/* @tachyon-full-only:start */
import { LIST_CATALOG } from '../../../components/CommunityListPicker';
import { tunnelSectionSelectOptions } from './types';

const SMART_DETECT_IP_ONLY_LISTS = new Set([
  'cloudflare',
  'cloudfront',
  'aws',
  'gcp',
  'akamai',
  'bunny',
  'cdn77',
  'cdn_all',
  'hetzner',
  'ovh',
  'digitalocean',
]);
/* @tachyon-full-only:end */

function escapeHtmlAttr(url: string): string {
  return url.replace(/[&"<>']/g, (ch) => {
    if (ch === '&') return '&amp;';
    if (ch === '"') return '&quot;';
    if (ch === "'") return '&#39;';
    if (ch === '<') return '&lt;';
    return '&gt;';
  });
}

export const SERVICES_SCHEMA: readonly SettingsFieldSpec[] = [
  {
    uciKey: 'tailscale_web_access',
    type: 'select',
    labelRu: 'Доступ к веб-интерфейсу через Tailscale (:1680)',
    labelEn: 'Tailscale Web UI Access (:1680)',
    dynamicDesc: () => tr('Доверять 100.64.0.0/10 и fd7a:115c:a1e0::/48 на :1680.', 'Trust Tailscale peers on port 1680.'),
    defaultValue: 'auto',
    options: [
      { value: 'auto', labelRu: 'Авто (пока активен Tailscale)', labelEn: 'Auto (when Tailscale is active)' },
      { value: '1', labelRu: 'Вкл (всегда доверять 100.64.0.0/10)', labelEn: 'On (always trust 100.64.0.0/10)' },
      { value: '0', labelRu: 'Выкл (требовать пароль или токен)', labelEn: 'Off (require password or token)' },
    ],
  },
  {
    uciKey: 'luci_launcher_url',
    type: 'text',
    labelRu: 'URL запуска из LuCI',
    labelEn: 'LuCI Launcher URL',
    dynamicDesc: () => tr('HTTP/HTTPS URL из LuCI (пусто — http://<host>:1680).', 'Custom URL from LuCI (empty = http://<host>:1680).'),
    placeholder: 'https://tachyon.example.com',
    validate: validateHttpUrl(true),
  },
  {
    uciKey: 'luci_launcher_auto_open',
    type: 'switch',
    labelRu: 'Автооткрытие панели из LuCI',
    labelEn: 'Auto-open panel from LuCI',
    dynamicDesc: () => tr('Открывать панель в новой вкладке из LuCI.', 'Open panel in new tab from LuCI.'),
    defaultValue: false,
  },
  {
    uciKey: '_browser_extension',
    type: 'custom',
    labelRu: 'Расширение браузера (Tampermonkey)',
    labelEn: 'Browser Extension (Tampermonkey)',
    dynamicDesc: () => tr('Установка userscript в 1 клик с автонастройкой адреса роутера и токена.', 'One-click userscript install with router URL and token preconfigured.'),
  },
  {
    uciKey: 'enable_yacd',
    type: 'switch',
    labelRu: 'Включить YACD',
    labelEn: 'Enable YACD',
    defaultValue: false,
    dynamicDesc: (ctx) => {
      const safe = escapeHtmlAttr(ctx.clashUiUrl);
      return `<a href="${safe}" target="_blank">${safe}</a>`;
    },
  },
  {
    uciKey: 'enable_yacd_wan_access',
    type: 'switch',
    labelRu: 'Включить WAN-доступ к YACD',
    labelEn: 'Enable YACD WAN Access',
    dynamicDesc: () => tr('Доступ к YACD с WAN (нужен секретный ключ).', 'Allow WAN access to YACD (set secret key).'),
    defaultValue: false,
    depends: (values) => isTruthy(values.enable_yacd),
  },
  {
    uciKey: 'yacd_secret_key',
    type: 'password',
    secret: true,
    labelRu: 'Секретный ключ YACD',
    labelEn: 'YACD Secret Key',
    dynamicDesc: () => tr('Ключ YACD/Clash API (обязателен для WAN).', 'YACD/Clash API key (required for WAN).'),
    depends: (values) => isTruthy(values.enable_yacd),
    validate: (value, values, ctx) => {
      if (ctx?.uiMode === 'simple') return true;
      if (
        isTruthy(values.enable_yacd) &&
        isTruthy(values.enable_yacd_wan_access) &&
        !String(value ?? '').trim()
      ) {
        return tr(
          'Укажите секретный ключ при включённом доступе к YACD из WAN',
          'Secret key is required when YACD WAN access is enabled',
        );
      }
      return true;
    },
  },
  {
    uciKey: 'disable_quic',
    type: 'select',
    labelRu: 'Отключить QUIC',
    labelEn: 'Disable QUIC',
    dynamicDesc: () => tr('Ограничить UDP/443 (кроме корпоративных шлюзов).', 'Reject UDP/443 (excludes corporate VPN gateways).'),
    defaultValue: 'off',
    options: [
      { value: 'off', labelRu: 'Нет', labelEn: 'No' },
      { value: 'tunneled', labelRu: 'Только для прокси', labelEn: 'Only for proxy' },
      { value: 'all', labelRu: 'Да (для всего трафика)', labelEn: 'Yes (all traffic)' },
    ],
  },
  {
    uciKey: 'block_doh',
    type: 'switch',
    labelRu: 'Блокировать DoH',
    labelEn: 'Block DoH',
    dynamicDesc: () => tr('Отклонять известные DoH-IP для использования DNS роутера.', 'Block well-known DoH IPs.'),
    defaultValue: false,
  },
  {
    uciKey: 'dns_intercept_all',
    storeKey: 'dns_intercept_all_mode',
    type: 'select',
    labelRu: 'Перехватывать весь DNS из LAN',
    labelEn: 'Intercept All LAN DNS',
    dynamicDesc: (ctx) => {
      const base = tr(
        'Перенаправляет DNS (53) на роутер, отклоняет DoT (853) и известные DoH. Исключения не трогает.',
        'Redirects LAN DNS (53) to router, refuses DoT (853) and known DoH. Excluded clients bypass.',
      );
      if (ctx.failClosedSections && ctx.failClosedSections.length > 0) {
        return `${base} ${tr(
          `В режиме «Авто» перехват сейчас включён (Fail-Closed: ${ctx.failClosedSections.join(', ')}). Выберите «Выкл.», если клиентам нужен собственный DNS.`,
          `In Auto mode interception is ON now (Fail-Closed: ${ctx.failClosedSections.join(', ')}). Select Off if clients need their own DNS.`,
        )}`;
      }
      return base;
    },
    defaultValue: 'auto',
    options: [
      {
        value: 'auto',
        labelRu: 'Авто (включено, пока есть секция с Fail-Closed)',
        labelEn: 'Auto (on while a section is Fail-Closed)',
      },
      { value: '1', labelRu: 'Вкл.', labelEn: 'On' },
      { value: '0', labelRu: 'Выкл.', labelEn: 'Off' },
    ],
  },
  {
    uciKey: 'wifi_calling_direct',
    type: 'switch',
    labelRu: 'Wi-Fi Calling напрямую (VoWiFi)',
    labelEn: 'Wi-Fi Calling Direct (VoWiFi)',
    dynamicDesc: () => tr('UDP 500, 4500 напрямую через WAN.', 'IPsec UDP 500/4500 via WAN.'),
    defaultValue: false,
  },
  {
    uciKey: 'corporate_vpn_direct',
    type: 'switch',
    labelRu: 'Корпоративный VPN напрямую (SSL-VPN / AnyConnect)',
    labelEn: 'Corporate VPN Direct (SSL-VPN / DTLS)',
    dynamicDesc: () => tr('SSL-VPN/DTLS шлюзы напрямую через WAN.', 'SSL-VPN/DTLS gateways via WAN.'),
    defaultValue: false,
  },
  {
    uciKey: 'corporate_vpn_gateways',
    type: 'dynlist',
    labelRu: 'Шлюзы корпоративного VPN (IP / CIDR / домены)',
    labelEn: 'Corporate VPN Gateways (IP / CIDR / Domains)',
    dynamicDesc: () => tr('IP, CIDR или домены корпоративных шлюзов.', 'Gateway IPs, CIDRs, or hostnames.'),
    placeholder: 'vpn.company.com, 198.51.100.10',
    depends: (values) => isTruthy(values.corporate_vpn_direct),
  },
  {
    uciKey: 'bittorrent_policy',
    type: 'select',
    labelRu: 'Политика BitTorrent / P2P',
    labelEn: 'BitTorrent / P2P Policy',
    dynamicDesc: () => tr('Маршрутизация P2P: обычно, WAN или запрет.', 'P2P handling: normal, WAN direct, or block.'),
    defaultValue: 'off',
    options: [
      { value: 'off', labelRu: 'Выкл (Разрешить)', labelEn: 'Off (Allow)' },
      { value: 'direct', labelRu: 'Напрямую (без прокси / защита от банов)', labelEn: 'Direct (No Proxy / Leak Protection)' },
      { value: 'block', labelRu: 'Блокировать трафик BitTorrent', labelEn: 'Block BitTorrent Traffic' },
    ],
  },
  {
    uciKey: 'p2p_ports',
    type: 'text',
    labelRu: 'Порты P2P-клиента',
    labelEn: 'P2P Client Ports',
    dynamicDesc: () => tr('Через запятую: proto, proto:port или диапазон.', 'Comma-separated: proto, proto:port, or range.'),
    placeholder: 'tcp:6881,udp:6881-6889',
    depends: (values) => {
      const p = asText(values.bittorrent_policy, 'off');
      return p === 'direct' || p === 'block';
    },
    validate: (value) => {
      const raw = String(value ?? '').trim();
      if (!raw) return true;
      const entries = raw.split(',');
      for (const entry of entries) {
        const trimmed = entry.trim();
        if (!/^((tcp|udp):)?[0-9]{1,5}(-[0-9]{1,5})?$|^(tcp|udp)$/.test(trimmed)) {
          return tr(
            'Формат записи: "proto", "proto:port" или "proto:port-port" (tcp/udp), например tcp:6881,udp:6881-6889',
            'Each entry must be "proto", "proto:port" or "proto:port-port" (tcp/udp), e.g. tcp:6881,udp:6881-6889',
          );
        }
        const portSpec = trimmed.includes(':')
          ? trimmed.split(':')[1]
          : /^[0-9]/.test(trimmed)
            ? trimmed
            : null;
        if (!portSpec) continue;
        const bounds = portSpec.split('-').map(Number);
        if (bounds.some((port) => !Number.isInteger(port) || port < 1 || port > 65535)) {
          return tr('Порты должны быть в диапазоне от 1 до 65535', 'Ports must be between 1 and 65535');
        }
        if (bounds.length === 2 && bounds[0] > bounds[1]) {
          return tr('Начало диапазона портов не может быть больше конца', 'Port range start must not exceed its end');
        }
      }
      return true;
    },
  },
  {
    uciKey: 'desync_addr_health',
    type: 'switch',
    labelRu: 'Автоматически переключаться с проблемных адресов (Desync)',
    labelEn: 'Automatically Switch Away From Degraded IPs (Desync)',
    dynamicDesc: () => tr('Временное снижение приоритета проблемных IP.', 'Deprioritize failing CDN/edge IPs in memory.'),
    defaultValue: false,
  },
  {
    uciKey: 'desync_addr_fail_threshold',
    type: 'number',
    labelRu: 'Порог отказов до карантина IP',
    labelEn: 'Failure Threshold Before Deprioritizing IP',
    defaultValue: 3,
    min: 1,
    max: 10,
    depends: (values) => isTruthy(values.desync_addr_health),
    validate: validateRange(1, 10, true),
  },
  {
    uciKey: 'desync_addr_quarantine_secs',
    type: 'number',
    labelRu: 'Длительность карантина адреса (сек)',
    labelEn: 'Address Quarantine Duration (s)',
    defaultValue: 600,
    min: 60,
    max: 7200,
    depends: (values) => isTruthy(values.desync_addr_health),
    validate: validateRange(60, 7200, true),
  },
  {
    uciKey: 'desync_addr_probe_attribution',
    type: 'switch',
    labelRu: 'Проверять причину контрольной проверкой',
    labelEn: 'Verify Failure Cause via Control Probe',
    dynamicDesc: () => tr('Контрольная проверка перед карантином IP.', 'Control probe before deprioritizing IP.'),
    defaultValue: true,
    depends: (values) => isTruthy(values.desync_addr_health),
  },
  {
    uciKey: 'priority_desync_degradation_failover',
    type: 'switch',
    labelRu: 'Резервный перенос при деградации потока Desync',
    labelEn: 'Priority Failover on Desync Stream Degradation',
    dynamicDesc: () => tr('Временный перевод на резерв при замирании Desync.', 'Fail over temporarily on Desync stalls.'),
    defaultValue: false,
  },
  {
    uciKey: 'desync_extra',
    type: 'textarea',
    rows: 2,
    labelRu: 'Дополнительные параметры Desync (JSON)',
    labelEn: 'Extra Desync Parameters (JSON)',
    dynamicDesc: () => tr('JSON-поля для outbound desync.', 'Extra JSON fields for desync outbounds.'),
    placeholder: '{"repeats": 2}',
    validate: (value) => {
      const text = String(value ?? '').trim();
      if (!text) return true;
      try {
        const parsed: unknown = JSON.parse(text);
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
          return tr('Ожидается JSON-объект (например {"repeats": 2})', 'Expected a JSON object (e.g. {"repeats": 2})');
        }
        return true;
      } catch {
        return tr('Некорректный JSON-объект', 'Invalid JSON object');
      }
    },
  },
  /* @tachyon-full-only:start */
  {
    uciKey: '_tachyon_stream_panel',
    type: 'custom',
    fullOnly: true,
    capability: 'stream',
    labelRu: 'Tachyon Stream (торрент-стример)',
    labelEn: 'Tachyon Stream (Torrent Streamer)',
  },
  {
    uciKey: '_tachyon_tv_skip_panel',
    type: 'custom',
    fullOnly: true,
    capability: 'tv_skip',
    labelRu: 'Помощник YouTube для Smart TV',
    labelEn: 'Smart TV YouTube Assistant',
  },
  {
    uciKey: 'smart_detect',
    type: 'switch',
    fullOnly: true,
    labelRu: 'Включить Smart Detect',
    labelEn: 'Enable Smart Detect',
    dynamicDesc: () => tr('Автодобавление доменов с деградацией доступа.', 'Auto-detect degraded domains into a section.'),
    defaultValue: false,
  },
  {
    uciKey: 'smart_detect_mode',
    type: 'select',
    fullOnly: true,
    labelRu: 'Режим Smart Detect',
    labelEn: 'Smart Detect mode',
    dynamicDesc: (ctx) =>
      ctx.smartDetectMode === 'plus'
        ? tr(
            'Plus: перехват сбоев TLS/QUIC/HTTP с исключениями клиентов и IP.',
            'Plus: tracks TLS/QUIC/HTTP failures with client and IP exclusions.',
          )
        : tr(
            'Default: счётчики аномалий ядра (2+ сбоев) + /tachyon/flight, затем HTTPS HEAD проверка с перепроверкой.',
            'Default: core anomaly counters (2+ failures) + /tachyon/flight, then HTTPS HEAD batch check with recheck.',
          ),
    defaultValue: 'default',
    options: [
      { value: 'default', labelRu: 'Default (штатный)', labelEn: 'Default (upstream)' },
      { value: 'plus', labelRu: 'Plus' },
    ],
    depends: (values) => isTruthy(values.smart_detect),
  },
  {
    uciKey: 'smart_detect_section',
    type: 'select',
    fullOnly: true,
    labelRu: 'Целевая секция для найденных доменов',
    labelEn: 'Target section for detected domains',
    dynamicDesc: () => tr('Секция для доменов или Авто по списку ниже.', 'Target section or Auto from test list.'),
    defaultValue: '',
    dynamicOptions: (ctx) =>
      tunnelSectionSelectOptions(ctx, {
        labelRu: 'Авто (первая рабочая из списка ниже)',
        labelEn: 'Auto (first working from test list below)',
      }),
    depends: (values) => isTruthy(values.smart_detect),
  },
  {
    uciKey: '_smart_detect_sections',
    storeKey: 'smart_detect_sections',
    type: 'custom',
    fullOnly: true,
    labelRu: 'Секции тестирования доменов',
    labelEn: 'Domain test sections',
    dynamicDesc: () => tr('Порядок секций для режима «Авто».', 'Section order tested in Auto mode.'),
    depends: (values) =>
      isTruthy(values.smart_detect) && !asText(values.smart_detect_section).trim(),
  },
  {
    uciKey: 'smart_detect_expand_to_root',
    type: 'switch',
    fullOnly: true,
    labelRu: 'Расширять обнаруженные поддомены до корневого домена',
    labelEn: 'Expand detected subdomains to root domain',
    dynamicDesc: () => tr('Добавлять базовый домен вместо поддомена.', 'Add root domain instead of subdomain.'),
    defaultValue: true,
    depends: (values) => isTruthy(values.smart_detect),
  },
  {
    uciKey: 'smart_detect_exclude',
    type: 'dynlist',
    fullOnly: true,
    labelRu: 'Исключенные из Smart Detect домены',
    labelEn: 'Excluded domains from Smart Detect',
    dynamicDesc: () => tr('Домены, исключённые из автодобавления (yandex.net, mail.ru).', 'Domains never auto-added by Smart Detect.'),
    placeholder: 'example.com',
    depends: (values) => isTruthy(values.smart_detect),
  },
  {
    uciKey: 'smart_detect_exclude_lists',
    type: 'multiselect',
    allowCustom: true,
    showChips: true,
    fullOnly: true,
    labelRu: 'Готовые списки исключений Smart Detect',
    labelEn: 'Preset exclusions for Smart Detect',
    dynamicDesc: () => tr('Пресеты исключений Smart Detect (рекомендуется ru_whitelist или ru_only_inside).', 'Smart Detect exclusion presets (recommended: ru_whitelist or ru_only_inside).'),
    placeholderRu: 'Выберите списки исключений…',
    placeholderEn: 'Select exclusion lists…',
    choices: LIST_CATALOG.filter((item) => !SMART_DETECT_IP_ONLY_LISTS.has(item.key)).map(
      (item) => {
        const recommended = item.key === 'ru_whitelist' || item.key === 'ru_only_inside';
        return {
          value: item.key,
          labelRu: `${item.label} (${item.key})${recommended ? ' (Рекомендуется)' : ''}`,
          labelEn: `${item.label} (${item.key})${recommended ? ' (Recommended)' : ''}`,
        };
      },
    ),
    depends: (values) => isTruthy(values.smart_detect),
  },
  {
    uciKey: 'smart_detect_exclude_clients',
    type: 'multiselect',
    fullOnly: true,
    labelRu: 'Исключённые клиенты (IP / MAC)',
    labelEn: 'Excluded clients (IP / MAC)',
    dynamicDesc: () => tr('IP/CIDR/MAC клиентов вне захвата Smart Detect Plus.', 'Client IPs/CIDRs/MACs skipped from Smart Detect Plus.'),
    placeholder: '192.168.1.50',
    allowCustom: true,
    showChips: true,
    dynamicChoices: (ctx) =>
      ctx.lanDeviceChoicesIpOrMac ??
      Object.entries(ctx.lanClients ?? {}).map(([value, label]) => ({ value, label })),
    dynamicDynlistChoices: (ctx) => ctx.lanClients ?? {},
    dynamicOnBeforeOpen: (ctx) => ctx.onRefreshLanDevices,
    depends: (values) =>
      isTruthy(values.smart_detect) &&
      asText(values.smart_detect_mode, 'default') === 'plus',
  },
  {
    uciKey: 'smart_detect_exclude_ips',
    type: 'dynlist',
    fullOnly: true,
    labelRu: 'Исключённые IP / подсети назначения',
    labelEn: 'Excluded destination IPs / CIDRs',
    dynamicDesc: () => tr('Целевые IP/CIDR вне анализа Smart Detect Plus.', 'Destination IPs/CIDRs skipped from Smart Detect Plus.'),
    placeholder: '198.51.100.0/24',
    depends: (values) =>
      isTruthy(values.smart_detect) &&
      asText(values.smart_detect_mode, 'default') === 'plus',
  },
  {
    uciKey: 'smart_detect_tcp_ports_enabled',
    type: 'switch',
    fullOnly: true,
    labelRu: 'Анализ доп. TCP-портов (Smart Detect Plus)',
    labelEn: 'Extra TCP port probing (Smart Detect Plus)',
    dynamicDesc: () => tr('Проверять недоступные прямые TCP-порты (например SSH 22).', 'Probe failing direct TCP ports (e.g. SSH 22).'),
    defaultValue: false,
    depends: (values) =>
      isTruthy(values.smart_detect) &&
      asText(values.smart_detect_mode, 'default') === 'plus',
  },
  {
    uciKey: 'smart_detect_tcp_ports',
    type: 'dynlist',
    fullOnly: true,
    labelRu: 'Дополнительные TCP-порты',
    labelEn: 'Extra TCP ports',
    dynamicDesc: () => tr('Список TCP-портов (кроме 53, 80, 443, 853). По умолчанию 22.', 'TCP ports (excluding 53, 80, 443, 853). Default: 22.'),
    placeholder: '22',
    depends: (values) =>
      isTruthy(values.smart_detect) &&
      asText(values.smart_detect_mode, 'default') === 'plus' &&
      isTruthy(values.smart_detect_tcp_ports_enabled),
  },
  {
    uciKey: 'smart_detect_ip_port_rules',
    type: 'switch',
    fullOnly: true,
    labelRu: 'Создавать IP:порт правила (без домена)',
    labelEn: 'Create IP:port rules (without domain)',
    dynamicDesc: () => tr('Разрешить правила IP:порт для неразделяемых публичных адресов.', 'Allow IP:port rules for non-shared public IPs.'),
    defaultValue: false,
    depends: (values) =>
      isTruthy(values.smart_detect) &&
      asText(values.smart_detect_mode, 'default') === 'plus' &&
      isTruthy(values.smart_detect_tcp_ports_enabled),
  },
  {
    uciKey: '_smart_detect_domains',
    type: 'custom',
    fullOnly: true,
    labelRu: 'Автоопределённые домены',
    labelEn: 'Auto-detected domains',
    dynamicDesc: () => tr('Список обнаруженных доменов и секция назначения.', 'List of automatically detected domains and the section they were assigned to.'),
    depends: (values) => isTruthy(values.smart_detect),
  },
  /* @tachyon-full-only:end */
];
