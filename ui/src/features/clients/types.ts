import type { JsonRecord, StoreSnapshot } from '../../api/types';
import { tr } from '../../i18n';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import { copyText, downloadBlobFile } from '../analytics/helpers';
import type { MultiSelectChoice } from '../../components/SearchableMultiSelect';
import type { SelectOption } from '../../components/Select';

export const REDACTED_SENTINEL = '[REDACTED]';

export interface ClientsStoreEntities {
  profiles: JsonRecord[];
  schedules: JsonRecord[];
  guestMode: JsonRecord;
  servers: JsonRecord[];
  sections: JsonRecord[];
  deviceRegistry: Record<string, JsonRecord>;
}

function asObjectArray(raw: unknown): JsonRecord[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((item): item is JsonRecord => Boolean(item) && typeof item === 'object')
    .map((item) => ({ ...item }));
}

export function readClientsEntities(store: StoreSnapshot | null | undefined): ClientsStoreEntities {
  const raw = (store ?? {}) as JsonRecord;
  const regRaw = asRecord(raw.device_registry);
  const deviceRegistry: Record<string, JsonRecord> = {};
  for (const [ip, meta] of Object.entries(regRaw)) {
    if (meta && typeof meta === 'object' && !Array.isArray(meta)) {
      deviceRegistry[ip] = { ...(meta as JsonRecord) };
    }
  }
  return {
    profiles: asObjectArray(raw.profiles),
    schedules: asObjectArray(raw.schedules),
    guestMode: asRecord(raw.guest_mode),
    servers: asObjectArray(raw.servers),
    sections: asObjectArray(raw.sections),
    deviceRegistry,
  };
}

export function getAvatarPresets(): SelectOption[] {
  return [
    { value: 'toddler', label: tr('Малыш', 'Toddler') },
    { value: 'child', label: tr('Ребёнок', 'Child') },
    { value: 'teen', label: tr('Подросток', 'Teen') },
    { value: 'gamer', label: tr('Геймер', 'Gamer') },
    { value: 'phone', label: tr('Телефон', 'Phone') },
    { value: 'laptop', label: tr('Ноутбук / ПК', 'Laptop / PC') },
    { value: 'family', label: tr('Семья', 'Family') },
    { value: 'strict', label: tr('Строгий', 'Strict') },
    { value: 'iot', label: tr('IoT / Техника', 'Pets / IoT') },
  ];
}

export function getDayOptions(): SelectOption[] {
  return [
    { value: 'monday', label: tr('Понедельник', 'Monday') },
    { value: 'tuesday', label: tr('Вторник', 'Tuesday') },
    { value: 'wednesday', label: tr('Среда', 'Wednesday') },
    { value: 'thursday', label: tr('Четверг', 'Thursday') },
    { value: 'friday', label: tr('Пятница', 'Friday') },
    { value: 'saturday', label: tr('Суббота', 'Saturday') },
    { value: 'sunday', label: tr('Воскресенье', 'Sunday') },
  ];
}

export function getDayShortLabel(day: string): string {
  switch (day.trim().toLowerCase()) {
    case 'monday':
      return tr('Пн', 'Mon');
    case 'tuesday':
      return tr('Вт', 'Tue');
    case 'wednesday':
      return tr('Ср', 'Wed');
    case 'thursday':
      return tr('Чт', 'Thu');
    case 'friday':
      return tr('Пт', 'Fri');
    case 'saturday':
      return tr('Сб', 'Sat');
    case 'sunday':
      return tr('Вс', 'Sun');
    default:
      return day;
  }
}

export interface DomainPresetDef {
  key: string;
  labelRu: string;
  labelEn: string;
  domains: string[];
}

