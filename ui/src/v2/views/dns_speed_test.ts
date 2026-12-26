// @ts-nocheck
/* eslint-disable */
import { baseclass, fs, ui } from '../../runtime';
import * as main from '../main';
/* eslint-disable */
// @ts-nocheck

const DEFAULT_DOMAINS = [
  'google.com',
  'youtube.com',
  'facebook.com',
  'instagram.com',
  'chatgpt.com',
  'x.com',
  'whatsapp.com',
  'reddit.com',
  'wikipedia.org',
  'amazon.com',
  'tiktok.com',
  'pinterest.com',
];
const STORAGE_KEY = 'tachyon-dns-speed-test-domains';

function normalizeDomains(value) {
  const domains = [];
  for (const item of String(value || '')
    .split(/[\s,;]+/)
    .filter(Boolean)) {
    let domain;
    try {
      const parsed = new URL(item.includes('://') ? item : 'https://' + item);
      if (parsed.username || parsed.password) throw new Error();
      domain = parsed.hostname.toLowerCase().replace(/\.$/, '');
    } catch (_error) {
      throw new Error(_('Enter valid domain names, one per line.'));
    }
    if (
      domain.length > 253 ||
      !/^[a-z0-9-]+(\.[a-z0-9-]+)+$/.test(domain) ||
      /^[0-9.]+$/.test(domain) ||
      domain
        .split('.')
        .some(
          (label) =>
            label.length > 63 || label.startsWith('-') || label.endsWith('-'),
        )
    ) {
      throw new Error(_('Enter valid domain names, one per line.'));
    }
    if (!domains.includes(domain)) domains.push(domain);
  }
  if (!domains.length || domains.length > 32) {
    throw new Error(_('Choose between 1 and 32 test domains.'));
  }
  return domains;
}

function renderFallbackSettingsSvg(size = 14) {
  if (typeof document === 'undefined') return '*';
  const span = document.createElement('span');
  span.className = 'tachyon-fallback-icon';
  span.style.display = 'inline-flex';
  span.style.alignItems = 'center';
  span.style.verticalAlign = 'middle';
  span.innerHTML = `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-settings"><path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/></svg>`;
  return span;
}

function formatMs(value) {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0
    ? value.toFixed(2) + ' ' + _('ms')
    : _('Unavailable');
}

function showResult(result) {
  const stats = result.stats;
  const summary = E(
    'div',
    { class: 'tachyon-dns-speed-stats' },
    [
      [_('Minimum'), stats.min],
      [_('Median'), stats.median],
      [_('Average'), stats.avg],
      [_('Maximum'), stats.max],
    ].map(([label, value]) =>
      E('div', {}, [E('div', {}, label), E('strong', {}, formatMs(value))]),
    ),
  );
  const rows = result.samples.map((sample) =>
    E('tr', {}, [
      E('td', { style: 'overflow-wrap:anywhere;' }, sample.domain),
      E(
        'td',
        { style: 'text-align:right;overflow-wrap:anywhere;' },
        sample.ok ? formatMs(sample.ms) : failureLabel(sample),
      ),
    ]),
  );
  ui.showModal(_('DNS speed test results'), [
    E('p', { style: 'overflow-wrap:anywhere;' }, result.server),
    summary,
    E(
      'p',
      {},
      _('Successful queries: %s / %s').format(stats.success, stats.total),
    ),
    E(
      'p',
      {},
      _(
        'Failed queries count as 5000 ms in statistics. All times are measured from the router.',
      ),
    ),
    E('table', { class: 'tachyon-dns-speed-results' }, [
      E(
        'thead',
        {},
        E('tr', {}, [
          E('th', { scope: 'col' }, _('Domain')),
          E(
            'th',
            { scope: 'col', style: 'text-align:right;width:35%;' },
            _('Ping'),
          ),
        ]),
      ),
      E('tbody', {}, rows),
    ]),
    E(
      'div',
      { class: 'right' },
      E(
        'button',
        {
          type: 'button',
          class: 'cbi-button',
          click: () => ui.hideModal(),
        },
        _('Close'),
      ),
    ),
  ]);
}

