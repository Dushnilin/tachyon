import { useCallback, useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord, StoreSnapshot } from '../../api/types';
import type { MultiSelectChoice } from '../../components/SearchableMultiSelect';
import { tr, useLang } from '../../i18n';
import { useAppSelector } from '../../store/appStore';

export type LanDeviceChoiceMode = 'ip' | 'mac' | 'ip_or_mac';

export interface LanDeviceEntry {
  ip: string;
  mac: string;
  name: string;
  vendor?: string;
  online: boolean;
}

const GENERIC_VENDORS = new Set(['lan client', 'private mac', 'unknown', 'generic', '']);

function cleanVendor(raw: string): string {
  const s = raw.trim();
  return GENERIC_VENDORS.has(s.toLowerCase()) ? '' : s;
}

function compareIpNatural(a: string, b: string): number {
  const pa = a.split('.').map(Number);
  const pb = b.split('.').map(Number);
  if (pa.length === 4 && pb.length === 4 && pa.every(Number.isFinite) && pb.every(Number.isFinite)) {
    for (let i = 0; i < 4; i++) {
      if (pa[i] !== pb[i]) return pa[i] - pb[i];
    }
    return 0;
  }
  return a.localeCompare(b);
}

const NET_CACHE_TTL_MS = 15_000;
let cachedNetPayload: JsonRecord | null = null;
let cachedNetAt = 0;
let inflightNetPromise: Promise<JsonRecord | null> | null = null;

export function resetLanDeviceChoicesCache(): void {
  cachedNetPayload = null;
  cachedNetAt = 0;
  inflightNetPromise = null;
}

function asObj(val: unknown): JsonRecord {
  return val && typeof val === 'object' && !Array.isArray(val) ? (val as JsonRecord) : {};
}

function asStr(val: unknown): string {
  return typeof val === 'string' || typeof val === 'number' ? String(val).trim() : '';
}

function isIpv4OrIpv6(raw: string): boolean {
  const s = raw.trim();
  if (!s) return false;
  if (isMacAddr(s)) return false;
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(s)) return true;
  return s.includes(':') && /^[0-9a-fA-F:]+$/.test(s);
}

function isMacAddr(raw: string): boolean {
  return /^[0-9a-fA-F]{2}(?::[0-9a-fA-F]{2}){5}$/.test(raw.trim());
}

export async function fetchNetworkInterfacesCached(force = false): Promise<JsonRecord | null> {
  const now = Date.now();
  if (!force && cachedNetPayload && now - cachedNetAt < NET_CACHE_TTL_MS) {
    return cachedNetPayload;
  }
  if (inflightNetPromise) return inflightNetPromise;
  const fn = endpoints.devices?.networkInterfaces;
  if (typeof fn !== 'function') return cachedNetPayload;
  inflightNetPromise = fn()
    .then((res) => {
      if (res && typeof res === 'object') {
        cachedNetPayload = res;
        cachedNetAt = Date.now();
      }
      return cachedNetPayload;
    })
    .catch(() => cachedNetPayload)
    .finally(() => {
      inflightNetPromise = null;
    });
  return inflightNetPromise;
}