export const DOMAIN_PRESETS: readonly DomainPresetDef[] = [
  {
    key: 'social',
    labelRu: 'Соцсети',
    labelEn: 'Social media',
    domains: [
      'facebook.com',
      'instagram.com',
      'tiktok.com',
      'twitter.com',
      'x.com',
      'vk.com',
      'snapchat.com',
      'reddit.com',
      'discord.com',
      'discord.gg',
      'twitch.tv',
      'pinterest.com',
      'telegram.org',
      't.me',
      'whatsapp.com',
      'signal.org',
      'wechat.com',
      'youtube.com',
      'tumblr.com',
    ],
  },
  {
    key: 'video',
    labelRu: 'Видео',
    labelEn: 'Video streaming',
    domains: [
      'youtube.com',
      'youtu.be',
      'googlevideo.com',
      'ytimg.com',
      'netflix.com',
      'primevideo.com',
      'hulu.com',
      'disneyplus.com',
      'hbomax.com',
      'okko.tv',
      'ivi.ru',
      'kinopoisk.ru',
      'twitch.tv',
      'vimeo.com',
      'dailymotion.com',
      'rutube.ru',
    ],
  },
  {
    key: 'gaming',
    labelRu: 'Игры',
    labelEn: 'Gaming',
    domains: [
      'steampowered.com',
      'steamcommunity.com',
      'epicgames.com',
      'roblox.com',
      'fortnite.com',
      'xbox.com',
      'playstation.com',
      'battle.net',
      'ea.com',
      'ubisoft.com',
      'riotgames.com',
      'minecraft.net',
      'origin.com',
      'discord.com',
      'discord.gg',
    ],
  },
  {
    key: 'adult',
    labelRu: '18+',
    labelEn: 'Adult content',
    domains: [
      'pornhub.com',
      'xvideos.com',
      'xhamster.com',
      'xnxx.com',
      'onlyfans.com',
      'stripchat.com',
      'chaturbate.com',
      'youporn.com',
      'redtube.com',
      'tubegalore.com',
      'porntrex.com',
      'pornhd.com',
      'nudevista.com',
      'porn.com',
      'spankbang.com',
      'eporner.com',
    ],
  },
  {
    key: 'messengers',
    labelRu: 'Мессенджеры',
    labelEn: 'Messengers',
    domains: [
      'telegram.org',
      't.me',
      'whatsapp.com',
      'wa.me',
      'viber.com',
      'signal.org',
      'wechat.com',
      'qq.com',
      'icq.com',
      'discord.com',
      'discord.gg',
      'skype.com',
      'zoom.us',
      'slack.com',
      'teams.microsoft.com',
    ],
  },
  {
    key: 'shopping',
    labelRu: 'Магазины',
    labelEn: 'Shopping',
    domains: [
      'amazon.com',
      'ebay.com',
      'aliexpress.com',
      'ozon.ru',
      'wildberries.ru',
      'wb.ru',
      'yandex.market',
      'market.yandex.ru',
      'avito.ru',
      'lamoda.ru',
      'shein.com',
      'temu.com',
      'wish.com',
    ],
  },
];

export const SERVER_PROTOCOL_OPTIONS: readonly SelectOption[] = [
  { value: 'vless', label: 'VLESS (Reality / TLS)' },
  { value: 'awg', label: 'AmneziaWG' },
  { value: 'wireguard', label: 'WireGuard' },
  { value: 'hysteria2', label: 'Hysteria2' },
  { value: 'tuic', label: 'TUIC v5' },
  { value: 'shadowsocks', label: 'Shadowsocks' },
  { value: 'trojan', label: 'Trojan' },
  { value: 'vmess', label: 'VMess' },
  { value: 'anytls', label: 'AnyTLS' },
  { value: 'shadowtls', label: 'ShadowTLS' },
  { value: 'naive', label: 'NaiveProxy' },
  { value: 'mieru', label: 'Mieru' },
  { value: 'snell', label: 'Snell' },
  { value: 'tewfai', label: 'TewFai' },
  { value: 'wdtt', label: 'CSQTT / WDTT v3' },
  { value: 'masque', label: 'MASQUE' },
  { value: 'trusttunnel', label: 'TrustTunnel' },
  { value: 'mtproto', label: 'MTProto' },
  { value: 'openconnect', label: 'OpenConnect' },
  { value: 'fptn', label: 'FPTN' },
  { value: 'tailscale', label: 'Tailscale' },
  { value: 'mixed', label: 'Mixed (HTTP + SOCKS5)' },
  { value: 'socks', label: 'SOCKS5' },
  { value: 'http', label: 'HTTP Proxy' },
  { value: 'json_inbound', label: 'Custom JSON' },
];

export const SERVER_SECRET_FIELDS = [
  'password',
  'reality_private_key',
  'hysteria2_obfs_password',
  'kcp_seed',
  'tewfai_password',
  'mtproto_secret',
  'openconnect_cookie',
  'awg_private_key',
  'awg_client_private_key',
  'awg_preshared_key',
  'awg_header_protection_key',
  'tailscale_auth_key',
] as const;

