/* eslint-disable @typescript-eslint/no-explicit-any */

interface NetworkInterfacesCache {
  ts: number;
  data: any;
}

let netCache: NetworkInterfacesCache | null = null;
let inflight: Promise<any> | null = null;
const CACHE_TTL_MS = 10_000;

export async function fetchNetworkInterfacesCached(force = false): Promise<any> {
  const now = Date.now();
  if (!force && netCache && now - netCache.ts < CACHE_TTL_MS) {
    return netCache.data;
  }
  if (!force && inflight) {
    return inflight;
  }
  inflight = fetch('/api/network/interfaces', {
    credentials: 'same-origin',
    cache: 'no-store',
  })
    .then(async (res) => {
      if (!res.ok) return null;
      const data = await res.json().catch(() => null);
      if (data) {
        netCache = { ts: Date.now(), data };
      }
      return data;
    })
    .catch(() => null)
    .finally(() => {
      inflight = null;
    });
  return inflight;
}

export function clearNetworkInterfacesCache(): void {
  netCache = null;
}

export interface RpcDeclareOptions {
  object: string;
  method: string;
  params?: string[];
  expect?: Record<string, any>;
}

export const rpc = {
  declare(opts: RpcDeclareOptions): (...args: any[]) => Promise<any> {
    return async () => {
      const payload = (await fetchNetworkInterfacesCached()) || {};
      const key = `${opts.object}.${opts.method}`;
      let raw: any = {};

      if (key === 'luci-rpc.getHostHints') {
        raw = payload.host_hints || {};
      } else if (key === 'luci-rpc.getDHCPLeases') {
        raw = payload.dhcp_leases || { dhcp_leases: [], dhcp6_leases: [] };
      } else if (key === 'network.interface.dump') {
        const list = Array.isArray(payload.interfaces) ? payload.interfaces : [];
        raw = { interface: list };
      }

      if (opts.expect && typeof opts.expect === 'object') {
        const keys = Object.keys(opts.expect);
        if (keys.length === 1) {
          const k = keys[0];
          if (k === '') return raw ?? opts.expect[k];
          return raw?.[k] ?? opts.expect[k];
        }
      }
      return raw;
    };
  },
};
