/// <reference types="vite/client" />
import ts from 'typescript';
import { describe, expect, it } from 'vitest';
import localDevicesSource from '../../views/local_devices.ts?raw';

function loadLocalDevicesModule() {
  const transpiled = ts.transpileModule(localDevicesSource, {
    fileName: 'local_devices.ts',
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      newLine: ts.NewLineKind.LineFeed,
    },
  }).outputText;

  const runnable = transpiled.replace(
    /export default baseclass\.extend\(EntryPoint\);?/,
    'return EntryPoint;',
  );

  const validateIP = (val: string) => ({
    valid:
      /^(?:\d{1,3}\.){3}\d{1,3}$/.test(val) ||
      (/^[0-9a-fA-F:]+$/.test(val) && val.includes(':')),
  });

  const factory = new Function(
    'baseclass',
    'rpc',
    'ui',
    'uci',
    'main',
    '_',
    runnable,
  );

  return factory(
    { extend: (obj: unknown) => obj },
    { declare: () => () => Promise.resolve({}) },
    {},
    {},
    { validateIP },
    (s: string) => s,
  );
}

describe('local_devices offline MAC/IP rule preservation', () => {
  it('includes offline hostHints entries even when ipaddrs is empty', () => {
    const mod = loadLocalDevicesModule();
    const choices = mod.buildLocalDeviceChoices(
      {
        'AA:BB:CC:DD:EE:01': {
          name: 'Living Room TV',
          ipaddrs: [],
          offline: true,
        },
        '11:22:33:44:55:66': {
          name: 'Laptop',
          ipaddrs: ['192.168.1.25'],
        },
      },
      { dhcp_leases: [] },
      [],
      [],
    );

    expect(choices['aa:bb:cc:dd:ee:01']).toBe(
      'MAC: aa:bb:cc:dd:ee:01 — Living Room TV (not seen now)',
    );
    expect(choices['11:22:33:44:55:66']).toBe(
      'MAC: 11:22:33:44:55:66 — Laptop',
    );
    expect(choices['192.168.1.25']).toBe('IP: 192.168.1.25 — Laptop');
  });

  it('keeps saved offline MAC and IP rules in choices without overwriting online entries', () => {
    const mod = loadLocalDevicesModule();
    const base = {
      '11:22:33:44:55:66': 'MAC: 11:22:33:44:55:66 — Laptop',
      '192.168.1.25': 'IP: 192.168.1.25 — Laptop',
    };

    const merged = mod.mergeSavedValuesIntoDeviceChoices(
      base,
      ['11:22:33:44:55:66', 'AA-BB-CC-DD-EE-02', '192.168.1.99'],
      'не в сети',
    );

    expect(merged['11:22:33:44:55:66']).toBe('MAC: 11:22:33:44:55:66 — Laptop');
    expect(merged['aa:bb:cc:dd:ee:02']).toBe(
      'MAC: aa:bb:cc:dd:ee:02 — не в сети',
    );
    expect(merged['192.168.1.99']).toBe('IP: 192.168.1.99 — не в сети');
  });
});
