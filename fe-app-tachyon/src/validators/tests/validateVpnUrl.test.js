import { describe, expect, it } from 'vitest';
import { deflateSync } from 'node:zlib';
import {
  compactVpnUri,
  isAmneziaPremiumVpnKey,
  splitAmneziaTextEntries,
  supportsVpnUrl,
  validateAmneziaPremiumVpnUrl,
  validateVpnUrl,
} from '../validateVpnUrl';
import { validateProxyUrl } from '../validateProxyUrl';
import { isCopyableProxyLink } from '../../helpers/isCopyableProxyLink';

const key = Buffer.from(Array.from({ length: 32 }, (_, i) => i + 1)).toString(
  'base64',
);
const conf = `[Interface]\nPrivateKey = ${key}\nAddress = 10.77.0.2/32\nJc = 4\n[Peer]\nPublicKey = ${key}\nEndpoint = [2001:db8::1]:51820\n`;
const encode = (text) => 'vpn://' + Buffer.from(text).toString('base64url');

describe('vpn:// import', () => {
  it('supports vpn:// natively on tachyon-core, including plain WireGuard exports', () => {
    expect(supportsVpnUrl()).toBe(true);
    expect(validateProxyUrl(encode(conf)).valid).toBe(true);
  });
  it('accepts plain INI and selected native JSON containers', () => {
    expect(validateProxyUrl(encode(conf)).valid).toBe(true);
    const payload = {
      defaultContainer: 'amnezia-awg2',
      containers: [
        {
          container: 'amnezia-awg2',
          awg: { last_config: JSON.stringify({ config: conf }) },
        },
      ],
    };
    expect(validateProxyUrl(encode(JSON.stringify(payload))).valid).toBe(true);
    payload.defaultContainer = 'unsupported';
    expect(validateProxyUrl(encode(JSON.stringify(payload))).valid).toBe(false);
    expect(validateProxyUrl(encode(conf + '\n[Peer]\n')).valid).toBe(false);
    expect(validateProxyUrl(encode(conf.replace(key, 'invalid'))).valid).toBe(
      false,
    );
  });
  it('checks the compressed envelope and leaves full deflate validation to backend', () => {
    const bytes = Buffer.from(conf);
    const size = Buffer.alloc(4);
    size.writeUInt32BE(bytes.length);
    const payload = Buffer.concat([size, deflateSync(bytes)]);
    expect(
      validateProxyUrl('vpn://' + payload.toString('base64url')).valid,
    ).toBe(true);
    payload.writeUInt32BE(65537);
    expect(
      validateProxyUrl('vpn://' + payload.toString('base64url')).valid,
    ).toBe(false);
    expect(validateProxyUrl('vpn://invalid!').valid).toBe(false);
  });
  it('preserves copy support without accepting additional URI aliases', () => {
    expect(isCopyableProxyLink(encode(conf))).toBe(true);
    for (const scheme of ['wg', 'wireguard', 'awg']) {
      expect(validateProxyUrl(scheme + '://example.com').valid).toBe(false);
      expect(isCopyableProxyLink(scheme + '://example.com')).toBe(false);
    }
  });
  it('supports vpn:// on tachyon-core even without diagnosticsSystemInfo', () => {
    expect(supportsVpnUrl()).toBe(true);
    expect(validateVpnUrl(encode(conf)).valid).toBe(true);
    expect(validateProxyUrl(encode(conf)).valid).toBe(true);
  });
  it('compacts multiline vpn:// URIs and keeps fragments intact', () => {
    const full = encode(conf);
    const body = full.slice(6);
    const splitAt = Math.floor(body.length / 2);
    const multiline = `vpn://${body.slice(0, splitAt)}\n  ${body.slice(splitAt)}#My Server`;
    expect(compactVpnUri(multiline)).toBe(`${full}#My Server`);
    expect(validateVpnUrl(multiline).valid).toBe(true);
    expect(validateProxyUrl(multiline).valid).toBe(true);
  });
  it('inflates 0x000000FF Amnezia header streams synchronously and rejects invalid inner payloads', () => {
    const header = Buffer.from([0x00, 0x00, 0x00, 0xff]);
    const validPayload = Buffer.concat([
      header,
      deflateSync(Buffer.from(conf)),
    ]);
    expect(
      validateVpnUrl('vpn://' + validPayload.toString('base64url')).valid,
    ).toBe(true);

    const noPeerConf = `[Interface]\nPrivateKey = ${key}\nAddress = 10.77.0.2/32\n`;
    const invalidInnerPayload = Buffer.concat([
      header,
      deflateSync(Buffer.from(noPeerConf)),
    ]);
    expect(
      validateVpnUrl('vpn://' + invalidInnerPayload.toString('base64url'))
        .valid,
    ).toBe(false);
  });
  it('substitutes $REMOTE_HOST and $SERVER_IP_ADDRESS placeholders from container metadata', () => {
    const withRemoteHost = {
      defaultContainer: 'amnezia-awg2',
      containers: [
        {
          container: 'amnezia-awg2',
          awg: {
            hostName: '203.0.113.10',
            last_config: JSON.stringify({
              config: conf.replace('[2001:db8::1]', '$REMOTE_HOST'),
            }),
          },
        },
      ],
    };
    expect(validateVpnUrl(encode(JSON.stringify(withRemoteHost))).valid).toBe(
      true,
    );

    const withServerIp = {
      defaultContainer: 'amnezia-awg',
      hostName: '203.0.113.11',
      containers: [
        {
          container: 'amnezia-awg',
          awg: {
            last_config: JSON.stringify({
              config: conf.replace('[2001:db8::1]', '$SERVER_IP_ADDRESS'),
            }),
          },
        },
      ],
    };
    expect(validateVpnUrl(encode(JSON.stringify(withServerIp))).valid).toBe(
      true,
    );

    const missingHost = {
      defaultContainer: 'amnezia-awg',
      containers: [
        {
          container: 'amnezia-awg',
          awg: {
            last_config: JSON.stringify({
              config: conf.replace('[2001:db8::1]:51820', '$REMOTE_HOST'),
            }),
          },
        },
      ],
    };
    expect(validateVpnUrl(encode(JSON.stringify(missingHost))).valid).toBe(
      false,
    );

    const substitutedEndpoint = {
      defaultContainer: 'amnezia-awg',
      hostName: '203.0.113.12:51820',
      containers: [
        {
          container: 'amnezia-awg',
          awg: {
            last_config: JSON.stringify({
              config: conf.replace('[2001:db8::1]:51820', '$REMOTE_HOST'),
            }),
          },
        },
      ],
    };
    expect(
      validateVpnUrl(encode(JSON.stringify(substitutedEndpoint))).valid,
    ).toBe(true);
  });
  it('synthesizes missing [Peer] block from container settings metadata', () => {
    const ifaceOnly = `[Interface]\nPrivateKey = ${key}\nAddress = 10.77.0.2/32\nJc = 4\n`;
    const payload = {
      defaultContainer: 'amnezia-awg',
      hostName: '203.0.113.20',
      containers: [
        {
          container: 'amnezia-awg',
          awg: {
            port: 51820,
            last_config: JSON.stringify({
              config: ifaceOnly,
              server_pub_key: key,
              psk_key: key,
            }),
          },
        },
      ],
    };
    expect(validateVpnUrl(encode(JSON.stringify(payload))).valid).toBe(true);

    const missingPeerKey = {
      defaultContainer: 'amnezia-awg',
      hostName: '203.0.113.20',
      containers: [
        {
          container: 'amnezia-awg',
          awg: {
            port: 51820,
            last_config: JSON.stringify({
              config: ifaceOnly,
            }),
          },
        },
      ],
    };
    expect(validateVpnUrl(encode(JSON.stringify(missingPeerKey))).valid).toBe(
      false,
    );
  });
  it('rejects Amnezia Cloud API keys (api_config / api_key) with descriptive guidance', () => {
    for (const cloudObj of [
      { api_config: 'https://api.example.com/v1', api_key: 'tok-123' },
      { api_config: { endpoint: 'https://api.example.com/v1' } },
      { api_key: 'tok-456' },
      { cloud_api_key: 'cloud-tok-789', protocol: 'cloud' },
      { api_endpoint: 'https://gw.example.com', auth_data: { api_key: 'k' } },
    ]) {
      expect(isAmneziaPremiumVpnKey(encode(JSON.stringify(cloudObj)))).toBe(
        true,
      );
      const res = validateVpnUrl(encode(JSON.stringify(cloudObj)));
      expect(res.valid).toBe(false);
      expect(res.message).toContain('Amnezia Cloud API');
      expect(res.message).toContain('Amnezia Premium');
    }
  });
  it('validates Amnezia Premium vpn:// keys (v1 and v2) and rejects static configs', () => {
    const v2Key = encode(
      JSON.stringify({
        api_config: {
          api_endpoint: 'https://gw.example.invalid/v1',
          gateway_public_key:
            '-----BEGIN PUBLIC KEY-----\nTEST\n-----END PUBLIC KEY-----',
        },
        auth_data: { api_key: 'prem-key-v2' },
        service_type: 'amnezia-premium',
        available_countries: [
          {
            country_code: 'DE',
            country_name: 'Germany',
            protocols: ['awg', 'xray'],
          },
        ],
      }),
    );
    expect(isAmneziaPremiumVpnKey(v2Key)).toBe(true);
    expect(validateAmneziaPremiumVpnUrl(v2Key).valid).toBe(true);

    // Multiline wrapped and compressed 0x000000FF envelope
    const header = Buffer.from([0x00, 0x00, 0x00, 0xff]);
    const v2Json = JSON.stringify({
      api_endpoint: 'https://gw.example.invalid',
      auth_data: { api_key: 'prem-compressed' },
    });
    const compressed =
      'vpn://' +
      Buffer.concat([header, deflateSync(Buffer.from(v2Json))]).toString(
        'base64url',
      );
    const splitAt = Math.floor(compressed.length / 2);
    const wrapped = `${compressed.slice(0, splitAt)}\n  ${compressed.slice(splitAt)}#MyPremium`;
    expect(isAmneziaPremiumVpnKey(wrapped)).toBe(true);
    expect(validateAmneziaPremiumVpnUrl(wrapped).valid).toBe(true);

    // Legacy v1 cloud_api_key requires endpoint override if api_endpoint is absent
    const v1Key = encode(
      JSON.stringify({
        cloud_api_key: 'legacy-cloud-key',
        protocol: 'cloud',
        name: 'Legacy Cloud',
      }),
    );
    expect(isAmneziaPremiumVpnKey(v1Key)).toBe(true);
    expect(validateAmneziaPremiumVpnUrl(v1Key).valid).toBe(false);
    expect(
      validateAmneziaPremiumVpnUrl(v1Key, { hasEndpointOverride: true }).valid,
    ).toBe(true);

    // Static AWG configs are not Amnezia Premium keys
    expect(isAmneziaPremiumVpnKey(encode(conf))).toBe(false);
    expect(validateAmneziaPremiumVpnUrl(encode(conf)).valid).toBe(false);
    expect(validateAmneziaPremiumVpnUrl('').valid).toBe(false);
    expect(validateAmneziaPremiumVpnUrl('https://example.com').valid).toBe(
      false,
    );
    expect(
      validateAmneziaPremiumVpnUrl(
        encode(
          JSON.stringify({
            api_endpoint: 'ftp://bad',
            auth_data: { api_key: 'k' },
          }),
        ),
      ).valid,
    ).toBe(false);
  });
  it('splits wrapped multiline vpn:// links and .conf blocks via splitAmneziaTextEntries', () => {
    const full1 = encode(conf);
    const body1 = full1.slice(6);
    const mid1 = Math.floor(body1.length / 2);
    const wrapped1 = `vpn://${body1.slice(0, mid1)}\n${body1.slice(mid1)}`;

    const single = splitAmneziaTextEntries(wrapped1);
    expect(single.confBody).toBe('');
    expect(single.vpnLinks).toEqual([full1]);
    expect(single.entries).toEqual([full1]);

    const full2 = encode(conf.replace('51820', '51821'));
    const body2 = full2.slice(6);
    const mid2 = Math.floor(body2.length / 2);
    const multiText = [
      conf.trim(),
      '',
      `vpn://${body1.slice(0, mid1)}`,
      `  ${body1.slice(mid1)}#First Node`,
      `vpn://${body2.slice(0, mid2)}`,
      `${body2.slice(mid2)}`,
    ].join('\n');

    const mixed = splitAmneziaTextEntries(multiText, 'CustomAWG');
    expect(mixed.confBody).toBe(conf.trim());
    expect(mixed.vpnLinks).toEqual([`${full1}#First Node`, full2]);
    expect(mixed.entries).toEqual([
      JSON.stringify({ name: 'CustomAWG', config: conf.trim() }),
      `${full1}#First Node`,
      full2,
    ]);
  });
});
