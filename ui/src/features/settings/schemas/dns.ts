import type { MultiSelectChoice } from '../../../components/SearchableMultiSelect';
import { tr } from '../../../i18n';
import {
  asText,
  isTruthy,
  tunnelSectionSelectOptions,
  validateCidrNoOverlap,
  validateDnsServer,
  validateDnsServerList,
  validateDuration,
  validateMin,
  validatePort,
  validateRange,
  type SettingsFieldSpec,
} from './types';

function hasMultipleDnsServers(values: Record<string, unknown>): boolean {
  const count = (v: unknown) =>
    Array.isArray(v)
      ? v.map((x) => String(x ?? '').trim()).filter(Boolean).length
      : String(v ?? '').trim()
        ? 1
        : 0;
  return (
    count(values.dns_servers) > 1 ||
    count(values.bootstrap_dns_servers) > 1 ||
    count(values.dns_fallback_servers) > 0
  );
}

function choicesFromRecord(map: Record<string, string>): MultiSelectChoice[] {
  return Object.entries(map).map(([value, label]) => ({ value, label }));
}

function pairsMap(rows: ReadonlyArray<readonly [string, string]>): Record<string, string> {
  return Object.fromEntries(rows.map(([k, name]) => [k, `${k} (${name})`]));
}

function hostMap(
  rows: ReadonlyArray<readonly [host: string, ip: string, name: string, path?: string]>,
  https = false,
): Record<string, string> {
  return Object.fromEntries(
    rows.map(([host, ip, name, p]) => {
      const url = https ? `https://${host}${p ?? '/dns-query'}` : host;
      const shown = p && p !== '/dns-query' ? `${host}${p.replace(/\/$/, '')}` : host;
      const label = ip ? `${ip} — ${shown} (${name})` : `${shown} (${name})`;
      return [url, label];
    }),
  );
}

const BOOTSTRAP_DNS_CHOICES: Record<string, string> = pairsMap([
  ['1.1.1.1', 'Cloudflare DNS'],
  ['1.0.0.1', 'Cloudflare DNS'],
  ['8.8.8.8', 'Google DNS'],
  ['8.8.4.4', 'Google DNS'],
  ['9.9.9.9', 'Quad9 DNS'],
  ['149.112.112.112', 'Quad9 DNS'],
  ['94.140.14.14', 'AdGuard DNS'],
  ['94.140.15.15', 'AdGuard DNS'],
  ['76.76.2.0', 'Control D'],
  ['194.242.2.2', 'Mullvad DNS'],
  ['185.222.222.222', 'DNS.SB'],
  ['86.54.11.100', 'DNS4EU'],
  ['193.17.47.1', 'CZ.NIC ODVR'],
  ['208.67.222.222', 'OpenDNS'],
  ['223.5.5.5', 'AliDNS'],
  ['77.88.8.8', 'Yandex DNS'],
  ['77.88.8.1', 'Yandex DNS'],
]);

const SHARED_TLS_DNS: ReadonlyArray<readonly [string, string, string]> = [
  ['security.cloudflare-dns.com', '1.1.1.2', 'Cloudflare Security'],
  ['family.cloudflare-dns.com', '1.1.1.3', 'Cloudflare Family'],
  ['dns.google', '8.8.8.8', 'Google'],
  ['dns.quad9.net', '9.9.9.9', 'Quad9 Filtered'],
  ['dns10.quad9.net', '9.9.9.10', 'Quad9 Unfiltered'],
  ['dns.adguard-dns.com', '94.140.14.14', 'AdGuard Default'],
  ['unfiltered.adguard-dns.com', '94.140.14.140', 'AdGuard Non-filtering'],
  ['family.adguard-dns.com', '94.140.14.15', 'AdGuard Family'],
  ['dns.mullvad.net', '194.242.2.2', 'Mullvad Base'],
  ['adblock.dns.mullvad.net', '194.242.2.3', 'Mullvad Adblock'],
  ['extended.dns.mullvad.net', '194.242.2.4', 'Mullvad Extended'],
  ['dns.nextdns.io', '45.90.28.0', 'NextDNS'],
  ['unfiltered.joindns4.eu', '86.54.11.100', 'DNS4EU Unfiltered'],
  ['protective.joindns4.eu', '86.54.11.1', 'DNS4EU Protective'],
  ['noads.joindns4.eu', '86.54.11.13', 'DNS4EU Adblock'],
  ['child.joindns4.eu', '86.54.11.12', 'DNS4EU Child'],
  ['dns.dns-ai.ru', '45.15.184.29', 'DNS-AI'],
  ['dns.alidns.com', '223.5.5.5', 'AliDNS'],
  ['common.dot.dns.yandex.net', '77.88.8.8', 'Yandex'],
];

