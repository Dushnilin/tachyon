/* eslint-disable @typescript-eslint/no-explicit-any */
import { installGlobals, initI18n, dom, uci, ui, fs, rpc } from './runtime';
import { checkAuthStatus, renderStandaloneLoginScreen } from './runtime/auth';
import { injectRuntimeBaseStyles } from './runtime/baseStyles';

// Expose runtime globals before any v2 module evaluates
injectRuntimeBaseStyles();
installGlobals();
const g = globalThis as Record<string, unknown>;
g.uci = uci;
g.ui = ui;
g.fs = fs;
g.rpc = rpc;

async function boot(): Promise<void> {
  const root = document.getElementById('view') || document.getElementById('app');
  if (!root) return;

  const auth = await checkAuthStatus();
  await initI18n(auth.serverLang);

  if (!auth.authenticated) {
    renderStandaloneLoginScreen(root, () => {
      void boot();
    });
    return;
  }

  // Lazy-import the main Tachyon view after i18n and globals are ready so every
  // top-level `_('...')` call resolves against the loaded Russian/English table.
  const { default: tachyonView } = await import('./v2/views/tachyon');

  const viewMod = tachyonView as any;
  const loadData =
    typeof viewMod.load === 'function' ? await viewMod.load() : null;
  const rendered = await viewMod.render(loadData);

  root.textContent = '';
  if (rendered) {
    dom.append(root, rendered);
  }
  dom.bindClassInstance(root, tachyonView);

  // Hook Save & Apply footer events triggered from appShell
  const mapEl = document.getElementById('cbi-tachyon');
  if (mapEl && typeof tachyonView.handleSaveApply === 'function') {
    (mapEl as any).__tachyonView = tachyonView;
  }
}

void boot().catch((err) => {
  console.error('[tachyon] failed to boot UI:', err);
  const root = document.getElementById('view') || document.getElementById('app');
  if (root) {
    root.innerHTML = `<div style="padding:32px;color:#ff453a;font-family:monospace">Failed to load Tachyon UI: ${String(err?.message || err)}</div>`;
  }
});
