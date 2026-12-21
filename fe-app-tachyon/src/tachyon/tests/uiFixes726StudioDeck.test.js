import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const testDir = path.dirname(fileURLToPath(import.meta.url));

describe('issue #726 studioDeck wizard direction & reload guards', () => {
  it('passes inbound initialDirection for server wizard and reloads uci when map.data misses newly added section', () => {
    const studioDeckSrc = fs.readFileSync(
      path.resolve(testDir, '../studioDeck.ts'),
      'utf8',
    );
    expect(studioDeckSrc).toContain(
      "initialDirection: type === 'server' ? 'inbound' : 'outbound'",
    );
    expect(studioDeckSrc).toContain(
      'await Promise.resolve(uci.unload(UCI_PACKAGE))',
    );
    expect(studioDeckSrc).toContain(
      'await Promise.resolve(uci.load(UCI_PACKAGE))',
    );
  });
});
