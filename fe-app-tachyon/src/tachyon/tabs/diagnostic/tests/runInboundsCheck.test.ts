/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { store } from '../../../services';
import { TachyonShellMethods } from '../../../methods';
import { runInboundsCheck } from '../checks/runInboundsCheck';

describe('runInboundsCheck', () => {
  beforeEach(() => {
    (globalThis as any)._ = (s: string) => s;
    store.set({ diagnosticsChecks: [] });
  });

  it('reports reverse-proxy inbound as healthy even when internal WAN port is closed', async () => {
    const checkSpy = vi
      .spyOn(TachyonShellMethods, 'checkInbounds')
      .mockResolvedValue({
        success: true,
        data: {
          enabled_count: 1,
          config_path: '/etc/tachyon-core/config.json',
          wan_ip: '198.51.100.10',
          wan_public: 1,
          wan_ipv6_public: 0,
          requires_public_wan: 1,
          items: [
            {
              section: 'srv_rp',
              label: 'VLESS Reality RP',
              protocol: 'vless',
              routing_mode: 'rules',
              tag: 'srv-srv_rp',
              listen: '127.0.0.1',
              listen_port: 9443,
              public_host: 'vpn.example.com',
              public_port: 443,
              effective_public_port: 443,
              behind_reverse_proxy: 1,
              public_host_ips: '198.51.100.10',
              expected_type: 'vless',
              required_proto: 'tcp',
              runtime_exists: 1,
              runtime_type: 'vless',
              runtime_listen: '127.0.0.1',
              runtime_port: 9443,
              runtime_ok: 1,
              listening: 1,
              open_firewall_port: 0,
              firewall_required: 0,
              firewall_open: -1,
              firewall_dnat: '',
              firewall_skip_reason: 'reverse_proxy',
              port_conflict: 0,
              port_conflict_owners: '',
              routes_configured: 1,
              public_host_resolved: 1,
              public_host_public: 1,
              public_host_matches_wan: 1,
            },
          ],
        },
      } as any);

    await runInboundsCheck();
    checkSpy.mockRestore();

    const check = store
      .get()
      .diagnosticsChecks.find((c) => c.code === 'INBOUNDS');
    expect(check).toBeTruthy();
    expect(check?.state).toBe('success');

    const fwItem = check?.items.find((i) =>
      i.key.includes('Firewall WAN port'),
    );
    expect(fwItem?.state).toBe('info');
    expect(fwItem?.value).toContain('Reverse proxy mode');
    expect(fwItem?.value).toContain('443');

    const hostItem = check?.items.find((i) => i.key.includes('Public host'));
    expect(hostItem?.state).toBe('success');
    expect(hostItem?.value).toBe('vpn.example.com:443');
  });
});