export function extractLanDevices(
  store: StoreSnapshot | null | undefined,
  liveLanDevices?: unknown,
  netPayload?: JsonRecord | null,
): LanDeviceEntry[] {
  const selfIps = new Set<string>();
  const addSelfIp = (raw: unknown) => {
    const s = asStr(raw).split('/')[0]?.trim();
    if (s && isIpv4OrIpv6(s)) selfIps.add(s);
  };
  if (netPayload && Array.isArray(netPayload.interfaces)) {
    for (const rawIf of netPayload.interfaces) {
      const ifObj = asObj(rawIf);
      addSelfIp(ifObj.ip);
      addSelfIp(ifObj.ipaddr);
      addSelfIp(ifObj.ipv4);
      addSelfIp(ifObj.ipv6);
      for (const arrKey of ['addrs', 'addresses', 'ipv4-address', 'ipv6-address'] as const) {
        const arr = ifObj[arrKey];
        if (!Array.isArray(arr)) continue;
        for (const entry of arr) {
          if (typeof entry === 'string') addSelfIp(entry);
          else addSelfIp(asObj(entry).address);
        }
      }
    }
  }

  const byKey = new Map<string, LanDeviceEntry>();

  const upsert = (ipRaw: string, macRaw: string, nameRaw: string, online?: boolean, vendorRaw = '') => {
    const rawIp = ipRaw.trim();
    const ip = rawIp && !selfIps.has(rawIp) ? rawIp : '';
    const mac = macRaw.trim().toUpperCase();
    const cleanName = nameRaw.trim();
    const vendor = cleanVendor(vendorRaw);
    if (!ip && !mac) return;

    let key = ip || mac;
    let prev = byKey.get(key);
    if (!prev && mac) {
      if (!ip) {
        for (const [k, existing] of byKey.entries()) {
          if (existing.mac === mac) {
            key = k;
            prev = existing;
            break;
          }
        }
      } else {
        const macOnly = byKey.get(mac);
        if (macOnly) {
          prev = macOnly;
          byKey.delete(mac);
        }
      }
    }

    const mergedIp = ip || prev?.ip || '';
    const mergedMac = mac || prev?.mac || '';
    const usefulPrev =
      prev?.name && prev.name !== prev.ip && prev.name !== prev.mac ? prev.name : '';
    const usefulCur =
      cleanName && cleanName !== mergedIp && cleanName !== mergedMac ? cleanName : '';
    const name = usefulCur || usefulPrev || '';

    byKey.set(key, {
      ip: mergedIp,
      mac: mergedMac,
      name,
      vendor: vendor || prev?.vendor || '',
      online: online ?? prev?.online ?? false,
    });
  };

  // 1. store.device_registry
  const registry = asObj((store as JsonRecord | null | undefined)?.device_registry);
  for (const [ipKey, rawMeta] of Object.entries(registry)) {
    const m = asObj(rawMeta);
    const ip = isIpv4OrIpv6(ipKey) ? ipKey : asStr(m.ip || m.ip_address);
    const mac = isMacAddr(ipKey) ? ipKey : asStr(m.mac || m.macaddr);
    const name = asStr(m.custom_name || m.name || m.hostname);
    upsert(ip, mac, name, false, asStr(m.vendor));
  }

  // 2. store.devices
  const storeDevs = Array.isArray(store?.devices) ? store.devices : [];
  for (const item of storeDevs) {
    const r = asObj(item);
    upsert(
      asStr(r.ip || r.ip_address || r.ipaddr),
      asStr(r.mac || r.macaddr),
      asStr(r.custom_name || r.name || r.hostname),
      r.online === undefined ? undefined : Boolean(r.online),
      asStr(r.vendor),
    );
  }

  // 3. bootstrap.live.lan_devices
  if (Array.isArray(liveLanDevices)) {
    for (const item of liveLanDevices) {
      const r = asObj(item);
      const liveOnline =
        r.reachable !== undefined
          ? Boolean(r.reachable)
          : r.online === undefined
            ? true
            : Boolean(r.online);
      upsert(
        asStr(r.ip || r.ipaddr),
        asStr(r.mac || r.macaddr),
        asStr(r.custom_name || r.hostname || r.name),
        liveOnline,
        asStr(r.vendor),
      );
    }
  }

  // 4. /api/network/interfaces (host_hints, dhcp_leases.dhcp_leases, raw_leases, clients, devices)
  if (netPayload) {
    const hints = asObj(netPayload.host_hints);
    for (const [macOrIp, rawHint] of Object.entries(hints)) {
      const h = asObj(rawHint);
      const ipaddrs = Array.isArray(h.ipaddrs) ? h.ipaddrs : [];
      const ip = asStr(ipaddrs[0]) || (isIpv4OrIpv6(macOrIp) ? macOrIp : '');
      const mac = isMacAddr(macOrIp) ? macOrIp : asStr(h.mac || h.macaddr);
      upsert(ip, mac, asStr(h.name || h.hostname), !h.offline, asStr(h.vendor));
    }

    const dhcpWrap = asObj(netPayload.dhcp_leases);
    const dhcpLeases = Array.isArray(dhcpWrap.dhcp_leases) ? dhcpWrap.dhcp_leases : [];
    for (const item of dhcpLeases) {
      const l = asObj(item);
      upsert(
        asStr(l.ipaddr || l.ip),
        asStr(l.macaddr || l.mac),
        asStr(l.hostname || l.name),
        undefined,
        asStr(l.vendor),
      );
    }

    const rawLeases = Array.isArray(netPayload.raw_leases) ? netPayload.raw_leases : [];
    for (const item of rawLeases) {
      const l = asObj(item);
      const ip = asStr(l.ipaddr || l.ip);
      const mac = asStr(l.macaddr || l.mac);
      const hint = asObj(hints[mac.toUpperCase()] ?? hints[ip]);
      upsert(ip, mac, asStr(hint.name || l.hostname || l.name), undefined, asStr(l.vendor || hint.vendor));
    }

    const clients = Array.isArray(netPayload.clients) ? netPayload.clients : [];
    for (const item of clients) {
      const c = asObj(item);
      upsert(
        asStr(c.ip || c.ipaddr),
        asStr(c.mac || c.macaddr),
        asStr(c.hostname || c.name),
        true,
        asStr(c.vendor),
      );
    }

    const devicesObj = asObj(netPayload.devices);
    for (const [ipKey, rawDev] of Object.entries(devicesObj)) {
      const d = asObj(rawDev);
      if (typeof d.up === 'boolean' || Array.isArray(d.ipaddrs)) continue;
      const ip = isIpv4OrIpv6(ipKey) ? ipKey : asStr(d.ip || d.ipaddr);
      const mac = isMacAddr(ipKey) ? ipKey : asStr(d.mac || d.macaddr);
      if (!ip && !mac) continue;
      upsert(
        ip,
        mac,
        asStr(d.custom_name || d.hostname || d.name),
        d.online === undefined ? undefined : Boolean(d.online),
        asStr(d.vendor),
      );
    }
  }

  return Array.from(byKey.values()).sort((a, b) => {
    if (a.online !== b.online) return a.online ? -1 : 1;
    const aNamed = Boolean(a.name || a.vendor);
    const bNamed = Boolean(b.name || b.vendor);
    if (aNamed !== bNamed) return aNamed ? -1 : 1;
    if (aNamed && bNamed) {
      const cmp = (a.name || a.vendor || '').localeCompare(b.name || b.vendor || '');
      if (cmp !== 0) return cmp;
    }
    return compareIpNatural(a.ip, b.ip) || a.mac.localeCompare(b.mac);
  });
}

