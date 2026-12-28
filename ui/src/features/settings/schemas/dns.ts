import type { MultiSelectChoice } from '../../../components/SearchableMultiSelect';
import { tr } from '../../../i18n';
import {
  asText,
  isTruthy,
  sectionSelectOptions,
  validateCidrNoOverlap,
  validateDuration,
  validateMin,
  validatePort,
  validateRange,
  type SettingsFieldSpec,
} from './types';

function choicesFromRecord(map: Record<string, string>): MultiSelectChoice[] {
  return Object.entries(map).map(([value, label]) => ({ value, label }));
}

const BOOTSTRAP_DNS_CHOICES: Record<string, string> = {
  '1.1.1.1': '1.1.1.1 (Cloudflare DNS)',
  '1.0.0.1': '1.0.0.1 (Cloudflare DNS)',
  '8.8.8.8': '8.8.8.8 (Google DNS)',
  '8.8.4.4': '8.8.4.4 (Google DNS)',
  '9.9.9.9': '9.9.9.9 (Quad9 DNS)',
  '149.112.112.112': '149.112.112.112 (Quad9 DNS)',
  '94.140.14.14': '94.140.14.14 (AdGuard DNS)',
  '94.140.15.15': '94.140.15.15 (AdGuard DNS)',
  '76.76.2.0': '76.76.2.0 (Control D)',
  '194.242.2.2': '194.242.2.2 (Mullvad DNS)',
  '185.222.222.222': '185.222.222.222 (DNS.SB)',
  '86.54.11.100': '86.54.11.100 (DNS4EU)',
  '193.17.47.1': '193.17.47.1 (CZ.NIC ODVR)',
  '208.67.222.222': '208.67.222.222 (OpenDNS)',
  '223.5.5.5': '223.5.5.5 (AliDNS)',
  '77.88.8.8': '77.88.8.8 (Yandex DNS)',
  '77.88.8.1': '77.88.8.1 (Yandex DNS)',
};

