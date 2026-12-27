import { describe, it, expect, vi } from 'vitest';
import { installGlobals, setDictionary, uci, ui, fs, rpc } from './index';

installGlobals();
const g = globalThis as Record<string, unknown>;
g.uci = uci;
g.ui = ui;
g.fs = fs;
g.rpc = rpc;
setDictionary({ Status: 'Статус', Settings: 'Настройки' }, 'ru');

describe('tachyon view boot', () => {
  it('loads and renders tachyonView without runtime errors', async () => {
    document.body.innerHTML = '<div id="maincontent"><div id="view"></div></div>';
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.includes('/api/ui/sections')) {
          return new Response(
            JSON.stringify({
              ok: true,
              sections: {
                settings: {
                  '.type': 'settings',
                  '.name': 'settings',
                  '.index': 0,
                  lang: 'ru',
                  dns_type: 'doh',
                  dns_server: ['cloudflare-dns.com/dns-query'],
                  bootstrap_dns_server: ['1.1.1.1'],
                  stream_port: '8090',
                  stream_enabled: '0',
                },
                telegram: { '.type': 'telegram', '.name': 'telegram', '.index': 1 },
                guest_mode: { '.type': 'guest_mode', '.name': 'guest_mode', '.index': 2 },
                src_1: {
                  '.type': 'outbound_source',
                  '.name': 'src_1',
                  '.index': 3,
                  source_type: 'proxy_links',
                  url: '',
                  proxy_links: [],
                },
                Main: { '.type': 'section', '.name': 'Main', '.index': 4, label: 'Main', connection_type: 'proxy' },
              },
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          );
        }
        if (url.includes('/api/ui/exec')) {
          return new Response(
            JSON.stringify({
              ok: true,
              code: 0,
              stdout: JSON.stringify({
                edition: { edition: 'full', server_inbounds: true, parental: true, tg_bot: true },
                tachyon_edition: 'full',
                luci_lang: 'ru',
                i18n_ru_installed: 1,
                ui_prefs: {},
              }),
              stderr: '',
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          );
        }
        if (url.includes('/api/network/interfaces')) {
          return new Response(
            JSON.stringify({
              ok: true,
              host_hints: {},
              dhcp_leases: { dhcp_leases: [], dhcp6_leases: [] },
              interfaces: [{ interface: 'lan', l3_device: 'br-lan', up: true }],
              devices: { 'br-lan': { type: 'bridge', up: true } },
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          );
        }
        return new Response(JSON.stringify({ ok: true }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }),
    );

    const { default: tachyonView } = await import('../v2/views/tachyon');
    await tachyonView.load();
    const el = await tachyonView.render();
    expect(el).toBeTruthy();
    expect(el.id).toBe('cbi-tachyon');
    document.getElementById('view')?.appendChild(el);

    // Regression check: Routes subtabs (outbounds, conditions, balancers) must not carry stale data-tab-active="false"
    for (const subId of [
      'cbi-tachyon-outbound_source',
      'cbi-tachyon-condition',
      'cbi-tachyon-balancer',
    ]) {
      const subEl = el.querySelector(`#${subId}`);
      expect(subEl).not.toBeNull();
      expect(subEl?.getAttribute('data-tab-active')).toBeNull();
    }

    // Regression check: HTML links inside option descriptions must render as anchor elements, not escaped text
    const yacdLink = el.querySelector(
      '#cbi-tachyon-settings .cbi-value-description a[href]',
    );
    expect(yacdLink).not.toBeNull();

    // Regression check: tabbed sections use exact .cbi-tabcontainer > [data-tab] > .cbi-value DOM hierarchy
    const dnsValue = el.querySelector(
      '#cbi-tachyon-settings .cbi-tabcontainer > [data-tab="dns"] > .cbi-value',
    );
    expect(dnsValue).not.toBeNull();

    // Regression check: DynamicList items include hidden input so dns_speed_test renders ping buttons
    const dnsList = el.querySelector(
      '#cbi-tachyon-settings .cbi-tabcontainer > [data-tab="dns"] .cbi-dynlist.tachyon-dns-speed-list',
    );
    expect(dnsList).not.toBeNull();
    const dnsHidden = dnsList?.querySelector('.item input[type="hidden"]');
    expect(dnsHidden).not.toBeNull();
    const dnsSpeedBtn = dnsList?.querySelector('.item .tachyon-dns-speed-value');
    expect(dnsSpeedBtn).not.toBeNull();

    // Regression check: fresh boot produces 0 phantom unsaved changes
    const { collectUnsavedUciChanges } = await import(
      '../v2/tachyon/configHistoryModal'
    );
    expect(collectUnsavedUciChanges()).toEqual([]);

    vi.unstubAllGlobals();
  }, 20000);
});