function failureLabel(sample) {
  const error = sample.error || {};
  if (error.kind === 'transport' && error.code === 28) return _('Timeout');
  if (error.kind === 'transport' && error.code === 60)
    return _('TLS certificate error');
  if (error.kind === 'transport')
    return _('Connection error: %s').format(error.code);
  if (error.kind === 'http') return _('HTTP error: %s').format(error.code);
  if (error.kind === 'dns' && error.code > 0)
    return _('DNS error: %s').format(error.code);
  return _('Invalid or missing DNS response');
}

function createController() {
  let domains = [...DEFAULT_DOMAINS];
  try {
    const saved = JSON.parse(
      window.localStorage.getItem(STORAGE_KEY) || 'null',
    );
    if (Array.isArray(saved)) domains = normalizeDomains(saved.join('\n'));
  } catch (_error) {
    /* Keep defaults when storage is unavailable or invalid. */
  }
  let results = new Map();
  let listEntries = [],
    toolbar = null,
    runButton = null,
    gearButton = null,
    progress = null;
  let running = false,
    timer = null,
    jobId = null;
  let getSelection = null;
  let generation = 0;

  function updateRows() {
    listEntries.forEach(({ node }) => {
      if (!node) return;
      node.querySelectorAll('.item').forEach((item) => {
        const value = item.querySelector('input[type="hidden"]')?.value;
        if (!value) return;
        let button = item.querySelector('.tachyon-dns-speed-value');
        if (!button) {
          button = E('button', {
            type: 'button',
            class: 'cbi-button tachyon-dns-speed-value',
          });
          // Stop LuCI DynamicList's click/delete and touch/drag handlers for this control.
          ['click', 'touchstart', 'keydown', 'dragstart'].forEach((name) =>
            button.addEventListener(name, (event) => event.stopPropagation()),
          );
          item.appendChild(button);
        }
        const result = results.get(value);
        button.textContent = result
          ? result.stats.success > 0
            ? formatMs(result.stats.median)
            : _('Unavailable')
          : '—';
        button.disabled = !result;
        button.title = result
          ? _('Median; successful queries: %s / %s. Click for details.').format(
              result.stats.success,
              result.stats.total,
            )
          : _('Run the DNS speed test to see results.');
        button.setAttribute(
          'aria-label',
          result
            ? _('DNS speed test results') +
                ': ' +
                value +
                ', ' +
                button.textContent
            : _('Run the DNS speed test to see results.'),
        );
        button.onclick = (event) => {
          event.preventDefault();
          event.stopPropagation();
          if (result) showResult(result);
        };
      });
    });
  }

  function isSupportedProtocol(protocol) {
    return (
      protocol === 'doh' ||
      protocol === 'udp' ||
      protocol === 'dot' ||
      protocol === 'doq'
    );
  }

  function updateControls() {
    if (!runButton) return;
    const sel = getSelection ? getSelection() : { protocol: 'doh' };
    const protocol = sel.protocol;
    const hasUdpExtras =
      Array.isArray(sel.udp_servers) && sel.udp_servers.length > 0;
    const canRun = isSupportedProtocol(protocol) || hasUdpExtras;
    runButton.disabled = running || !canRun;
    gearButton.disabled = running;
    progress.textContent = running
      ? _('Testing selected DNS…')
      : !canRun
        ? _('This speed test supports DoH, DoT, DoQ, and UDP DNS servers.')
        : '';
    listEntries.forEach(({ node, alwaysEnabled }) => {
      if (!node) return;
      node.classList.toggle(
        'tachyon-dns-speed-enabled',
        Boolean(alwaysEnabled || isSupportedProtocol(protocol)),
      );
    });
  }

  async function command(name, args = []) {
    const response =
      name === 'dns_speed_test_status'
        ? await fs.exec('/usr/bin/tachyon-read', [name, ...args])
        : await fs.exec('/usr/bin/tachyon', [name, ...args]);
    let data;
    try {
      data = JSON.parse(response.stdout || '{}');
    } catch (_error) {
      throw new Error(_('Unable to read DNS speed test results.'));
    }
    if (response.code !== 0 || data.success === false) {
      throw new Error(data.error || _('DNS speed test failed.'));
    }
    return data;
  }

  async function poll() {
    const currentGeneration = generation;
    timer = null;
    if (!toolbar?.isConnected) return;
    try {
      const state = await command('dns_speed_test_status');
      if (currentGeneration !== generation) return;
      if (jobId && state.id !== jobId)
        throw new Error(
          _('DNS speed test results have changed. Run the test again.'),
        );
      if (JSON.stringify(state.domains) === JSON.stringify(domains)) {
        results = new Map(
          (state.results || []).map((result) => [result.server, result]),
        );
      } else {
        results.clear();
      }
      running = Boolean(state.running);
      updateControls();
      updateRows();
      if (running) {
        jobId = state.id;
        progress.textContent =
          _('Testing selected DNS…') + ' ' + (state.progress || 0) + '%';
        timer = window.setTimeout(poll, 1000);
      } else if (state.error) {
        progress.textContent = _('DNS speed test failed.');
      }
    } catch (error) {
      running = false;
      updateControls();
      progress.textContent = error.message;
    }
  }

  function configureDomains() {
    const textarea = E(
      'textarea',
      {
        class: 'cbi-input-text',
        rows: 12,
        style: 'width:100%;box-sizing:border-box;',
        'aria-label': _('Test domains'),
        spellcheck: 'false',
      },
      domains.join('\n'),
    );
    const error = E('p', { role: 'alert' });
    ui.showModal(_('Test domains'), [
      E(
        'p',
        {},
        _(
          'One domain per line. These settings are saved in this browser and do not change DNS routing.',
        ),
      ),
      textarea,
      error,
      E('div', { class: 'right' }, [
        E(
          'button',
          {
            type: 'button',
            class: 'cbi-button',
            click: () => {
              textarea.value = DEFAULT_DOMAINS.join('\n');
            },
          },
          _('Reset'),
        ),
        ' ',
        E(
          'button',
          { type: 'button', class: 'cbi-button', click: () => ui.hideModal() },
          _('Cancel'),
        ),
        ' ',
        E(
          'button',
          {
            type: 'button',
            class: 'cbi-button cbi-button-positive',
            click: () => {
              try {
                const next = normalizeDomains(textarea.value);
                // A test belongs to its hostname snapshot; changed settings invalidate old numbers.
                if (JSON.stringify(next) !== JSON.stringify(domains))
                  results.clear();
                domains = next;
                try {
                  window.localStorage.setItem(
                    STORAGE_KEY,
                    JSON.stringify(domains),
                  );
                } catch (_storageError) {
                  /* Still usable for this page session. */
                }
                updateRows();
                ui.hideModal();
              } catch (invalid) {
                error.textContent = invalid.message;
              }
            },
          },
          _('Save'),
        ),
      ]),
    ]);
  }

  return {
    renderToolbar(selection) {
      getSelection = selection;
      runButton = E(
        'button',
        {
          type: 'button',
          class: 'cbi-button cbi-button-action',
          click: async () => {
            const selected = getSelection();
            const hasUdpExtras =
              Array.isArray(selected.udp_servers) &&
              selected.udp_servers.length > 0;
            if (
              running ||
              (!isSupportedProtocol(selected.protocol) && !hasUdpExtras)
            )
              return;
            const payload = isSupportedProtocol(selected.protocol)
              ? { ...selected, domains }
              : {
                  protocol: 'udp',
                  servers: selected.udp_servers || [],
                  domains,
                };
            const totalCount =
              (payload.servers ? payload.servers.length : 0) +
              (payload.udp_servers ? payload.udp_servers.length : 0);
            if (!totalCount || totalCount > 24) {
              progress.textContent = _('Choose between 1 and 24 DNS servers.');
              return;
            }
            running = true;
            generation++;
            results.clear();
            updateControls();
            updateRows();
            try {
              const response = await command('dns_speed_test_start', [
                JSON.stringify(payload),
              ]);
              jobId = response.id;
              if (timer) window.clearTimeout(timer);
              await poll();
            } catch (error) {
              running = false;
              updateControls();
              progress.textContent = error.message;
            }
          },
        },
        _('Test DNS speed'),
      );
      gearButton = E(
        'button',
        {
          type: 'button',
          class: 'cbi-button',
          title: _('Test domains'),
          'aria-label': _('Test domains'),
          style:
            'display: inline-flex; align-items: center; justify-content: center;',
          click: configureDomains,
        },
        typeof main !== 'undefined' &&
          main &&
          typeof main.renderSettingsIcon === 'function'
          ? main.renderSettingsIcon(14)
          : renderFallbackSettingsSvg(14),
      );
      progress = E('span', { role: 'status', 'aria-live': 'polite' });
      toolbar = E('div', { class: 'tachyon-dns-speed-toolbar' }, [
        runButton,
        gearButton,
        progress,
        E(
          'style',
          {},
          `
          .tachyon-dns-speed-toolbar{display:flex;flex-wrap:wrap;align-items:center;gap:.5rem}
          .tachyon-dns-speed-enabled,.tachyon-workspace-body .cbi-value-field .cbi-dynlist.tachyon-dns-speed-enabled,.cbi-modal .cbi-value-field .cbi-dynlist.tachyon-dns-speed-enabled,#modal_overlay > .modal .cbi-value-field .cbi-dynlist.tachyon-dns-speed-enabled{max-width:calc(100% - 112px)!important;width:calc(100% - 112px)!important;box-sizing:border-box}
          @media(max-width:600px){.tachyon-dns-speed-enabled,.tachyon-workspace-body .cbi-value-field .cbi-dynlist.tachyon-dns-speed-enabled{min-width:0;max-width:calc(100% - 98px)!important;width:calc(100% - 98px)!important}.tachyon-dns-speed-enabled .add-item .cbi-dropdown{min-width:0;max-width:100%}}
          .tachyon-dns-speed-list .item{position:relative;overflow:visible}
          .tachyon-dns-speed-value{display:none!important}
          .tachyon-dns-speed-enabled .tachyon-dns-speed-value{display:block!important;position:absolute;left:calc(100% + 8px);top:50%;transform:translateY(-50%);min-width:90px;max-width:102px;font-size:.82rem;padding:4px 8px;white-space:nowrap;box-sizing:border-box}
          .tachyon-dns-speed-stats{display:grid;grid-template-columns:repeat(auto-fit,minmax(100px,1fr));gap:1rem;margin:1rem 0}
          .tachyon-dns-speed-results{width:100%;table-layout:fixed;margin:1rem 0;border:1px solid var(--border-color-medium,#666)}
          .tachyon-dns-speed-results th,.tachyon-dns-speed-results td{padding:9px 12px;text-align:left;vertical-align:middle;border-bottom:1px solid var(--border-color-low,#555)}
          .tachyon-dns-speed-results th{background:var(--background-color-low,#333)}
          .tachyon-dns-speed-results tbody tr:nth-child(even){background:var(--background-color-medium,#292929)}
          .tachyon-dns-speed-results td:last-child{font-variant-numeric:tabular-nums}
        `,
        ),
      ]);
      updateControls();
      if (typeof IntersectionObserver !== 'undefined') {
        let initialPolled = false;
        const visObserver = new IntersectionObserver((entries) => {
          if (entries.some((e) => e.isIntersecting) && !initialPolled) {
            initialPolled = true;
            visObserver.disconnect();
            poll();
          }
        });
        visObserver.observe(toolbar);
      } else {
        window.setTimeout(poll, 0);
      }
      return toolbar;
    },
    attachList(node, opts) {
      if (!node) return;
      const alwaysEnabled = Boolean(opts && opts.alwaysEnabled);
      // LuCI registers the lists while the form is still detached. Replace a
      // rerender of the same field, but keep the other off-document lists.
      const keptEntries = [];
      for (const entry of listEntries) {
        if (!entry.node) {
          entry.cleanup?.();
          continue;
        }
        if (entry.node.isConnected) entry.wasConnected = true;
        const staleDetached = entry.wasConnected && !entry.node.isConnected;
        const isReplaced =
          entry.node === node || (node.id && entry.node.id === node.id);
        if (staleDetached || isReplaced) {
          entry.cleanup?.();
        } else {
          keptEntries.push(entry);
        }
      }
      listEntries = keptEntries;
      node.classList.add('tachyon-dns-speed-list');
      const onChange = () => updateRows();
      node.addEventListener('cbi-dynlist-change', onChange);
      const observer =
        typeof MutationObserver === 'function'
          ? new MutationObserver(() => updateRows())
          : null;
      observer?.observe(node, {
        childList: true,
      });
      listEntries.push({
        node,
        alwaysEnabled,
        wasConnected: Boolean(node.isConnected),
        cleanup: () => {
          if (typeof node.removeEventListener === 'function') {
            node.removeEventListener('cbi-dynlist-change', onChange);
          }
          if (observer && typeof observer.disconnect === 'function') {
            observer.disconnect();
          }
        },
      });
      updateControls();
      updateRows();
    },
    refresh: updateControls,
  };
}

export default baseclass.extend({
  createController,
  normalizeDomains,
  formatMs,
});
