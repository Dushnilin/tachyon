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
    descRu:
      'Доверять узлам Tailscale (100.64.0.0/10 и fd7a:115c:a1e0::/48) для входа на порт 1680 без пароля. В режиме Авто активно только при настроенном Tailscale.',
    descEn:
      'Trust Tailscale peers (100.64.0.0/10 and fd7a:115c:a1e0::/48) on port 1680 without password or token. Active only when Tailscale is configured in Auto mode.',
    defaultValue: 'auto',
    options: [
      { value: 'auto', labelRu: 'Авто (когда Tailscale активен)', labelEn: 'Auto (when Tailscale is active)' },
      { value: '1', labelRu: 'Вкл (всегда доверять 100.64.0.0/10)', labelEn: 'On (always trust 100.64.0.0/10)' },
      { value: '0', labelRu: 'Выкл (требовать пароль или токен)', labelEn: 'Off (require password or token)' },
    ],
  },
  {
    uciKey: 'luci_launcher_url',
    type: 'text',
    labelRu: 'URL запуска из LuCI',
    labelEn: 'LuCI Launcher URL',
    descRu:
      'Пользовательский HTTP/HTTPS URL для открытия Tachyon из LuCI. Оставьте пустым для автоматического http://<host>:1680.',
    descEn:
      'Custom HTTP or HTTPS URL used when opening Tachyon from LuCI. Leave empty for http://<host>:1680.',
    placeholder: 'https://tachyon.example.com',
    validate: validateHttpUrl(true),
  },
  {
    uciKey: 'luci_launcher_auto_open',
    type: 'switch',
    labelRu: 'Автооткрытие панели из LuCI',
    labelEn: 'Auto-open panel from LuCI',
    descRu:
      'Автоматически открывать панель Tachyon в новой вкладке при переходе в Services → Tachyon в LuCI.',
    descEn:
      'Automatically open the Tachyon web panel in a new tab when visiting Services → Tachyon in LuCI.',
    defaultValue: false,
  },
  {
    uciKey: 'enable_yacd',
    type: 'switch',
    labelRu: 'Включить YACD',
    labelEn: 'Enable YACD',
    defaultValue: true,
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
    descRu:
      'Разрешает доступ к YACD с внешнего интерфейса. Убедитесь, что указан секретный ключ.',
    descEn:
      'Allows access to YACD from the WAN. Set a secret key before exposing externally.',
    defaultValue: false,
    depends: (values) => isTruthy(values.enable_yacd),
  },
  {
    uciKey: 'yacd_secret_key',
    type: 'password',
    secret: true,
    labelRu: 'Секретный ключ YACD',
    labelEn: 'YACD Secret Key',
    descRu:
      'Ключ аутентификации для YACD и Clash API (обязателен при доступе из WAN).',
    descEn:
      'Secret key for authenticating YACD and Clash API (required when WAN access is enabled).',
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
    descRu:
      'Отключение QUIC повышает совместимость видеосервисов. «Только для прокси» ограничивает UDP/443 только на туннелируемом трафике; «Весь трафик» влияет на любой UDP/443 (кроме корпоративных шлюзов ниже).',
    descEn:
      'Disable QUIC to improve video streaming compatibility. "Only for proxy" rejects QUIC only on proxied traffic; "Yes (all traffic)" drops all UDP/443 unless bypassed via Corporate VPN Gateways.',
    defaultValue: 'off',
    options: [
      { value: 'off', labelRu: 'Нет', labelEn: 'No' },
      { value: 'tunneled', labelRu: 'Только для прокси', labelEn: 'Only for proxy' },
      { value: 'all', labelRu: 'Да (весь трафик)', labelEn: 'Yes (all traffic)' },
    ],
  },
  {
    uciKey: 'block_doh',
    type: 'switch',
    labelRu: 'Блокировать DoH',
    labelEn: 'Block DoH',
    descRu:
      'Отклоняет обращения к известным DoH-серверам, чтобы клиенты LAN использовали DNS роутера.',
    descEn:
      'Blocks well-known DNS-over-HTTPS resolver IPs so LAN clients use the router DNS.',
    defaultValue: false,
  },
  {
    uciKey: 'dns_intercept_all',
    storeKey: 'dns_intercept_all_mode',
    type: 'select',
    labelRu: 'Перехватывать весь DNS из LAN',
    labelEn: 'Intercept All LAN DNS',
    descRu:
      'Перенаправляет все запросы DNS (порт 53) на резолвер роутера, отклоняет DoT (853) и известные DoH-адреса. Исключённые клиенты не затрагиваются.',
    descEn:
      'Redirects every LAN DNS query (port 53) to the router resolver, refuses DoT (853) and well-known DoH resolvers. Excluded clients are unaffected.',
    defaultValue: 'auto',
    options: [
      {
        value: 'auto',
        labelRu: 'Авто (при наличии секции Fail-Closed)',
        labelEn: 'Auto (while a section is Fail-Closed)',
      },
      { value: '1', labelRu: 'Вкл', labelEn: 'On' },
      { value: '0', labelRu: 'Выкл', labelEn: 'Off' },
    ],
  },
  {
    uciKey: 'wifi_calling_direct',
    type: 'switch',
    labelRu: 'Wi-Fi Calling напрямую (VoWiFi)',
    labelEn: 'Wi-Fi Calling Direct (VoWiFi)',
    descRu:
      'Направляет IPsec IKEv2 / ESP-in-UDP (UDP 500, 4500) напрямую через WAN.',
    descEn: 'Routes IPsec IKEv2 / ESP-in-UDP (UDP 500, 4500) directly via WAN.',
    defaultValue: false,
  },
  {
    uciKey: 'corporate_vpn_direct',
    type: 'switch',
    labelRu: 'Корпоративный VPN напрямую (SSL-VPN / AnyConnect)',
    labelEn: 'Corporate VPN Direct (SSL-VPN / DTLS)',
    descRu:
      'Направляет трафик корпоративных VPN-шлюзов (UDP/TCP 443 DTLS/TLS, UDP 500/4500) напрямую через WAN.',
    descEn:
      'Routes corporate VPN gateways (DTLS UDP/443, TLS, IKEv2 UDP 500/4500) directly via WAN.',
    defaultValue: false,
  },
  {
    uciKey: 'corporate_vpn_gateways',
    type: 'dynlist',
    labelRu: 'Шлюзы корпоративного VPN (IP / CIDR / домены)',
    labelEn: 'Corporate VPN Gateways (IP / CIDR / Domains)',
    descRu:
      'Адреса или домены шлюзов AnyConnect/GlobalProtect/Fortinet, направляемые напрямую через WAN.',
    descEn:
      'Gateway IP addresses, CIDRs, or hostnames for corporate SSL-VPN clients routed directly via WAN.',
    placeholder: 'vpn.company.com, 198.51.100.10',
    depends: (values) => isTruthy(values.corporate_vpn_direct),
  },
  {
    uciKey: 'bittorrent_policy',
    type: 'select',
    labelRu: 'Политика BitTorrent / P2P',
    labelEn: 'BitTorrent / P2P Policy',
    descRu:
      'Управление трафиком BitTorrent и P2P: обычная маршрутизация, напрямую через WAN или запрет.',
    descEn:
      'Control how BitTorrent and P2P traffic is handled: allow normal routing, direct via WAN, or block.',
    defaultValue: 'off',
    options: [
      { value: 'off', labelRu: 'Выкл (разрешить)', labelEn: 'Off (Allow)' },
      { value: 'direct', labelRu: 'Напрямую (через WAN)', labelEn: 'Direct (WAN)' },
      { value: 'block', labelRu: 'Ограничить P2P-трафик', labelEn: 'Block BitTorrent Traffic' },
    ],
  },
  {
    uciKey: 'p2p_ports',
    type: 'text',
    labelRu: 'Порты P2P-клиента',
    labelEn: 'P2P Client Ports',
    descRu:
      'Порты торрент-клиента через запятую: "proto", "proto:port" или "proto:port-port" (tcp/udp).',
    descEn:
      'Pin P2P policy to torrent client ports, comma separated ("proto", "proto:port", or "proto:port-port").',
    placeholder: 'tcp:6881,udp:6881-6889',
    depends: (values) => {
      const p = asText(values.bittorrent_policy, 'off');
      return p === 'direct' || p === 'block';
    },
  },
  {
    uciKey: 'desync_addr_health',
    type: 'switch',
    labelRu: 'Автопереключение с деградировавших IP (Desync)',
    labelEn: 'Automatically Switch Away From Degraded IPs (Desync)',
    descRu:
      'Отслеживает отказы по конкретным IP (например, узлам CDN) и временно снижает их приоритет в памяти.',
    descEn:
      'Tracks per-IP failures (e.g. CDN edge nodes) and temporarily deprioritizes failing addresses in memory.',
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
    descRu:
      'Перед переводом IP в карантин проверяет, проблема на стороне адреса или параметров фрагментации.',
    descEn:
      'Runs a direct control ClientHello probe before deprioritizing an IP to separate address issues from profile mismatches.',
    defaultValue: true,
    depends: (values) => isTruthy(values.desync_addr_health),
  },
  {
    uciKey: 'priority_desync_degradation_failover',
    type: 'switch',
    labelRu: 'Резервный перенос при деградации потока Desync',
    labelEn: 'Priority Failover on Desync Stream Degradation',
    descRu:
      'При замирании потоков (~16 КиБ), дросселировании или обрывах временно переводит группу приоритета на резервный прокси.',
    descEn:
      'Confirms post-handshake Desync stream stalls or resets via probe and temporarily fails over to backup proxies.',
    defaultValue: false,
  },
  {
    uciKey: 'desync_extra',
    type: 'textarea',
    rows: 2,
    labelRu: 'Дополнительные параметры Desync (JSON)',
    labelEn: 'Extra Desync Parameters (JSON)',
    descRu:
      'Необязательный JSON-объект дополнительных полей outbound типа desync (например: {"repeats": 2}).',
    descEn:
      'Optional JSON object merged into desync outbounds (e.g. {"repeats": 2}).',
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
    descRu:
      'Автоматически определяет домены с деградацией прямого доступа и добавляет их в выбранную секцию маршрутизации.',
    descEn:
      'Auto-detects domains experiencing degraded direct connectivity and adds them to the selected proxy section.',
    defaultValue: false,
  },
  {
    uciKey: 'smart_detect_mode',
    type: 'select',
    fullOnly: true,
    labelRu: 'Режим Smart Detect',
    labelEn: 'Smart Detect mode',
    descRu: 'Выберите профиль проверки доступности доменов.',
    descEn: 'Select the probing profile for domain detection.',
    defaultValue: 'default',
    options: [
      { value: 'default', labelRu: 'Стандартный (upstream)', labelEn: 'Default (upstream)' },
      { value: 'plus', labelRu: 'Расширенный (Plus)', labelEn: 'Plus' },
    ],
    depends: (values) => isTruthy(values.smart_detect),
  },
  {
    uciKey: 'smart_detect_section',
    type: 'select',
    fullOnly: true,
    labelRu: 'Целевая секция для найденных доменов',
    labelEn: 'Target section for detected domains',
    descRu:
      'Выберите конкретную прокси-секцию или оставьте Авто для проверки списка секций сверху вниз.',
    descEn:
      'Choose a specific proxy section or leave Auto to test sections from the list below top-to-bottom.',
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
    descRu:
      'Порядок прокси-секций, проверяемых сверху вниз при целевой секции «Авто».',
    descEn:
      'Select and order proxy sections tested top-to-bottom when Target section is set to Auto.',
    depends: (values) =>
      isTruthy(values.smart_detect) && !asText(values.smart_detect_section).trim(),
  },
  {
    uciKey: 'smart_detect_expand_to_root',
    type: 'switch',
    fullOnly: true,
    labelRu: 'Расширять обнаруженные поддомены до корневого домена',
    labelEn: 'Expand detected subdomains to root domain',
    descRu:
      'При обнаружении поддомена добавляется весь базовый домен (если он не пересекается с исключениями).',
    descEn:
      'When enabled, adds the base domain instead of only the subdomain unless excluded.',
    defaultValue: true,
    depends: (values) => isTruthy(values.smart_detect),
  },
  {
    uciKey: 'smart_detect_exclude',
    type: 'dynlist',
    fullOnly: true,
    labelRu: 'Исключенные из Smart Detect домены',
    labelEn: 'Excluded domains from Smart Detect',
    descRu:
      'Домены и поддомены, которые никогда не добавляются автоматически (например: yandex.net, mail.ru).',
    descEn:
      'Domains and subdomains never added automatically by Smart Detect.',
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
    descRu:
      'Выбранные пресеты исключают свои домены из автодобавления Smart Detect (например ru_whitelist, ru_only_inside).',
    descEn:
      'Selected presets exclude their domains from automatic Smart Detect additions.',
    placeholderRu: 'Выберите списки исключений…',
    placeholderEn: 'Select exclusion lists…',
    choices: LIST_CATALOG.filter((item) => !SMART_DETECT_IP_ONLY_LISTS.has(item.key)).map(
      (item) => ({
        value: item.key,
        labelRu: `${item.label} (${item.key})`,
        labelEn: `${item.label} (${item.key})`,
      }),
    ),
    depends: (values) => isTruthy(values.smart_detect),
  },
  {
    uciKey: '_smart_detect_domains',
    type: 'custom',
    fullOnly: true,
    labelRu: 'Автоопределённые домены',
    labelEn: 'Auto-detected domains',
    descRu:
      'Список обнаруженных доменов и секция назначения.',
    descEn:
      'List of automatically detected domains and the section they were assigned to.',
    depends: (values) => isTruthy(values.smart_detect),
  },
  /* @tachyon-full-only:end */
];
