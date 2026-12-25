import { describe, expect, it } from 'vitest';
import {
  isValidCidr,
  isValidDnsServer,
  isValidDomain,
  isValidHostPort,
  isValidHttpUrl,
  isValidIp,
  isValidIpv4,
  isValidIpv6,
} from './network';
import {
  validateAmneziaCountries,
  validateOutboundJson,
  validateProxyList,
  validateProxyUri,
} from './proxyUri';

describe('network validators', () => {
  it('validates IPv4, IPv6, and CIDR', () => {
    expect(isValidIpv4('192.168.1.1')).toBe(true);
    expect(isValidIpv4('256.1.1.1')).toBe(false);
    expect(isValidIpv4('01.2.3.4')).toBe(false);
    expect(isValidIpv6('2001:db8::1')).toBe(true);
    expect(isValidIpv6('::1')).toBe(true);
    expect(isValidIpv6('fe80::1%eth0')).toBe(true);
    expect(isValidIpv6('2001:::1')).toBe(false);
    expect(isValidIp('10.0.0.1')).toBe(true);
    expect(isValidIp('2001:db8::1')).toBe(true);
    expect(isValidCidr('10.0.0.0/8')).toBe(true);
    expect(isValidCidr('10.0.0.0/33')).toBe(false);
    expect(isValidCidr('2001:db8::/32')).toBe(true);
  });

  it('validates domains, URLs, host:port, and DNS servers', () => {
    expect(isValidDomain('example.com')).toBe(true);
    expect(isValidDomain('*.sub.example.org')).toBe(true);
    expect(isValidDomain('192.168.1.1')).toBe(false);
    expect(isValidDomain('localhost')).toBe(false);
    expect(isValidHttpUrl('https://example.com/sub')).toBe(true);
    expect(isValidHttpUrl('ftp://example.com')).toBe(false);
    expect(isValidHostPort('127.0.0.1:443')).toBe(true);
    expect(isValidHostPort('[::1]:8080')).toBe(true);
    expect(isValidHostPort('example.com:70000')).toBe(false);
    expect(isValidDnsServer('1.1.1.1')).toBe(true);
    expect(isValidDnsServer('tls://dns.quad9.net')).toBe(true);
    expect(isValidDnsServer('https://cloudflare-dns.com/dns-query')).toBe(true);
    expect(isValidDnsServer('quic://dns.adguard-dns.com')).toBe(true);
    expect(isValidDnsServer('not a dns')).toBe(false);
  });
});

describe('proxy URI and payload validators', () => {
  it('accepts supported proxy schemes and rejects unknown/malformed ones', () => {
    expect(
      validateProxyUri('vless://uuid@example.com:443?security=reality#DE').ok,
    ).toBe(true);
    expect(validateProxyUri('vmess://eyJhZGQiOiIxLjEuMS4xIn0=').ok).toBe(true);
    expect(validateProxyUri('trojan://pass@example.com:443#TR').ok).toBe(true);
    expect(validateProxyUri('ss://YWVzOjEyMw@example.com:8388#SS').ok).toBe(true);
    expect(validateProxyUri('hy2://pass@example.com:443#HY2').ok).toBe(true);
    expect(validateProxyUri('tuic://uuid:pass@example.com:443#TUIC').ok).toBe(true);
    expect(validateProxyUri('socks5://127.0.0.1:1080').ok).toBe(true);
    expect(validateProxyUri('vpn://AAAA').ok).toBe(true);
    expect(validateProxyUri('fptn://token123').ok).toBe(true);
    expect(validateProxyUri('ftp://example.com').ok).toBe(false);
    expect(validateProxyUri('plain-text').ok).toBe(false);
  });

  it('validates multiline proxy lists and outbound JSON', () => {
    const list = validateProxyList('# comment\nvless://id@host.io:443\nbad://x');
    expect(list.valid).toHaveLength(1);
    expect(list.errors).toHaveLength(1);
    expect(list.errors[0].line).toBe(3);

    expect(validateOutboundJson('{"type":"direct","tag":"d"}').ok).toBe(true);
    expect(validateOutboundJson('{"tag":"missing-type"}').ok).toBe(false);
    expect(validateOutboundJson('[1,2,3]').ok).toBe(false);
    expect(validateOutboundJson('{broken').ok).toBe(false);
  });

  it('enforces max 3 countries for Amnezia Premium', () => {
    expect(validateAmneziaCountries('')).toEqual({ ok: true, countries: [] });
    expect(validateAmneziaCountries('de, nl, de')).toEqual({
      ok: true,
      countries: ['DE', 'NL'],
    });
    const over = validateAmneziaCountries('DE, NL, US, JP');
    expect(over.ok).toBe(false);
    expect(over.countries).toEqual(['DE', 'NL', 'US']);
    expect(validateAmneziaCountries('123').ok).toBe(false);
  });
});
