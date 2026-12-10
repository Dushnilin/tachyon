import { describe, expect, it } from 'vitest';
import {
  formatMaskedCoreConfig,
  maskCoreConfigValue,
  maskGlobalCheckText,
  maskLogText,
} from '../helpers/maskDiagnostics';

describe('diagnostic masking', () => {
  it('masks sensitive core config keys without mutating the original config', () => {
    const config = {
      outbounds: [
        {
          type: 'vless',
          tag: 'proxy',
          server: '1.2.3.4',
          server_port: 443,
          uuid: '12345678-1234-1234-1234-123456789012',
          tls: {
            enabled: true,
            server_name: 'test.com',
          },
        },
      ],
      route: {
        rules: [
          {
            domain_suffix: ['test.com'],
            outbound: 'proxy',
          },
        ],
      },
    };

    expect(maskCoreConfigValue(config)).toEqual({
      outbounds: [
        {
          type: 'vless',
          tag: 'proxy',
          server: '*******',
          server_port: '*******',
          uuid: '*******',
          tls: {
            enabled: true,
            server_name: '*******',
          },
        },
      ],
      route: {
        rules: [
          {
            domain_suffix: '*******',
            outbound: 'proxy',
          },
        ],
      },
    });
    expect(config.outbounds[0].server).toBe('1.2.3.4');
  });

  it('formats masked core config from a raw JSON string', () => {
    const masked = formatMaskedCoreConfig(
      `{
        "inbounds": [
          {
            "listen": "127.0.0.1",
            "listen_port": 2080
          }
        ]
      }`,
    );

    expect(masked).toContain('"listen": "*******"');
    expect(masked).toContain('"listen_port": "*******"');
  });

  it('masks sensitive global check UCI values while keeping visible structure stable', () => {
    const raw = [
      "config section 'main'",
      "\toption proxy_string 'vless://secret@example.com:443'",
      "\toption hwid 'device-secret'",
      "\tlist domain 'example.com'",
      "\toption outbound_json '{",
      '  "server": "example.com",',
      "}'",
      "config interface 'lan'",
      "\toption ipaddr '192.168.1.1'",
      "\toption netmask '255.255.255.0'",
      "config interface 'wan'",
      "\toption username 'provider-user'",
      "\toption password 'provider-password'",
      '',
    ].join('\n');

    const masked = maskGlobalCheckText(raw);

    expect(masked.split('\n')).toHaveLength(raw.split('\n').length);
    expect(masked).not.toContain('vless://secret');
    expect(masked).toContain("config interface 'lan'");
    expect(masked).toContain("config interface 'wan'");
    expect(masked).not.toContain('192.168.1.1');
    expect(masked).not.toContain('provider-password');
    expect(masked).toContain("option proxy_string '*******'");
    expect(masked).toContain("option ipaddr '*******'");
  });

  it('masks node and credential options the backend masker already covers', () => {
    const raw = [
      "config server 'node'",
      "\toption anytls_sni 'provider.example.com'",
      "\toption sni 'provider.example.com'",
      "\toption transport_path '/provider.example.com/path'",
      "\toption tls_certificate_path '/etc/tachyon/node.crt'",
      "\toption openvpn_ca '-----BEGIN CERTIFICATE-----'",
      "\toption openvpn_cert 'MIIBsecret'",
      "\toption openvpn_key 'MIIBkeysecret'",
      "\toption bot_token '123456:telegram-secret'",
      "\toption agent_api_token 'agent-secret'",
      "\toption warp_private_key 'warp-secret'",
      "\toption masque_access_token 'masque-secret'",
      '',
    ].join('\n');

    const masked = maskGlobalCheckText(raw);

    expect(masked).not.toContain('provider.example.com');
    expect(masked).not.toContain('MIIBsecret');
    expect(masked).not.toContain('telegram-secret');
    expect(masked).not.toContain('agent-secret');
    expect(masked).not.toContain('warp-secret');
    expect(masked).not.toContain('masque-secret');
  });

  it('redacts hosts and URLs from syslog lines while keeping paths and versions readable', () => {
    const raw = [
      'Mon Sep 28 23:47:07 2026 daemon.err tachyon-core[405]: [ERROR] dns: exchange failed for openwrt.org. IN A: use of closed network connection',
      'tachyon: [debug] Adding 78 elements to nft set tachyon_rule_MAIN_subnets',
      'outbound/vless[SP node] dial tcp l3.itxtech.surf:2083: i/o timeout',
      'subscription updated from https://s.fserv.digital/secret-token?hwid=abc',
      'tachyon: [info] tachyon-core 0.2.4 started at 10:00:27',
      'reload /usr/lib/tachyon/service/watchdog.uc from /etc/tachyon-core/config.json',
      '',
    ].join('\n');

    const masked = maskLogText(raw);

    expect(masked).not.toContain('openwrt.org');
    expect(masked).not.toContain('l3.itxtech.surf');
    expect(masked).not.toContain('fserv.digital');
    expect(masked).not.toContain('secret-token');
    // The diagnostic value of the line must survive.
    expect(masked).toContain('dns: exchange failed for *******. IN A');
    expect(masked).toContain('dial tcp *******:2083: i/o timeout');
    expect(masked).toContain(
      'Adding 78 elements to nft set tachyon_rule_MAIN_subnets',
    );
    expect(masked).toContain('tachyon-core 0.2.4 started at 10:00:27');
    expect(masked).toContain('daemon.err tachyon-core[405]');
    expect(masked).toContain('/usr/lib/tachyon/service/watchdog.uc');
    expect(masked).toContain('/etc/tachyon-core/config.json');
  });

  it('masks Amnezia and WireGuard configs and private keys in bug reports', () => {
    const raw = [
      "config section 'proton'",
      '\tlist selector_amnezia_configs \'{"name":"NL_148","config":"[Interface]\\nPrivateKey = aGVsbG93b3JsZGtleQ==\\nAddress = 10.2.0.2/32\\n[Peer]\\nEndpoint = 1.2.3.4:51820\\nAllowedIPs = 0.0.0.0/0"}\'',
      "config section 'warp_RR'",
      "\toption amnezia_config '[Interface]\\nPrivateKey = c2VjcmV0a2V5MTIzNDU=\\n[Peer]'",
      '',
    ].join('\n');

    const masked = maskGlobalCheckText(raw);

    expect(masked).not.toContain('aGVsbG93b3JsZGtleQ==');
    expect(masked).not.toContain('c2VjcmV0a2V5MTIzNDU=');
    expect(masked).toContain("list selector_amnezia_configs '*******'");
    expect(masked).toContain("option amnezia_config '*******'");

    const logWithKey =
      'daemon.info tachyon-core[123]: Interface generated PrivateKey = dGhpc2lzYXNlY3JldGtleQ==';
    const maskedLog = maskLogText(logWithKey);
    expect(maskedLog).not.toContain('dGhpc2lzYXNlY3JldGtleQ==');
    expect(maskedLog).toContain('PrivateKey = *******');
  });

  it('masks list outbound_jsons and trusttunnel credentials in UCI dumps', () => {
    const raw = [
      "config outbound_source 'src_json_main'",
      "\toption type 'outbound_json'",
      '\tlist outbound_jsons \'{"type": "trusttunnel", "server": "198.51.100.10", "username": "tt-user", "password": "tt-secret-password"}\'',
      "\toption trusttunnel_password 'direct-tt-secret'",
      "\toption trusttunnel_username 'direct-tt-user'",
      '',
    ].join('\n');

    const masked = maskGlobalCheckText(raw);

    expect(masked).not.toContain('198.51.100.10');
    expect(masked).not.toContain('tt-user');
    expect(masked).not.toContain('tt-secret-password');
    expect(masked).not.toContain('direct-tt-secret');
    expect(masked).not.toContain('direct-tt-user');
    expect(masked).toContain("list outbound_jsons '*******'");
    expect(masked).toContain("option trusttunnel_password '*******'");
  });

  it('masks bare hosts without lookbehind while preserving separators and syslog tags', () => {
    const raw = [
      'hosts: example.com, next example.net',
      'url https://example.org/path and /example.net/path',
      'daemon.err tachyon-core[1]: host openwrt.org',
      'embedded x_example.com should remain unchanged',
    ].join('\n');

    const masked = maskLogText(raw);

    expect(masked).toContain('hosts: *******, next *******');
    expect(masked).toContain('url ******* and /example.net/path');
    expect(masked).toContain('daemon.err tachyon-core[1]: host *******');
    expect(masked).toContain('x_example.com');
    expect(masked).not.toContain('example.org');
    expect(masked).not.toContain('openwrt.org');
  });

  it('masks Tachyon RouterStore JSON secrets while preserving valid JSON', () => {
    const storeJson = JSON.stringify({
      settings: {
        clash_api_secret: 'clash-secret-123',
        server_subscription_token: 'sub-tok-xyz',
        agent_api_token: 'agent-tok-456',
      },
      outbound_sources: [
        {
          id: 'src_sub',
          subscription_urls: ['https://futurefast.ru/api/sub/secretToken'],
          sub_web_page_url: 'https://cabinet.example/sub/user42',
          hwid: 'device-hwid-999',
        },
      ],
      inbound_servers: [
        {
          id: 'srv_1',
          reality_private_key: 'priv-key-abc',
        },
      ],
    });

    const formatted = formatMaskedCoreConfig(storeJson);
    const parsed = JSON.parse(formatted);

    expect(parsed.settings.clash_api_secret).toBe('*******');
    expect(parsed.settings.server_subscription_token).toBe('*******');
    expect(parsed.settings.agent_api_token).toBe('*******');
    expect(parsed.outbound_sources[0].subscription_urls).toBe('*******');
    expect(parsed.outbound_sources[0].sub_web_page_url).toBe('*******');
    expect(parsed.outbound_sources[0].hwid).toBe('*******');
    expect(parsed.inbound_servers[0].reality_private_key).toBe('*******');
  });

  it('masks list masque_configs in UCI dumps and JSON payloads without leaking keys', () => {
    const rawUci = [
      "config outbound_source 'src_mq_batch'",
      "\toption source_type 'masque'",
      '\tlist masque_configs \'{"name":"warp-AMS","server":"162.159.198.1","server_port":4443,"private_key":"SYNTH_MQ_PRIV_KEY","auth_token":"SYNTH_MQ_AUTH_TOK"}\'',
      '',
    ].join('\n');
    const maskedUci = maskGlobalCheckText(rawUci);
    expect(maskedUci).not.toContain('SYNTH_MQ_PRIV_KEY');
    expect(maskedUci).not.toContain('SYNTH_MQ_AUTH_TOK');
    expect(maskedUci).toContain("list masque_configs '*******'");

    const storeJson = JSON.stringify({
      outbound_sources: [
        {
          id: 'src_mq_batch',
          source_type: 'masque',
          masque_configs: [
            JSON.stringify({
              name: 'warp-AMS',
              server: '162.159.198.1',
              private_key: 'SYNTH_MQ_PRIV_JSON',
            }),
          ],
        },
      ],
    });
    const maskedJson = JSON.parse(formatMaskedCoreConfig(storeJson));
    expect(JSON.stringify(maskedJson)).not.toContain('SYNTH_MQ_PRIV_JSON');
    expect(maskedJson.outbound_sources[0].masque_configs).toBe('*******');
  });

  it('masks YAML core configs with stars without returning plaintext secrets', () => {
    const rawYaml = [
      'schema: tachyon/v1',
      'upstreams:',
      '  - tag: vless-main',
      '    server: secret.node.example',
      '    uuid: 11111111-2222-3333-4444-555555555555',
      '    subscription_urls:',
      '      - https://panel.secret.example/sub/tok123',
      '    link: vless://11111111-2222-3333-4444-555555555555@vpn.example:443#n',
    ].join('\n');

    const maskedYaml = formatMaskedCoreConfig(rawYaml);
    expect(maskedYaml).toContain('schema: tachyon/v1');
    expect(maskedYaml).toContain('server: ***');
    expect(maskedYaml).toContain('uuid: ***');
    expect(maskedYaml).toContain('- ***');
    expect(maskedYaml).toContain('link: vless://***');
    expect(maskedYaml).not.toContain('secret.node.example');
    expect(maskedYaml).not.toContain('11111111-2222-3333-4444-555555555555');
    expect(maskedYaml).not.toContain('panel.secret.example');
  });
});
