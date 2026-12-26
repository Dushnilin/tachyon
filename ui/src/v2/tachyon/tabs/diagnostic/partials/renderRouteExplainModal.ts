// @ts-nocheck
/* eslint-disable */
import { renderButton } from '../../../../partials';
import {
  renderCircleCheckBigIcon24,
  renderRotateCcwIcon24,
} from '../../../../icons';
import { mountRoutePreflightGuard } from './routePreflightGuard';
import {
  runtimeClient,
  type RouteExplainResult,
} from '../../../services/runtimeClient';

interface RoutePreset {
  label: string;
  target: string;
  port: number;
  proto: 'tcp' | 'udp';
}

const ROUTE_PRESETS: RoutePreset[] = [
  { label: 'Instagram', target: 'instagram.com', port: 443, proto: 'tcp' },
  { label: 'YouTube', target: 'youtube.com', port: 443, proto: 'tcp' },
  { label: 'Discord Voice', target: 'discord.gg', port: 443, proto: 'udp' },
  { label: 'Telegram', target: 't.me', port: 443, proto: 'tcp' },
  { label: 'Cloudflare IP', target: '1.1.1.1', port: 443, proto: 'tcp' },
];

function getVerdictMeta(verdict: string): {
  label: string;
  badgeStyle: string;
  alertClass: string;
} {
  switch (verdict) {
    case 'proxied':
    case 'proxy':
      return {
        label: _('PROXIED'),
        badgeStyle:
          'background: #28a745; color: #fff; padding: 3px 8px; border-radius: 4px; font-size: 11px; font-weight: 600;',
        alertClass: 'alert-message success',
      };
    case 'desync':
      return {
        label: _('PACKET DESYNC (CORE)'),
        badgeStyle:
          'background: #17a2b8; color: #fff; padding: 3px 8px; border-radius: 4px; font-size: 11px; font-weight: 600;',
        alertClass: 'alert-message info',
      };
    case 'dns':
    case 'custom_dns':
      return {
        label: _('CUSTOM DNS → DIRECT'),
        badgeStyle:
          'background: #17a2b8; color: #fff; padding: 3px 8px; border-radius: 4px; font-size: 11px; font-weight: 600;',
        alertClass: 'alert-message info',
      };
    case 'hosts':
      return {
        label: _('STATIC HOSTS → DIRECT'),
        badgeStyle:
          'background: #17a2b8; color: #fff; padding: 3px 8px; border-radius: 4px; font-size: 11px; font-weight: 600;',
        alertClass: 'alert-message info',
      };
    case 'blocked':
    case 'block':
    case 'drop':
      return {
        label: _('BLOCKED'),
        badgeStyle:
          'background: #dc3545; color: #fff; padding: 3px 8px; border-radius: 4px; font-size: 11px; font-weight: 600;',
        alertClass: 'alert-message warning',
      };
    case 'local':
      return {
        label: _('LOCAL LAN'),
        badgeStyle:
          'background: #6c757d; color: #fff; padding: 3px 8px; border-radius: 4px; font-size: 11px; font-weight: 600;',
        alertClass: 'alert-message info',
      };
    case 'unknown':
      // содержимое какого-то списка прочитать не удалось — исход не определён
      return {
        label: _('Unknown'),
        badgeStyle:
          'background: #6c757d; color: #fff; padding: 3px 8px; border-radius: 4px; font-size: 11px; font-weight: 600;',
        alertClass: 'alert-message warning',
      };
    case 'direct':
    default:
      return {
        label: _('DIRECT (WAN)'),
        badgeStyle:
          'background: #007bff; color: #fff; padding: 3px 8px; border-radius: 4px; font-size: 11px; font-weight: 600;',
        alertClass: 'alert-message info',
      };
  }
}

function pickLocalizedExplanation(
  explanation: RouteExplainResult['explanation'],
): string {
  if (!explanation) return '';
  if (typeof explanation === 'string') return explanation;
  const isRu =
    typeof document !== 'undefined' &&
    document.documentElement?.lang?.toLowerCase().startsWith('ru');
  if (isRu && explanation.ru) return explanation.ru;
  // Also check if LuCI translated a known string into Cyrillic
  if (/[а-яё]/i.test(_('Available actions')) && explanation.ru) {
    return explanation.ru;
  }
  return explanation.en || explanation.ru || '';
}

