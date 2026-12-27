/* @tachyon-full-only:start */
import { endpoints } from '../../../api/endpoints';
import { appStore } from '../../../store/appStore';
import { asArray, asRecord, asString } from '../helpers';

export interface LanClientItem {
  ip: string;
  mac: string;
  hostname: string;
  mode: 'direct' | 'proxied';
}

function readExcludedIps(): Set<string> {
  const conditions = asArray(appStore.getState().store?.conditions);
  const first = asRecord(conditions[0]);
  const ips = asArray(first.exclude_client_ips).map((v) => asString(v).trim()).filter(Boolean);
  return new Set(ips);
}

export async function loadLanClientsForModal(): Promise<LanClientItem[]> {
  const excluded = readExcludedIps();
  const data = asRecord(await endpoints.devices.networkInterfaces());
  const directClients = asArray(data.clients);
  if (directClients.length > 0) {
    return directClients
      .map((entry) => {
        const rec = asRecord(entry);
        const ip = asString(rec.ip).trim();
        const mac = asString(rec.mac).trim();
        const hostname = asString(rec.hostname, asString(rec.name, ip || mac || 'Device'));
        const modeRaw = asString(rec.mode).toLowerCase();
        const mode: 'direct' | 'proxied' =
          modeRaw === 'direct' || (ip && excluded.has(ip)) ? 'direct' : 'proxied';
        return { ip, mac, hostname, mode };
      })
      .filter((c) => Boolean(c.ip || c.mac));
  }

  const hints = asRecord(data.host_hints);
  const leases = asArray(data.raw_leases);
  const seen = new Set<string>();
  const out: LanClientItem[] = [];

  for (const lease of leases) {
    const rec = asRecord(lease);
    const ip = asString(rec.ipaddr, asString(rec.ip)).trim();
    const mac = asString(rec.macaddr, asString(rec.mac)).trim();
    const key = (ip || mac).toLowerCase();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    const hintRec = asRecord(hints[mac.toUpperCase()] ?? hints[ip]);
    const hostname = asString(
      hintRec.name,
      asString(rec.hostname, ip || mac || 'Device'),
    );
    out.push({
      ip,
      mac,
      hostname,
      mode: ip && excluded.has(ip) ? 'direct' : 'proxied',
    });
  }

  for (const [hintKey, rawHint] of Object.entries(hints)) {
    const hint = asRecord(rawHint);
    const ipAddrs = asArray(hint.ipaddrs).map((v) => asString(v).trim()).filter(Boolean);
    const ip = ipAddrs[0] ?? (hintKey.includes('.') ? hintKey : '');
    const mac = hintKey.includes(':') ? hintKey : '';
    const key = (ip || mac).toLowerCase();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push({
      ip,
      mac,
      hostname: asString(hint.name, ip || mac || 'Device'),
      mode: ip && excluded.has(ip) ? 'direct' : 'proxied',
    });
  }

  return out;
}
/* @tachyon-full-only:end */
