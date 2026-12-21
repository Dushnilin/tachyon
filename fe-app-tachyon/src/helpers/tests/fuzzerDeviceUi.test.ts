import { describe, expect, it } from 'vitest';
import {
  buildFuzzerApplyDevicePayload,
  inferDeviceProfileFromClient,
  resolveEffectiveDeviceProfile,
} from '../fuzzerDeviceUi';

describe('fuzzerDeviceUi helpers', () => {
  it('infers device profile from LAN hostname hints', () => {
    expect(inferDeviceProfileFromClient({ hostname: 'LGwebOSTV' })).toBe(
      'smart_tv',
    );
    expect(inferDeviceProfileFromClient({ hostname: 'PlayStation-5' })).toBe(
      'console',
    );
    expect(inferDeviceProfileFromClient({ hostname: 'iPhone-Ivan' })).toBe(
      'mobile_ios',
    );
    expect(inferDeviceProfileFromClient({ hostname: 'Redmi-Note-12' })).toBe(
      'mobile_android',
    );
    expect(inferDeviceProfileFromClient({ hostname: 'Workstation-PC' })).toBe(
      'desktop',
    );
    expect(inferDeviceProfileFromClient({ hostname: 'unknown-host' })).toBe(
      'auto',
    );
  });

  it('builds deduplicated per-device apply payload with inferred profile fallback', () => {
    const devices = [
      {
        ip: '192.168.1.50',
        mac: 'aa:bb:cc:dd:ee:01',
        name: 'Samsung-TV',
        inferredProfile: 'smart_tv',
      },
      {
        ip: '192.168.1.51',
        mac: 'aa:bb:cc:dd:ee:02',
        name: 'LG-WebOS',
        inferredProfile: 'smart_tv',
      },
    ];
    expect(resolveEffectiveDeviceProfile('auto', devices)).toBe('smart_tv');
    expect(resolveEffectiveDeviceProfile('desktop', devices)).toBe('desktop');

    const payload = buildFuzzerApplyDevicePayload({
      args: 'preset=tv_clean',
      selectedProfile: 'auto',
      selectedDevices: devices,
      target: 'youtube_suite',
      baseSectionId: 'sec_youtube',
      strategyName: 'TV Clean Split',
    });
    expect(payload).toEqual({
      args: 'preset=tv_clean',
      device_profile: 'smart_tv',
      device_label: 'Samsung-TV +1',
      source_ips: ['192.168.1.50', '192.168.1.51'],
      source_macs: ['aa:bb:cc:dd:ee:01', 'aa:bb:cc:dd:ee:02'],
      target: 'youtube_suite',
      base_section_id: 'sec_youtube',
      strategy_name: 'TV Clean Split',
    });
  });
});
