// @ts-nocheck
/* eslint-disable */
import { TachyonShellMethods } from '../../../methods';
import { renderButton } from '../../../../partials';
import {
  renderZapIcon,
  renderWrenchIcon,
  renderPlusIcon,
  renderBrainIcon,
  renderFileTextIcon,
  renderCheckIcon,
  renderAlertTriangleIcon,
  renderXIcon,
  renderHourglassIcon,
  renderCircleStopIcon,
  renderShieldIcon,
  renderGlobeIcon,
} from '../../../../icons';
import { showToast } from '../../../../helpers/showToast';
import { renderClientHelloSliceVisualizer } from '../../../../helpers/clientHelloVisualizer';
import {
  FALLBACK_DEVICE_PROFILES,
  SelectedLanDeviceForFuzzer,
  buildFuzzerApplyDevicePayload,
  inferDeviceProfileFromClient,
  resolveEffectiveDeviceProfile,
} from '../../../../helpers/fuzzerDeviceUi';
import { Tachyon } from '../../../types';

export interface FuzzerRuleSection {
  id: string;
  label: string;
  action?: string;
  isGlobal?: boolean;
  domains?: string[];
}

export interface FuzzerModalOptions {
  initialEngine?: Tachyon.FuzzerEngine;
  initialRuleSection?: string;
  initialCustomDomains?: string[];
  availableEngines?: Partial<Record<Tachyon.FuzzerEngine, boolean>>;
  nestedModal?: boolean;
  onApplyStrategy?: (
    engine: Tachyon.FuzzerEngine,
    args: string,
    strategy: Tachyon.FuzzerStrategyResult,
  ) => void | Promise<void>;
}

