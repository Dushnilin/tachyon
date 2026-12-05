/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { getConfiguredServerInbounds } from '../tabs/dashboard/inboundServers';

const mockValues = new Map<string, string>();
let serverView: any;

function uciKey(section: string, option: string) {
  return `${section}:${option}`;
}

function setMockServer(
  section: string,
  fields: Record<string, string | undefined>,
) {
  for (const key of Array.from(mockValues.keys())) {
    if (key.startsWith(`${section}:`)) {
      mockValues.delete(key);
    }
  }
  for (const [k, v] of Object.entries(fields)) {
    if (v !== undefined) {
      mockValues.set(uciKey(section, k), v);
    }
  }
}

describe('server reverse-proxy links and inbound metadata', () => {
  beforeAll(async () => {
    (globalThis as any)._ = (s: string) => s;
    (globalThis as any).main = {
      TACHYON_UCI_PACKAGE: 'tachyon',
      qrMakeMatrix: () => [],
      qrPenaltyScore: () => 0,
      qrSvgDataUri: () => '',
    };
    (globalThis as any).rpc = { declare: () => () => Promise.resolve({}) };
    (globalThis as any).baseclass = { extend: (obj: any) => obj };
    (globalThis as any).form = {};
    (globalThis as any).dom = {};
    (globalThis as any).fs = { exec: () => Promise.resolve({ code: 0 }) };
    (globalThis as any).ui = {};
    (globalThis as any).uci = {
      get: (_pkg: string, sec: string, opt: string) =>
        mockValues.get(uciKey(sec, opt)) ?? null,
      set: (_pkg: string, sec: string, opt: string, val: string) => {
        mockValues.set(uciKey(sec, opt), String(val));
      },
      sections: () => [],
    };
    (globalThis as any).location = { hostname: '192.168.1.1' };
    (globalThis as any).window = (globalThis as any).window || {
      location: { hostname: '192.168.1.1' },
    };

    const mod = await import('../../views/server');
    serverView = mod.default;
  });

  beforeEach(() => {
    mockValues.clear();
  });

  it('uses public_port in client URIs when configured and falls back to listen_port otherwise', () => {
    setMockServer('srv_rp', {
      label: 'RP-VLESS',
      protocol: 'vless',
      security: 'reality',
      listen: '127.0.0.1',
      listen_port: '9443',
      public_host: 'vpn.example.com',
      public_port: '443',
      behind_reverse_proxy: '1',
      open_firewall_port: '0',
      server_uuid: '11111111-2222-3333-4444-555555555555',
      reality_public_key: 'PUBKEY',
      reality_short_id: '01020304',
      reality_handshake_server: 'www.microsoft.com',
      client_fingerprint: 'chrome',
      transport: 'tcp',
    });

    expect(serverView.getClientPort('srv_rp')).toBe('443');
    const linkRp = serverView.buildClientLink('srv_rp');
    expect(linkRp).toContain(
      'vless://11111111-2222-3333-4444-555555555555@vpn.example.com:443?',
    );
    expect(linkRp).not.toContain(':9443');

    // Removing public_port reverts client links back to listen_port
    mockValues.delete(uciKey('srv_rp', 'public_port'));
    expect(serverView.getClientPort('srv_rp')).toBe('9443');
    const linkFallback = serverView.buildClientLink('srv_rp');
    expect(linkFallback).toContain('@vpn.example.com:9443?');
  });

  it('uses public_port for AWG client Endpoint when configured', () => {
    setMockServer('srv_awg', {
      label: 'AWG-RP',
      protocol: 'awg',
      listen: '127.0.0.1',
      listen_port: '59999',
      public_host: 'vpn.example.com',
      public_port: '51820',
      awg_client_private_key: 'CPRIV',
      awg_server_public_key: 'SPUB',
      awg_version: '2.0',
    });

    const conf = serverView.buildAwgClientConfig('srv_awg');
    expect(conf).toContain('Endpoint = vpn.example.com:51820');
    expect(conf).not.toContain('59999');
  });

  it('parses publicPort and behindReverseProxy in dashboard inbound metadata', () => {
    const items = getConfiguredServerInbounds(
      [
        {
          '.name': 'srv_rp',
          enabled: '1',
          label: 'Nginx VLESS',
          protocol: 'vless',
          listen: '127.0.0.1',
          listen_port: '9443',
          public_port: '443',
          behind_reverse_proxy: '1',
          open_firewall_port: '0',
        },
      ],
      [],
    );
    expect(items).toHaveLength(1);
    expect(items[0].listen).toBe('127.0.0.1');
    expect(items[0].port).toBe('9443');
    expect(items[0].publicPort).toBe('443');
    expect(items[0].behindReverseProxy).toBe(true);
    expect(items[0].openFirewallPort).toBe(false);
  });
});
