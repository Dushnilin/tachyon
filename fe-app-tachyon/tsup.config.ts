import { defineConfig } from 'tsup';
import fs from 'fs';
import path from 'path';

const edition =
    (process.env.TACHYON_EDITION || 'full').toLowerCase() === 'light'
        ? 'light'
        : 'full';
const viewsOutDir =
    edition === 'light'
        ? '../luci-app-tachyon-light/htdocs/luci-static/resources/view/tachyon'
        : '../luci-app-tachyon/htdocs/luci-static/resources/view/tachyon';

const LIGHT_STUB_MODULES: Record<string, string> = {
    'src/tachyon/tabs/dashboard/inboundServers': `
export function resetInboundTrafficStateForTests() {}
export function extractServerInboundSectionId() { return null; }
export function getConfiguredServerInbounds() { return []; }
export function hasEnabledNativeTailscaleServer() { return false; }
export function computeInboundsRuntimeSummary() {
  return {
    enabledCount: 0,
    totalCount: 0,
    activeInboundsCount: 0,
    totalActiveConns: 0,
    totalActiveClients: 0,
    totalUpload: 0,
    totalDownload: 0,
    totalUpSpeed: 0,
    totalDownSpeed: 0,
    bySection: new Map(),
  };
}
export function switchToServersTab() { return false; }
export function navigateToServerInbound() { return false; }
export function formatActiveServersCount() { return ''; }
export function showInboundClientsModal() {}
export function renderCollapsibleInboundsBlock() {}
export function renderInboundServersDashboardWidget() {}
export function renderServerTabInboundsOverview() {}
export function openServerInfoModalForSection() { return false; }
export function openServerClientsModalForSection() { return false; }
export function openServerSubscriptionModal() { return false; }
export function stopServerTabLifecycle() {}
export function registerServerSectionController() {}
`,
    'src/tachyon/tabs/diagnostic/partials/renderStrategyFuzzerModal': `
export function renderStrategyFuzzerModal() {}
`,
    'src/tachyon/tabs/diagnostic/partials/renderAiDoctorModal': `
export const FIX_LABELS = {};
export function getAiDoctorHistory() { return []; }
export function saveAiDoctorHistory() {}
export function getFixLabel(c) { return c; }
export function getDeviceIcon() {
  return typeof E === 'function' ? E('span', {}) : null;
}
export function renderAiDoctorModal() {}
`,
    'src/tachyon/tabs/diagnostic/partials/renderAiChatModal': `
export function renderAiChatModal() {}
`,
    'src/tachyon/tabs/diagnostic/checks/dnsPathDoctorPresentation': `
export function applyDnsPathPresentation(_data, state, description) { return { state, description }; }
export function getDnsPathDoctorItems() { return []; }
`,
    'src/tachyon/tabs/diagnostic/partials/routePreflightGuard': `
export function mountRoutePreflightGuard() { return null; }
`,
    'src/tachyon/tabs/monitoring/dnsBlockStatsPanel': `
export function renderDnsBlockStatsBody() {
  return typeof E === 'function' ? E('div', {}) : null;
}
export function renderDnsBlockStatsPanel() {
  return typeof E === 'function' ? E('div', {}) : null;
}
export function createDnsBlockStatsController() {
  return { mount() {}, unmount() {}, refresh: async () => {}, getLatest: () => null };
}
`,
    'src/tachyon/switchHistory': `
export function reasonLabel(r) { return String(r || ''); }
export function renderSwitchEvent() {
  return typeof E === 'function' ? E('div', {}) : null;
}
export function openSwitchHistory() {}
`,
    'src/helpers/warpAutoServiceUi': `
export const FALLBACK_SERVICE_CATALOG = [];
export const WARP_AUTO_DEFAULT_MASQUE_SNI = 'consumer-masque.cloudflareclient.com';
export const WARP_AUTO_DEFAULT_AWG_I1 = '<r 2><b 0x858000010001000000000669636c6f756403636f6d0000010001c00c000100010000105a00044d583737>';
export const WARP_AUTO_AWG20_DEFAULTS = { jc: '4', jmin: '40', jmax: '70', s1: '0', s2: '0', h1: '1', h2: '2', h3: '3', h4: '4', mtu: '1280' };
export const WARP_AUTO_AWG31_DEFAULTS = { jc: '16', jmin: '40', jmax: '120', s1: '0', s2: '0', s3: '0', s4: '0', h1: '1', h2: '2', h3: '3', h4: '4', mtu: '1280', i1: WARP_AUTO_DEFAULT_AWG_I1, content_padding_addition: '16-128', random_trailers: true };
export const WARP_AUTO_OVERRIDE_OPTION_KEYS = [];
export function parseServiceCsv() { return []; }
export function formatServiceCsv() { return ''; }
export function filterServiceCatalog() { return []; }
export function classifyServiceBadge() { return { label: '', tone: 'muted' }; }
export function summarizePoolServiceMatches() {
  return { qualified: 0, partial: 0, stale: 0, untested: 0 };
}
export function formatWarpAutoErrorBanner(raw) {
  return { title: String(raw || ''), details: '' };
}
export function buildDeployPayload() { return {}; }
export function normalizeWarpAutoProtocol(v) { return String(v || 'auto'); }
export function getWarpAutoTransportVisibility() { return { protocol: 'auto', showMasque: false, showAwgBase: false, showAwg31: false, showDualSeparator: false }; }
export function getWarpAutoAwgPlaceholders() { return WARP_AUTO_AWG31_DEFAULTS; }
export function formatWarpAutoAwgDefaultsSummary() { return ''; }
export function validateWarpAutoOverrideInt() { return true; }
export function validateWarpAutoAwgHInput() { return true; }
export function validateWarpAutoHostname() { return true; }
`,
    'src/tachyon/services/tempOverridesClient': `
export const TEMP_OVERRIDE_PRESETS = [];
export function isTempOverridesSupported() { return false; }
export function formatRemainingTtl() { return ''; }
export async function fetchTempOverrides() { return []; }
export async function setTempOverride() {
  return { ok: false, error: 'Temporary routing overrides require Tachyon Full edition' };
}
export async function clearTempOverride() {
  return { ok: false, error: 'Temporary routing overrides require Tachyon Full edition' };
}
`,
};