export const DNS_SERVER_CHOICES_BY_PROTOCOL: Record<string, Record<string, string>> = {
  udp: pairsMap([
    ['1.1.1.1', 'Cloudflare'],
    ['1.0.0.1', 'Cloudflare Secondary'],
    ['1.1.1.2', 'Cloudflare Security'],
    ['1.1.1.3', 'Cloudflare Family'],
    ['8.8.8.8', 'Google'],
    ['8.8.4.4', 'Google Secondary'],
    ['9.9.9.9', 'Quad9 Filtered'],
    ['149.112.112.112', 'Quad9 Secondary'],
    ['9.9.9.10', 'Quad9 Unsecured'],
    ['94.140.14.14', 'AdGuard Default'],
    ['94.140.15.15', 'AdGuard Default Secondary'],
    ['94.140.14.140', 'AdGuard Non-filtering'],
    ['94.140.14.15', 'AdGuard Family'],
    ['76.76.2.0', 'Control D Uncensored'],
    ['76.76.2.1', 'Control D Malware'],
    ['76.76.2.2', 'Control D Adblock'],
    ['194.242.2.2', 'Mullvad No-Logs'],
    ['194.242.2.3', 'Mullvad Adblock'],
    ['194.242.2.4', 'Mullvad Extended'],
    ['185.222.222.222', 'DNS.SB'],
    ['86.54.11.100', 'DNS4EU Unfiltered'],
    ['86.54.11.1', 'DNS4EU Protective'],
    ['86.54.11.13', 'DNS4EU Adblock'],
    ['86.54.11.12', 'DNS4EU Child'],
    ['193.17.47.1', 'CZ.NIC ODVR'],
    ['208.67.222.222', 'OpenDNS'],
    ['223.5.5.5', 'AliDNS'],
    ['185.228.168.9', 'CleanBrowsing Security'],
    ['77.88.8.8', 'Yandex'],
    ['77.88.8.1', 'Yandex Secondary'],
    ['77.88.8.88', 'Yandex Safe'],
  ]),
  doh: hostMap(
    [
      ['cloudflare-dns.com', '1.1.1.1', 'Cloudflare'],
      ...SHARED_TLS_DNS,
      ['freedns.controld.com', '76.76.2.0', 'Control D Uncensored', '/p0'],
      ['freedns.controld.com', '76.76.2.1', 'Control D Malware', '/p1'],
      ['freedns.controld.com', '76.76.2.2', 'Control D Adblock', '/p2'],
      ['doh.dns.sb', '185.222.222.222', 'DNS.SB'],
      ['odvr.nic.cz', '193.17.47.1', 'CZ.NIC ODVR', '/doh'],
      ['doh.opendns.com', '208.67.222.222', 'OpenDNS'],
      ['doh.cleanbrowsing.org', '185.228.168.9', 'CleanBrowsing Security', '/doh/security-filter/'],
      ['doh.cleanbrowsing.org', '185.228.168.168', 'CleanBrowsing Family', '/doh/family-filter/'],
    ],
    true,
  ),
  dot: hostMap([
    ['1.1.1.1', '', 'Cloudflare'],
    ['1.0.0.1', '', 'Cloudflare Secondary'],
    ...SHARED_TLS_DNS,
    ['p0.freedns.controld.com', '76.76.2.0', 'Control D Uncensored'],
    ['p1.freedns.controld.com', '76.76.2.1', 'Control D Malware'],
    ['p2.freedns.controld.com', '76.76.2.2', 'Control D Adblock'],
    ['dot.sb', '185.222.222.222', 'DNS.SB'],
    ['odvr.nic.cz', '193.17.47.1', 'CZ.NIC ODVR'],
    ['security-filter-dns.cleanbrowsing.org', '185.228.168.9', 'CleanBrowsing Security'],
    ['family-filter-dns.cleanbrowsing.org', '185.228.168.168', 'CleanBrowsing Family'],
    ['safe.dot.dns.yandex.net', '77.88.8.88', 'Yandex Safe'],
  ]),
  doq: hostMap([
    ['1.1.1.1:784', '', 'Cloudflare'],
    ['1.0.0.1:784', '', 'Cloudflare Secondary'],
    ['dns.google:784', '8.8.8.8', 'Google'],
    ['dns.adguard-dns.com:785', '94.140.14.14', 'AdGuard Default'],
    ['unfiltered.adguard-dns.com:785', '94.140.14.140', 'AdGuard Non-filtering'],
    ['dns.mullvad.net:784', '194.242.2.2', 'Mullvad Base'],
    ['adblock.dns.mullvad.net:784', '194.242.2.3', 'Mullvad Adblock'],
    ['dns.nextdns.io:784', '45.90.28.0', 'NextDNS'],
    ['p0.freedns.controld.com:853', '76.76.2.0', 'Control D Uncensored'],
    ['p2.freedns.controld.com:853', '76.76.2.2', 'Control D Adblock'],
    ['dns.dns-ai.ru:853', '45.15.184.29', 'DNS-AI'],
    ['doq.ffmuc.net:853', '', 'FFMUC Germany'],
  ]),
};