export function renderRouteExplainModal(initialTarget = 'instagram.com') {
  let isRunning = false;

  const targetInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: initialTarget,
    placeholder: _('Domain, URL, or IP (e.g. instagram.com or 1.1.1.1)'),
    style: 'width: 100%; min-width: 0; box-sizing: border-box;',
  }) as HTMLInputElement;

  const clientInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: '192.168.1.100',
    placeholder: _('Client IP or MAC (e.g. 192.168.1.100)'),
    style: 'width: 100%; min-width: 0; box-sizing: border-box;',
  }) as HTMLInputElement;

  const portInput = E('input', {
    type: 'number',
    class: 'cbi-input-text',
    value: '443',
    min: '1',
    max: '65535',
    style: 'width: 100%; min-width: 0; box-sizing: border-box;',
  }) as HTMLInputElement;

  const protoSelect = E(
    'select',
    {
      class: 'cbi-input-select',
      style: 'width: 100%; min-width: 0; box-sizing: border-box;',
    },
    [
      E('option', { value: 'tcp', selected: true }, 'TCP'),
      E('option', { value: 'udp' }, 'UDP'),
    ],
  ) as HTMLSelectElement;

  const statusLabel = E(
    'div',
    {
      style:
        'font-size: 13px; font-weight: 500; margin-bottom: 12px; color: var(--text-color-medium, #6c757d);',
    },
    _(
      'Enter a target domain or IP address to trace how Tachyon routes its traffic across all 7 pipeline stages.',
    ),
  );

  const resultsContainer = E('div', {
    style: 'display: none; margin-bottom: 16px;',
  });

  const renderStageRow = (
    stepNum: number,
    stageTitle: string,
    summaryNode: HTMLElement | string,
    detailsText: string,
    badgeText?: string,
    badgeColor = '#6c757d',
  ) => {
    return E('tr', { class: 'tr cbi-section-table-row' }, [
      E(
        'td',
        {
          class: 'td',
          style: 'width: 36px; text-align: center; font-weight: 600;',
        },
        String(stepNum),
      ),
      E('td', { class: 'td', style: 'width: 180px; font-weight: 600;' }, [
        stageTitle,
      ]),
      E('td', { class: 'td' }, [
        typeof summaryNode === 'string'
          ? E('code', {}, summaryNode)
          : summaryNode,
        detailsText
          ? E(
              'div',
              {
                style:
                  'font-size: 11px; color: var(--text-color-medium, #6c757d); margin-top: 2px;',
              },
              detailsText,
            )
          : E('span'),
      ]),
      E(
        'td',
        { class: 'td', style: 'width: 110px; text-align: center;' },
        badgeText
          ? [
              E(
                'span',
                {
                  class: 'badge',
                  style: `background: ${badgeColor}; color: #fff; padding: 2px 6px; border-radius: 4px; font-size: 11px;`,
                },
                badgeText,
              ),
            ]
          : ['—'],
      ),
    ]);
  };

  const renderReport = (data: RouteExplainResult) => {
    resultsContainer.innerHTML = '';
    if (typeof resultsContainer.replaceChildren === 'function') {
      resultsContainer.replaceChildren();
    }

    if (data.success === false || data.error) {
      resultsContainer.appendChild(
        E(
          'div',
          { class: 'alert-message warning' },
          data.error || _('Route explanation failed.'),
        ),
      );
      resultsContainer.style.display = 'block';
      return;
    }

    const verdictKey = String(data.verdict || data.action || 'direct');
    const verdictMeta = getVerdictMeta(verdictKey);
    const explanationText = pickLocalizedExplanation(data.explanation);
    const query = data.query || {
      client: clientInput.value.trim() || '192.168.1.100',
      target: targetInput.value.trim(),
      port: Number(portInput.value) || 443,
      proto: protoSelect.value || 'tcp',
    };

    const summaryCard = E(
      'div',
      {
        class: verdictMeta.alertClass,
        style: 'margin-bottom: 14px;',
      },
      [
        E(
          'div',
          {
            style:
              'display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 8px; margin-bottom: 6px;',
          },
          [
            E(
              'div',
              { style: 'display: flex; align-items: center; gap: 8px;' },
              [
                E('span', { style: verdictMeta.badgeStyle }, verdictMeta.label),
                E(
                  'b',
                  {},
                  `${query.client} → ${query.target}:${query.port} (${String(query.proto).toUpperCase()})`,
                ),
              ],
            ),
            data.matched_rule
              ? E(
                  'span',
                  { style: 'font-size: 12px;' },
                  `${_('Matched rule')}: ${data.matched_rule.type} (${data.matched_rule.value})`,
                )
              : E('span'),
          ],
        ),
        explanationText
          ? E('div', { style: 'font-size: 12px;' }, explanationText)
          : E('span'),
      ],
    );

    resultsContainer.appendChild(summaryCard);

    const stages = data.stages;
    if (stages) {
      const s1 = stages['1_client_classification'];
      const s2 = stages['2_target_classification'];
      const s3 = stages['3_section_matching'];
      const s4 = stages['4_dns_decision'];
      const s5 = stages['5_nftables_interception'];
      const s6 = stages['6_policy_routing'];
      const s7 = stages['7_engine_outbound'];

      const rows: HTMLElement[] = [];

      if (s1) {
        rows.push(
          renderStageRow(
            1,
            _('Client Classification'),
            `${s1.client}${s1.mac ? ` (${s1.mac})` : ''}`,
            s1.details,
            s1.is_excluded ? _('EXCLUDED') : _('ACTIVE'),
            s1.is_excluded ? '#ffc107' : '#28a745',
          ),
        );
      }

      if (s2) {
        rows.push(
          renderStageRow(
            2,
            _('Target Classification'),
            `${s2.target}:${s2.port} (${String(s2.proto).toUpperCase()})`,
            s2.details,
            String(s2.target_type || 'host').toUpperCase(),
            s2.is_private_ip ? '#6c757d' : '#007bff',
          ),
        );
      }

      if (s3) {
        const secTitle =
          s3.section_label || s3.matched_section || _('Default rule');
        rows.push(
          renderStageRow(
            3,
            _('Section Matching'),
            `${secTitle} — ${s3.rule_type}: ${s3.rule_value}`,
            s3.details,
            String(s3.action || 'direct').toUpperCase(),
            s3.matched_section
              ? s3.action === 'dns' || s3.action === 'hosts'
                ? '#17a2b8'
                : s3.action === 'unknown'
                  ? '#6c757d'
                  : '#28a745'
              : '#6c757d',
          ),
        );
      }

      if (s4) {
        const dnsUp = s4.dns_upstream || s4.resolver || s4.mode;
        const resMode = s4.dns_resolution || data.dns_resolution || '';
        const resLabel =
          resMode === 'remote_proxy'
            ? _('Resolved on remote proxy')
            : resMode === 'local'
              ? _('Resolved locally')
              : resMode === 'direct_ip'
                ? _('Direct IP')
                : '';
        const dnsDecisionParts = [
          dnsUp,
          resLabel ? `(${resLabel})` : '',
          s4.fake_ip ? `FakeIP: ${s4.fake_ip}` : '',
          s4.resolved_ip ? `IP: ${s4.resolved_ip}` : '',
        ].filter(Boolean);
        rows.push(
          renderStageRow(
            4,
            _('DNS Resolution'),
            dnsDecisionParts.join(' · '),
            s4.details,
            String(s4.mode || 'direct').toUpperCase(),
            s4.mode === 'fakeip' || s4.mode === 'tachyon_dns'
              ? '#28a745'
              : s4.mode === 'custom_dns' ||
                  s4.mode === 'dns' ||
                  s4.mode === 'hosts'
                ? '#17a2b8'
                : '#6c757d',
          ),
        );
      }

      if (s5) {
        const fwLabel =
          s5.name &&
          s5.name !== 'nftables_interception' &&
          s5.name !== 'iptables_interception'
            ? s5.name
            : s5.table?.toLowerCase().includes('iptables')
              ? _('Firewall (iptables)')
              : _('Firewall (nftables)');
        rows.push(
          renderStageRow(
            5,
            fwLabel,
            `${s5.table} / ${s5.chain} → ${s5.action}`,
            s5.details,
            s5.intercepted ? _('INTERCEPTED') : _('BYPASS'),
            s5.intercepted ? '#28a745' : '#6c757d',
          ),
        );
      }

      if (s6) {
        const pbrBadge = s6.table.includes('tun')
          ? _('TUN')
          : s6.table.includes('100') || s6.table.includes('tachyon')
            ? _('TPROXY LO')
            : _('MAIN WAN');
        const pbrColor =
          s6.table.includes('tun') ||
          s6.table.includes('100') ||
          s6.table.includes('tachyon')
            ? '#17a2b8'
            : '#6c757d';
        rows.push(
          renderStageRow(
            6,
            _('Policy Routing'),
            `${_('Table')}: ${s6.table} (${s6.route})`,
            s6.details,
            pbrBadge,
            pbrColor,
          ),
        );
      }

      if (s7) {
        const outSummary = s7.group_tag
          ? `${s7.engine} → ${s7.group_tag} → ${s7.selected_node}${s7.node_type ? ` (${s7.node_type})` : ''}`
          : `${s7.engine} → ${s7.selected_node}`;
        rows.push(
          renderStageRow(
            7,
            _('Engine Outbound'),
            outSummary,
            s7.details,
            String(s7.node_type || s7.outbound_tag || s7.engine).toUpperCase(),
            s7.engaged === false ? '#6c757d' : '#28a745',
          ),
        );
      }

      const stageTable = E(
        'table',
        {
          class: 'table cbi-section-table',
          style:
            'width: 100%; margin-bottom: 8px; font-size: 12px; table-layout: fixed; word-break: break-word;',
        },
        [
          E('thead', {}, [
            E('tr', { class: 'tr cbi-section-table-titles' }, [
              E('th', { class: 'th', style: 'width: 34px;' }, '#'),
              E('th', { class: 'th', style: 'width: 24%;' }, _('Stage')),
              E('th', { class: 'th' }, _('Decision & Details')),
              E(
                'th',
                { class: 'th', style: 'width: 18%; text-align: center;' },
                _('State'),
              ),
            ]),
          ]),
          E('tbody', {}, rows),
        ],
      );

      resultsContainer.appendChild(
        E('div', { style: 'width: 100%; overflow-x: hidden;' }, [stageTable]),
      );
    }

    const eng = data.engine_route_check;
    if (eng && (eng.outbound || eng.action)) {
      const staticOut = String(
        data.selected_outbound ||
          data.outbound ||
          stages?.['7_engine_outbound']?.selected_node ||
          '',
      );
      const engOut = String(eng.effective_outbound || eng.outbound || '');
      const sectionId = String(
        data.matched_section_id || data.matched_section || '',
      ).trim();
      const expectedRuntimeTag = String(data.runtime_outbound_tag || '').trim();
      const engOutLower = engOut.toLowerCase();
      const matchesExpectedSectionRuntime =
        Boolean(engOutLower) &&
        ((Boolean(staticOut) && staticOut.toLowerCase() === engOutLower) ||
          (Boolean(expectedRuntimeTag) &&
            expectedRuntimeTag.toLowerCase() === engOutLower) ||
          (Boolean(sectionId) &&
            (engOutLower === `sel-${sectionId.toLowerCase()}` ||
              engOutLower === `desync-sec-${sectionId.toLowerCase()}` ||
              engOutLower.startsWith(`bal-${sectionId.toLowerCase()}-`))));
      const probe = eng.probe || undefined;
      const formatProbe = (
        label: string,
        entry?: {
          ok?: boolean;
          delay?: number;
          error?: string;
          outbound?: string;
        },
      ) => {
        if (!entry) return null;
        if (entry.ok) {
          return `${label}: OK (${entry.delay ?? 0} ms)`;
        }
        return `${label}: FAIL (${entry.error || 'error'})`;
      };
      const probeParts = [
        formatProbe(_('Routed probe'), probe?.routed),
        formatProbe(_('Direct probe'), probe?.direct),
        formatProbe(_('Proxy probe'), probe?.proxy),
      ].filter(Boolean) as string[];
      const mismatch =
        Boolean(staticOut && engOut) &&
        !matchesExpectedSectionRuntime &&
        engOutLower !== 'direct';

      const engDnsParts = [
        eng.dns_upstream ? `${_('DNS upstream')}: ${eng.dns_upstream}` : '',
        eng.fake_ip ? `FakeIP: ${eng.fake_ip}` : '',
        Array.isArray(eng.destination_addresses) &&
        eng.destination_addresses.length > 0
          ? `${_('Destination IPs')}: ${eng.destination_addresses.join(', ')}`
          : '',
        eng.dns_resolution === 'remote_proxy'
          ? _('Domain resolution occurs on the remote proxy side')
          : eng.dns_resolution === 'local'
            ? _('Domain resolved locally')
            : '',
      ].filter(Boolean);

      resultsContainer.appendChild(
        E(
          'div',
          {
            class: mismatch ? 'alert-message warning' : 'alert-message info',
            style: 'margin-top: 8px; font-size: 12px;',
          },
          [
            E('div', { style: 'font-weight: 600; margin-bottom: 4px;' }, [
              _('Live core check (tachyon-core)'),
              eng.matched_rule
                ? ` — ${eng.matched_rule}${eng.rule_evidence ? ` (${eng.rule_evidence})` : ''}`
                : '',
            ]),
            E(
              'div',
              {},
              `${_('Actual outbound')}: ${engOut || eng.action || '—'}${eng.outbound_type ? ` (${eng.outbound_type})` : ''}`,
            ),
            engDnsParts.length > 0
              ? E('div', { style: 'margin-top: 2px;' }, engDnsParts.join(' · '))
              : E('span'),
            probeParts.length > 0
              ? E('div', { style: 'margin-top: 2px;' }, probeParts.join(' · '))
              : E('span'),
            mismatch
              ? E(
                  'div',
                  { style: 'margin-top: 4px; font-weight: 600;' },
                  _(
                    'Note: static simulation and live core outbound differ; verify active rule order and DNS cache.',
                  ),
                )
              : E('span'),
          ],
        ),
      );
    }

    const traceKind = data.trace_kind || data.engine_route_check?.trace_kind;
    if (traceKind === 'simulation' || Array.isArray(data.live_only_fields)) {
      const liveFields = Array.isArray(data.live_only_fields)
        ? data.live_only_fields.join(', ')
        : 'fake_ip, resolved_ip';
      resultsContainer.appendChild(
        E(
          'div',
          {
            class: 'tachyon-route-simulation-note',
            style:
              'margin-top: 8px; font-size: 11px; opacity: 0.8; padding: 6px 8px; border: 1px dashed var(--border-color-medium, #d1d5db); border-radius: 6px;',
          },
          `${_('Simulation trace: rule matching, selected outbound and configured DNS upstream are computed without real client traffic.')} ${_('Live-only fields')} (${liveFields}) ${_('are populated in active Monitoring connections.')}`,
        ),
      );
    }

    resultsContainer.style.display = 'block';
  };

  const preflightContainer = mountRoutePreflightGuard();

  let traceBtn: HTMLElement | null = null;

  const runExplain = async () => {
    if (isRunning) return;
    const rawTarget = targetInput.value.trim();
    if (!rawTarget) {
      statusLabel.textContent = _(
        'Please enter a target domain, URL, or IP address.',
      );
      return;
    }

    isRunning = true;
    if (traceBtn) (traceBtn as HTMLButtonElement).disabled = true;
    statusLabel.textContent = _('Tracing routing decision pipeline...');

    try {
      const clientVal = clientInput.value.trim() || '192.168.1.100';
      const portVal = Math.max(
        1,
        Math.min(65535, Number(portInput.value) || 443),
      );
      const protoVal = protoSelect.value || 'tcp';

      const result = await runtimeClient.explainRoute(
        clientVal,
        rawTarget,
        portVal,
        protoVal,
      );

      if (!result) {
        statusLabel.textContent = _('Failed to trace route.');
        resultsContainer.innerHTML = '';
        if (typeof resultsContainer.replaceChildren === 'function') {
          resultsContainer.replaceChildren();
        }
        resultsContainer.appendChild(
          E(
            'div',
            { class: 'alert-message warning' },
            _(
              'Could not execute route explain command. Ensure Tachyon backend is installed properly.',
            ),
          ),
        );
        resultsContainer.style.display = 'block';
      } else {
        statusLabel.textContent = _('Route decision trace completed.');
        renderReport(result);
      }
    } catch (err) {
      statusLabel.textContent = _('An unexpected error occurred.');
      resultsContainer.innerHTML = '';
      if (typeof resultsContainer.replaceChildren === 'function') {
        resultsContainer.replaceChildren();
      }
      resultsContainer.appendChild(
        E(
          'div',
          { class: 'alert-message warning' },
          err instanceof Error ? err.message : String(err),
        ),
      );
      resultsContainer.style.display = 'block';
    } finally {
      isRunning = false;
      if (traceBtn) (traceBtn as HTMLButtonElement).disabled = false;
    }
  };

  targetInput.addEventListener('keydown', (ev: KeyboardEvent) => {
    if (ev.key === 'Enter') {
      ev.preventDefault();
      void runExplain();
    }
  });

  traceBtn = renderButton({
    classNames: ['cbi-button-action'],
    icon: renderCircleCheckBigIcon24,
    text: _('Trace Route'),
    onClick: runExplain,
  });

  const presetButtons = ROUTE_PRESETS.map((preset) =>
    renderButton({
      classNames: ['cbi-button'],
      text: `${preset.label} (${preset.port}/${preset.proto.toUpperCase()})`,
      onClick: () => {
        targetInput.value = preset.target;
        portInput.value = String(preset.port);
        protoSelect.value = preset.proto;
        void runExplain();
      },
    }),
  );

  const formNode = E(
    'div',
    {
      class: 'cbi-section-node',
      style:
        'padding: 12px; margin-bottom: 12px; border-radius: 6px; box-sizing: border-box; width: 100%; background: var(--background-color-high, rgba(128,128,128,0.05)); border: 1px solid var(--border-color, rgba(128,128,128,0.15));',
    },
    [
      E(
        'div',
        {
          style:
            'display: flex; flex-wrap: wrap; gap: 8px; align-items: flex-end; width: 100%; box-sizing: border-box;',
        },
        [
          E('div', { style: 'flex: 2 1 180px; min-width: 140px;' }, [
            E(
              'label',
              {
                style:
                  'display: block; font-size: 11px; font-weight: 600; margin-bottom: 4px;',
              },
              _('Target (Domain / IP / URL)'),
            ),
            targetInput,
          ]),
          E('div', { style: 'flex: 1 1 140px; min-width: 120px;' }, [
            E(
              'label',
              {
                style:
                  'display: block; font-size: 11px; font-weight: 600; margin-bottom: 4px;',
              },
              _('Client IP / MAC'),
            ),
            clientInput,
          ]),
          E('div', { style: 'flex: 0 0 80px;' }, [
            E(
              'label',
              {
                style:
                  'display: block; font-size: 11px; font-weight: 600; margin-bottom: 4px;',
              },
              _('Port'),
            ),
            portInput,
          ]),
          E('div', { style: 'flex: 0 0 84px;' }, [
            E(
              'label',
              {
                style:
                  'display: block; font-size: 11px; font-weight: 600; margin-bottom: 4px;',
              },
              _('Protocol'),
            ),
            protoSelect,
          ]),
          E('div', { style: 'flex: 0 0 auto;' }, [traceBtn]),
        ],
      ),
      E(
        'div',
        {
          style:
            'display: flex; flex-wrap: wrap; align-items: center; gap: 6px; margin-top: 10px;',
        },
        [
          E(
            'span',
            {
              style:
                'font-size: 11px; color: var(--text-color-medium, #6c757d); margin-right: 4px;',
            },
            _('Quick presets:'),
          ),
          ...presetButtons,
        ],
      ),
    ],
  );

  const modalContent = E(
    'div',
    {
      class: 'tachyon-route-explain-modal',
      style: 'width: 100%; box-sizing: border-box;',
    },
    [
      formNode,
      ...(preflightContainer ? [preflightContainer] : []),
      statusLabel,
      resultsContainer,
      E(
        'div',
        {
          class: 'right',
          style:
            'display: flex; justify-content: flex-end; gap: 8px; margin-top: 10px;',
        },
        [
          renderButton({
            classNames: ['cbi-button'],
            icon: renderRotateCcwIcon24,
            text: _('Re-run Trace'),
            onClick: runExplain,
          }),
          renderButton({
            classNames: ['cbi-button-neutral'],
            text: _('Close'),
            onClick: () => ui.hideModal(),
          }),
        ],
      ),
    ],
  );

  ui.showModal(_('Route Decision Explainer'), modalContent);

  void runExplain();
}
