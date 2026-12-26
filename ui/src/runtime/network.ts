/* eslint-disable @typescript-eslint/no-explicit-any */
import { fetchNetworkInterfacesCached } from './rpc';

export class NetDevice {
  private name: string;
  private info: Record<string, any>;

  constructor(name: string, info: Record<string, any> = {}) {
    this.name = name;
    this.info = info;
  }

  getName(): string {
    return this.name;
  }

  getType(): string {
    return String(this.info.type || (this.name.startsWith('br-') ? 'bridge' : 'ethernet'));
  }

  isUp(): boolean {
    return this.info.up !== false;
  }

  getI18n(): string {
    const typ = this.getType();
    return typ === 'bridge' ? `Bridge: "${this.name}"` : this.name;
  }

  getIPAddrs(): string[] {
    return Array.isArray(this.info.ipaddrs) ? this.info.ipaddrs : [];
  }

  getIP6Addrs(): string[] {
    return Array.isArray(this.info.ip6addrs) ? this.info.ip6addrs : [];
  }

  getMAC(): string {
    return String(this.info.mac || '');
  }

  getPorts(): NetDevice[] {
    return [];
  }
}

export class NetInterface {
  private data: Record<string, any>;

  constructor(data: Record<string, any>) {
    this.data = data;
  }

  getName(): string {
    return String(this.data.interface || this.data.name || '');
  }

  getProtocol(): string {
    return String(this.data.proto || 'static');
  }

  isUp(): boolean {
    return this.data.up !== false;
  }

  getDevice(): NetDevice | null {
    const dev = String(this.data.l3_device || this.data.device || '');
    return dev ? new NetDevice(dev, { up: this.isUp() }) : null;
  }

  getL3Device(): NetDevice | null {
    return this.getDevice();
  }

  getIPAddrs(): string[] {
    const arr = Array.isArray(this.data['ipv4-address'])
      ? this.data['ipv4-address']
      : [];
    return arr
      .map((item: any) =>
        item?.address
          ? `${item.address}${item.mask ? `/${item.mask}` : ''}`
          : '',
      )
      .filter(Boolean);
  }

  getIP6Addrs(): string[] {
    const arr = Array.isArray(this.data['ipv6-address'])
      ? this.data['ipv6-address']
      : [];
    return arr
      .map((item: any) =>
        item?.address
          ? `${item.address}${item.mask ? `/${item.mask}` : ''}`
          : '',
      )
      .filter(Boolean);
  }
}

export const network = {
  async getDevices(): Promise<NetDevice[]> {
    const payload = (await fetchNetworkInterfacesCached()) || {};
    const devices = payload.devices;
    const out: NetDevice[] = [];
    const seen = new Set<string>();

    if (devices && typeof devices === 'object' && !Array.isArray(devices)) {
      for (const [name, info] of Object.entries(devices)) {
        if (!name || seen.has(name)) continue;
        seen.add(name);
        out.push(new NetDevice(name, (info as Record<string, any>) || {}));
      }
    } else if (Array.isArray(devices)) {
      for (const item of devices) {
        const name = typeof item === 'string' ? item : String(item?.name || '');
        if (!name || seen.has(name)) continue;
        seen.add(name);
        out.push(
          new NetDevice(name, typeof item === 'object' && item ? item : {}),
        );
      }
    }

    if (Array.isArray(payload.interfaces)) {
      for (const iface of payload.interfaces) {
        const dev = String(iface?.l3_device || iface?.device || '');
        if (dev && !seen.has(dev)) {
          seen.add(dev);
          out.push(new NetDevice(dev, { up: iface?.up !== false }));
        }
      }
    }

    if (out.length === 0) {
      out.push(new NetDevice('br-lan', { type: 'bridge', up: true }));
    }
    return out;
  },

  async getNetworks(): Promise<NetInterface[]> {
    const payload = (await fetchNetworkInterfacesCached()) || {};
    const list = Array.isArray(payload.interfaces) ? payload.interfaces : [];
    const out = list
      .filter((item: any) => item && (item.interface || item.name))
      .map((item: any) => new NetInterface(item));
    if (out.length === 0) {
      out.push(new NetInterface({ interface: 'lan', l3_device: 'br-lan', up: true }));
      out.push(new NetInterface({ interface: 'wan', l3_device: 'eth0', up: true }));
    }
    return out;
  },
};
