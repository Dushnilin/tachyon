import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import {
  WARP_AUTO_DEFAULT_AWG_I1,
  WARP_AUTO_OVERRIDE_OPTION_KEYS,
} from '../warpAutoServiceUi';

const testDir = path.dirname(fileURLToPath(import.meta.url));

describe('outbounds WARP Auto Advanced contextual overrides', () => {
  const outboundsPath = path.resolve(testDir, '../../views/outbounds.ts');
  const src = fs.readFileSync(outboundsPath, 'utf8');

  it('registers all 21 override fields inside @tachyon-full-only without stale I1 placeholder', () => {
    expect(src).not.toContain('<b 0x1703030020><r 16>');
    expect(src).toContain(
      "uci.get(UCI_PACKAGE, sectionId, 'warp_auto_protocol')",
    );
    expect(src).toContain("'awg20'");
    expect(src).toContain("'_warp_auto_masque_section_hdr'");
    expect(src).toContain("'_warp_auto_awg_section_hdr'");

    for (const key of WARP_AUTO_OVERRIDE_OPTION_KEYS) {
      expect(src).toContain(`'${key}'`);
    }

    const strippedLight = src.replace(
      /\/\*\s*@tachyon-full-only:start\s*\*\/[\s\S]*?\/\*\s*@tachyon-full-only:end\s*\*\//g,
      '',
    );
    expect(strippedLight).not.toContain('_warp_auto_masque_section_hdr');
    expect(strippedLight).not.toContain('_warp_auto_awg_section_hdr');
    expect(strippedLight).not.toContain('warp_auto_awg_jc');
    expect(strippedLight).not.toContain('warp_auto_awg_s3');
    expect(WARP_AUTO_DEFAULT_AWG_I1).toContain('0x8580');
  });

  it('keeps conditional transport dependency groups and retain/rmempty semantics intact', () => {
    expect(src).toContain(
      "const warpAutoMasqueProtos = ['auto', 'masque', 'masque-h2']",
    );
    expect(src).toContain(
      "const warpAutoAwgBaseProtos = ['auto', 'awg20', 'awg31']",
    );
    expect(src).toContain("const warpAutoAwg31Protos = ['auto', 'awg31']");
    expect(src).toContain('opt.optional = true;');
    expect(src).toContain('opt.rmempty = true;');
    expect(src).toContain('opt.retain = true;');
    expect(src).toContain('o.optional = true;');
    expect(src).toContain('o.rmempty = true;');
    expect(src).toContain('o.retain = true;');
  });
});
