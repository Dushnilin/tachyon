import { describe, expect, it } from 'vitest';
import {
  applyAmneziaConfTextUpdate,
  applyAmneziaFileUpload,
  dedupeAmneziaEntries,
  detectAwgVersionFromConf,
  extractWarpAwgFields,
  parseAmneziaEntryMeta,
  parseAwgConfigText,
  promoteAmneziaEntryToPrimary,
  removeAmneziaEntryAt,
  splitWgAddresses,
} from '../amneziaConfigList';
import { splitAmneziaTextEntries } from '../../validators/validateVpnUrl';

const SAMPLE_CONF_A = [
  '[Interface]',
  'PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=',
  'Address = 10.8.0.2/32',
  'Jc = 4',
  '[Peer]',
  'PublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=',
  'Endpoint = 198.51.100.10:51820',
].join('\n');

const SAMPLE_CONF_B = [
  '[Interface]',
  'PrivateKey = CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC=',
  'Address = 10.8.0.3/32',
  '[Peer]',
  'PublicKey = DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD=',
  'Endpoint = 203.0.113.20:51821',
].join('\n');

describe('amneziaConfigList', () => {
  it('replaces existing config when pasting new AWG text by default', () => {
    const oldEntry = JSON.stringify({
      name: 'YOUTUBE_AWG',
      config: SAMPLE_CONF_A,
    });
    const res = applyAmneziaConfTextUpdate({
      currentConfigs: [oldEntry],
      pastedText: SAMPLE_CONF_B,
      defaultName: 'YOUTUBE_AWG',
      appendMode: false,
      splitEntries: splitAmneziaTextEntries,
    });

    expect(res.clearText).toBe(true);
    expect(res.nextConfigs).toHaveLength(1);
    const meta = parseAmneziaEntryMeta(res.nextConfigs[0], 0);
    expect(meta.endpoint).toBe('203.0.113.20:51821');
    expect(meta.protocol).toBe('WireGuard');
  });

  it('appends new config without duplicates only when appendMode is enabled', () => {
    const oldEntry = JSON.stringify({ name: 'WARP_1', config: SAMPLE_CONF_A });
    const res = applyAmneziaConfTextUpdate({
      currentConfigs: [oldEntry],
      pastedText: SAMPLE_CONF_B,
      defaultName: 'WARP_2',
      appendMode: true,
      splitEntries: splitAmneziaTextEntries,
    });

    expect(res.nextConfigs).toHaveLength(2);
    expect(parseAmneziaEntryMeta(res.nextConfigs[0], 0).endpoint).toBe(
      '198.51.100.10:51820',
    );
    expect(parseAmneziaEntryMeta(res.nextConfigs[1], 1).endpoint).toBe(
      '203.0.113.20:51821',
    );

    const dup = applyAmneziaConfTextUpdate({
      currentConfigs: res.nextConfigs,
      pastedText: SAMPLE_CONF_B,
      defaultName: 'WARP_2_DUP',
      appendMode: true,
      splitEntries: splitAmneziaTextEntries,
    });
    expect(dup.nextConfigs).toHaveLength(2);
  });

  it('keeps currentConfigs unchanged when pastedText is empty', () => {
    const oldEntry = JSON.stringify({ name: 'WARP_1', config: SAMPLE_CONF_A });
    const res = applyAmneziaConfTextUpdate({
      currentConfigs: [oldEntry],
      pastedText: '   \n  ',
      defaultName: 'WARP_1',
      appendMode: false,
      splitEntries: splitAmneziaTextEntries,
    });

    expect(res.clearText).toBe(true);
    expect(res.nextConfigs).toEqual([oldEntry]);
  });

  it('replaces on file upload by default and appends when appendMode is true', () => {
    const oldEntry = JSON.stringify({ name: 'old', config: SAMPLE_CONF_A });
    const replaced = applyAmneziaFileUpload({
      currentConfigs: [oldEntry],
      loadedFiles: [{ name: 'new_warp', config: SAMPLE_CONF_B }],
      appendMode: false,
    });
    expect(replaced).toHaveLength(1);
    expect(parseAmneziaEntryMeta(replaced[0], 0).name).toBe('new_warp');

    const appended = applyAmneziaFileUpload({
      currentConfigs: [oldEntry],
      loadedFiles: [{ name: 'new_warp', config: SAMPLE_CONF_B }],
      appendMode: true,
    });
    expect(appended).toHaveLength(2);
  });

  it('removes individual entries and promotes selected entry to primary position', () => {
    const first = JSON.stringify({ name: 'first', config: SAMPLE_CONF_A });
    const second = JSON.stringify({ name: 'second', config: SAMPLE_CONF_B });

    const promoted = promoteAmneziaEntryToPrimary([first, second], 1);
    expect(promoted).toEqual([second, first]);

    const afterRemove = removeAmneziaEntryAt(promoted, 1);
    expect(afterRemove).toEqual([second]);
    expect(removeAmneziaEntryAt(afterRemove, 0)).toEqual([]);
  });

  it('parses AmneziaWG, WireGuard and vpn:// metadata and deduplicates identical bodies', () => {
    const a1 = JSON.stringify({ name: 'one', config: SAMPLE_CONF_A });
    const a2 = JSON.stringify({ name: 'two', config: `${SAMPLE_CONF_A}\n` });
    expect(dedupeAmneziaEntries([a1, a2])).toHaveLength(1);

    expect(parseAmneziaEntryMeta(a1, 0)).toMatchObject({
      name: 'one',
      endpoint: '198.51.100.10:51820',
      protocol: 'AmneziaWG',
      isVpnLink: false,
    });
    expect(parseAmneziaEntryMeta('vpn://AAAA1234', 1)).toMatchObject({
      name: 'Amnezia #2',
      protocol: 'Amnezia (vpn://)',
      isVpnLink: true,
    });
  });

  it('accumulates repeated Address lines, preserves # inside CPS tags, and ignores IP alias for AWG 3.1 detection', () => {
    const conf = [
      '[Interface]',
      'PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=',
      'Address = 172.16.0.2/32',
      'Address = fd00::2/128, 10.8.1.2/32',
      'I1 = <b 0x23><r 4> ; comment after tag',
      'I2 = <b 0x11#22>',
      'IP = 192.0.2.2/32',
      '[Peer]',
      'PublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=',
      'Endpoint = 198.51.100.10:51820 # peer comment',
    ].join('\n');
    const kv = parseAwgConfigText(conf);
    expect(splitWgAddresses(kv.address)).toEqual([
      '172.16.0.2/32',
      'fd00::2/128',
      '10.8.1.2/32',
    ]);
    expect(kv.i2).toBe('<b 0x11#22>');
    expect(kv.endpoint).toBe('198.51.100.10:51820');
    expect(detectAwgVersionFromConf(kv)).toBe('2.0');
    expect(
      detectAwgVersionFromConf({ ...kv, headerprotectionkey: 'KEY==' }),
    ).toBe('3.0');
    expect(detectAwgVersionFromConf({ ...kv, randomtrailers: '1' })).toBe(
      '3.1',
    );
  });

  it('extracts WARP/AWG fields from both short and awg_-prefixed keys and parses Reserved from .conf', () => {
    const conf = [
      '[Interface]',
      'PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=',
      'Address = 172.16.0.2/32',
      'Reserved = 98, 154, 54',
      '[Peer]',
      'PublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=',
      'Endpoint = 198.51.100.10:51820',
    ].join('\n');
    const kv = parseAwgConfigText(conf);
    expect(kv.reserved).toBe('98, 154, 54');

    expect(
      extractWarpAwgFields({
        jc: 4,
        jmin: 40,
        jmax: 70,
        s1: 0,
        s2: 0,
        h1: 1,
        i1: '<r 8>',
        awg_i2: '<b 0xc7>',
        reserved: [98, 154, 54],
      }),
    ).toEqual({
      awg_jc: '4',
      awg_jmin: '40',
      awg_jmax: '70',
      awg_s1: '0',
      awg_s2: '0',
      awg_h1: '1',
      awg_i1: '<r 8>',
      awg_i2: '<b 0xc7>',
      reserved: '98,154,54',
    });
  });
});