function validateFallbackDnsEntry(entry: string): true | string {
  const normalized = entry.trim();
  if (!normalized) return true;
  if (normalized.includes('://') || normalized.includes('/')) {
    return tr(
      'Резервный DNS — только UDP (IP/домен), без DoH/DoT и путей.',
      'Fallback DNS must be plain UDP (IP/host), no DoH/DoT URLs or paths.',
    );
  }
  if (/\s/.test(normalized)) {
    return tr(
      'Адрес DNS не должен содержать пробелы.',
      'DNS server address must not contain spaces.',
    );
  }
  return validateDnsServer(normalized);
}

function isValidFakeipDomain(raw: string): boolean {
  const slashIdx = raw.indexOf('/');
  const rawHost = slashIdx >= 0 ? raw.slice(0, slashIdx) : raw;
  const path = slashIdx >= 0 ? raw.slice(slashIdx) : '';
  if (path && /\s/.test(path)) return false;
  const hostname = rawHost.startsWith('*.') ? rawHost.slice(2) : rawHost;
  if (
    !hostname ||
    /[\s@:/]/.test(hostname) ||
    hostname.startsWith('.') ||
    hostname.endsWith('.')
  ) {
    return false;
  }
  let ascii = '';
  try {
    ascii = new URL(`http://${hostname}`).hostname;
  } catch {
    return false;
  }
  if (!ascii || ascii.length > 253) return false;
  const parts = ascii.split('.');
  if (parts.length < 2) return false;
  if (
    parts.some(
      (p) => !p || p.length > 63 || !/^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/.test(p),
    )
  ) {
    return false;
  }
  const tld = parts[parts.length - 1];
  return /^(?:[a-z]{2,}|xn--[a-z0-9-]{2,59})$/.test(tld);
}

function isValidIpv4(ip: string): boolean {
  return /^(?:(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\.){3}(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])$/.test(
    ip,
  );
}

function isValidIpv6(ip: string, allowZone = false): boolean {
  const pctIdx = ip.indexOf('%');
  if (pctIdx >= 0) {
    if (!allowZone) return false;
    const zone = ip.slice(pctIdx + 1);
    if (!zone || !/^[A-Za-z0-9._-]+$/.test(zone)) return false;
    ip = ip.slice(0, pctIdx);
  }
  if (!ip.includes(':')) return false;
  try {
    new URL(`http://[${ip}]/`);
    return true;
  } catch {
    return false;
  }
}

function isValidFakeipSubnetOrIp(raw: string): boolean {
  if (/^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$/.test(raw)) return true;
  if (isValidIpv4(raw) || isValidIpv6(raw, true)) return true;
  const parts = raw.split('/');
  if (parts.length !== 2) return false;
  const [ip, cidr] = parts;
  if (!ip || !/^\d+$/.test(cidr)) return false;
  const prefix = Number(cidr);
  if (isValidIpv4(ip)) return prefix >= 0 && prefix <= 32;
  if (isValidIpv6(ip, false)) return prefix >= 0 && prefix <= 128;
  return false;
}

function validateFakeipExcludeValue(value: unknown): true | string {
  const items = Array.isArray(value)
    ? value
    : value !== null && value !== undefined && String(value).trim() !== ''
      ? [String(value)]
      : [];
  for (const raw of items) {
    const item = String(raw ?? '').trim();
    if (!item) continue;
    if (!isValidFakeipDomain(item) && !isValidFakeipSubnetOrIp(item)) {
      return tr(
        `Некорректный домен или IP/CIDR: ${item}`,
        `Invalid domain or IP/CIDR entry: ${item}`,
      );
    }
  }
  return true;
}

function validateFallbackDnsValue(value: unknown): true | string {
  if (Array.isArray(value)) {
    for (const item of value) {
      const verdict = validateFallbackDnsEntry(String(item ?? ''));
      if (verdict !== true) return verdict;
    }
    return true;
  }
  return validateFallbackDnsEntry(String(value ?? ''));
}

export function nextDnsServersForProtocol(
  curServers: string[],
  nextProto: string,
): string[] | null {
  const nextChoices = DNS_SERVER_CHOICES_BY_PROTOCOL[nextProto.toLowerCase()];
  if (!nextChoices) return null;
  const allKnown = new Set(
    Object.values(DNS_SERVER_CHOICES_BY_PROTOCOL).flatMap((m) => Object.keys(m)),
  );
  const matchesNew = curServers.some((s) => Object.prototype.hasOwnProperty.call(nextChoices, s));
  const onlyPresets = curServers.length === 0 || curServers.every((s) => allKnown.has(s));
  if (!matchesNew && onlyPresets) {
    const first = Object.keys(nextChoices)[0];
    if (first) return [first];
  }
  return null;
}