export function buildLanDeviceMultiSelectChoices(
  devices: LanDeviceEntry[],
  mode: LanDeviceChoiceMode,
  savedValues?: string[],
): MultiSelectChoice[] {
  const out: MultiSelectChoice[] = [];
  const seen = new Set<string>();
  const ipGroup = mode === 'ip_or_mac' ? tr('По IP-адресу', 'By IP address') : undefined;
  const macGroup = mode === 'ip_or_mac' ? tr('По MAC-адресу', 'By MAC address') : undefined;

  if (mode === 'ip' || mode === 'ip_or_mac') {
    for (const dev of devices) {
      if (!dev.ip || seen.has(dev.ip)) continue;
      seen.add(dev.ip);
      const displayName = dev.name || dev.vendor || '';
      out.push({
        value: dev.ip,
        label: displayName ? `${displayName} (${dev.ip})` : dev.ip,
        badge: dev.mac || undefined,
        group: ipGroup,
      });
    }
  }

  if (mode === 'mac' || mode === 'ip_or_mac') {
    for (const dev of devices) {
      if (!dev.mac || seen.has(dev.mac.toUpperCase())) continue;
      seen.add(dev.mac.toUpperCase());
      const displayName = dev.name || dev.vendor || '';
      out.push({
        value: dev.mac,
        label:
          mode === 'ip_or_mac'
            ? displayName
              ? `${displayName} (MAC: ${dev.mac})`
              : dev.mac
            : displayName
              ? `${displayName} (${dev.mac})`
              : dev.mac,
        badge: dev.ip || undefined,
        group: macGroup,
      });
    }
  }

  if (savedValues && savedValues.length > 0) {
    const offlineSuffix = tr(' (оффлайн / вручную)', ' (offline / manual)');
    for (const raw of savedValues) {
      const val = String(raw ?? '').trim();
      if (!val || seen.has(val) || seen.has(val.toUpperCase())) continue;
      seen.add(val);
      out.push({
        value: val,
        label: `${val}${offlineSuffix}`,
        badge: isMacAddr(val) ? 'MAC' : undefined,
      });
    }
  }

  return out;
}

export function buildLanDeviceChoicesRecord(
  devices: LanDeviceEntry[],
  mode: LanDeviceChoiceMode = 'ip_or_mac',
): Record<string, string> {
  const out: Record<string, string> = {};
  for (const ch of buildLanDeviceMultiSelectChoices(devices, mode)) {
    out[ch.value] = ch.badge && !ch.label.includes(ch.badge) ? `${ch.label} — ${ch.badge}` : ch.label;
  }
  return out;
}

export function useLanDevices(initialNetPayload?: JsonRecord | null): {
  devices: LanDeviceEntry[];
  netPayload: JsonRecord | null;
  refresh: (force?: boolean) => void;
} {
  const store = useAppSelector((s) => s.store);
  const bootstrapLiveLan = useAppSelector((s) => asObj(s.bootstrap?.live).lan_devices);
  const [netPayload, setNetPayload] = useState<JsonRecord | null>(
    () => initialNetPayload ?? cachedNetPayload,
  );

  const load = useCallback((force = false) => {
    let active = true;
    void fetchNetworkInterfacesCached(force).then((res) => {
      if (active && res) setNetPayload(res);
    });
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    if (initialNetPayload) {
      setNetPayload(initialNetPayload);
      return;
    }
    return load(false);
  }, [initialNetPayload, load]);

  const devices = useMemo(
    () => extractLanDevices(store, bootstrapLiveLan, netPayload),
    [store, bootstrapLiveLan, netPayload],
  );

  const refresh = useCallback(
    (force = true) => {
      void fetchNetworkInterfacesCached(force).then((res) => {
        if (res) setNetPayload(res);
      });
    },
    [],
  );

  return { devices, netPayload, refresh };
}

export function useLanDeviceChoices(
  mode: LanDeviceChoiceMode,
  savedValues?: string[],
): {
  choices: MultiSelectChoice[];
  devices: LanDeviceEntry[];
  refresh: () => void;
} {
  const lang = useLang();
  const { devices, refresh } = useLanDevices();
  const savedKey = savedValues ? savedValues.join('\u0000') : '';
  const choices = useMemo(
    () => buildLanDeviceMultiSelectChoices(devices, mode, savedValues),
    [devices, mode, savedKey, lang],
  );
  return { choices, devices, refresh: () => refresh(false) };
}