const lightStubbedKeys = new Set<string>();
const feRootPosix = path.resolve(__dirname).replace(/\\/g, '/');

const lightEditionStubPlugin = {
    name: 'tachyon-light-edition-stubs',
    setup(build: any) {
        build.onResolve({ filter: /^\./ }, (args: any) => {
            const resolved = path
                .resolve(args.resolveDir, args.path)
                .replace(/\\/g, '/')
                .replace(/\.(?:ts|tsx|js|jsx|mjs)$/, '');
            const rel = resolved.startsWith(feRootPosix + '/')
                ? resolved.slice(feRootPosix.length + 1)
                : '';
            if (rel && Object.prototype.hasOwnProperty.call(LIGHT_STUB_MODULES, rel)) {
                lightStubbedKeys.add(rel);
                return {
                    path: rel,
                    namespace: 'tachyon-light-stub',
                };
            }
            return null;
        });
        build.onLoad(
            { filter: /.*/, namespace: 'tachyon-light-stub' },
            (args: any) => ({
                contents: LIGHT_STUB_MODULES[args.path] || '',
                loader: 'js',
            }),
        );
    },
};

export default defineConfig({
    entry: ['src/main.ts'],
    format: ['esm'], // пусть tsup генерит export {...}
    outDir: viewsOutDir,
    outExtension: () => ({ js: '.js' }),
    dts: false,
    clean: false,
    sourcemap: false,
    banner: {
        js: `// This file is autogenerated, please don't change manually\n"use strict";`,
    },
    esbuildPlugins: edition === 'light' ? [lightEditionStubPlugin] : [],
    esbuildOptions(options) {
        options.legalComments = 'none';
        options.charset = 'utf8';
        options.minifyWhitespace = true;
        options.minifyIdentifiers = true;
        options.define = {
            ...(options.define || {}),
            __TACHYON_EDITION__: JSON.stringify(edition),
        };
    },
    onSuccess: () => {
        if (edition === 'light') {
            console.log(
                `Light edition stubbed ${lightStubbedKeys.size} modules: ${Array.from(lightStubbedKeys).sort().join(', ')}`,
            );
        }
        const file = path.join(viewsOutDir, 'main.js');
        let code = fs.readFileSync(file, 'utf8');

        const originalCode = code;
        code = code.replace(
            /("require [^"]+";)/g,
            '$1\n'
        );
        code = code.replace(
            /("require rpc";\n)/,
            '$1var TACHYON_LUCI_APP_VERSION = "__COMPILED_VERSION_VARIABLE__";\n'
        );
        code = code.replace(
            /export\s*\{([\s\S]*?)\}\s*;?\s*$/,
            (match, group) => {
                const mapped = group
                    .split(',')
                    .map((part: string) => part.trim())
                    .filter(Boolean)
                    .map((part: string) => {
                        const m = part.match(/^([\w$]+)\s+as\s+([\w$]+)$/);
                        return m ? `${m[2]}:${m[1]}` : part;
                    })
                    .join(',');
                return `return baseclass.extend({${mapped}});`;
            }
        );

        if (code === originalCode) {
            throw new Error("Failed to patch LuCI build: 'export { ... }' block not found in main.js!");
        }

        fs.writeFileSync(file, code, 'utf8');
        console.log(`✅ Patched LuCI build: ${file}`);
    },
});