export const DNS_SERVER_CHOICES_BY_PROTOCOL: Record<string, Record<string, string>> = {
  udp: {
    '1.1.1.1': '1.1.1.1 (Cloudflare)',
    '1.0.0.1': '1.0.0.1 (Cloudflare Secondary)',
    '1.1.1.2': '1.1.1.2 (Cloudflare Security)',
    '1.1.1.3': '1.1.1.3 (Cloudflare Family)',
    '8.8.8.8': '8.8.8.8 (Google)',
    '8.8.4.4': '8.8.4.4 (Google Secondary)',
    '9.9.9.9': '9.9.9.9 (Quad9 Filtered)',
    '149.112.112.112': '149.112.112.112 (Quad9 Secondary)',
    '9.9.9.10': '9.9.9.10 (Quad9 Unsecured)',
    '94.140.14.14': '94.140.14.14 (AdGuard Default)',
    '94.140.15.15': '94.140.15.15 (AdGuard Default Secondary)',
    '94.140.14.140': '94.140.14.140 (AdGuard Non-filtering)',
    '94.140.14.15': '94.140.14.15 (AdGuard Family)',
    '76.76.2.0': '76.76.2.0 (Control D Standard)',
    '76.76.2.1': '76.76.2.1 (Control D Malware)',
    '76.76.2.2': '76.76.2.2 (Control D Adblock)',
    '194.242.2.2': '194.242.2.2 (Mullvad No-Logs)',
    '194.242.2.3': '194.242.2.3 (Mullvad Adblock)',
    '194.242.2.4': '194.242.2.4 (Mullvad Extended)',
    '185.222.222.222': '185.222.222.222 (DNS.SB)',
    '86.54.11.100': '86.54.11.100 (DNS4EU Unfiltered)',
    '86.54.11.1': '86.54.11.1 (DNS4EU Protective)',
    '86.54.11.13': '86.54.11.13 (DNS4EU Adblock)',
    '86.54.11.12': '86.54.11.12 (DNS4EU Child)',
    '193.17.47.1': '193.17.47.1 (CZ.NIC ODVR)',
    '208.67.222.222': '208.67.222.222 (OpenDNS)',
    '223.5.5.5': '223.5.5.5 (AliDNS)',
    '185.228.168.9': '185.228.168.9 (CleanBrowsing Security)',
    '77.88.8.8': '77.88.8.8 (Yandex)',
    '77.88.8.1': '77.88.8.1 (Yandex Secondary)',
    '77.88.8.88': '77.88.8.88 (Yandex Safe)',
  },
  doh: {
    'https://cloudflare-dns.com/dns-query': '1.1.1.1 — cloudflare-dns.com (Cloudflare)',
    'https://security.cloudflare-dns.com/dns-query': '1.1.1.2 — security.cloudflare-dns.com (Cloudflare Security)',
    'https://family.cloudflare-dns.com/dns-query': '1.1.1.3 — family.cloudflare-dns.com (Cloudflare Family)',
    'https://dns.google/dns-query': '8.8.8.8 — dns.google (Google)',
    'https://dns.quad9.net/dns-query': '9.9.9.9 — dns.quad9.net (Quad9 Filtered)',
    'https://dns10.quad9.net/dns-query': '9.9.9.10 — dns10.quad9.net (Quad9 Unfiltered)',
    'https://dns.adguard-dns.com/dns-query': '94.140.14.14 — dns.adguard-dns.com (AdGuard Default)',
    'https://unfiltered.adguard-dns.com/dns-query': '94.140.14.140 — unfiltered.adguard-dns.com (AdGuard Non-filtering)',
    'https://family.adguard-dns.com/dns-query': '94.140.14.15 — family.adguard-dns.com (AdGuard Family)',
    'https://dns.mullvad.net/dns-query': '194.242.2.2 — dns.mullvad.net (Mullvad Base)',
    'https://adblock.dns.mullvad.net/dns-query': '194.242.2.3 — adblock.dns.mullvad.net (Mullvad Adblock)',
    'https://extended.dns.mullvad.net/dns-query': '194.242.2.4 — extended.dns.mullvad.net (Mullvad Extended)',
    'https://dns.nextdns.io/dns-query': '45.90.28.0 — dns.nextdns.io (NextDNS)',
    'https://freedns.controld.com/p0': '76.76.2.0 — freedns.controld.com/p0 (Control D Standard)',
    'https://freedns.controld.com/p1': '76.76.2.1 — freedns.controld.com/p1 (Control D Malware)',
    'https://freedns.controld.com/p2': '76.76.2.2 — freedns.controld.com/p2 (Control D Adblock)',
    'https://doh.dns.sb/dns-query': '185.222.222.222 — doh.dns.sb (DNS.SB)',
    'https://unfiltered.joindns4.eu/dns-query': '86.54.11.100 — unfiltered.joindns4.eu (DNS4EU Unfiltered)',
    'https://protective.joindns4.eu/dns-query': '86.54.11.1 — protective.joindns4.eu (DNS4EU Protective)',
    'https://noads.joindns4.eu/dns-query': '86.54.11.13 — noads.joindns4.eu (DNS4EU Adblock)',
    'https://child.joindns4.eu/dns-query': '86.54.11.12 — child.joindns4.eu (DNS4EU Child)',
    'https://dns.dns-ai.ru/dns-query': '45.15.184.29 — dns.dns-ai.ru (DNS-AI)',
    'https://odvr.nic.cz/doh': '193.17.47.1 — odvr.nic.cz/doh (CZ.NIC ODVR)',
    'https://dns.alidns.com/dns-query': '223.5.5.5 — dns.alidns.com (AliDNS)',
    'https://doh.opendns.com/dns-query': '208.67.222.222 — doh.opendns.com (OpenDNS)',
    'https://doh.cleanbrowsing.org/doh/security-filter/': '185.228.168.9 — doh.cleanbrowsing.org (CleanBrowsing Security)',
    'https://doh.cleanbrowsing.org/doh/family-filter/': '185.228.168.168 — doh.cleanbrowsing.org (CleanBrowsing Family)',
    'https://common.dot.dns.yandex.net/dns-query': '77.88.8.8 — common.dot.dns.yandex.net (Yandex)',
  },
  dot: {
    '1.1.1.1': '1.1.1.1 (Cloudflare)',
    '1.0.0.1': '1.0.0.1 (Cloudflare Secondary)',
    'security.cloudflare-dns.com': '1.1.1.2 — security.cloudflare-dns.com (Cloudflare Security)',
    'family.cloudflare-dns.com': '1.1.1.3 — family.cloudflare-dns.com (Cloudflare Family)',
    'dns.google': '8.8.8.8 — dns.google (Google)',
    'dns.quad9.net': '9.9.9.9 — dns.quad9.net (Quad9 Filtered)',
    'dns10.quad9.net': '9.9.9.10 — dns10.quad9.net (Quad9 Unfiltered)',
    'dns.adguard-dns.com': '94.140.14.14 — dns.adguard-dns.com (AdGuard Default)',
    'unfiltered.adguard-dns.com': '94.140.14.140 — unfiltered.adguard-dns.com (AdGuard Non-filtering)',
    'family.adguard-dns.com': '94.140.14.15 — family.adguard-dns.com (AdGuard Family)',
    'dns.mullvad.net': '194.242.2.2 — dns.mullvad.net (Mullvad Base)',
    'adblock.dns.mullvad.net': '194.242.2.3 — adblock.dns.mullvad.net (Mullvad Adblock)',
    'extended.dns.mullvad.net': '194.242.2.4 — extended.dns.mullvad.net (Mullvad Extended)',
    'dns.nextdns.io': '45.90.28.0 — dns.nextdns.io (NextDNS)',
    'p0.freedns.controld.com': '76.76.2.0 — p0.freedns.controld.com (Control D Standard)',
    'p1.freedns.controld.com': '76.76.2.1 — p1.freedns.controld.com (Control D Malware)',
    'p2.freedns.controld.com': '76.76.2.2 — p2.freedns.controld.com (Control D Adblock)',
    'dot.sb': '185.222.222.222 — dot.sb (DNS.SB)',
    'unfiltered.joindns4.eu': '86.54.11.100 — unfiltered.joindns4.eu (DNS4EU Unfiltered)',
    'protective.joindns4.eu': '86.54.11.1 — protective.joindns4.eu (DNS4EU Protective)',
    'noads.joindns4.eu': '86.54.11.13 — noads.joindns4.eu (DNS4EU Adblock)',
    'child.joindns4.eu': '86.54.11.12 — child.joindns4.eu (DNS4EU Child)',
    'dns.dns-ai.ru': '45.15.184.29 — dns.dns-ai.ru (DNS-AI)',
    'odvr.nic.cz': '193.17.47.1 — odvr.nic.cz (CZ.NIC ODVR)',
    'dns.alidns.com': '223.5.5.5 — dns.alidns.com (AliDNS)',
    'security-filter-dns.cleanbrowsing.org': '185.228.168.9 — security-filter-dns.cleanbrowsing.org (CleanBrowsing Security)',
    'family-filter-dns.cleanbrowsing.org': '185.228.168.168 — family-filter-dns.cleanbrowsing.org (CleanBrowsing Family)',
    'common.dot.dns.yandex.net': '77.88.8.8 — common.dot.dns.yandex.net (Yandex)',
    'safe.dot.dns.yandex.net': '77.88.8.88 — safe.dot.dns.yandex.net (Yandex Safe)',
  },
  doq: {
    '1.1.1.1:784': '1.1.1.1:784 (Cloudflare)',
    '1.0.0.1:784': '1.0.0.1:784 (Cloudflare Secondary)',
    'dns.google:784': '8.8.8.8 — dns.google:784 (Google)',
    'dns.adguard-dns.com:785': '94.140.14.14 — dns.adguard-dns.com:785 (AdGuard Default)',
    'unfiltered.adguard-dns.com:785': '94.140.14.140 — unfiltered.adguard-dns.com:785 (AdGuard Non-filtering)',
    'dns.mullvad.net:784': '194.242.2.2 — dns.mullvad.net:784 (Mullvad Base)',
    'adblock.dns.mullvad.net:784': '194.242.2.3 — adblock.dns.mullvad.net:784 (Mullvad Adblock)',
    'dns.nextdns.io:784': '45.90.28.0 — dns.nextdns.io:784 (NextDNS)',
    'p0.freedns.controld.com:853': '76.76.2.0 — p0.freedns.controld.com:853 (Control D Standard)',
    'p2.freedns.controld.com:853': '76.76.2.2 — p2.freedns.controld.com:853 (Control D Adblock)',
    'dns.dns-ai.ru:853': '45.15.184.29 — dns.dns-ai.ru:853 (DNS-AI)',
    'doq.ffmuc.net:853': 'doq.ffmuc.net:853 (FFMUC Germany)',
  },
};