export const SERVER_TRANSPORT_OPTIONS: readonly SelectOption[] = [
  { value: 'tcp', label: 'TCP' },
  { value: 'ws', label: 'WebSocket' },
  { value: 'grpc', label: 'gRPC' },
  { value: 'http', label: 'HTTP' },
  { value: 'httpupgrade', label: 'HTTPUpgrade' },
  { value: 'kcp', label: 'KCP (mKCP)' },
  { value: 'quic', label: 'QUIC' },
  { value: 'xhttp', label: 'XHTTP' },
];

export const SS_METHOD_OPTIONS: readonly SelectOption[] = [
  { value: 'aes-128-gcm', label: 'aes-128-gcm' },
  { value: 'aes-256-gcm', label: 'aes-256-gcm' },
  { value: 'chacha20-ietf-poly1305', label: 'chacha20-ietf-poly1305' },
  { value: 'xchacha20-ietf-poly1305', label: 'xchacha20-ietf-poly1305' },
  { value: '2022-blake3-aes-128-gcm', label: '2022-blake3-aes-128-gcm' },
  { value: '2022-blake3-aes-256-gcm', label: '2022-blake3-aes-256-gcm' },
  { value: '2022-blake3-chacha20-poly1305', label: '2022-blake3-chacha20-poly1305' },
];

export function getQosProfileOptions(): SelectOption[] {
  return [
    { value: 'normal', label: tr('Обычный', 'Normal') },
    { value: 'gaming', label: tr('Игры (низкая задержка)', 'Gaming (low latency)') },
    { value: 'bulk', label: tr('Фон / Загрузки', 'Bulk / Downloads') },
    { value: 'boost', label: tr('Буст (приоритет)', 'Boost (priority)') },
  ];
}

export function getBoostDurationOptions(): SelectOption[] {
  return [
    { value: '0', label: tr('Постоянно', 'Permanent') },
    { value: '15', label: tr('15 мин', '15 min') },
    { value: '30', label: tr('30 мин', '30 min') },
    { value: '60', label: tr('60 мин', '60 min') },
  ];
}

export function isValidTimeHHMM(raw: string): boolean {
  const s = raw.trim();
  if (!s) return true;
  return /^([01][0-9]|2[0-3]):[0-5][0-9]$/.test(s);
}