function normalizeCustomTargetsInput(
  raw: string,
):
  | { ok: true; normalized: string; count: number }
  | { ok: false; error: string } {
  const parts = String(raw || '')
    .split(/[\r\n,;\t ]+/)
    .map((s) => s.trim())
    .filter(Boolean);

  if (parts.length === 0) {
    return { ok: false, error: _('Please enter at least one domain or URL') };
  }

  const normalizedList: string[] = [];
  const seen = new Set<string>();
  const forbiddenCharsRe = /[\s'"\\`$;&|<>()[\]{}]/;
  const hostRe =
    /^([A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?\.)+[A-Za-z]{2,63}$|^([0-9]{1,3}\.){3}[0-9]{1,3}$/;

  for (const rawTok of parts) {
    const cleaned = rawTok.replace(/^\*\./, '').replace(/^\.+/, '');
    if (!cleaned || forbiddenCharsRe.test(cleaned)) {
      return {
        ok: false,
        error: `${_('Invalid target domain or URL')}: ${rawTok}`,
      };
    }

    let candidate = '';
    const protoMatch = cleaned.match(/^(https?|udp):\/\/(.+)$/i);
    if (protoMatch) {
      const scheme = protoMatch[1].toLowerCase();
      const rest = protoMatch[2];
      const hp = rest.match(/^([^/:]+)(?::([0-9]{1,5}))?(\/.*)?$/);
      if (!hp || !hostRe.test(hp[1])) {
        return {
          ok: false,
          error: `${_('Invalid target domain or URL')}: ${rawTok}`,
        };
      }
      if (hp[2]) {
        const port = Number(hp[2]);
        if (!Number.isInteger(port) || port < 1 || port > 65535) {
          return {
            ok: false,
            error: `${_('Invalid target domain or URL')}: ${rawTok}`,
          };
        }
      }
      candidate = `${scheme}://${rest}`;
    } else {
      if (cleaned.includes('://')) {
        return {
          ok: false,
          error: `${_('Invalid target domain or URL')}: ${rawTok}`,
        };
      }
      const bare = cleaned.match(/^([^/:]+)(?::([0-9]{1,5}))?(\/.*)?$/);
      if (!bare || !hostRe.test(bare[1])) {
        return {
          ok: false,
          error: `${_('Invalid target domain or URL')}: ${rawTok}`,
        };
      }
      const portStr = bare[2] || '';
      if (portStr) {
        const port = Number(portStr);
        if (!Number.isInteger(port) || port < 1 || port > 65535) {
          return {
            ok: false,
            error: `${_('Invalid target domain or URL')}: ${rawTok}`,
          };
        }
      }
      const pathPart = bare[3] || '';
      candidate = `https://${bare[1]}${portStr ? `:${portStr}` : ''}${pathPart}`;
    }

    if (!seen.has(candidate)) {
      seen.add(candidate);
      normalizedList.push(candidate);
    }
  }

  return {
    ok: true,
    normalized: normalizedList.join('\n'),
    count: normalizedList.length,
  };
}

export function renderStrategyFuzzerModal(
  ruleNames: Array<string | FuzzerRuleSection> = [],
  options: FuzzerModalOptions = {},
) {
  const normalizedRules: FuzzerRuleSection[] = ruleNames.map((r) =>
    typeof r === 'string' ? { id: r, label: r } : r,
  );
  let pollingInterval: ReturnType<typeof setInterval> | null = null;
  let isPolling = false;
  let inspectPollingInterval: ReturnType<typeof setInterval> | null = null;
  let isInspectPolling = false;
  let inspectTarget = 'youtube_suite';
  let inspectCustomTargets = '';
  let inspectBrute = false;
  let inspectVerifyKb = 64;
  let inspectProbeProtocols = true;
  let inspectState: Tachyon.FuzzerInspectStatusResponse | null = null;
  let inspectTabInitialized = false;
  let availableEngines: Record<Tachyon.FuzzerEngine, boolean> = {
    desync:
      typeof options.availableEngines?.desync === 'boolean'
        ? options.availableEngines.desync
        : true,
  };
  const isEngineAvailable = (): boolean => Boolean(availableEngines.desync);

  // Modal State
  let activeTab:
    | 'benchmark'
    | 'inspector'
    | 'patterns'
    | 'custom'
    | 'ai'
    | 'history'
    | 'scoreboard' = 'benchmark';
  const selectedEngine: Tachyon.FuzzerEngine = 'desync';
  const initialCustomList = (options.initialCustomDomains || [])
    .map((d) => String(d || '').trim())
    .filter(Boolean);
  let selectedTarget: Tachyon.FuzzerTarget =
    initialCustomList.length > 0 ? 'custom' : 'youtube_suite';
  let customUrl = initialCustomList.join('\n');
  let selectedRuleSection = options.initialRuleSection || '';
  let userChangedRuleSection = Boolean(options.initialRuleSection);
  let selectedMode: Tachyon.FuzzerMode = 'presets';
  let selectedTimeout = 2700;
  let selectedDeviceProfile = 'auto';
  let selectedLanDevices: SelectedLanDeviceForFuzzer[] = [];
  let isRunning = false;
  let currentState: Tachyon.FuzzerState | null = null;
  let resultFilter: 'all' | 'success' | 'fast' = 'all';
  let autoApplyEnabled = false;
  let autoAppliedJobId: string | null = null;
  let stoppedManually = false;
  // eslint-disable-next-line @typescript-eslint/no-unused-vars
  let currentDpiDetection: Tachyon.FuzzerDpiDetection | null = null;
  let startBtnRef: HTMLElement | null = null;
  let updateUseSectionDomainsBtnFn: (() => void) | null = null;

  // Patterns Config State
  let patternsConfig: Tachyon.FuzzerPatternsConfig = {
    desync: {
      modes: ['fake_split', 'tlsrec', 'disorder', 'split', 'fake', 'oob'],
      split_poses: ['midsld', 'sni', 1, 2],
      fake_ttls: [3, 4, 5, 6, 8],
      fake_snis: ['www.google.com', 'dl.google.com', 'ya.ru'],
      repeats: [1, 2, 3, 4],
      split_delays: [1, 2, 3],
      udp_fakes: [true, false],
    },
    custom_strategies: [],
  };

  const modalContainer = E('div', {
    class: 'tachyon_fuzzer_modal tachyon-strategy-fuzzer-modal',
    style:
      'display: flex; flex-direction: column; gap: 14px; width: 100%; box-sizing: border-box;',
  });

  // ── Tab Bar Navigation ────────────────────────────────────────────────────
  const tabButtons: Record<string, HTMLElement> = {};

  const createTabButton = (
    id:
      | 'benchmark'
      | 'inspector'
      | 'patterns'
      | 'custom'
      | 'ai'
      | 'history'
      | 'scoreboard',
    iconRenderer: (size?: number) => SVGElement,
    label: string,
  ) => {
    const btn = E(
      'button',
      {
        type: 'button',
        class: `cbi-button ${activeTab === id ? 'cbi-button-action' : 'cbi-button-neutral'}`,
        style:
          'display: inline-flex; align-items: center; gap: 6px; padding: 6px 14px; font-size: 12px; font-weight: 500; border-radius: 6px; cursor: pointer;',
      },
      [iconRenderer(14), E('span', {}, label)],
    );
    btn.addEventListener('click', () => {
      activeTab = id;
      updateTabVisibility();
    });
    tabButtons[id] = btn;
    return btn;
  };

  const tabBar = E(
    'div',
    {
      style:
        'display: flex; gap: 8px; border-bottom: 1px solid var(--tachyon-border-subtle, var(--border-color-medium, rgba(128,128,128,0.2))); padding-bottom: 10px; flex-wrap: wrap;',
    },
    [
      createTabButton('benchmark', renderZapIcon, _('Benchmark & Test')),
      createTabButton('inspector', renderGlobeIcon, _('Path Inspector')),
      createTabButton('patterns', renderWrenchIcon, _('Pattern Builder')),
      createTabButton('custom', renderPlusIcon, _('My Strategies')),
      createTabButton('ai', renderBrainIcon, _('AI Doctor RAG')),
      createTabButton('history', renderFileTextIcon, _('History')),
      createTabButton('scoreboard', renderShieldIcon, _('L3 Scoreboard')),
    ],
  );

  const tabContentBenchmark = E('div', {
    style: 'display: flex; flex-direction: column; gap: 14px;',
  });
  const tabContentInspector = E('div', {
    style:
      'display: none; flex-direction: column; gap: 14px; min-width: 0; max-width: 100%; box-sizing: border-box;',
  });
  const tabContentPatterns = E('div', {
    style: 'display: none; flex-direction: column; gap: 14px;',
  });
  const tabContentCustom = E('div', {
    style: 'display: none; flex-direction: column; gap: 14px;',
  });
  const tabContentAi = E('div', {
    style: 'display: none; flex-direction: column; gap: 14px;',
  });
  const tabContentHistory = E('div', {
    style: 'display: none; flex-direction: column; gap: 14px;',
  });
  const tabContentScoreboard = E('div', {
    style: 'display: none; flex-direction: column; gap: 14px;',
  });

  const updateTabVisibility = () => {
    for (const key in tabButtons) {
      tabButtons[key].className =
        `cbi-button ${activeTab === key ? 'cbi-button-action' : 'cbi-button-neutral'}`;
    }
    tabContentBenchmark.style.display =
      activeTab === 'benchmark' ? 'flex' : 'none';
    tabContentInspector.style.display =
      activeTab === 'inspector' ? 'flex' : 'none';
    tabContentPatterns.style.display =
      activeTab === 'patterns' ? 'flex' : 'none';
    tabContentCustom.style.display = activeTab === 'custom' ? 'flex' : 'none';
    tabContentAi.style.display = activeTab === 'ai' ? 'flex' : 'none';
    tabContentHistory.style.display = activeTab === 'history' ? 'flex' : 'none';
    tabContentScoreboard.style.display =
      activeTab === 'scoreboard' ? 'flex' : 'none';

    if (activeTab === 'inspector') void openInspectorTab();
    if (activeTab === 'patterns') renderPatternsTab();
    if (activeTab === 'custom') renderCustomTab();
    if (activeTab === 'history') renderHistoryTab();
    if (activeTab === 'scoreboard') renderScoreboardTab();
  };

  // ═════════════════════════════════════════════════════════════════════════════
  // TAB 1: BENCHMARK & RUN
  // ═════════════════════════════════════════════════════════════════════════════

  const controlsGrid = E('div', {
    style:
      'display: grid; grid-template-columns: 1fr 1fr; gap: 12px 16px; align-items: start;',
  });

  const selectStyle = 'width: 100%; min-height: 36px;';
  const labelStyle =
    'font-size: 11px; font-weight: 600; color: var(--tachyon-text-secondary, var(--text-color-medium, #52525b)); letter-spacing: 0.02em;';
  const groupStyle = 'display: flex; flex-direction: column; gap: 5px;';

  // Rule Apply Target Select & Dynamic Filter
  const ruleSelect = E('select', {
    class: 'cbi-input-select',
    style: selectStyle,
  });

  const dpiActions = ['desync'];

  const getApplicableRules = (engine: Tachyon.FuzzerEngine) => {
    const eligible = normalizedRules.filter((r) => {
      if (!r.id || r.id === 'global' || r.id === 'default' || r.isGlobal) {
        return false;
      }
      if (r.action !== undefined) {
        return dpiActions.includes(r.action);
      }
      return true;
    });
    const exact = eligible.filter((r) => r.action === engine);
    const otherDpi = eligible.filter(
      (r) => r.action !== undefined && r.action !== engine,
    );
    const untyped = eligible.filter((r) => r.action === undefined);
    return [...exact, ...otherDpi, ...untyped];
  };

  const selectedTargetSet = new Set<string>(
    initialCustomList.length > 0 ? ['custom'] : ['youtube_suite'],
  );
  const targetCheckboxes = new Map<string, HTMLInputElement>();

  const populateRuleSelect = (autoMatchTarget = false) => {
    const applicable = getApplicableRules(selectedEngine);
    (ruleSelect as HTMLSelectElement).replaceChildren();

    if (applicable.length === 0) {
      const emptyOpt = E(
        'option',
        { value: '', disabled: true, selected: true },
        _('No applicable rule sections found'),
      );
      ruleSelect.appendChild(emptyOpt);
      selectedRuleSection = '';
      (ruleSelect as HTMLSelectElement).value = '';
    } else {
      if (autoMatchTarget && !userChangedRuleSection) {
        const targetKeywords = Array.from(selectedTargetSet)
          .map((t) => t.replace(/_suite$/, '').toLowerCase())
          .filter((k) => k && k !== 'custom');
        for (const kw of targetKeywords) {
          const found = applicable.find(
            (r) =>
              r.id.toLowerCase().includes(kw) ||
              r.label.toLowerCase().includes(kw),
          );
          if (found) {
            selectedRuleSection = found.id;
            break;
          }
        }
      }
      let matchedCurrent = false;
      applicable.forEach((r, idx) => {
        const actionTag = r.action ? ` [${r.action}]` : '';
        const isSelected = selectedRuleSection
          ? r.id === selectedRuleSection
          : idx === 0;
        if (isSelected) {
          matchedCurrent = true;
          selectedRuleSection = r.id;
        }
        const opt = E(
          'option',
          isSelected ? { value: r.id, selected: true } : { value: r.id },
          `${r.label}${actionTag}`,
        );
        ruleSelect.appendChild(opt);
      });
      if (!matchedCurrent && applicable.length > 0) {
        selectedRuleSection = applicable[0].id;
      }
      (ruleSelect as HTMLSelectElement).value = selectedRuleSection;
    }
    if (updateUseSectionDomainsBtnFn) {
      updateUseSectionDomainsBtnFn();
    }
  };

  populateRuleSelect(true);

  ruleSelect.addEventListener('change', () => {
    userChangedRuleSection = true;
    selectedRuleSection = (ruleSelect as HTMLSelectElement).value;
    if (updateUseSectionDomainsBtnFn) {
      updateUseSectionDomainsBtnFn();
    }
  });

  const syncEngineAvailability = () => {
    if (startBtnRef && !isRunning) {
      (startBtnRef as HTMLButtonElement).disabled = !isEngineAvailable();
    }
    populateRuleSelect();
  };

  syncEngineAvailability();

  // 2. Target Multi-Select Checkboxes (allows selecting multiple suites at once, e.g. YouTube + Discord + CS2)
  const targetSuiteOptions: Array<{ value: string; label: string }> = [
    {
      value: 'youtube_suite',
      label: _('YouTube (Web + 4K Stream + CDN)'),
    },
    {
      value: 'discord_suite',
      label: _('Discord (Gateway + Voice + CDN)'),
    },
    {
      value: 'cs2_faceit_suite',
      label: _('CS2 / Faceit / Cybershoke (Web + API + UDP)'),
    },
    {
      value: 'gaming_udp_suite',
      label: _('Gaming & Voice UDP (STUN + Source)'),
    },
    {
      value: 'twitch_suite',
      label: _('Twitch (Live Stream + HLS CDN)'),
    },
    {
      value: 'twitter_suite',
      label: _('X / Twitter (API + Media CDN)'),
    },
    {
      value: 'chatgpt_suite',
      label: _('ChatGPT / OpenAI Suite'),
    },
    {
      value: 'instagram_suite',
      label: _('Instagram / Meta (Web + CDN)'),
    },
    {
      value: 'telegram_suite',
      label: _('Telegram (Web + Bot API)'),
    },
    {
      value: 'rutracker_suite',
      label: _('RuTracker Suite'),
    },
    {
      value: 'quic_http3',
      label: _('QUIC / HTTP/3 (UDP 443)'),
    },
    {
      value: 'custom',
      label: _('Custom Target URL(s)...'),
    },
  ];

  const customUrlInput = E(
    'textarea',
    {
      class: 'cbi-input-text',
      placeholder:
        'youtube.com\ndiscord.com, example.org:8443/path\nhttps://www.faceit.com\nudp://stun.l.google.com:19302',
      rows: 3,
      style: `width: 100%; display: ${
        selectedTargetSet.has('custom') ? 'block' : 'none'
      }; margin-top: 4px; resize: vertical; min-height: 64px; padding: 8px 10px; font-size: 12px; font-family: monospace; line-height: 1.5; border-radius: 4px; box-sizing: border-box; background: var(--tachyon-bg-card-elevated, var(--background-color-low, rgba(128,128,128,0.08))); border: 1px solid var(--tachyon-border-subtle, var(--border-color-medium, rgba(128,128,128,0.2))); color: var(--tachyon-text-main, var(--text-color-high, inherit));`,
    },
    customUrl,
  );
  if (customUrl) {
    (customUrlInput as HTMLTextAreaElement).value = customUrl;
  }

  const syncSelectedTargets = () => {
    if (selectedTargetSet.size === 0) {
      selectedTargetSet.add('youtube_suite');
      const ytCb = targetCheckboxes.get('youtube_suite');
      if (ytCb) ytCb.checked = true;
    }
    selectedTarget = Array.from(selectedTargetSet).join(
      ',',
    ) as Tachyon.FuzzerTarget;
    (customUrlInput as HTMLElement).style.display = selectedTargetSet.has(
      'custom',
    )
      ? 'block'
      : 'none';
    if (!userChangedRuleSection) {
      populateRuleSelect(true);
    }
  };

  const applyQuickTargetPreset = (keys: string[]) => {
    selectedTargetSet.clear();
    keys.forEach((k) => selectedTargetSet.add(k));
    targetCheckboxes.forEach((cb, key) => {
      cb.checked = selectedTargetSet.has(key);
    });
    syncSelectedTargets();
  };

  const quickTargetBar = E(
    'div',
    {
      style:
        'display: flex; flex-wrap: wrap; gap: 6px; align-items: center; margin-bottom: 2px;',
    },
    [
      E('span', { style: 'font-size: 11px; opacity: 0.7;' }, _('Quick combo:')),
      (() => {
        const btn = E(
          'button',
          {
            type: 'button',
            class: 'cbi-button cbi-button-neutral',
            style: 'padding: 2px 8px; font-size: 11px; border-radius: 4px;',
          },
          _('YouTube + Discord + CS2'),
        );
        btn.addEventListener('click', () =>
          applyQuickTargetPreset([
            'youtube_suite',
            'discord_suite',
            'cs2_faceit_suite',
          ]),
        );
        return btn;
      })(),
      (() => {
        const btn = E(
          'button',
          {
            type: 'button',
            class: 'cbi-button cbi-button-neutral',
            style: 'padding: 2px 8px; font-size: 11px; border-radius: 4px;',
          },
          _('CS2 / Faceit + Discord (Games + UDP)'),
        );
        btn.addEventListener('click', () =>
          applyQuickTargetPreset(['cs2_faceit_suite', 'discord_suite']),
        );
        return btn;
      })(),
      (() => {
        const btn = E(
          'button',
          {
            type: 'button',
            class: 'cbi-button cbi-button-neutral',
            style: 'padding: 2px 8px; font-size: 11px; border-radius: 4px;',
          },
          _('YouTube Only'),
        );
        btn.addEventListener('click', () =>
          applyQuickTargetPreset(['youtube_suite']),
        );
        return btn;
      })(),
    ],
  );

  const targetCheckboxGrid = E(
    'div',
    {
      style:
        'display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: 6px 10px; padding: 8px 10px; border-radius: 6px; background: var(--tachyon-bg-card-elevated, var(--background-color-low, rgba(128,128,128,0.06))); border: 1px solid var(--tachyon-border-subtle, var(--border-color-medium, rgba(128,128,128,0.18)));',
    },
    targetSuiteOptions.map((opt) => {
      const cb = E('input', {
        type: 'checkbox',
        checked: selectedTargetSet.has(opt.value) || undefined,
        style: 'margin: 0; cursor: pointer;',
      }) as HTMLInputElement;
      cb.checked = selectedTargetSet.has(opt.value);
      targetCheckboxes.set(opt.value, cb);
      cb.addEventListener('change', () => {
        if (cb.checked) {
          if (
            opt.value === 'custom' &&
            selectedTargetSet.has('youtube_suite')
          ) {
            selectedTargetSet.delete('youtube_suite');
            const ytCb = targetCheckboxes.get('youtube_suite');
            if (ytCb) ytCb.checked = false;
          }
          selectedTargetSet.add(opt.value);
        } else {
          selectedTargetSet.delete(opt.value);
        }
        syncSelectedTargets();
      });
      return E(
        'label',
        {
          style:
            'display: flex; align-items: center; gap: 7px; font-size: 12px; cursor: pointer; user-select: none; line-height: 1.3;',
        },
        [cb, E('span', {}, opt.label)],
      );
    }),
  );

  customUrlInput.addEventListener('input', () => {
    customUrl = (customUrlInput as HTMLTextAreaElement).value.trim();
  });

  const useSectionDomainsBtn = E(
    'button',
    {
      type: 'button',
      class: 'cbi-button cbi-button-neutral',
      style:
        'display: none; align-self: flex-start; margin-top: 4px; padding: 3px 10px; font-size: 11px; border-radius: 4px;',
    },
    _('Use domains from section'),
  );

  updateUseSectionDomainsBtnFn = () => {
    const activeRule = normalizedRules.find(
      (r) => r.id === selectedRuleSection,
    );
    const hasDomains = Boolean(
      activeRule?.domains && activeRule.domains.length > 0,
    );
    (useSectionDomainsBtn as HTMLElement).style.display = hasDomains
      ? 'inline-flex'
      : 'none';
  };
  updateUseSectionDomainsBtnFn();

  useSectionDomainsBtn.addEventListener('click', () => {
    const activeRule = normalizedRules.find(
      (r) => r.id === selectedRuleSection,
    );
    if (!activeRule?.domains || activeRule.domains.length === 0) return;
    const joined = activeRule.domains.join('\n');
    (customUrlInput as HTMLTextAreaElement).value = joined;
    customUrl = joined;
    selectedTargetSet.delete('youtube_suite');
    const ytCb = targetCheckboxes.get('youtube_suite');
    if (ytCb) ytCb.checked = false;
    selectedTargetSet.add('custom');
    const customCb = targetCheckboxes.get('custom');
    if (customCb) customCb.checked = true;
    syncSelectedTargets();
  });

  const targetGroup = E(
    'div',
    { style: `${groupStyle} grid-column: 1 / -1;` },
    [
      E(
        'div',
        {
          style:
            'display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 6px;',
        },
        [
          E(
            'label',
            { style: labelStyle },
            _(
              'Target Services / Suites (select one or multiple for unified strategy)',
            ),
          ),
          quickTargetBar,
        ],
      ),
      targetCheckboxGrid,
      useSectionDomainsBtn,
      customUrlInput,
    ],
  );

  // 3. Search Mode Select
  const modeSelect = E(
    'select',
    { class: 'cbi-input-select', style: selectStyle },
    [
      E(
        'option',
        { value: 'presets', selected: true },
        _('Quick Benchmark (Presets ~30+)'),
      ),
      E(
        'option',
        { value: 'adaptive' },
        _('Adaptive Smart Fuzzing (Genetic / Prior Seeds)'),
      ),
      E(
        'option',
        { value: 'combinatorial' },
        _('Combinatorial Deep Fuzzing (~150-300+)'),
      ),
      E('option', { value: 'custom' }, _('My Custom Strategies Only')),
    ],
  );
  modeSelect.addEventListener('change', () => {
    selectedMode = (modeSelect as HTMLSelectElement)
      .value as Tachyon.FuzzerMode;
  });

  const modeGroup = E('div', { style: groupStyle }, [
    E('label', { style: labelStyle }, _('Search Mode')),
    modeSelect,
  ]);

  // 4. Timeout Select
  const timeoutSelect = E(
    'select',
    { class: 'cbi-input-select', style: selectStyle },
    [
      E('option', { value: '900' }, _('15 min — Quick')),
      E('option', { value: '1800' }, _('30 min — Standard')),
      E(
        'option',
        { value: '2700', selected: true },
        _('45 min — Deep (Recommended)'),
      ),
      E('option', { value: '3600' }, _('60 min — Exhaustive')),
      E('option', { value: '0' }, _('Unlimited — Wait for all tests')),
    ],
  );
  timeoutSelect.addEventListener('change', () => {
    selectedTimeout = parseInt((timeoutSelect as HTMLSelectElement).value, 10);
  });

  const timeoutGroup = E('div', { style: groupStyle }, [
    E('label', { style: labelStyle }, _('Benchmark Timeout')),
    timeoutSelect,
  ]);

  // 5. Rule Apply Target Group
  const hideSectionPicker =
    Boolean(options.onApplyStrategy) && normalizedRules.length === 0;

  const ruleGroup = E(
    'div',
    {
      style: hideSectionPicker
        ? `${groupStyle} display: none;`
        : `${groupStyle} grid-column: 1 / -1;`,
    },
    [E('label', { style: labelStyle }, _('Apply Strategy To')), ruleSelect],
  );

  // 6. Device Profile & LAN Device Binding Group
  let deviceProfilesCatalog: Tachyon.FuzzerDeviceProfile[] = [
    ...FALLBACK_DEVICE_PROFILES,
  ];
  const deviceProfileSelect = E(
    'select',
    { class: 'cbi-input-select', style: selectStyle },
    deviceProfilesCatalog.map((p) =>
      E(
        'option',
        { value: p.id, selected: p.id === selectedDeviceProfile },
        p.name || p.name_en || p.id,
      ),
    ),
  );
  const deviceProfileHint = E(
    'div',
    {
      style:
        'font-size: 11px; margin-top: 4px; color: var(--tachyon-text-secondary, var(--text-color-medium, #64748b)); line-height: 1.35;',
    },
    deviceProfilesCatalog[0]?.description || '',
  );
  const syncDeviceProfileHint = () => {
    const effective = resolveEffectiveDeviceProfile(
      selectedDeviceProfile,
      selectedLanDevices,
    );
    const meta =
      deviceProfilesCatalog.find((p) => p.id === effective) ||
      deviceProfilesCatalog[0];
    if (!meta) return;
    const prefix =
      selectedDeviceProfile === 'auto' &&
      effective !== 'auto' &&
      selectedLanDevices.length > 0
        ? `[${_('Auto')}: ${meta.name}] `
        : '';
    deviceProfileHint.textContent = `${prefix}${meta.description || ''}`;
  };
  deviceProfileSelect.addEventListener('change', () => {
    selectedDeviceProfile = (deviceProfileSelect as HTMLSelectElement).value;
    syncDeviceProfileHint();
  });

  const deviceProfileGroup = E(
    'div',
    { style: `${groupStyle} grid-column: 1 / -1;` },
    [
      E('label', { style: labelStyle }, _('Device Profile')),
      deviceProfileSelect,
      deviceProfileHint,
    ],
  );

  const lanDevicesListEl = E('div', {
    style: 'display: flex; flex-wrap: wrap; gap: 6px; margin-top: 4px;',
  });
  const lanDevicesHintEl = E(
    'div',
    {
      style:
        'font-size: 11px; margin-top: 4px; color: var(--tachyon-text-secondary, var(--text-color-medium, #64748b)); line-height: 1.35;',
    },
    _(
      'Optional: select specific LAN devices to create a priority per-device rule above general desync sections.',
    ),
  );
  const lanDevicesGroup = E(
    'div',
    {
      style: hideSectionPicker
        ? `${groupStyle} display: none;`
        : `${groupStyle} grid-column: 1 / -1;`,
    },
    [
      E('label', { style: labelStyle }, _('Bind Strategy to LAN Devices')),
      lanDevicesListEl,
      lanDevicesHintEl,
    ],
  );

  const renderLanDeviceChips = (clients: Tachyon.LanClient[]) => {
    lanDevicesListEl.replaceChildren();
    if (!Array.isArray(clients) || clients.length === 0) {
      lanDevicesListEl.appendChild(
        E(
          'span',
          { style: 'font-size: 11px; opacity: 0.72;' },
          _('No active LAN devices reported yet'),
        ),
      );
      return;
    }
    for (const c of clients) {
      const ip = String(c.ip || '').trim();
      const mac = String(c.mac || '').trim();
      if (!ip && !mac) continue;
      const key = `${ip}|${mac}`;
      const inferred = inferDeviceProfileFromClient({
        hostname: c.hostname,
        mac,
      });
      const displayName = c.hostname || ip || mac;
      const chip = E(
        'button',
        {
          type: 'button',
          class: 'cbi-button',
          style:
            'padding: 3px 8px; font-size: 11px; border-radius: 6px; display: inline-flex; align-items: center; gap: 5px; transition: all 0.15s ease;',
          title: `${displayName} (${ip || mac}) · ${inferred}`,
        },
        [
          E('span', {}, displayName),
          ...(ip && displayName !== ip
            ? [E('span', { style: 'opacity: 0.7;' }, ip)]
            : []),
        ],
      );
      const applyChipVisual = () => {
        const active = selectedLanDevices.some(
          (d) => `${d.ip}|${d.mac}` === key,
        );
        (chip as HTMLElement).style.background = active
          ? 'var(--tachyon-accent, #0a84ff)'
          : 'transparent';
        (chip as HTMLElement).style.color = active ? '#fff' : 'inherit';
        (chip as HTMLElement).style.borderColor = active
          ? 'var(--tachyon-accent, #0a84ff)'
          : 'var(--border-color-low, rgba(128,128,128,0.3))';
      };
      applyChipVisual();
      chip.addEventListener('click', () => {
        const exists = selectedLanDevices.some(
          (d) => `${d.ip}|${d.mac}` === key,
        );
        if (exists) {
          selectedLanDevices = selectedLanDevices.filter(
            (d) => `${d.ip}|${d.mac}` !== key,
          );
        } else {
          selectedLanDevices = [
            ...selectedLanDevices,
            {
              ip,
              mac,
              name: displayName,
              inferredProfile: inferred,
            },
          ];
        }
        applyChipVisual();
        syncDeviceProfileHint();
      });
      lanDevicesListEl.appendChild(chip);
    }
  };

  void TachyonShellMethods.getFuzzerDeviceProfiles()
    .then((res) => {
      if (
        res.success &&
        Array.isArray(res.data?.profiles) &&
        res.data.profiles.length > 0
      ) {
        const profiles = res.data.profiles;
        deviceProfilesCatalog = profiles;
        deviceProfileSelect.replaceChildren(
          ...profiles.map((p) =>
            E(
              'option',
              { value: p.id, selected: p.id === selectedDeviceProfile },
              p.name || p.name_en || p.id,
            ),
          ),
        );
        syncDeviceProfileHint();
      }
    })
    .catch(() => undefined);

  if (!hideSectionPicker) {
    void TachyonShellMethods.getLanClients()
      .then((res) => {
        renderLanDeviceChips(
          res.success && res.data?.clients ? res.data.clients : [],
        );
      })
      .catch(() => renderLanDeviceChips([]));
  }

  controlsGrid.append(
    modeGroup,
    timeoutGroup,
    deviceProfileGroup,
    lanDevicesGroup,
    ruleGroup,
    targetGroup,
  );

  // Auto-Apply Toggle
  const autoApplyCheckbox = E('input', {
    type: 'checkbox',
    id: 'tachyon-fuzzer-auto-apply',
    style: 'margin: 0;',
  });
  autoApplyCheckbox.addEventListener('change', () => {
    autoApplyEnabled = (autoApplyCheckbox as HTMLInputElement).checked;
  });

  const autoApplyGroup = E(
    'div',
    {
      style: hideSectionPicker
        ? 'display: none;'
        : 'display: flex; align-items: center; padding: 6px 0 2px 0; grid-column: 1 / -1; gap: 8px;',
    },
    [
      E(
        'div',
        {
          style:
            'font-size: 12px; cursor: pointer; display: flex; align-items: center; gap: 6px; color: var(--tachyon-text-secondary, var(--text-color-medium, #52525b));',
        },
        [autoApplyCheckbox, E('span', {}, _('Auto-apply best strategy'))],
      ),
    ],
  );
  controlsGrid.append(autoApplyGroup);

  // DPI Detection Banner
  const dpiDetectionBanner = E('div', {
    id: 'tachyon-fuzzer-dpi-banner',
    style:
      'display: none; padding: 10px 14px; border-radius: 6px; font-size: 12px; line-height: 1.4; box-sizing: border-box;',
  });

  // Progress Bar
  const progressContainer = E(
    'div',
    {
      style:
        'display: none; flex-direction: column; gap: 6px; padding: 10px 14px; background: var(--tachyon-bg-card-elevated, var(--background-color-low, rgba(128,128,128,0.08))); border-radius: 6px; border: 1px solid var(--tachyon-border-subtle, var(--border-color-medium, rgba(128,128,128,0.18))); min-height: 62px; box-sizing: border-box;',
    },
    [
      E(
        'div',
        {
          style:
            'display: flex; justify-content: space-between; font-size: 12px; font-weight: 600;',
        },
        [
          E(
            'span',
            {
              id: 'tachyon-fuzzer-status-text',
              style: 'display: inline-flex; align-items: center; gap: 6px;',
            },
            _('Benchmarking in progress...'),
          ),
          E('span', { id: 'tachyon-fuzzer-progress-pct' }, '0%'),
        ],
      ),
      E(
        'div',
        {
          style:
            'width: 100%; height: 6px; background: rgba(128,128,128,0.2); border-radius: 3px; overflow: hidden;',
        },
        [
          E('div', {
            id: 'tachyon-fuzzer-progress-bar',
            style:
              'height: 100%; width: 0%; background: #007bff; transition: width 0.3s ease;',
          }),
        ],
      ),
      E(
        'div',
        {
          id: 'tachyon-fuzzer-current-strategy',
          style: 'font-size: 11px; opacity: 0.75; font-family: monospace;',
        },
        '',
      ),
    ],
  );

  const applyBestBtn = renderButton({
    text: _('Apply Best Match'),
    classNames: ['cbi-button-save'],
    disabled: true,
    onClick: () => handleApplyBest(),
  });
  applyBestBtn.id = 'tachyon-fuzzer-apply-best-btn';

  // Results Filter Toolbar
  const filterToolbar = E(
    'div',
    {
      style:
        'display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 8px;',
    },
    [
      E('div', { style: 'display: flex; gap: 6px; align-items: center;' }, [
        E(
          'span',
          { style: 'font-size: 11px; opacity: 0.7; margin-right: 4px;' },
          _('Filter:'),
        ),
        (() => {
          const bAll = E(
            'button',
            {
              type: 'button',
              class: 'cbi-button cbi-button-action',
              style: 'padding: 2px 10px; font-size: 11px;',
            },
            _('All'),
          );
          const bOk = E(
            'button',
            {
              type: 'button',
              class: 'cbi-button cbi-button-neutral',
              style:
                'padding: 2px 10px; font-size: 11px; display: inline-flex; align-items: center; gap: 4px;',
            },
            [renderCheckIcon(12), E('span', {}, _('Working only'))],
          );
          const bFast = E(
            'button',
            {
              type: 'button',
              class: 'cbi-button cbi-button-neutral',
              style:
                'padding: 2px 10px; font-size: 11px; display: inline-flex; align-items: center; gap: 4px;',
            },
            [renderZapIcon(12), E('span', {}, _('Fast (>1MB/s)'))],
          );

          const setFilter = (
            f: 'all' | 'success' | 'fast',
            btn: HTMLElement,
          ) => {
            resultFilter = f;
            [bAll, bOk, bFast].forEach(
              (b) => (b.className = 'cbi-button cbi-button-neutral'),
            );
            btn.className = 'cbi-button cbi-button-action';
            if (currentState) renderResults(currentState);
          };

          bAll.addEventListener('click', () => setFilter('all', bAll));
          bOk.addEventListener('click', () => setFilter('success', bOk));
          bFast.addEventListener('click', () => setFilter('fast', bFast));

          return E('div', { style: 'display: flex; gap: 4px;' }, [
            bAll,
            bOk,
            bFast,
          ]);
        })(),
      ]),
      E('div', { style: 'display: flex; gap: 8px;' }, [applyBestBtn]),
    ],
  );

  // Results Table
  const resultsContainer = E('div', {
    style:
      'max-height: 380px; overflow-y: auto; overflow-x: hidden; border: 1px solid var(--border, rgba(128, 128, 128, 0.18)); border-radius: 6px; width: 100%; box-sizing: border-box; background: var(--bg, #121215);',
  });

  const tableEl = E(
    'table',
    {
      class: 'table cbi-section-table',
      style:
        'width: 100%; table-layout: fixed; word-break: break-word; margin: 0; font-size: 12px; text-align: left; border-collapse: collapse;',
    },
    [
      E(
        'thead',
        {
          class: 'cbi-section-table-titles',
          style:
            'background: var(--surface, #16161a); color: var(--text2, #a1a1aa); position: sticky; top: 0; z-index: 2; border-bottom: 1px solid var(--border, rgba(128, 128, 128, 0.18));',
        },
        [
          E('tr', { class: 'cbi-section-table-titles' }, [
            E(
              'th',
              {
                class: 'cbi-section-table-cell',
                style: 'padding: 8px 6px; width: 5%;',
              },
              '#',
            ),
            E(
              'th',
              { class: 'cbi-section-table-cell', style: 'padding: 8px 10px;' },
              _('Strategy & Parameters'),
            ),
            E(
              'th',
              {
                class: 'cbi-section-table-cell',
                style: 'padding: 8px 6px; width: 18%;',
              },
              _('Status / Suite'),
            ),
            E(
              'th',
              {
                class: 'cbi-section-table-cell',
                style: 'padding: 8px 6px; width: 9%;',
              },
              _('TTFB'),
            ),
            E(
              'th',
              {
                class: 'cbi-section-table-cell',
                style: 'padding: 8px 6px; width: 9%;',
              },
              _('Speed'),
            ),
            E(
              'th',
              {
                class: 'cbi-section-table-cell',
                style: 'padding: 8px 6px; width: 7%;',
              },
              _('Score'),
            ),
            E(
              'th',
              {
                class: 'cbi-section-table-cell',
                style: 'padding: 8px 6px; width: 10%; text-align: center;',
              },
              _('Actions'),
            ),
          ]),
        ],
      ),
      E('tbody', { id: 'tachyon-fuzzer-results-tbody' }, [
        E(
          'tr',
          {},
          E(
            'td',
            {
              colSpan: 7,
              style: 'padding: 24px; text-align: center; opacity: 0.6;',
            },
            _(
              'No benchmark results yet. Configure options and click "Start Benchmark".',
            ),
          ),
        ),
      ]),
    ],
  );

  resultsContainer.appendChild(tableEl);

  let nestedOverlayEl: HTMLElement | null = null;
  let onEscKey: ((e: KeyboardEvent) => void) | null = null;
  const prevFuzzerFocus =
    typeof document !== 'undefined'
      ? (document.activeElement as HTMLElement | null)
      : null;
  let restoredFuzzerFocus = false;

  const closeModal = () => {
    isDisposed = true;
    stopPolling();
    stopInspectPolling();
    if (onEscKey && typeof document !== 'undefined') {
      document.removeEventListener('keydown', onEscKey);
      onEscKey = null;
    }
    if (options.nestedModal) {
      if (nestedOverlayEl) {
        nestedOverlayEl.remove();
        nestedOverlayEl = null;
      }
    } else if (typeof ui?.hideModal === 'function') {
      ui.hideModal();
    }
    if (!restoredFuzzerFocus) {
      restoredFuzzerFocus = true;
      if (prevFuzzerFocus && prevFuzzerFocus.isConnected !== false) {
        prevFuzzerFocus.focus?.();
      }
    }
  };

  // Footer Actions for Benchmark
  const startBtn = renderButton({
    icon: () => renderZapIcon(14),
    text: _('Start Benchmark'),
    classNames: ['cbi-button-action'],
    disabled: !isEngineAvailable(),
    onClick: () => handleToggleRun(),
  });
  startBtnRef = startBtn;

  const footerActions = E(
    'div',
    {
      style:
        'display: flex; justify-content: space-between; align-items: center; padding-top: 6px;',
    },
    [
      startBtn,
      renderButton({
        text: _('Close'),
        classNames: ['cbi-button-neutral'],
        onClick: () => closeModal(),
      }),
    ],
  );

  tabContentBenchmark.append(
    controlsGrid,
    dpiDetectionBanner,
    progressContainer,
    filterToolbar,
    resultsContainer,
    footerActions,
  );

  // ═════════════════════════════════════════════════════════════════════════════
  // TAB 2: PATTERN BUILDER & MATRIX CONFIG
  // ═════════════════════════════════════════════════════════════════════════════

  const renderChipGroup = (
    title: string,
    items: (string | number)[],
    onAdd: (val: string) => void,
    onRemove: (idx: number) => void,
  ) => {
    const input = E('input', {
      type: 'text',
      class: 'cbi-input-text',
      placeholder: _('+ add'),
      style: 'width: 80px; padding: 2px 6px; font-size: 11px;',
    });

    input.addEventListener('keydown', (e: KeyboardEvent) => {
      if (e.key === 'Enter') {
        const v = (input as HTMLInputElement).value.trim();
        if (v) {
          onAdd(v);
          (input as HTMLInputElement).value = '';
          renderPatternsTab();
        }
      }
    });

    const chips = items.map((item, idx) => {
      const chip = E(
        'span',
        {
          style:
            'display: inline-flex; align-items: center; gap: 4px; padding: 2px 8px; background: var(--tachyon-bg-card-elevated, var(--background-color-low, rgba(128,128,128,0.1))); border: 1px solid var(--tachyon-border-subtle, var(--border-color-medium, rgba(128,128,128,0.2))); border-radius: 4px; font-size: 11px; font-family: monospace;',
        },
        [
          E('span', {}, String(item)),
          (() => {
            const del = E(
              'span',
              {
                style:
                  'cursor: pointer; opacity: 0.6; font-size: 12px; margin-left: 2px;',
              },
              '×',
            );
            del.addEventListener('click', () => {
              onRemove(idx);
              renderPatternsTab();
            });
            return del;
          })(),
        ],
      );
      return chip;
    });

    return E(
      'div',
      { style: 'display: flex; flex-direction: column; gap: 4px;' },
      [
        E(
          'span',
          { style: 'font-size: 11px; font-weight: 600; opacity: 0.8;' },
          title,
        ),
        E(
          'div',
          {
            style:
              'display: flex; flex-wrap: wrap; gap: 6px; align-items: center;',
          },
          [...chips, input],
        ),
      ],
    );
  };

  const renderPatternsTab = () => {
    tabContentPatterns.replaceChildren();

    const cardsToShow: HTMLElement[] = [];
    const patternCardStyle =
      'padding: 12px; background: #121215; border-radius: 6px; border: 1px solid rgba(255, 255, 255, 0.08); display: flex; flex-direction: column; gap: 10px;';

    if (availableEngines.desync) {
      if (!patternsConfig.desync) {
        patternsConfig.desync = {
          modes: ['fake_split', 'tlsrec', 'disorder', 'split', 'fake', 'oob'],
          split_poses: ['midsld', 'sni', 1, 2],
          fake_ttls: [3, 4, 5, 6, 8],
          fake_snis: ['www.google.com', 'dl.google.com', 'ya.ru'],
          repeats: [1, 2, 3, 4],
          split_delays: [1, 2, 3],
          udp_fakes: [true, false],
        };
      }
      const ds = patternsConfig.desync;
      cardsToShow.push(
        E('div', { style: patternCardStyle }, [
          E(
            'div',
            {
              style:
                'font-size: 13px; font-weight: 600; display: flex; align-items: center; gap: 6px;',
            },
            [
              renderZapIcon(14),
              _('Native Desync (tachyon-core) Matrix Patterns'),
            ],
          ),
          renderChipGroup(
            _('Desync Modes (--mode)'),
            ds.modes,
            (v) => ds.modes.push(v),
            (i) => ds.modes.splice(i, 1),
          ),
          renderChipGroup(
            _('Split Positions (--split-pos)'),
            ds.split_poses,
            (v) =>
              ds.split_poses.push(
                v === 'midsld' || v === 'sni' ? v : Number(v) || 1,
              ),
            (i) => ds.split_poses.splice(i, 1),
          ),
          renderChipGroup(
            _('Fake TTLs (--fake-ttl)'),
            ds.fake_ttls,
            (v) => ds.fake_ttls.push(Number(v) || 3),
            (i) => ds.fake_ttls.splice(i, 1),
          ),
          renderChipGroup(
            _('Fake SNI Hosts (--fake-sni)'),
            ds.fake_snis,
            (v) => ds.fake_snis.push(v),
            (i) => ds.fake_snis.splice(i, 1),
          ),
          renderChipGroup(
            _('Fake Repeats (--repeats)'),
            ds.repeats,
            (v) => ds.repeats.push(Number(v) || 2),
            (i) => ds.repeats.splice(i, 1),
          ),
          renderChipGroup(
            _('Split Delays ms (--split-delay)'),
            ds.split_delays,
            (v) => ds.split_delays.push(Number(v) || 1),
            (i) => ds.split_delays.splice(i, 1),
          ),
        ]),
      );
    }

    const patternsFooter = E(
      'div',
      {
        style:
          'display: flex; justify-content: space-between; align-items: center; padding-top: 6px;',
      },
      [
        renderButton({
          text: _('Save Custom Patterns'),
          classNames: ['cbi-button-save'],
          onClick: async () => {
            const res =
              await TachyonShellMethods.saveFuzzerPatterns(patternsConfig);
            if (res.success) {
              showToast(_('Patterns saved successfully!'), 'success');
            } else {
              showToast(_('Failed to save patterns'), 'error');
            }
          },
        }),
        renderButton({
          text: _('Reset to Factory Defaults'),
          classNames: ['cbi-button-neutral'],
          onClick: async () => {
            const res = await TachyonShellMethods.resetFuzzerPatterns();
            if (res.success && res.data?.patterns) {
              patternsConfig = {
                ...patternsConfig,
                ...res.data.patterns,
              };
              renderPatternsTab();
              showToast(_('Patterns reset to defaults!'), 'success');
            }
          },
        }),
      ],
    );

    if (cardsToShow.length === 0) {
      tabContentPatterns.append(
        E(
          'div',
          {
            style:
              'padding: 20px; text-align: center; opacity: 0.7; font-size: 12px;',
          },
          _('tachyon-core binary is not installed on the router'),
        ),
      );
      return;
    }

    tabContentPatterns.append(...cardsToShow, patternsFooter);
  };

  // ═════════════════════════════════════════════════════════════════════════════
  // TAB 3: CUSTOM STRATEGIES
  // ═════════════════════════════════════════════════════════════════════════════

  const renderCustomTab = () => {
    tabContentCustom.replaceChildren();

    const coreInstalled = isEngineAvailable();

    const nameInput = E('input', {
      type: 'text',
      class: 'cbi-input-text',
      placeholder: _('Strategy Name'),
      style: 'flex: 1 1 180px; min-width: 140px;',
    });
    const argsInput = E('input', {
      type: 'text',
      class: 'cbi-input-text',
      placeholder: '--mode=fake_split --split-pos=midsld --fake-ttl=4',
      style: 'flex: 2 1 240px; min-width: 180px; font-family: monospace;',
    });

    const addBtn = renderButton({
      text: _('+ Add Strategy'),
      classNames: ['cbi-button-action'],
      disabled: !coreInstalled,
      onClick: async () => {
        const name = (nameInput as HTMLInputElement).value.trim();
        const args = (argsInput as HTMLInputElement).value.trim();
        if (!coreInstalled) {
          showToast(
            _('tachyon-core binary is not installed on the router'),
            'error',
          );
          return;
        }
        if (!name || !args) {
          showToast(_('Please specify strategy name and arguments'), 'error');
          return;
        }

        patternsConfig.custom_strategies =
          patternsConfig.custom_strategies || [];
        patternsConfig.custom_strategies.push({
          id: `custom_${Date.now()}`,
          name,
          engine: selectedEngine,
          args,
          description: _('User custom strategy'),
        });

        await TachyonShellMethods.saveFuzzerPatterns(patternsConfig);
        showToast(_('Custom strategy added!'), 'success');
        (nameInput as HTMLInputElement).value = '';
        (argsInput as HTMLInputElement).value = '';
        renderCustomTab();
      },
    });

    const addCard = E(
      'div',
      {
        style:
          'padding: 12px; background: var(--tachyon-bg-card-elevated, var(--background-color-low, rgba(128,128,128,0.06))); border-radius: 6px; border: 1px solid var(--tachyon-border-subtle, var(--border-color-medium, rgba(128,128,128,0.18))); display: flex; flex-direction: column; gap: 8px;',
      },
      [
        E(
          'div',
          { style: 'font-size: 12px; font-weight: 600;' },
          _('Add Custom Strategy'),
        ),
        E(
          'div',
          {
            style:
              'display: flex; gap: 8px; flex-wrap: wrap; align-items: center;',
          },
          [nameInput, argsInput, addBtn],
        ),
      ],
    );

    const customList = patternsConfig.custom_strategies || [];
    const listCard = E(
      'div',
      {
        style:
          'border: 1px solid rgba(255, 255, 255, 0.08); border-radius: 6px; overflow: hidden; background: #121215;',
      },
      [
        E(
          'table',
          {
            class: 'table',
            style:
              'width: 100%; margin: 0; font-size: 12px; table-layout: fixed; word-break: break-word;',
          },
          [
            E('thead', {}, [
              E('tr', {}, [
                E('th', { style: 'padding: 8px;' }, _('Name')),
                E('th', { style: 'padding: 8px;' }, _('Arguments')),
                E(
                  'th',
                  {
                    style: 'padding: 8px; width: 80px; text-align: center;',
                  },
                  _('Actions'),
                ),
              ]),
            ]),
            E(
              'tbody',
              {},
              customList.length === 0
                ? [
                    E(
                      'tr',
                      {},
                      E(
                        'td',
                        {
                          colSpan: 3,
                          style:
                            'padding: 20px; text-align: center; opacity: 0.6;',
                        },
                        _('No custom strategies added yet.'),
                      ),
                    ),
                  ]
                : customList.map((cs, idx) => {
                    return E('tr', {}, [
                      E(
                        'td',
                        { style: 'padding: 8px; font-weight: 600;' },
                        cs.name,
                      ),
                      E(
                        'td',
                        {
                          style:
                            'padding: 8px; font-family: monospace; font-size: 11px; word-break: break-all;',
                        },
                        cs.args,
                      ),
                      E(
                        'td',
                        {
                          style: 'padding: 8px; text-align: center;',
                        },
                        [
                          (() => {
                            const delBtn = E(
                              'button',
                              {
                                type: 'button',
                                class: 'cbi-button cbi-button-reset',
                                style: 'padding: 2px 8px; font-size: 11px;',
                              },
                              _('Delete'),
                            );
                            delBtn.addEventListener('click', async () => {
                              patternsConfig.custom_strategies.splice(idx, 1);
                              await TachyonShellMethods.saveFuzzerPatterns(
                                patternsConfig,
                              );
                              showToast(_('Strategy deleted'), 'success');
                              renderCustomTab();
                            });
                            return delBtn;
                          })(),
                        ],
                      ),
                    ]);
                  }),
            ),
          ],
        ),
      ],
    );

    tabContentCustom.append(addCard, listCard);
  };

  // ═════════════════════════════════════════════════════════════════════════════
  // TAB 4: AI DOCTOR RAG
  // ═════════════════════════════════════════════════════════════════════════════

  const aiPromptInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    placeholder: _(
      'Optional context (e.g. "Rostelecom, YouTube 4K buffering is slow")...',
    ),
    style: 'flex: 1 1 240px; min-width: 180px; font-size: 12px;',
  });

  const aiSynthesizeBtn = renderButton({
    icon: () => renderBrainIcon(14),
    text: _('Synthesize with AI'),
    classNames: ['cbi-button-action'],
    onClick: () => handleAiSynthesize(),
  });

  const aiAnalysisContainer = E(
    'div',
    {
      id: 'tachyon-fuzzer-ai-analysis',
      style:
        'display: none; padding: 12px; background: #141418; border: 1px solid rgba(59, 130, 246, 0.25); border-radius: 4px; font-size: 12px; line-height: 1.4;',
    },
    [
      E(
        'div',
        {
          style:
            'font-weight: 600; margin-bottom: 6px; display: flex; align-items: center; gap: 6px;',
        },
        [
          renderBrainIcon(16),
          E('span', {}, _('AI Diagnostics & Strategy Rationale')),
        ],
      ),
      E(
        'div',
        { id: 'tachyon-fuzzer-ai-analysis-text', style: 'opacity: 0.9;' },
        '',
      ),
    ],
  );

  const aiSynthesizerCard = E(
    'div',
    {
      style:
        'padding: 14px; background: #121215; border-radius: 6px; border: 1px solid rgba(255, 255, 255, 0.08); display: flex; flex-direction: column; gap: 12px;',
    },
    [
      E(
        'div',
        {
          style:
            'font-size: 13px; font-weight: 600; display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 6px;',
        },
        [
          E(
            'span',
            { style: 'display: inline-flex; align-items: center; gap: 6px;' },
            [renderBrainIcon(16), E('span', {}, _('AI Strategy Synthesizer'))],
          ),
          E(
            'span',
            { style: 'font-size: 11px; opacity: 0.6; font-weight: normal;' },
            _('RAG Knowledge Base + Live Route Probe Context'),
          ),
        ],
      ),
      E(
        'div',
        { style: 'font-size: 12px; opacity: 0.8;' },
        _(
          'Automatically runs a diagnostic probe against the target service, evaluates transit packet filtering behavior, and synthesizes 3-5 custom desync profiles.',
        ),
      ),
      E('div', { style: 'display: flex; gap: 8px; align-items: center;' }, [
        aiPromptInput,
        aiSynthesizeBtn,
      ]),
      aiAnalysisContainer,
    ],
  );

  tabContentAi.append(aiSynthesizerCard);

  // ═════════════════════════════════════════════════════════════════════════════
  // TAB 5: HISTORY
  // ═════════════════════════════════════════════════════════════════════════════

  const renderHistoryTab = async () => {
    tabContentHistory.replaceChildren();

    const historyHeader = E(
      'div',
      {
        style:
          'display: flex; justify-content: space-between; align-items: center;',
      },
      [
        E(
          'div',
          {
            style:
              'font-size: 13px; font-weight: 600; display: flex; align-items: center; gap: 6px;',
          },
          [renderFileTextIcon(14), _('Benchmark History')],
        ),
        E('div', { style: 'display: flex; gap: 8px;' }, [
          renderButton({
            text: _('Refresh'),
            classNames: ['cbi-button-neutral'],
            onClick: () => renderHistoryTab(),
          }),
          renderButton({
            text: _('Clear History'),
            classNames: ['cbi-button-reset'],
            onClick: async () => {
              await TachyonShellMethods.clearFuzzerHistory();
              showToast(_('History cleared'), 'success');
              renderHistoryTab();
            },
          }),
        ]),
      ],
    );

    const historyContainer = E('div', {
      style:
        'border: 1px solid rgba(255, 255, 255, 0.08); border-radius: 6px; overflow: hidden; background: #121215;',
    });

    try {
      const res = await TachyonShellMethods.getFuzzerHistory(20);
      const entries = res.data?.entries || [];

      if (entries.length === 0) {
        historyContainer.appendChild(
          E(
            'div',
            {
              style:
                'padding: 24px; text-align: center; opacity: 0.6; font-size: 12px;',
            },
            _('No benchmark history yet. Run a benchmark to see results here.'),
          ),
        );
      } else {
        const table = E(
          'table',
          {
            class: 'table cbi-section-table',
            style:
              'width: 100%; margin: 0; font-size: 12px; table-layout: fixed; word-break: break-word;',
          },
          [
            E('thead', { class: 'cbi-section-table-titles' }, [
              E('tr', { class: 'cbi-section-table-titles' }, [
                E(
                  'th',
                  { class: 'cbi-section-table-cell', style: 'padding: 8px;' },
                  _('Date'),
                ),
                E(
                  'th',
                  { class: 'cbi-section-table-cell', style: 'padding: 8px;' },
                  _('Target'),
                ),
                E(
                  'th',
                  { class: 'cbi-section-table-cell', style: 'padding: 8px;' },
                  _('DPI Type'),
                ),
                E(
                  'th',
                  { class: 'cbi-section-table-cell', style: 'padding: 8px;' },
                  _('Best Strategy'),
                ),
                E(
                  'th',
                  {
                    class: 'cbi-section-table-cell',
                    style: 'padding: 8px; width: 60px;',
                  },
                  _('Score'),
                ),
                E(
                  'th',
                  {
                    class: 'cbi-section-table-cell',
                    style: 'padding: 8px; width: 70px;',
                  },
                  _('Working'),
                ),
              ]),
            ]),
            E(
              'tbody',
              {},
              entries.reverse().map((entry) => {
                const date = new Date(entry.timestamp * 1000);
                const dateStr = `${date.toLocaleDateString()} ${date.toLocaleTimeString()}`;
                const dpiType = entry.dpi_detection
                  ? `${entry.dpi_detection.type} (${entry.dpi_detection.confidence}%)`
                  : '—';
                const bestName = entry.best_strategy
                  ? entry.best_strategy.name
                  : '—';
                const bestScore = entry.best_strategy
                  ? String(entry.best_strategy.score)
                  : '0';
                const working = `${entry.working_count}/${entry.total_tested}`;

                return E('tr', { class: 'cbi-section-table-row' }, [
                  E(
                    'td',
                    { class: 'cbi-section-table-cell', style: 'padding: 8px;' },
                    dateStr,
                  ),
                  E(
                    'td',
                    { class: 'cbi-section-table-cell', style: 'padding: 8px;' },
                    entry.target,
                  ),
                  E(
                    'td',
                    { class: 'cbi-section-table-cell', style: 'padding: 8px;' },
                    dpiType,
                  ),
                  E(
                    'td',
                    {
                      class: 'cbi-section-table-cell',
                      style:
                        'padding: 8px; font-size: 11px; max-width: 200px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;',
                    },
                    bestName,
                  ),
                  E(
                    'td',
                    {
                      class: 'cbi-section-table-cell',
                      style: 'padding: 8px; font-weight: 600;',
                    },
                    bestScore,
                  ),
                  E(
                    'td',
                    { class: 'cbi-section-table-cell', style: 'padding: 8px;' },
                    working,
                  ),
                ]);
              }),
            ),
          ],
        );
        historyContainer.appendChild(table);
      }
    } catch {
      historyContainer.appendChild(
        E(
          'div',
          {
            style:
              'padding: 24px; text-align: center; opacity: 0.6; font-size: 12px;',
          },
          _('Failed to load history'),
        ),
      );
    }

    tabContentHistory.append(historyHeader, historyContainer);
  };

  // ── L3 Scoreboard Tab ─────────────────────────────────────────────────────
  const renderScoreboardTab = async () => {
    tabContentScoreboard.replaceChildren(
      E(
        'div',
        { style: 'font-size: 12px; opacity: 0.7; padding: 12px 0;' },
        _('Loading L3 packet telemetry...'),
      ),
    );
    const res = await TachyonShellMethods.getDesyncScoreboard();
    tabContentScoreboard.replaceChildren();

    if (!res.success || !res.data) {
      tabContentScoreboard.append(
        E(
          'div',
          { class: 'alert-message warning', style: 'padding: 12px;' },
          res.error || _('Failed to load L3 scoreboard'),
        ),
      );
      return;
    }

    const headerRow = E(
      'div',
      {
        style:
          'display: flex; justify-content: space-between; align-items: center; gap: 8px;',
      },
      [
        E(
          'div',
          { style: 'font-size: 13px; font-weight: 600;' },
          _('Adaptive L3 Desync & Address Scoreboard'),
        ),
        renderButton({
          text: _('Refresh'),
          classNames: ['cbi-button-neutral'],
          onClick: () => void renderScoreboardTab(),
        }),
      ],
    );

    const bestSummary =
      (res.data.fuzzer_summary as Record<string, unknown>) || {};
    const bestStrat =
      (bestSummary.best_strategy as Record<string, unknown>) || null;
    const previewMode = String(bestStrat?.preset || 'fake_split');
    const previewSplit = String(bestStrat?.split_pos || 'midsld');
    const previewSeqovl = Number(bestStrat?.seqovl || 0);

    tabContentScoreboard.append(
      headerRow,
      renderClientHelloSliceVisualizer({
        mode: previewMode,
        splitPos: previewSplit,
        seqovl: previewSeqovl,
        tlsrecFirst: Boolean(bestStrat?.tlsrec),
      }),
    );

    const rows = Array.isArray(res.data.rows)
      ? (res.data.rows as Array<Record<string, unknown>>)
      : [];

    if (!rows.length) {
      tabContentScoreboard.append(
        E(
          'div',
          {
            style:
              'padding: 20px; text-align: center; opacity: 0.7; font-size: 12px;',
          },
          _('No active L3 domain/address observations yet.'),
        ),
      );
      return;
    }

    const table = E('table', { class: 'table cbi-section-table' }, [
      E('tr', { class: 'tr table-titles' }, [
        E('th', { class: 'th' }, _('Source')),
        E('th', { class: 'th' }, _('Target')),
        E('th', { class: 'th' }, _('Strategy / State')),
        E('th', { class: 'th' }, _('Wins / Fails')),
        E('th', { class: 'th' }, _('Latency')),
      ]),
      ...rows.slice(0, 60).map((r) => {
        const wins = Number(r.wins || 0);
        const fails = Number(r.fails || 0);
        const rtt = Number(r.latency_ms || 0);
        const healthy = Boolean(r.healthy);
        return E('tr', { class: 'tr' }, [
          E('td', { class: 'td' }, String(r.source || '')),
          E(
            'td',
            { class: 'td', style: 'font-family: monospace;' },
            String(r.target || ''),
          ),
          E('td', { class: 'td' }, String(r.recipe || '')),
          E(
            'td',
            {
              class: 'td',
              style: `font-variant-numeric: tabular-nums; color: ${healthy ? 'inherit' : 'var(--tachyon-danger, #c62828)'};`,
            },
            `${wins} / ${fails}`,
          ),
          E(
            'td',
            { class: 'td', style: 'font-variant-numeric: tabular-nums;' },
            rtt > 0 ? `${rtt} ms` : '-',
          ),
        ]);
      }),
    ]);
    tabContentScoreboard.append(table);
  };

  // ═════════════════════════════════════════════════════════════════════════════
  // TAB 7: PATH INSPECTOR (EMBEDDED `tachyon-core inspect`, MANUAL APPLY ONLY)
  // ═════════════════════════════════════════════════════════════════════════════

  const stopInspectPolling = () => {
    if (inspectPollingInterval) {
      clearInterval(inspectPollingInterval);
      inspectPollingInterval = null;
    }
  };

  const inspectResultBox = E('div', {
    class: 'tachyon-inspector-results',
    style:
      'display: flex; flex-direction: column; gap: 12px; min-width: 0; max-width: 100%; box-sizing: border-box;',
  });

  const localizeInspectBackend = (backend: string | undefined): string => {
    if (backend === 'standalone') return _('standalone');
    return _('built-in');
  };

  const localizeInspectVerdictSummary = (
    verdict: string,
    rawSummary: string | undefined,
  ): string => {
    const map: Record<string, string> = {
      not_needed: _(
        'All targets work cleanly over plain TCP without packet segmentation.',
      ),
      confirmed_100: _(
        'Packet segmentation confirmed across consecutive verification runs for all affected targets.',
      ),
      partial: _(
        'Packet segmentation resolves part of the targets; remaining targets require a tunnel protocol.',
      ),
      impossible_use_tunnel: _(
        'Packet segmentation could not restore traffic even with RAW sockets; use a recommended tunnel protocol.',
      ),
      unconfirmed_need_root: _(
        'Userspace packet segmentation failed and RAW sockets are unavailable; run with root privileges or use a tunnel protocol.',
      ),
    };
    return map[verdict] || rawSummary || '';
  };

  const localizeInspectQuicAction = (rawAction: string | undefined): string => {
    if (!rawAction) return '-';
    if (rawAction.startsWith('block_quic_udp_443')) {
      return _('Block QUIC UDP/443 (enforce TCP fallback)');
    }
    if (rawAction === 'keep_default') {
      return _('Keep QUIC enabled');
    }
    return rawAction;
  };

  const localizeInspectStatus = (status: string): string => {
    const map: Record<string, string> = {
      ok_plain: _('OK (direct)'),
      solved_by_desync: _('Solved (desync)'),
      needs_tunnel: _('Needs tunnel'),
      skipped_dns: _('DNS skip'),
    };
    return map[status] || status;
  };

  const localizeInspectCause = (cause: string | undefined): string => {
    if (!cause) return '-';
    if (cause.startsWith('dns_answer_mismatch')) {
      return _('DNS answer mismatch (use DoH/DoT or clean resolver)');
    }
    const map: Record<string, string> = {
      none: _('No restrictions'),
      silent_drop_or_timeout_sni_specific: _('SNI silent drop / timeout'),
      silent_drop_or_timeout_ip_or_path: _('IP/path silent drop / timeout'),
      silent_drop_or_timeout: _('Silent drop / timeout'),
      tcp_rst_or_eof_sni_specific: _('SNI TCP RST / close'),
      tcp_rst_or_eof_ip_or_path: _('IP/path TCP RST / close'),
      tcp_rst_or_eof: _('TCP RST / close'),
      tls_alert_sni_specific: _('SNI TLS alert'),
      tls_alert_ip_or_path: _('IP/path TLS alert'),
      tls_alert: _('TLS alert'),
      '16kb_window_limit': _('16 KiB flow limit'),
      bandwidth_shaper: _('Bandwidth throttling'),
      early_close: _('Early connection close'),
      tls_cert_or_sni_mismatch: _('TLS certificate / SNI mismatch'),
      tls_1_2_only_or_unsupported: _('TLS 1.3 unsupported'),
      desync_unstable: _('Segmentation unstable (failed confirmation)'),
      dns_no_records_apex: _('No A/AAAA DNS records for apex'),
      dns_parked_loopback: _('Parked domain (loopback DNS)'),
      dns_synthetic_or_hijacked: _('DNS returned FakeIP or local address'),
      dns_unresolved: _('DNS resolution failed'),
      system_dns_failed: _('System DNS failed'),
      control_dns_failed: _('Direct DNS failed'),
      no_reachable_ip: _('No reachable IP'),
    };
    return map[cause] || cause;
  };

  const localizeInspectStage = (stage: string | undefined): string => {
    if (!stage) return '';
    const map: Record<string, string> = {
      stage0_dns: _('Stage 0: DNS'),
      stage1_tcp_syn: _('Stage 1: TCP connect'),
      stage2_client_hello: _('Stage 2: ClientHello'),
      stage2_server_hello: _('Stage 2: TLS ServerHello'),
      stage3_cert_hs: _('Stage 3: TLS handshake'),
      stage3_finished: _('Stage 3: TLS Finished'),
      stage4_app_req: _('Stage 4: HTTP request'),
      stage4_app_wait: _('Stage 4: HTTP response'),
      stage4_app_closed: _('Stage 4: Early close'),
      stage4_mid_stall: _('Stage 4: Mid-stream stall'),
      stage4_cap_16k: _('Stage 4: 16 KiB limit'),
      stage4_http_closed_ok: _(
        'Stage 4: Short HTTP response (closed by server)',
      ),
      stage4_http_idle_ok: _('Stage 4: Short HTTP response'),
      stage4_http_tiny_ok: _('Stage 4: Short HTTP stream OK'),
      stage4_close_notify: _('Stage 4: TLS close_notify'),
      stage5_shaper: _('Stage 5: Bandwidth throttling'),
      stage5_deadline: _('Stage 5: Stream timeout'),
      stage5_verified: _('Stage 5: Payload verified'),
    };
    return map[stage] || stage;
  };

  const localizeInspectProtoText = (raw: string | undefined): string => {
    if (!raw) return '';
    const map: Record<string, string> = {
      'TCP/443 unreachable in direct probe; requires alternative entry or CDN':
        _(
          'TCP/443 unreachable in direct probe; requires alternative entry or CDN',
        ),
      'TCP/443 passes TLS 1.3 handshake, but global 16 KiB flow limit reduces long-stream stability':
        _(
          'TCP/443 passes TLS 1.3 handshake, but global 16 KiB flow limit reduces long-stream stability',
        ),
      'TCP/443 clean on neutral hosts; keep Vision + clean ASN/SNI mask': _(
        'TCP/443 clean on neutral hosts; keep Vision + clean ASN/SNI mask',
      ),
      'TCP/443 TLS 1.3 passes without truncation on independent hosts': _(
        'TCP/443 TLS 1.3 passes without truncation on independent hosts',
      ),
      'TCP/443 blocked in active probe': _('TCP/443 blocked in active probe'),
      'Short HTTP request/response bursts via CDN/XHTTP resist 16 KiB per-flow limits':
        _(
          'Short HTTP request/response bursts via CDN/XHTTP resist 16 KiB per-flow limits',
        ),
      'TCP/443 open; XHTTP works cleanly both direct and behind CDN/XMUX': _(
        'TCP/443 open; XHTTP works cleanly both direct and behind CDN/XMUX',
      ),
      'Adaptive TLS padding mitigates length-based traffic fingerprints on TCP/443':
        _(
          'Adaptive TLS padding mitigates length-based traffic fingerprints on TCP/443',
        ),
      'TCP/443 path failed in neutral probe': _(
        'TCP/443 path failed in neutral probe',
      ),
      'Uses genuine TLS 1.3 handshake to an unblocked domain before switching to tunnel':
        _(
          'Uses genuine TLS 1.3 handshake to an unblocked domain before switching to tunnel',
        ),
      'TCP/443 handshake did not complete cleanly': _(
        'TCP/443 handshake did not complete cleanly',
      ),
      'Both UDP/443 and non-443 UDP (STUN/DNS) timed out; network likely drops UDP':
        _(
          'Both UDP/443 and non-443 UDP (STUN/DNS) timed out; network likely drops UDP',
        ),
      'UDP/443 QUIC is filtered, but general UDP passes; Salamander + hopping avoids port 443':
        _(
          'UDP/443 QUIC is filtered, but general UDP passes; Salamander + hopping avoids port 443',
        ),
      'Both QUIC/443 and general UDP pass cleanly with full obfuscation support':
        _(
          'Both QUIC/443 and general UDP pass cleanly with full obfuscation support',
        ),
      'General UDP (STUN/DNS) failed; UDP-only WireGuard extensions cannot pass':
        _(
          'General UDP (STUN/DNS) failed; UDP-only WireGuard extensions cannot pass',
        ),
      'Custom magic headers, junk packets and S1..S4 sizes hide protocol signature over UDP':
        _(
          'Custom magic headers, junk packets and S1..S4 sizes hide protocol signature over UDP',
        ),
      'UDP traffic blocked in active probe': _(
        'UDP traffic blocked in active probe',
      ),
      'Standard QUIC Initial on UDP/443 timed out; unobfuscated QUIC faces high drop risk':
        _(
          'Standard QUIC Initial on UDP/443 timed out; unobfuscated QUIC faces high drop risk',
        ),
      'QUIC/443 and general UDP both open with zero-RTT BBR support': _(
        'QUIC/443 and general UDP both open with zero-RTT BBR support',
      ),
      'Non-443 TCP port reachable; encrypted multi-port multiplexing works cleanly':
        _(
          'Non-443 TCP port reachable; encrypted multi-port multiplexing works cleanly',
        ),
      'Alternative TCP port timed out; restrict Mieru to working transport only':
        _(
          'Alternative TCP port timed out; restrict Mieru to working transport only',
        ),
      'UDP transport blocked on this network': _(
        'UDP transport blocked on this network',
      ),
      'Active L7 protocol filtering detected; unmasked WireGuard handshake is often dropped':
        _(
          'Active L7 protocol filtering detected; unmasked WireGuard handshake is often dropped',
        ),
      'No active L7 UDP filtering observed in neutral probe': _(
        'No active L7 UDP filtering observed in neutral probe',
      ),
      'port 443 + flow xtls-rprx-vision + uTLS chrome + nearby SNI mask': _(
        'port 443 + flow xtls-rprx-vision + uTLS chrome + nearby SNI mask',
      ),
      'mode packet-up or stream-one behind CDN if 16 KiB flow cap occurs': _(
        'mode packet-up or stream-one behind CDN if 16 KiB flow cap occurs',
      ),
      'TCP/443 with custom TLS certificate and idle session pooling': _(
        'TCP/443 with custom TLS certificate and idle session pooling',
      ),
      'pair with a clean TLS 1.3 handshake server and strict v3': _(
        'pair with a clean TLS 1.3 handshake server and strict v3',
      ),
      'enable obfuscation: salamander and port hopping (e.g. 20000-50000), avoid bare 443':
        _(
          'enable obfuscation: salamander and port hopping (e.g. 20000-50000), avoid bare 443',
        ),
      'use random non-51820 port with nonzero Jc/Jmin/Jmax and S1-S4/H1-H4': _(
        'use random non-51820 port with nonzero Jc/Jmin/Jmax and S1-S4/H1-H4',
      ),
      'move away from UDP/443 onto high UDP port if QUIC/443 is throttled': _(
        'move away from UDP/443 onto high UDP port if QUIC/443 is throttled',
      ),
      'use TCP multi-port mode if UDP is unstable or blocked': _(
        'use TCP multi-port mode if UDP is unstable or blocked',
      ),
      'prefer AmneziaWG 2.0 or wrap WireGuard inside TCP/443 tunnel on filtered ISPs':
        _(
          'prefer AmneziaWG 2.0 or wrap WireGuard inside TCP/443 tunnel on filtered ISPs',
        ),
    };
    return map[raw] || raw;
  };

  const formatInspectDesyncSummary = (
    p: Tachyon.FuzzerInspectDesyncProfile | null | undefined,
  ): string => {
    if (!p) return '';
    const bits: string[] = [`mode=${p.desync_mode}`];
    if (p.desync_fooling) bits.push(`fooling=${p.desync_fooling}`);
    if (p.desync_split_pos) bits.push(`split_pos=${p.desync_split_pos}`);
    if (p.desync_tlsrec_first) bits.push('tlsrec_first=1');
    if (p.desync_host_fake) bits.push('host_fake=1');
    if (p.desync_wsize > 0) bits.push(`wsize=${p.desync_wsize}`);
    if (p.desync_wscale !== null && p.desync_wscale !== undefined) {
      bits.push(`wscale=${p.desync_wscale}`);
    }
    if (p.desync_fake_sni) bits.push(`fake_sni=${p.desync_fake_sni}`);
    if (p.desync_repeats > 0) bits.push(`repeats=${p.desync_repeats}`);
    return bits.join(' · ');
  };

  const renderInspectOutput = (
    st: Tachyon.FuzzerInspectStatusResponse | null,
  ) => {
    inspectResultBox.replaceChildren();
    if (!st || (st.phase === 'idle' && !st.report && !st.error)) {
      inspectResultBox.append(
        E(
          'div',
          {
            style:
              'padding: 16px; border-radius: 8px; border: 1px dashed var(--tachyon-border-subtle, rgba(128,128,128,0.28)); font-size: 12px; color: var(--tachyon-text-muted, #888);',
          },
          _(
            'Run Path Inspector to diagnose exact stage/hop restrictions, verify working packet segmentation (2/2 consecutive runs), and rank tunnel protocols. Strategies are never applied automatically. Review the report and click Apply only if you want to save them.',
          ),
        ),
      );
      return;
    }

    if (st.running) {
      const done = Number(st.completed || 0);
      const total = Number(st.total || 0);
      const pct =
        total > 0 ? Math.min(100, Math.round((done * 100) / total)) : 8;
      const lines = st.progress_lines || [];
      inspectResultBox.append(
        E(
          'div',
          {
            style:
              'padding: 12px 14px; border-radius: 8px; border: 1px solid var(--tachyon-border-subtle, rgba(128,128,128,0.25)); display: flex; flex-direction: column; gap: 8px;',
          },
          [
            E(
              'div',
              {
                style:
                  'display: flex; justify-content: space-between; align-items: center; font-size: 12px; font-weight: 600;',
              },
              [
                E(
                  'span',
                  {},
                  `${_('Path Inspector running')} (${localizeInspectBackend(st.backend)})...`,
                ),
                E(
                  'span',
                  { style: 'font-variant-numeric: tabular-nums;' },
                  total > 0 ? `${done} / ${total} (${pct}%)` : _('Probing...'),
                ),
              ],
            ),
            E(
              'div',
              {
                style:
                  'height: 7px; border-radius: 4px; overflow: hidden; background: rgba(128,128,128,0.2);',
              },
              [
                E('div', {
                  style: `height: 100%; width: ${pct}%; background: var(--tachyon-accent, #2563eb); transition: width 0.25s ease;`,
                }),
              ],
            ),
            E(
              'div',
              {
                style:
                  'font-family: monospace; font-size: 11px; color: var(--tachyon-text-muted, #888);',
              },
              st.current_line || _('Starting probe...'),
            ),
            ...(lines.length > 0
              ? [
                  E(
                    'pre',
                    {
                      style:
                        'margin: 0; max-height: 150px; overflow-y: auto; padding: 8px; border-radius: 6px; background: rgba(0,0,0,0.22); font-size: 11px; line-height: 1.45; white-space: pre-wrap;',
                    },
                    lines.slice(-14).join('\n'),
                  ),
                ]
              : []),
          ],
        ),
      );
      return;
    }

    if (st.error) {
      inspectResultBox.append(
        E(
          'div',
          {
            style:
              'padding: 12px 14px; border-radius: 8px; border: 1px solid rgba(220,38,38,0.4); background: rgba(220,38,38,0.08); color: var(--tachyon-danger, #dc2626); font-size: 12px;',
          },
          st.error,
        ),
      );
    }

    const rep = st.report;
    if (!rep) {
      if (st.aborted) {
        inspectResultBox.append(
          E(
            'div',
            {
              style: 'font-size: 12px; color: var(--tachyon-text-muted, #888);',
            },
            _('Path Inspector run was stopped.'),
          ),
        );
      }
      return;
    }

    const sum = rep.summary;
    const rec = rep.recommendation;
    const verdictMeta: Record<string, { label: string; color: string }> = {
      confirmed_100: {
        label: _('Confirmed 100% (2/2 consecutive runs)'),
        color: '#16a34a',
      },
      partial: {
        label: _('Partial (some targets require tunnel)'),
        color: '#d97706',
      },
      not_needed: {
        label: _('No restrictions detected on plain TCP'),
        color: '#2563eb',
      },
      impossible_use_tunnel: {
        label: _('Desync ineffective: tunnel recommended'),
        color: '#dc2626',
      },
      unconfirmed_need_root: {
        label: _('Unconfirmed (RAW sockets unavailable)'),
        color: '#6b7280',
      },
    };
    const vm = verdictMeta[sum.desync_verdict] || {
      label: sum.desync_verdict,
      color: '#6b7280',
    };

    // Verdict Summary Card
    const routeLineEl = sum.routing_mark
      ? sum.direct_mark_ok === false
        ? E(
            'div',
            {
              style:
                'font-size: 11px; color: var(--tachyon-danger, #dc2626); font-weight: 500;',
            },
            `${_('Direct route warning: failed to apply routing mark')} (${sum.routing_mark})`,
          )
        : E(
            'div',
            {
              style:
                'font-size: 11px; color: var(--tachyon-text-muted, #888); overflow-wrap: anywhere;',
            },
            `${_('Direct WAN path')}: ${sum.egress_src_ip ? `${sum.egress_src_ip} · ` : ''}SO_MARK ${sum.routing_mark} (${_('bypassing proxy and FakeIP')})`,
          )
      : null;

    inspectResultBox.append(
      E(
        'div',
        {
          style: `padding: 12px 14px; border-radius: 8px; border: 1px solid ${vm.color}55; background: ${vm.color}12; display: flex; flex-direction: column; gap: 6px; min-width: 0; max-width: 100%; box-sizing: border-box;`,
        },
        [
          E(
            'div',
            {
              style:
                'display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap;',
            },
            [
              E(
                'strong',
                { style: `color: ${vm.color}; font-size: 13px;` },
                vm.label,
              ),
              E(
                'span',
                {
                  style:
                    'font-size: 11px; color: var(--tachyon-text-muted, #888); font-variant-numeric: tabular-nums;',
                },
                `${_('Total')}: ${sum.total_targets} · ${_('OK')}: ${sum.ok_plain} · ${_('Desync')}: ${sum.solved_by_desync} · ${_('Tunnel')}: ${sum.needs_tunnel} · ${_('DNS skip')}: ${sum.skipped_dns}`,
              ),
            ],
          ),
          E(
            'div',
            { style: 'font-size: 12px; overflow-wrap: break-word;' },
            localizeInspectVerdictSummary(
              sum.desync_verdict,
              sum.verdict_summary,
            ),
          ),
          E(
            'div',
            {
              style:
                'font-size: 11px; color: var(--tachyon-text-muted, #888); overflow-wrap: break-word;',
            },
            `QUIC: ${localizeInspectQuicAction(rec.quic_action)} · ${sum.raw_sockets ? _('RAW sockets: available') : _('RAW sockets: unavailable')}${sum.mem_available_mb ? ` · ${_('Free RAM')}: ${sum.mem_available_mb} ${_('MiB')}` : ''}`,
          ),
          ...(routeLineEl ? [routeLineEl] : []),
        ],
      ),
    );

    // Recommended Strategy Card (Manual Apply ONLY)
    if (rec.primary_strategy && rec.primary_apply_args) {
      const makeManualApplyBtn = (
        label: string,
        stratName: string,
        applyArgs: string,
        primaryStyle: boolean,
      ) =>
        renderButton({
          classNames: [
            'cbi-button',
            primaryStyle ? 'cbi-button-apply' : 'cbi-button-action',
          ],
          text: label,
          icon: () => renderCheckIcon(13),
          onClick: () => {
            const syntheticItem: Tachyon.FuzzerStrategyResult = {
              id: `inspect:${stratName}`,
              name: `Inspector: ${stratName}`,
              engine: 'desync',
              args: applyArgs,
              description: formatInspectDesyncSummary(rec.tachyon_desync),
              success: true,
              handshake_ms: 0,
              ttfb_ms: 0,
              speed_kbps: 0,
              http_code: 200,
              score: 100,
            };
            void handleApplySingle(syntheticItem);
          },
        });

      const actionButtons: HTMLElement[] = [
        makeManualApplyBtn(
          _('Apply Primary Strategy'),
          rec.primary_strategy,
          rec.primary_apply_args,
          true,
        ),
      ];
      if (rec.secondary_strategy && rec.secondary_apply_args) {
        actionButtons.push(
          makeManualApplyBtn(
            _('Apply Fallback Strategy'),
            rec.secondary_strategy,
            rec.secondary_apply_args,
            false,
          ),
        );
      }

      inspectResultBox.append(
        E(
          'div',
          {
            style:
              'padding: 12px 14px; border-radius: 8px; border: 1px solid var(--tachyon-border-subtle, rgba(128,128,128,0.28)); display: flex; flex-direction: column; gap: 8px; min-width: 0; max-width: 100%; box-sizing: border-box;',
          },
          [
            E(
              'div',
              {
                style:
                  'display: flex; justify-content: space-between; align-items: center; gap: 10px; flex-wrap: wrap; min-width: 0;',
              },
              [
                E(
                  'div',
                  {
                    style:
                      'display: flex; flex-direction: column; gap: 3px; min-width: 0; flex: 1 1 260px;',
                  },
                  [
                    E(
                      'div',
                      {
                        style:
                          'font-size: 12px; font-weight: 600; overflow-wrap: anywhere;',
                      },
                      `${_('Recommended strategy')}: ${rec.primary_strategy}`,
                    ),
                    E(
                      'div',
                      {
                        style:
                          'font-family: monospace; font-size: 11px; color: var(--tachyon-text-muted, #888); overflow-wrap: anywhere; word-break: break-word;',
                      },
                      formatInspectDesyncSummary(rec.tachyon_desync) ||
                        rec.primary_apply_args,
                    ),
                  ],
                ),
                E(
                  'div',
                  {
                    style:
                      'display: flex; gap: 8px; flex-wrap: wrap; flex-shrink: 0;',
                  },
                  actionButtons,
                ),
              ],
            ),
            E(
              'div',
              {
                style:
                  'font-size: 11px; color: var(--tachyon-text-muted, #888);',
              },
              _(
                'Manual apply only: nothing is modified until you click Apply. Target rule section is selected above.',
              ),
            ),
          ],
        ),
      );
    }

    // Per-Target Results Table
    const rows = rep.failures || [];
    if (rows.length > 0) {
      const compactThStyle =
        'padding: 8px 6px; font-size: 11px; white-space: normal; line-height: 1.25; box-sizing: border-box;';
      const compactTdStyle =
        'padding: 7px 6px; vertical-align: middle; box-sizing: border-box;';
      const targetTable = E(
        'table',
        {
          class: 'table cbi-section-table',
          style:
            'width: 100%; table-layout: fixed; word-break: break-word; border-collapse: collapse; font-size: 12px; text-align: left; margin: 0;',
        },
        [
          E('colgroup', {}, [
            E('col', { style: 'width: 20%;' }),
            E('col', { style: 'width: 14%;' }),
            E('col', { style: 'width: 20%;' }),
            E('col', { style: 'width: 6%;' }),
            E('col', { style: 'width: 10%;' }),
            E('col', { style: 'width: 17%;' }),
            E('col', { style: 'width: 13%;' }),
          ]),
          E(
            'thead',
            {
              class: 'cbi-section-table-titles',
              style:
                'background: var(--surface, #16161a); color: var(--text2, #a1a1aa); border-bottom: 1px solid var(--border, rgba(128, 128, 128, 0.18));',
            },
            [
              E('tr', { class: 'tr table-titles' }, [
                E(
                  'th',
                  { class: 'th', style: `${compactThStyle} width: 20%;` },
                  _('Target'),
                ),
                E(
                  'th',
                  { class: 'th', style: `${compactThStyle} width: 14%;` },
                  _('Status'),
                ),
                E(
                  'th',
                  { class: 'th', style: `${compactThStyle} width: 20%;` },
                  _('Stage / Cause'),
                ),
                E(
                  'th',
                  {
                    class: 'th',
                    style: `${compactThStyle} width: 6%; text-align: center;`,
                  },
                  _('Hop'),
                ),
                E(
                  'th',
                  { class: 'th', style: `${compactThStyle} width: 10%;` },
                  _('Speed'),
                ),
                E(
                  'th',
                  { class: 'th', style: `${compactThStyle} width: 17%;` },
                  _('Strategy'),
                ),
                E(
                  'th',
                  {
                    class: 'th',
                    style: `${compactThStyle} width: 13%; text-align: right;`,
                  },
                  _('Action'),
                ),
              ]),
            ],
          ),
          E(
            'tbody',
            {},
            rows.map((item) => {
              const kbps =
                item.solved_kbps > 0 ? item.solved_kbps : item.baseline_kbps;
              const statusColor =
                item.status === 'ok_plain' || item.status === 'solved_by_desync'
                  ? '#16a34a'
                  : item.status === 'needs_tunnel'
                    ? '#dc2626'
                    : 'var(--tachyon-text-muted, #888)';
              const rowAction =
                item.solved_by && item.apply_args
                  ? renderButton({
                      classNames: ['cbi-button', 'cbi-button-action'],
                      text: _('Apply'),
                      onClick: () => {
                        const syntheticItem: Tachyon.FuzzerStrategyResult = {
                          id: `inspect:${item.host}:${item.solved_by}`,
                          name: `Inspector (${item.host}): ${item.solved_by}`,
                          engine: 'desync',
                          args: item.apply_args || '',
                          description: formatInspectDesyncSummary(
                            item.tachyon_desync,
                          ),
                          success: true,
                          handshake_ms: 0,
                          ttfb_ms: 0,
                          speed_kbps: kbps,
                          http_code: 200,
                          score: 100,
                        };
                        void handleApplySingle(syntheticItem);
                      },
                    })
                  : E(
                      'span',
                      { style: 'color: var(--tachyon-text-muted, #888);' },
                      '-',
                    );

              return E('tr', { class: 'tr' }, [
                E(
                  'td',
                  {
                    class: 'td',
                    style: `${compactTdStyle} font-family: monospace; font-size: 11px; overflow-wrap: anywhere; word-break: break-word;`,
                  },
                  [
                    E('div', {}, item.host),
                    ...(item.ip
                      ? [
                          E(
                            'div',
                            {
                              style:
                                'font-size: 10px; color: var(--tachyon-text-muted, #888);',
                            },
                            item.ip,
                          ),
                        ]
                      : []),
                  ],
                ),
                E(
                  'td',
                  {
                    class: 'td',
                    title: item.status,
                    style: `${compactTdStyle} font-weight: 600; font-size: 11px; color: ${statusColor}; overflow-wrap: break-word;`,
                  },
                  localizeInspectStatus(item.status),
                ),
                E(
                  'td',
                  {
                    class: 'td',
                    title: [item.cause, item.stage].filter(Boolean).join(' / '),
                    style: `${compactTdStyle} font-size: 11px; overflow-wrap: anywhere; word-break: break-word;`,
                  },
                  [
                    E('div', {}, localizeInspectCause(item.cause)),
                    E(
                      'div',
                      {
                        style:
                          'font-size: 10px; color: var(--tachyon-text-muted, #888);',
                      },
                      localizeInspectStage(item.stage),
                    ),
                  ],
                ),
                E(
                  'td',
                  {
                    class: 'td',
                    style: `${compactTdStyle} font-variant-numeric: tabular-nums; text-align: center; white-space: nowrap;`,
                  },
                  item.filter_hop ? String(item.filter_hop) : '-',
                ),
                E(
                  'td',
                  {
                    class: 'td',
                    style: `${compactTdStyle} font-variant-numeric: tabular-nums; font-size: 11px; overflow-wrap: break-word;`,
                  },
                  kbps > 0 ? `${kbps} ${_('kbps')}` : '-',
                ),
                E(
                  'td',
                  {
                    class: 'td',
                    title: item.solved_by || '',
                    style: `${compactTdStyle} font-family: monospace; font-size: 11px; overflow-wrap: anywhere; word-break: break-word;`,
                  },
                  item.solved_by || '-',
                ),
                E(
                  'td',
                  {
                    class: 'td',
                    style: `${compactTdStyle} text-align: right;`,
                  },
                  [rowAction],
                ),
              ]);
            }),
          ),
        ],
      );
      inspectResultBox.append(
        E(
          'div',
          {
            class: 'tachyon-inspector-table-wrap',
            style:
              'width: 100%; max-width: 100%; overflow-x: auto; box-sizing: border-box; border: 1px solid var(--border, rgba(128, 128, 128, 0.18)); border-radius: 6px;',
          },
          [targetTable],
        ),
      );
    }

    // Tunnel Protocol Ranking
    const protos = rep.protocol_top || [];
    if (protos.length > 0) {
      const protoThStyle =
        'padding: 8px 6px; font-size: 11px; white-space: normal; line-height: 1.25; box-sizing: border-box;';
      const protoTdStyle =
        'padding: 7px 6px; vertical-align: middle; box-sizing: border-box;';
      const protoTable = E(
        'table',
        {
          class: 'table cbi-section-table',
          style:
            'width: 100%; table-layout: fixed; word-break: break-word; border-collapse: collapse; font-size: 12px; text-align: left; margin: 0;',
        },
        [
          E('colgroup', {}, [
            E('col', { style: 'width: 24%;' }),
            E('col', { style: 'width: 11%;' }),
            E('col', { style: 'width: 17%;' }),
            E('col', { style: 'width: 48%;' }),
          ]),
          E(
            'thead',
            {
              class: 'cbi-section-table-titles',
              style:
                'background: var(--surface, #16161a); color: var(--text2, #a1a1aa); border-bottom: 1px solid var(--border, rgba(128, 128, 128, 0.18));',
            },
            [
              E('tr', { class: 'tr table-titles' }, [
                E(
                  'th',
                  { class: 'th', style: `${protoThStyle} width: 24%;` },
                  _('Tunnel Protocol'),
                ),
                E(
                  'th',
                  { class: 'th', style: `${protoThStyle} width: 11%;` },
                  _('Probability'),
                ),
                E(
                  'th',
                  { class: 'th', style: `${protoThStyle} width: 17%;` },
                  _('Transport'),
                ),
                E(
                  'th',
                  { class: 'th', style: `${protoThStyle} width: 48%;` },
                  _('Recommendation'),
                ),
              ]),
            ],
          ),
          E(
            'tbody',
            {},
            protos.map((pr) => {
              const tierColor =
                pr.tier === 'top'
                  ? '#16a34a'
                  : pr.tier === 'good'
                    ? '#2563eb'
                    : pr.tier === 'fallback'
                      ? '#d97706'
                      : '#dc2626';
              return E('tr', { class: 'tr' }, [
                E(
                  'td',
                  {
                    class: 'td',
                    style: `${protoTdStyle} font-weight: 600; overflow-wrap: break-word;`,
                  },
                  pr.name,
                ),
                E(
                  'td',
                  {
                    class: 'td',
                    style: `${protoTdStyle} font-weight: 600; font-variant-numeric: tabular-nums; color: ${tierColor}; white-space: nowrap;`,
                  },
                  `${pr.probability_pct}%`,
                ),
                E(
                  'td',
                  {
                    class: 'td',
                    style: `${protoTdStyle} font-family: monospace; font-size: 11px; overflow-wrap: anywhere;`,
                  },
                  pr.transport,
                ),
                E(
                  'td',
                  {
                    class: 'td',
                    style: `${protoTdStyle} font-size: 11px; overflow-wrap: break-word;`,
                  },
                  [
                    E('div', {}, localizeInspectProtoText(pr.reason)),
                    E(
                      'div',
                      {
                        style:
                          'font-size: 10px; color: var(--tachyon-text-muted, #888);',
                      },
                      localizeInspectProtoText(pr.hint),
                    ),
                  ],
                ),
              ]);
            }),
          ),
        ],
      );
      inspectResultBox.append(
        E(
          'div',
          { style: 'font-size: 12px; font-weight: 600; margin-top: 4px;' },
          _('Recommended Tunnel Protocols (if Desync is not enough)'),
        ),
        E(
          'div',
          {
            class: 'tachyon-inspector-table-wrap',
            style:
              'width: 100%; max-width: 100%; overflow-x: auto; box-sizing: border-box; border: 1px solid var(--border, rgba(128, 128, 128, 0.18)); border-radius: 6px;',
          },
          [protoTable],
        ),
      );
    }
  };

  let inspectStartBtnRef: HTMLButtonElement | null = null;
  let inspectStopBtnRef: HTMLButtonElement | null = null;

  const updateInspectActionButtons = (running: boolean) => {
    if (inspectStartBtnRef) inspectStartBtnRef.disabled = running;
    if (inspectStopBtnRef) inspectStopBtnRef.disabled = !running;
  };

  const pollInspectStatusOnce = async () => {
    if (isDisposed || isInspectPolling) return;
    isInspectPolling = true;
    try {
      const res = await TachyonShellMethods.getFuzzerInspectStatus();
      if (isDisposed) return;
      if (res.success && res.data) {
        inspectState = res.data;
        updateInspectActionButtons(Boolean(res.data.running));
        renderInspectOutput(res.data);
        if (!res.data.running) {
          stopInspectPolling();
        }
      }
    } finally {
      isInspectPolling = false;
    }
  };

  const startInspectPolling = () => {
    stopInspectPolling();
    inspectPollingInterval = setInterval(() => {
      void pollInspectStatusOnce();
    }, 1200);
  };

  const initInspectorTabDom = () => {
    if (inspectTabInitialized) return;
    inspectTabInitialized = true;

    const inspectTargetSelect = E(
      'select',
      { class: 'cbi-input-select', style: selectStyle },
      [
        E(
          'option',
          { value: 'youtube_suite', selected: true },
          _('YouTube (community-youtube.trs)'),
        ),
        E(
          'option',
          { value: 'discord_suite' },
          _('Discord (community-discord.trs)'),
        ),
        E('option', { value: 'cloudfront' }, _('CloudFront CDN')),
        E('option', { value: 'cloudflare' }, _('Cloudflare CDN')),
        E('option', { value: 'meta' }, _('Meta / Instagram')),
        E('option', { value: 'telegram' }, _('Telegram')),
        E('option', { value: 'twitter' }, _('X / Twitter')),
        E('option', { value: 'twitch' }, _('Twitch')),
        E('option', { value: 'roblox' }, _('Roblox')),
        E('option', { value: 'ai_all' }, _('AI Services')),
        E('option', { value: 'custom' }, _('Custom Domains')),
      ],
    ) as HTMLSelectElement;

    const inspectCustomInput = E('input', {
      type: 'text',
      class: 'cbi-input-text',
      style: `${selectStyle} display: none;`,
      placeholder: 'youtube.com, soundcloud.com, aws.amazon.com',
      value: inspectCustomTargets,
    }) as HTMLInputElement;

    inspectTargetSelect.addEventListener('change', () => {
      inspectTarget = inspectTargetSelect.value;
      inspectCustomInput.style.display =
        inspectTarget === 'custom' ? 'block' : 'none';
    });
    inspectCustomInput.addEventListener('input', () => {
      inspectCustomTargets = inspectCustomInput.value;
    });

    const inspectVerifySelect = E(
      'select',
      { class: 'cbi-input-select', style: selectStyle },
      [
        E(
          'option',
          { value: '64', selected: true },
          _('64 KiB (Fast, detects 16 KiB cap)'),
        ),
        E('option', { value: '128' }, _('128 KiB (Balanced)')),
        E('option', { value: '192' }, _('192 KiB (Deep streaming check)')),
      ],
    ) as HTMLSelectElement;
    inspectVerifySelect.addEventListener('change', () => {
      inspectVerifyKb = Number(inspectVerifySelect.value) || 64;
    });

    const inspectBruteCb = E('input', {
      type: 'checkbox',
      checked: inspectBrute,
    }) as HTMLInputElement;
    inspectBruteCb.addEventListener('change', () => {
      inspectBrute = inspectBruteCb.checked;
    });

    const inspectProtoCb = E('input', {
      type: 'checkbox',
      checked: inspectProbeProtocols,
    }) as HTMLInputElement;
    inspectProtoCb.addEventListener('change', () => {
      inspectProbeProtocols = inspectProtoCb.checked;
    });

    const inspectRuleSelect = E(
      'select',
      { class: 'cbi-input-select', style: selectStyle },
      [
        E(
          'option',
          { value: '' },
          _('-- Select rule section for manual apply --'),
        ),
        ...normalizedRules.map((r) =>
          E(
            'option',
            {
              value: r.id,
              selected: r.id === selectedRuleSection,
            },
            r.label,
          ),
        ),
      ],
    ) as HTMLSelectElement;
    inspectRuleSelect.addEventListener('change', () => {
      selectedRuleSection = inspectRuleSelect.value;
      userChangedRuleSection = true;
      if (ruleSelect) {
        (ruleSelect as HTMLSelectElement).value = selectedRuleSection;
      }
    });

    const startBtn = renderButton({
      classNames: ['cbi-button', 'cbi-button-action'],
      text: _('Run Path Inspector'),
      icon: () => renderGlobeIcon(14),
      onClick: async () => {
        if (inspectTarget === 'custom' && !inspectCustomTargets.trim()) {
          showToast(_('Please enter at least one domain or URL'), 'error');
          return;
        }
        updateInspectActionButtons(true);
        const res = await TachyonShellMethods.startFuzzerInspect(
          inspectTarget,
          inspectCustomTargets,
          inspectBrute,
          inspectVerifyKb,
          inspectProbeProtocols,
        );
        if (!res.success) {
          updateInspectActionButtons(false);
          showToast(
            `${_('Path Inspector error')}: ${res.error || _('Unknown error')}`,
            'error',
          );
          return;
        }
        startInspectPolling();
        await pollInspectStatusOnce();
      },
    }) as HTMLButtonElement;
    inspectStartBtnRef = startBtn;

    const stopBtn = renderButton({
      classNames: ['cbi-button', 'cbi-button-remove'],
      text: _('Stop'),
      icon: () => renderCircleStopIcon(14),
      onClick: async () => {
        stopInspectPolling();
        await TachyonShellMethods.stopFuzzerInspect();
        updateInspectActionButtons(false);
        await pollInspectStatusOnce();
      },
    }) as HTMLButtonElement;
    stopBtn.disabled = true;
    inspectStopBtnRef = stopBtn;

    const controls = E(
      'div',
      {
        style:
          'display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 10px 14px; align-items: end; min-width: 0;',
      },
      [
        E('div', { style: groupStyle }, [
          E('label', { style: labelStyle }, _('Target Ruleset / Service')),
          inspectTargetSelect,
        ]),
        E('div', { style: groupStyle }, [
          E('label', { style: labelStyle }, _('Verification Payload')),
          inspectVerifySelect,
        ]),
        ...(options.onApplyStrategy
          ? []
          : [
              E('div', { style: `${groupStyle} grid-column: 1 / -1;` }, [
                E(
                  'label',
                  { style: labelStyle },
                  _('Target Section (for manual Apply button)'),
                ),
                inspectRuleSelect,
              ]),
            ]),
      ],
    );

    const optionsRow = E(
      'div',
      {
        style:
          'display: flex; gap: 16px; align-items: center; flex-wrap: wrap; justify-content: space-between;',
      },
      [
        E(
          'div',
          {
            style:
              'display: flex; gap: 16px; flex-wrap: wrap; font-size: 12px;',
          },
          [
            E(
              'label',
              {
                style:
                  'display: inline-flex; align-items: center; gap: 6px; cursor: pointer;',
              },
              [
                inspectBruteCb,
                E('span', {}, _('Brute mode (test all 22 strategies)')),
              ],
            ),
            E(
              'label',
              {
                style:
                  'display: inline-flex; align-items: center; gap: 6px; cursor: pointer;',
              },
              [inspectProtoCb, E('span', {}, _('Rank tunnel protocols'))],
            ),
          ],
        ),
        E('div', { style: 'display: flex; gap: 8px;' }, [startBtn, stopBtn]),
      ],
    );

    tabContentInspector.append(
      controls,
      inspectCustomInput,
      optionsRow,
      inspectResultBox,
    );
    renderInspectOutput(inspectState);
  };

  const openInspectorTab = async () => {
    initInspectorTabDom();
    await pollInspectStatusOnce();
    if (inspectState?.running && !isDisposed) {
      startInspectPolling();
    }
  };

  // ── Results Rendering ─────────────────────────────────────────────────────
  const renderResults = (state: Tachyon.FuzzerState) => {
    const tbody = document.getElementById('tachyon-fuzzer-results-tbody');
    if (!tbody) return;
    tbody.replaceChildren();

    let list = state.results || [];
    if (resultFilter === 'success') {
      list = list.filter((r) => r.success);
    } else if (resultFilter === 'fast') {
      list = list.filter((r) => r.success && r.speed_kbps > 1024);
    }

    if (list.length === 0) {
      const emptyMsg = state.running
        ? _('Running benchmarks...')
        : state.error
          ? E(
              'span',
              {
                style:
                  'display: inline-flex; align-items: center; justify-content: center; gap: 6px;',
              },
              [renderAlertTriangleIcon(14), state.error],
            )
          : _('No strategies match the active filter.');
      tbody.appendChild(
        E(
          'tr',
          {},
          E(
            'td',
            {
              colSpan: 7,
              style: 'padding: 24px; text-align: center; opacity: 0.75;',
            },
            emptyMsg,
          ),
        ),
      );
      return;
    }

    list.forEach((item, idx) => {
      const isBest = state.best_strategy && state.best_strategy.id === item.id;

      const nameChildren: (HTMLElement | string)[] = [E('span', {}, item.name)];
      if (item.source && item.source !== 'tachyon') {
        nameChildren.push(
          E(
            'span',
            {
              style:
                'font-size: 9px; margin-left: 6px; padding: 1px 5px; border-radius: 3px; ' +
                'background: rgba(128,128,128,0.12); opacity: 0.75; font-family: monospace;',
              title: _('Strategy preset source'),
            },
            item.source,
          ),
        );
      }
      if (item.badge) {
        nameChildren.push(
          E(
            'span',
            {
              style: `font-size: 10px; margin-left: 6px; font-weight: 600; color: ${
                isBest ? '#28a745' : '#17a2b8'
              };`,
            },
            item.badge,
          ),
        );
      }

      const statusChildren: (HTMLElement | string)[] = [
        E(
          'span',
          {
            class: `badge ${item.success ? 'badge-success' : 'badge-danger'}`,
            style: 'font-size: 10px; padding: 2px 6px; display: inline-block;',
          },
          item.success ? `HTTP ${item.http_code}` : 'DROP',
        ),
      ];

      if (item.data_verified) {
        statusChildren.push(
          E(
            'span',
            {
              class: 'badge badge-success',
              style:
                'font-size: 9px; padding: 2px 5px; margin-left: 4px; display: inline-flex; align-items: center; gap: 3px; font-weight: 500;',
              title: _(
                'Data transfer verified: streamed >= 32KB without throttling or disconnect',
              ),
            },
            [renderCheckIcon(10), _('32KB Streamed')],
          ),
        );
      } else if (item.dpi_verdict === 'throttled_16k') {
        statusChildren.push(
          E(
            'span',
            {
              class: 'badge badge-danger',
              style:
                'font-size: 9px; padding: 2px 5px; margin-left: 4px; display: inline-flex; align-items: center; gap: 3px; font-weight: 500;',
              title: _(
                'Transit throttling: stream cut off after ~16KB payload transfer',
              ),
            },
            [renderXIcon(10), _('Throttled at 16KB')],
          ),
        );
      } else if (item.dpi_verdict === 'server_fakes') {
        statusChildren.push(
          E(
            'span',
            {
              class: 'badge badge-warning',
              style:
                'font-size: 9px; padding: 2px 5px; margin-left: 4px; display: inline-flex; align-items: center; gap: 3px; font-weight: 500;',
              title: _(
                'Fake packets reached remote server (HTTP 400 Bad Request)',
              ),
            },
            [renderAlertTriangleIcon(10), _('Server received fakes')],
          ),
        );
      }

      if (item.verified) {
        const tlsBadge =
          item.tls_support === 'tls12+13'
            ? { label: 'TLS 1.2 + 1.3', cls: 'badge-success' }
            : item.tls_support === 'tls13_only_srv' ||
                item.tls_support === 'tls13_only'
              ? {
                  label: 'TLS 1.3',
                  cls:
                    item.tls_support === 'tls13_only_srv'
                      ? 'badge-success'
                      : 'badge-warning',
                }
              : item.tls_support === 'tls12_only_srv' ||
                  item.tls_support === 'tls12_only'
                ? {
                    label: 'TLS 1.2',
                    cls:
                      item.tls_support === 'tls12_only_srv'
                        ? 'badge-success'
                        : 'badge-warning',
                  }
                : null;
        statusChildren.push(
          E(
            'div',
            {
              style:
                'font-size: 10px; opacity: 0.85; margin-top: 2px; display: flex; flex-wrap: wrap; align-items: center; gap: 4px;',
            },
            [
              E(
                'span',
                {
                  class: `badge ${
                    item.confidence === 'high'
                      ? 'badge-success'
                      : item.confidence === 'medium'
                        ? 'badge-warning'
                        : 'badge-neutral'
                  }`,
                  style: 'font-size: 9px; padding: 1px 4px;',
                },
                item.confidence ? item.confidence.toUpperCase() : 'VERIFIED',
              ),
              ...(tlsBadge
                ? [
                    E(
                      'span',
                      {
                        class: `badge ${tlsBadge.cls}`,
                        style: 'font-size: 9px; padding: 1px 4px;',
                      },
                      tlsBadge.label,
                    ),
                  ]
                : []),
              E(
                'span',
                {},
                `${item.stability_pct ?? 100}% ` + _('stability (3x)'),
              ),
            ],
          ),
        );
      }

      const passedEp =
        item.passed_endpoints !== undefined
          ? item.passed_endpoints
          : item.sub_probes
            ? item.sub_probes.filter((p) => p.success).length
            : undefined;
      const totalEp =
        item.total_endpoints !== undefined
          ? item.total_endpoints
          : item.sub_probes?.length;

      if (totalEp !== undefined && totalEp > 1) {
        statusChildren.push(
          E(
            'div',
            { style: 'font-size: 10px; opacity: 0.78; margin-top: 2px;' },
            `${passedEp ?? 0}/${totalEp} ` + _('endpoints OK'),
          ),
        );
      }
      if (item.sub_probes && item.sub_probes.length > 1) {
        statusChildren.push(
          E(
            'div',
            {
              style:
                'display: flex; flex-wrap: wrap; gap: 3px; margin-top: 3px; max-width: 240px;',
            },
            item.sub_probes.map((sp, spIdx) => {
              const namePart = sp.target_name || `#${spIdx + 1}`;
              const ttfbPart =
                sp.success && sp.ttfb_ms ? ` ${sp.ttfb_ms}ms` : '';
              return E(
                'span',
                {
                  style: `font-size: 9px; padding: 1px 4px; border-radius: 3px; font-family: monospace; background: ${
                    sp.success
                      ? 'rgba(40, 167, 69, 0.14)'
                      : 'rgba(220, 53, 69, 0.14)'
                  }; color: ${
                    sp.success
                      ? 'var(--success-color-medium, #218838)'
                      : 'var(--error-color-medium, #c82333)'
                  };`,
                  title: sp.error || '',
                },
                `${namePart}: ${sp.success ? `OK${ttfbPart}` : 'DROP'}`,
              );
            }),
          ),
        );
      }

      if (!item.success && item.error) {
        statusChildren.push(
          E(
            'div',
            {
              style:
                'font-size: 10px; color: var(--error-color-medium, #dc3545); opacity: 0.85; margin-top: 2px; max-width: 220px; word-break: break-word;',
              title: item.error,
            },
            item.error,
          ),
        );
      }

      const tr = E(
        'tr',
        {
          class: `cbi-section-table-row ${isBest ? 'cbi-rowstyle-1' : 'cbi-rowstyle-2'}`,
          style: `border-bottom: 1px solid var(--tachyon-border-subtle, var(--border-color-low, rgba(128,128,128,0.12))); ${
            isBest
              ? 'background: var(--background-color-high, rgba(40, 167, 69, 0.08));'
              : ''
          }`,
        },
        [
          E(
            'td',
            { class: 'cbi-section-table-cell', style: 'padding: 8px 10px;' },
            String(idx + 1),
          ),
          E(
            'td',
            { class: 'cbi-section-table-cell', style: 'padding: 8px 10px;' },
            [
              E('div', { style: 'font-weight: 600;' }, nameChildren),
              E(
                'div',
                {
                  style:
                    'font-size: 10px; opacity: 0.7; font-family: monospace; word-break: break-all; margin-top: 2px;',
                },
                item.args,
              ),
            ],
          ),
          E(
            'td',
            { class: 'cbi-section-table-cell', style: 'padding: 8px 10px;' },
            E('div', {}, statusChildren),
          ),
          E(
            'td',
            { class: 'cbi-section-table-cell', style: 'padding: 8px 10px;' },
            item.success
              ? [
                  E('div', {}, `${item.ttfb_ms}ms`),
                  item.jitter_ms !== undefined &&
                  item.jitter_ms !== null &&
                  item.jitter_ms > 0
                    ? E(
                        'div',
                        { style: 'font-size: 10px; opacity: 0.65;' },
                        `±${item.jitter_ms}ms jitter`,
                      )
                    : '',
                ]
              : '—',
          ),
          E(
            'td',
            { class: 'cbi-section-table-cell', style: 'padding: 8px 10px;' },
            item.success
              ? [
                  E('div', {}, `${(item.speed_kbps / 1024).toFixed(1)}MB/s`),
                  item.data_bytes && item.data_bytes > 0
                    ? E(
                        'div',
                        { style: 'font-size: 10px; opacity: 0.65;' },
                        `${(item.data_bytes / 1024).toFixed(1)} KB`,
                      )
                    : '',
                ]
              : '—',
          ),
          E(
            'td',
            {
              class: 'cbi-section-table-cell',
              style: 'padding: 8px 10px; font-weight: 600;',
            },
            item.success ? String(item.score) : '0',
          ),
          E(
            'td',
            {
              class: 'cbi-section-table-cell',
              style:
                'padding: 8px 10px; text-align: center; white-space: nowrap;',
            },
            E(
              'div',
              {
                style:
                  'display: flex; gap: 4px; justify-content: center; white-space: nowrap;',
              },
              [
                (() => {
                  const btn = renderButton({
                    text: _('Apply'),
                    classNames: ['cbi-button-action'],
                    disabled: !item.success,
                    onClick: () => handleApplySingle(item),
                  });
                  btn.style.whiteSpace = 'nowrap';
                  return btn;
                })(),
              ],
            ),
          ),
        ],
      );

      tbody.appendChild(tr);
    });
  };

  const updateProgressUI = (state: Tachyon.FuzzerState) => {
    const statusText = document.getElementById('tachyon-fuzzer-status-text');
    const pctText = document.getElementById('tachyon-fuzzer-progress-pct');
    const progressBar = document.getElementById('tachyon-fuzzer-progress-bar');
    const currentStratEl = document.getElementById(
      'tachyon-fuzzer-current-strategy',
    );
    const applyBestBtnEl =
      document.getElementById('tachyon-fuzzer-apply-best-btn') || applyBestBtn;

    if (progressContainer) {
      const showProgress = Boolean(
        state.running ||
          state.results?.length ||
          state.error ||
          state.finished_at > 0,
      );
      progressContainer.style.display = showProgress ? 'flex' : 'none';
      if (showProgress) {
        progressContainer.style.minHeight = '62px';
      }
    }

    if (pctText) pctText.innerText = `${state.progress_pct}%`;
    if (progressBar) progressBar.style.width = `${state.progress_pct}%`;

    const workingResults = state.results?.filter((r) => r.success) || [];
    const bestStrategy = state.best_strategy || workingResults[0] || null;

    if (statusText) {
      if (state.running) {
        if (state.phase === 'detecting_dpi') {
          statusText.replaceChildren(
            renderHourglassIcon(14),
            document.createTextNode(
              ' ' + _('Analyzing transit route behavior...'),
            ),
          );
        } else if (state.stage === 2 || state.phase === 'verification') {
          statusText.replaceChildren(
            renderShieldIcon(14),
            document.createTextNode(
              ` ${_('Stage 2: Stability Verification')} (${state.progress_pct}%)...`,
            ),
          );
        } else {
          statusText.replaceChildren(
            renderZapIcon(14),
            document.createTextNode(
              ` ${_('Stage 1: Exploration Scan')} (${state.current_index} / ${state.total_strategies})...`,
            ),
          );
        }
      } else if (
        state.finished_at > 0 ||
        state.results?.length ||
        state.error
      ) {
        if (bestStrategy || workingResults.length > 0) {
          if (state.error) {
            statusText.replaceChildren(
              renderCircleStopIcon(14),
              document.createTextNode(
                ` ${_('Benchmark stopped')}. ${_('Found')} ${workingResults.length} ${_('working strategies')}.`,
              ),
            );
          } else {
            statusText.replaceChildren(
              renderCheckIcon(14),
              document.createTextNode(
                ' ' + _('Benchmark completed! Optimal strategy identified.'),
              ),
            );
          }
        } else {
          statusText.replaceChildren(
            renderAlertTriangleIcon(14),
            document.createTextNode(
              state.error
                ? ` ${_('Benchmark stopped')}: ${state.error}`
                : ' ' +
                    _(
                      'Benchmark completed. No working desync profile found for this target.',
                    ),
            ),
          );
        }
      }
    }

    if (currentStratEl) {
      if (state.running && state.current_strategy) {
        currentStratEl.innerText = `${_('Testing:')} [${state.current_strategy.name}] -> ${state.current_strategy.args}`;
      } else {
        currentStratEl.innerText = '';
      }
    }

    if (applyBestBtnEl) {
      (applyBestBtnEl as HTMLButtonElement).disabled = !bestStrategy;
      applyBestBtnEl.classList.toggle(
        'tachyon-partial-button--disabled',
        !bestStrategy,
      );
    }
  };

  // ── Polling & Execution Logic ─────────────────────────────────────────────
  let lastRenderedCount = 0;
  let lastRenderedFinishedAt = 0;
  let lastRenderedError = '';
  let pollEpoch = 0;
  let activeJobId: string | null = null;
  let isDisposed = false;
  let hasMounted = false;

  const isOverlayModalStillOpen = () => {
    if (!modalContainer.isConnected) return false;
    if (
      typeof modalContainer.closest === 'function' &&
      modalContainer.closest('#modal_overlay') &&
      typeof document !== 'undefined' &&
      document.body &&
      document.body.classList &&
      typeof document.body.classList.contains === 'function' &&
      !document.body.classList.contains('modal-overlay-active')
    ) {
      return false;
    }
    return true;
  };

  const pollStatus = async () => {
    if (isOverlayModalStillOpen()) {
      hasMounted = true;
    }
    if (isDisposed || (hasMounted && !isOverlayModalStillOpen())) {
      isDisposed = true;
      stopPolling();
      return;
    }
    if (isPolling) return;
    isPolling = true;
    const myEpoch = pollEpoch;
    try {
      const res = await TachyonShellMethods.getFuzzerStatus();
      if (myEpoch !== pollEpoch) {
        return;
      }
      if (isDisposed || (hasMounted && !isOverlayModalStillOpen())) {
        isDisposed = true;
        stopPolling();
        return;
      }
      if (res.success && res.data) {
        if (
          activeJobId &&
          res.data.job_id &&
          res.data.job_id !== activeJobId &&
          !res.data.running
        ) {
          return;
        }
        if (res.data.running && res.data.job_id) {
          activeJobId = res.data.job_id;
        }
        currentState = res.data;
        isRunning = res.data.running;

        if (isRunning) {
          startBtn.replaceChildren(
            renderCircleStopIcon(14),
            document.createTextNode(' ' + _('Stop Benchmark')),
          );
          startBtn.className = 'cbi-button cbi-button-reset';
          (startBtn as HTMLButtonElement).disabled = false;
          if (!pollingInterval) {
            pollingInterval = setInterval(pollStatus, 1200);
          }
        } else {
          stopPolling();
          startBtn.replaceChildren(
            renderZapIcon(14),
            document.createTextNode(' ' + _('Start Benchmark')),
          );
          startBtn.className = 'cbi-button cbi-button-action';
          (startBtn as HTMLButtonElement).disabled = false;
        }

        updateProgressUI(res.data);

        if (res.data.dpi_detection) {
          const mergedDet: Tachyon.FuzzerDpiDetection = {
            ...res.data.dpi_detection,
            filter_diagnosis:
              (
                res.data as unknown as {
                  filter_diagnosis?: Tachyon.FuzzerFilterDiagnosis | null;
                }
              ).filter_diagnosis ??
              res.data.dpi_detection.filter_diagnosis ??
              null,
          };
          currentDpiDetection = mergedDet;
          updateDpiBanner(mergedDet);
        }

        // Re-render results when new results arrive, benchmark finishes, or error state changes
        const resultCount = res.data.results?.length || 0;
        const finishedAt = res.data.finished_at || 0;
        const errStr = res.data.error || '';
        if (
          resultCount !== lastRenderedCount ||
          finishedAt !== lastRenderedFinishedAt ||
          errStr !== lastRenderedError
        ) {
          renderResults(res.data);
          lastRenderedCount = resultCount;
          lastRenderedFinishedAt = finishedAt;
          lastRenderedError = errStr;
        }

        if (!isRunning && !stoppedManually) {
          // Auto-apply best strategy only if benchmark completed 100%, without abort, and not already applied for this job
          if (
            !options.onApplyStrategy &&
            autoApplyEnabled &&
            (Boolean(selectedRuleSection) || selectedLanDevices.length > 0) &&
            currentState?.progress_pct === 100 &&
            !currentState?.aborted &&
            !currentState?.error &&
            currentState?.best_strategy &&
            currentState.job_id &&
            autoAppliedJobId !== currentState.job_id
          ) {
            autoAppliedJobId = currentState.job_id;
            try {
              if (selectedLanDevices.length > 0) {
                const payload = buildFuzzerApplyDevicePayload({
                  args: currentState.best_strategy.args,
                  selectedProfile: selectedDeviceProfile,
                  selectedDevices: selectedLanDevices,
                  target: selectedTarget,
                  baseSectionId: selectedRuleSection,
                  strategyName: currentState.best_strategy.name,
                });
                const applyRes =
                  await TachyonShellMethods.applyFuzzerDeviceStrategy(payload);
                if (applyRes.success) {
                  showToast(
                    applyRes.data?.message ||
                      `${_('Auto-applied best strategy')}: ${currentState.best_strategy.name}`,
                    'success',
                  );
                } else {
                  showToast(
                    `${_('Auto-apply failed')}: ${applyRes.error || _('Unknown error')}`,
                    'error',
                  );
                }
              } else {
                const applyRes =
                  await TachyonShellMethods.autoApplyFuzzerStrategy(
                    selectedRuleSection,
                  );
                if (applyRes.success) {
                  showToast(
                    `${_('Auto-applied best strategy')}: ${currentState.best_strategy.name}`,
                    'success',
                  );
                } else {
                  showToast(
                    `${_('Auto-apply failed')}: ${applyRes.error || _('Unknown error')}`,
                    'error',
                  );
                }
              }
            } catch {
              showToast(_('Auto-apply failed'), 'error');
            }
          }
        }
      }
    } catch {
      // transient error ignore
    } finally {
      if (myEpoch === pollEpoch) {
        isPolling = false;
      }
    }
  };

  const startPolling = () => {
    stopPolling();
    pollingInterval = setInterval(pollStatus, 1200);
    pollStatus();
  };

  const stopPolling = () => {
    if (pollingInterval) {
      clearInterval(pollingInterval);
      pollingInterval = null;
    }
  };

  const updateDpiBanner = (detection: Tachyon.FuzzerDpiDetection | null) => {
    const banner = document.getElementById('tachyon-fuzzer-dpi-banner');
    if (!banner) return;
    if (!detection) {
      banner.style.display = 'none';
      return;
    }

    const typeMeta: Record<
      string,
      { alertClass: string; iconRenderer: (size?: number) => SVGElement }
    > = {
      rst: {
        alertClass: 'danger',
        iconRenderer: (s = 14) => renderAlertTriangleIcon(s),
      },
      throttle: {
        alertClass: 'warning',
        iconRenderer: (s = 14) => renderAlertTriangleIcon(s),
      },
      dns_block: {
        alertClass: 'info',
        iconRenderer: (s = 14) => renderGlobeIcon(s),
      },
      ip_block: {
        alertClass: 'danger',
        iconRenderer: (s = 14) => renderXIcon(s),
      },
      sandbox_error: {
        alertClass: 'danger',
        iconRenderer: (s = 14) => renderAlertTriangleIcon(s),
      },
      unknown: {
        alertClass: 'notice',
        iconRenderer: (s = 14) => renderAlertTriangleIcon(s),
      },
      none: {
        alertClass: 'success',
        iconRenderer: (s = 14) => renderCheckIcon(s),
      },
    };

    const typeLabels: Record<string, string> = {
      rst: _('TCP Reset on Transit Node'),
      throttle: _('Stream Degradation / Throttling'),
      dns_block: _('DNS Resolution Filtering'),
      ip_block: _('IP Unreachable (TCP SYN Timeout)'),
      sandbox_error: _('Sandbox Execution Error'),
      unknown: _('Unclassified Transit Filtering'),
      none: _('Direct Connectivity Verified'),
    };

    const getLocalizedDpiDetails = (
      det: Tachyon.FuzzerDpiDetection | null | undefined,
    ) => {
      if (!det) return '';
      switch (det.type) {
        case 'ip_block':
          return _(
            'TCP connect timed out before TLS handshake — endpoint is unreachable at the IP layer. Packet desync does not apply; route this domain via a proxy/tunnel outbound.',
          );
        case 'rst':
          return _(
            'Active TCP RST received on transit path during TLS ClientHello.',
          );
        case 'dns_block':
          return _(
            'DNS resolution failed or returned an invalid address on the upstream path.',
          );
        case 'throttle':
          return _(
            'Stream throughput degradation detected during payload transfer.',
          );
        case 'sandbox_error':
          return (
            det.details ||
            _(
              'Isolated sandbox failed to probe external WAN (check DNS and nftables routing mark).',
            )
          );
        case 'none':
          return _('Target endpoint reachable directly without packet desync.');
        default:
          return det.details || _('Analysis inconclusive.');
      }
    };

    const meta = typeMeta[detection.type] || typeMeta.unknown;
    const label = typeLabels[detection.type] || detection.type;

    banner.className = `alert-message ${meta.alertClass}`;
    banner.style.display = 'block';

    const headerLeft = E(
      'div',
      { style: 'display: inline-flex; align-items: center; gap: 6px;' },
      [
        meta.iconRenderer(14),
        E(
          'span',
          { style: 'font-weight: 600;' },
          `${_('Transit Path Diagnostics')}: ${label}`,
        ),
        E(
          'span',
          { style: 'opacity: 0.7; margin-left: 8px;' },
          `${detection.confidence}% ${_('confidence')}`,
        ),
      ],
    );

    const topRow = E(
      'div',
      {
        style:
          'display: flex; justify-content: space-between; align-items: start; flex-wrap: wrap; gap: 6px;',
      },
      [headerLeft],
    );

    const detailsEl = E(
      'div',
      { style: 'margin-top: 4px; opacity: 0.9; font-size: 11px;' },
      getLocalizedDpiDetails(detection),
    );

    const bannerChildren: HTMLElement[] = [topRow, detailsEl];

    const diag = detection.filter_diagnosis;
    if (diag) {
      const traitLabels: Record<string, string> = {
        control_sni_ok: _('Control SNI OK'),
        control_sni_failed: _('Control SNI Failed'),
        tls13_ok: _('TLS 1.3 OK'),
        tls13_filtered: _('TLS 1.3 Limited'),
        tls12_ok: _('TLS 1.2 OK'),
        tls12_filtered: _('TLS 1.2 Limited'),
        tls12_only_snifilter: _('TLS 1.2 Only SNI Filtering'),
        tls12_not_supported_by_server: _('TLS 1.2 Unsupported by Server'),
        tls13_not_supported_by_server: _('TLS 1.3 Unsupported by Server'),
        ip_level_loss: _('IP-Level Loss'),
        tcp_syn_ok_tls_filtered: _('TCP SYN OK · TLS Filtered'),
        post_handshake_cap: _('Post-Handshake Cap (16-32 KB)'),
        adaptive_repeat_failed: _('Adaptive Repeat Restriction'),
        tls13_only_snifilter: _('TLS 1.3 Only SNI Filtering'),
        active_tcp_rst: _('Active TCP RST'),
        post_sni_stall: _('ServerHello Timeout'),
        sni_filtered_both_tls: _('TLS 1.2 + 1.3 SNI Filtering'),
        http_path_interference: _('HTTP Post-Handshake Drop'),
        dns_failed: _('DNS Resolution Failed'),
        sandbox_error: _('Sandbox Probe Failed'),
        filter_class_l0_minus: _('Class L0-: Direct Split (No Fake)'),
        filter_class_l0: _('Class L0: Reverse Disorder (No Fake)'),
        filter_class_l0_seqovl: _('Class L0-seqovl: Sequence Overlap'),
        filter_class_l2: _('Class L2: Split + Fake Injection'),
        filter_class_window: _('Class Window: TCP Window Clamp'),
        direct_clean: _('Direct Clean'),
      };
      const probes = diag.probes;
      const probeParts: string[] = [];
      if (probes) {
        const msSuffix = (ms?: number) => (ms && ms > 0 ? ` (${ms} ms)` : '');
        if (probes.host) {
          const hostLabel = probes.resolved_ip
            ? `${probes.host} (${probes.resolved_ip})`
            : String(probes.host);
          probeParts.push(`${_('Target')}: ${hostLabel}`);
        }
        probeParts.push(
          `Phase 0 (${probes.control_sni || 'control'}): ${probes.phase0_ok ? 'OK' : 'FAIL'}${probes.phase0_ok ? msSuffix(probes.phase0_ms) : ''}`,
        );
        const tls13Status = probes.tls13_server_unsupported
          ? 'N/A'
          : probes.tls13_ok
            ? 'OK'
            : 'FAIL';
        probeParts.push(
          `TLS 1.3: ${tls13Status}${probes.tls13_ok ? msSuffix(probes.tls13_ms) : ''}`,
        );
        const tls12Status = probes.tls12_server_unsupported
          ? 'N/A'
          : probes.tls12_ok
            ? 'OK'
            : 'FAIL';
        probeParts.push(
          `TLS 1.2: ${tls12Status}${probes.tls12_ok ? msSuffix(probes.tls12_ms) : ''}`,
        );
        if (typeof probes.repeat_ok === 'boolean') {
          probeParts.push(
            `${_('Repeat')}: ${probes.repeat_ok ? 'OK' : 'FAIL'}`,
          );
        }
      }
      const tClass = String(diag.transport_class || 'unknown').toUpperCase();
      const fClass = diag.filter_class ? String(diag.filter_class) : '';
      const classBadgeText =
        fClass && fClass.toUpperCase() !== tClass
          ? `${tClass} / ${fClass} · ${diag.class_label}`
          : `${tClass} · ${diag.class_label}`;
      const canQuickApplyRec =
        Boolean(diag.minimal_recommended_strategy) &&
        diag.minimal_recommended_strategy !== 'none' &&
        (Boolean(selectedRuleSection) || Boolean(options.onApplyStrategy));
      const quickApplyRecBtn = canQuickApplyRec
        ? renderButton({
            text: _('Apply Recommended'),
            classNames: ['cbi-button-action'],
            onClick: () =>
              void handleApplySingle({
                id: 'diagnosis_recommended',
                name:
                  diag.recommended_strategy_name || _('Recommended Strategy'),
                engine: selectedEngine,
                args: diag.minimal_recommended_strategy,
                description: diag.recommendation_reason || '',
                success: true,
                http_code: 200,
                handshake_ms: 0,
                ttfb_ms: 0,
                speed_kbps: 0,
                score: 0,
              }),
          })
        : null;
      if (quickApplyRecBtn) {
        quickApplyRecBtn.style.marginLeft = '8px';
        quickApplyRecBtn.style.padding = '2px 8px';
        quickApplyRecBtn.style.fontSize = '11px';
      }
      const traitsList = Array.isArray(diag.traits) ? diag.traits : [];
      const diagCard = E(
        'div',
        {
          class: 'tachyon-fuzzer-filter-diagnosis',
          style:
            'margin-top: 8px; padding: 10px 12px; border: 1px solid var(--border-color, #30363d); border-radius: 6px; background: var(--card-bg, rgba(255,255,255,0.03));',
        },
        [
          E(
            'div',
            {
              style:
                'display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 6px; margin-bottom: 4px;',
            },
            [
              E(
                'strong',
                { style: 'font-size: 12px;' },
                _('Network Filter Diagnosis'),
              ),
              E(
                'span',
                {
                  style:
                    'font-family: monospace; font-size: 11px; padding: 2px 6px; border-radius: 4px; border: 1px solid var(--border-color, #444c56); font-weight: 600;',
                },
                classBadgeText,
              ),
            ],
          ),
          E(
            'div',
            { style: 'font-size: 11px; opacity: 0.9; margin-bottom: 6px;' },
            diag.summary,
          ),
          ...(probeParts.length > 0
            ? [
                E(
                  'div',
                  {
                    style:
                      'font-family: monospace; font-size: 11px; opacity: 0.85; margin-bottom: 6px; font-variant-numeric: tabular-nums;',
                  },
                  probeParts.join('  |  '),
                ),
              ]
            : []),
          ...(traitsList.length > 0
            ? [
                E(
                  'div',
                  {
                    style:
                      'display: flex; flex-wrap: wrap; gap: 4px; margin-bottom: 6px;',
                  },
                  traitsList.map((trait) =>
                    E(
                      'span',
                      {
                        style:
                          'font-size: 10px; padding: 2px 6px; border-radius: 4px; border: 1px solid var(--border-color, #30363d);',
                      },
                      traitLabels[trait] || trait,
                    ),
                  ),
                ),
              ]
            : []),
          E(
            'div',
            {
              style:
                'font-size: 11px; border-top: 1px solid var(--border-color, #30363d); padding-top: 6px;',
            },
            [
              E('strong', {}, `${_('Minimal Recommended Strategy')}: `),
              E(
                'code',
                { style: 'font-size: 11px;' },
                diag.minimal_recommended_strategy || 'preset=auto',
              ),
              ...(quickApplyRecBtn ? [quickApplyRecBtn] : []),
              diag.recommendation_reason
                ? E(
                    'div',
                    { style: 'margin-top: 3px; opacity: 0.85;' },
                    diag.recommendation_reason,
                  )
                : document.createTextNode(''),
            ],
          ),
        ],
      );
      bannerChildren.push(diagCard);
    }

    if (
      detection.type === 'ip_block' &&
      (!diag || diag.transport_class === 'ipdrop')
    ) {
      const ipNotice = E(
        'div',
        {
          class: 'alert-message danger',
          style:
            'margin-top: 8px; display: inline-flex; align-items: center; gap: 6px;',
        },
        [
          renderAlertTriangleIcon(14),
          E(
            'span',
            {},
            _(
              'IP-level filtering detected! The resource is unreachable at the network layer (no TCP SYN response). Packet desynchronization (Native Desync) cannot traverse an IP-level limit — configure proxy/VPN routing for this domain.',
            ),
          ),
        ],
      );
      bannerChildren.push(ipNotice);
    }

    banner.replaceChildren(...bannerChildren);
  };

  const handleToggleRun = async () => {
    if (isRunning) {
      stoppedManually = true;
      pollEpoch++;
      isPolling = false;
      stopPolling();
      (startBtn as HTMLButtonElement).disabled = true;
      startBtn.replaceChildren(
        renderHourglassIcon(14),
        document.createTextNode(' ' + _('Stopping...')),
      );
      await TachyonShellMethods.stopFuzzer();
      showToast(_('Benchmark stopped'), 'success');
      isRunning = false;
      activeJobId = null;
      await pollStatus();
      return;
    }

    if (!isEngineAvailable()) {
      showToast(
        _('tachyon-core binary is not installed on the router'),
        'error',
      );
      return;
    }

    if (selectedTargetSet.has('custom')) {
      const parsedTargets = normalizeCustomTargetsInput(
        (customUrlInput as HTMLTextAreaElement).value,
      );
      if (!parsedTargets.ok) {
        showToast(parsedTargets.error, 'error');
        return;
      }
      customUrl = parsedTargets.normalized;
      (customUrlInput as HTMLTextAreaElement).value = parsedTargets.normalized;
    }

    stoppedManually = false;
    pollEpoch++;
    isPolling = false;
    stopPolling();
    (startBtn as HTMLButtonElement).disabled = true;
    startBtn.replaceChildren(
      renderCircleStopIcon(14),
      document.createTextNode(' ' + _('Stop Benchmark')),
    );
    startBtn.className = 'cbi-button cbi-button-reset';

    // Immediate visual feedback
    progressContainer.style.display = 'flex';
    const statusTextEl = document.getElementById('tachyon-fuzzer-status-text');
    const progressBarEl = document.getElementById(
      'tachyon-fuzzer-progress-bar',
    );
    const currentStratEl = document.getElementById(
      'tachyon-fuzzer-current-strategy',
    );
    if (statusTextEl)
      statusTextEl.replaceChildren(
        renderZapIcon(14),
        document.createTextNode(
          ' ' + _('Initializing benchmark in sandbox...'),
        ),
      );
    if (progressBarEl) progressBarEl.style.width = '3%';
    if (currentStratEl)
      currentStratEl.innerText = _(
        'Preparing desync profiles and isolated tachyon-core sandbox...',
      );

    const tbody = document.getElementById('tachyon-fuzzer-results-tbody');
    if (tbody) {
      tbody.replaceChildren(
        E(
          'tr',
          {},
          E(
            'td',
            {
              colSpan: 7,
              style: 'padding: 24px; text-align: center; opacity: 0.85;',
            },
            [
              renderHourglassIcon(16),
              E(
                'span',
                { style: 'margin-left: 8px;' },
                _('Benchmarking desync profiles in isolated sandbox...'),
              ),
            ],
          ),
        ),
      );
    }

    const res = await TachyonShellMethods.startFuzzer(
      selectedEngine,
      selectedTarget,
      customUrl,
      selectedRuleSection,
      '',
      selectedMode,
      selectedTimeout,
      resolveEffectiveDeviceProfile(selectedDeviceProfile, selectedLanDevices),
    );

    if (res.success) {
      showToast(_('Strategy benchmark started'), 'success');
      (startBtn as HTMLButtonElement).disabled = false;
      isRunning = true;
      activeJobId = res.data?.job_id || null;
      lastRenderedCount = -1;
      lastRenderedFinishedAt = -1;
      lastRenderedError = '';
      pollEpoch++;
      isPolling = false;
      startPolling();
    } else {
      // If the RPC/XHR call timed out, check if the benchmark actually started in the background
      const statusRes = await TachyonShellMethods.getFuzzerStatus().catch(
        () => null,
      );
      if (statusRes?.success && statusRes.data?.running) {
        showToast(_('Strategy benchmark started'), 'success');
        (startBtn as HTMLButtonElement).disabled = false;
        isRunning = true;
        activeJobId = statusRes.data.job_id || null;
        lastRenderedCount = -1;
        lastRenderedFinishedAt = -1;
        lastRenderedError = '';
        pollEpoch++;
        isPolling = false;
        startPolling();
        return;
      }
      const errMsg = !res.success ? res.error : _('Unknown error');
      showToast(`${_('Failed to start benchmark')}: ${errMsg}`, 'error');
      (startBtn as HTMLButtonElement).disabled = false;
      startBtn.replaceChildren(
        renderZapIcon(14),
        document.createTextNode(' ' + _('Start Benchmark')),
      );
      startBtn.className = 'cbi-button cbi-button-action';
      progressContainer.style.display = 'none';
    }
  };

  const handleAiSynthesize = async () => {
    if (!isEngineAvailable()) {
      showToast(
        _('tachyon-core binary is not installed on the router'),
        'error',
      );
      return;
    }
    if (selectedTargetSet.has('custom')) {
      const parsedTargets = normalizeCustomTargetsInput(
        (customUrlInput as HTMLTextAreaElement).value,
      );
      if (!parsedTargets.ok) {
        showToast(parsedTargets.error, 'error');
        return;
      }
      customUrl = parsedTargets.normalized;
      (customUrlInput as HTMLTextAreaElement).value = parsedTargets.normalized;
    }
    const userPrompt = (aiPromptInput as HTMLInputElement).value.trim();
    (aiSynthesizeBtn as HTMLButtonElement).disabled = true;
    aiSynthesizeBtn.replaceChildren(
      renderHourglassIcon(14),
      document.createTextNode(' ' + _('Synthesizing...')),
    );

    const analysisBox = document.getElementById('tachyon-fuzzer-ai-analysis');
    const analysisText = document.getElementById(
      'tachyon-fuzzer-ai-analysis-text',
    );
    if (analysisBox) analysisBox.style.display = 'none';

    try {
      showToast(_('Synthesizing custom desync profiles...'), 'success');
      const res = await TachyonShellMethods.fuzzerAiSynthesize(
        selectedEngine,
        selectedTarget,
        customUrl,
        userPrompt,
      );

      if (res.success && res.data) {
        showToast(
          _('AI successfully synthesized custom strategies!'),
          'success',
        );

        if (analysisBox && analysisText && res.data.analysis) {
          analysisText.innerText = res.data.analysis;
          analysisBox.style.display = 'block';
        }

        // Switch to benchmark tab and start running
        activeTab = 'benchmark';
        updateTabVisibility();

        stoppedManually = false;
        (startBtn as HTMLButtonElement).disabled = true;
        startBtn.replaceChildren(
          renderCircleStopIcon(14),
          document.createTextNode(' ' + _('Stop Benchmark')),
        );
        startBtn.className = 'cbi-button cbi-button-reset';

        const startRes = await TachyonShellMethods.startFuzzer(
          selectedEngine,
          selectedTarget,
          customUrl,
          selectedRuleSection,
          res.data.custom_file,
          'ai_custom',
          selectedTimeout,
          resolveEffectiveDeviceProfile(
            selectedDeviceProfile,
            selectedLanDevices,
          ),
        );

        if (startRes.success) {
          isRunning = true;
          activeJobId = startRes.data?.job_id || null;
          lastRenderedCount = -1;
          lastRenderedFinishedAt = -1;
          lastRenderedError = '';
          pollEpoch++;
          isPolling = false;
          startPolling();
        }
      } else {
        const errMsg = !res.success ? res.error : _('AI synthesis failed');
        showToast(`${_('AI Synthesis Error')}: ${errMsg}`, 'error');
      }
    } catch {
      showToast(_('Failed to communicate with AI provider'), 'error');
    } finally {
      (aiSynthesizeBtn as HTMLButtonElement).disabled = false;
      aiSynthesizeBtn.replaceChildren(
        renderBrainIcon(14),
        document.createTextNode(' ' + _('Synthesize with AI')),
      );
    }
  };

  const handleApplySingle = async (item: Tachyon.FuzzerStrategyResult) => {
    if (options.onApplyStrategy) {
      await options.onApplyStrategy(item.engine, item.args, item);
      closeModal();
      return;
    }

    if (!selectedRuleSection && (ruleSelect as HTMLSelectElement).value) {
      selectedRuleSection = (ruleSelect as HTMLSelectElement).value;
    }
    if (selectedLanDevices.length > 0) {
      const payload = buildFuzzerApplyDevicePayload({
        args: item.args,
        selectedProfile: selectedDeviceProfile,
        selectedDevices: selectedLanDevices,
        target: selectedTarget,
        baseSectionId: selectedRuleSection,
        strategyName: item.name,
      });
      const devRes =
        await TachyonShellMethods.applyFuzzerDeviceStrategy(payload);
      if (devRes.success) {
        const targetLabel =
          devRes.data?.label || payload.device_label || selectedDeviceProfile;
        if (typeof ui?.addNotification === 'function') {
          ui.addNotification(
            _('Tachyon'),
            E(
              'p',
              {},
              devRes.data?.message ||
                `${_('Strategy applied successfully and service reloaded!')} (${item.name} -> ${targetLabel})`,
            ),
            'info',
          );
        } else {
          showToast(
            devRes.data?.message ||
              `${_('Applied')} "${item.name}" -> ${targetLabel}`,
            'success',
          );
        }
        closeModal();
        if (
          typeof window !== 'undefined' &&
          typeof window.location?.reload === 'function'
        ) {
          window.location.reload();
        }
      } else {
        const errMsg =
          !devRes.success && devRes.error ? `: ${devRes.error}` : '';
        showToast(`${_('Failed to apply strategy')}${errMsg}`, 'error');
      }
      return;
    }

    if (!selectedRuleSection) {
      showToast(
        _('Please select an applicable rule section to apply this strategy'),
        'error',
      );
      return;
    }

    const targetRule = normalizedRules.find(
      (r) => r.id === selectedRuleSection,
    );
    if (
      targetRule &&
      targetRule.action &&
      targetRule.action !== item.engine &&
      !dpiActions.includes(targetRule.action)
    ) {
      showToast(
        `${_('Cannot apply')} ${item.engine} ${_('strategy to section configured for')} ${targetRule.action}`,
        'error',
      );
      return;
    }

    const res = await TachyonShellMethods.applyFuzzerStrategy(
      item.engine,
      item.args,
      selectedRuleSection,
    );
    if (res.success) {
      const targetLabel = targetRule?.label || selectedRuleSection;
      if (typeof ui?.addNotification === 'function') {
        ui.addNotification(
          _('Tachyon'),
          E(
            'p',
            {},
            `${_('Strategy applied successfully and service reloaded!')} (${item.name} -> ${targetLabel})`,
          ),
          'info',
        );
      } else {
        showToast(
          `${_('Applied')} "${item.name}" -> ${targetLabel}`,
          'success',
        );
      }
      closeModal();
      if (
        typeof window !== 'undefined' &&
        typeof window.location?.reload === 'function'
      ) {
        window.location.reload();
      }
    } else {
      const errMsg = !res.success && res.error ? `: ${res.error}` : '';
      showToast(`${_('Failed to apply strategy')}${errMsg}`, 'error');
    }
  };

  const handleApplyBest = async () => {
    const best =
      currentState?.best_strategy ||
      currentState?.results?.find((r) => r.success);
    if (!best) {
      showToast(_('No working strategy to apply'), 'error');
      return;
    }
    await handleApplySingle(best);
  };

  // Initial Data Fetch: verify installed engines & custom patterns
  TachyonShellMethods.getFuzzerStrategies()
    .then((res) => {
      if (res.success && res.data?.available_engines) {
        const av = res.data.available_engines;
        availableEngines = {
          desync: Boolean(av.desync ?? true),
        };
        syncEngineAvailability();
        if (activeTab === 'patterns') renderPatternsTab();
        if (activeTab === 'custom') renderCustomTab();
      }
    })
    .catch(() => {});

  TachyonShellMethods.getFuzzerPatterns()
    .then((res) => {
      if (res.success && res.data?.patterns) {
        patternsConfig = {
          ...patternsConfig,
          ...res.data.patterns,
        };
      }
    })
    .catch(() => {});

  // Build Modal Tree
  modalContainer.append(
    tabBar,
    tabContentBenchmark,
    tabContentInspector,
    tabContentPatterns,
    tabContentCustom,
    tabContentAi,
    tabContentHistory,
    tabContentScoreboard,
  );

  if (options.nestedModal && typeof document !== 'undefined' && document.body) {
    const closeIconBtn = E(
      'button',
      {
        type: 'button',
        class: 'cbi-button cbi-button-neutral',
        'aria-label': _('Close'),
        style:
          'padding: 2px 10px; font-size: 16px; line-height: 1.2; cursor: pointer;',
      },
      '×',
    );
    closeIconBtn.addEventListener('click', () => closeModal());

    const dialogCard = E(
      'div',
      {
        role: 'dialog',
        'aria-label': _('Strategy Fuzzer & Auto-Tuner'),
        style:
          'max-width: 980px; width: 100%; background: var(--tachyon-bg-card, var(--background-color-high, #fff)); color: var(--tachyon-text-main, var(--text-color-high, inherit)); border-radius: 10px; padding: 18px 20px; border: 1px solid var(--tachyon-border-subtle, var(--border-color-medium, rgba(128,128,128,0.22))); box-shadow: 0 16px 40px rgba(0, 0, 0, 0.35); box-sizing: border-box; display: flex; flex-direction: column; gap: 12px;',
      },
      [
        E(
          'div',
          {
            style:
              'display: flex; justify-content: space-between; align-items: center; padding-bottom: 10px; border-bottom: 1px solid var(--tachyon-border-subtle, var(--border-color-medium, rgba(128,128,128,0.2)));',
          },
          [
            E(
              'h4',
              { style: 'margin: 0; font-size: 16px; font-weight: 600;' },
              _('Strategy Fuzzer & Auto-Tuner'),
            ),
            closeIconBtn,
          ],
        ),
        modalContainer,
      ],
    );
    dialogCard.setAttribute('aria-modal', 'true');

    nestedOverlayEl = E(
      'div',
      {
        class: 'tachyon-nested-fuzzer-overlay',
        style:
          'position: fixed; inset: 0; z-index: 10050; background: rgba(0, 0, 0, 0.62); display: flex; align-items: flex-start; justify-content: center; padding: 24px 16px; overflow-y: auto; box-sizing: border-box;',
      },
      [dialogCard],
    );

    nestedOverlayEl.addEventListener('click', (ev: Event) => {
      if (ev.target === nestedOverlayEl) {
        closeModal();
      }
    });

    onEscKey = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') {
        ev.preventDefault();
        ev.stopPropagation?.();
        closeModal();
      }
    };
    document.addEventListener('keydown', onEscKey);
    document.body.appendChild(nestedOverlayEl);
    setTimeout(() => closeIconBtn.focus?.(), 0);
    pollStatus();
  } else {
    pollStatus();
    ui.showModal(_('Strategy Fuzzer & Auto-Tuner'), modalContainer);
  }
}