function validateFallbackDnsEntry(entry: string): true | string {
  const normalized = entry.trim();
  if (!normalized) return true;
  if (normalized.includes('://')) {
    return tr(
      'Резервный DNS должен быть обычным UDP (IP или домен). URL DoH/DoT здесь не поддерживаются.',
      'Fallback DNS servers must be plain UDP (IP or hostname). DoH/DoT URLs are not allowed here.',
    );
  }
  if (normalized.includes('/')) {
    return tr(
      'Резервный DNS должен быть обычным UDP (IP или домен). Пути DoH (например domain/path) не поддерживаются.',
      'Fallback DNS servers must be plain UDP (IP or hostname). Path-style DoH (e.g. domain/path) is not allowed here.',
    );
  }
  if (/\s/.test(normalized)) {
    return tr(
      'Адрес DNS не должен содержать пробелы.',
      'DNS server address must not contain spaces.',
    );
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

export const DNS_SCHEMA: readonly SettingsFieldSpec[] = [
  {
    uciKey: '_dns_benchmark_btn',
    type: 'custom',
    labelRu: 'Автоподбор и бенчмарк DNS',
    labelEn: 'DNS Auto-Tuner & Benchmark',
    descRu:
      'Проверка задержки, потерь и доступности популярных DNS-серверов (UDP/DoH) с этого роутера с возможностью применить оптимальный набор.',
    descEn:
      'Benchmark latency, packet loss, and reachability of popular DNS servers (UDP/DoH) from this router and apply the optimal configuration.',
  },
  {
    uciKey: '_dns_speed_test',
    type: 'custom',
    labelRu: 'Проверка скорости DNS',
    labelEn: 'DNS speed test',
    descRu:
      'Проверка выбранных Main, Bootstrap и Fallback DNS-серверов с этого роутера без изменения настроек. Нажмите на значение пинга для деталей.',
    descEn:
      'Test the selected Main, Bootstrap, and Fallback DNS servers from this router without changing settings. Click a ping value for details.',
  },
  {
    uciKey: 'dns_type',
    type: 'select',
    labelRu: 'Тип протокола DNS',
    labelEn: 'DNS Protocol Type',
    descRu: 'Выберите протокол DNS для основных серверов.',
    descEn: 'Select DNS protocol to use for main servers.',
    defaultValue: 'udp',
    options: [
      { value: 'doh', labelRu: 'DNS через HTTPS (DoH)', labelEn: 'DNS over HTTPS (DoH)' },
      { value: 'dot', labelRu: 'DNS over TLS (DoT)', labelEn: 'DNS over TLS (DoT)' },
      { value: 'doq', labelRu: 'DNS over QUIC (DoQ)', labelEn: 'DNS over QUIC (DoQ)' },
      { value: 'udp', labelRu: 'UDP (незашифрованный DNS)', labelEn: 'UDP (Unencrypted DNS)' },
    ],
  },
  {
    uciKey: 'dns_upstream_mode',
    type: 'select',
    labelRu: 'Режим DNS Upstream',
    labelEn: 'Upstream Mode',
    descRu:
      'Последовательный: переключение на следующий сервер после N ошибок. Параллельный: быстрое переключение за секунды (1 ошибка = переход), удобно при нестабильных DoH/DoT каналах.',
    descEn:
      'Sequential: failover to the next server after N failures. Parallel: fast failover in seconds (1 failure = switch), useful on unstable DoH/DoT paths.',
    defaultValue: 'sequential',
    options: [
      {
        value: 'sequential',
        labelRu: 'Последовательный (один активный)',
        labelEn: 'Sequential (one active at a time)',
      },
      {
        value: 'parallel',
        labelRu: 'Параллельный (быстрый переход, ≤3 с)',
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
    descRu:
      'Основные серверы разрешения имён. При указании нескольких адресов таймаут переключает запросы на резервный.',
    descEn:
      'Main DNS servers. If multiple servers are selected, a timeout switches to a backup.',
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
  },
  {
    uciKey: 'bootstrap_dns_server',
    storeKey: 'bootstrap_dns_servers',
    type: 'multiselect',
    allowCustom: true,
    inlineDynamicMs: true,
    labelRu: 'Bootstrap DNS-серверы',
    labelEn: 'Bootstrap DNS Servers',
    descRu:
      'Серверы для получения IP-адресов самих апстрим DNS и прокси. При указании нескольких адресов переключение выполняется автоматически.',
    descEn:
      'DNS servers used to obtain IP addresses for upstream DNS and proxies. If multiple servers are selected, a timeout switches to a backup.',
    placeholder: '77.88.8.8',
    choices: Object.entries(BOOTSTRAP_DNS_CHOICES).map(([value, label]) => ({
      value,
      labelRu: label,
      labelEn: label,
    })),
    dynlistClassName: (ctx) =>
      ctx.dnsSpeedEnabled ? 'tachyon-dns-speed-enabled' : undefined,
    dynamicOutsideRight: (ctx) => ctx.dnsSpeedPill,
  },
  {
    uciKey: 'dns_fallback_server',
    storeKey: 'dns_fallback_servers',
    type: 'multiselect',
    allowCustom: true,
    inlineDynamicMs: true,
    labelRu: 'Резервные DNS серверы',
    labelEn: 'Fallback DNS Servers',
    descRu:
      'Обычные UDP DNS-серверы, используемые как последний резерв, если все основные недоступны (например: 1.1.1.1, 8.8.8.8).',
    descEn:
      'Plain-UDP DNS servers used as a last resort when all primary DNS fail (e.g. 1.1.1.1, 8.8.8.8).',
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
    descRu:
      'Если все основные DNS не отвечают 3 раза подряд, запросы уйдут на DNS провайдера без шифрования. Используйте только как крайний резерв.',
    descEn:
      "If all Main DNS fail 3 times, queries will be sent to your ISP's DNS in plaintext. Only use as a last resort.",
    defaultValue: false,
  },
  {
    uciKey: 'fallback_wan_bootstrap',
    type: 'switch',
    labelRu: 'Резервный WAN DNS для Bootstrap DNS',
    labelEn: 'Enable WAN DNS Fallback for Bootstrap DNS',
    descRu:
      'Если все Bootstrap DNS не отвечают 3 раза подряд, запросы уйдут на DNS провайдера без шифрования.',
    descEn:
      "If all Bootstrap DNS fail 3 times, queries will be sent to your ISP's DNS in plaintext.",
    defaultValue: false,
  },
  {
    uciKey: 'dns_check_interval',
    type: 'text',
    labelRu: 'Интервал проверки DNS',
    labelEn: 'DNS Check Interval',
    descRu: 'Как часто проверять активные DNS-серверы (например: 30s, 1m).',
    descEn: 'How often to check the active DNS servers (e.g. 30s, 1m).',
    placeholder: '30s',
    validate: validateDuration(true),
  },
  {
    uciKey: 'dns_recovery_check_interval',
    type: 'text',
    labelRu: 'Проверка DNS с более высоким приоритетом',
    labelEn: 'Higher-priority DNS Check',
    descRu:
      'Как часто проверять, восстановился ли более приоритетный DNS-сервер.',
    descEn:
      'How often to check whether a higher-priority DNS server has recovered.',
    placeholder: '60s',
    validate: validateDuration(true),
  },
  {
    uciKey: 'dns_check_timeout',
    type: 'text',
    labelRu: 'Таймаут недоступности DNS',
    labelEn: 'DNS Unavailability Timeout',
    descRu:
      'Максимальное время ожидания ответа example.com при проверке состояния DNS.',
    descEn:
      'Maximum time to wait for example.com to resolve during a DNS health check.',
    placeholder: '5s',
    validate: validateDuration(true),
  },
  {
    uciKey: 'dns_failure_threshold',
    type: 'number',
    labelRu: 'Ошибок DNS до переключения',
    labelEn: 'DNS Failures Before Switching',
    descRu: 'Число подряд идущих неудачных проверок до смены DNS-сервера.',
    descEn: 'Number of consecutive failed checks required before switching DNS servers.',
    defaultValue: 3,
    min: 1,
    max: 10,
    validate: validateRange(1, 10, true),
  },
  {
    uciKey: 'dns_recovery_threshold',
    type: 'number',
    labelRu: 'Успешных проверок DNS до восстановления',
    labelEn: 'DNS Successful Checks Before Recovery',
    descRu:
      'Число подряд идущих успешных проверок до возврата на более приоритетный DNS-сервер.',
    descEn:
      'Number of consecutive successful checks required before returning to a higher-priority DNS server.',
    defaultValue: 3,
    min: 1,
    max: 10,
    validate: validateRange(1, 10, true),
  },
  {
    uciKey: 'dns_rewrite_ttl',
    type: 'number',
    labelRu: 'TTL DNS-записей',
    labelEn: 'DNS Rewrite TTL',
    descRu: 'Время кэширования DNS-записей в секундах (по умолчанию: 60).',
    descEn: 'Time in seconds for DNS record caching (default: 60).',
    defaultValue: 60,
    min: 0,
    validate: validateMin(0, true),
  },
  {
    uciKey: 'dns_turbo_cache',
    type: 'switch',
    labelRu: 'Быстрый DNS-кэш',
    labelEn: 'DNS Turbo Cache',
    descRu:
      'Сохраняет кэш FakeIP между перезагрузками и заранее разрешает популярные домены при старте для мгновенного отклика.',
    descEn:
      'Keeps FakeIP cache persistent across reboots and pre-resolves popular domains on startup for low first-visit latency.',
    defaultValue: false,
  },
  {
    uciKey: 'dns_local_cache',
    type: 'switch',
    labelRu: 'Локальный кэш DNS',
    labelEn: 'Local DNS Cache',
    descRu:
      'Включает вместительный локальный кэш в dnsmasq для ускорения ответов и сглаживания кратких перезапусков.',
    descEn:
      'Enables high-capacity local DNS caching in dnsmasq to accelerate DNS queries and smooth transient restarts.',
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
    descRu:
      'redirect — перехват DNS-запросов LAN через iptables без отключения штатного DNS роутера; override — прямой перехват на порту 53.',
    descEn:
      'redirect — intercepts LAN DNS queries via iptables without disabling the router built-in DNS; override — binds directly on port 53.',
    defaultValue: 'redirect',
    options: [
      {
        value: 'redirect',
        labelRu: 'redirect — перехват через iptables (без отключения штатного DNS)',
        labelEn: 'redirect — iptables redirect (keeps router DNS)',
      },
      {
        value: 'override',
        labelRu: 'override — прямой перехват на порту 53',
        labelEn: 'override — bind directly on port 53',
      },
    ],
  },
  {
    uciKey: 'entware_dns_port',
    type: 'number',
    entwareOnly: true,
    labelRu: 'Локальный порт DNS (Entware)',
    labelEn: 'Entware Local DNS Port',
    descRu:
      'Порт, на котором ядро принимает перенаправленные DNS-запросы в режиме redirect (по умолчанию: 1053, диапазон 1..65535).',
    descEn:
      'Port where Tachyon Core receives redirected DNS queries in redirect mode (default: 1053, range 1..65535).',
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
    descRu:
      'Токен для доступа к API Keenetic. Требуется для получения списка source_policies. Хранится в файле на устройстве (600) и никогда не отображается обратно.',
    descEn:
      'Token for the Keenetic API. Required to fetch source_policies. Stored on device (0600) and never echoed back.',
  },
  {
    uciKey: 'dns_strategy',
    type: 'select',
    labelRu: 'Приоритет DNS (IPv4 / IPv6)',
    labelEn: 'DNS IPv4 / IPv6 Priority',
    descRu:
      'Определяет приоритет DNS-запросов A (IPv4) и AAAA (IPv6). В режиме «Только IPv4» всегда используется только IPv4 (A).',
    descEn:
      'Controls DNS resolution priority between A (IPv4) and AAAA (IPv6) records. In IPv4 Only mode, IPv4-only DNS (A) is always enforced.',
    defaultValue: 'prefer_ipv4',
    options: [
      { value: 'prefer_ipv4', labelRu: 'Приоритет IPv4', labelEn: 'Prefer IPv4' },
      { value: 'prefer_ipv6', labelRu: 'Приоритет IPv6', labelEn: 'Prefer IPv6' },
      { value: 'ipv4_only', labelRu: 'Только DNS IPv4 (A)', labelEn: 'IPv4 Only (A)' },
      { value: 'ipv6_only', labelRu: 'Только DNS IPv6 (AAAA)', labelEn: 'IPv6 Only (AAAA)' },
    ],
    depends: (values) => asText(values.ipv6_mode, 'auto') !== 'off',
  },
  {
    uciKey: '_dns_strategy_ipv4_locked',
    type: 'custom',
    labelRu: 'Приоритет DNS (IPv4 / IPv6)',
    labelEn: 'DNS IPv4 / IPv6 Priority',
    descRu:
      'Пока выбран режим IPv6 «Только IPv4 (без IPv6 на устройствах)», ядро всегда использует только IPv4-резолв (A).',
    descEn:
      'While IPv6 mode is set to IPv4 Only (no IPv6 on LAN devices), the core always enforces IPv4-only DNS (A).',
    depends: (values) => asText(values.ipv6_mode, 'auto') === 'off',
  },
  {
    uciKey: 'fakeip_enabled',
    type: 'switch',
    labelRu: 'Включить FakeIP',
    labelEn: 'Enable FakeIP',
    descRu:
      'Выдаёт виртуальные IPv4/IPv6 адреса доменам для быстрой маршрутизации без задержки внешнего DNS. Выключение переводит DNS на прямой резолв.',
    descEn:
      'Assigns virtual IPv4/IPv6 addresses to domains for fast routing without waiting on external DNS. Disabling falls back to direct DNS resolution.',
    defaultValue: true,
  },
  {
    uciKey: 'fakeip_inet4_range',
    type: 'text',
    labelRu: 'Диапазон FakeIP IPv4 (CIDR)',
    labelEn: 'FakeIP IPv4 Range (CIDR)',
    descRu:
      'Подсеть IPv4 для виртуальных FakeIP-ответов (по умолчанию: 198.18.0.0/15). Не должна пересекаться с подсетью TUN IPv4.',
    descEn:
      'IPv4 CIDR range reserved for FakeIP responses (default: 198.18.0.0/15). Must not overlap with the TUN IPv4 subnet.',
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
    descRu:
      'Подсеть IPv6 для виртуальных FakeIP-ответов (по умолчанию: 2001:2::/48). Не должна пересекаться с подсетью TUN IPv6.',
    descEn:
      'IPv6 CIDR range reserved for FakeIP responses (default: 2001:2::/48). Must not overlap with the TUN IPv6 subnet.',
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
    descRu:
      'Домены и подсети (IPv4/IPv6), для которых не выдаются адреса FakeIP (например: lan, 192.168.0.0/16, fe80::/10).',
    descEn:
      'Domains or IPv4/IPv6 CIDRs excluded from FakeIP resolution (e.g. lan, 192.168.0.0/16, fe80::/10).',
    placeholder: 'example.com, 192.168.0.0/16, fe80::/10',
    depends: (values) => isTruthy(values.fakeip_enabled),
  },
  {
    uciKey: 'dns_fastest_ip',
    type: 'switch',
    labelRu: 'Выбирать быстрейший IP (dns.fastest_ip)',
    labelEn: 'Prefer Fastest IP (dns.fastest_ip)',
    descRu:
      'Проверяет доступность возвращённых DNS-адресов по TCP:443 (~200 мс) и ставит первый живой узел в начало списка, снижая подвисания на недоступных CDN-узлах.',
    descEn:
      'Probes resolved IPs over TCP:443 (~200 ms) and prioritizes the fastest reachable address, preventing hangs on unreachable CDN nodes.',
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
    descRu:
      'Сохраняет соответствие между возвращёнными IP-адресами и исходными доменными именами для точной маршрутизации по доменам.',
    descEn:
      'Keeps a mapping between resolved IP addresses and original domain names for accurate domain-based routing.',
    defaultValue: true,
  },
  {
    uciKey: 'sniff_ips_excluded',
    type: 'dynlist',
    labelRu: 'Исключённые IP для сниффера (sniff.ips_excluded)',
    labelEn: 'Sniffer Excluded IPs (sniff.ips_excluded)',
    descRu:
      'IP-адреса или подсети CIDR (например 203.0.113.10/32), для которых пропускается анализ заголовков TLS/HTTP.',
    descEn:
      'IP addresses or CIDRs (e.g. 203.0.113.10/32) excluded from TLS/HTTP protocol sniffing.',
    placeholder: '203.0.113.10/32',
  },
  {
    uciKey: 'sniff_domains_excluded',
    type: 'dynlist',
    labelRu: 'Исключённые домены для сниффера (sniff.domains_excluded)',
    labelEn: 'Sniffer Excluded Domains (sniff.domains_excluded)',
    descRu:
      'Домены (например corp.example), для которых не выполняется подмена адреса по результатам сниффинга.',
    descEn:
      'Domains (e.g. corp.example) excluded from protocol sniffing domain overrides.',
    placeholder: 'corp.example',
  },
  {
    uciKey: 'dns_strip_svcb_hints',
    type: 'switch',
    labelRu: 'Очищать HTTPS/SVCB-подсказки DNS',
    labelEn: 'Strip HTTPS/SVCB DNS hints',
    descRu:
      'Подавляет ECH/ALPN-подсказки в ответах HTTPS и SVCB, чтобы клиенты не переключались на альтернативные QUIC/ECH-адреса.',
    descEn:
      'Suppresses ECH/ALPN hints in HTTPS and SVCB DNS responses so clients do not negotiate alternate QUIC/ECH endpoints.',
    defaultValue: true,
  },
  {
    uciKey: 'dns_desync_doh_dot',
    type: 'switch',
    labelRu: 'Пакетная оптимизация транспорта DoH / DoT',
    labelEn: 'DoH / DoT transport packet optimization',
    descRu:
      'Направляет внешние DoH/DoT-запросы через исходящий канал с адаптивной фрагментацией TCP вместо прямого WAN.',
    descEn:
      'Routes remote DoH and DoT upstream queries through the adaptive TCP fragmentation outbound instead of direct WAN.',
    defaultValue: false,
  },
  {
    uciKey: 'dns_detour_enabled',
    type: 'switch',
    labelRu: 'DNS через прокси',
    labelEn: 'DNS through proxy',
    descRu: 'Направлять основные DNS-запросы через выбранную секцию маршрутизации.',
    descEn: 'Route main DNS requests through the selected section.',
    defaultValue: false,
  },
  {
    uciKey: 'dns_detour_section',
    type: 'select',
    labelRu: 'DNS-запросы через секцию',
    labelEn: 'DNS requests through section',
    dynamicOptions: (ctx) =>
      sectionSelectOptions(ctx, { labelRu: '— Выберите секцию —', labelEn: '— Select section —' }),
    depends: (values) => isTruthy(values.dns_detour_enabled),
  },
  {
    uciKey: 'dns_optimistic',
    type: 'switch',
    labelRu: 'Оптимистичный DNS-кэш (optimistic)',
    labelEn: 'Optimistic DNS Cache',
    descRu: 'Мгновенно отдаёт кэшированный DNS-ответ и обновляет запись в фоне.',
    descEn:
      'Serves cached DNS answers immediately while refreshing records asynchronously in the background.',
    defaultValue: false,
  },
  {
    uciKey: 'dns_optimistic_timeout',
    type: 'text',
    labelRu: 'Окно оптимистичного кэша (optimistic.timeout)',
    labelEn: 'Optimistic Cache Window',
    descRu:
      'Длительность хранения записей для фонового обновления (например: 1h, 24h).',
    descEn:
      'Maximum window to serve and refresh records in the background (e.g. 1h, 24h).',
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
    descRu:
      'Возвращает последнюю кэшированную запись, если все внешние DNS временно недоступны.',
    descEn: 'Falls back to stale cached DNS entries if upstream resolvers fail.',
    defaultValue: true,
  },
  {
    uciKey: 'dns_serve_stale_timeout',
    type: 'text',
    labelRu: 'Срок хранения устаревших записей (serve_stale.timeout)',
    labelEn: 'Serve Stale Window',
    descRu:
      'Максимальный возраст устаревших записей при недоступности DNS (например: 24h, 7d).',
    descEn: 'Maximum age for stale cached DNS fallback (e.g. 24h, 7d).',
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
    descRu:
      'Кэширует сопоставление доменов и маршрутов в cache.db для быстрого старта и уменьшения повторных DNS-запросов.',
    descEn:
      'Persists rule-driven domain resolution decisions in cache.db for faster warm restarts and fewer redundant lookups.',
    defaultValue: true,
  },
  {
    uciKey: 'dns_mdns_enabled',
    type: 'switch',
    labelRu: 'Встроенный mDNS для зоны .local (dns.mdns)',
    labelEn: 'Built-in mDNS (.local)',
    descRu:
      'Прозрачно разрешает локальные .local имена через встроенный mDNS-резолвер ядра.',
    descEn: 'Resolves local .local hostnames natively via the core mDNS engine.',
    defaultValue: false,
  },
  {
    uciKey: 'dns_dhcp_fallback',
    type: 'switch',
    labelRu: 'WAN DHCP резолвер по умолчанию (dns.dhcp)',
    labelEn: 'WAN DHCP DNS Resolver (dns.dhcp)',
    descRu:
      'Использует системный DHCP DNS провайдера вместо жёстко зашитого 77.88.8.8 при отсутствии пользовательского bootstrap DNS.',
    descEn:
      'Uses the WAN DHCP resolver dynamically instead of a hardcoded 77.88.8.8 fallback when custom bootstrap servers are omitted.',
    defaultValue: true,
  },
  {
    uciKey: 'dns_response_guard',
    type: 'switch',
    labelRu: 'Проверка DNS-ответов (match_response guard)',
    labelEn: 'DNS Response Verification (match_response)',
    descRu:
      'Автоматически переотправляет запрос на удалённый DNS при обнаружении заданных RCODE или подставных IP-ответов.',
    descEn:
      'Re-routes DNS queries to remote resolvers when local responses match configured RCODEs or placeholder answers.',
    defaultValue: false,
  },
  {
    uciKey: 'dns_response_spoof_rcodes',
    type: 'dynlist',
    labelRu: 'RCODE для переотправки (response_rcode)',
    labelEn: 'Trigger RCODEs',
    descRu:
      'Коды DNS-ответа для повторного запроса через удалённый резолвер (например: NXDOMAIN, REFUSED, SERVFAIL).',
    descEn:
      'DNS response codes that trigger fallback to remote resolvers (e.g. NXDOMAIN, REFUSED, SERVFAIL).',
    placeholder: 'NXDOMAIN',
    depends: (values) => isTruthy(values.dns_response_guard),
  },
  {
    uciKey: 'dns_response_spoof_answers',
    type: 'dynlist',
    labelRu: 'IP/заглушки в ответе для переотправки (response_answer)',
    labelEn: 'Trigger Response Answers',
    descRu:
      'IP или подсети (например 127.0.0.1, 0.0.0.0), при возврате которых запрос повторяется через удалённый DNS.',
    descEn:
      'Answer IPs or CIDRs (e.g. 127.0.0.1, 0.0.0.0) that trigger re-querying over the remote DNS server.',
    placeholder: '127.0.0.1',
    depends: (values) => isTruthy(values.dns_response_guard),
  },
];