export function isValidMac(raw: string): boolean {
  return /^([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}$/.test(raw.trim());
}

export function isValidIpAddress(raw: string): boolean {
  const s = raw.trim();
  if (!s) return false;
  if (/^(\d{1,3}\.){3}\d{1,3}$/.test(s)) {
    return s.split('.').every((part) => {
      const n = Number(part);
      return Number.isInteger(n) && n >= 0 && n <= 255;
    });
  }
  return s.includes(':') && /^[0-9a-fA-F:]+$/.test(s);
}

export function isValidIpOrMac(raw: string): boolean {
  return isValidMac(raw) || isValidIpAddress(raw);
}

export function validateDomainLines(lines: string[]): string | null {
  for (const line of lines) {
    const clean = line
      .replace(/^(full:|keyword:|regex:)/, '')
      .replace(/^\*?\./, '');
    if (/^(full:|keyword:|regex:)/.test(line) && !clean) {
      return tr(
        'Некорректный домен: пустое значение после префикса',
        'Invalid domain: empty prefix value',
      );
    }
    if (/^regex:/.test(line)) continue;
    if (!/^([a-zA-Z0-9]([a-zA-Z0-9-]*[a-zA-Z0-9])?\.)+[a-zA-Z]{2,}$/.test(clean)) {
      return tr(`Некорректный домен: ${line}`, `Invalid domain: ${line}`);
    }
  }
  return null;
}

export function formatDaysDisplay(rawDays: unknown): string {
  const days = Array.isArray(rawDays)
    ? rawDays.map((d) => String(d).trim().toLowerCase()).filter(Boolean)
    : [];
  if (days.length === 0 || days.length === 7) {
    return tr('Каждый день', 'Every day');
  }
  const weekdays = ['monday', 'tuesday', 'wednesday', 'thursday', 'friday'];
  const weekends = ['saturday', 'sunday'];
  if (days.length === 5 && weekdays.every((d) => days.includes(d))) {
    return tr('Будни (Пн–Пт)', 'Weekdays (Mon-Fri)');
  }
  if (days.length === 2 && weekends.every((d) => days.includes(d))) {
    return tr('Выходные (Сб–Вс)', 'Weekends (Sat-Sun)');
  }
  return days.map((d) => getDayShortLabel(d)).join(', ');
}

const DAY_INDEX_MAP: readonly string[] = [
  'sunday',
  'monday',
  'tuesday',
  'wednesday',
  'thursday',
  'friday',
  'saturday',
];

export function isScheduleCurrentlyActive(rule: JsonRecord, now = new Date()): boolean {
  if (!asBool(rule.enabled, true)) return false;
  const startTime = asString(rule.start_time, '').trim();
  const endTime = asString(rule.end_time, '').trim();
  const days = Array.isArray(rule.days)
    ? rule.days.map((d) => String(d).trim().toLowerCase()).filter(Boolean)
    : [];
  const currentDay = DAY_INDEX_MAP[now.getDay()] ?? 'monday';
  if (days.length > 0 && days.length < 7 && !days.includes(currentDay)) {
    return false;
  }
  if (!startTime && !endTime) return true;
  const curMins = now.getHours() * 60 + now.getMinutes();
  const [sH, sM] = (startTime || '00:00').split(':').map(Number);
  const [eH, eM] = (endTime || '23:59').split(':').map(Number);
  const startMins = (sH || 0) * 60 + (sM || 0);
  const endMins = (eH || 0) * 60 + (eM || 0);
  if (startMins > endMins) {
    return curMins >= startMins || curMins <= endMins;
  }
  return curMins >= startMins && curMins <= endMins;
}

export function formatClientExpiry(rawTs: unknown): string {
  const ts = asNumber(rawTs, 0);
  if (!ts || ts <= 0) return tr('Бессрочно', 'Unlimited');
  const ms = ts > 100_000_000_000 ? ts : ts * 1000;
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return tr('Бессрочно', 'Unlimited');
  return d.toLocaleDateString();
}

export function isRedactedValue(val: unknown): boolean {
  return typeof val === 'string' && val.trim() === REDACTED_SENTINEL;
}

export interface MergedLanDevice {
  ip: string;
  mac: string;
  name: string;
  hostname: string;
  customName: string;
  vendor: string;
  note: string;
  staticLease: boolean;
  online: boolean;
  limitUpBps: number;
  limitDownBps: number;
  qosProfile: string;
  qosBaseProfile: string;
  qosBoostUntil: number;
  qosBoostDurationMins: number;
  assignedSectionId: string;
  directBypass: boolean;
}

export function mergeLanDevices(
  netPayload: JsonRecord | null,
  qosPayload: JsonRecord | null,
  store: StoreSnapshot | null | undefined,
  liveLanDevices: unknown,
): MergedLanDevice[] {
  const { deviceRegistry, sections } = readClientsEntities(store);
  const byKey = new Map<string, MergedLanDevice>();

  const excludedRaw = asRecord(store?.settings).excluded_ips;
  const excludedIps = new Set<string>(
    Array.isArray(excludedRaw)
      ? excludedRaw.map((v) => String(v ?? '').trim()).filter(Boolean)
      : [],
  );

  const sectionByIp = new Map<string, string>();
  for (const sec of sections) {
    if (sec.enabled === false) continue;
    const secId = asString(sec.id) || asString(sec['.name']);
    const ips = Array.isArray(sec.fully_routed_ips) ? sec.fully_routed_ips : [];
    for (const rawIp of ips) {
      const ip = String(rawIp ?? '').trim();
      if (ip && secId) sectionByIp.set(ip, secId);
    }
  }

  const upsert = (partial: Partial<MergedLanDevice> & { ip?: string; mac?: string }) => {
    const ip = asString(partial.ip, '').trim();
    const mac = asString(partial.mac, '').trim().toUpperCase();
    let key = ip || mac;
    if (!key) return;
    let prev = byKey.get(key);
    if (!prev && mac) {
      if (!ip) {
        for (const [k, existing] of byKey.entries()) {
          if (existing.mac && existing.mac === mac) {
            key = k;
            prev = existing;
            break;
          }
        }
      } else {
        const macEntry = byKey.get(mac);
        if (macEntry) {
          prev = macEntry;
          byKey.delete(mac);
        }
      }
    }
    const meta = ip ? deviceRegistry[ip] : undefined;
    const mergedIp = ip || prev?.ip || '';
    const mergedMac = mac || prev?.mac || asString(meta?.mac, '').toUpperCase();
    const hostname = asString(partial.hostname).trim() || prev?.hostname || '';
    const hintName = asString(partial.name).trim();
    const vendor = asString(partial.vendor).trim() || prev?.vendor || '';
    const customName =
      asString(partial.customName).trim() ||
      asString(meta?.custom_name).trim() ||
      prev?.customName ||
      '';
    const prevUsefulName =
      prev?.name && prev.name !== prev.ip && prev.name !== prev.mac ? prev.name : '';
    const resolvedName =
      customName ||
      hostname ||
      (hintName && hintName !== mergedIp && hintName !== mergedMac ? hintName : '') ||
      prevUsefulName ||
      vendor ||
      mergedIp ||
      mergedMac;
    const next: MergedLanDevice = {
      ip: mergedIp,
      mac: mergedMac,
      hostname,
      customName,
      vendor,
      name: resolvedName,
      note: asString(partial.note, asString(meta?.note, prev?.note ?? '')),
      staticLease:
        partial.staticLease ??
        (meta ? asBool(meta.static_lease, false) : (prev?.staticLease ?? false)),
      online: partial.online ?? prev?.online ?? false,
      limitUpBps: partial.limitUpBps ?? asNumber(meta?.limit_up_bps, prev?.limitUpBps ?? 0),
      limitDownBps: partial.limitDownBps ?? asNumber(meta?.limit_down_bps, prev?.limitDownBps ?? 0),
      qosProfile: asString(
        partial.qosProfile,
        asString(meta?.qos_profile, prev?.qosProfile ?? 'normal'),
      ) || 'normal',
      qosBaseProfile: asString(
        partial.qosBaseProfile,
        asString(meta?.qos_base_profile, prev?.qosBaseProfile ?? 'normal'),
      ) || 'normal',
      qosBoostUntil: partial.qosBoostUntil ?? asNumber(meta?.qos_boost_until, prev?.qosBoostUntil ?? 0),
      qosBoostDurationMins:
        partial.qosBoostDurationMins ??
        asNumber(meta?.qos_boost_duration_mins, prev?.qosBoostDurationMins ?? 0),
      directBypass: Boolean(mergedIp && excludedIps.has(mergedIp)),
      assignedSectionId: mergedIp
        ? excludedIps.has(mergedIp)
          ? '__direct__'
          : (sectionByIp.get(mergedIp) ?? '')
        : (prev?.assignedSectionId ?? ''),
    };
    byKey.set(key, next);
  };

  // 1. Seed from store device_registry
  for (const [ip, meta] of Object.entries(deviceRegistry)) {
    upsert({
      ip,
      mac: asString(meta.mac),
      customName: asString(meta.custom_name),
      note: asString(meta.note),
      staticLease: asBool(meta.static_lease, false),
      limitUpBps: asNumber(meta.limit_up_bps, 0),
      limitDownBps: asNumber(meta.limit_down_bps, 0),
      qosProfile: asString(meta.qos_profile, 'normal'),
      qosBaseProfile: asString(meta.qos_base_profile, 'normal'),
      qosBoostUntil: asNumber(meta.qos_boost_until, 0),
      qosBoostDurationMins: asNumber(meta.qos_boost_duration_mins, 0),
    });
  }

  // 2. Merge live.lan_devices
  if (Array.isArray(liveLanDevices)) {
    for (const raw of liveLanDevices) {
      if (!raw || typeof raw !== 'object') continue;
      const d = raw as JsonRecord;
      upsert({
        ip: asString(d.ip || d.ipaddr),
        mac: asString(d.mac || d.macaddr),
        hostname: asString(d.hostname),
        name: asString(d.name),
        vendor: asString(d.vendor),
        online: d.online === undefined ? true : asBool(d.online, true),
      });
    }
  }

  // 3. Merge /api/network/interfaces host_hints & dhcp_leases
  if (netPayload) {
    const hints = asRecord(netPayload.host_hints);
    for (const [macOrIp, rawHint] of Object.entries(hints)) {
      if (!rawHint || typeof rawHint !== 'object') continue;
      const hint = rawHint as JsonRecord;
      const ipaddrs = Array.isArray(hint.ipaddrs) ? hint.ipaddrs : [];
      const firstIp = asString(ipaddrs[0], isValidIpAddress(macOrIp) ? macOrIp : '');
      const mac = isValidMac(macOrIp) ? macOrIp : '';
      upsert({
        ip: firstIp,
        mac,
        name: asString(hint.name),
        vendor: asString(hint.vendor),
        online: !asBool(hint.offline, false),
      });
    }
    const dhcpWrap = asRecord(netPayload.dhcp_leases);
    const leases = Array.isArray(dhcpWrap.dhcp_leases) ? dhcpWrap.dhcp_leases : [];
    for (const rawLease of leases) {
      if (!rawLease || typeof rawLease !== 'object') continue;
      const lease = rawLease as JsonRecord;
      upsert({
        ip: asString(lease.ipaddr),
        mac: asString(lease.macaddr || lease.mac),
        hostname: asString(lease.hostname),
        vendor: asString(lease.vendor),
        online: true,
      });
    }
  }

  // 4. Overlay /api/devices/qos runtime view
  if (qosPayload && Array.isArray(qosPayload.devices)) {
    for (const raw of qosPayload.devices) {
      if (!raw || typeof raw !== 'object') continue;
      const q = raw as JsonRecord;
      upsert({
        ip: asString(q.ip),
        mac: asString(q.mac),
        customName: asString(q.custom_name),
        qosProfile: asString(q.qos_profile, 'normal'),
        qosBaseProfile: asString(q.base_profile, 'normal'),
        qosBoostUntil: asNumber(q.qos_boost_until, 0),
        qosBoostDurationMins: asNumber(q.boost_duration_mins, 0),
      });
    }
  }

  return Array.from(byKey.values()).sort((a, b) => {
    if (a.online !== b.online) return a.online ? -1 : 1;
    return a.name.localeCompare(b.name) || a.ip.localeCompare(b.ip);
  });
}

export function buildDeviceChoices(
  netPayload: JsonRecord | null,
  store: StoreSnapshot | null | undefined,
  liveLanDevices?: unknown,
): MultiSelectChoice[] {
  const devices = mergeLanDevices(netPayload, null, store, liveLanDevices);
  const out: MultiSelectChoice[] = [];
  const seen = new Set<string>();
  for (const dev of devices) {
    if (dev.ip && !seen.has(dev.ip)) {
      seen.add(dev.ip);
      out.push({
        value: dev.ip,
        label: dev.name && dev.name !== dev.ip ? `${dev.ip} — ${dev.name}` : dev.ip,
        badge: 'IP',
      });
    }
    if (dev.mac && !seen.has(dev.mac)) {
      seen.add(dev.mac);
      out.push({
        value: dev.mac,
        label: dev.name && dev.name !== dev.mac ? `${dev.mac} — ${dev.name}` : dev.mac,
        badge: 'MAC',
      });
    }
  }
  return out;
}

export function buildDeviceNameMap(devices: MergedLanDevice[]): Map<string, string> {
  const map = new Map<string, string>();
  for (const d of devices) {
    if (d.ip && d.name !== d.ip) map.set(d.ip, d.name);
    if (d.mac && d.name !== d.mac) map.set(d.mac.toUpperCase(), d.name);
  }
  return map;
}

export function buildDeviceChoicesRecord(
  netPayload: JsonRecord | null,
  store: StoreSnapshot | null | undefined,
  liveLanDevices?: unknown,
): Record<string, string> {
  const record: Record<string, string> = {};
  for (const choice of buildDeviceChoices(netPayload, store, liveLanDevices)) {
    record[choice.value] = choice.label;
  }
  return record;
}

export function downloadTextFile(filename: string, content: string): void {
  try {
    downloadBlobFile(content, filename, 'text/plain;charset=utf-8');
  } catch {
    void copyText(content);
  }
}

export const copyToClipboard = copyText;

export function getProtocolLabel(protocol: string): string {
  const key = protocol.trim().toLowerCase();
  const hit = SERVER_PROTOCOL_OPTIONS.find((opt) => opt.value === key);
  return hit ? hit.label : protocol.toUpperCase();
}
