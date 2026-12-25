import { describe, expect, it, afterEach } from 'vitest';
import { maskPrivateText, setPrivacyMode } from './privacy';

describe('privacy mode (Alt+P)', () => {
  afterEach(() => {
    setPrivacyMode(false);
  });

  it('masks private IPs, UUIDs, and proxy URIs while keeping check URLs visible', () => {
    setPrivacyMode(true);
    expect(maskPrivateText('https://www.gstatic.com/generate_204')).toBe(
      'https://www.gstatic.com/generate_204',
    );
    expect(maskPrivateText('http://cp.cloudflare.com/generate_204')).toBe(
      'http://cp.cloudflare.com/generate_204',
    );
    expect(maskPrivateText('DNS 1.1.1.1 and 8.8.8.8')).toBe(
      'DNS 1.1.1.1 and 8.8.8.8',
    );
    expect(maskPrivateText('Server 203.0.113.42')).toBe(
      'Server •••.•••.•••.•••',
    );
    expect(maskPrivateText('vless://abc@example.com:443#node')).toBe('•••://•••');
    expect(
      maskPrivateText('id=11111111-2222-3333-4444-555555555555'),
    ).toBe('id=••••••••-••••-••••-••••-••••••••••••');
  });

  it('returns raw text when privacy mode is disabled', () => {
    setPrivacyMode(false);
    expect(maskPrivateText('Server 203.0.113.42')).toBe('Server 203.0.113.42');
  });
});
