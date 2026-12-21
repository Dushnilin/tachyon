import { describe, expect, it } from 'vitest';
import {
  createBackupWanPreset,
  createCustomProfilePreset,
  createWhitelistPreset,
  formatProfileLabel,
  formatProfileTrigger,
  normalizeModeOverrides,
  parseModeOverridesJson,
  serializeModeOverridesJson,
  slugifyProfileName,
} from '../routingProfiles';

describe('routingProfiles helpers', () => {
  it('slugifies Russian and collision names safely', () => {
    expect(slugifyProfileName('Резерв WAN')).toBe('rezerv-wan');
    expect(slugifyProfileName('rule')).toBe('custom');
    expect(slugifyProfileName('backup', ['backup'])).toBe('backup_2');
  });

  it('builds one-click presets for backup WAN and whitelist modes', () => {
    const backup = createBackupWanPreset([], 'wanb');
    expect(backup.id).toBe('backup');
    expect(backup.trigger_mode).toBe('wan_backup');
    expect(backup.trigger_ifaces).toEqual(['wanb']);
    expect(backup.routing_strategy_override).toBe('');

    const wl = createWhitelistPreset([backup], 'sec_vpn');
    expect(wl.id).toBe('whitelist');
    expect(wl.trigger_mode).toBe('manual');
    expect(wl.routing_strategy_override).toBe('full_tunnel');
    expect(wl.default_tunnel_section).toBe('sec_vpn');

    const custom = createCustomProfilePreset([backup, wl]);
    expect(custom.id).toBe('scenario_3');
  });

  it('normalizes and roundtrips SectionModeOverride lists cleanly', () => {
    const input = [
      {
        mode: 'backup',
        behavior: 'section' as const,
        target_section_id: 'sec_lte',
        target_outbound: 'ignored',
      },
      {
        mode: 'whitelist',
        behavior: 'inherit' as const,
        target_section_id: '',
        target_outbound: '',
      },
      {
        mode: 'broken',
        behavior: 'section' as const,
        target_section_id: '',
        target_outbound: '',
      },
    ];
    const clean = normalizeModeOverrides(input);
    expect(clean).toEqual([
      {
        mode: 'backup',
        behavior: 'section',
        target_section_id: 'sec_lte',
        target_outbound: '',
      },
    ]);
    const serialized = serializeModeOverridesJson(input);
    expect(parseModeOverridesJson(serialized)).toEqual(clean);
    expect(serializeModeOverridesJson([])).toBe('');
  });

  it('formats trigger descriptions and active labels', () => {
    const backup = createBackupWanPreset([], 'wanb');
    expect(formatProfileTrigger(backup, true)).toContain('резерв');
    expect(
      formatProfileLabel(
        {
          active_profile: 'backup',
          mode: 'auto',
          reason: 'mwan3: wanb',
          profiles: [backup],
        },
        true,
      ),
    ).toBe('Резервный WAN');
  });
});