export const DNS_SCHEMA: readonly SettingsFieldSpec[] = [
  {
    uciKey: '_dns_benchmark_btn',
    type: 'custom',
    labelRu: 'Автоподбор и бенчмарк DNS',
    labelEn: 'DNS Auto-Tuner & Benchmark',
    dynamicDesc: () => tr('Бенчмарк задержки и потерь DNS (UDP/DoH) с роутера.', 'Benchmark DNS latency and loss (UDP/DoH) from router.'),
  },
  {
    uciKey: '_dns_speed_test',
    type: 'custom',
    labelRu: 'Проверка скорости DNS',
    labelEn: 'DNS speed test',
    dynamicDesc: () => tr('Тест выбранных Main, Bootstrap и Fallback DNS без сохранения.', 'Test selected Main, Bootstrap, and Fallback DNS without saving.'),
  },
  {
    uciKey: 'dns_type',
    type: 'select',
    labelRu: 'Тип протокола DNS',
    labelEn: 'DNS Protocol Type',
    dynamicDesc: () => tr('Выберите протокол DNS', 'Select DNS protocol to use'),
    defaultValue: 'udp',
    options: [
      { value: 'doh', labelRu: 'DNS через HTTPS (DoH)', labelEn: 'DNS over HTTPS (DoH)' },
      { value: 'dot', labelRu: 'DNS over TLS (DoT)' },
      { value: 'doq', labelRu: 'DNS over QUIC (DoQ)' },
      { value: 'udp', labelRu: 'UDP (незащищённый DNS)', labelEn: 'UDP (Unprotected DNS)' },
    ],
  },
  {
    uciKey: 'dns_upstream_mode',
    type: 'select',
    labelRu: 'Режим DNS Upstream',
    labelEn: 'Upstream Mode',
    dynamicDesc: () => tr('Последовательный — переключение после N сбоев; параллельный — быстрый failover за 1 сбой.', 'Sequential: switch after N fails; parallel: instant failover on 1 fail.'),
    defaultValue: 'sequential',
    options: [
      {
        value: 'sequential',
        labelRu: 'Последовательный (один активный)',
        labelEn: 'Sequential (one active at a time)',
      },
      {
        value: 'parallel',
        labelRu: 'Параллельный (быстрый failover, ≤3 с)',
        labelEn: 'Parallel (fast failover, ≤3 s)',
      },
    ],
  },
  {
    uciKey: 'dns_server',
    storeKey: 'dns_servers',
    type: 'multiselect',
    allowCustom: true,
    inlineDynamicMs: true,
    labelRu: 'DNS-серверы',
    labelEn: 'DNS Servers',
    dynamicDesc: () => tr('Основные резолверы. Несколько серверов дают failover по таймауту.', 'Main resolvers. Multiple entries enable timeout failover.'),
    placeholder: 'https://dns.google/dns-query',
    dynamicChoices: (ctx) => {
      const proto = (ctx.dnsType || 'doh').toLowerCase();
      return choicesFromRecord(
        DNS_SERVER_CHOICES_BY_PROTOCOL[proto] ?? DNS_SERVER_CHOICES_BY_PROTOCOL.udp,
      );
    },
    dynlistClassName: (ctx) =>
      ctx.dnsSpeedEnabled ? 'tachyon-dns-speed-enabled' : undefined,
    dynamicOutsideRight: (ctx) => ctx.dnsSpeedPill,
    validate: (value) => validateDnsServerList(value, true),
  },
  {
    uciKey: 'bootstrap_dns_server',
    storeKey: 'bootstrap_dns_servers',
    type: 'multiselect',
    allowCustom: true,
    inlineDynamicMs: true,
    labelRu: 'Bootstrap DNS-серверы',
    labelEn: 'Bootstrap DNS Servers',
    dynamicDesc: () => tr('DNS для разрешения адресов самих апстрим DNS и прокси.', 'Resolves hostnames of upstream DNS and proxy servers.'),
    placeholder: '77.88.8.8',
    choices: Object.entries(BOOTSTRAP_DNS_CHOICES).map(([value, label]) => ({
      value,
      labelRu: label,
      labelEn: label,
    })),
    dynlistClassName: (ctx) =>
      ctx.dnsSpeedEnabled ? 'tachyon-dns-speed-enabled' : undefined,
    dynamicOutsideRight: (ctx) => ctx.dnsSpeedPill,
    validate: (value) => validateDnsServerList(value, true),
  },
  {
    uciKey: 'dns_fallback_server',
    storeKey: 'dns_fallback_servers',
    type: 'multiselect',
    allowCustom: true,
    inlineDynamicMs: true,
    labelRu: 'Резервные DNS серверы',
    labelEn: 'Fallback DNS Servers',
    dynamicDesc: () => tr('Резервные UDP DNS при отказе всех основных.', 'Plain-UDP fallback when all primary DNS fail.'),
    placeholder: '1.1.1.1',
    choices: Object.entries(BOOTSTRAP_DNS_CHOICES).map(([value, label]) => ({
      value,
      labelRu: label,
      labelEn: label,
    })),
    dynlistClassName: () => 'tachyon-dns-speed-enabled',
    dynamicOutsideRight: (ctx) => ctx.dnsSpeedPill,
    validate: (value) => validateFallbackDnsValue(value),
  },
  {
    uciKey: 'fallback_wan_main',
    type: 'switch',
    labelRu: 'Резервный WAN DNS для основного DNS',
    labelEn: 'Enable WAN DNS Fallback for Main DNS',
    dynamicDesc: () => tr('После 3 сбоев Main DNS — переход на открытый WAN DNS.', 'After 3 Main DNS failures, fall back to plaintext ISP DNS.'),
    defaultValue: false,
  },
  {
    uciKey: 'fallback_wan_bootstrap',
    type: 'switch',
    labelRu: 'Резервный WAN DNS для Bootstrap DNS',
    labelEn: 'Enable WAN DNS Fallback for Bootstrap DNS',
    dynamicDesc: () => tr('После 3 сбоев Bootstrap — переход на открытый WAN DNS.', 'After 3 Bootstrap failures, fall back to plaintext ISP DNS.'),
    defaultValue: false,
  },
  {
    uciKey: 'dns_check_interval',
    type: 'text',
    labelRu: 'Интервал проверки DNS',
    labelEn: 'DNS Check Interval',
    dynamicDesc: () => tr('Период проверки активных DNS (напр. 30s, 1m).', 'Active DNS check interval (e.g. 30s, 1m).'),
    placeholder: '30s',
    depends: hasMultipleDnsServers,
    validate: validateDuration(true),
  },
  {
    uciKey: 'dns_recovery_check_interval',
    type: 'text',
    labelRu: 'Проверка DNS с более высоким приоритетом',
    labelEn: 'Higher-priority DNS Check',
    dynamicDesc: () => tr('Период проверки восстановления приоритетного DNS.', 'Higher-priority DNS recovery check interval.'),
    placeholder: '60s',
    depends: hasMultipleDnsServers,
    validate: validateDuration(true),
  },
  {
    uciKey: 'dns_check_timeout',
    type: 'text',
    labelRu: 'Таймаут недоступности DNS',
    labelEn: 'DNS Unavailability Timeout',
    dynamicDesc: () => tr('Таймаут ответа example.com при проверке DNS.', 'Timeout waiting for example.com DNS probe.'),
    placeholder: '2s',
    depends: hasMultipleDnsServers,
    validate: validateDuration(true),
  },
  {
    uciKey: 'dns_failure_threshold',
    type: 'number',
    labelRu: 'Ошибок DNS до переключения',
    labelEn: 'DNS Failures Before Switching',
    dynamicDesc: () => tr('Неудачных проверок подряд до переключения.', 'Consecutive failures before switching.'),
    defaultValue: 3,
    min: 1,
    max: 10,
    depends: hasMultipleDnsServers,
    validate: validateRange(1, 10, true),
  },
  {
    uciKey: 'dns_recovery_threshold',
    type: 'number',
    labelRu: 'Успешных проверок DNS до восстановления',
    labelEn: 'DNS Successful Checks Before Recovery',
    dynamicDesc: () => tr('Успешных проверок подряд до возврата.', 'Consecutive successes before recovery.'),
    defaultValue: 3,
    min: 1,
    max: 10,
    depends: hasMultipleDnsServers,
    validate: validateRange(1, 10, true),
  },
  {
    uciKey: 'dns_rewrite_ttl',
    type: 'number',
    labelRu: 'TTL DNS-записей',
    labelEn: 'DNS Rewrite TTL',
    dynamicDesc: () => tr('TTL кэша записей в секундах (по умолчанию 60).', 'Cache TTL in seconds (default 60).'),
    defaultValue: 60,
    min: 0,
    validate: (value) => {
      const text = String(value ?? '').trim();
      if (!text) return tr('Значение TTL не может быть пустым', 'TTL value cannot be empty');
      const num = Number(text);
      if (!Number.isFinite(num) || num < 0) {
        return tr('TTL должен быть неотрицательным числом', 'TTL must be a non-negative number');
      }
      return true;
    },
  },
  {
    uciKey: 'dns_turbo_cache',
    type: 'switch',
    labelRu: 'Быстрый DNS-кэш',
    labelEn: 'DNS Turbo Cache',
    dynamicDesc: () => tr('Кэш FakeIP между перезагрузками и прогрев популярных доменов.', 'Persist FakeIP cache and pre-resolve popular domains.'),
    defaultValue: false,
  },
  {
    uciKey: 'dns_local_cache',
    type: 'switch',
    hideOnEntware: true,
    labelRu: 'Локальный кэш DNS',
    labelEn: 'Local DNS Cache',
    dynamicDesc: () => tr('Вместительный локальный кэш dnsmasq.', 'High-capacity local dnsmasq DNS cache.'),
    defaultValue: false,
  },
  {
    uciKey: 'dns_cache_size',
    type: 'number',
    hideOnEntware: true,
    labelRu: 'Размер DNS-кэша (записей)',
    labelEn: 'DNS Cache Size (entries)',
    dynamicDesc: (ctx) => {
      const size = Number(ctx.dnsCacheSize ?? 10000);
      const safeSize = Number.isFinite(size) && size >= 0 ? size : 10000;
      const mb = ((safeSize * 120) / (1024 * 1024)).toFixed(1);
      return tr(
        `Максимум записей в кэше dnsmasq (~${mb} МБ, выделяется динамически по мере заполнения). Для роутеров с 64 МБ RAM рекомендуется 2500–5000.`,
        `Maximum entries in dnsmasq cache (~${mb} MB, allocated dynamically as entries fill). Recommended: 2500–5000 on 64 MB devices.`,
      );
    },
    defaultValue: 10000,
    placeholder: '10000',
    min: 0,
    depends: (values) => isTruthy(values.dns_local_cache),
    validate: validateMin(0, true),
  },
  {
    uciKey: 'entware_dns_mode',
    type: 'select',
    entwareOnly: true,
    labelRu: 'Режим перехвата DNS (Entware)',
    labelEn: 'Entware DNS Interception Mode',
    dynamicDesc: () => tr('redirect — iptables без отключения штатного DNS; override — порт 53.', 'redirect — iptables keeping router DNS; override — port 53.'),
    defaultValue: 'redirect',
    dynamicOptions: (ctx) => {
      const selectedPolicies =
        Boolean(ctx.isKeenetic) && ctx.keeneticPolicyMode === 'selected';
      return [
        {
          value: 'redirect',
          label: tr(
            'redirect — перехват через iptables (без отключения штатного DNS)',
            'redirect — iptables redirect (keeps router DNS)',
          ),
        },
        {
          value: 'override',
          label: tr(
            'override — прямой перехват на порту 53',
            'override — bind directly on port 53',
          ),
          disabled: selectedPolicies,
        },
      ];
    },
  },
  {
    uciKey: 'entware_dns_port',
    type: 'number',
    entwareOnly: true,
    labelRu: 'Локальный порт DNS (Entware)',
    labelEn: 'Entware Local DNS Port',
    dynamicDesc: () => tr('Порт DNS в режиме redirect (по умолчанию 1053).', 'Local DNS port in redirect mode (default 1053).'),
    defaultValue: 1053,
    placeholder: '1053',
    min: 1,
    max: 65535,
    validate: validatePort(true),
  },
  {
    uciKey: '_keenetic_rci_token',
    type: 'custom',
    keeneticOnly: true,
    labelRu: 'Токен доступа Keenetic (RCI)',
    labelEn: 'Keenetic Access Token (RCI)',
    dynamicDesc: () => tr('Токен API Keenetic для source_policies (0600, без вывода).', 'Keenetic API token for source_policies (0600, write-only).'),
  },
  {
    uciKey: 'dns_strategy',
    type: 'select',
    labelRu: 'Приоритет DNS (IPv4 / IPv6)',
    labelEn: 'DNS IPv4 / IPv6 Priority',
    dynamicDesc: () => tr('Приоритет запросов A (IPv4) и AAAA (IPv6).', 'Priority between A (IPv4) and AAAA (IPv6) queries.'),
    defaultValue: 'prefer_ipv4',
    options: [
      { value: 'prefer_ipv4', labelRu: 'Приоритет IPv4', labelEn: 'Prefer IPv4' },
      { value: 'prefer_ipv6', labelRu: 'Приоритет IPv6', labelEn: 'Prefer IPv6' },
      { value: 'ipv4_only', labelRu: 'Только DNS IPv4 (A)', labelEn: 'IPv4 only (A)' },
      { value: 'ipv6_only', labelRu: 'Только DNS IPv6 (AAAA)', labelEn: 'IPv6 only (AAAA)' },
    ],
    depends: (values) => asText(values.ipv6_mode, 'auto') !== 'off',
  },
  {
    uciKey: '_dns_strategy_ipv4_locked',
    type: 'custom',
    labelRu: 'Приоритет DNS (IPv4 / IPv6)',
    labelEn: 'DNS IPv4 / IPv6 Priority',
    dynamicDesc: () => tr('Фиксировано на IPv4 (A) в режиме «Только IPv4».', 'Locked to IPv4 (A) while IPv6 mode is off.'),
    depends: (values) => asText(values.ipv6_mode, 'auto') === 'off',
  },
  {
    uciKey: 'fakeip_enabled',
    type: 'switch',
    labelRu: 'Включить FakeIP',
    labelEn: 'Enable FakeIP',
    dynamicDesc: () => tr('Виртуальные IP для быстрой маршрутизации доменов.', 'Virtual IPs for fast domain routing.'),
    defaultValue: true,
  },
  {
    uciKey: 'fakeip_inet4_range',
    type: 'text',
    labelRu: 'Диапазон FakeIP IPv4 (CIDR)',
    labelEn: 'FakeIP IPv4 Range (CIDR)',
    dynamicDesc: () => tr('CIDR IPv4 FakeIP (без пересечения с TUN IPv4).', 'FakeIP IPv4 CIDR (must not overlap TUN IPv4).'),
    defaultValue: '198.18.0.0/15',
    placeholder: '198.18.0.0/15',
    depends: (values) => isTruthy(values.fakeip_enabled),
    validate: validateCidrNoOverlap(
      4,
      'tun_inet4',
      '172.19.0.1/30',
      'Диапазон FakeIP IPv4 пересекается с адресом TUN IPv4',
      'FakeIP IPv4 range overlaps with TUN IPv4 address',
    ),
  },
  {
    uciKey: 'fakeip_inet6_range',
    type: 'text',
    labelRu: 'Диапазон FakeIP IPv6 (CIDR)',
    labelEn: 'FakeIP IPv6 Range (CIDR)',
    dynamicDesc: () => tr('CIDR IPv6 FakeIP (без пересечения с TUN IPv6).', 'FakeIP IPv6 CIDR (must not overlap TUN IPv6).'),
    defaultValue: '2001:2::/48',
    placeholder: '2001:2::/48',
    depends: (values) => isTruthy(values.fakeip_enabled),
    validate: validateCidrNoOverlap(
      6,
      'tun_inet6',
      'fdfe:dcba:9876::1/126',
      'Диапазон FakeIP IPv6 пересекается с адресом TUN IPv6',
      'FakeIP IPv6 range overlaps with TUN IPv6 address',
    ),
  },
  {
    uciKey: 'fakeip_exclude',
    type: 'dynlist',
    labelRu: 'Исключения FakeIP (домены / подсети)',
    labelEn: 'FakeIP Exclude (Domains / Subnets)',
    dynamicDesc: () => tr('Домены и подсети без FakeIP.', 'Domains/CIDRs excluded from FakeIP.'),
    placeholder: 'example.com, 192.168.0.0/16, fe80::/10',
    depends: (values) => isTruthy(values.fakeip_enabled),
    validate: (value) => validateFakeipExcludeValue(value),
  },
  {
    uciKey: 'dns_fastest_ip',
    type: 'switch',
    labelRu: 'Выбирать быстрейший IP (dns.fastest_ip)',
    labelEn: 'Prefer Fastest IP (dns.fastest_ip)',
    dynamicDesc: () => tr('Проверка TCP:443 (~200 мс) для выбора живого CDN IP.', 'TCP:443 probe (~200 ms) to prefer fastest reachable IP.'),
    defaultValue: false,
  },
  {
    uciKey: 'dns_fastest_ip_timeout_ms',
    type: 'number',
    labelRu: 'Таймаут пробы быстрейшего IP (мс)',
    labelEn: 'Fastest IP Probe Timeout (ms)',
    defaultValue: 200,
    min: 50,
    max: 5000,
    depends: (values) => isTruthy(values.dns_fastest_ip),
    validate: validateRange(50, 5000, true),
  },
  {
    uciKey: 'dns_reverse_mapping',
    type: 'switch',
    labelRu: 'Обратное сопоставление DNS (dns.reverse_mapping)',
    labelEn: 'DNS Reverse Mapping (dns.reverse_mapping)',
    dynamicDesc: () => tr('Связь возвращённых IP с исходными доменами.', 'Map resolved IPs back to domain names.'),
    defaultValue: true,
  },
  {
    uciKey: 'sniff_ips_excluded',
    type: 'dynlist',
    labelRu: 'Исключённые IP для сниффера (sniff.ips_excluded)',
    labelEn: 'Sniffer Excluded IPs (sniff.ips_excluded)',
    dynamicDesc: () => tr('IP/CIDR без анализа TLS/HTTP.', 'IPs/CIDRs excluded from TLS/HTTP sniffing.'),
    placeholder: '203.0.113.10/32',
  },
  {
    uciKey: 'sniff_domains_excluded',
    type: 'dynlist',
    labelRu: 'Исключённые домены для сниффера (sniff.domains_excluded)',
    labelEn: 'Sniffer Excluded Domains (sniff.domains_excluded)',
    dynamicDesc: () => tr('Домены без подмены по сниффингу.', 'Domains excluded from sniffing overrides.'),
    placeholder: 'corp.example',
  },
  {
    uciKey: 'dns_strip_svcb_hints',
    type: 'switch',
    labelRu: 'Очищать HTTPS/SVCB-подсказки DNS',
    labelEn: 'Strip HTTPS/SVCB DNS hints',
    dynamicDesc: () => tr('Убирает ECH/ALPN из HTTPS/SVCB-ответов.', 'Strip ECH/ALPN hints from HTTPS/SVCB replies.'),
    defaultValue: true,
  },
  {
    uciKey: 'dns_desync_doh_dot',
    type: 'switch',
    labelRu: 'Пакетная оптимизация транспорта DoH / DoT',
    labelEn: 'DoH / DoT transport packet optimization',
    dynamicDesc: () => tr('Внешний DoH/DoT через фрагментацию TCP.', 'Route DoH/DoT upstream via adaptive TCP split.'),
    defaultValue: false,
  },
  {
    uciKey: 'dns_detour_enabled',
    type: 'switch',
    labelRu: 'DNS через прокси',
    labelEn: 'DNS through proxy',
    dynamicDesc: () => tr('Основные DNS-запросы через выбранную секцию.', 'Route main DNS through selected section.'),
    defaultValue: false,
  },
  {
    uciKey: 'dns_detour_section',
    type: 'select',
    labelRu: 'DNS-запросы через секцию',
    labelEn: 'DNS requests through section',
    dynamicOptions: (ctx) =>
      tunnelSectionSelectOptions(ctx, { labelRu: '— Выберите секцию —', labelEn: '— Select section —' }),
    depends: (values) => isTruthy(values.dns_detour_enabled),
    validate: (value, values) => {
      if (isTruthy(values.dns_detour_enabled) && !String(value ?? '').trim()) {
        return tr('Выберите секцию для DNS через прокси', 'Select a section for DNS through proxy');
      }
      return true;
    },
  },
  {
    uciKey: 'dns_optimistic',
    type: 'switch',
    labelRu: 'Оптимистичный DNS-кэш (optimistic)',
    labelEn: 'Optimistic DNS Cache',
    dynamicDesc: () => tr('Отдавать кэш сразу и обновлять в фоне.', 'Serve cached reply and refresh in background.'),
    defaultValue: false,
  },
  {
    uciKey: 'dns_optimistic_timeout',
    type: 'text',
    labelRu: 'Окно оптимистичного кэша (optimistic.timeout)',
    labelEn: 'Optimistic Cache Window',
    dynamicDesc: () => tr('Окно фонового обновления (напр. 1h, 24h).', 'Background refresh window (e.g. 1h, 24h).'),
    defaultValue: '24h',
    placeholder: '24h',
    depends: (values) => isTruthy(values.dns_optimistic),
    validate: validateDuration(true),
  },
  {
    uciKey: 'dns_serve_stale',
    type: 'switch',
    labelRu: 'Отдавать устаревшие записи при сбое (serve_stale)',
    labelEn: 'Serve Stale DNS on Upstream Failure',
    dynamicDesc: () => tr('Отдавать старый кэш при недоступности DNS.', 'Serve stale cache when upstreams fail.'),
    defaultValue: true,
  },
  {
    uciKey: 'dns_serve_stale_timeout',
    type: 'text',
    labelRu: 'Срок хранения устаревших записей (serve_stale.timeout)',
    labelEn: 'Serve Stale Window',
    dynamicDesc: () => tr('Макс. возраст старых записей (напр. 24h, 7d).', 'Max stale record age (e.g. 24h, 7d).'),
    defaultValue: '7d',
    placeholder: '7d',
    depends: (values) => isTruthy(values.dns_serve_stale),
    validate: validateDuration(true),
  },
  {
    uciKey: 'store_rdrc',
    type: 'switch',
    labelRu: 'Сохранять RDRC-кэш маршрутизации (store_rdrc)',
    labelEn: 'Persist RDRC Routing Cache (store_rdrc)',
    dynamicDesc: () => tr('Хранить решения доменных маршрутов в cache.db.', 'Persist domain routing cache in cache.db.'),
    defaultValue: true,
  },
  {
    uciKey: 'dns_mdns_enabled',
    type: 'switch',
    labelRu: 'Встроенный mDNS для зоны .local (dns.mdns)',
    labelEn: 'Built-in mDNS (.local)',
    dynamicDesc: () => tr('Разрешать .local через встроенный mDNS.', 'Resolve .local via built-in mDNS.'),
    defaultValue: false,
  },
  {
    uciKey: 'dns_dhcp_fallback',
    type: 'switch',
    labelRu: 'WAN DHCP резолвер по умолчанию (dns.dhcp)',
    labelEn: 'WAN DHCP DNS Resolver (dns.dhcp)',
    dynamicDesc: () => tr('Использовать DHCP DNS вместо 77.88.8.8 по умолчанию.', 'Use WAN DHCP DNS instead of hardcoded 77.88.8.8.'),
    defaultValue: true,
  },
  {
    uciKey: 'dns_response_guard',
    type: 'switch',
    labelRu: 'Проверка DNS-ответов (match_response guard)',
    labelEn: 'DNS Response Verification (match_response)',
    dynamicDesc: () => tr('Повторять запрос через удалённый DNS при заданных RCODE/IP.', 'Re-query remote DNS on matching RCODEs/IPs.'),
    defaultValue: false,
  },
  {
    uciKey: 'dns_response_spoof_rcodes',
    type: 'dynlist',
    labelRu: 'RCODE для переотправки (response_rcode)',
    labelEn: 'Trigger RCODEs',
    dynamicDesc: () => tr('Коды DNS-ответа для повторного запроса (NXDOMAIN, REFUSED, SERVFAIL).', 'Trigger RCODEs for remote retry (NXDOMAIN, REFUSED, SERVFAIL).'),
    placeholder: 'NXDOMAIN',
    depends: (values) => isTruthy(values.dns_response_guard),
  },
  {
    uciKey: 'dns_response_spoof_answers',
    type: 'dynlist',
    labelRu: 'IP/заглушки в ответе для переотправки (response_answer)',
    labelEn: 'Trigger Response Answers',
    dynamicDesc: () => tr('IP/CIDR заглушек в ответе (127.0.0.1, 0.0.0.0) для повтора через удалённый DNS.', 'Trigger answer IPs/CIDRs (127.0.0.1, 0.0.0.0) for remote DNS retry.'),
    placeholder: '127.0.0.1',
    depends: (values) => isTruthy(values.dns_response_guard),
  },
];
