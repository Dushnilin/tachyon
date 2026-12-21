import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const settingsTsPath = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  '../../views/settings.ts',
);

describe('Tachyon TV settings panel controls', () => {
  it('re-enables Tachyon TV action buttons after callApi completes and preserves status on discover', () => {
    const src = fs.readFileSync(settingsTsPath, 'utf8');
    const tvPanelStart = src.indexOf("'_tachyon_tv_skip_panel'");
    expect(tvPanelStart).toBeGreaterThan(-1);
    const panelSlice = src.slice(tvPanelStart, tvPanelStart + 25000);

    expect(panelSlice).toMatch(
      /finally\s*\{\s*busy\s*=\s*false;\s*syncActionButtons\(\);\s*\}/,
    );
    expect(panelSlice).toMatch(
      /callApi\(\s*'\/api\/tv-skip\/discover',\s*'GET',\s*null,\s*false,\s*false,?\s*\)/,
    );
  });
});
