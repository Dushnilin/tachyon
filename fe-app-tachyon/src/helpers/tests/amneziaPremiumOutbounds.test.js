import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse } from '@babel/parser';
import traverseModule from '@babel/traverse';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';

const traverse =
  typeof traverseModule?.default === 'function'
    ? traverseModule.default
    : traverseModule;

const testsDir = path.dirname(fileURLToPath(import.meta.url));
const viewsDir = path.resolve(testsDir, '../../views');

function readViewSource(name) {
  return fs.readFileSync(path.join(viewsDir, name), 'utf8');
}

function parseTsAst(source) {
  return parse(source, {
    sourceType: 'module',
    plugins: ['typescript'],
    allowReturnOutsideFunction: true,
  });
}

function extractFunctionDecl(ast, source, name) {
  let slice = '';
  traverse(ast, {
    FunctionDeclaration(p) {
      if (
        p.node.id?.name === name &&
        p.node.start != null &&
        p.node.end != null
      ) {
        slice = source.slice(p.node.start, p.node.end);
        p.stop();
      }
    },
  });
  if (!slice) {
    throw new Error(`FunctionDeclaration ${name} not found`);
  }
  return slice;
}

function transpileSnippet(code) {
  return ts.transpileModule(code, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.None,
    },
  }).outputText;
}

function buildOutboundsHelpers(uciData) {
  const src = readViewSource('outbounds.ts');
  const ast = parseTsAst(src);
  const helperNames = [
    'parseAmneziaPremiumMeta',
    'getAmneziaPremiumLocations',
    'getAmneziaPremiumProtocols',
    'formatAmneziaPremiumExpiry',
    'isAmneziaPremiumExpired',
    'formatAmneziaPremiumTimestamp',
    'getEffectiveAmneziaPremiumMeta',
    'shortenMiddle',
    'summarizeOutboundSource',
    'buildAmneziaPremiumSummaryBadgesHtml',
  ];
  const snippets = helperNames.map((n) => extractFunctionDecl(ast, src, n));
  const code = transpileSnippet(`
    const amneziaPremiumLiveMetaBySection = new Map();
    const UCI_PACKAGE = 'tachyon';
    const uci = {
      get(_pkg, sid, opt) {
        return uciData[sid] ? uciData[sid][opt] : undefined;
      },
    };
    const _ = (s) => s;
    const _tr = (_ru, en) => en;
    const asArray = (v) => Array.isArray(v) ? v : v ? [v] : [];
    const asRawList = (v) => Array.isArray(v) ? v : v ? [v] : [];
    const escapeHtml = (s) => String(s || '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
    const main = {};
    ${snippets.join('\n')}
    return {
      summarizeOutboundSource,
      buildAmneziaPremiumSummaryBadgesHtml,
      getAmneziaPremiumLocations,
      getAmneziaPremiumProtocols,
    };
  `);
  return new Function('uciData', code)(uciData);
}

describe('amnezia_premium UI helpers', () => {
  it('summarizes amnezia_premium sources across unconfigured, pending, active, and error states', () => {
    const { summarizeOutboundSource, buildAmneziaPremiumSummaryBadgesHtml } =
      buildOutboundsHelpers({
        src_empty: {
          source_type: 'amnezia_premium',
        },
        src_pending: {
          source_type: 'amnezia_premium',
          amnezia_premium_key: 'vpn://pending',
          amnezia_premium_protocol: 'awg',
        },
        src_active: {
          source_type: 'amnezia_premium',
          amnezia_premium_key: 'vpn://active',
          amnezia_premium_protocol: 'all',
          node_prefix: 'Prem',
          amnezia_premium_meta: JSON.stringify({
            subscription_status: 'active',
            end_date: '2028-04-15T00:00:00Z',
            active_device_count: 2,
            max_device_count: 5,
            locations: [
              {
                country_code: 'DE',
                country_name: 'Germany',
                protocols: ['awg', 'vless'],
              },
              {
                country_code: 'NL',
                country_name: 'Netherlands',
                protocols: ['awg'],
              },
            ],
          }),
        },
        src_err: {
          source_type: 'amnezia_premium',
          amnezia_premium_key: 'vpn://err',
          amnezia_premium_meta: {
            subscription_status: 'expired',
            last_error: 'gateway timeout',
          },
        },
      });

    expect(summarizeOutboundSource('src_empty')).toBe(
      'Amnezia Premium (auto · Not set)',
    );
    expect(summarizeOutboundSource('src_pending')).toBe(
      'Amnezia Premium (awg · Pending sync)',
    );
    expect(summarizeOutboundSource('src_active')).toBe(
      'Amnezia Premium (all · active · until 2028-04-15 · 2/5 devices · 2 loc.) [Prefix: Prem]',
    );
    expect(summarizeOutboundSource('src_err')).toBe(
      'Amnezia Premium (auto · expired · error: gateway timeout)',
    );

    const html = buildAmneziaPremiumSummaryBadgesHtml('src_active');
    expect(html).toContain('active');
    expect(html).toContain('until 2028-04-15');
    expect(html).toContain('2/5 devices');
    expect(html).toContain('DE(awg/vless), NL(awg)');
  });

  it('returns Amnezia Premium label from section.ts getSourceTypeLabel', () => {
    const src = readViewSource('section.ts');
    const ast = parseTsAst(src);
    const fnCode = extractFunctionDecl(ast, src, 'getSourceTypeLabel');
    const code = transpileSnippet(`
      const _ = (s) => s;
      ${fnCode}
      return getSourceTypeLabel;
    `);
    const getSourceTypeLabel = new Function(code)();
    expect(getSourceTypeLabel('amnezia_premium')).toBe('Amnezia Premium');
    expect(getSourceTypeLabel('amnezia_config')).toBe('AmneziaWG');
  });
});
