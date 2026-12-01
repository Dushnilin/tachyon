import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

// The LuCI view cannot be imported, so the real functions are cut out of the
// source and run against a stand-in for the LuCI form option.
const testDirectory = path.dirname(fileURLToPath(import.meta.url));
const settingsSource = fs.readFileSync(
  path.resolve(testDirectory, '../../views/settings.ts'),
  'utf8',
);

function extract(name) {
  const start = settingsSource.indexOf(`function ${name}(`);
  if (start === -1) {
    throw new Error(`${name} not found in settings.ts`);
  }
  const end = settingsSource.indexOf('\n}\n', start);
  return settingsSource.slice(start, end + 2);
}

function load(stored, offered) {
  const uciValues = { settings: { download_lists_via_proxy_section: stored } };
  const factory = new Function(
    'uci',
    'UCI_PACKAGE',
    '_',
    'refreshDownloadSectionChoices',
    [
      extract('_tr'),
      extract('keepMissingSectionChoice'),
      extract('missingSectionError'),
      extract('configureDownloadSectionOption'),
      'return configureDownloadSectionOption;',
    ].join('\n'),
  );
  const configure = factory(
    {
      get: (_package, sectionId, optionName) =>
        uciValues[sectionId]?.[optionName],
      set: () => undefined,
      unset: () => undefined,
    },
    'tachyon',
    (s) => s,
    (option) => {
      option.keylist = [];
      option.vallist = [];
      for (const [key, label] of offered) {
        option.value(key, label);
      }
    },
  );
  const option = {
    keylist: [],
    vallist: [],
    value(key, label) {
      this.keylist.push(key);
      this.vallist.push(label);
    },
  };
  configure(option, 'download_lists_via_proxy_section', {});
  const loaded = option.load('settings');
  return { option, loaded };
}

describe('section pickers keep a stored section that is no longer offered', () => {
  it('shows a deleted/disabled section by name instead of the first offered one', () => {
    const { option, loaded } = load('Main', [
      ['VPN', 'VPN'],
      ['AI', 'AI'],
    ]);
    expect(loaded).toBe('Main');
    expect(option.keylist).toEqual(['VPN', 'AI', 'Main']);
    expect(option.vallist[2]).toContain('Main');
    expect(option.vallist[2]).toMatch(/not found or disabled|не найдена/);
  });

  it('fails validation on the missing section and passes on a working one', () => {
    const { option } = load('Main', [['VPN', 'VPN']]);
    expect(option.validate('settings', 'Main')).not.toBe(true);
    expect(String(option.validate('settings', 'Main'))).toContain('Main');
    expect(option.validate('settings', 'VPN')).toBe(true);
    expect(option.validate('settings', '')).not.toBe(true);
  });

  it('adds nothing when the stored section is offered', () => {
    const { option } = load('VPN', [
      ['VPN', 'VPN'],
      ['AI', 'AI'],
    ]);
    expect(option.keylist).toEqual(['VPN', 'AI']);
    expect(option.validate('settings', 'VPN')).toBe(true);
  });

  it('the default tunnel picker keeps a missing section too', () => {
    expect(extract('configureDefaultTunnelSectionOption')).toContain(
      'keepMissingSectionChoice(this, stored)',
    );
  });
});
