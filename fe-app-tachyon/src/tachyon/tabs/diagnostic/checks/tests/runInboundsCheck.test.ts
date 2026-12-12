import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  checkInbounds: vi.fn(),
  updateCheckStore: vi.fn(),
}));

vi.mock('../../../../methods', () => ({
  TachyonShellMethods: {
    checkInbounds: mocks.checkInbounds,
  },
}));

vi.mock('../updateCheckStore', () => ({
  updateCheckStore: mocks.updateCheckStore,
}));

import { runInboundsCheck } from '../runInboundsCheck';

describe('runInboundsCheck', () => {
  beforeEach(() => {
    mocks.checkInbounds.mockReset();
    mocks.updateCheckStore.mockReset();
  });

  it('marks check as success for Tailscale inbound behind private WAN IP', async () => {
    mocks.checkInbounds.mockResolvedValue({
      success: true,
      data: {
        enabled_count: 1,
        config_path: '/etc/tachyon-core/config.json',
        wan_ip: '192.168.1.60',
        wan_public: 0,
        requires_public_wan: 0,
        items: [
          {
            section: 'Head',
            label: 'Head',
            protocol: 'tailscale',
            routing_mode: 'rules',
            tag: 'server-Head-in',
            listen: '0.0.0.0',
            listen_port: 0,
            public_host: '',
            public_host_ips: '',
            expected_type: 'tailscale',
            required_proto: 'tcp',
            runtime_exists: 1,
            runtime_type: 'tailscale',
            runtime_listen: '',
            runtime_port: 0,
            runtime_ok: 1,
            listening: -1,
            firewall_required: 0,
            firewall_open: -1,
            port_conflict: 0,
            port_conflict_owners: '',
            routes_configured: 1,
            public_host_resolved: -1,
            public_host_public: -1,
            public_host_matches_wan: -1,
          },
        ],
      },
    });

    await runInboundsCheck();

    const calls = mocks.updateCheckStore.mock.calls;
    const lastCall = calls[calls.length - 1]?.[0];
    expect(lastCall).toBeDefined();
    expect(lastCall.state).toBe('success');
    expect(lastCall.items[0].state).toBe('success');
    expect(lastCall.items[0].value).toContain('192.168.1.60');
    expect(lastCall.items[0].value).toContain(
      'Tailscale does not require public WAN',
    );
  });

  it('marks check as warning when public inbound has private WAN IP', async () => {
    mocks.checkInbounds.mockResolvedValue({
      success: true,
      data: {
        enabled_count: 1,
        config_path: '/etc/tachyon-core/config.json',
        wan_ip: '192.168.1.60',
        wan_public: 0,
        requires_public_wan: 1,
        items: [
          {
            section: 'vless_srv',
            label: 'Vless',
            protocol: 'vless',
            routing_mode: 'rules',
            tag: 'server-vless-in',
            listen: '0.0.0.0',
            listen_port: 443,
            public_host: '',
            public_host_ips: '',
            expected_type: 'vless',
            required_proto: 'tcp',
            runtime_exists: 1,
            runtime_type: 'vless',
            runtime_listen: '0.0.0.0',
            runtime_port: 443,
            runtime_ok: 1,
            listening: 1,
            firewall_required: 1,
            firewall_open: 1,
            port_conflict: 0,
            port_conflict_owners: '',
            routes_configured: 1,
            public_host_resolved: -1,
            public_host_public: -1,
            public_host_matches_wan: -1,
          },
        ],
      },
    });

    await runInboundsCheck();

    const calls = mocks.updateCheckStore.mock.calls;
    const lastCall = calls[calls.length - 1]?.[0];
    expect(lastCall).toBeDefined();
    expect(lastCall.state).toBe('warning');
    expect(lastCall.items[0].state).toBe('warning');
    expect(lastCall.items[0].value).toBe('192.168.1.60');
  });

  it('skips check when no inbounds are enabled', async () => {
    mocks.checkInbounds.mockResolvedValue({
      success: true,
      data: {
        enabled_count: 0,
        config_path: '/etc/tachyon-core/config.json',
        wan_ip: '192.168.1.60',
        wan_public: 0,
        requires_public_wan: 0,
        items: [],
      },
    });

    await runInboundsCheck();

    const calls = mocks.updateCheckStore.mock.calls;
    const lastCall = calls[calls.length - 1]?.[0];
    expect(lastCall).toBeDefined();
    expect(lastCall.state).toBe('skipped');
  });

  it('brackets IPv6 listen addresses and includes WAN IPv6 when present', async () => {
    mocks.checkInbounds.mockResolvedValue({
      success: true,
      data: {
        enabled_count: 1,
        config_path: '/etc/tachyon-core/config.json',
        wan_ip: '203.0.113.10',
        wan_ipv6: '2001:db8::10',
        wan_public: 1,
        wan_ipv6_public: 1,
        items: [
          {
            id: 'srv_v6',
            label: 'VLESS IPv6',
            protocol: 'vless',
            listen: '::',
            listen_port: 8443,
            required_proto: 'tcp',
            runtime_exists: 1,
            runtime_type: 'vless',
            runtime_listen: '::',
            runtime_port: 8443,
            runtime_ok: 1,
            listening: 1,
            firewall_required: 1,
            firewall_open: 1,
            port_conflict: 0,
            port_conflict_owners: '',
            routes_configured: 1,
            routing_mode: 'direct',
            public_host: 'v6.example.com',
            public_host_resolved: 1,
            public_host_public: 1,
            public_host_matches_wan: 1,
          },
        ],
      },
    });

    await runInboundsCheck();

    const calls = mocks.updateCheckStore.mock.calls;
    const lastCall = calls[calls.length - 1]?.[0];
    expect(lastCall).toBeDefined();
    expect(lastCall.state).toBe('success');
    expect(lastCall.items[0].value).toContain('2001:db8::10');
    const listenItem = lastCall.items.find((i: { value?: string }) =>
      String(i.value || '').includes('[::]:8443'),
    );
    expect(listenItem).toBeDefined();
  });

  it('does not duplicate wan_ipv6 when wan_ip already contains it', async () => {
    mocks.checkInbounds.mockResolvedValue({
      success: true,
      data: {
        enabled_count: 1,
        config_path: '/etc/tachyon-core/config.json',
        wan_ip: '203.0.113.10, 2001:db8::10',
        wan_ipv6: '2001:db8::10',
        wan_public: 1,
        items: [],
      },
    });

    await runInboundsCheck();

    const calls = mocks.updateCheckStore.mock.calls;
    const lastCall = calls[calls.length - 1]?.[0];
    expect(lastCall.items[0].value).toBe('203.0.113.10, 2001:db8::10');
  });

  it('marks firewall WAN port as success with DNAT mapping when auto-open is disabled', async () => {
    mocks.checkInbounds.mockResolvedValue({
      success: true,
      data: {
        enabled_count: 1,
        config_path: '/etc/tachyon-core/config.json',
        wan_ip: '203.0.113.10',
        wan_public: 1,
        items: [
          {
            section: 'xhttp_srv',
            label: 'XHTTP',
            protocol: 'vless',
            routing_mode: 'rules',
            tag: 'srv-xhttp',
            listen: '::',
            listen_port: 10443,
            public_host: 'vpn.example.com',
            public_host_ips: '203.0.113.10',
            expected_type: 'vless',
            required_proto: 'tcp',
            runtime_exists: 1,
            runtime_type: 'vless',
            runtime_listen: '::',
            runtime_port: 10443,
            runtime_ok: 1,
            listening: 1,
            open_firewall_port: 0,
            firewall_required: 1,
            firewall_open: 1,
            firewall_dnat: 'WAN TCP/443 → TCP/10443',
            firewall_skip_reason: '',
            port_conflict: 0,
            port_conflict_owners: '',
            routes_configured: 1,
            public_host_resolved: 1,
            public_host_public: 1,
            public_host_matches_wan: 1,
          },
        ],
      },
    });

    await runInboundsCheck();

    const calls = mocks.updateCheckStore.mock.calls;
    const lastCall = calls[calls.length - 1]?.[0];
    expect(lastCall.state).toBe('success');
    const fwItem = lastCall.items.find((i: { key?: string }) =>
      String(i.key || '').includes('Firewall WAN port'),
    );
    expect(fwItem).toEqual(
      expect.objectContaining({
        state: 'success',
        value: 'WAN TCP/443 → TCP/10443',
      }),
    );
  });

  it('shows neutral info status when auto-open is disabled and no DNAT rule exists', async () => {
    mocks.checkInbounds.mockResolvedValue({
      success: true,
      data: {
        enabled_count: 1,
        config_path: '/etc/tachyon-core/config.json',
        wan_ip: '203.0.113.10',
        wan_public: 1,
        items: [
          {
            section: 'xhttp_srv',
            label: 'XHTTP',
            protocol: 'vless',
            routing_mode: 'rules',
            tag: 'srv-xhttp',
            listen: '::',
            listen_port: 10443,
            public_host: 'vpn.example.com',
            public_host_ips: '203.0.113.10',
            expected_type: 'vless',
            required_proto: 'tcp',
            runtime_exists: 1,
            runtime_type: 'vless',
            runtime_listen: '::',
            runtime_port: 10443,
            runtime_ok: 1,
            listening: 1,
            open_firewall_port: 0,
            firewall_required: 0,
            firewall_open: -1,
            firewall_dnat: '',
            firewall_skip_reason: 'auto_open_disabled',
            port_conflict: 0,
            port_conflict_owners: '',
            routes_configured: 1,
            public_host_resolved: 1,
            public_host_public: 1,
            public_host_matches_wan: 1,
          },
        ],
      },
    });

    await runInboundsCheck();

    const calls = mocks.updateCheckStore.mock.calls;
    const lastCall = calls[calls.length - 1]?.[0];
    expect(lastCall.state).toBe('success');
    const fwItem = lastCall.items.find((i: { key?: string }) =>
      String(i.key || '').includes('Firewall WAN port'),
    );
    expect(fwItem).toEqual(
      expect.objectContaining({
        state: 'info',
        value: 'Skipped: auto-open in firewall is disabled',
      }),
    );
  });

  it('shows neutral info status when router WAN is behind ISP NAT and inbound public_host matches router local/WAN IP', async () => {
    mocks.checkInbounds.mockResolvedValue({
      success: true,
      data: {
        enabled_count: 1,
        config_path: '/etc/tachyon/tachyon.yaml',
        wan_ip: '10.121.160.41',
        lan_ip: '192.168.1.1',
        external_ip: '85.140.10.20',
        wan_public: 0,
        requires_public_wan: 1,
        items: [
          {
            section: 'srv_Tachyon_AmneziaWG',
            label: 'Tachyon AmneziaWG',
            protocol: 'awg',
            routing_mode: 'rules',
            tag: 'srv-srv_Tachyon_AmneziaWG',
            listen: '::',
            listen_port: 51820,
            public_host: '10.121.160.41',
            public_host_ips: '10.121.160.41',
            expected_type: 'wireguard',
            required_proto: 'udp',
            runtime_exists: 1,
            runtime_type: 'wireguard',
            runtime_listen: '',
            runtime_port: 51820,
            runtime_ok: 1,
            listening: 1,
            open_firewall_port: 1,
            firewall_required: 1,
            firewall_open: 1,
            port_conflict: 0,
            port_conflict_owners: '',
            routes_configured: 1,
            public_host_resolved: 1,
            public_host_public: 0,
            public_host_matches_wan: -1,
            public_host_local: 1,
          },
        ],
      },
    });

    await runInboundsCheck();

    const calls = mocks.updateCheckStore.mock.calls;
    const lastCall = calls[calls.length - 1]?.[0];
    expect(lastCall.state).toBe('success');
    expect(lastCall.items[0].state).toBe('info');
    expect(lastCall.items[0].value).toContain('10.121.160.41');
    expect(lastCall.items[0].value).toContain('85.140.10.20');
    const hostItem = lastCall.items.find((i: { key?: string }) =>
      String(i.key || '').includes('Public host'),
    );
    expect(hostItem?.state).toBe('info');
    expect(hostItem?.value).toContain('10.121.160.41');
  });

  it('keeps warning when private public_host does not belong to router interfaces', async () => {
    mocks.checkInbounds.mockResolvedValue({
      success: true,
      data: {
        enabled_count: 1,
        config_path: '/etc/tachyon/tachyon.yaml',
        wan_ip: '10.121.160.41',
        lan_ip: '192.168.1.1',
        wan_public: 0,
        requires_public_wan: 1,
        items: [
          {
            section: 'srv_Tachyon_AmneziaWG',
            label: 'Tachyon AmneziaWG',
            protocol: 'awg',
            routing_mode: 'rules',
            tag: 'srv-srv_Tachyon_AmneziaWG',
            listen: '::',
            listen_port: 51820,
            public_host: '10.99.99.99',
            public_host_ips: '10.99.99.99',
            expected_type: 'wireguard',
            required_proto: 'udp',
            runtime_exists: 1,
            runtime_type: 'wireguard',
            runtime_listen: '',
            runtime_port: 51820,
            runtime_ok: 1,
            listening: 1,
            open_firewall_port: 1,
            firewall_required: 1,
            firewall_open: 1,
            port_conflict: 0,
            port_conflict_owners: '',
            routes_configured: 1,
            public_host_resolved: 1,
            public_host_public: 0,
            public_host_matches_wan: -1,
            public_host_local: 0,
          },
        ],
      },
    });

    await runInboundsCheck();

    const calls = mocks.updateCheckStore.mock.calls;
    const lastCall = calls[calls.length - 1]?.[0];
    expect(lastCall.state).toBe('warning');
    const hostItem = lastCall.items.find((i: { key?: string }) =>
      String(i.key || '').includes('Public host'),
    );
    expect(hostItem?.state).toBe('warning');
  });
});
