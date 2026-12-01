import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const testDir = path.dirname(fileURLToPath(import.meta.url));
const settingsPath = path.resolve(testDir, '../../views/settings.ts');
const storePath = path.resolve(testDir, '../../../../src/store.rs');

describe('router connections monitoring toggle', () => {
  const settingsSource = fs.readFileSync(settingsPath, 'utf8');
  const storeSource = fs.readFileSync(storePath, 'utf8');

  it('declares a network flag persisted through the standard settings UCI option', () => {
    const start = settingsSource.indexOf("'show_router_connections'");
    expect(start).toBeGreaterThan(-1);

    const block = settingsSource.slice(start - 300, start + 700);
    expect(block).toContain("'network'");
    expect(block).toContain('form.Flag');
    expect(block).toContain("o.default = '0'");
    expect(block).toContain('o.rmempty = false');
    expect(block).not.toContain('o.write =');
  });

  it('store reads the UCI option and keeps the default disabled', () => {
    expect(storeSource).toContain('pub show_router_connections: bool');
    expect(storeSource).toContain('b.opt("show_router_connections")');
    expect(storeSource).toContain('show_router_connections: false');
    expect(storeSource).toMatch(
      /#\[serde\(default\)\]\s*pub show_router_connections: bool/,
    );
  });
});
