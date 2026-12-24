/* eslint-disable */
// @ts-nocheck
'use strict';
'require form';
'require uci';
'require baseclass';
'require fs';
'require network';
'require ui';
'require tools.widgets as widgets';
'require view.tachyon.main as main';
'require view.tachyon.local_devices as local_devices';
'require view.tachyon.dns_speed_test as dns_speed_test';

const UCI_PACKAGE = main.TACHYON_UCI_PACKAGE;

function _tr(ru, en) {
  const envLang =
    (typeof L !== 'undefined' && L.env && L.env.lang) ||
    (typeof window !== 'undefined' &&
      window.L &&
      window.L.env &&
      window.L.env.lang) ||
    '';
  const docLang = (
    (typeof document !== 'undefined' &&
      document.documentElement &&
      document.documentElement.lang) ||
    (typeof document !== 'undefined' &&
      document.querySelector('html')?.getAttribute('lang')) ||
    ''
  ).toLowerCase();
  const lang = (envLang || docLang).toLowerCase();
  const isRu =
    lang.startsWith('ru') ||
    (typeof _ === 'function' &&
      (_('Status') === 'Статус' ||
        _('Overview') === 'Обзор' ||
        _('Save') === 'Сохранить'));
  return isRu ? ru : en;
}

function isCoreDuration(value) {
  return /^(?=.*[1-9])([0-9]+(?:\.[0-9]+)?(?:ns|us|ms|s|m|h|d))+$/.test(value);
}

let cachedIpv6RuntimeInfo = null;
let ipv6RuntimeInfoPromise = null;

function fetchIpv6RuntimeInfo() {
  if (cachedIpv6RuntimeInfo) {
    return Promise.resolve(cachedIpv6RuntimeInfo);
  }
  if (ipv6RuntimeInfoPromise) {
    return ipv6RuntimeInfoPromise;
  }
  ipv6RuntimeInfoPromise = fs
    .exec('/usr/bin/tachyon', ['get_system_info'])
    .then((res) => {
      if (res && res.code === 0 && res.stdout) {
        try {
          cachedIpv6RuntimeInfo = JSON.parse(res.stdout);
          return cachedIpv6RuntimeInfo;
        } catch (_e) {
          // ignore invalid JSON
        }
      }
      return null;
    })
    .catch(() => null)
    .finally(() => {
      ipv6RuntimeInfoPromise = null;
    });
  return ipv6RuntimeInfoPromise;
}

function isSectionOptionMounted(section, section_id, key) {
  if (!section) return false;
  const opt =
    typeof section.getOption === 'function'
      ? section.getOption(key)
      : Array.isArray(section.children)
        ? section.children.find((c) => c && c.option === key)
        : null;
  if (!opt) return false;
  if (typeof opt.getUIElement === 'function') {
    try {
      const uiEl = opt.getUIElement(section_id);
      if (!uiEl) return false;
      const node = uiEl.node || uiEl;
      if (node && typeof node === 'object' && 'isConnected' in node) {
        return Boolean(node.isConnected);
      }
      return true;
    } catch (_e) {
      return false;
    }
  }
  if (typeof opt.cbid === 'function' && typeof document !== 'undefined') {
    const id = opt.cbid(section_id);
    const el = id ? document.getElementById(id) : null;
    return Boolean(el && el.isConnected);
  }
  return false;
}

function readSectionSetting(section, section_id, key, fallback) {
  if (
    section &&
    typeof section.formvalue === 'function' &&
    isSectionOptionMounted(section, section_id, key)
  ) {
    const formVal = section.formvalue(section_id, key);
    if (formVal !== undefined && formVal !== null && formVal !== '') {
      return String(formVal);
    }
  }
  const mapVal =
    section &&
    section.map &&
    section.map.data &&
    typeof section.map.data.get === 'function'
      ? section.map.data.get(UCI_PACKAGE, section_id, key)
      : undefined;
  if (mapVal !== undefined && mapVal !== null && mapVal !== '') {
    return String(mapVal);
  }
  const uciVal = uci.get(UCI_PACKAGE, section_id, key);
  if (uciVal !== undefined && uciVal !== null && uciVal !== '') {
    return String(uciVal);
  }
  return fallback;
}

function updateDnsIpv6OnlyWarningElement(el, value) {
  if (!el) return;
  el.style.display = value === 'ipv6_only' ? 'block' : 'none';
}

function normalizeIpv6ModeUi(value) {
  const m = String(value || '')
    .trim()
    .toLowerCase();
  if (
    m === 'off' ||
    m === 'ipv4_only' ||
    m === 'ipv4' ||
    m === 'disabled' ||
    m === 'none' ||
    m === 'false' ||
    m === '0'
  ) {
    return 'off';
  }
  if (
    m === 'dual_stack' ||
    m === 'ipv4_ipv6' ||
    m === 'on' ||
    m === 'full' ||
    m === 'true' ||
    m === '1'
  ) {
    return 'dual_stack';
  }
  if (m === 'tunnel_over_v4' || m === 'v6_over_v4') {
    return 'tunnel_over_v4';
  }
  return 'auto';
}

function renderIpv6SummaryBannerContent(box, section, section_id) {
  if (!box) return;
  const ipv6Mode = normalizeIpv6ModeUi(
    readSectionSetting(section, section_id, 'ipv6_mode', 'auto'),
  );
  const leakGuardRaw = readSectionSetting(
    section,
    section_id,
    'ipv6_leak_guard',
    '1',
  )
    .trim()
    .toLowerCase();
  const leakGuard = leakGuardRaw !== '0' && leakGuardRaw !== 'false';
  const fakeipRaw = readSectionSetting(
    section,
    section_id,
    'fakeip_enabled',
    '1',
  )
    .trim()
    .toLowerCase();
  const fakeipEnabled = fakeipRaw !== '0' && fakeipRaw !== 'false';
  const fakeip6Range = readSectionSetting(
    section,
    section_id,
    'fakeip_inet6_range',
    '2001:2::/48',
  );
  const dnsStrategy = readSectionSetting(
    section,
    section_id,
    'dns_strategy',
    'prefer_ipv4',
  );

  const modeLabels = {
    off: _tr(
      'Только IPv4 (без IPv6 на устройствах)',
      'IPv4 Only (no IPv6 on LAN devices)',
    ),
    auto: _tr(
      'IPv4 + IPv6: Авто (рекомендуется)',
      'IPv4 + IPv6: Auto (Recommended)',
    ),
    dual_stack: _tr(
      'IPv4 + IPv6: Двойной стек (Dual-Stack)',
      'IPv4 + IPv6: Full Dual-Stack',
    ),
    tunnel_over_v4: _tr(
      'IPv4 + IPv6: Через IPv4-туннель',
      'IPv4 + IPv6: Over IPv4 Tunnel',
    ),
  };

  while (box.firstChild) box.removeChild(box.firstChild);

  const pills = E('div', {
    style: 'display:flex;flex-wrap:wrap;gap:6px;align-items:center;width:100%;',
  });

  pills.appendChild(
    E(
      'span',
      {
        class:
          'tachyon-ipv6-status-pill ' +
          (ipv6Mode === 'off'
            ? 'tachyon-ipv6-status-pill'
            : 'tachyon-ipv6-status-pill--ok'),
      },
      `IPv6: ${modeLabels[ipv6Mode] || ipv6Mode}`,
    ),
  );

  pills.appendChild(
    E(
      'span',
      {
        class:
          'tachyon-ipv6-status-pill ' +
          (leakGuard
            ? 'tachyon-ipv6-status-pill--ok'
            : 'tachyon-ipv6-status-pill--warn'),
      },
      leakGuard
        ? _tr('Защита от утечек IPv6: Активна', 'IPv6 Leak Guard: Active')
        : _tr('Защита от утечек IPv6: Выкл', 'IPv6 Leak Guard: Off'),
    ),
  );

  pills.appendChild(
    E(
      'span',
      {
        class:
          'tachyon-ipv6-status-pill ' +
          (fakeipEnabled
            ? 'tachyon-ipv6-status-pill--ok'
            : 'tachyon-ipv6-status-pill'),
      },
      fakeipEnabled
        ? `FakeIP: IPv4 + IPv6 (${fakeip6Range})`
        : _tr('FakeIP: Выкл', 'FakeIP: Off'),
    ),
  );

  const info = cachedIpv6RuntimeInfo;
  const infoWan6Pd =
    info && Array.isArray(info.wan6_pd) && info.wan6_pd.length > 0
      ? String(info.wan6_pd[0] || '')
      : '';
  const infoWan6Label =
    (info && (info.wan6_prefix || infoWan6Pd || info.wan_ipv6)) || '';
  if (info && infoWan6Label) {
    const wanText =
      info.wan6_prefix || infoWan6Pd
        ? `WAN6 PD: ${info.wan6_prefix || infoWan6Pd}`
        : `WAN6: ${info.wan_ipv6}`;
    pills.appendChild(
      E(
        'span',
        { class: 'tachyon-ipv6-status-pill tachyon-ipv6-status-pill--ok' },
        wanText,
      ),
    );
  } else if (info) {
    pills.appendChild(
      E(
        'span',
        { class: 'tachyon-ipv6-status-pill' },
        _tr(
          'WAN6: не обнаружен (только IPv4)',
          'WAN6: not detected (IPv4 only)',
        ),
      ),
    );
  }

  box.appendChild(pills);

  if (ipv6Mode !== 'off' && dnsStrategy === 'ipv6_only') {
    box.appendChild(
      E(
        'div',
        {
          class: 'tachyon-ipv6-warning-banner',
          style: 'width:100%;margin-top:4px;',
        },
        _tr(
          'Внимание: в настройках DNS выбрана стратегия «Только DNS IPv6 (AAAA)». Сайты без AAAA-записей и ресурсы при отсутствии сквозного IPv6 перестанут открываться.',
          'Warning: DNS strategy is set to "IPv6 only (AAAA)". Destinations without AAAA records or end-to-end IPv6 will fail to open.',
        ),
      ),
    );
  } else if (ipv6Mode === 'off' && !leakGuard) {
    box.appendChild(
      E(
        'div',
        {
          class: 'tachyon-ipv6-warning-banner',
          style: 'width:100%;margin-top:4px;',
        },
        _tr(
          'В режиме «Только IPv4» устройства в LAN не получают IPv6 и работают строго по IPv4. Рекомендуется оставлять «Защиту от утечек IPv6» включённой.',
          'In IPv4 Only mode, LAN devices receive no IPv6 and work strictly over IPv4. Keeping IPv6 Leak Guard enabled is recommended.',
        ),
      ),
    );
  }
}

function refreshIpv6SummaryBanner(section, section_id) {
  if (typeof document === 'undefined') return;
  const boxes = document.querySelectorAll('[data-tachyon-ipv6-summary="1"]');
  boxes.forEach((box) => {
    renderIpv6SummaryBannerContent(box, section, section_id);
  });
}

function latencyTestUrlChoices() {
  return Array.isArray(main.LATENCY_TEST_URL_OPTIONS)
    ? main.LATENCY_TEST_URL_OPTIONS
    : [main.DEFAULT_LATENCY_TEST_URL || 'https://www.gstatic.com/generate_204'];
}

function validateLatencyTestUrl(value) {
  const validation = main.validateUrl(`${value || ''}`.trim());
  return validation.valid ? true : validation.message;
}

function renderFallbackCheckSvg(size = 12) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('width', String(size));
  svg.setAttribute('height', String(size));
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '2');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  path.setAttribute('d', 'M20 6 9 17l-5-5');
  svg.appendChild(path);
  return svg;
}

function renderFallbackXSvg(size = 12) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('width', String(size));
  svg.setAttribute('height', String(size));
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '2');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  path.setAttribute('d', 'M18 6 6 18M6 6l12 12');
  svg.appendChild(path);
  return svg;
}

function renderFallbackHourglassSvg(size = 12) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('width', String(size));
  svg.setAttribute('height', String(size));
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '2');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  path.setAttribute(
    'd',
    'M5 22h14M5 2h14M17 22v-4.172a2 2 0 0 0-.586-1.414L12 12l-4.414 4.414A2 2 0 0 0 7 17.828V22M7 2v4.172a2 2 0 0 0 .586 1.414L12 12l4.414-4.414A2 2 0 0 0 17 6.172V2',
  );
  svg.appendChild(path);
  return svg;
}

function disablePasswordAutofill(option) {
  if (!option || typeof option.renderWidget !== 'function') return;
  const origRenderWidget = option.renderWidget;
  const origFormvalue = option.formvalue;
  option.renderWidget = function (section_id, option_index, cfgvalue) {
    const initialValue =
      cfgvalue != null
        ? String(cfgvalue)
        : String(this.cfgvalue(section_id) || '');
    const node = origRenderWidget.call(
      this,
      section_id,
      option_index,
      initialValue,
    );
    const applyAttrs = function (el) {
      if (!el) return;
      const input = el.querySelector ? el.querySelector('input') || el : el;
      if (input && input.setAttribute) {
        // Switch from type="password" to type="text" with CSS disc masking
        // BEFORE the node enters the document so browser password managers
        // (Chrome, Yandex, Safari, Firefox) never autofill the router root
        // password on page load or after Save & Apply (map.reset()).
        input.setAttribute('type', 'text');
        try {
          input.type = 'text';
        } catch (_e) {}
        input.style.webkitTextSecurity = 'disc';
        input.style.textSecurity = 'disc';
        input.dataset.masked = '1';
        input.dataset.userEdited = '0';
        input.dataset.initialValue = initialValue;
        input.value = initialValue;
        input.readOnly = true;
        input.setAttribute('autocomplete', 'off');
        input.setAttribute('autocorrect', 'off');
        input.setAttribute('autocapitalize', 'off');
        input.setAttribute('spellcheck', 'false');
        input.setAttribute('data-form-type', 'other');
        input.setAttribute('data-lpignore', 'true');
        input.setAttribute('data-1p-ignore', 'true');
        input.setAttribute('data-bwignore', 'true');

        const unlockForUser = function () {
          input.readOnly = false;
        };
        const markUserEdited = function () {
          input.readOnly = false;
          input.dataset.userEdited = '1';
        };
        input.addEventListener('mousedown', unlockForUser);
        input.addEventListener('touchstart', unlockForUser, { passive: true });
        input.addEventListener('focus', unlockForUser);
        input.addEventListener('keydown', markUserEdited);
        input.addEventListener('paste', markUserEdited);
        input.addEventListener('drop', markUserEdited);
        input.addEventListener('cut', markUserEdited);
        input.addEventListener('input', function (ev) {
          if (
            input.dataset.userEdited !== '1' &&
            (!ev || !ev.inputType || ev.inputType === 'insertReplacementText')
          ) {
            input.value = input.dataset.initialValue || '';
            return;
          }
          input.dataset.userEdited = '1';
        });

        const revealBtn =
          el.querySelector && el.querySelector('button, .cbi-button');
        if (revealBtn && !revealBtn.dataset.tachyonMaskBound) {
          revealBtn.dataset.tachyonMaskBound = '1';
          revealBtn.addEventListener(
            'click',
            function (ev) {
              ev.preventDefault();
              ev.stopImmediatePropagation();
              const isMasked = input.dataset.masked !== '0';
              input.dataset.masked = isMasked ? '0' : '1';
              input.setAttribute('type', 'text');
              try {
                input.type = 'text';
              } catch (_e) {}
              input.style.webkitTextSecurity = isMasked ? 'none' : 'disc';
              input.style.textSecurity = isMasked ? 'none' : 'disc';
            },
            true,
          );
        }
      }
    };
    if (node instanceof Promise) {
      return node.then(function (res) {
        applyAttrs(res);
        return res;
      });
    }
    applyAttrs(node);
    return node;
  };
  if (typeof origFormvalue === 'function') {
    option.formvalue = function (section_id) {
      const val = origFormvalue.call(this, section_id);
      if (typeof document !== 'undefined') {
        const id = 'widget.' + this.cbid(section_id);
        const input = document.getElementById(id);
        if (input && input.dataset && input.dataset.userEdited !== '1') {
          return this.cfgvalue(section_id) || '';
        }
      }
      return val;
    };
  }
}

function isDownloadSectionAction(action, capabilities) {
  switch (action) {
    case 'connection':
    case 'proxy':
    case 'outbound':
    case 'vpn':
    case 'group':
    case 'fptn':
    case 'awg':
    case 'warp':
    case 'anytls':
    case 'snell':
    case 'mieru':
    case 'naive':
    case 'masque':
    case 'tewfai':
    case 'csqtt':
    case 'wdtt':
    case 'openvpn':
      return true;
    default:
      return false;
  }
}

function refreshDownloadSectionChoices(option, capabilities) {
  const sections = option.map?.data?.state?.values?.[UCI_PACKAGE] ?? {};

  option.keylist = [];
  option.vallist = [];

  for (const secName in sections) {
    const sec = sections[secName];
    if (
      sec['.type'] === 'section' &&
      sec.enabled !== '0' &&
      isDownloadSectionAction(sec.action, capabilities)
    ) {
      option.value(secName, sec.label || secName);
    }
  }
}

// Enabled sections with fail_policy=block, exactly as
// kill_switch.is_fail_closed_section() counts them: these force some global
// settings at runtime whatever is stored. A fail_policy left on a section that
// never proxies (bypass, block, dns, hosts) does not count.
function failClosedSectionNames() {
  return (uci.sections(UCI_PACKAGE, 'section') || [])
    .filter(function (s) {
      const enabled = `${s.enabled ?? ''}`.trim().toLowerCase() || '1';
      const action = `${s.action ?? ''}`.trim().toLowerCase();
      return (
        ['1', 'true', 'yes', 'on'].indexOf(enabled) >= 0 &&
        ['bypass', 'block', 'dns', 'hosts'].indexOf(action) < 0 &&
        `${s.fail_policy || ''}`.trim().toLowerCase() === 'block'
      );
    })
    .map(function (s) {
      return s.label || s['.name'];
    });
}

// Show a setting that Fail-Closed forces at runtime as its effective value,
// read-only, without touching the stored value.
function showForcedByFailClosed(option, effective, note) {
  const sections = failClosedSectionNames();
  if (sections.length === 0) return;
  option.readonly = true;
  option.cfgvalue = function () {
    return effective;
  };
  option.write = function () {};
  option.remove = function () {};
  option.description += ' ' + note.format(sections.join(', '));
}

// Ask before a change that would let Fail-Closed sections leak directly; on
// "no" the widget goes back to the stored value and nothing is saved.
function guardFailClosedChange(option, breaks, consequence) {
  const previous = option.onchange;
  option.onchange = function (ev, section_id, value) {
    const sections = failClosedSectionNames();
    if (
      sections.length > 0 &&
      breaks(value) &&
      typeof window !== 'undefined' &&
      !window.confirm(
        _(
          'Fail-Closed is set in sections: %s. %s Their traffic could then leave directly. Change it anyway?',
        ).format(sections.join(', '), consequence),
      )
    ) {
      const el = this.getUIElement(section_id);
      if (el) el.setValue(this.cfgvalue(section_id) ?? this.default);
      return;
    }
    if (previous) return previous.apply(this, [ev, section_id, value]);
  };
}

// A stored section that is no longer offered (deleted, disabled, or of an action
// that cannot carry the traffic) used to vanish from the list, and the select
// rendered the first offered section instead: the page said "VPN" while the
// runtime used the missing one and quarantined it. Keep the stored value as a
// visible, labelled entry and fail validation until a working section is chosen.
function keepMissingSectionChoice(option, stored) {
  if (!stored || option.keylist.indexOf(stored) >= 0) return false;
  option.value(
    stored,
    _tr(
      `${stored} — секция не найдена или выключена`,
      `${stored} — section not found or disabled`,
    ),
  );
  return true;
}

function missingSectionError(value) {
  return _tr(
    `Секция «${value}» не найдена или выключена — выберите другую`,
    `Section "${value}" is not found or disabled — choose another one`,
  );
}

function configureDownloadSectionOption(
  option,
  sectionOption,
  capabilities,
  flagOption = '',
) {
  option.default = '';
  option.optional = true;
  option.rmempty = true;
  option.retain = true;
  option.cfgvalue = function (section_id) {
    const val =
      `${uci.get(UCI_PACKAGE, section_id, sectionOption) || ''}`.trim();
    if (
      val &&
      Array.isArray(this.keylist) &&
      this.keylist.some((k) => `${k || ''}`.trim() === val)
    ) {
      return val;
    }
    const firstValid = Array.isArray(this.keylist)
      ? this.keylist.find((k) => `${k || ''}`.trim() !== '')
      : '';
    return val || `${firstValid || ''}`.trim();
  };
  option.load = function (section_id) {
    refreshDownloadSectionChoices(this, capabilities);
    const stored = this.cfgvalue(section_id);
    this.missingChoice = keepMissingSectionChoice(this, stored) ? stored : '';
    return stored;
  };
  option.write = function (section_id, value) {
    const normalized = value ? `${value}`.trim() : '';

    if (normalized) {
      uci.set(UCI_PACKAGE, section_id, sectionOption, normalized);
    } else {
      uci.unset(UCI_PACKAGE, section_id, sectionOption);
    }
  };
  option.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, sectionOption);
  };
  option.validate = function (section_id, value) {
    if (flagOption) {
      const flagOpt =
        typeof this.section?.getOption === 'function'
          ? this.section.getOption(flagOption)
          : null;
      const flagRaw =
        flagOpt && typeof flagOpt.formvalue === 'function'
          ? flagOpt.formvalue(section_id)
          : uci.get(UCI_PACKAGE, section_id, flagOption);
      const enabled = flagRaw === '1' || flagRaw === true;
      if (!enabled) return true;
    }
    const val = `${value || ''}`.trim();
    if (this.missingChoice && val === this.missingChoice) {
      return missingSectionError(val);
    }
    const firstValid = Array.isArray(this.keylist)
      ? `${this.keylist.find((k) => `${k || ''}`.trim() !== '') || ''}`.trim()
      : '';
    if (!firstValid) return true;
    if (
      !val &&
      this.form &&
      !this.form.querySelector?.(`[data-name="${sectionOption}"]`)
    ) {
      return true;
    }
    return val ? true : _('Select a section');
  };
}

function configureDefaultTunnelSectionOption(
  option,
  sectionOption,
  capabilities,
) {
  option.default = '';
  option.rmempty = true;
  option.cfgvalue = function (section_id) {
    return uci.get(UCI_PACKAGE, section_id, sectionOption) || '';
  };
  option.load = function (section_id) {
    const sections = this.map?.data?.state?.values?.[UCI_PACKAGE] ?? {};
    this.keylist = [''];
    this.vallist = [
      _tr(
        'Автоматически (первая активная секция)',
        'Auto (First available active section)',
      ),
    ];
    for (const secName in sections) {
      const sec = sections[secName];
      if (
        sec['.type'] === 'section' &&
        sec.enabled !== '0' &&
        isDownloadSectionAction(sec.action, capabilities)
      ) {
        this.value(secName, sec.label || secName);
      }
    }
    const stored = this.cfgvalue(section_id);
    this.missingChoice = keepMissingSectionChoice(this, stored) ? stored : '';
    return stored;
  };
  option.write = function (section_id, value) {
    const normalized = value ? `${value}`.trim() : '';
    if (normalized) {
      uci.set(UCI_PACKAGE, section_id, sectionOption, normalized);
    } else {
      uci.unset(UCI_PACKAGE, section_id, sectionOption);
    }
  };
  option.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, sectionOption);
  };
  option.validate = function (_section_id, value) {
    const normalized = value ? `${value}`.trim() : '';
    if (this.missingChoice && normalized === this.missingChoice) {
      return missingSectionError(normalized);
    }
    return true;
  };
}

function configureDownloadViaProxyFlag(option, sectionOption) {
  option.default = '0';
  option.rmempty = false;
  option.write = function (section_id, value) {
    const enabled = value === '1' || value === true;
    uci.set(UCI_PACKAGE, section_id, this.option, enabled ? '1' : '0');
    if (!enabled) {
      uci.unset(UCI_PACKAGE, section_id, sectionOption);
    }
  };
}

function optionListValues(option, section_id) {
  const formValue = option.formvalue(section_id);
  const value = formValue != null ? formValue : option.cfgvalue(section_id);
  return L.toArray(value)
    .map((item) => `${item || ''}`.trim())
    .filter(Boolean);
}

function configureDnsList(option, choices, defaultValue) {
  Object.entries(choices).forEach(([key, label]) => {
    option.value(key, _(label));
  });
  option.default = [defaultValue];
  option.rmempty = false;
  option.validate = function (_section_id, value) {
    const normalized = `${value || ''}`.trim();
    if (!normalized) {
      return optionListValues(option, _section_id).length > 0
        ? true
        : _('Add at least one DNS server');
    }
    const validation = main.validateDNS(normalized);
    return validation.valid ? true : validation.message;
  };
  const origRenderWidget = option.renderWidget;
  option.renderWidget = function (section_id, option_index, cfgvalue) {
    const node = origRenderWidget.call(
      this,
      section_id,
      option_index,
      cfgvalue,
    );
    if (
      typeof main !== 'undefined' &&
      main &&
      typeof main.attachSearchableCheckboxMultiSelect === 'function'
    ) {
      let uiEl = null;
      try {
        uiEl =
          typeof this.getUIElement === 'function'
            ? this.getUIElement(section_id)
            : null;
      } catch (_e) {}
      if (
        !uiEl &&
        typeof dom !== 'undefined' &&
        dom &&
        typeof dom.findClassInstance === 'function'
      ) {
        try {
          uiEl = dom.findClassInstance(node);
        } catch (_e) {}
      }
      const choiceList = Object.entries(choices || {}).map(
        ([value, label]) => ({
          value,
          label: _(label),
        }),
      );
      main.attachSearchableCheckboxMultiSelect(uiEl, node, {
        choices: choiceList,
        showChips: false,
        allowCustom: true,
        placeholder: this.placeholder,
        option: this,
        sectionId: section_id,
        validateItem: (val) => this.validate(section_id, val),
      });
    }
    if (this.speedTestController && node) {
      this.speedTestController.attachList(node, { alwaysEnabled: true });
    }
    return node;
  };
}

function configureDnsFailoverVisibility(
  option,
  dnsOption,
  bootstrapOption,
  fallbackOption,
) {
  option.depends('dns_server', '__tachyon_multiple_dns__');
  option.depends('bootstrap_dns_server', '__tachyon_multiple_dns__');
  option.retain = true;
  option.checkDepends = function (section_id) {
    if (
      optionListValues(dnsOption, section_id).length > 1 ||
      optionListValues(bootstrapOption, section_id).length > 1
    )
      return true;
    // Also show when explicit fallback servers are configured
    if (fallbackOption) {
      return optionListValues(fallbackOption, section_id).length > 0;
    }
    return false;
  };
}

function refreshOptionChoices(option, choices) {
  delete option.keylist;
  delete option.vallist;
  (choices || []).forEach((choice) => {
    if (typeof choice === 'object') {
      option.value(choice.value, choice.label);
    } else {
      option.value(choice);
    }
  });
}

function getDnsServerChoices(dnsType) {
  const servers =
    main.DNS_SERVERS_BY_PROTOCOL[dnsType] || main.DNS_SERVERS_BY_PROTOCOL.udp;
  return Object.entries(servers).map(([value, label]) => ({
    value,
    label: _(label),
  }));
}

function configureDnsDynamicList(option, getChoices, defaultValue) {
  option.default = [defaultValue];
  option.rmempty = false;
  option.validate = function (_section_id, value) {
    const normalized = `${value || ''}`.trim();
    if (!normalized) {
      return optionListValues(option, _section_id).length > 0
        ? true
        : _('Add at least one DNS server');
    }
    const validation = main.validateDNS(normalized);
    return validation.valid ? true : validation.message;
  };
  option.renderWidget = function (section_id, _option_index, cfgvalue) {
    const values = L.toArray(cfgvalue != null ? cfgvalue : this.default);
    const choices = getChoices(section_id, values);
    const labels = {};
    choices.forEach((choice) => {
      labels[choice.value] = choice.label;
    });
    refreshOptionChoices(this, choices);
    let choiceSignature = JSON.stringify(
      choices.map((choice) => [choice.value, choice.label]),
    );
    const widget = new ui.DynamicList(values, labels, {
      id: this.cbid(section_id),
      sort: this.keylist,
      optional: this.optional || this.rmempty,
      datatype: this.datatype,
      placeholder: this.placeholder,
      validate: L.bind(this.validate, this, section_id),
      disabled: this.readonly != null ? this.readonly : this.map.readonly,
    });
    const node = widget.render();
    let msHandle = null;
    const refreshChoices = () => {
      if (!node.isConnected) return false;
      const currentValues = widget.getValue();
      const currentChoices = getChoices(section_id, currentValues);
      const currentLabels = {};
      currentChoices.forEach((choice) => {
        currentLabels[choice.value] = choice.label;
      });
      const currentSignature = JSON.stringify(
        currentChoices.map((choice) => [choice.value, choice.label]),
      );
      if (currentSignature === choiceSignature) return;
      choiceSignature = currentSignature;
      refreshOptionChoices(this, currentChoices);
      widget.choices = currentLabels;
      widget.clearChoices();
      widget.addChoices(
        currentChoices.map((choice) => choice.value),
        currentLabels,
      );
      msHandle?.refreshChoices(currentChoices);
    };
    if (
      typeof main !== 'undefined' &&
      main &&
      typeof main.attachSearchableCheckboxMultiSelect === 'function'
    ) {
      msHandle = main.attachSearchableCheckboxMultiSelect(widget, node, {
        choices,
        showChips: false,
        allowCustom: true,
        placeholder: this.placeholder,
        option: this,
        sectionId: section_id,
        validateItem: (val) => this.validate(section_id, val),
        onBeforeOpen: refreshChoices,
      });
    }
    const refreshBeforeOpening = (event) => {
      if (
        event.target &&
        (event.target.closest('.add-item') ||
          event.target.closest('.tachyon-ms'))
      ) {
        refreshChoices();
      }
    };
    node.addEventListener('mousedown', refreshBeforeOpening, true);
    node.addEventListener('focusin', refreshBeforeOpening, true);
    if (!settingsDnsDynamicState.refreshers.has(section_id)) {
      settingsDnsDynamicState.refreshers.set(section_id, new Set());
    }
    settingsDnsDynamicState.refreshers.get(section_id).add(refreshChoices);
    settingsDnsDynamicState.widget = widget;
    settingsDnsDynamicState.option = this;
    if (this.speedTestController) this.speedTestController.attachList(node);
    return node;
  };
}

const settingsDnsDynamicState = {
  dnsType: null,
  widget: null,
  option: null,
  refreshers: new Map(),
};

function getDefaultDnsServers(dnsType) {
  const servers =
    main.DNS_SERVERS_BY_PROTOCOL[dnsType] || main.DNS_SERVERS_BY_PROTOCOL.udp;
  const keys = Object.keys(servers);
  return keys.length > 0 ? [keys[0]] : ['77.88.8.8'];
}

function configureDnsDuration(
  option,
  defaultValue,
  dnsOption,
  bootstrapOption,
  fallbackOption,
) {
  option.default = defaultValue;
  option.rmempty = false;
  option.validate = function (_section_id, value) {
    const normalized = `${value || ''}`.trim();
    if (!normalized || !isCoreDuration(normalized)) {
      return _('Use duration format like 10s, 1m or 2m30s');
    }
    return true;
  };
  configureDnsFailoverVisibility(
    option,
    dnsOption,
    bootstrapOption,
    fallbackOption,
  );
}

function createWatchdogStatusWidget() {
  const wrapper = E('div', {
    id: 'tachyon-watchdog-status-widget',
    style:
      'display:flex;align-items:center;gap:12px;padding:4px 0;flex-wrap:wrap;',
  });

  const indicator = E('span', {
    style: 'display:inline-flex;align-items:center;gap:6px;',
  });

  const dot = E('span', {
    id: 'tachyon-watchdog-status-dot',
    style:
      'display:inline-block;width:10px;height:10px;border-radius:50%;background:#aaa;flex-shrink:0;',
  });

  const statusText = E('span', { id: 'tachyon-watchdog-status-text' });
  statusText.textContent = _('Checking\u2026');

  indicator.appendChild(dot);
  indicator.appendChild(statusText);

  const btnStart = E('button', {
    class: 'btn cbi-button cbi-button-action',
    type: 'button',
    style: 'display:none;',
  });
  btnStart.textContent = _('Start');

  const btnStop = E('button', {
    class: 'btn cbi-button cbi-button-negative',
    type: 'button',
    style: 'display:none;',
  });
  btnStop.textContent = _('Stop');

  const msgEl = E('span', {
    style: 'font-size:12px;color:var(--text-color-medium,#888);',
  });

  const metaEl = E('div', {
    style:
      'width:100%;font-size:12px;color:var(--text-color-medium,#888);margin-top:2px;',
  });

  const bypassBanner = E('div', {
    style:
      'width:100%;font-size:12px;padding:6px 8px;border-radius:4px;border:1px solid #d97706;display:none;',
  });

  const btnResetBackoff = E('button', {
    class: 'btn cbi-button cbi-button-neutral',
    type: 'button',
    style: 'display:none;',
  });
  btnResetBackoff.textContent = _('Reset backoff');

  function applyWdStatus(running, payload) {
    if (running) {
      dot.style.background = 'var(--success, #4caf50)';
      statusText.textContent = _('Running');
      btnStart.style.display = 'none';
      btnStop.style.display = '';
      btnStop.disabled = false;
    } else {
      dot.style.background = 'var(--danger, #f44336)';
      statusText.textContent = _('Stopped');
      btnStart.style.display = '';
      btnStart.disabled = false;
      btnStop.style.display = 'none';
    }
    if (payload && typeof payload === 'object') {
      const mode = payload.self_heal_mode || 'safe_auto';
      const lastAction = payload.last_action || '-';
      const restarts = Number(payload.restarts_10m || 0);
      const backoffs = Array.isArray(payload.active_backoffs)
        ? payload.active_backoffs.length
        : 0;
      metaEl.textContent =
        _('Mode') +
        ': ' +
        mode +
        ' | ' +
        _('Last action') +
        ': ' +
        lastAction +
        ' | ' +
        _('Restarts (10m)') +
        ': ' +
        restarts +
        (backoffs > 0 ? ' | ' + _('Backoffs') + ': ' + backoffs : '');
      btnResetBackoff.style.display = backoffs > 0 ? '' : 'none';
      btnResetBackoff.disabled = false;
      if (payload.emergency_bypass_active) {
        bypassBanner.style.display = '';
        bypassBanner.textContent =
          _('Emergency direct bypass active') +
          (payload.emergency_bypass_reason
            ? ': ' + payload.emergency_bypass_reason
            : '');
      } else {
        bypassBanner.style.display = 'none';
      }
    }
  }

  let wdInFlight = false;
  let wdHasMounted = false;
  let wdLoadedOnce = false;
  let wdVisible = typeof IntersectionObserver === 'undefined';

  function refreshWdStatus(force) {
    if (wdInFlight) return Promise.resolve();
    if (!force && (!wrapper.isConnected || !wdVisible || document.hidden)) {
      return Promise.resolve();
    }
    wdInFlight = true;
    wdLoadedOnce = true;
    return fs
      .exec('/usr/bin/tachyon', ['watchdog', 'status'])
      .then(function (res) {
        const out = ((res && res.stdout) || '').trim();
        try {
          const data = JSON.parse(out);
          applyWdStatus(Boolean(data.running), data);
        } catch (e) {
          applyWdStatus(out.indexOf('running') === 0, null);
        }
      })
      .catch(function () {
        dot.style.background = 'var(--text3, #aaa)';
        statusText.textContent = _('Unknown');
      })
      .finally(function () {
        wdInFlight = false;
      });
  }

  btnStart.addEventListener('click', function () {
    btnStart.disabled = true;
    msgEl.textContent = _('Starting\u2026');
    fs.exec('/usr/bin/tachyon', ['watchdog_start'])
      .then(function () {
        msgEl.textContent = '';
        return refreshWdStatus(true);
      })
      .catch(function () {
        msgEl.textContent = _('Failed to start watchdog');
        btnStart.disabled = false;
      });
  });

  btnStop.addEventListener('click', function () {
    btnStop.disabled = true;
    msgEl.textContent = _('Stopping\u2026');
    fs.exec('/usr/bin/tachyon', ['watchdog_stop'])
      .then(function () {
        msgEl.textContent = '';
        return refreshWdStatus(true);
      })
      .catch(function () {
        msgEl.textContent = _('Failed to stop watchdog');
        btnStop.disabled = false;
      });
  });

  btnResetBackoff.addEventListener('click', function () {
    btnResetBackoff.disabled = true;
    msgEl.textContent = _('Resetting\u2026');
    fs.exec('/usr/bin/tachyon', ['watchdog', 'reset_backoff'])
      .then(function () {
        msgEl.textContent = '';
        return refreshWdStatus(true);
      })
      .catch(function () {
        msgEl.textContent = _('Failed to reset backoff');
        btnResetBackoff.disabled = false;
      });
  });

  wrapper.appendChild(indicator);
  wrapper.appendChild(btnStart);
  wrapper.appendChild(btnStop);
  wrapper.appendChild(btnResetBackoff);
  wrapper.appendChild(msgEl);
  wrapper.appendChild(metaEl);
  wrapper.appendChild(bypassBanner);

  let wdVisibilityObserver = null;
  if (typeof IntersectionObserver !== 'undefined') {
    wdVisibilityObserver = new IntersectionObserver(function (entries) {
      wdVisible = entries.some((e) => e.isIntersecting);
      if (wdVisible && !wdLoadedOnce) {
        refreshWdStatus(true);
      }
    });
    wdVisibilityObserver.observe(wrapper);
  } else {
    refreshWdStatus(true);
  }

  const wdTimer = setInterval(function () {
    if (wrapper.isConnected) {
      wdHasMounted = true;
    } else if (wdHasMounted) {
      clearInterval(wdTimer);
      if (wdVisibilityObserver) wdVisibilityObserver.disconnect();
      return;
    }
    refreshWdStatus(false);
  }, 10000);

  return wrapper;
}

function createResetSettingsWidget() {
  const wrapper = E('div', {
    id: 'tachyon-reset-settings-widget',
    style:
      'display:flex;align-items:center;gap:12px;padding:4px 0;flex-wrap:wrap;',
  });

  const btnReset = E('button', {
    class: 'btn cbi-button cbi-button-negative',
    type: 'button',
  });
  btnReset.textContent = _('Reset Settings');

  const msgEl = E('span', {
    style: 'font-size:12px;color:var(--text-color-medium,#888);',
  });

  function performReset() {
    if (btnReset.disabled) return;
    btnReset.disabled = true;
    msgEl.textContent = _('Resetting\u2026');
    fs.exec('/usr/bin/tachyon', ['reset_settings'])
      .then(function (res) {
        let success = false;
        try {
          const raw = String((res && res.stdout) || '').trim();
          const jsonLines = raw
            .split(/\r?\n/)
            .map(function (line) {
              return line.trim();
            })
            .filter(function (line) {
              return line.startsWith('{') && line.endsWith('}');
            });
          const payload = JSON.parse(
            jsonLines[jsonLines.length - 1] || raw || '',
          );
          success = Boolean(payload && payload.success !== false);
        } catch (e) {
          success = false;
        }
        if (!success) throw new Error('reset failed');
        msgEl.textContent = '';
        ui.addNotification(
          null,
          E(
            'p',
            {},
            _('Settings have been reset to defaults. The page will reload.'),
          ),
          'info',
        );
        setTimeout(function () {
          location.reload();
        }, 1500);
      })
      .catch(function () {
        msgEl.textContent = _('Failed to reset settings');
        btnReset.disabled = false;
      });
  }

  btnReset.addEventListener('click', function () {
    ui.showModal(
      _('Reset Settings'),
      [
        E(
          'p',
          {},
          _(
            'This will erase all Tachyon settings and restore the factory defaults. The service will restart. This action cannot be undone.',
          ),
        ),
        E('div', { class: 'button-row' }, [
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-neutral',
              type: 'button',
              click: function () {
                ui.hideModal();
              },
            },
            _('Cancel'),
          ),
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-negative',
              type: 'button',
              click: function () {
                ui.hideModal();
                performReset();
              },
            },
            _('Reset'),
          ),
        ]),
      ],
      'cbi-modal',
    );
  });

  wrapper.appendChild(btnReset);
  wrapper.appendChild(msgEl);

  return wrapper;
}

function createSnapshotsWidget() {
  const wrapper = E('div', {
    id: 'tachyon-snapshots-widget',
    class: 'tachyon-snapshots-widget',
  });

  const btnSave = E('button', {
    class: 'btn cbi-button cbi-button-positive',
    type: 'button',
  });
  btnSave.textContent = _('Save Snapshot');

  const btnImport = E('button', {
    class: 'btn cbi-button cbi-button-action',
    type: 'button',
  });
  btnImport.textContent = _('Import Profile');

  const btnCopyCode = E('button', {
    class: 'btn cbi-button cbi-button-action',
    type: 'button',
  });
  btnCopyCode.textContent = _('Copy Transfer Code');

  const btnPasteCode = E('button', {
    class: 'btn cbi-button cbi-button-neutral',
    type: 'button',
  });
  btnPasteCode.textContent = _('Paste Transfer Code');

  const listEl = E('div', {
    class: 'tachyon-snapshots-list tachyon-snapshots-list--empty',
  });

  function formatStamp(stamp, createdAtUnix) {
    return main.formatSnapshotStamp(stamp, createdAtUnix);
  }

  function formatSize(size) {
    if (size == null) return '';
    if (size >= 1048576) return (size / 1048576).toFixed(1) + ' ' + _('MB');
    if (size >= 1024) return Math.round(size / 1024) + ' ' + _('KB');
    return size + ' ' + _('B');
  }

  function execSnapshotJson(args) {
    return fs.exec('/usr/bin/tachyon', args).then(function (res) {
      let parsed = null;
      try {
        const stdout = ((res && res.stdout) || '').trim();
        const match = stdout.match(/\{[\s\S]*\}/);
        parsed = JSON.parse(match ? match[0] : stdout);
      } catch (e) {
        parsed = null;
      }
      if (!parsed || parsed.success === false) {
        throw new Error((parsed && parsed.message) || 'command failed');
      }
      return parsed;
    });
  }

  function execSnapshot(args) {
    return execSnapshotJson(args).then(function () {});
  }

  function isTemplatePayloadText(rawText: string): boolean {
    const trimmed = (rawText || '').trim();
    if (!trimmed.startsWith('{')) return false;
    try {
      const obj = JSON.parse(trimmed);
      const prof = obj && obj.profile ? obj.profile : obj;
      return Boolean(
        prof && (prof.template === true || prof.scope === 'template'),
      );
    } catch (_e) {
      return false;
    }
  }

  function notifySectionsNeedingProxy(res: any) {
    const sections =
      res && Array.isArray(res.sections_needing_proxy)
        ? res.sections_needing_proxy.filter(
            (s: any) => typeof s === 'string' && s.trim() !== '',
          )
        : [];
    if (sections.length === 0) return;
    ui.addNotification(
      null,
      E('div', {}, [
        E(
          'p',
          { style: 'font-weight:600;margin-bottom:4px;' },
          _tr(
            'Для следующих proxy-секций нужно выбрать узел или добавить подписку:',
            'Select a node or add a subscription for the following proxy sections:',
          ),
        ),
        E('p', { style: 'margin:0;' }, sections.join(', ')),
      ]),
      'warning',
    );
  }

  function showDiffModal(snap) {
    execSnapshotJson(['snapshot_diff', snap.file])
      .then(function (data) {
        const diffPre = E(
          'pre',
          {
            style:
              'max-height:320px;overflow:auto;padding:10px;border-radius:6px;border:1px solid var(--border);background:var(--bg);font-family:var(--mono);font-size:12px;white-space:pre-wrap;margin:8px 0;',
          },
          data.has_changes
            ? data.diff || ''
            : _('No differences with active configuration (secrets masked).'),
        );

        ui.showModal(
          _('Snapshot Diff') + ': ' + (snap.name || ''),
          [
            E(
              'p',
              {
                style: 'font-size:12px;color:var(--text-color-medium,#888);',
              },
              _('Secrets and credentials are masked as ***. Added lines (+):') +
                ' ' +
                String(data.added_count || 0) +
                ' · ' +
                _('Removed lines (-):') +
                ' ' +
                String(data.removed_count || 0),
            ),
            diffPre,
            E('div', { class: 'button-row' }, [
              E(
                'button',
                {
                  class: 'btn cbi-button cbi-button-neutral',
                  type: 'button',
                  click: function () {
                    ui.hideModal();
                  },
                },
                _('Close'),
              ),
              E(
                'button',
                {
                  class: 'btn cbi-button cbi-button-negative',
                  type: 'button',
                  click: function () {
                    ui.hideModal();
                    performRestore(snap.file);
                  },
                },
                _('Restore'),
              ),
            ]),
          ],
          'cbi-modal',
        );
      })
      .catch(function () {
        ui.addNotification(
          null,
          E('p', {}, _('Failed to compare snapshot')),
          'error',
        );
      });
  }

  function readExportFileChunked() {
    let acc = '';
    const step = 32768;
    function nextChunk(offset: number): Promise<any> {
      return execSnapshotJson([
        'snapshot_export',
        'read-chunk:' + String(offset) + ':' + String(step),
      ]).then(function (res: any) {
        const piece = typeof res.chunk === 'string' ? res.chunk : '';
        acc += piece;
        if (res.eof || !piece) {
          const parsed = JSON.parse(acc.trim());
          const prof = parsed && parsed.profile ? parsed.profile : parsed;
          if (!prof || prof.format !== 'tachyon-profile-v1') {
            throw new Error('invalid_export_profile');
          }
          return { success: true, profile: prof };
        }
        return nextChunk(offset + piece.length);
      });
    }
    return nextChunk(0);
  }

  function readExportFallbackFile(err: any) {
    return fs
      .read('/tmp/tachyon-snapshot-export.json')
      .catch(function () {
        return fs.read('/var/run/tachyon/ui-state/snapshot-export.json');
      })
      .catch(function () {
        return typeof (fs as any).read_direct === 'function'
          ? (fs as any).read_direct('/tmp/tachyon-snapshot-export.json', 'text')
          : Promise.reject(err);
      })
      .then(function (raw) {
        const parsed =
          raw && typeof raw === 'object'
            ? raw
            : JSON.parse(String(raw || '').trim());
        const prof = parsed && parsed.profile ? parsed.profile : parsed;
        if (!prof || prof.format !== 'tachyon-profile-v1') {
          throw err;
        }
        return { success: true, profile: prof };
      })
      .catch(function () {
        return readExportFileChunked();
      });
  }

  function performExport(snap) {
    execSnapshotJson(['snapshot_export', snap.file])
      .then(function (data) {
        if (
          data &&
          (data.chunked_export || (data.profile && data.profile.chunked_export))
        ) {
          return readExportFallbackFile(new Error('chunked_export'));
        }
        return data;
      })
      .catch(function (err) {
        return readExportFallbackFile(err);
      })
      .then(function (data) {
        const payload = JSON.stringify(data.profile || data, null, 2);
        const blob = new Blob([payload], { type: 'application/json' });
        const url = URL.createObjectURL(blob);
        const a = document.createElement('a');
        a.href = url;
        a.download =
          (snap.name || 'tachyon') +
          (snap.stamp ? '-' + snap.stamp : '') +
          '.tachyon-profile.json';
        document.body.appendChild(a);
        a.click();
        document.body.removeChild(a);
        URL.revokeObjectURL(url);
      })
      .catch(function () {
        ui.addNotification(
          null,
          E('p', {}, _('Failed to export snapshot')),
          'error',
        );
      });
  }

  function performRestore(file) {
    execSnapshot(['snapshot_restore', file])
      .then(function () {
        ui.addNotification(
          null,
          E(
            'p',
            {},
            _(
              'Snapshot restored. The service restarts and the page will reload.',
            ),
          ),
          'info',
        );
        setTimeout(function () {
          location.reload();
        }, 2500);
      })
      .catch(function () {
        ui.addNotification(
          null,
          E('p', {}, _('Failed to restore snapshot')),
          'error',
        );
        loadSnapshots();
      });
  }

  function performDelete(file) {
    execSnapshot(['snapshot_delete', file])
      .then(function () {
        loadSnapshots();
      })
      .catch(function () {
        ui.addNotification(
          null,
          E('p', {}, _('Failed to delete snapshot')),
          'error',
        );
      });
  }

  function loadSnapshots() {
    listEl.innerHTML = '';
    listEl.className = 'tachyon-snapshots-list tachyon-snapshots-list--empty';
    fs.exec('/usr/bin/tachyon', ['snapshot_list'])
      .then(function (res) {
        let snapshots = [];
        try {
          snapshots = (
            JSON.parse((res && res.stdout) || '').snapshots || []
          ).slice(0, 10);
        } catch (e) {
          snapshots = [];
        }
        if (snapshots.length === 0) {
          listEl.appendChild(
            E(
              'span',
              {
                class: 'tachyon-snapshots-hint',
              },
              _('No snapshots yet'),
            ),
          );
          return;
        }
        listEl.className = 'tachyon-snapshots-list';
        snapshots.forEach(function (snap) {
          const snapName = String(snap.name || '');
          const isHexId = /^[0-9a-f]{8}$/.test(snapName);
          const row = E('div', {
            class: 'tachyon-snapshot-row',
          });
          row.appendChild(
            E(
              'span',
              {
                class:
                  'tachyon-snapshot-name' +
                  (isHexId ? ' tachyon-snapshot-name--id' : ''),
                title: snapName,
              },
              snapName,
            ),
          );
          row.appendChild(
            E(
              'span',
              {
                class: 'tachyon-snapshot-meta',
              },
              formatStamp(snap.stamp, snap.created_at) +
                (snap.size != null ? ' \u00b7 ' + formatSize(snap.size) : ''),
            ),
          );

          const badgesWrap = E('div', {
            class: 'tachyon-snapshot-badges',
          });
          const components = Array.isArray(snap.components)
            ? snap.components
            : [];
          components.forEach(function (comp: any) {
            if (!comp || typeof comp !== 'object') return;
            const cName = String(comp.name || '').trim();
            const cVer = String(comp.version || '').trim();
            if (!cName || !cVer) return;
            const isPrimary =
              String(comp.id || '').toLowerCase() === 'tachyon' ||
              cName.toLowerCase() === 'tachyon';
            badgesWrap.appendChild(
              E(
                'span',
                {
                  class:
                    'tachyon-snapshot-badge' +
                    (isPrimary ? ' tachyon-snapshot-badge--primary' : ''),
                },
                cName + ' ' + cVer,
              ),
            );
          });
          row.appendChild(badgesWrap);

          const actionsWrap = E('div', {
            class: 'tachyon-snapshot-actions',
          });
          actionsWrap.appendChild(
            E(
              'button',
              {
                class: 'btn cbi-button cbi-button-neutral',
                type: 'button',
                click: function () {
                  showDiffModal(snap);
                },
              },
              _('Diff'),
            ),
          );
          actionsWrap.appendChild(
            E(
              'button',
              {
                class: 'btn cbi-button cbi-button-neutral',
                type: 'button',
                click: function () {
                  performExport(snap);
                },
              },
              _('Export'),
            ),
          );
          actionsWrap.appendChild(
            E(
              'button',
              {
                class: 'btn cbi-button cbi-button-action',
                type: 'button',
                click: function () {
                  ui.showModal(
                    _('Restore Snapshot'),
                    [
                      E(
                        'p',
                        {},
                        _(
                          'This will replace the current Tachyon settings with the snapshot',
                        ) +
                          ': \u201c' +
                          snapName +
                          '\u201d. The service will restart.',
                      ),
                      E('div', { class: 'button-row' }, [
                        E(
                          'button',
                          {
                            class: 'btn cbi-button cbi-button-neutral',
                            type: 'button',
                            click: function () {
                              ui.hideModal();
                            },
                          },
                          _('Cancel'),
                        ),
                        E(
                          'button',
                          {
                            class: 'btn cbi-button cbi-button-negative',
                            type: 'button',
                            click: function () {
                              ui.hideModal();
                              performRestore(snap.file);
                            },
                          },
                          _('Restore'),
                        ),
                      ]),
                    ],
                    'cbi-modal',
                  );
                },
              },
              _('Restore'),
            ),
          );
          actionsWrap.appendChild(
            E(
              'button',
              {
                class: 'btn cbi-button cbi-button-negative',
                type: 'button',
                click: function () {
                  ui.showModal(
                    _('Delete Snapshot'),
                    [
                      E(
                        'p',
                        {},
                        _('Delete the snapshot') +
                          ': \u201c' +
                          snapName +
                          '\u201d?',
                      ),
                      E('div', { class: 'button-row' }, [
                        E(
                          'button',
                          {
                            class: 'btn cbi-button cbi-button-neutral',
                            type: 'button',
                            click: function () {
                              ui.hideModal();
                            },
                          },
                          _('Cancel'),
                        ),
                        E(
                          'button',
                          {
                            class: 'btn cbi-button cbi-button-negative',
                            type: 'button',
                            click: function () {
                              ui.hideModal();
                              performDelete(snap.file);
                            },
                          },
                          _('Delete'),
                        ),
                      ]),
                    ],
                    'cbi-modal',
                  );
                },
              },
              _('Delete'),
            ),
          );
          row.appendChild(actionsWrap);
          listEl.appendChild(row);
        });
      })
      .catch(function () {
        listEl.className =
          'tachyon-snapshots-list tachyon-snapshots-list--empty';
        listEl.appendChild(
          E(
            'span',
            {
              class: 'tachyon-snapshots-hint',
            },
            _('Failed to load snapshots'),
          ),
        );
      });
  }

  btnSave.addEventListener('click', function () {
    const input = E('input', {
      type: 'text',
      class: 'cbi-input-text',
      style: 'width:100%;',
      maxlength: 64,
    }) as HTMLInputElement;
    input.placeholder = _('Snapshot name (optional)');

    function submitSaveSnapshot() {
      const name = (input.value || '').trim();
      ui.hideModal();
      execSnapshot(['snapshot_save', name])
        .then(function () {
          loadSnapshots();
        })
        .catch(function (err: any) {
          ui.addNotification(
            null,
            E(
              'p',
              {},
              _('Failed to save snapshot') +
                (err && err.message ? ': ' + err.message : ''),
            ),
            'error',
          );
        });
    }

    input.addEventListener('keydown', function (ev: KeyboardEvent) {
      if (ev.key === 'Enter') {
        ev.preventDefault();
        submitSaveSnapshot();
      }
    });

    ui.showModal(
      _('Save Snapshot'),
      [
        E(
          'p',
          {},
          _(
            'Enter a snapshot name or leave the field empty to assign a unique random ID automatically.',
          ),
        ),
        input,
        E('div', { class: 'button-row' }, [
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-neutral',
              type: 'button',
              click: function () {
                ui.hideModal();
              },
            },
            _('Cancel'),
          ),
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-positive',
              type: 'button',
              click: submitSaveSnapshot,
            },
            _('Save'),
          ),
        ]),
      ],
      'cbi-modal',
    );
    setTimeout(function () {
      try {
        input.focus();
      } catch (_e) {
        // ignore focus errors
      }
    }, 30);
  });

  btnImport.addEventListener('click', function () {
    let loadedFileText = '';
    let preserveTouched = false;
    const preserveCheckbox = E('input', {
      type: 'checkbox',
      style: 'margin:0;',
    }) as HTMLInputElement;
    preserveCheckbox.addEventListener('change', function () {
      preserveTouched = true;
    });
    const textarea = E('textarea', {
      class: 'cbi-input-textarea',
      style:
        'width:100%;min-height:140px;font-family:var(--mono);font-size:12px;',
      placeholder: '{"format": "tachyon-profile-v1", ...}',
    });
    textarea.addEventListener('input', function () {
      loadedFileText = '';
      if (!preserveTouched && isTemplatePayloadText(textarea.value)) {
        preserveCheckbox.checked = true;
      }
    });
    const fileInput = E('input', {
      type: 'file',
      accept: '.json,application/json',
      style: 'margin-bottom:8px;',
    });
    fileInput.addEventListener('change', function () {
      const f = fileInput.files && fileInput.files[0];
      if (!f) return;
      const reader = new FileReader();
      reader.onload = function (ev) {
        const text = String((ev && ev.target && ev.target.result) || '');
        loadedFileText = text;
        if (!preserveTouched && isTemplatePayloadText(text)) {
          preserveCheckbox.checked = true;
        }
        textarea.value =
          text.length > 65536
            ? text.slice(0, 4096) +
              '\n... (' +
              Math.round(text.length / 1024) +
              ' KB)'
            : text;
      };
      reader.readAsText(f);
    });

    function bytesToBase64(bytes: Uint8Array) {
      let binary = '';
      for (let i = 0; i < bytes.length; i++) {
        binary += String.fromCharCode(bytes[i]);
      }
      return btoa(binary);
    }

    function uploadImportChunks(
      rawText: string,
      tmpImportPath: string,
      preservePrefix: string,
    ) {
      const bytes =
        typeof TextEncoder !== 'undefined'
          ? new TextEncoder().encode(rawText)
          : new Uint8Array(
              Array.from(unescape(encodeURIComponent(rawText))).map((ch) =>
                ch.charCodeAt(0),
              ),
            );
      const chunkByteSize = 24576; // Multiple of 3 bytes -> 32768 base64 chars
      return execSnapshot(['snapshot_import', 'chunk-init'])
        .then(function () {
          let chain: Promise<any> = Promise.resolve();
          for (let offset = 0; offset < bytes.length; offset += chunkByteSize) {
            const slice = bytes.subarray(
              offset,
              Math.min(bytes.length, offset + chunkByteSize),
            );
            const b64 = bytesToBase64(slice);
            chain = chain.then(function () {
              return execSnapshot(['snapshot_import', 'chunk-append:' + b64]);
            });
          }
          return chain;
        })
        .then(function () {
          return execSnapshotJson([
            'snapshot_import',
            preservePrefix + tmpImportPath,
          ]);
        });
    }

    ui.showModal(
      _('Import Snapshot Profile'),
      [
        E(
          'p',
          {},
          _(
            'Select an exported .tachyon-profile.json file or paste its JSON contents below.',
          ),
        ),
        fileInput,
        textarea,
        E(
          'label',
          {
            style:
              'display:flex;align-items:center;gap:8px;cursor:pointer;font-size:13px;margin:8px 0;',
          },
          [
            preserveCheckbox,
            E(
              'span',
              {},
              _tr(
                'Сохранить текущие подписки и узлы',
                'Preserve current subscriptions and nodes',
              ),
            ),
          ],
        ),
        E('div', { class: 'button-row' }, [
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-neutral',
              type: 'button',
              click: function () {
                ui.hideModal();
              },
            },
            _('Cancel'),
          ),
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-positive',
              type: 'button',
              click: function () {
                const raw = (loadedFileText || textarea.value || '').trim();
                if (!raw) return;
                const preservePrefix = preserveCheckbox.checked
                  ? 'preserve:'
                  : 'no-preserve:';
                ui.hideModal();
                const tmpImportPath = '/tmp/tachyon-snapshot-import.json';
                const buildSlimPayload = function (text: string) {
                  try {
                    const obj = JSON.parse(text);
                    const prof = obj && obj.profile ? obj.profile : obj;
                    if (
                      prof &&
                      prof.format === 'tachyon-profile-v1' &&
                      typeof prof.config_text === 'string' &&
                      prof.config_text.trim() !== '' &&
                      typeof prof.archive_base64 === 'string' &&
                      prof.archive_base64.length > 65536
                    ) {
                      return JSON.stringify(
                        Object.assign({}, prof, { archive_base64: '' }),
                      );
                    }
                  } catch (_e) {}
                  return text;
                };
                uploadImportChunks(raw, tmpImportPath, preservePrefix)
                  .catch(function () {
                    return fs
                      .write(tmpImportPath, raw)
                      .catch(function () {
                        const slim = buildSlimPayload(raw);
                        if (slim !== raw) {
                          return fs.write(tmpImportPath, slim);
                        }
                        throw new Error('write_failed');
                      })
                      .then(function () {
                        return execSnapshotJson([
                          'snapshot_import',
                          preservePrefix + tmpImportPath,
                        ]);
                      });
                  })
                  .catch(function () {
                    const slim = buildSlimPayload(raw);
                    return execSnapshotJson([
                      'snapshot_import',
                      preservePrefix + slim,
                    ]);
                  })
                  .then(function (res: any) {
                    notifySectionsNeedingProxy(res);
                    loadSnapshots();
                  })
                  .catch(function () {
                    ui.addNotification(
                      null,
                      E('p', {}, _('Failed to import snapshot profile')),
                      'error',
                    );
                  });
              },
            },
            _('Import'),
          ),
        ]),
      ],
      'cbi-modal',
    );
  });

  function formatTransferCountsSummary(counts: any, sectionNames?: string[]) {
    if (!counts || typeof counts !== 'object') return '';
    const parts: string[] = [];
    parts.push(_('Sections') + ': ' + String(counts.sections || 0));
    parts.push(_('Nodes') + ': ' + String(counts.servers || 0));
    if (counts.sources) {
      parts.push(_('Subscriptions') + ': ' + String(counts.sources));
    }
    if (counts.balancers) {
      parts.push(_('Balancers') + ': ' + String(counts.balancers));
    }
    if (counts.conditions) {
      parts.push(_('Conditions') + ': ' + String(counts.conditions));
    }
    if (counts.files) {
      parts.push(_('Files') + ': ' + String(counts.files));
    }
    let summaryText = parts.join(' \u00b7 ');
    if (Array.isArray(sectionNames) && sectionNames.length > 0) {
      summaryText +=
        ' (' +
        sectionNames.slice(0, 6).join(', ') +
        (sectionNames.length > 6 ? '\u2026' : '') +
        ')';
    }
    return summaryText;
  }

  function uploadCodeBufferIfNeeded(rawCode: string): Promise<string> {
    const clean = (rawCode || '').trim();
    if (clean.length <= 8192) {
      return Promise.resolve(clean);
    }
    const tmpImportPath = '/tmp/tachyon-snapshot-import.json';
    const bytes =
      typeof TextEncoder !== 'undefined'
        ? new TextEncoder().encode(clean)
        : new Uint8Array(
            Array.from(unescape(encodeURIComponent(clean))).map((ch) =>
              ch.charCodeAt(0),
            ),
          );
    const chunkByteSize = 24576;
    return execSnapshot(['snapshot_import', 'chunk-init'])
      .then(function () {
        let chain: Promise<any> = Promise.resolve();
        for (let offset = 0; offset < bytes.length; offset += chunkByteSize) {
          const slice = bytes.subarray(
            offset,
            Math.min(bytes.length, offset + chunkByteSize),
          );
          let binary = '';
          for (let i = 0; i < slice.length; i++) {
            binary += String.fromCharCode(slice[i]);
          }
          const b64 = btoa(binary);
          chain = chain.then(function () {
            return execSnapshot(['snapshot_import', 'chunk-append:' + b64]);
          });
        }
        return chain;
      })
      .then(function () {
        return tmpImportPath;
      });
  }

  btnCopyCode.addEventListener('click', function () {
    let currentScope: 'routes' | 'full' | 'template' = 'routes';
    let currentCode = '';

    const radioRoutes = E('input', {
      type: 'radio',
      name: 'tachyon-transfer-scope',
      value: 'routes',
      checked: 'checked',
    }) as HTMLInputElement;

    const radioFull = E('input', {
      type: 'radio',
      name: 'tachyon-transfer-scope',
      value: 'full',
    }) as HTMLInputElement;

    const radioTemplate = E('input', {
      type: 'radio',
      name: 'tachyon-transfer-scope',
      value: 'template',
    }) as HTMLInputElement;

    const summaryEl = E(
      'div',
      {
        style:
          'font-size:12px;color:var(--text-color-medium,#888);margin:4px 0;',
      },
      _('Generating transfer code...'),
    );

    const codeArea = E('textarea', {
      class: 'cbi-input-textarea',
      readonly: 'readonly',
      style:
        'width:100%;min-height:56px;font-family:var(--mono);font-size:13px;word-break:break-all;',
      placeholder: 'tachyon://cfg1/...',
    }) as HTMLTextAreaElement;

    function loadCodeForScope(scope: 'routes' | 'full' | 'template') {
      currentScope = scope;
      currentCode = '';
      codeArea.value = '';
      summaryEl.textContent = _('Generating transfer code...');
      execSnapshotJson(['snapshot_export', 'code:' + scope])
        .then(function (data) {
          if (data && data.chunked_export) {
            return readExportFallbackFile(new Error('chunked_export')).then(
              function (fb) {
                const prof = (fb && fb.profile) || fb || {};
                return {
                  code: prof.transfer_code || prof.code || '',
                  counts: prof.counts || data.counts,
                  section_names: prof.section_names || data.section_names,
                };
              },
            );
          }
          return data;
        })
        .catch(function (err) {
          return readExportFallbackFile(err).then(function (fb) {
            const prof = (fb && fb.profile) || fb || {};
            return {
              code: prof.transfer_code || prof.code || '',
              counts: prof.counts,
              section_names: prof.section_names,
            };
          });
        })
        .then(function (res: any) {
          currentCode = String((res && res.code) || '').trim();
          codeArea.value = currentCode;
          const summaryStr = formatTransferCountsSummary(
            res && res.counts,
            res && res.section_names,
          );
          summaryEl.textContent =
            summaryStr +
            (currentCode
              ? ' \u00b7 ' + String(currentCode.length) + ' ' + _('chars')
              : '');
        })
        .catch(function () {
          summaryEl.textContent = _('Failed to generate transfer code');
        });
    }

    radioRoutes.addEventListener('change', function () {
      if (radioRoutes.checked && currentScope !== 'routes') {
        loadCodeForScope('routes');
      }
    });
    radioFull.addEventListener('change', function () {
      if (radioFull.checked && currentScope !== 'full') {
        loadCodeForScope('full');
      }
    });
    radioTemplate.addEventListener('change', function () {
      if (radioTemplate.checked && currentScope !== 'template') {
        loadCodeForScope('template');
      }
    });

    ui.showModal(
      _('Copy Transfer Code'),
      [
        E(
          'p',
          { style: 'margin-bottom:8px;' },
          _(
            'Copy a compact transfer code to move routes or the entire configuration to another router.',
          ),
        ),
        E(
          'div',
          {
            style:
              'display:flex;flex-direction:column;gap:6px;margin-bottom:8px;',
          },
          [
            E(
              'label',
              {
                style:
                  'display:flex;align-items:center;gap:8px;cursor:pointer;font-size:13px;',
              },
              [
                radioRoutes,
                E(
                  'span',
                  {},
                  _(
                    'Routes only (sections, nodes, subscriptions, balancers, conditions)',
                  ),
                ),
              ],
            ),
            E(
              'label',
              {
                style:
                  'display:flex;align-items:center;gap:8px;cursor:pointer;font-size:13px;',
              },
              [
                radioFull,
                E(
                  'span',
                  {},
                  _('Full configuration (including system settings)'),
                ),
              ],
            ),
            E(
              'label',
              {
                style:
                  'display:flex;align-items:center;gap:8px;cursor:pointer;font-size:13px;',
              },
              [
                radioTemplate,
                E(
                  'span',
                  {},
                  _tr(
                    'Шаблон без подписок и ключей',
                    'Template without subscriptions and keys',
                  ),
                ),
              ],
            ),
          ],
        ),
        summaryEl,
        codeArea,
        E('div', { class: 'button-row' }, [
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-neutral',
              type: 'button',
              click: function () {
                ui.hideModal();
              },
            },
            _('Close'),
          ),
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-action',
              type: 'button',
              click: function () {
                const textToCopy = (currentCode || codeArea.value || '').trim();
                if (!textToCopy) return;
                const payload = JSON.stringify(
                  {
                    format: 'tachyon-transfer-v1',
                    scope: currentScope,
                    created_at: new Date().toISOString(),
                    code: textToCopy,
                  },
                  null,
                  2,
                );
                const blob = new Blob([payload], {
                  type: 'application/json;charset=utf-8',
                });
                const url = URL.createObjectURL(blob);
                const a = document.createElement('a');
                a.href = url;
                a.download =
                  currentScope === 'routes'
                    ? 'tachyon-routes.json'
                    : currentScope === 'template'
                      ? 'tachyon-template.json'
                      : 'tachyon-config.json';
                document.body.appendChild(a);
                a.click();
                setTimeout(function () {
                  document.body.removeChild(a);
                  URL.revokeObjectURL(url);
                }, 100);
              },
            },
            _('Download File (.json)'),
          ),
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-positive',
              type: 'button',
              click: function () {
                const textToCopy = (currentCode || codeArea.value || '').trim();
                if (!textToCopy) return;
                const onCopied = function () {
                  ui.addNotification(
                    null,
                    E('p', {}, _('Transfer code copied to clipboard')),
                    'info',
                  );
                };
                if (
                  navigator.clipboard &&
                  typeof navigator.clipboard.writeText === 'function'
                ) {
                  navigator.clipboard
                    .writeText(textToCopy)
                    .then(onCopied)
                    .catch(function () {
                      codeArea.focus();
                      codeArea.select();
                      document.execCommand('copy');
                      onCopied();
                    });
                } else {
                  codeArea.focus();
                  codeArea.select();
                  document.execCommand('copy');
                  onCopied();
                }
              },
            },
            _('Copy to Clipboard'),
          ),
        ]),
      ],
      'cbi-modal',
    );

    loadCodeForScope('routes');
  });

  btnPasteCode.addEventListener('click', function () {
    let applyMode: 'replace' | 'merge' = 'replace';
    let inspectedSource = '';
    let inspectPromise: Promise<string> | null = null;
    let inspectTimer: any = null;
    let pastePreserveTouched = false;

    const pastePreserveCheckbox = E('input', {
      type: 'checkbox',
      style: 'margin:0;',
    }) as HTMLInputElement;
    pastePreserveCheckbox.addEventListener('change', function () {
      pastePreserveTouched = true;
    });

    function normalizeTransferInput(rawText: string): string {
      const trimmed = (rawText || '').trim();
      if (trimmed.indexOf('{') === 0) {
        try {
          const parsed = JSON.parse(trimmed);
          if (parsed && typeof parsed === 'object') {
            if (typeof parsed.code === 'string' && parsed.code.trim()) {
              return parsed.code.trim();
            }
            if (
              typeof parsed.transfer_code === 'string' &&
              parsed.transfer_code.trim()
            ) {
              return parsed.transfer_code.trim();
            }
          }
        } catch (_e) {
          // Keep original string if JSON parse fails
        }
      }
      return trimmed;
    }

    const codeInput = E('textarea', {
      class: 'cbi-input-textarea',
      style:
        'width:100%;min-height:56px;font-family:var(--mono);font-size:13px;word-break:break-all;',
      placeholder: 'tachyon://cfg1/...',
    }) as HTMLTextAreaElement;

    const transferFileInput = E('input', {
      type: 'file',
      accept: '.json,.txt,application/json,text/plain',
      style: 'display:none;',
    }) as HTMLInputElement;

    const previewBox = E(
      'div',
      {
        style:
          'padding:8px 10px;border-radius:4px;border:1px solid var(--border-color,#dee2e6);background:var(--background-color-low,#f8f9fa);font-size:12px;margin:8px 0;',
      },
      _('Paste a tachyon://cfg1/... code above to preview its contents.'),
    );

    const radioReplace = E('input', {
      type: 'radio',
      name: 'tachyon-transfer-apply-mode',
      value: 'replace',
      checked: 'checked',
    }) as HTMLInputElement;

    const radioMerge = E('input', {
      type: 'radio',
      name: 'tachyon-transfer-apply-mode',
      value: 'merge',
    }) as HTMLInputElement;

    radioReplace.addEventListener('change', function () {
      if (radioReplace.checked) applyMode = 'replace';
    });
    radioMerge.addEventListener('change', function () {
      if (radioMerge.checked) applyMode = 'merge';
    });

    function runInspect(rawText: string) {
      const clean = normalizeTransferInput(rawText);
      if (!clean) {
        inspectedSource = '';
        inspectPromise = null;
        previewBox.textContent = _(
          'Paste a tachyon://cfg1/... code above to preview its contents.',
        );
        return;
      }
      previewBox.textContent = _('Checking transfer code...');
      const uploadReq = uploadCodeBufferIfNeeded(clean);
      inspectPromise = uploadReq;
      uploadReq
        .then(function (argTarget) {
          inspectedSource = argTarget;
          return execSnapshotJson([
            'snapshot_import',
            'code-inspect:' + argTarget,
          ]);
        })
        .then(function (info: any) {
          const isTmpl = Boolean(
            info && (info.template === true || info.scope === 'template'),
          );
          if (isTmpl && !pastePreserveTouched) {
            pastePreserveCheckbox.checked = true;
          }
          const scopeLabel = isTmpl
            ? _tr(
                'Шаблон без подписок и ключей',
                'Template without subscriptions and keys',
              )
            : info && info.scope === 'full'
              ? _('Full configuration')
              : _('Routes only');
          const summaryStr = formatTransferCountsSummary(
            info && info.counts,
            info && info.section_names,
          );
          previewBox.innerHTML = '';
          previewBox.appendChild(
            E(
              'div',
              { style: 'font-weight:600;margin-bottom:2px;' },
              _('Code type') + ': ' + scopeLabel,
            ),
          );
          previewBox.appendChild(E('div', {}, summaryStr));
        })
        .catch(function (err: any) {
          inspectedSource = '';
          inspectPromise = null;
          previewBox.textContent =
            _('Invalid transfer code') +
            (err && err.message ? ': ' + err.message : '');
        });
    }

    transferFileInput.addEventListener('change', function () {
      const file = transferFileInput.files && transferFileInput.files[0];
      if (!file) return;
      const reader = new FileReader();
      reader.onload = function () {
        const text = normalizeTransferInput(String(reader.result || ''));
        codeInput.value = text;
        inspectedSource = '';
        inspectPromise = null;
        if (inspectTimer) clearTimeout(inspectTimer);
        runInspect(text);
      };
      reader.readAsText(file);
      transferFileInput.value = '';
    });

    codeInput.addEventListener('input', function () {
      inspectedSource = '';
      inspectPromise = null;
      if (inspectTimer) clearTimeout(inspectTimer);
      const val = normalizeTransferInput(codeInput.value || '');
      if (val.indexOf('tachyon://') === 0) {
        inspectTimer = setTimeout(function () {
          runInspect(val);
        }, 250);
      }
    });

    ui.showModal(
      _('Paste Transfer Code'),
      [
        E(
          'p',
          { style: 'margin-bottom:8px;' },
          _(
            'Paste a transfer code from another Tachyon router, review the preview, and choose how to apply it.',
          ),
        ),
        transferFileInput,
        E(
          'div',
          {
            style: 'display:flex;justify-content:flex-end;margin-bottom:6px;',
          },
          [
            E(
              'button',
              {
                class: 'btn cbi-button cbi-button-neutral',
                type: 'button',
                click: function () {
                  transferFileInput.click();
                },
              },
              _('Load from File (.json)'),
            ),
          ],
        ),
        codeInput,
        previewBox,
        E(
          'div',
          {
            style: 'display:flex;flex-direction:column;gap:6px;margin:8px 0;',
          },
          [
            E(
              'label',
              {
                style:
                  'display:flex;align-items:center;gap:8px;cursor:pointer;font-size:13px;',
              },
              [radioReplace, E('span', {}, _('Replace current routes'))],
            ),
            E(
              'label',
              {
                style:
                  'display:flex;align-items:center;gap:8px;cursor:pointer;font-size:13px;',
              },
              [radioMerge, E('span', {}, _('Merge (add to existing routes)'))],
            ),
            E(
              'label',
              {
                style:
                  'display:flex;align-items:center;gap:8px;cursor:pointer;font-size:13px;',
              },
              [
                pastePreserveCheckbox,
                E(
                  'span',
                  {},
                  _tr(
                    'Сохранить текущие подписки и узлы',
                    'Preserve current subscriptions and nodes',
                  ),
                ),
              ],
            ),
          ],
        ),
        E('div', { class: 'button-row' }, [
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-neutral',
              type: 'button',
              click: function () {
                ui.hideModal();
              },
            },
            _('Cancel'),
          ),
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-action',
              type: 'button',
              click: function () {
                runInspect(codeInput.value || '');
              },
            },
            _('Preview Code'),
          ),
          E(
            'button',
            {
              class: 'btn cbi-button cbi-button-positive',
              type: 'button',
              click: function () {
                if (inspectTimer) {
                  clearTimeout(inspectTimer);
                  inspectTimer = null;
                }
                const raw = normalizeTransferInput(codeInput.value || '');
                if (!raw) return;
                ui.hideModal();
                const targetPromise = inspectedSource
                  ? Promise.resolve(inspectedSource)
                  : inspectPromise || uploadCodeBufferIfNeeded(raw);
                targetPromise
                  .then(function (argTarget) {
                    const preserveFlag = pastePreserveCheckbox.checked
                      ? 'preserve:'
                      : 'no-preserve:';
                    return execSnapshotJson([
                      'snapshot_import',
                      'code-apply:' +
                        applyMode +
                        ':' +
                        preserveFlag +
                        argTarget,
                    ]);
                  })
                  .then(function (res: any) {
                    notifySectionsNeedingProxy(res);
                    ui.addNotification(
                      null,
                      E(
                        'p',
                        {},
                        _(
                          'Transfer code applied. The service restarts and the page will reload.',
                        ),
                      ),
                      'info',
                    );
                    setTimeout(function () {
                      location.reload();
                    }, 2500);
                  })
                  .catch(function (err: any) {
                    ui.addNotification(
                      null,
                      E(
                        'p',
                        {},
                        _('Failed to apply transfer code') +
                          (err && err.message ? ': ' + err.message : ''),
                      ),
                      'error',
                    );
                  });
              },
            },
            _('Apply Configuration'),
          ),
        ]),
      ],
      'cbi-modal',
    );
  });

  wrapper.appendChild(
    E(
      'div',
      {
        class: 'tachyon-snapshots-toolbar',
      },
      [btnSave, btnImport, btnCopyCode, btnPasteCode],
    ),
  );
  wrapper.appendChild(
    E(
      'div',
      {
        class: 'tachyon-snapshots-hint',
      },
      _(
        'Up to 10 snapshots are kept; the oldest ones are removed automatically.',
      ),
    ),
  );
  wrapper.appendChild(listEl);

  if (typeof IntersectionObserver !== 'undefined') {
    let snapshotsLoaded = false;
    const snapObserver = new IntersectionObserver(function (entries) {
      if (entries.some((e) => e.isIntersecting) && !snapshotsLoaded) {
        snapshotsLoaded = true;
        snapObserver.disconnect();
        loadSnapshots();
      }
    });
    snapObserver.observe(wrapper);
  } else {
    loadSnapshots();
  }

  return wrapper;
}

/* @tachyon-full-only:start */
function getEligibleSmartDetectSections() {
  const TESTABLE_ACTIONS = [
    'connection',
    'proxy',
    'outbound',
    'vpn',
    'group',
    'awg',
    'warp',
    'anytls',
    'snell',
    'mieru',
    'masque',
    'tewfai',
    'csqtt',
    'openvpn',
    'wdtt',
    'fptn',
  ];
  const NON_TUNNEL_SOURCE_TYPES = new Set([
    'desync',
    'direct',
    'block',
    'reject',
    'zapret',
    'zapret2',
    'byedpi',
  ]);
  const sourceTypeById = {};
  (uci.sections(UCI_PACKAGE, 'outbound_source') || []).forEach(function (src) {
    if (src['.name'] && src.enabled !== '0') {
      sourceTypeById[src['.name']] = String(
        src.source_type || '',
      ).toLowerCase();
    }
  });

  return (uci.sections(UCI_PACKAGE, 'section') || []).filter(function (s) {
    if (s.enabled === '0') return false;
    if (TESTABLE_ACTIONS.indexOf(s.action) < 0) return false;
    const connType = String(s.connection_type || '').toLowerCase();
    if (
      ['block', 'reject', 'direct', 'bypass', 'dns', 'desync', 'hosts'].indexOf(
        connType,
      ) >= 0
    ) {
      return false;
    }
    const srcRefs = L.toArray(s.outbound_source_refs || []);
    const hasOtherRefs =
      L.toArray(s.outbound_group_refs || []).length > 0 ||
      Boolean(s.outbound_group_ref) ||
      L.toArray(s.section_refs || []).length > 0 ||
      L.toArray(s.balancer_refs || []).length > 0;
    if (srcRefs.length > 0 && !hasOtherRefs) {
      let foundKnown = false;
      let hasTunnel = false;
      srcRefs.forEach(function (ref) {
        if (Object.prototype.hasOwnProperty.call(sourceTypeById, ref)) {
          foundKnown = true;
          if (!NON_TUNNEL_SOURCE_TYPES.has(sourceTypeById[ref])) {
            hasTunnel = true;
          }
        }
      });
      if (foundKnown && !hasTunnel) return false;
    }
    return true;
  });
}

function createSmartDetectSectionsWidget(section_id) {
  const sectionActionByName = {};
  const allSections = getEligibleSmartDetectSections().map(function (s) {
    sectionActionByName[s['.name']] = s.action;
    return s['.name'];
  });

  if (allSections.length === 0) {
    const empty = E('em', {
      style: 'color:var(--text-color-medium,#888);font-size:0.9rem;',
    });
    empty.textContent = _('No active routing sections found.');
    return empty;
  }

  const rawVal = uci.get(UCI_PACKAGE, section_id, 'smart_detect_sections');
  const savedSections = L.toArray(rawVal || []);

  // Build ordered list: saved sections first (preserving order), then any not yet included
  const ordered = [];
  savedSections.forEach(function (name) {
    if (allSections.indexOf(name) >= 0 && ordered.indexOf(name) < 0) {
      ordered.push(name);
    }
  });
  allSections.forEach(function (name) {
    if (ordered.indexOf(name) < 0) ordered.push(name);
  });

  // enabledSet: which sections are checked
  const enabledSet = {};
  if (savedSections.length > 0) {
    savedSections.forEach(function (name) {
      enabledSet[name] = true;
    });
  } else if (ordered.length > 0) {
    enabledSet[ordered[0]] = true;
  }

  const wrapper = E('div', {
    id: 'smart-detect-sections-widget-' + section_id,
  });
  const listEl = E('div', {
    style:
      'border:1px solid var(--border-color,#dee2e6);border-radius:4px;overflow:hidden;margin-bottom:8px;max-width:480px;',
  });

  function updateValue() {
    wrapper.value = ordered.filter(function (name) {
      return Boolean(enabledSet[name]);
    });
  }

  function renderSdRow(name, idx, totalLen) {
    const isEnabled = Boolean(enabledSet[name]);
    const row = E('div', {
      style: [
        'display:flex;align-items:center;gap:10px;padding:7px 10px;',
        idx < totalLen - 1
          ? 'border-bottom:1px solid var(--border-color,#dee2e6);'
          : '',
        isEnabled ? '' : 'opacity:0.5;',
      ].join(''),
    });

    const cb = E('input', { type: 'checkbox' });
    cb.checked = isEnabled;
    cb.addEventListener('change', function (ev) {
      enabledSet[name] = ev.target.checked;
      updateValue();
      renderSdList();
    });

    const label = E('span', {
      style:
        'flex:1;font-family:var(--mono);font-size:0.9rem;user-select:none;',
    });
    label.textContent = name;

    const upBtn = E('button', {
      class: 'btn',
      type: 'button',
      style:
        'padding:1px 8px;font-size:0.75rem;line-height:1.4;border:1px solid var(--border-color,#ccc);border-radius:3px;background:transparent;cursor:pointer;',
    });
    upBtn.disabled = idx === 0;
    upBtn.textContent = '\u25b3';
    upBtn.addEventListener('click', function () {
      if (idx > 0) {
        const tmp = ordered[idx - 1];
        ordered[idx - 1] = ordered[idx];
        ordered[idx] = tmp;
        updateValue();
        renderSdList();
      }
    });

    const downBtn = E('button', {
      class: 'btn',
      type: 'button',
      style:
        'padding:1px 8px;font-size:0.75rem;line-height:1.4;border:1px solid var(--border-color,#ccc);border-radius:3px;background:transparent;cursor:pointer;',
    });
    downBtn.disabled = idx === totalLen - 1;
    downBtn.textContent = '\u25bd';
    downBtn.addEventListener('click', function () {
      if (idx < ordered.length - 1) {
        const tmp = ordered[idx + 1];
        ordered[idx + 1] = ordered[idx];
        ordered[idx] = tmp;
        updateValue();
        renderSdList();
      }
    });

    row.appendChild(cb);
    row.appendChild(label);
    if (isEnabled && ordered.find((n) => Boolean(enabledSet[n])) === name) {
      const primaryBadge = E('span', {
        'data-section-role': 'primary-target',
        title: _('First priority section in Auto mode'),
        style:
          'display:inline-block;padding:1px 6px;font-size:0.75rem;font-weight:600;line-height:1.4;border-radius:4px;background:rgba(48,209,88,0.12);color:var(--success-color-medium,#30d158);border:1px solid rgba(48,209,88,0.3);user-select:none;',
      });
      primaryBadge.textContent = '#1';
      row.appendChild(primaryBadge);
    }
    if (sectionActionByName[name] === 'group') {
      const groupBadge = E('span', {
        'data-section-type': 'group',
        title: _(
          "Routing rule target: detected domains are saved to the group's rules, and the group's own logic selects the active member.",
        ),
        style:
          'display:inline-block;padding:1px 6px;font-size:0.75rem;font-weight:600;line-height:1.4;border-radius:4px;background:rgba(49,130,206,0.12);color:var(--blue-color,#3182ce);border:1px solid rgba(49,130,206,0.3);user-select:none;',
      });
      groupBadge.textContent = _('Group');
      row.appendChild(groupBadge);
    }
    row.appendChild(upBtn);
    row.appendChild(downBtn);
    return row;
  }

  function renderSdList() {
    while (listEl.firstChild) listEl.removeChild(listEl.firstChild);
    ordered.forEach(function (name, idx) {
      listEl.appendChild(renderSdRow(name, idx, ordered.length));
    });
  }

  renderSdList();
  updateValue();

  wrapper.appendChild(listEl);
  return wrapper;
}
/* @tachyon-full-only:end */

function createMenuTabsOrderWidget(option, section_id) {
  const MENU_GROUPS = [
    { key: 'overview', title: _tr('Обзор', 'Overview') },
    { key: 'routing', title: _tr('Маршруты', 'Routing') },
    { key: 'clients', title: _tr('Клиенты и сеть', 'Clients & Network') },
    { key: 'analytics', title: _tr('Аналитика', 'Analytics') },
    { key: 'settings', title: _tr('Настройки', 'Settings') },
  ];

  const ALL_MENU_TABS = [
    {
      id: 'dashboard',
      groupKey: 'overview',
      group: _tr('Обзор', 'Overview'),
      label: _tr('Дашборд', 'Dashboard'),
      desc: _tr(
        'Главный экран, сводка трафика и статус служб роутера',
        'Main overview, traffic summary and router service status',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'section',
      groupKey: 'routing',
      group: _tr('Маршруты', 'Routing'),
      label: _tr('Секции маршрутов', 'Routing Sections'),
      desc: _tr(
        'Секции маршрутизации, правила и стратегии',
        'Routing sections, rules and strategies',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'outbounds',
      groupKey: 'routing',
      group: _tr('Маршруты', 'Routing'),
      label: _tr('Узлы и подписки', 'Nodes & Subscriptions'),
      desc: _tr(
        'Глобальный пул подписок, прокси-ссылок, туннелей и Desync',
        'Global pool of subscriptions, proxy links, tunnels and Desync',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'conditions',
      groupKey: 'routing',
      group: _tr('Маршруты', 'Routing'),
      label: _tr('Условия трафика', 'Traffic Conditions'),
      desc: _tr(
        'Атомарные и составные булевы правила фильтрации (AND / OR / NOT)',
        'Atomic and composite boolean traffic matching rules',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'balancers',
      groupKey: 'routing',
      group: _tr('Маршруты', 'Routing'),
      label: _tr('Балансировщики', 'Balancers'),
      desc: _tr(
        'Политики автоматического выбора URLTest и отказоустойчивости Priority',
        'URLTest auto-selection and Priority failover policies',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'server',
      groupKey: 'clients',
      group: _tr('Клиенты и сеть', 'Clients & Network'),
      label: _tr('Серверы (Inbound)', 'Inbound Servers'),
      desc: _tr(
        'Собственные VPN и прокси-серверы на роутере для внешних устройств',
        'External inbound VPN and proxy servers on the router',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'profile',
      groupKey: 'clients',
      group: _tr('Клиенты и сеть', 'Clients & Network'),
      label: _tr('Семейные профили', 'Family Profiles'),
      desc: _tr(
        'Семейные профили и группы устройств',
        'Family profiles and device grouping',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'schedule',
      groupKey: 'clients',
      group: _tr('Клиенты и сеть', 'Clients & Network'),
      label: _tr('Родительский контроль', 'Parental Control'),
      desc: _tr(
        'Расписание доступа и лимиты экранного времени',
        'Access schedule and screen time limits',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'guest_mode',
      groupKey: 'clients',
      group: _tr('Клиенты и сеть', 'Clients & Network'),
      label: _tr('Гостевой режим', 'Guest Mode'),
      desc: _tr(
        'Изоляция гостевой сети и квоты устройств',
        'Guest network isolation and device quotas',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'diagnostic',
      groupKey: 'analytics',
      group: _tr('Аналитика', 'Analytics'),
      label: _tr('Диагностика', 'Diagnostics'),
      desc: _tr(
        'Системная диагностика, AI Доктор и журналы',
        'System diagnostics, AI Doctor and logs',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'monitoring',
      groupKey: 'analytics',
      group: _tr('Аналитика', 'Analytics'),
      label: _tr('Мониторинг сессий', 'Live Monitoring'),
      desc: _tr(
        'Статистика трафика и активные соединения',
        'Traffic statistics and active connections',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'settings_dns',
      groupKey: 'settings',
      group: _tr('Настройки', 'Settings'),
      label: _tr('DNS и защита', 'DNS & Protection'),
      desc: _tr(
        'Параметры DNS-резолвера, шифрования DoH/DoT и отказоустойчивости',
        'DNS resolver, DoH/DoT encryption and failover settings',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'settings_network',
      groupKey: 'settings',
      group: _tr('Настройки', 'Settings'),
      label: _tr('Сеть и TUN', 'Network & TUN'),
      desc: _tr(
        'Параметры перехвата трафика, интерфейсов LAN/WAN и TUN',
        'Traffic interception, LAN/WAN interfaces and TUN settings',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'settings_services',
      groupKey: 'settings',
      group: _tr('Настройки', 'Settings'),
      label: _tr('Сервисы и порты', 'Services & Ports'),
      desc: _tr(
        'Порты прокси, панель YACD, P2P и сопутствующие службы',
        'Proxy ports, YACD panel, P2P and companion services',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'settings_advanced',
      groupKey: 'settings',
      group: _tr('Настройки', 'Settings'),
      label: _tr('Расширенные настройки', 'Advanced Settings'),
      desc: _tr(
        'Параметры ядра, резервное копирование конфигурации и логирование',
        'Core settings, configuration backup and logging',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'updates',
      groupKey: 'settings',
      group: _tr('Настройки', 'Settings'),
      label: _tr('Компоненты и ядро', 'Components & Core'),
      desc: _tr(
        'Версии компонентов и менеджер обновлений',
        'Component versions and update manager',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'telegram',
      groupKey: 'settings',
      group: _tr('Настройки', 'Settings'),
      label: _tr('Telegram-бот', 'Telegram Bot'),
      desc: _tr(
        'Удаленное управление через Telegram',
        'Remote management Telegram daemon',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'settings_ai',
      groupKey: 'settings',
      group: _tr('Настройки', 'Settings'),
      label: _tr('ИИ и Watchdog', 'AI & Watchdog'),
      desc: _tr(
        'Автоматический сторож (Watchdog), восстановление и ИИ-агент',
        'Automated Watchdog recovery and AI diagnostics agent',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'settings_updates',
      groupKey: 'settings',
      group: _tr('Настройки', 'Settings'),
      label: _tr('Обновления списков', 'Lists & Presets'),
      desc: _tr(
        'Расписание обновления гео-баз, правил и компонентов',
        'Geo-databases, rulesets and component update schedule',
      ),
      defaultVisible: true,
      fixed: false,
    },
    {
      id: 'settings',
      groupKey: 'settings',
      group: _tr('Настройки', 'Settings'),
      label: _tr('Дашборд и интерфейс', 'Dashboard & Interface'),
      desc: _tr(
        'Управление боковым меню, вкладками и видом дашборда',
        'Sidebar navigation, tabs order and dashboard layout',
      ),
      defaultVisible: true,
      fixed: true,
    },
  ].filter(
    (t) =>
      typeof main === 'undefined' ||
      typeof main.isTabAllowedInEdition !== 'function' ||
      main.isTabAllowedInEdition(t.id),
  );

  const rawTabOrder = uci.get(UCI_PACKAGE, section_id, 'tab_order');
  const savedOrder = Array.isArray(rawTabOrder)
    ? rawTabOrder
    : typeof rawTabOrder === 'string' && rawTabOrder.trim()
      ? rawTabOrder.trim().split(/\s+/)
      : [];

  const tabMap = {};
  ALL_MENU_TABS.forEach(function (t) {
    tabMap[t.id] = t;
  });

  const ordered = [];
  savedOrder.forEach(function (id) {
    if (tabMap[id] && ordered.indexOf(id) < 0) {
      ordered.push(id);
    }
  });
  ALL_MENU_TABS.forEach(function (t) {
    if (ordered.indexOf(t.id) < 0) {
      ordered.push(t.id);
    }
  });

  const visibility = {};
  ALL_MENU_TABS.forEach(function (t) {
    if (t.fixed) {
      visibility[t.id] = true;
    } else {
      let optKey = 'show_tab_' + t.id;
      if (t.id === 'server') optKey = 'show_tab_servers';
      else if (t.id === 'profile') optKey = 'show_tab_profiles';
      else if (t.id === 'schedule') optKey = 'show_tab_parental';

      const val = uci.get(UCI_PACKAGE, section_id, optKey);
      if (val === undefined || val === null || val === '') {
        if (
          (t.id === 'server' || t.id === 'profile' || t.id === 'schedule') &&
          typeof main.isTabVisibleInUci === 'function'
        ) {
          visibility[t.id] = main.isTabVisibleInUci(t.id, function (opt) {
            return uci.get(UCI_PACKAGE, section_id, opt);
          });
        } else {
          visibility[t.id] = t.defaultVisible;
        }
      } else {
        visibility[t.id] = val === '1' || val === true;
      }
    }
  });
  const initialOrder = ordered.slice();
  const initialVis = Object.assign({}, visibility);
  const hadSavedOrder = savedOrder.length > 0;
  let orderTouched = false;

  const wrapper = E('div', { id: 'menu-tabs-order-widget-' + section_id });
  const listEl = E('div', {
    class: 'tachyon-settings-tabs-groups',
  });

  function syncToUci() {
    const sameAsInitialOrder =
      ordered.length === initialOrder.length &&
      ordered.every((id, i) => id === initialOrder[i]);
    if (!sameAsInitialOrder) {
      orderTouched = true;
      uci.set(UCI_PACKAGE, section_id, 'tab_order', ordered);
    } else if (orderTouched) {
      if (hadSavedOrder) {
        uci.set(UCI_PACKAGE, section_id, 'tab_order', savedOrder.slice());
      } else if (typeof uci.unset === 'function') {
        uci.unset(UCI_PACKAGE, section_id, 'tab_order');
      }
      orderTouched = false;
    }
    wrapper._order = ordered.slice();
    wrapper._vis = Object.assign({}, visibility);
    const baseValues = (uci as any)?.state?.values?.[UCI_PACKAGE]?.[section_id];
    ALL_MENU_TABS.forEach(function (t) {
      if (!t.fixed) {
        let optKey = 'show_tab_' + t.id;
        if (t.id === 'server') optKey = 'show_tab_servers';
        else if (t.id === 'profile') optKey = 'show_tab_profiles';
        else if (t.id === 'schedule') optKey = 'show_tab_parental';
        const next = visibility[t.id] ? '1' : '0';
        const initVal = initialVis[t.id] ? '1' : '0';
        const prev = uci.get(UCI_PACKAGE, section_id, optKey);
        if (next !== initVal) {
          uci.set(UCI_PACKAGE, section_id, optKey, next);
        } else if (prev !== undefined && prev !== next) {
          const origVal = baseValues ? baseValues[optKey] : undefined;
          if (origVal === undefined || origVal === null || origVal === '') {
            if (typeof uci.unset === 'function') {
              uci.unset(UCI_PACKAGE, section_id, optKey);
            }
          } else {
            uci.set(UCI_PACKAGE, section_id, optKey, next);
          }
        }
      }
    });
  }

  function renderTabRow(id, idxInGroup, groupLen, groupTabs) {
    const tabMeta = tabMap[id] || {
      id: id,
      groupKey: 'routing',
      group: '',
      label: id,
      desc: '',
      fixed: false,
    };
    const isVisible = Boolean(visibility[id]);
    const isFixed = Boolean(tabMeta.fixed);
    const isOverview = tabMeta.groupKey === 'overview';

    const row = E('div', {
      class: 'tachyon-settings-list-row' + (isVisible ? '' : ' is-hidden'),
    });

    const badge = E(
      'span',
      {
        style:
          'font-size:0.75rem;font-weight: 600;color:var(--text-color-medium,#888);min-width:22px;text-align:center;',
      },
      String(idxInGroup + 1),
    );

    const toggleBtn = E('button', {
      type: 'button',
      'aria-pressed': String(Boolean(isFixed || isVisible)),
      'aria-label': isFixed
        ? _('Always visible')
        : isVisible
          ? _('Click to hide')
          : _('Click to show'),
      title: isFixed
        ? _('Always visible')
        : isVisible
          ? _('Click to hide')
          : _('Click to show'),
      style: [
        'width:22px;height:22px;padding:0;border-radius:6px;border:2px solid;',
        'display:flex;align-items:center;justify-content:center;',
        'font-size:13px;font-weight: 600;line-height:1;cursor:',
        isFixed ? 'default;' : 'pointer;',
        'flex-shrink:0;',
        isFixed || isVisible
          ? 'border:1px solid rgba(10,132,255,0.45);background:rgba(10,132,255,0.2);color:var(--accent, #64d2ff);'
          : 'border:1px solid var(--border-strong, rgba(128,128,128,0.32));background:var(--hover, rgba(128,128,128,0.06));color:transparent;',
      ].join(''),
    });
    const checkIcon =
      typeof main !== 'undefined' && main.renderCheckIcon
        ? main.renderCheckIcon(12)
        : renderFallbackCheckSvg(12);
    toggleBtn.appendChild(checkIcon);
    if (isFixed) toggleBtn.disabled = true;

    if (!isFixed) {
      toggleBtn.addEventListener('click', function (ev) {
        ev.preventDefault();
        visibility[id] = !visibility[id];
        syncToUci();
        renderList();
        if (main && typeof main.refreshTachyonAppShell === 'function') {
          main.refreshTachyonAppShell();
        }
      });
    }

    const textCol = E(
      'div',
      {
        style: 'flex:1;min-width:0;display:flex;flex-direction:column;gap:2px;',
      },
      [
        E('span', { style: 'font-weight: 600;font-size:0.88rem;' }, [
          tabMeta.label,
          isFixed
            ? E(
                'em',
                {
                  style:
                    'font-size:0.72rem;font-weight:normal;margin-left:6px;color:var(--text-color-medium,#888);',
                },
                ' (' + _('Always visible') + ')',
              )
            : '',
        ]),
        tabMeta.desc
          ? E(
              'span',
              {
                style: 'font-size:0.75rem;color:var(--text-color-medium,#888);',
              },
              tabMeta.desc,
            )
          : '',
      ],
    );

    const upBtn = E(
      'button',
      {
        class: 'btn cbi-button',
        type: 'button',
        title: _('Move Up'),
        style: [
          'padding:3px 9px;font-size:0.78rem;line-height:1.2;border-radius:7px;cursor:pointer;',
          isOverview ? 'visibility:hidden;' : '',
        ].join(''),
      },
      '▲',
    );
    upBtn.disabled = isOverview || idxInGroup === 0;
    upBtn.addEventListener('click', function (ev) {
      ev.preventDefault();
      if (!isOverview && idxInGroup > 0) {
        const prevTabId = groupTabs[idxInGroup - 1].id;
        const curIdx = ordered.indexOf(id);
        const prevIdx = ordered.indexOf(prevTabId);
        if (curIdx >= 0 && prevIdx >= 0) {
          ordered[curIdx] = prevTabId;
          ordered[prevIdx] = id;
          syncToUci();
          renderList();
          if (main && typeof main.refreshTachyonAppShell === 'function') {
            main.refreshTachyonAppShell();
          }
        }
      }
    });

    const downBtn = E(
      'button',
      {
        class: 'btn cbi-button',
        type: 'button',
        title: _('Move Down'),
        style: [
          'padding:3px 9px;font-size:0.78rem;line-height:1.2;border-radius:7px;cursor:pointer;',
          isOverview ? 'visibility:hidden;' : '',
        ].join(''),
      },
      '▼',
    );
    downBtn.disabled = isOverview || idxInGroup >= groupLen - 1;
    downBtn.addEventListener('click', function (ev) {
      ev.preventDefault();
      if (!isOverview && idxInGroup < groupLen - 1) {
        const nextTabId = groupTabs[idxInGroup + 1].id;
        const curIdx = ordered.indexOf(id);
        const nextIdx = ordered.indexOf(nextTabId);
        if (curIdx >= 0 && nextIdx >= 0) {
          ordered[curIdx] = nextTabId;
          ordered[nextIdx] = id;
          syncToUci();
          renderList();
          if (main && typeof main.refreshTachyonAppShell === 'function') {
            main.refreshTachyonAppShell();
          }
        }
      }
    });

    row.appendChild(badge);
    row.appendChild(toggleBtn);
    row.appendChild(textCol);
    row.appendChild(upBtn);
    row.appendChild(downBtn);
    return row;
  }

  function renderList() {
    while (listEl.firstChild) listEl.removeChild(listEl.firstChild);
    MENU_GROUPS.forEach(function (group) {
      const groupTabs = ordered
        .map((id) => tabMap[id])
        .filter((t) => t && t.groupKey === group.key);
      if (groupTabs.length === 0) return;

      const groupCard = E('div', {
        class: 'tachyon-settings-list-card',
        style: 'margin-bottom: 12px;',
      });
      const groupHead = E(
        'div',
        {
          style:
            'padding: 7px 12px; font-weight: 600; font-size: 0.76rem; letter-spacing: 0.05em; color: var(--text-color-medium, #888); background: rgba(128, 128, 128, 0.06); border-bottom: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.13));',
        },
        group.title,
      );
      groupCard.appendChild(groupHead);

      groupTabs.forEach((tabMeta, idxInGroup) => {
        groupCard.appendChild(
          renderTabRow(tabMeta.id, idxInGroup, groupTabs.length, groupTabs),
        );
      });

      listEl.appendChild(groupCard);
    });
  }

  const toolbarRow = E(
    'div',
    {
      style:
        'display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:8px;margin-bottom:10px;',
    },
    [
      E(
        'span',
        {
          style: 'font-size:0.78rem;color:var(--text-color-medium,#888);',
        },
        _tr(
          'Включайте или скрывайте разделы в боковом меню и меняйте порядок внутри групп.',
          'Show or hide sections in the navigation menu and reorder items within groups.',
        ),
      ),
      E(
        'div',
        { style: 'display:flex;align-items:center;gap:6px;flex-wrap:wrap;' },
        [
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button cbi-button-action',
              style: 'padding:4px 10px;font-size:0.76rem;min-height:26px;',
              click: function (ev) {
                ev.preventDefault();
                ALL_MENU_TABS.forEach(function (t) {
                  visibility[t.id] = true;
                });
                syncToUci();
                renderList();
                if (main && typeof main.refreshTachyonAppShell === 'function') {
                  main.refreshTachyonAppShell();
                }
              },
            },
            _tr('Показать все разделы', 'Show All Sections'),
          ),
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button cbi-button-neutral',
              style: 'padding:4px 10px;font-size:0.76rem;min-height:26px;',
              click: function (ev) {
                ev.preventDefault();
                ordered.length = 0;
                ALL_MENU_TABS.forEach(function (t) {
                  ordered.push(t.id);
                  visibility[t.id] = t.fixed ? true : t.defaultVisible;
                });
                syncToUci();
                renderList();
                if (main && typeof main.refreshTachyonAppShell === 'function') {
                  main.refreshTachyonAppShell();
                }
              },
            },
            _tr('Сбросить порядок по умолчанию', 'Reset Default Order'),
          ),
        ],
      ),
    ],
  );

  renderList();
  wrapper._order = ordered.slice();
  wrapper._vis = Object.assign({}, visibility);

  wrapper.appendChild(toolbarRow);
  wrapper.appendChild(listEl);
  return wrapper;
}

function createInterfaceQuickControlsWidget(section_id) {
  const wrap = E('div', {
    class: 'tachyon-ui-quick-controls',
  });

  function renderPanel() {
    wrap.innerHTML = '';
    const curMode =
      main && typeof main.getUiMode === 'function'
        ? main.getUiMode()
        : 'simple';
    const curPos =
      main && typeof main.getSidebarPos === 'function'
        ? main.getSidebarPos()
        : 'left';
    const curWidth =
      main && typeof main.getLayoutWidth === 'function'
        ? main.getLayoutWidth()
        : 'compact';
    const curCollapsed =
      main && typeof main.getSidebarCollapsed === 'function'
        ? main.getSidebarCollapsed()
        : false;
    const curTopbarCollapsed =
      main && typeof main.getTopbarCollapsed === 'function'
        ? main.getTopbarCollapsed()
        : false;

    const makeSegBtn = function (label, isActive, onClick) {
      const btn = E(
        'button',
        {
          type: 'button',
          class: 'tachyon-mode-switcher__btn' + (isActive ? ' is-active' : ''),
          style:
            'flex:1 1 auto;justify-content:center;padding:5px 8px;min-width:0;max-width:100%;',
          click: function (ev) {
            ev.preventDefault();
            onClick();
            renderPanel();
          },
        },
        label,
      );
      return btn;
    };

    const cardStyle =
      'display:flex;flex-direction:column;gap:8px;padding:12px 14px;border-radius:10px;background:var(--surface,#141416);border:1px solid var(--border,rgba(255,255,255,0.08));min-width:0;box-sizing:border-box;';
    const segGroupStyle =
      'display:flex;flex-wrap:wrap;align-items:center;gap:3px;padding:3px;border-radius:8px;background:var(--bg,#0b0b0c);border:1px solid var(--border,rgba(255,255,255,0.08));margin-top:auto;max-width:100%;box-sizing:border-box;';

    // 1. UI Mode Card
    const modeCard = E('div', { style: cardStyle }, [
      E(
        'div',
        { style: 'font-weight:600;font-size:13px;color:var(--text,#f4f4f5);' },
        _tr('Режим интерфейса', 'Interface Mode'),
      ),
      E(
        'div',
        {
          style:
            'font-size:11.5px;color:var(--text2,#a1a1aa);line-height:1.35;',
        },
        _tr(
          'Обычный скрывает низкоуровневые поля в формах; Расширенный открывает все экспертные настройки. Все пункты меню доступны в обоих режимах.',
          'Simple mode hides low-level form fields; Advanced mode reveals all expert parameters. All menu sections remain accessible.',
        ),
      ),
      E('div', { style: segGroupStyle }, [
        makeSegBtn(_tr('Обычный', 'Simple'), curMode === 'simple', function () {
          if (main && typeof main.setUiMode === 'function') {
            main.setUiMode('simple');
          }
          if (main && typeof main.refreshTachyonAppShell === 'function') {
            main.refreshTachyonAppShell();
          }
        }),
        makeSegBtn(
          _tr('Расширенный', 'Advanced'),
          curMode === 'advanced',
          function () {
            if (main && typeof main.setUiMode === 'function') {
              main.setUiMode('advanced');
            }
            if (main && typeof main.refreshTachyonAppShell === 'function') {
              main.refreshTachyonAppShell();
            }
          },
        ),
      ]),
    ]);

    // 2. Navigation Position & Compactness Card
    const navCard = E('div', { style: cardStyle }, [
      E(
        'div',
        { style: 'font-weight:600;font-size:13px;color:var(--text,#f4f4f5);' },
        _tr('Расположение и вид навигации', 'Navigation Bar Position & Style'),
      ),
      E(
        'div',
        {
          style:
            'font-size:11.5px;color:var(--text2,#a1a1aa);line-height:1.35;',
        },
        _tr(
          'Выберите классическое боковое меню с древовидными подпунктами, компактную колонку значков или горизонтальную панель сверху.',
          'Choose the sidebar with collapsible sub-items, compact icon rail, or top horizontal navigation bar.',
        ),
      ),
      E('div', { style: segGroupStyle }, [
        makeSegBtn(
          _tr('Слева (полное)', 'Sidebar'),
          curPos === 'left' && !curCollapsed,
          function () {
            if (main && typeof main.setSidebarPos === 'function') {
              main.setSidebarPos('left');
            }
            if (main && typeof main.setSidebarCollapsed === 'function') {
              main.setSidebarCollapsed(false);
            }
            if (main && typeof main.refreshTachyonAppShell === 'function') {
              main.refreshTachyonAppShell();
            }
          },
        ),
        makeSegBtn(
          _tr('Слева (значки)', 'Icons Only'),
          curPos === 'left' && curCollapsed,
          function () {
            if (main && typeof main.setSidebarPos === 'function') {
              main.setSidebarPos('left');
            }
            if (main && typeof main.setSidebarCollapsed === 'function') {
              main.setSidebarCollapsed(true);
            }
            if (main && typeof main.refreshTachyonAppShell === 'function') {
              main.refreshTachyonAppShell();
            }
          },
        ),
        makeSegBtn(_tr('Сверху', 'Top Bar'), curPos === 'top', function () {
          if (main && typeof main.setSidebarPos === 'function') {
            main.setSidebarPos('top');
          }
          if (main && typeof main.refreshTachyonAppShell === 'function') {
            main.refreshTachyonAppShell();
          }
        }),
      ]),
    ]);

    // 3. Top Toolbar Density Card
    const topbarCard = E('div', { style: cardStyle }, [
      E(
        'div',
        { style: 'font-weight:600;font-size:13px;color:var(--text,#f4f4f5);' },
        _tr('Верхняя панель инструментов', 'Top Action Toolbar'),
      ),
      E(
        'div',
        {
          style:
            'font-size:11.5px;color:var(--text2,#a1a1aa);line-height:1.35;',
        },
        _tr(
          'Панель быстрого управления службой Tachyon, Эко-режимом, мастером подключений и выбором языка.',
          'Quick controls for Tachyon service state, Eco Mode, connection wizard, and language selector.',
        ),
      ),
      E('div', { style: segGroupStyle }, [
        makeSegBtn(
          _tr('Развёрнута', 'Expanded'),
          !curTopbarCollapsed,
          function () {
            if (main && typeof main.setTopbarCollapsed === 'function') {
              main.setTopbarCollapsed(false);
            }
            if (main && typeof main.refreshTachyonAppShell === 'function') {
              main.refreshTachyonAppShell();
            }
          },
        ),
        makeSegBtn(
          _tr('Компактная', 'Compact'),
          curTopbarCollapsed,
          function () {
            if (main && typeof main.setTopbarCollapsed === 'function') {
              main.setTopbarCollapsed(true);
            }
            if (main && typeof main.refreshTachyonAppShell === 'function') {
              main.refreshTachyonAppShell();
            }
          },
        ),
      ]),
    ]);

    // 4. Interface Width Card
    const widthCard = E('div', { style: cardStyle }, [
      E(
        'div',
        { style: 'font-weight:600;font-size:13px;color:var(--text,#f4f4f5);' },
        _tr('Ширина интерфейса', 'Interface Width'),
      ),
      E(
        'div',
        {
          style:
            'font-size:11.5px;color:var(--text2,#a1a1aa);line-height:1.35;',
        },
        _tr(
          'Компактный центрированный макет (до 1360px) по умолчанию или растяжение на всю ширину экрана.',
          'Centered compact layout (up to 1360px) by default or stretch across the full viewport width.',
        ),
      ),
      E('div', { style: segGroupStyle }, [
        makeSegBtn(
          _tr('Компактная (1360px)', 'Compact (1360px)'),
          curWidth !== 'full',
          function () {
            if (main && typeof main.setLayoutWidth === 'function') {
              main.setLayoutWidth('compact');
            }
            if (main && typeof main.refreshTachyonAppShell === 'function') {
              main.refreshTachyonAppShell();
            }
          },
        ),
        makeSegBtn(
          _tr('Во всю ширину', 'Full Width'),
          curWidth === 'full',
          function () {
            if (main && typeof main.setLayoutWidth === 'function') {
              main.setLayoutWidth('full');
            }
            if (main && typeof main.refreshTachyonAppShell === 'function') {
              main.refreshTachyonAppShell();
            }
          },
        ),
      ]),
    ]);

    wrap.appendChild(modeCard);
    wrap.appendChild(navCard);
    if (curPos !== 'top') {
      wrap.appendChild(topbarCard);
    }
    wrap.appendChild(widthCard);
  }

  renderPanel();
  return wrap;
}

function createComponentsVisibilityWidget(option, section_id) {
  const ALL_COMPONENTS = [
    {
      id: 'tachyon',
      label: 'Tachyon',
      desc: _tr(
        'Основной сервис оркестрации и веб-интерфейс',
        'Core orchestration service and web interface',
      ),
      defaultVisible: true,
      fixed: true,
    },
    {
      id: 'tachyon_core',
      label: 'Tachyon Core',
      desc: _tr(
        'Универсальный нативный движок маршрутизации',
        'Native proxy routing core engine',
      ),
      defaultVisible: true,
      fixed: true,
    },
  ];

  const visibility = {};
  ALL_COMPONENTS.forEach(function (c) {
    if (c.fixed) {
      visibility[c.id] = true;
    } else {
      const optKey = 'show_component_' + c.id;
      const val = uci.get(UCI_PACKAGE, section_id, optKey);
      if (val === undefined || val === null || val === '') {
        visibility[c.id] = c.defaultVisible;
      } else {
        visibility[c.id] = val === '1' || val === true;
      }
    }
  });
  const initialVis = Object.assign({}, visibility);

  const wrapper = E('div', {
    id: 'components-visibility-widget-' + section_id,
  });
  const listEl = E('div', {
    class: 'tachyon-settings-list-card',
  });

  function syncToUci() {
    wrapper._vis = Object.assign({}, visibility);
    const baseValues = (uci as any)?.state?.values?.[UCI_PACKAGE]?.[section_id];
    ALL_COMPONENTS.forEach(function (c) {
      if (!c.fixed) {
        const optKey = 'show_component_' + c.id;
        const next = visibility[c.id] ? '1' : '0';
        const initVal = initialVis[c.id] ? '1' : '0';
        const prev = uci.get(UCI_PACKAGE, section_id, optKey);
        if (next !== initVal) {
          uci.set(UCI_PACKAGE, section_id, optKey, next);
        } else if (prev !== undefined && prev !== next) {
          const origVal = baseValues ? baseValues[optKey] : undefined;
          if (origVal === undefined || origVal === null || origVal === '') {
            if (typeof uci.unset === 'function') {
              uci.unset(UCI_PACKAGE, section_id, optKey);
            }
          } else {
            uci.set(UCI_PACKAGE, section_id, optKey, next);
          }
        }
      }
    });
  }
  wrapper._syncToUci = syncToUci;

  function renderList() {
    listEl.innerHTML = '';
    ALL_COMPONENTS.forEach(function (c, _idx) {
      const isVisible = Boolean(visibility[c.id]);
      const isFixed = Boolean(c.fixed);

      const row = E('div', {
        class: 'tachyon-settings-list-row' + (isVisible ? '' : ' is-hidden'),
      });

      const toggleBtn = E('button', {
        type: 'button',
        title: isFixed
          ? _('Always visible')
          : isVisible
            ? _('Click to hide')
            : _('Click to show'),
        style: [
          'width:22px;height:22px;padding:0;border-radius:6px;border:2px solid;',
          'display:flex;align-items:center;justify-content:center;',
          'font-size:13px;font-weight: 600;line-height:1;cursor:',
          isFixed ? 'default;' : 'pointer;',
          'flex-shrink:0;',
          isFixed || isVisible
            ? 'border:1px solid rgba(10,132,255,0.45);background:rgba(10,132,255,0.2);color:#64d2ff;'
            : 'border:1px solid rgba(255,255,255,0.16);background:rgba(255,255,255,0.03);color:transparent;',
        ].join(''),
      });
      const checkIcon =
        typeof main !== 'undefined' && main.renderCheckIcon
          ? main.renderCheckIcon(12)
          : renderFallbackCheckSvg(12);
      toggleBtn.appendChild(checkIcon);
      if (isFixed) toggleBtn.disabled = true;

      if (!isFixed) {
        toggleBtn.addEventListener('click', function (ev) {
          ev.preventDefault();
          visibility[c.id] = !visibility[c.id];
          syncToUci();
          renderList();
        });
      }

      const textWrap = E(
        'div',
        { style: 'flex:1;min-width:0;line-height:1.3;' },
        [
          E(
            'div',
            {
              style: 'font-weight:600;font-size:0.875rem;color:inherit;',
            },
            c.label,
          ),
          E(
            'div',
            {
              style: 'font-size:0.75rem;opacity:0.75;',
            },
            c.desc,
          ),
        ],
      );

      row.appendChild(toggleBtn);
      row.appendChild(textWrap);
      listEl.appendChild(row);
    });
  }

  renderList();
  wrapper._vis = Object.assign({}, visibility);

  wrapper.appendChild(listEl);
  return wrapper;
}

function preserveHiddenTabOptions(section) {
  // LuCI CBIAbstractValue initializes `retain = false`, so dependency-hidden or
  // inactive options trigger `uci.unset` unless `retain` is forced to `true`.
  if (!section || !Array.isArray(section.children)) return;
  for (const opt of section.children) {
    if (
      !opt ||
      opt.disable ||
      typeof opt.option !== 'string' ||
      opt.option.startsWith('_')
    ) {
      continue;
    }
    opt.retain = true;
  }
}

function createKeeneticPoliciesOption(section, capabilities, proxy, dns) {
  const option = section.taboption(
    'network',
    form.Value,
    'keenetic_policy_mode',
    _tr('Политики доступа Keenetic', 'Keenetic connection policies'),
    _tr(
      'Назначайте устройства политикам в Keenetic. Выбор действует для новых соединений и DNS на выбранных интерфейсах. Глобальные исключения сохраняют приоритет.',
      'Assign devices in Keenetic. Selection applies to new connections and DNS on the chosen interfaces. Global exclusions still take priority.',
    ),
  );
  option.retain = true;
  // The main map compares the single mode value. The selection can change
  // while the mode remains "selected", so compare both values in save().
  option.forcewrite = true;
  const load = option.load;
  option.load = async function (id) {
    await capabilities?.loadPlatform?.();
    return load?.call(this, id);
  };
  option.checkDepends = () => Boolean(capabilities?.keeneticPolicies);
  let editor;
  const controls = {};
  const policyHint = _tr(
    'Для выбранных политик укажите TProxy и режим DNS redirect.',
    'Selected policies require TProxy and DNS redirect.',
  );
  const kernelHint = _tr(
    'Ядро роутера не поддерживает eBPF TC.',
    'The router kernel does not support eBPF TC.',
  );
  function restriction(key, value, selected) {
    if (
      key === 'proxy_mode' &&
      value === 'ebpf' &&
      capabilities.keeneticEbpfSupported === false
    )
      return kernelHint;
    if (selected && value !== (key === 'proxy_mode' ? 'tproxy' : 'redirect'))
      return policyHint;
    return '';
  }
  // LuCI may render the three widgets in any order, before mounting the map.
  // Keep the user's current values visible and never change them implicitly.
  function updateModes(selected) {
    for (const [key, control] of Object.entries(controls)) {
      for (const choice of control.options) {
        const reason = restriction(key, choice.value, selected);
        choice.disabled = Boolean(reason);
        choice.title = reason;
      }
    }
  }
  for (const field of [proxy, dns]) {
    if (!field) continue;
    const render = field.renderWidget;
    field.renderWidget = function (id, ...args) {
      const node = render.call(this, id, ...args);
      if (!option.checkDepends()) return node;
      const select = node.querySelector('select');
      if (!select) return node;
      controls[field.option] = select;
      if (field === proxy) {
        this.description = _tr(
          'На Keenetic режим TProxy использует iptables. Для выбора отдельных политик нужен TProxy.',
          'Keenetic uses iptables for TProxy. Selecting individual policies requires TProxy.',
        );
        const tproxy = [...select.options].find(
          (item) => item.value === 'tproxy',
        );
        if (tproxy) tproxy.textContent = 'TProxy + iptables';
        if (capabilities.keeneticEbpfSupported === false)
          node.appendChild(
            E('div', { class: 'cbi-value-description' }, kernelHint),
          );
      }
      updateModes(
        (editor?.mode.value ??
          uci.get(UCI_PACKAGE, id, 'keenetic_policy_mode')) === 'selected',
      );
      return node;
    };
  }
  option.renderWidget = function (id) {
    if (!option.checkDepends()) return E('span');
    const storedIds = () => {
      const raw = uci.get(UCI_PACKAGE, id, 'keenetic_policy_ids');
      return Array.isArray(raw) ? raw : raw ? [raw] : [];
    };
    const chosen = new Set(storedIds());
    const storedMode = () =>
      uci.get(UCI_PACKAGE, id, 'keenetic_policy_mode') || 'all';
    const mode = E(
      'select',
      { class: 'cbi-input-select', 'aria-label': option.title },
      [
        E('option', { value: 'all' }, _tr('Все политики', 'All policies')),
        E(
          'option',
          { value: 'selected' },
          _tr('Только выбранные', 'Selected policies only'),
        ),
      ],
    );
    mode.value = storedMode() === 'selected' ? 'selected' : 'all';
    const refresh = E(
      'button',
      { type: 'button', class: 'cbi-button cbi-button-neutral' },
      _tr('Обновить', 'Refresh'),
    );
    const status = E('div', {
      role: 'status',
      style: 'overflow-wrap:anywhere',
    });
    const choices = E('div', { style: 'display:grid;gap:.45rem' });
    const panel = E('div', { style: 'margin-top:.65rem;min-width:0' }, [
      refresh,
      status,
      choices,
    ]);
    const busy = _tr(
      'Получаем политики Keenetic…',
      'Reading Keenetic policies…',
    );
    const unavailable = _tr(
      'Список недоступен. Проверьте RCI и обновите список.',
      'Unable to read policies. Check RCI and refresh.',
    );
    const selectOne = _tr(
      'Выберите хотя бы одну политику.',
      'Select at least one policy.',
    );
    let ready = false;
    let blocked = new Set();
    function show(data) {
      ready = data.status === 'ok';
      const policies = Array.isArray(data.policies) ? data.policies : [];
      blocked = new Set(data.removed || []);
      const messages = [];
      if (!ready) {
        const errors = {
          token_required: _tr(
            'Keenetic требует авторизацию.',
            'Keenetic requires authentication.',
          ),
          access_denied: _tr(
            'Keenetic отклонил запрос. Проверьте права токена.',
            'Keenetic rejected the request. Check token permissions.',
          ),
          invalid_token_file: _tr(
            'Не удалось прочитать файл токена.',
            'Cannot read the token file.',
          ),
          invalid_response: _tr(
            'Keenetic вернул некорректный ответ.',
            'Invalid response from Keenetic.',
          ),
          state_error: _tr(
            'Не удалось прочитать или сохранить список удалённых политик. Проверьте хранилище Tachyon.',
            'Cannot read or save removed policies. Check Tachyon storage.',
          ),
        };
        messages.push(errors[data.status] || unavailable);
        if (
          ['token_required', 'access_denied', 'invalid_token_file'].includes(
            data.status,
          )
        ) {
          messages.push(
            _tr(
              'На роутере по SSH выполните tachyon keenetic-token, затем обновите список.',
              'Run tachyon keenetic-token over SSH on the router, then refresh.',
            ),
          );
        }
        if (data.stale)
          messages.push(
            _tr(
              'Предыдущий список доступен только для чтения.',
              'Showing the previous list in read-only mode.',
            ),
          );
      } else if (!policies.length) {
        messages.push(
          _tr('В Keenetic пока нет политик.', 'No policies found in Keenetic.'),
        );
      }
      if (data.apply_failed)
        messages.push(
          _tr(
            'Проверьте правила перехвата. Последнее применение завершилось ошибкой.',
            'Last apply failed. Check interception rules.',
          ),
        );
      const rows = new Map(policies.map((p) => [p.id, p]));
      for (const saved of chosen)
        if (!rows.has(saved)) {
          rows.set(saved, { id: saved });
          blocked.add(saved);
        }
      if (ready && blocked.size)
        messages.push(
          _tr(
            'Политика исчезла. Сначала сохраните настройки без неё. Затем её можно выбрать заново.',
            'A policy disappeared. Save without it before selecting it again.',
          ),
        );
      const inactive = _tr(
        'У политики нет метки. Активируйте её в Keenetic или снимите флажок.',
        'This policy has no mark. Activate it in Keenetic or deselect it.',
      );
      if (ready && policies.some((p) => p.mark === 0 && chosen.has(p.id)))
        messages.push(inactive);
      choices.replaceChildren();
      for (const [key, p] of rows) {
        if (p.mark === 0) blocked.add(key);
        const box = E('input', { type: 'checkbox', value: key });
        box.checked = chosen.has(key);
        box.disabled = !ready || (blocked.has(key) && !box.checked);
        box.addEventListener('change', () => {
          if (box.checked) chosen.add(key);
          else chosen.delete(key);
          if (blocked.has(key)) box.disabled = true;
        });
        const label = p.description ? p.description + ' · ' + key : key;
        const row = E(
          'label',
          {
            style:
              'display:flex;align-items:baseline;gap:.55rem;overflow-wrap:anywhere;flex-wrap:wrap',
          },
          [
            box,
            E('span', { style: 'flex:1;min-width:6em' }, [
              document.createTextNode(label),
            ]),
          ],
        );
        if (p.mark === 0) {
          row.appendChild(E('small', {}, _tr('Нет метки', 'No mark')));
        }
        if (data.excluded?.includes(key)) {
          row.appendChild(
            E(
              'small',
              {},
              _tr('Есть ручные исключения', 'Manual exclusions apply'),
            ),
          );
        }
        if (Number.isInteger(data.applied?.[key])) {
          row.appendChild(
            E('code', {}, '0x' + Number(data.applied[key]).toString(16)),
          );
        }
        choices.appendChild(row);
      }
      status.textContent = messages.join(' ');
    }
    async function read(manual) {
      if (refresh.disabled) return;
      ready = false;
      refresh.disabled = true;
      status.textContent = busy;
      choices.replaceChildren();
      try {
        const args = ['get_keenetic_policies'];
        if (manual) args.push('refresh');
        const result = await fs.exec('/usr/bin/tachyon', args);
        show(result?.code === 0 ? JSON.parse(result.stdout) : {});
      } catch {
        show({});
      } finally {
        refresh.disabled = false;
      }
    }
    const change = () => {
      panel.hidden = mode.value === 'all';
      updateModes(!panel.hidden);
      if (!panel.hidden) void read(false);
    };
    refresh.addEventListener('click', () => read(true));
    mode.addEventListener('change', change);
    change();
    editor = {
      mode,
      save() {
        const selected = mode.value === 'selected';
        for (const key of ['proxy_mode', 'entware_dns_mode']) {
          const value = controls[key]?.value || uci.get(UCI_PACKAGE, id, key);
          const reason = value && restriction(key, value, selected);
          if (reason) throw new TypeError(reason);
        }
        if (selected) {
          if (!ready) throw new TypeError(status.textContent || unavailable);
          if (!chosen.size) throw new TypeError(selectOne);
          if ([...chosen].some((key) => blocked.has(key)))
            throw new TypeError(status.textContent || selectOne);
        }
        const stored = storedIds();
        if (storedMode() !== mode.value)
          uci.set(UCI_PACKAGE, id, 'keenetic_policy_mode', mode.value);
        if (
          selected &&
          (chosen.size !== stored.length || stored.some((v) => !chosen.has(v)))
        )
          uci.set(UCI_PACKAGE, id, 'keenetic_policy_ids', [...chosen]);
        else if (!selected) {
          if (stored.length) uci.unset(UCI_PACKAGE, id, 'keenetic_policy_ids');
          chosen.clear();
        }
      },
    };
    panel.appendChild(E('div', { class: 'cbi-value-description' }, policyHint));
    return E('div', {}, [mode, panel]);
  };
  option.parse = async function () {
    if (option.checkDepends()) editor?.save();
  };
}

function createSettingsContent(section, capabilities) {
  section.tab(
    'navigation',
    _tr('Дашборд и интерфейс', 'Dashboard & Interface'),
  );
  section.tab('dns', _tr('DNS и защита', 'DNS & Protection'));
  section.tab('network', _tr('Сеть и TUN', 'Network & TUN'));
  section.tab('services', _tr('Сервисы и порты', 'Services & Ports'));
  section.tab('updates', _tr('Обновления списков', 'Lists & Presets'));
  section.tab('ai', _tr('ИИ и Watchdog', 'AI & Watchdog'));
  section.tab('advanced', _tr('Расширенные настройки', 'Advanced Settings'));

  // ── Navigation & Menu Settings ──────────────────────────────────────────

  const uiQuickOpt = section.taboption(
    'navigation',
    form.DummyValue,
    '_ui_quick_controls_widget',
    _tr('Внешний вид и навигация', 'Appearance & Navigation'),
    _tr(
      'Мгновенное переключение режима интерфейса, расположения меню и верхней панели управления.',
      'Instantly switch interface mode, navigation bar position, and top toolbar layout.',
    ),
  );
  uiQuickOpt.renderWidget = function (section_id) {
    return createInterfaceQuickControlsWidget(section_id);
  };
  uiQuickOpt.write = function () {};
  uiQuickOpt.remove = function () {};

  const routerNameOpt = section.taboption(
    'navigation',
    form.Value,
    'router_name',
    _tr('Название роутера', 'Router Name'),
    _tr(
      'Своё название роутера, отображаемое в заголовке вкладки браузера и рядом с надписью Tachyon в верхнем меню.',
      'Custom router name displayed in the browser tab title and next to Tachyon in the navigation header.',
    ),
  );
  routerNameOpt.placeholder = _tr(
    'Домашний роутер / Офис / Дача',
    'Home Router / Office / Dacha',
  );
  routerNameOpt.rmempty = true;
  routerNameOpt.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (val) {
      uci.set(UCI_PACKAGE, section_id, 'router_name', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'router_name');
    }
  };
  routerNameOpt.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'router_name');
  };

  const uiThemeOpt = section.taboption(
    'navigation',
    form.DummyValue,
    '_ui_theme_widget',
    _tr('Цветовая тема интерфейса', 'Interface Color Theme'),
    _tr(
      'Выбор одной из 12 готовых тем оформления или создание собственной палитры с импортом JSON.',
      'Choose one of 12 built-in themes or build your own palette with JSON import.',
    ),
  );
  uiThemeOpt.renderWidget = function () {
    if (main && typeof main.renderThemeSettingsCard === 'function') {
      return main.renderThemeSettingsCard();
    }
    return E('div', {}, '');
  };
  uiThemeOpt.write = function () {};
  uiThemeOpt.remove = function () {};

  const panelAuthOpt = section.taboption(
    'navigation',
    form.DummyValue,
    '_panel_auth_widget',
    _tr('Авторизация и пароль панели', 'Panel Login & Password'),
    _tr(
      'Настройка входа в панель Tachyon: учётные данные роутера (LuCI) по умолчанию или отдельный логин и пароль.',
      'Configure Tachyon panel login: router (LuCI) credentials by default or a separate username and password.',
    ),
  );
  panelAuthOpt.renderWidget = function () {
    if (main && typeof main.renderPanelAuthSettingsCard === 'function') {
      return main.renderPanelAuthSettingsCard();
    }
    return E('div', {}, '');
  };
  panelAuthOpt.write = function () {};
  panelAuthOpt.remove = function () {};

  const dashLayoutOpt = section.taboption(
    'navigation',
    form.Value,
    '_dashboard_layout_widget',
    _tr('Виджеты и пресеты дашборда', 'Dashboard Widgets & Presets'),
    _tr(
      'Выберите один из 5 готовых пресетов дашборда или настройте вид отображения, ширину (100% / 50%), видимость и расположение каждого виджета на 2-колоночном макете.',
      'Select one of 5 dashboard presets or customize the display view, width (100% / 50%), visibility, and placement of every widget on the 2-column layout.',
    ),
  );
  dashLayoutOpt.renderWidget = function (section_id) {
    if (main && typeof main.renderDashboardLayoutSettingsPanel === 'function') {
      return main.renderDashboardLayoutSettingsPanel(section_id);
    }
    return E('div', {}, '');
  };
  dashLayoutOpt.formvalue = function (section_id) {
    const el = document.getElementById('dashboard-layout-editor-' + section_id);
    return el && el._layoutConfig ? JSON.stringify(el._layoutConfig) : '';
  };
  dashLayoutOpt.write = function (_section_id) {};
  dashLayoutOpt.remove = function () {};

  let o = section.taboption(
    'navigation',
    form.ListValue,
    'default_tab',
    _tr('Вкладка по умолчанию при входе', 'Default Tab on Startup'),
    _tr(
      'Выберите, какая вкладка открывается автоматически при входе в Tachyon.',
      'Select which tab opens automatically when entering Tachyon.',
    ),
  );
  o.value('dashboard', _tr('Дашборд', 'Dashboard'));
  o.value('section', _tr('Секции', 'Sections'));
  o.value('server', _tr('Серверы', 'Servers'));
  o.value('profile', _tr('Семейные профили', 'Family Profiles'));
  o.value('schedule', _tr('Родительский контроль', 'Parental Control'));
  o.value('monitoring', _tr('Мониторинг', 'Monitoring'));
  o.value('diagnostic', _tr('Диагностика', 'Diagnostics'));
  o.value('updates', _tr('Компоненты', 'Components'));
  o.value('settings', _tr('Настройки', 'Settings'));
  o.value('telegram', _tr('Телеграм-бот', 'Telegram Bot'));
  o.default = 'dashboard';
  o.rmempty = false;

  const tabsOrderOpt = section.taboption(
    'navigation',
    form.DummyValue,
    '_tabs_order_widget',
    _tr('Порядок и видимость вкладок меню', 'Tab Order & Visibility'),
    _tr(
      'Настройте порядок и видимость вкладок главного меню. Используйте стрелки для перемещения и переключатели для показа/скрытия.',
      'Customize the order and visibility of tabs in the main navigation menu. Use the arrows to reorder and checkboxes to show or hide tabs.',
    ),
  );
  tabsOrderOpt.renderWidget = function (section_id) {
    return createMenuTabsOrderWidget(this, section_id);
  };
  tabsOrderOpt.write = function () {};
  tabsOrderOpt.remove = function () {};

  const compVisOpt = section.taboption(
    'navigation',
    form.Value,
    '_components_visibility_widget',
    _tr('Видимость карточек компонентов', 'Component Cards Visibility'),
    _tr(
      'Настройте, какие карточки компонентов отображаются во вкладке «Компоненты».',
      'Customize which component cards are displayed in the Components tab. Checkboxes show or hide components.',
    ),
  );
  compVisOpt.renderWidget = function (section_id) {
    return createComponentsVisibilityWidget(this, section_id);
  };
  compVisOpt.formvalue = function (section_id) {
    const el = document.getElementById(
      'components-visibility-widget-' + section_id,
    );
    return el ? JSON.stringify(el._vis) : '';
  };
  compVisOpt.write = function (_section_id) {
    // UCI is written directly by syncToUci() inside the widget on every interaction.
  };
  compVisOpt.remove = function () {};

  // ── DNS Settings ────────────────────────────────────────────────────────

  const dnsBenchmarkBtn = section.taboption(
    'dns',
    form.Button,
    '_dns_benchmark_btn',
    _('DNS Auto-Tuner & Benchmark'),
    _(
      'Automatically benchmark latency, packet loss, and reachability reliability of major DNS servers (UDP/DoH) from this router to find and apply the optimal configuration.',
    ),
  );
  dnsBenchmarkBtn.inputtitle = _('Auto-Tune & Benchmark DNS');
  dnsBenchmarkBtn.inputstyle = 'action important';
  dnsBenchmarkBtn.onclick = function () {
    if (main && typeof main.renderDnsBenchmarkModal === 'function') {
      main.renderDnsBenchmarkModal({
        onApplied: (rec) => {
          if (rec && rec.dns_type) {
            settingsDnsDynamicState.dnsType = String(rec.dns_type);
          }
          try {
            if (typeof uci.reset === 'function') uci.reset();
            if (typeof uci.unload === 'function') uci.unload(UCI_PACKAGE);
          } catch (_e) {}
        },
      });
    }
  };

  settingsDnsDynamicState.dnsType =
    uci.get(UCI_PACKAGE, 'settings', 'dns_type') || 'udp';

  const dnsSpeedController = dns_speed_test.createController();
  const dnsSpeedOption = section.taboption(
    'dns',
    form.DummyValue,
    '_dns_speed_test',
    _('DNS speed test'),
    _(
      'Test the selected Main, Bootstrap, and Fallback DNS servers from this router without changing settings. Click a ping for details.',
    ),
  );
  dnsSpeedOption.renderWidget = function (section_id) {
    return dnsSpeedController.renderToolbar(() => {
      const protocol =
        dnsTypeOption.formvalue(section_id) ||
        settingsDnsDynamicState.dnsType ||
        'udp';
      const mainServers =
        protocol === 'doh' ||
        protocol === 'udp' ||
        protocol === 'dot' ||
        protocol === 'doq'
          ? optionListValues(dnsOption, section_id)
          : [];
      const udpServers = [
        ...optionListValues(bootstrapOption, section_id),
        ...optionListValues(fallbackDnsOption, section_id),
      ];
      return {
        protocol,
        servers: mainServers,
        udp_servers: udpServers,
      };
    });
  };
  dnsSpeedOption.write = function () {};
  dnsSpeedOption.remove = function () {};

  o = section.taboption(
    'dns',
    form.ListValue,
    'dns_type',
    _('DNS Protocol Type'),
    _('Select DNS protocol to use'),
  );
  o.value('doh', _('DNS over HTTPS (DoH)'));
  o.value('dot', _('DNS over TLS (DoT)'));
  o.value('doq', _('DNS over QUIC (DoQ)'));
  o.value('udp', _('UDP (Unprotected DNS)'));
  o.default = 'udp';
  o.rmempty = false;

  const dnsTypeOption = o;

  o = section.taboption(
    'dns',
    form.ListValue,
    'dns_upstream_mode',
    _('Upstream Mode'),
    _(
      'Sequential: failover to the next server after N failures. Parallel: aggressive failover — switches in seconds (1 failure = switch), best if your ISP blocks DoH/DoT.',
    ),
  );
  o.value('sequential', _('Sequential (one active at a time)'));
  o.value('parallel', _('Parallel (fast failover, ≤3 s)'));
  o.default = 'sequential';
  o.rmempty = false;

  const dnsModeOption = o;

  const dnsOption = section.taboption(
    'dns',
    form.DynamicList,
    'dns_server',
    _('DNS Servers'),
    _(
      'Main DNS server. If multiple servers are selected, a timeout switches to a backup.',
    ),
  );
  dnsOption.speedTestController = dnsSpeedController;
  configureDnsDynamicList(
    dnsOption,
    (_section_id) => {
      const liveType =
        (typeof dnsTypeOption.formvalue === 'function' &&
          dnsTypeOption.formvalue(_section_id)) ||
        uci.get('tachyon', _section_id, 'dns_type') ||
        settingsDnsDynamicState.dnsType ||
        'udp';
      settingsDnsDynamicState.dnsType = liveType;
      return getDnsServerChoices(liveType);
    },
    '77.88.8.8',
  );

  const bootstrapOption = section.taboption(
    'dns',
    form.DynamicList,
    'bootstrap_dns_server',
    _('Bootstrap DNS Servers'),
    _(
      'DNS server used to obtain IP addresses for upstream DNS and proxies. If multiple servers are selected, a timeout switches to a backup.',
    ),
  );
  bootstrapOption.speedTestController = dnsSpeedController;
  configureDnsList(
    bootstrapOption,
    main.BOOTSTRAP_DNS_SERVER_OPTIONS,
    '77.88.8.8',
  );

  const fallbackDnsOption = section.taboption(
    'dns',
    form.DynamicList,
    'dns_fallback_server',
    _('Fallback DNS Servers'),
    _(
      'Plain-UDP DNS servers used as a last resort when all primary DNS fail. These are always unencrypted (no DoH/DoT). Example: 1.1.1.1, 8.8.8.8. Unlike the ISP fallback toggle, these are your own chosen servers.',
    ),
  );
  fallbackDnsOption.speedTestController = dnsSpeedController;
  configureDnsList(fallbackDnsOption, main.BOOTSTRAP_DNS_SERVER_OPTIONS, '');
  fallbackDnsOption.rmempty = true;
  fallbackDnsOption.default = [];
  fallbackDnsOption.validate = function (_section_id, value) {
    const normalized = `${value || ''}`.trim();
    if (!normalized) return true; // allow empty list
    // Fallback servers are plain-UDP only — reject DoH/DoT/DoQ URLs and
    // path-style DoH (e.g. "cloudflare-dns.com/dns-query"). This mirrors
    // the backend validator.uc check so the user gets immediate feedback.
    if (normalized.includes('://'))
      return _(
        'Fallback DNS servers must be plain UDP (IP or hostname). DoH/DoT URLs are not allowed here.',
      );
    if (normalized.includes('/'))
      return _(
        'Fallback DNS servers must be plain UDP (IP or hostname). Path-style DoH (e.g. domain/path) is not allowed here.',
      );
    const validation = main.validateDNS(normalized);
    return validation.valid ? true : validation.message;
  };

  dnsTypeOption.onchange = function (_ev, section_id, value) {
    const newType = value || 'udp';
    if (newType === settingsDnsDynamicState.dnsType) return;
    settingsDnsDynamicState.dnsType = newType;
    dnsSpeedController.refresh();

    const widget = settingsDnsDynamicState.widget;
    if (widget) {
      const servers =
        main.DNS_SERVERS_BY_PROTOCOL[newType] ||
        main.DNS_SERVERS_BY_PROTOCOL.udp;
      const defaultLabels = {};
      Object.entries(servers).forEach(([v, l]) => {
        defaultLabels[v] = _(l);
      });
      const defaultServers = getDefaultDnsServers(newType);
      widget.choices = defaultLabels;
      widget.setValue(defaultServers);
    }

    const refreshers = settingsDnsDynamicState.refreshers.get(section_id);
    if (refreshers) {
      refreshers.forEach((fn) => {
        if (fn() === false) {
          refreshers.delete(fn);
        }
      });
      if (refreshers.size === 0) {
        settingsDnsDynamicState.refreshers.delete(section_id);
      }
    }
  };

  o = section.taboption(
    'dns',
    form.Flag,
    'fallback_wan_main',
    _('Enable WAN DNS Fallback for Main DNS'),
    _(
      "If all Main DNS fail 3 times, queries will be sent to your ISP's DNS in plaintext. Only use as a last resort to prevent complete internet loss.",
    ),
  );
  o.default = o.disabled;
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.Flag,
    'fallback_wan_bootstrap',
    _('Enable WAN DNS Fallback for Bootstrap DNS'),
    _(
      "If all Bootstrap DNS fail 3 times, queries will be sent to your ISP's DNS in plaintext. Only use as a last resort to prevent complete internet loss.",
    ),
  );
  o.default = o.disabled;
  o.rmempty = false;

  // Timing controls — hidden only when there is a single server to fail over from.
  function configureTimingVisibility(opt) {
    opt.retain = true;
    opt.checkDepends = function (section_id) {
      return (
        optionListValues(dnsOption, section_id).length > 1 ||
        optionListValues(bootstrapOption, section_id).length > 1 ||
        optionListValues(fallbackDnsOption, section_id).length > 0
      );
    };
  }

  o = section.taboption(
    'dns',
    form.Value,
    'dns_check_interval',
    _('DNS Check Interval'),
    _('How often to check the active DNS servers.'),
  );
  configureDnsDuration(o, '30s', dnsOption, bootstrapOption, fallbackDnsOption);
  configureTimingVisibility(o);

  o = section.taboption(
    'dns',
    form.Value,
    'dns_recovery_check_interval',
    _('Higher-priority DNS Check'),
    _('How often to check whether a higher-priority DNS server has recovered.'),
  );
  configureDnsDuration(o, '60s', dnsOption, bootstrapOption, fallbackDnsOption);
  configureTimingVisibility(o);

  o = section.taboption(
    'dns',
    form.Value,
    'dns_check_timeout',
    _('DNS Unavailability Timeout'),
    _(
      'Maximum time to wait for example.com to resolve during a DNS health check.',
    ),
  );
  configureDnsDuration(o, '2s', dnsOption, bootstrapOption, fallbackDnsOption);
  configureTimingVisibility(o);

  o = section.taboption(
    'dns',
    form.Value,
    'dns_failure_threshold',
    _('DNS Failures Before Switching'),
    _(
      'Number of consecutive failed checks required before switching DNS servers.',
    ),
  );
  o.default = '3';
  o.rmempty = false;
  o.datatype = 'range(1, 10)';
  configureDnsFailoverVisibility(
    o,
    dnsOption,
    bootstrapOption,
    fallbackDnsOption,
  );
  configureTimingVisibility(o);

  o = section.taboption(
    'dns',
    form.Value,
    'dns_recovery_threshold',
    _('DNS Successful Checks Before Recovery'),
    _(
      'Number of consecutive successful checks required before returning to a higher-priority DNS server.',
    ),
  );
  o.default = '3';
  o.rmempty = false;
  o.datatype = 'range(1, 10)';
  configureDnsFailoverVisibility(
    o,
    dnsOption,
    bootstrapOption,
    fallbackDnsOption,
  );
  configureTimingVisibility(o);

  o = section.taboption(
    'dns',
    form.Value,
    'dns_rewrite_ttl',
    _('DNS Rewrite TTL'),
    _('Time in seconds for DNS record caching (default: 60)'),
  );
  o.default = '60';
  o.rmempty = false;
  o.validate = function (section_id, value) {
    if (!value) {
      return _('TTL value cannot be empty');
    }

    const ttl = parseInt(value);
    if (isNaN(ttl) || ttl < 0) {
      return _('TTL must be a positive number');
    }

    return true;
  };

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_turbo_cache',
    _('DNS Turbo Cache'),
    _(
      'Keeps FakeIP cache persistent across reboots and pre-resolves popular blocked domains on startup so first-visit latency is 0\u00a0ms.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  const isEntwareRuntime = () =>
    Boolean(
      capabilities?.platform_info?.is_entware ||
        (typeof main.isEntwarePlatform === 'function' &&
          main.isEntwarePlatform(capabilities?.platform_info)),
    );

  const isKeeneticRuntime = () =>
    Boolean(
      capabilities?.platform_info?.is_keenetic ||
        (typeof main.isKeeneticPlatform === 'function' &&
          main.isKeeneticPlatform(capabilities?.platform_info)),
    );

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_local_cache',
    _('Local DNS Cache'),
    _(
      'Enables high-capacity local DNS caching in dnsmasq to accelerate DNS queries and absorb transient latency during service restarts.',
    ),
  );
  o.default = '0';
  o.rmempty = false;
  o.retain = true;
  o.checkDepends = function () {
    return !isEntwareRuntime();
  };

  o = section.taboption(
    'dns',
    form.Value,
    'dns_cache_size',
    _('DNS Cache Size (entries)'),
    _(
      'Maximum number of cached domain entries in dnsmasq (default: 10000 ≈ 1.2 MB RAM). Memory is allocated dynamically per request (~120 B per domain), not pre-allocated upfront. Recommended: 10000 for routers with ≥128 MB RAM, 2500–5000 for 64 MB devices.',
    ),
  );
  o.depends('dns_local_cache', '1');
  o.default = '10000';
  o.datatype = 'uinteger';
  o.placeholder = '10000';
  o.rmempty = true;
  o.retain = true;
  const origDnsCacheCheckDepends = o.checkDepends;
  o.checkDepends = function (section_id) {
    if (isEntwareRuntime()) return false;
    return typeof origDnsCacheCheckDepends === 'function'
      ? origDnsCacheCheckDepends.call(this, section_id)
      : true;
  };

  const originalDnsCacheRenderWidget = o.renderWidget;
  o.renderWidget = function (section_id, option_index, cfgvalue) {
    const node = originalDnsCacheRenderWidget.call(
      this,
      section_id,
      option_index,
      cfgvalue,
    );
    const input =
      node && typeof node.querySelector === 'function'
        ? node.querySelector('input')
        : node;

    const calcNode = document.createElement('div');
    calcNode.className = 'cbi-value-description';
    calcNode.style.marginTop = '4px';
    calcNode.style.fontSize = '12px';

    const updateCalc = () => {
      const rawVal =
        input && input.value !== undefined && input.value !== ''
          ? input.value
          : cfgvalue || 10000;
      const val = parseInt(rawVal, 10);
      if (isNaN(val) || val <= 0) {
        calcNode.textContent = _('Local DNS caching disabled (0 entries)');
        return;
      }
      const bytes = val * 120;
      const sizeText =
        bytes < 1024 * 1024
          ? (bytes / 1024).toFixed(0) + ' KB'
          : (bytes / (1024 * 1024)).toFixed(1) + ' MB';

      calcNode.innerHTML =
        _('Estimated RAM usage (max):') +
        ' <strong>~' +
        sizeText +
        '</strong> ' +
        "<span style='opacity: 0.8;'>(" +
        _('allocated dynamically on demand, not upfront') +
        ')</span>';
    };

    if (input && typeof input.addEventListener === 'function') {
      input.addEventListener('input', updateCalc);
      input.addEventListener('change', updateCalc);
    }
    updateCalc();

    if (node && typeof node.appendChild === 'function') {
      node.appendChild(calcNode);
    }
    return node;
  };

  // ─── Entware / Keenetic DNS Interception ─────────────────────────────────

  o = section.taboption(
    'dns',
    form.ListValue,
    'entware_dns_mode',
    _tr('Режим перехвата DNS (Entware)', 'Entware DNS Interception Mode'),
    _tr(
      'redirect — перехват DNS-запросов LAN через iptables без отключения штатного DNS роутера; override — прямой перехват на порту 53.',
      'redirect — intercepts LAN DNS queries via iptables without disabling the router built-in DNS; override — binds directly on port 53.',
    ),
  );
  o.value(
    'redirect',
    _tr(
      'redirect — перехват через iptables (без отключения штатного DNS)',
      'redirect — iptables redirect (keeps built-in router DNS)',
    ),
  );
  o.value(
    'override',
    _tr(
      'override — прямой перехват на порту 53',
      'override — direct listener on port 53',
    ),
  );
  o.default = 'redirect';
  const entwareDnsMode = o;
  o.rmempty = false;
  o.retain = true;
  o.checkDepends = function () {
    return isEntwareRuntime();
  };

  o = section.taboption(
    'dns',
    form.Value,
    'entware_dns_port',
    _tr('Локальный порт DNS (Entware)', 'Entware Local DNS Port'),
    _tr(
      'Порт, на котором ядро принимает перенаправленные DNS-запросы в режиме redirect (по умолчанию: 1053, диапазон 1..65535).',
      'Port where Tachyon Core receives redirected DNS queries in redirect mode (default: 1053, range 1..65535).',
    ),
  );
  o.default = '1053';
  o.placeholder = '1053';
  o.datatype = 'port';
  o.rmempty = false;
  o.retain = true;
  o.validate = function (_section_id, value) {
    if (typeof main.validateEntwareDnsPort === 'function') {
      return main.validateEntwareDnsPort(value);
    }
    const n = Number(String(value || '').trim());
    return Number.isInteger(n) && n >= 1 && n <= 65535
      ? true
      : _tr(
          'Порт должен быть в диапазоне 1..65535',
          'Port must be in range 1..65535',
        );
  };
  o.checkDepends = function () {
    return isEntwareRuntime();
  };

  // ─── Keenetic RCI Token ──────────────────────────────────────────────────

  function createKeeneticRciTokenWidget() {
    const wrap = E('div', {
      id: 'tachyon-keenetic-rci-token-widget',
      style: 'display:flex;flex-direction:column;gap:8px;max-width:680px;',
    });

    const row = E('div', {
      style: 'display:flex;flex-wrap:wrap;gap:8px;align-items:center;',
    });

    const input = E('input', {
      type: 'password',
      id: 'tachyon-keenetic-rci-token-input',
      class: 'cbi-input-text',
      placeholder: _tr('Токен доступа Keenetic', 'Keenetic access token'),
      autocomplete: 'new-password',
      style: 'min-width:280px;font-variant-numeric:tabular-nums;',
    });

    const btnSave = E(
      'button',
      { type: 'button', class: 'btn cbi-button cbi-button-positive' },
      _tr('Сохранить', 'Save'),
    );
    const btnRemove = E(
      'button',
      { type: 'button', class: 'btn cbi-button cbi-button-neutral' },
      _tr('Удалить', 'Remove'),
    );

    const statusEl = E('div', {
      style:
        'font-size:12px;line-height:1.45;opacity:0.9;white-space:pre-wrap;',
    });

    const hintEl = E(
      'div',
      {
        style:
          'font-size:12px;line-height:1.45;opacity:0.75;white-space:pre-wrap;',
      },
      _tr(
        'Создайте токен в веб-интерфейсе Keenetic: Пользователи → Токены доступа → Добавить токен.',
        'Create a token in the Keenetic web interface: Users → Access Tokens → Add Token.',
      ),
    );

    function setStatus(text, isError) {
      statusEl.textContent = text;
      statusEl.style.color = isError ? 'var(--tachyon-danger, #dc2626)' : '';
    }

    function describeToken(data) {
      if (data && data.has_token && data.valid) {
        return _tr('Токен задан и валиден', 'Token set and valid');
      }
      if (data && data.has_token) {
        return _tr('Токен задан, но невалиден', 'Token set but invalid');
      }
      return _tr('Токен не задан', 'Token not set');
    }

    function refreshStatus() {
      setStatus(_tr('Проверка статуса…', 'Checking status…'), false);
      fetch('/api/keenetic/rci-token', { credentials: 'same-origin' })
        .then(function (r) {
          return r.json();
        })
        .then(function (data) {
          if (!data || data.ok === false) {
            setStatus(
              _tr('Ошибка: ', 'Error: ') + ((data && data.error) || 'unknown'),
              true,
            );
            return;
          }
          const invalid = Boolean(data.has_token) && data.valid === false;
          setStatus(describeToken(data), invalid);
        })
        .catch(function (err) {
          setStatus(
            _tr('Ошибка: ', 'Error: ') +
              (err && err.message ? err.message : String(err)),
            true,
          );
        });
    }

    function submit(payload, busyText) {
      setStatus(busyText, false);
      fetch('/api/keenetic/rci-token', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      })
        .then(function (r) {
          return r.json();
        })
        .then(function (data) {
          if (!data || data.ok === false) {
            setStatus(
              _tr('Ошибка: ', 'Error: ') + ((data && data.error) || 'unknown'),
              true,
            );
            return;
          }
          if (typeof main.invalidateKeeneticPolicyChoices === 'function') {
            main.invalidateKeeneticPolicyChoices();
          }
          const invalid = Boolean(data.has_token) && data.valid === false;
          setStatus(describeToken(data), invalid);
          input.value = '';
        })
        .catch(function (err) {
          setStatus(
            _tr('Ошибка: ', 'Error: ') +
              (err && err.message ? err.message : String(err)),
            true,
          );
        });
    }

    btnSave.addEventListener('click', function () {
      const token = (input.value || '').trim();
      if (!token) {
        setStatus(_tr('Введите токен', 'Enter a token'), true);
        return;
      }
      submit({ token: token }, _tr('Сохранение токена…', 'Saving token…'));
    });

    btnRemove.addEventListener('click', function () {
      submit({ token: '' }, _tr('Удаление токена…', 'Removing token…'));
    });

    row.appendChild(input);
    row.appendChild(btnSave);
    row.appendChild(btnRemove);
    wrap.appendChild(row);
    wrap.appendChild(statusEl);
    wrap.appendChild(hintEl);

    refreshStatus();

    return wrap;
  }

  const keeneticRciTokenOpt = section.taboption(
    'dns',
    form.DummyValue,
    '_keenetic_rci_token',
    _tr('Токен доступа Keenetic (RCI)', 'Keenetic Access Token (RCI)'),
    _tr(
      'Токен для доступа к API Keenetic. Требуется для получения списка source_policies. Хранится в файле на устройстве (600) и никогда не отображается обратно.',
      'Token for the Keenetic API. Required to fetch source_policies. Stored in a file on the device (0600) and never echoed back.',
    ),
  );
  keeneticRciTokenOpt.checkDepends = function () {
    return isKeeneticRuntime();
  };
  keeneticRciTokenOpt.rawhtml = true;
  keeneticRciTokenOpt.cfgvalue = function () {
    return createKeeneticRciTokenWidget();
  };
  keeneticRciTokenOpt.renderWidget = function () {
    return createKeeneticRciTokenWidget();
  };

  // ─── DNS Strategy & FakeIP ───────────────────────────────────────────────

  o = section.taboption(
    'dns',
    form.ListValue,
    'dns_strategy',
    _tr('Приоритет DNS (IPv4 / IPv6)', 'DNS IPv4 / IPv6 Priority'),
    _tr(
      'Определяет приоритет DNS-запросов A (IPv4) и AAAA (IPv6). В режиме «Только IPv4 (без IPv6 на устройствах)» всегда используется только IPv4 (A).',
      'Controls DNS resolution priority between A (IPv4) and AAAA (IPv6) records. In IPv4 Only mode, IPv4-only DNS (A) is always enforced.',
    ),
  );
  o.value('prefer_ipv4', _tr('Приоритет IPv4', 'Prefer IPv4'));
  o.value('prefer_ipv6', _tr('Приоритет IPv6', 'Prefer IPv6'));
  o.value('ipv4_only', _tr('Только DNS IPv4 (A)', 'IPv4 only (A)'));
  o.value('ipv6_only', _tr('Только DNS IPv6 (AAAA)', 'IPv6 only (AAAA)'));
  o.default = 'prefer_ipv4';
  o.rmempty = false;
  o.depends('ipv6_mode', 'auto');
  o.depends('ipv6_mode', 'dual_stack');
  o.depends('ipv6_mode', 'tunnel_over_v4');
  // Keep user's saved dns_strategy if ipv6_mode is temporarily set to "off"
  o.remove = function () {};
  const dnsStrategyOrigRender = o.renderWidget;
  o.renderWidget = function (section_id, option_index, cfgvalue) {
    const node = dnsStrategyOrigRender.call(
      this,
      section_id,
      option_index,
      cfgvalue,
    );
    const val =
      cfgvalue != null
        ? String(cfgvalue)
        : String(this.cfgvalue(section_id) || 'prefer_ipv4');
    const warn = E(
      'div',
      {
        class: 'tachyon-ipv6-warning-banner',
        'data-tachyon-dns-ipv6-warning': '1',
      },
      _tr(
        'Внимание: стратегия «Только DNS IPv6 (AAAA)» отключает DNS-запросы IPv4 (A). Ресурсы без AAAA-записей перестанут открываться при отсутствии полной IPv6-связности.',
        'Warning: "IPv6 only (AAAA)" disables IPv4 (A) DNS lookups. Resources without AAAA records will fail to open unless end-to-end IPv6 connectivity is available.',
      ),
    );
    updateDnsIpv6OnlyWarningElement(warn, val);
    if (node && typeof node.appendChild === 'function') {
      node.appendChild(warn);
    }
    return node;
  };
  o.onchange = function (_ev, section_id, value) {
    if (typeof document !== 'undefined') {
      document
        .querySelectorAll('[data-tachyon-dns-ipv6-warning="1"]')
        .forEach((el) => updateDnsIpv6OnlyWarningElement(el, value));
    }
    refreshIpv6SummaryBanner(this.section, section_id);
  };

  const dnsStrategyLockedOpt = section.taboption(
    'dns',
    form.DummyValue,
    '_dns_strategy_ipv4_locked',
    _tr('Приоритет DNS (IPv4 / IPv6)', 'DNS IPv4 / IPv6 Priority'),
    _tr(
      'Пока выбран режим IPv6 «Только IPv4 (без IPv6 на устройствах)», ядро всегда использует только IPv4-резолв (A).',
      'While IPv6 mode is set to IPv4 Only (no IPv6 on LAN devices), the core always enforces IPv4-only DNS (A).',
    ),
  );
  dnsStrategyLockedOpt.depends('ipv6_mode', 'off');
  dnsStrategyLockedOpt.rawhtml = true;
  dnsStrategyLockedOpt.renderWidget = function () {
    return E(
      'div',
      { class: 'tachyon-ipv6-status-box' },
      E(
        'span',
        { class: 'tachyon-ipv6-status-pill' },
        _tr(
          'Только DNS IPv4 (A) — фиксировано в режиме «Только IPv4»',
          'IPv4 only (A) — locked in IPv4 Only mode',
        ),
      ),
    );
  };

  o = section.taboption(
    'dns',
    form.Flag,
    'fakeip_enabled',
    _tr('Включить FakeIP', 'Enable FakeIP'),
    _tr(
      'Выдаёт виртуальные IPv4/IPv6 адреса доменам для быстрой маршрутизации без задержки внешнего DNS. Выключение переводит DNS на прямой резолв.',
      'Assigns virtual IPv4/IPv6 addresses to domains for fast routing without waiting on external DNS. Disabling falls back to direct DNS resolution.',
    ),
  );
  o.default = '1';
  o.rmempty = false;
  o.onchange = function (_ev, section_id) {
    refreshIpv6SummaryBanner(this.section, section_id);
  };

  o = section.taboption(
    'dns',
    form.Value,
    'fakeip_inet4_range',
    _tr('Диапазон FakeIP IPv4 (CIDR)', 'FakeIP IPv4 Range (CIDR)'),
    _tr(
      'Подсеть IPv4 для виртуальных FakeIP-ответов (по умолчанию: 198.18.0.0/15). Не должна пересекаться с подсетью TUN IPv4.',
      'IPv4 CIDR range reserved for FakeIP responses (default: 198.18.0.0/15). Must not overlap with the TUN IPv4 subnet.',
    ),
  );
  o.depends('fakeip_enabled', '1');
  o.default = '198.18.0.0/15';
  o.placeholder = '198.18.0.0/15';
  o.rmempty = false;
  o.validate = function (section_id, value) {
    const trimmed = String(value || '').trim();
    if (!trimmed) {
      return _('This field is required');
    }
    const res = main.validateCidr(trimmed, 4);
    if (!res.valid) {
      return res.message;
    }
    const tun4 = readSectionSetting(
      this.section,
      section_id,
      'tun_inet4',
      '172.19.0.1/30',
    );
    if (tun4 && main.cidrsOverlap(trimmed, tun4)) {
      return _tr(
        'Диапазон FakeIP IPv4 не должен пересекаться с подсетью TUN IPv4',
        'FakeIP IPv4 range must not overlap with the TUN IPv4 subnet',
      );
    }
    return true;
  };

  o = section.taboption(
    'dns',
    form.Value,
    'fakeip_inet6_range',
    _tr('Диапазон FakeIP IPv6 (CIDR)', 'FakeIP IPv6 Range (CIDR)'),
    _tr(
      'Подсеть IPv6 для виртуальных FakeIP-ответов (по умолчанию: 2001:2::/48). Не должна пересекаться с подсетью TUN IPv6.',
      'IPv6 CIDR range reserved for FakeIP responses (default: 2001:2::/48). Must not overlap with the TUN IPv6 subnet.',
    ),
  );
  o.depends('fakeip_enabled', '1');
  o.default = '2001:2::/48';
  o.placeholder = '2001:2::/48';
  o.rmempty = false;
  o.onchange = function (_ev, section_id) {
    refreshIpv6SummaryBanner(this.section, section_id);
  };
  o.validate = function (section_id, value) {
    const trimmed = String(value || '').trim();
    if (!trimmed) {
      return _('This field is required');
    }
    const res = main.validateCidr(trimmed, 6);
    if (!res.valid) {
      return res.message;
    }
    const tun6 = readSectionSetting(
      this.section,
      section_id,
      'tun_inet6',
      'fdfe:dcba:9876::1/126',
    );
    if (tun6 && main.cidrsOverlap(trimmed, tun6)) {
      return _tr(
        'Диапазон FakeIP IPv6 не должен пересекаться с подсетью TUN IPv6',
        'FakeIP IPv6 range must not overlap with the TUN IPv6 subnet',
      );
    }
    return true;
  };

  o = section.taboption(
    'dns',
    form.DynamicList,
    'fakeip_exclude',
    _tr(
      'Исключения FakeIP (домены / подсети)',
      'FakeIP Exclude (Domains / Subnets)',
    ),
    _tr(
      'Домены и подсети (IPv4/IPv6), для которых не выдаются адреса FakeIP (например: lan, 192.168.0.0/16, fe80::/10).',
      'Domains or IPv4/IPv6 CIDRs excluded from FakeIP resolution (e.g. lan, 192.168.0.0/16, fe80::/10).',
    ),
  );
  o.depends('fakeip_enabled', '1');
  o.placeholder = 'example.com, 192.168.0.0/16, fe80::/10';
  o.rmempty = true;
  o.validate = function (_section_id, value) {
    const items = Array.isArray(value)
      ? value
      : value != null && `${value}`.trim() !== ''
        ? [`${value}`]
        : [];
    for (const raw of items) {
      const item = String(raw || '').trim();
      if (!item) continue;
      if (
        !main.validateDomain(item).valid &&
        !main.validateSubnet(item).valid &&
        !main.validateIPWithZone(item).valid
      ) {
        return _tr(
          `Некорректный домен или IP/CIDR: ${item}`,
          `Invalid domain or IP/CIDR entry: ${item}`,
        );
      }
    }
    return true;
  };

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_fastest_ip',
    _tr(
      'Выбирать быстрейший IP (dns.fastest_ip)',
      'Prefer Fastest IP (dns.fastest_ip)',
    ),
    _tr(
      'Проверяет доступность возвращённых DNS-адресов по TCP:443 (~200 мс) и ставит первый живой узел в начало списка, снижая подвисания на недоступных CDN-узлах.',
      'Probes resolved IPs over TCP:443 (~200 ms) and prioritizes the fastest reachable address, preventing hangs on unreachable CDN nodes.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.Value,
    'dns_fastest_ip_timeout_ms',
    _tr('Таймаут пробы быстрейшего IP (мс)', 'Fastest IP Probe Timeout (ms)'),
  );
  o.depends('dns_fastest_ip', '1');
  o.datatype = 'range(50,5000)';
  o.default = '200';
  o.rmempty = true;

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_reverse_mapping',
    _tr(
      'Обратное сопоставление DNS (dns.reverse_mapping)',
      'DNS Reverse Mapping (dns.reverse_mapping)',
    ),
    _tr(
      'Сохраняет соответствие между возвращёнными IP-адресами и исходными доменными именами для точной маршрутизации по доменам.',
      'Keeps a mapping between resolved IP addresses and original domain names for accurate domain-based routing.',
    ),
  );
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.DynamicList,
    'sniff_ips_excluded',
    _tr(
      'Исключённые IP для сниффера (sniff.ips_excluded)',
      'Sniffer Excluded IPs (sniff.ips_excluded)',
    ),
    _tr(
      'IP-адреса или подсети CIDR (например 203.0.113.10/32), для которых пропускается анализ заголовков TLS/HTTP.',
      'IP addresses or CIDRs (e.g. 203.0.113.10/32) excluded from TLS/HTTP protocol sniffing.',
    ),
  );
  o.rmempty = true;
  o.placeholder = '203.0.113.10/32';

  o = section.taboption(
    'dns',
    form.DynamicList,
    'sniff_domains_excluded',
    _tr(
      'Исключённые домены для сниффера (sniff.domains_excluded)',
      'Sniffer Excluded Domains (sniff.domains_excluded)',
    ),
    _tr(
      'Домены (например corp.example), для которых не выполняется подмена адреса по результатам сниффинга.',
      'Domains (e.g. corp.example) excluded from protocol sniffing domain overrides.',
    ),
  );
  o.rmempty = true;
  o.placeholder = 'corp.example';

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_strip_svcb_hints',
    _('Strip HTTPS/SVCB DNS hints'),
    _(
      'Suppress ECH/ALPN hints in HTTPS and SVCB DNS responses so clients do not negotiate alternate QUIC/ECH endpoints.',
    ),
  );
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_desync_doh_dot',
    _('DoH / DoT transport packet optimization'),
    _(
      'Route remote DoH and DoT upstream queries through the adaptive TCP fragmentation outbound instead of direct WAN.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_detour_enabled',
    _('DNS through proxy'),
    _('Route main DNS requests through the selected section.'),
  );
  configureDownloadViaProxyFlag(o, 'dns_detour_section');

  o = section.taboption(
    'dns',
    form.ListValue,
    'dns_detour_section',
    _('DNS requests through section'),
  );
  o.depends('dns_detour_enabled', '1');
  configureDownloadSectionOption(
    o,
    'dns_detour_section',
    capabilities,
    'dns_detour_enabled',
  );

  // Optimistic / Stale-while-revalidate DNS & RDRC cache
  o = section.taboption(
    'dns',
    form.Flag,
    'dns_optimistic',
    _tr('Оптимистичный DNS-кэш (optimistic)', 'Optimistic DNS Cache'),
    _tr(
      'Мгновенно отдаёт кэшированный DNS-ответ и обновляет запись в фоне.',
      'Serves cached DNS answers immediately while refreshing records asynchronously in the background.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.Value,
    'dns_optimistic_timeout',
    _tr(
      'Окно оптимистичного кэша (optimistic.timeout)',
      'Optimistic Cache Window',
    ),
    _tr(
      'Длительность хранения записей для фонового обновления (например: 1h, 24h).',
      'Maximum window to serve and refresh records in the background (e.g. 1h, 24h).',
    ),
  );
  o.depends('dns_optimistic', '1');
  o.placeholder = '24h';
  o.default = '24h';
  o.rmempty = true;

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_serve_stale',
    _tr(
      'Отдавать устаревшие записи при сбое (serve_stale)',
      'Serve Stale DNS on Upstream Failure',
    ),
    _tr(
      'Возвращает последнюю кэшированную запись, если все внешние DNS временно недоступны.',
      'Falls back to stale cached DNS entries if upstream resolvers fail.',
    ),
  );
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.Value,
    'dns_serve_stale_timeout',
    _tr(
      'Срок хранения устаревших записей (serve_stale.timeout)',
      'Serve Stale Window',
    ),
    _tr(
      'Максимальный возраст устаревших записей при недоступности DNS (например: 24h, 7d).',
      'Maximum age for stale cached DNS fallback (e.g. 24h, 7d).',
    ),
  );
  o.depends('dns_serve_stale', '1');
  o.placeholder = '7d';
  o.default = '7d';
  o.rmempty = true;

  o = section.taboption(
    'dns',
    form.Flag,
    'store_rdrc',
    _tr(
      'Сохранять RDRC-кэш маршрутизации (store_rdrc)',
      'Persist RDRC Routing Cache (store_rdrc)',
    ),
    _tr(
      'Кэширует сопоставление доменов и маршрутов в cache.db для быстрого старта и уменьшения повторных DNS-запросов.',
      'Persists rule-driven domain resolution decisions in cache.db for faster warm restarts and fewer redundant lookups.',
    ),
  );
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_mdns_enabled',
    _tr('Встроенный mDNS для зоны .local (dns.mdns)', 'Built-in mDNS (.local)'),
    _tr(
      'Прозрачно разрешает локальные .local имена через встроенный mDNS-резолвер ядра.',
      'Resolves local .local hostnames natively via the core mDNS engine.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_dhcp_fallback',
    _tr(
      'WAN DHCP резолвер по умолчанию (dns.dhcp)',
      'WAN DHCP DNS Resolver (dns.dhcp)',
    ),
    _tr(
      'Использует системный DHCP DNS провайдера вместо жёстко зашитого 77.88.8.8 при отсутствии пользовательского bootstrap DNS.',
      'Uses the WAN DHCP resolver dynamically instead of a hardcoded 77.88.8.8 fallback when custom bootstrap servers are omitted.',
    ),
  );
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.Flag,
    'dns_response_guard',
    _tr(
      'Проверка DNS-ответов (match_response guard)',
      'DNS Response Verification (match_response)',
    ),
    _tr(
      'Автоматически переотправляет запрос на удалённый DNS при обнаружении заданных RCODE или подставных IP-ответов.',
      'Re-routes DNS queries to remote resolvers when local responses match configured RCODEs or loopback/placeholder answers.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'dns',
    form.DynamicList,
    'dns_response_spoof_rcodes',
    _tr('RCODE для переотправки (response_rcode)', 'Trigger RCODEs'),
    _tr(
      'Коды DNS-ответа для повторного запроса через удалённый резолвер (например: NXDOMAIN, REFUSED, SERVFAIL).',
      'DNS response codes that trigger fallback to remote resolvers (e.g. NXDOMAIN, REFUSED, SERVFAIL).',
    ),
  );
  o.depends('dns_response_guard', '1');
  o.placeholder = 'NXDOMAIN';

  o = section.taboption(
    'dns',
    form.DynamicList,
    'dns_response_spoof_answers',
    _tr(
      'IP/заглушки в ответе для переотправки (response_answer)',
      'Trigger Response Answers',
    ),
    _tr(
      'IP или подсети (например 127.0.0.1, 0.0.0.0), при возврате которых запрос повторяется через удалённый DNS.',
      'Answer IPs or CIDRs (e.g. 127.0.0.1, 0.0.0.0) that trigger re-querying over the remote DNS server.',
    ),
  );
  o.depends('dns_response_guard', '1');
  o.placeholder = '127.0.0.1';

  o = section.taboption(
    'network',
    form.ListValue,
    'routing_strategy',
    _tr('Глобальная стратегия маршрутизации', 'Global Routing Strategy'),
    _tr(
      'Выберите общую модель маршрутизации: выборочный обход (по спискам секций) или «Всё в туннель» (весь трафик через прокси, кроме исключений).',
      'Choose overall routing model: Selective split routing (only domains/subnets from sections go to proxy) or Full tunnel (all traffic routes through proxy, sections define exceptions and bypasses).',
    ),
  );
  o.value(
    'split',
    _tr(
      'Выборочная маршрутизация (по умолчанию)',
      'Selective Split Routing (Default)',
    ),
  );
  o.value(
    'full_tunnel',
    _tr(
      'Всё в туннель, кроме исключений',
      'Full Tunnel (All traffic via proxy, exceptions direct)',
    ),
  );
  o.default = 'split';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.ListValue,
    'default_tunnel_section',
    _tr('Основная секция для туннеля', 'Default Tunnel Section'),
    _tr(
      'Секция (прокси, VPN или группа), через которую будет направляться весь остальной трафик в режиме «Всё в туннель».',
      'Section (proxy, VPN, or group) through which all remaining traffic will be routed in Full Tunnel mode.',
    ),
  );
  o.depends('routing_strategy', 'full_tunnel');
  configureDefaultTunnelSectionOption(
    o,
    'default_tunnel_section',
    capabilities,
  );

  // ─── IPv6 Mode & Leak Protection ────────────────────────────────────────

  o = section.taboption(
    'network',
    form.ListValue,
    'ipv6_mode',
    _tr('Режим IPv6', 'IPv6 Mode'),
    _tr(
      'Только IPv4: полностью отключает выдачу IPv6 (RA/DHCPv6/ULA) на устройства в LAN — они работают строго по IPv4. Авто: включает IPv4 + IPv6 при наличии WAN6 провайдера и защищает от утечек без него. Двойной стек: нативный IPv4 + IPv6. Через IPv4-туннель: передаёт IPv6-трафик поверх IPv4-прокси.',
      'IPv4 Only: completely disables IPv6 addressing (RA/DHCPv6/ULA) on LAN devices so clients work strictly over IPv4. Auto: enables IPv4 + IPv6 when ISP WAN6 is available and enforces leak guard otherwise. Full Dual-Stack: native IPv4 + IPv6. Over IPv4 Tunnel: encapsulates IPv6 traffic over IPv4 proxies.',
    ),
  );
  o.value(
    'off',
    _tr(
      'Только IPv4 (без IPv6 на устройствах)',
      'IPv4 Only (no IPv6 on LAN devices)',
    ),
  );
  o.value(
    'auto',
    _tr('IPv4 + IPv6: Авто (рекомендуется)', 'IPv4 + IPv6: Auto (Recommended)'),
  );
  o.value(
    'dual_stack',
    _tr(
      'IPv4 + IPv6: Двойной стек (Dual-Stack)',
      'IPv4 + IPv6: Full Dual-Stack',
    ),
  );
  o.value(
    'tunnel_over_v4',
    _tr('IPv4 + IPv6: Через IPv4-туннель', 'IPv4 + IPv6: Over IPv4 Tunnel'),
  );
  o.default = 'auto';
  o.rmempty = false;
  o.cfgvalue = function (section_id) {
    const raw =
      this.map?.data?.get?.(UCI_PACKAGE, section_id, 'ipv6_mode') ??
      uci.get(UCI_PACKAGE, section_id, 'ipv6_mode');
    if (raw != null && String(raw).trim() !== '') {
      return normalizeIpv6ModeUi(raw);
    }
    const legacy = uci.get(UCI_PACKAGE, section_id, 'enable_ipv6');
    return legacy === '1' || legacy === 'true' ? 'dual_stack' : 'auto';
  };
  o.onchange = function (_ev, section_id) {
    refreshIpv6SummaryBanner(this.section, section_id);
  };

  o = section.taboption(
    'network',
    form.Flag,
    'ipv6_leak_guard',
    _tr(
      'Защита от утечек IPv6 (Leak Guard)',
      'IPv6 Leak Protection (Leak Guard)',
    ),
    _tr(
      'Блокирует незащищённый IPv6-трафик на границе WAN/LAN, если IPv6-туннелирование отключено или недоступно, предотвращая утечку адреса провайдера.',
      'Drops or rejects unproxied IPv6 traffic across WAN/LAN boundaries when IPv6 proxying is disabled or unavailable.',
    ),
  );
  o.default = '1';
  o.rmempty = false;
  o.onchange = function (_ev, section_id) {
    refreshIpv6SummaryBanner(this.section, section_id);
  };

  const ipv6SummaryOpt = section.taboption(
    'network',
    form.DummyValue,
    '_ipv6_simple_summary',
    _tr('Статус IPv6 и FakeIP', 'IPv6 & FakeIP Status'),
  );
  ipv6SummaryOpt.rawhtml = true;
  ipv6SummaryOpt.renderWidget = function (section_id) {
    const box = E('div', {
      class: 'tachyon-ipv6-status-box',
      'data-tachyon-ipv6-summary': '1',
    });
    renderIpv6SummaryBannerContent(box, this.section, section_id);
    if (!cachedIpv6RuntimeInfo) {
      fetchIpv6RuntimeInfo().then((info) => {
        if (info && box.isConnected) {
          renderIpv6SummaryBannerContent(box, this.section, section_id);
        }
      });
    }
    return box;
  };

  o = section.taboption(
    'network',
    form.ListValue,
    'proxy_mode',
    _tr('Режим перехвата трафика', 'Traffic Interception Mode'),
    _tr(
      'TProxy: ядро Tachyon перехватывает трафик через nftables (по умолчанию). TUN: ядро само владеет маршрутами через tun-интерфейс, nftables не перехватывает. eBPF TC: перехват пакетов прямо в TC ingress через bpf_sk_assign без nftables и конфликтов с fw4, с мгновенным обновлением карт в RAM, счётчиками и QoS/DSCP (Linux 5.7+, с авто-откатом на TProxy). SOCKS: прокси доступен только по SOCKS/HTTP на порту Tachyon.',
      'TProxy: the Tachyon core intercepts traffic through nftables (default). TUN: the core owns the routes itself through a tun interface, nftables does not intercept. eBPF TC: intercepts packets directly in TC ingress via bpf_sk_assign without nftables or fw4 conflicts, with instant in-RAM BPF map updates, counters, and QoS/DSCP (Linux 5.7+, with auto fallback to TProxy). SOCKS: the proxy is only reachable over SOCKS/HTTP on the Tachyon port.',
    ),
  );
  o.value(
    'tproxy',
    _tr('TProxy + nftables (по умолчанию)', 'TProxy + nftables (Default)'),
  );
  o.value(
    'tun',
    _tr('TUN (ядро владеет маршрутами)', 'TUN (the core owns the routes)'),
  );
  o.value(
    'ebpf',
    _tr(
      'eBPF TC (bpf_sk_assign, без nftables)',
      'eBPF TC (bpf_sk_assign, no nftables)',
    ),
  );
  o.value(
    'socks',
    _tr(
      'SOCKS/HTTP только (без перехвата)',
      'SOCKS/HTTP only (no interception)',
    ),
  );
  o.default = 'tproxy';
  const proxyMode = o;
  o.rmempty = false;
  guardFailClosedChange(
    o,
    (value) => value === 'socks',
    _('SOCKS mode does not intercept LAN traffic at all.'),
  );

  o = section.taboption(
    'network',
    form.Flag,
    'selective_tproxy',
    _tr(
      'Селективный перехват (сохранять Flow Offloading для прямого трафика)',
      'Selective Interception (keep Flow Offloading for direct traffic)',
    ),
    _tr(
      'Перехватывать только адреса из FakeIP, Tailscale CGNAT и явно указанные подсети. Прямой WAN-трафик не заходит в userspace-ядро, сохраняет нативный NAT (NAT Type 2 на игровых консолях) и Hardware/Software Flow Offloading. Требует FakeIP и стратегии split; автоматически уступает полному перехвату при full_tunnel или включённом Smart Detect.',
      'Intercept only FakeIP addresses, Tailscale CGNAT, and explicit subnets. Direct WAN traffic bypasses the userspace core, preserving native NAT (NAT Type 2 on game consoles) and Hardware/Software Flow Offloading. Requires FakeIP and split routing strategy; automatically yields to full interception when full_tunnel or Smart Detect is active.',
    ),
  );
  o.depends('proxy_mode', 'tproxy');
  o.depends('proxy_mode', 'ebpf');
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.Flag,
    'ebpf_auto_fallback_tproxy',
    _tr(
      'Авто-откат eBPF TC на TProxy при отсутствии поддержки ядра',
      'Auto-fallback eBPF TC to TProxy on unsupported kernels',
    ),
    _tr(
      'Если ядро роутера старше Linux 5.7 или собрано без CONFIG_BPF_SYSCALL / clsact, Tachyon автоматически перейдёт на стандартный TProxy + nftables вместо ошибки запуска.',
      'If the router kernel is older than Linux 5.7 or lacks CONFIG_BPF_SYSCALL / clsact, Tachyon automatically falls back to standard TProxy + nftables instead of failing startup.',
    ),
  );
  o.depends('proxy_mode', 'ebpf');
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.Flag,
    'ebpf_stats_enabled',
    _tr(
      'Счётчики трафика по клиентам и доменам в eBPF',
      'Per-client and per-domain eBPF traffic counters',
    ),
    _tr(
      'Собирает per-CPU счётчики пакетов и байт прямо в TC ingress (только в RAM, без записи на флеш) с привязкой к FakeIP-доменам.',
      'Collects lock-free per-CPU packet and byte counters directly in TC ingress (in RAM only, zero flash wear) correlated with FakeIP domains.',
    ),
  );
  o.depends('proxy_mode', 'ebpf');
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.Flag,
    'ebpf_dscp_enabled',
    _tr(
      'Динамическая маркировка QoS / DSCP в eBPF TC',
      'Dynamic QoS / DSCP marking in eBPF TC',
    ),
    _tr(
      'Позволяет проставлять DSCP-метки (EF, AF21, CS0 и др.) прямо на IPv4/IPv6 пакетах в TC ingress по правилам портов, подсетей и клиентов.',
      'Stamps DSCP markings (EF, AF21, CS0, etc.) directly on IPv4/IPv6 packets in TC ingress using port, subnet, and client rules.',
    ),
  );
  o.depends('proxy_mode', 'ebpf');
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.Value,
    'ebpf_default_dscp',
    _tr('DSCP по умолчанию (опционально)', 'Default DSCP class (optional)'),
    _tr(
      'Класс DiffServ (например CS0, AF21, EF или число 0..63), применяемый к трафику без отдельного правила. Оставьте пустым, чтобы не менять исходный DSCP.',
      'DiffServ class (e.g. CS0, AF21, EF, or 0..63) applied when no specific rule matches. Leave empty to keep original packet DSCP.',
    ),
  );
  o.depends({ proxy_mode: 'ebpf', ebpf_dscp_enabled: '1' });
  o.placeholder = 'CS0 / AF21 / EF';
  o.rmempty = true;

  o = section.taboption(
    'network',
    form.DynamicList,
    'ebpf_interfaces',
    _tr(
      'LAN-интерфейсы для eBPF TC (опционально)',
      'LAN interfaces for eBPF TC (optional)',
    ),
    _tr(
      'Список интерфейсов, на TC ingress которых вешается программа eBPF (например br-lan). Если пусто, используются выбранные LAN-интерфейсы роутера.',
      'Interfaces where the eBPF TC ingress program attaches (e.g. br-lan). Leave empty to reuse the managed LAN interfaces.',
    ),
  );
  o.depends('proxy_mode', 'ebpf');
  o.placeholder = 'br-lan';

  o = section.taboption(
    'network',
    form.Flag,
    'game_console_optimizer',
    _('Game Console Optimizer (NAT Type 1)'),
    _(
      'Bypasses UDP traffic for selected game consoles (PS5/Xbox) to achieve NAT Type 1 / 2 (Full Cone NAT) for P2P matchmaking, while keeping TCP (PSN/Auth) routed through the proxy.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  const gameConsoleIpsOpt = section.taboption(
    'network',
    form.DynamicList,
    'game_console_ips',
    _('Game Console IPs'),
    _('Select or enter the IP addresses of your game consoles.'),
  );
  gameConsoleIpsOpt.depends('game_console_optimizer', '1');
  gameConsoleIpsOpt.datatype = 'ipaddr';
  gameConsoleIpsOpt.renderWidget = function (
    section_id,
    option_index,
    cfgvalue,
  ) {
    return local_devices.createLocalDeviceDynamicListWidget(
      this,
      section_id,
      cfgvalue,
    );
  };

  o = section.taboption(
    'network',
    form.Flag,
    'tun_kill_switch',
    _tr(
      'Kill-switch TUN при падении ядра',
      'TUN kill-switch if the core fails',
    ),
    _tr(
      'Пока есть секции Fail-Closed: если ядро упало и tun-интерфейс пропал, клиенты LAN не выходят в интернет напрямую (маршрут по умолчанию для LAN закрыт). Локальные сети, VPN-маршруты и сам роутер продолжают работать.',
      'While a section is Fail-Closed: if the core dies and the tun interface disappears, LAN clients do not reach the Internet directly (their default route is closed). Local networks, VPN routes and the router itself keep working.',
    ),
  );
  o.depends('proxy_mode', 'tun');
  o.default = '1';
  o.rmempty = false;
  guardFailClosedChange(
    o,
    (value) => value === '0',
    _tr(
      'Без kill-switch TUN весь трафик LAN уходит напрямую, пока ядро не работает.',
      'Without the TUN kill-switch all LAN traffic leaves directly while the core is down.',
    ),
  );

  o = section.taboption(
    'network',
    form.Value,
    'tun_interface',
    _tr('Имя TUN-интерфейса', 'TUN Interface Name'),
    _tr(
      'Имя tun-интерфейса, который создаёт ядро в режиме TUN.',
      'The name of the tun interface the core creates in TUN mode.',
    ),
  );
  o.depends('proxy_mode', 'tun');
  o.default = 'tun0';
  o.value('tun0', _('tun0 (Default)'));
  o.value('tachyon0', 'tachyon0');
  o.value('singtun0', 'singtun0');
  o.value('utun0', 'utun0');
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.ListValue,
    'tun_stack',
    _tr('Сетевой стек TUN', 'TUN Network Stack'),
    _tr(
      'Стек пользовательского пространства в tun-интерфейсе: mixed (быстрее), system (системный стек ядра), gvisor.',
      'The user-space stack behind the tun interface: mixed (faster), system (the kernel stack), gvisor.',
    ),
  );
  o.value('mixed', _tr('Mixed (по умолчанию)', 'Mixed (Default)'));
  o.value('system', _tr('System', 'System'));
  o.value('gvisor', _tr('gVisor', 'gVisor'));
  o.depends('proxy_mode', 'tun');
  o.default = 'mixed';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.Flag,
    'tun_auto_route',
    _tr(
      'Ядро само ставит маршрут по умолчанию',
      'The core installs the default route itself',
    ),
    _tr(
      'Ядро переносит маршрут по умолчанию в таблицу 2022 и не трогает main. Выключите, если маршруты управляются вручную.',
      'The core moves the default route into table 2022 and leaves main alone. Turn this off when the routes are managed by hand.',
    ),
  );
  o.depends('proxy_mode', 'tun');
  o.default = '1';

  o = section.taboption(
    'network',
    form.Value,
    'tun_mtu',
    _tr('MTU TUN-интерфейса', 'TUN Interface MTU'),
    _tr(
      'MTU tun-интерфейса. Слишком большое значение ломает передачу пакетов, слишком маленькое снижает скорость.',
      'The MTU of the tun interface. Too large a value breaks packet delivery, too small a value costs throughput.',
    ),
  );
  o.depends('proxy_mode', 'tun');
  o.default = '1400';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.Flag,
    'tun_gso',
    _tr('GSO для TUN-интерфейса', 'TUN Generic Segmentation Offload (GSO)'),
    _tr(
      'Включает пакетную разгрузку сегментации (GSO) на tun-интерфейсе для снижения нагрузки на CPU при высокой скорости.',
      'Enables Generic Segmentation Offload (GSO) on the tun interface to lower CPU usage at high throughput.',
    ),
  );
  o.depends('proxy_mode', 'tun');
  o.default = '0';

  o = section.taboption(
    'network',
    form.Flag,
    'tun_endpoint_independent_nat',
    _tr('Endpoint-Independent NAT в TUN', 'TUN Endpoint-Independent NAT'),
    _tr(
      'Улучшает прохождение STUN/WebRTC и голосового UDP-трафика в стеке gVisor/Mixed.',
      'Improves STUN/WebRTC and UDP voice traversal in the gVisor/Mixed stack.',
    ),
  );
  o.depends('proxy_mode', 'tun');
  o.default = '0';

  o = section.taboption(
    'network',
    form.Value,
    'tun_udp_timeout',
    _tr('Таймаут UDP-сессий в TUN', 'TUN UDP Session Timeout'),
    _tr(
      'Время жизни неактивных UDP-сессий в TUN (например: 5m, 300s).',
      'Idle timeout for UDP sessions in TUN mode (e.g. 5m, 300s).',
    ),
  );
  o.depends('proxy_mode', 'tun');
  o.placeholder = '5m';
  o.rmempty = true;

  o = section.taboption(
    'network',
    form.Value,
    'tun_inet4',
    _tr('Адрес TUN IPv4 (CIDR)', 'TUN IPv4 Address (CIDR)'),
    _tr(
      'Адрес и маска TUN-интерфейса для IPv4 (по умолчанию: 172.19.0.1/30). Не должен пересекаться с FakeIP IPv4.',
      'IPv4 CIDR address for the TUN interface (default: 172.19.0.1/30). Must not overlap with FakeIP IPv4.',
    ),
  );
  o.depends('proxy_mode', 'tun');
  o.placeholder = '172.19.0.1/30';
  o.rmempty = true;
  o.validate = function (section_id, value) {
    const trimmed = String(value || '').trim();
    if (!trimmed) return true;
    const res = main.validateCidr(trimmed, 4);
    if (!res.valid) return res.message;
    const f4 = readSectionSetting(
      this.section,
      section_id,
      'fakeip_inet4_range',
      '198.18.0.0/15',
    );
    if (f4 && main.cidrsOverlap(trimmed, f4)) {
      return _tr(
        'Адрес TUN IPv4 не должен пересекаться с диапазоном FakeIP IPv4',
        'TUN IPv4 address must not overlap with FakeIP IPv4 range',
      );
    }
    return true;
  };

  o = section.taboption(
    'network',
    form.Value,
    'tun_inet6',
    _tr('Адрес TUN IPv6 (CIDR)', 'TUN IPv6 Address (CIDR)'),
    _tr(
      'Адрес и маска TUN-интерфейса для IPv6 (по умолчанию: fdfe:dcba:9876::1/126). Не должен пересекаться с FakeIPv6 (fc00::/18).',
      'IPv6 CIDR address for the TUN interface (default: fdfe:dcba:9876::1/126). Must not overlap with FakeIPv6 (fc00::/18).',
    ),
  );
  o.depends('proxy_mode', 'tun');
  o.placeholder = 'fdfe:dcba:9876::1/126';
  o.rmempty = true;
  o.validate = function (section_id, value) {
    const trimmed = String(value || '').trim();
    if (!trimmed) return true;
    const res = main.validateCidr(trimmed, 6);
    if (!res.valid) return res.message;
    const f6 = readSectionSetting(
      this.section,
      section_id,
      'fakeip_inet6_range',
      'fc00::/18',
    );
    if (f6 && main.cidrsOverlap(trimmed, f6)) {
      return _tr(
        'Адрес TUN IPv6 не должен пересекаться с диапазоном FakeIP IPv6',
        'TUN IPv6 address must not overlap with FakeIP IPv6 range',
      );
    }
    return true;
  };

  o = section.taboption(
    'network',
    form.Flag,
    'smart_queue',
    _tr(
      'Приоритизация интерактивного трафика (Smart Queue)',
      'Interactive Traffic Prioritization (Smart Queue)',
    ),
    _tr(
      'Встроенный планировщик очередей tachyon-core (CAKE-lite): отдаёт приоритет DNS, рукопожатиям, голосовым пакетам и играм перед фоновыми загрузками.',
      'Built-in tachyon-core queue scheduler (CAKE-lite): prioritizes DNS, handshakes, voice packets, and gaming ahead of bulk downloads.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.Flag,
    'qos_cake_diffserv',
    _tr(
      'Приоритизация DSCP в CAKE (diffserv4)',
      'CAKE DSCP Prioritization (diffserv4)',
    ),
    _tr(
      'Использовать классы diffserv4 вместо besteffort для дифференциации интерактивного, игрового и фонового трафика по DSCP-меткам устройств.',
      'Use CAKE diffserv4 classes instead of besteffort to prioritize interactive, gaming, and bulk traffic by per-device DSCP marks.',
    ),
  );
  o.default = '0';
  o.rmempty = false;
  o.depends('smart_queue', '1');

  o = section.taboption(
    'network',
    form.Value,
    'qos_inbound_limit_kbps',
    _tr('Лимит входящего канала для QoS (Кбит/с)', 'QoS Inbound Limit (kbps)'),
    _tr(
      'Ограничение входящей полосы для алгоритма очередей (Кбит/с). 0 — использовать общий параметр sqm_download_kbps.',
      'Inbound bandwidth limit for QoS shaping (kbps). Set 0 to fall back to sqm_download_kbps.',
    ),
  );
  o.datatype = 'uinteger';
  o.placeholder = '0';
  o.default = '0';
  o.rmempty = true;
  o.depends('smart_queue', '1');

  o = section.taboption(
    'network',
    form.ListValue,
    'tcp_profile',
    _tr(
      'Профиль TCP-стека исходящих подключений',
      'Outbound TCP Stack Profile',
    ),
    _tr(
      'Параметры TCP-сокетов (TTL, MSS, окно приёма) для исходящих прокси и адаптивных подключений tachyon-core.',
      'TCP socket parameters (TTL, MSS, receive window) for outbound proxy and adaptive connections in tachyon-core.',
    ),
  );
  o.value(
    'default',
    _tr('По умолчанию (системный стек)', 'Default (System Stack)'),
  );
  o.value(
    'auto',
    _tr('Авто (под отпечаток TLS uTLS)', 'Auto (Match TLS uTLS Fingerprint)'),
  );
  o.value(
    'windows',
    _tr(
      'Windows (TTL 128, MSS 1460, RCVBUF 64K)',
      'Windows (TTL 128, MSS 1460, RCVBUF 64K)',
    ),
  );
  o.value(
    'macos',
    _tr(
      'macOS (TTL 64, MSS 1460, RCVBUF 128K)',
      'macOS (TTL 64, MSS 1460, RCVBUF 128K)',
    ),
  );
  o.value(
    'ios',
    _tr(
      'iOS (TTL 64, MSS 1460, RCVBUF 64K)',
      'iOS (TTL 64, MSS 1460, RCVBUF 64K)',
    ),
  );
  o.value(
    'android',
    _tr(
      'Android (TTL 64, MSS 1460, RCVBUF 64K)',
      'Android (TTL 64, MSS 1460, RCVBUF 64K)',
    ),
  );
  o.value(
    'linux',
    _tr(
      'Linux (TTL 64, MSS 1460, RCVBUF 85K)',
      'Linux (TTL 64, MSS 1460, RCVBUF 85K)',
    ),
  );
  o.default = 'default';
  o.rmempty = false;
  o.cfgvalue = function (section_id) {
    const v = uci.get(UCI_PACKAGE, section_id, 'tcp_profile');
    return v === undefined || v === null || v === '' ? 'default' : v;
  };

  o = section.taboption(
    'network',
    form.Flag,
    'selector_auto_failover',
    _tr(
      'Автопереключение при сбое (в ручном выборе)',
      'Auto-switch on failure (manual selector)',
    ),
    _tr(
      'Автоматически переключать селектор секции на рабочий узел, если выбранный вручную узел не отвечает при проверке задержки (без балансировщиков). Оставьте выключенным, чтобы исключить самопроизвольную смену IP-адреса.',
      'Automatically switch the section selector to a working node if the manually selected node fails a latency check (without balancers). Leave disabled to prevent unexpected IP changes.',
    ),
  );
  o.default = '0';

  o = section.taboption(
    'network',
    widgets.DeviceSelect,
    'source_network_interfaces',
    _('Source Network Interface'),
    _('Select the network interface from which the traffic will originate'),
  );
  o.default = 'br-lan';
  o.noaliases = true;
  o.nobridges = false;
  o.noinactive = false;
  o.multiple = true;
  o.filter = function (_section_id, value) {
    if (
      !value ||
      value === 'lo' ||
      value === 'loopback' ||
      value.startsWith('@')
    ) {
      return false;
    }
    return true;
  };

  createKeeneticPoliciesOption(
    section,
    capabilities,
    proxyMode,
    entwareDnsMode,
  );

  const excludedIpsOpt = section.taboption(
    'network',
    form.DynamicList,
    'excluded_ips',
    _tr(
      'Глобальные исключения (полный обход)',
      'Global Excluded Devices / IPs',
    ),
    _tr(
      'Локальные IP-адреса, подсети (CIDR) или MAC-адреса устройств, трафик которых полностью обходит TPROXY/TUN и DNS-перехват.',
      'Local client IPs, CIDRs, or MAC addresses whose traffic completely bypasses TPROXY/TUN and DNS interception.',
    ),
  );
  excludedIpsOpt.rmempty = true;
  excludedIpsOpt.placeholder = '192.168.1.50, 192.168.10.0/24';
  excludedIpsOpt.renderWidget = function (section_id, _option_index, cfgvalue) {
    return local_devices.createLocalDeviceDynamicListWidget(
      this,
      section_id,
      cfgvalue,
    );
  };

  o = section.taboption(
    'network',
    form.Flag,
    'enable_output_network_interface',
    _('Enable Output Network Interface'),
    _('You can select Output Network Interface, by default autodetect'),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'network',
    widgets.DeviceSelect,
    'output_network_interface',
    _('Output Network Interface'),
    _('Select the network interface to which the traffic will originate'),
  );
  o.noaliases = true;
  o.nobridges = false;
  o.noinactive = false;
  o.multiple = false;
  o.depends('enable_output_network_interface', '1');
  o.filter = function (_section_id, value) {
    if (
      !value ||
      value === 'lo' ||
      value === 'loopback' ||
      value.startsWith('@')
    ) {
      return false;
    }
    return true;
  };

  o = section.taboption(
    'network',
    form.Flag,
    'mwan3_compat',
    _tr('Совместимость с mwan3 (Multi-WAN)', 'mwan3 Compatibility (Multi-WAN)'),
    _tr(
      'Отключает автовыбор исходящего интерфейса (auto_detect_interface) и привязку к интерфейсу в tachyon-core, чтобы исходящие соединения ядра и DNS подчинялись политикам маршрутизации mwan3 при аварии или переключении WAN.',
      'Disables auto_detect_interface and outgoing interface pinning in tachyon-core so core and DNS traffic follows mwan3 multi-WAN routing policies on failover.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.Flag,
    'enable_badwan_interface_monitoring',
    _('Interface Monitoring'),
    _(
      'Monitor WAN interfaces for state changes, Multi-WAN switching, and automatic proxy reload',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.Flag,
    'show_router_connections',
    _tr('Показывать соединения самого роутера', 'Show Router Connections'),
    _tr(
      'Показывать в мониторинге исходящие соединения самого роутера, а не только клиентов LAN. Служебные сокеты ядра и панели остаются скрытыми.',
      'Show outgoing router connections in monitoring, not only LAN clients. Core and panel service sockets stay hidden.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'network',
    widgets.NetworkSelect,
    'badwan_monitored_interfaces',
    _('Monitored Interfaces'),
    _('Select the WAN interfaces to be monitored'),
  );
  o.depends('enable_badwan_interface_monitoring', '1');
  o.multiple = true;
  o.default = 'wan';
  o.filter = function (section_id, value) {
    // Reject if the value is in the blocked list ['lan', 'loopback']
    if (['lan', 'loopback'].includes(value)) {
      return false;
    }

    // Reject if the value starts with '@' (means it's an alias/reference)
    if (value.startsWith('@')) {
      return false;
    }

    // Otherwise allow it
    return true;
  };

  o = section.taboption(
    'network',
    form.Value,
    'badwan_reload_delay',
    _('Interface Monitoring Delay'),
    _('Delay in milliseconds before reloading Tachyon after interface UP'),
  );
  o.depends('enable_badwan_interface_monitoring', '1');
  o.default = '2000';
  o.rmempty = false;
  o.validate = function (section_id, value) {
    if (!value) {
      return _('Delay value cannot be empty');
    }
    return true;
  };

  o = section.taboption(
    'network',
    form.Flag,
    'wan_failover_enabled',
    _('Automatic WAN Failover'),
    _(
      'Automatically probe the primary WAN interface and switch the default route to the backup WAN interface (e.g. 4G modem or secondary router) when the primary provider loses connectivity, without breaking routing or firewall rules.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'network',
    widgets.NetworkSelect,
    'wan_failover_primary',
    _('Primary WAN Interface'),
    _('Main internet interface (e.g. wan). Used by default when reachable.'),
  );
  o.depends('wan_failover_enabled', '1');
  o.multiple = false;
  o.default = 'wan';
  o.rmempty = false;
  o.filter = function (section_id, value) {
    if (['lan', 'loopback'].includes(value) || value.startsWith('@')) {
      return false;
    }
    return true;
  };

  o = section.taboption(
    'network',
    widgets.NetworkSelect,
    'wan_failover_backup',
    _('Backup WAN Interface'),
    _(
      'Fallback internet interface (e.g. wan2, wwan, usb, tethering) activated when the primary WAN fails.',
    ),
  );
  o.depends('wan_failover_enabled', '1');
  o.multiple = false;
  o.default = 'wan2';
  o.rmempty = true;
  o.filter = function (section_id, value) {
    if (['lan', 'loopback'].includes(value) || value.startsWith('@')) {
      return false;
    }
    return true;
  };

  o = section.taboption(
    'network',
    form.DynamicList,
    'wan_failover_probe_hosts',
    _('WAN Failover Probe Hosts'),
    _(
      'IP addresses pinged through the primary WAN interface to verify internet connectivity (default: 77.88.8.8, 1.1.1.1, 8.8.8.8).',
    ),
  );
  o.depends('wan_failover_enabled', '1');
  o.placeholder = '77.88.8.8';

  o = section.taboption(
    'network',
    form.Value,
    'wan_failover_failure_threshold',
    _('Failover Threshold (failed checks)'),
    _(
      'Number of consecutive failed checks before switching to the backup WAN (1-30, default: 3).',
    ),
  );
  o.depends('wan_failover_enabled', '1');
  o.datatype = 'range(1,30)';
  o.default = '3';
  o.rmempty = false;

  o = section.taboption(
    'network',
    form.Value,
    'wan_failover_recovery_threshold',
    _('Recovery Threshold (successful checks)'),
    _(
      'Number of consecutive successful checks on the primary WAN before switching back from backup WAN (1-30, default: 3).',
    ),
  );
  o.depends('wan_failover_enabled', '1');
  o.datatype = 'range(1,30)';
  o.default = '3';
  o.rmempty = false;

  const routingProfilesOpt = section.taboption(
    'network',
    form.DummyValue,
    '_routing_profiles_panel',
    _tr(
      'Сценарии маршрутизации (Резерв / mwan3 / Белые списки)',
      'Routing Profiles (Backup WAN / mwan3 / Whitelist)',
    ),
  );
  routingProfilesOpt.rawhtml = true;
  routingProfilesOpt.renderWidget = function () {
    const root = E(
      'div',
      {
        class: 'tachyon-routing-profiles-card',
        style:
          'border:1px solid rgba(128,128,128,0.28);border-radius:8px;padding:12px;background:rgba(128,128,128,0.04);',
      },
      [
        E(
          'div',
          { style: 'opacity:0.75;' },
          _tr('Загрузка сценариев…', 'Loading profiles…'),
        ),
      ],
    );

    let stateOverview = null;
    let draftProfiles = [];
    let busy = false;

    const apiJson = async (url, method = 'GET', bodyObj = null) => {
      const res = await fetch(url, {
        method,
        credentials: 'same-origin',
        headers: bodyObj ? { 'Content-Type': 'application/json' } : undefined,
        body: bodyObj ? JSON.stringify(bodyObj) : undefined,
      });
      const text = await res.text();
      let data = null;
      if (text) {
        try {
          data = JSON.parse(text);
        } catch (_e) {
          data = null;
        }
      }
      if (!res.ok) {
        const msg =
          (data && (data.error || data.message)) ||
          text ||
          `HTTP ${res.status}`;
        throw new Error(msg);
      }
      return data;
    };

    const slugifyRu = (raw, existing) => {
      const trMap = {
        а: 'a',
        б: 'b',
        в: 'v',
        г: 'g',
        д: 'd',
        е: 'e',
        ё: 'e',
        ж: 'zh',
        з: 'z',
        и: 'i',
        й: 'y',
        к: 'k',
        л: 'l',
        м: 'm',
        н: 'n',
        о: 'o',
        п: 'p',
        р: 'r',
        с: 's',
        т: 't',
        у: 'u',
        ф: 'f',
        х: 'h',
        ц: 'ts',
        ч: 'ch',
        ш: 'sh',
        щ: 'sch',
        ъ: '',
        ы: 'y',
        ь: '',
        э: 'e',
        ю: 'yu',
        я: 'ya',
      };
      const baseRaw = String(raw || '')
        .trim()
        .toLowerCase()
        .split('')
        .map((c) => (c in trMap ? trMap[c] : c))
        .join('')
        .replace(/[^a-z0-9_-]+/g, '-')
        .replace(/^[-_]+|[-_]+$/g, '')
        .slice(0, 28);
      let base = baseRaw && baseRaw !== 'rule' ? baseRaw : 'profile';
      const used = new Set(existing.map((x) => String(x || '').toLowerCase()));
      if (!used.has(base)) return base;
      let idx = 2;
      while (used.has(`${base}_${idx}`)) idx += 1;
      return `${base}_${idx}`.slice(0, 32);
    };

    const render = () => {
      if (!stateOverview) return;
      const activeSlug = stateOverview.active_profile || 'rule';
      const isManual = stateOverview.mode === 'manual';
      const activeProf = draftProfiles.find((p) => p.id === activeSlug);
      const activeLabel =
        activeSlug === 'rule'
          ? _tr('Основной', 'Primary')
          : activeProf?.name || activeSlug;
      const mwan = stateOverview.mwan3 || {};
      const secs = (stateOverview.sections || []).filter(
        (s) =>
          s.action !== 'hosts' &&
          s.connection_type !== 'hosts' &&
          s.action !== 'dns',
      );

      const children = [];

      // Status strip
      const statusChildren = [
        E(
          'span',
          { style: 'font-weight:600;' },
          `${_tr('Активный сценарий', 'Active Profile')}: ${activeLabel}`,
        ),
        E(
          'span',
          {
            style:
              'font-size:12px;padding:2px 8px;border-radius:12px;border:1px solid rgba(128,128,128,0.35);',
          },
          isManual ? _tr('Вручную', 'Manual') : _tr('Авто', 'Auto'),
        ),
        stateOverview.reason
          ? E(
              'span',
              { style: 'font-size:12px;opacity:0.75;' },
              `(${stateOverview.reason})`,
            )
          : null,
      ].filter(Boolean);

      if (isManual) {
        statusChildren.push(
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button cbi-button-neutral',
              style: 'margin-left:auto;',
              click: async () => {
                if (busy) return;
                busy = true;
                try {
                  stateOverview = await apiJson(
                    '/api/routing-profiles/activate',
                    'POST',
                    {
                      profile: 'auto',
                    },
                  );
                  ui.addNotification(
                    null,
                    E(
                      'p',
                      _tr(
                        'Включено автоматическое переключение сценариев.',
                        'Automatic profile switching enabled.',
                      ),
                    ),
                    'info',
                  );
                } catch (e) {
                  ui.addNotification(null, E('p', String(e)), 'danger');
                } finally {
                  busy = false;
                  render();
                }
              },
            },
            _tr('Вернуть в Авто', 'Return to Auto'),
          ),
        );
      }

      children.push(
        E(
          'div',
          {
            style:
              'display:flex;align-items:center;gap:8px;flex-wrap:wrap;margin-bottom:10px;',
          },
          statusChildren,
        ),
      );

      // mwan3 banner if installed
      if (mwan.installed) {
        const onlineText =
          Array.isArray(mwan.online_ifaces) && mwan.online_ifaces.length
            ? mwan.online_ifaces.join(', ')
            : '—';
        children.push(
          E(
            'div',
            {
              style:
                'display:flex;align-items:center;justify-content:space-between;gap:10px;flex-wrap:wrap;padding:8px 10px;border-radius:6px;background:rgba(59,130,246,0.08);border:1px solid rgba(59,130,246,0.28);margin-bottom:10px;',
            },
            [
              E('div', { style: 'font-size:12px;' }, [
                E('strong', {}, 'OpenWrt mwan3 '),
                E(
                  'span',
                  {},
                  `${_tr('обнаружен', 'detected')} · ${_tr('активный WAN', 'active WAN')}: ${mwan.active_iface || mwan.active_device || onlineText}`,
                ),
              ]),
              E(
                'button',
                {
                  type: 'button',
                  class: `btn cbi-button ${mwan.hook_installed ? 'cbi-button-reset' : 'cbi-button-apply'}`,
                  click: async () => {
                    if (busy) return;
                    busy = true;
                    try {
                      stateOverview = await apiJson(
                        '/api/routing-profiles/mwan3-hook',
                        'POST',
                        {
                          enabled: !mwan.hook_installed,
                        },
                      );
                      ui.addNotification(
                        null,
                        E(
                          'p',
                          !mwan.hook_installed
                            ? _tr(
                                'Хук /etc/mwan3.user подключён.',
                                '/etc/mwan3.user hook connected.',
                              )
                            : _tr(
                                'Хук /etc/mwan3.user отключён.',
                                '/etc/mwan3.user hook disconnected.',
                              ),
                        ),
                        'info',
                      );
                    } catch (e) {
                      ui.addNotification(null, E('p', String(e)), 'danger');
                    } finally {
                      busy = false;
                      render();
                    }
                  },
                },
                mwan.hook_installed
                  ? _tr('Отключить хук mwan3', 'Disconnect mwan3 hook')
                  : _tr('Подключить хук mwan3', 'Connect mwan3 hook'),
              ),
            ],
          ),
        );
      }

      // Preset add buttons (1 click)
      children.push(
        E(
          'div',
          { style: 'display:flex;gap:8px;flex-wrap:wrap;margin-bottom:10px;' },
          [
            E(
              'button',
              {
                type: 'button',
                class: 'btn cbi-button cbi-button-add',
                click: () => {
                  const id = slugifyRu(
                    'backup',
                    draftProfiles.map((p) => p.id),
                  );
                  draftProfiles.push({
                    id,
                    name:
                      id === 'backup'
                        ? _tr('Резервный WAN', 'Backup WAN')
                        : `${_tr('Резервный WAN', 'Backup WAN')} (${id})`,
                    enabled: true,
                    trigger_mode: 'wan_backup',
                    trigger_ifaces: ['wanb'],
                    routing_strategy_override: '',
                    default_tunnel_section: '',
                    kick_connections: 'affected',
                    priority: 150,
                  });
                  render();
                },
              },
              _tr('+ Резервный WAN', '+ Backup WAN'),
            ),
            E(
              'button',
              {
                type: 'button',
                class: 'btn cbi-button cbi-button-add',
                click: () => {
                  const id = slugifyRu(
                    'whitelist',
                    draftProfiles.map((p) => p.id),
                  );
                  draftProfiles.push({
                    id,
                    name:
                      id === 'whitelist'
                        ? _tr('Белые списки', 'Whitelist Mode')
                        : `${_tr('Белые списки', 'Whitelist')} (${id})`,
                    enabled: true,
                    trigger_mode: 'manual',
                    trigger_ifaces: [],
                    routing_strategy_override: 'full_tunnel',
                    default_tunnel_section: secs[0]?.id || '',
                    kick_connections: 'all',
                    priority: 200,
                    probe_baseline_targets: [
                      '77.88.8.8:443',
                      'vk.com:443',
                      'yandex.ru:443',
                    ],
                    probe_restricted_targets: [
                      '1.1.1.1:443',
                      '8.8.8.8:443',
                      '9.9.9.9:443',
                    ],
                    probe_interval_secs: 30,
                    probe_timeout_ms: 3000,
                    probe_activate_count: 3,
                    probe_recover_count: 3,
                    probe_check_tunnel: true,
                  });
                  render();
                },
              },
              _tr('+ Белые списки', '+ Whitelist Mode'),
            ),
            E(
              'button',
              {
                type: 'button',
                class: 'btn cbi-button cbi-button-neutral',
                click: () => {
                  const id = slugifyRu(
                    `scenario_${draftProfiles.length + 1}`,
                    draftProfiles.map((p) => p.id),
                  );
                  draftProfiles.push({
                    id,
                    name: `${_tr('Сценарий', 'Scenario')} ${draftProfiles.length + 1}`,
                    enabled: true,
                    trigger_mode: 'manual',
                    trigger_ifaces: [],
                    routing_strategy_override: '',
                    default_tunnel_section: '',
                    kick_connections: 'affected',
                    priority: 100,
                  });
                  render();
                },
              },
              _tr('+ Свой сценарий', '+ Custom Scenario'),
            ),
          ],
        ),
      );

      if (draftProfiles.length === 0) {
        children.push(
          E(
            'div',
            { style: 'font-size:12px;opacity:0.75;padding:6px 0;' },
            _tr(
              'Дополнительные сценарии не созданы. Нажмите «+ Резервный WAN» или «+ Белые списки», а затем в нужной секции выберите, как она должна работать в этом сценарии.',
              'No extra scenarios yet. Click "+ Backup WAN" or "+ Whitelist Mode", then choose per-section behavior inside any section.',
            ),
          ),
        );
      } else {
        draftProfiles.forEach((prof, idx) => {
          const ifaceInput = E('input', {
            type: 'text',
            class: 'cbi-input-text',
            style: `min-width:140px;display:${prof.trigger_mode === 'wan_iface' ? 'inline-block' : 'none'};`,
            placeholder: 'wanb, wwan0',
            value: (prof.trigger_ifaces || []).join(', '),
            input: (ev) => {
              prof.trigger_ifaces = String(ev.target.value || '')
                .split(/[,\s]+/)
                .map((s) => s.trim())
                .filter(Boolean);
            },
          });

          const defaultSecSelect = E(
            'select',
            {
              class: 'cbi-input-select',
              style: `min-width:150px;display:${prof.routing_strategy_override === 'full_tunnel' ? 'inline-block' : 'none'};`,
              change: (ev) => {
                prof.default_tunnel_section = String(ev.target.value || '');
              },
            },
            [
              E(
                'option',
                {
                  value: '',
                  selected: !prof.default_tunnel_section ? true : undefined,
                },
                _tr('Авто (первая VPN-секция)', 'Auto (first tunnel section)'),
              ),
              ...secs.map((s) =>
                E(
                  'option',
                  {
                    value: s.id,
                    selected:
                      prof.default_tunnel_section === s.id ? true : undefined,
                  },
                  s.label || s.id,
                ),
              ),
            ],
          );

          const probeStates = stateOverview?.whitelist_probe_states || {};
          const probeSt = probeStates[prof.id] || null;
          const parseTargetList = (val) =>
            String(val || '')
              .split(/[,\n\s]+/)
              .map((s) => s.trim())
              .filter(Boolean);
          const clampInt = (val, fallback, min, max) => {
            const n = parseInt(String(val || ''), 10);
            if (!Number.isFinite(n)) return fallback;
            return Math.min(max, Math.max(min, n));
          };
          const probePanel = E(
            'div',
            {
              style: `grid-column:1 / -1;display:${prof.trigger_mode === 'whitelist_probe' ? 'flex' : 'none'};flex-direction:column;gap:6px;padding:8px;border-top:1px dashed rgba(128,128,128,0.28);margin-top:4px;font-size:12px;`,
            },
            [
              E(
                'div',
                {
                  style:
                    'display:flex;gap:8px;flex-wrap:wrap;align-items:center;',
                },
                [
                  E(
                    'span',
                    { style: 'opacity:0.8;' },
                    _tr(
                      'Контрольные проверки напрямую через WAN (работают даже при одном USB-модеме):',
                      'Direct WAN probes (work with a single WAN / USB modem):',
                    ),
                  ),
                  probeSt
                    ? E(
                        'span',
                        {
                          style:
                            'padding:1px 6px;border-radius:10px;border:1px solid rgba(128,128,128,0.35);font-size:11px;',
                        },
                        `${probeSt.status || 'idle'} (${probeSt.restricted_ok_count ?? 0}/${probeSt.restricted_total ?? 0})`,
                      )
                    : '',
                ],
              ),
              E(
                'div',
                {
                  style:
                    'display:grid;grid-template-columns:repeat(auto-fit,minmax(220px,1fr));gap:6px;',
                },
                [
                  E(
                    'label',
                    {
                      style:
                        'display:flex;flex-direction:column;gap:2px;margin:0;',
                    },
                    [
                      E(
                        'span',
                        { style: 'opacity:0.75;' },
                        _tr(
                          'Группа 1 — доступны и при БС (через запятую)',
                          'Group 1 — reachable even in whitelist (comma-separated)',
                        ),
                      ),
                      E('input', {
                        type: 'text',
                        class: 'cbi-input-text',
                        placeholder: '77.88.8.8:443, vk.com:443, yandex.ru:443',
                        value: (prof.probe_baseline_targets?.length
                          ? prof.probe_baseline_targets
                          : ['77.88.8.8:443', 'vk.com:443', 'yandex.ru:443']
                        ).join(', '),
                        input: (ev) => {
                          prof.probe_baseline_targets = parseTargetList(
                            ev.target.value,
                          );
                        },
                      }),
                    ],
                  ),
                  E(
                    'label',
                    {
                      style:
                        'display:flex;flex-direction:column;gap:2px;margin:0;',
                    },
                    [
                      E(
                        'span',
                        { style: 'opacity:0.75;' },
                        _tr(
                          'Группа 2 — доступны только при обычном доступе',
                          'Group 2 — reachable only under normal direct access',
                        ),
                      ),
                      E('input', {
                        type: 'text',
                        class: 'cbi-input-text',
                        placeholder: '1.1.1.1:443, 8.8.8.8:443, 9.9.9.9:443',
                        value: (prof.probe_restricted_targets?.length
                          ? prof.probe_restricted_targets
                          : ['1.1.1.1:443', '8.8.8.8:443', '9.9.9.9:443']
                        ).join(', '),
                        input: (ev) => {
                          prof.probe_restricted_targets = parseTargetList(
                            ev.target.value,
                          );
                        },
                      }),
                    ],
                  ),
                ],
              ),
              E(
                'div',
                {
                  style:
                    'display:flex;gap:10px;flex-wrap:wrap;align-items:center;',
                },
                [
                  E(
                    'label',
                    {
                      style:
                        'display:flex;align-items:center;gap:4px;margin:0;',
                    },
                    [
                      _tr('Интервал (с):', 'Interval (s):'),
                      E('input', {
                        type: 'number',
                        min: '10',
                        max: '600',
                        class: 'cbi-input-text',
                        style: 'width:70px;',
                        value: String(prof.probe_interval_secs ?? 30),
                        input: (ev) => {
                          prof.probe_interval_secs = clampInt(
                            ev.target.value,
                            30,
                            10,
                            600,
                          );
                        },
                      }),
                    ],
                  ),
                  E(
                    'label',
                    {
                      style:
                        'display:flex;align-items:center;gap:4px;margin:0;',
                    },
                    [
                      _tr('Таймаут (мс):', 'Timeout (ms):'),
                      E('input', {
                        type: 'number',
                        min: '500',
                        max: '15000',
                        class: 'cbi-input-text',
                        style: 'width:80px;',
                        value: String(prof.probe_timeout_ms ?? 3000),
                        input: (ev) => {
                          prof.probe_timeout_ms = clampInt(
                            ev.target.value,
                            3000,
                            500,
                            15000,
                          );
                        },
                      }),
                    ],
                  ),
                  E(
                    'label',
                    {
                      style:
                        'display:flex;align-items:center;gap:4px;margin:0;',
                    },
                    [
                      _tr('Подтв. вкл:', 'Activate N:'),
                      E('input', {
                        type: 'number',
                        min: '1',
                        max: '20',
                        class: 'cbi-input-text',
                        style: 'width:60px;',
                        value: String(prof.probe_activate_count ?? 3),
                        input: (ev) => {
                          prof.probe_activate_count = clampInt(
                            ev.target.value,
                            3,
                            1,
                            20,
                          );
                        },
                      }),
                    ],
                  ),
                  E(
                    'label',
                    {
                      style:
                        'display:flex;align-items:center;gap:4px;margin:0;',
                    },
                    [
                      _tr('Подтв. возврат:', 'Recover N:'),
                      E('input', {
                        type: 'number',
                        min: '1',
                        max: '20',
                        class: 'cbi-input-text',
                        style: 'width:60px;',
                        value: String(prof.probe_recover_count ?? 3),
                        input: (ev) => {
                          prof.probe_recover_count = clampInt(
                            ev.target.value,
                            3,
                            1,
                            20,
                          );
                        },
                      }),
                    ],
                  ),
                  E(
                    'label',
                    {
                      style:
                        'display:flex;align-items:center;gap:4px;margin:0;',
                    },
                    [
                      E('input', {
                        type: 'checkbox',
                        checked:
                          prof.probe_check_tunnel !== false ? true : undefined,
                        change: (ev) => {
                          prof.probe_check_tunnel = Boolean(ev.target.checked);
                        },
                      }),
                      _tr(
                        'Проверять туннель перед включением',
                        'Verify tunnel before switching',
                      ),
                    ],
                  ),
                ],
              ),
            ],
          );

          children.push(
            E(
              'div',
              {
                style:
                  'display:grid;grid-template-columns:repeat(auto-fit,minmax(170px,1fr));gap:8px;align-items:center;padding:8px;border:1px solid rgba(128,128,128,0.22);border-radius:6px;margin-bottom:8px;',
              },
              [
                E('input', {
                  type: 'text',
                  class: 'cbi-input-text',
                  value: prof.name || '',
                  placeholder: _tr('Название', 'Name'),
                  input: (ev) => {
                    prof.name = String(ev.target.value || '');
                  },
                }),
                E(
                  'div',
                  {
                    style:
                      'display:flex;gap:6px;flex-wrap:wrap;align-items:center;',
                  },
                  [
                    E(
                      'select',
                      {
                        class: 'cbi-input-select',
                        change: (ev) => {
                          prof.trigger_mode = String(
                            ev.target.value || 'manual',
                          );
                          ifaceInput.style.display =
                            prof.trigger_mode === 'wan_iface'
                              ? 'inline-block'
                              : 'none';
                          probePanel.style.display =
                            prof.trigger_mode === 'whitelist_probe'
                              ? 'flex'
                              : 'none';
                          if (prof.trigger_mode === 'whitelist_probe') {
                            if (!prof.probe_baseline_targets?.length) {
                              prof.probe_baseline_targets = [
                                '77.88.8.8:443',
                                'vk.com:443',
                                'yandex.ru:443',
                              ];
                            }
                            if (!prof.probe_restricted_targets?.length) {
                              prof.probe_restricted_targets = [
                                '1.1.1.1:443',
                                '8.8.8.8:443',
                                '9.9.9.9:443',
                              ];
                            }
                          }
                        },
                      },
                      [
                        ['manual', _tr('Только вручную', 'Manual only')],
                        [
                          'whitelist_probe',
                          _tr(
                            'Автодетект (БС / один WAN)',
                            'Auto-detect (Whitelist / single WAN)',
                          ),
                        ],
                        [
                          'wan_backup',
                          _tr('На резервном WAN', 'On backup WAN'),
                        ],
                        [
                          'wan_primary',
                          _tr('На основном WAN', 'On primary WAN'),
                        ],
                        [
                          'wan_iface',
                          _tr('По интерфейсу (mwan3)', 'By WAN interface'),
                        ],
                      ].map(([val, lbl]) =>
                        E(
                          'option',
                          {
                            value: val,
                            selected:
                              prof.trigger_mode === val ? true : undefined,
                          },
                          lbl,
                        ),
                      ),
                    ),
                    ifaceInput,
                  ],
                ),
                E(
                  'div',
                  {
                    style:
                      'display:flex;gap:6px;flex-wrap:wrap;align-items:center;',
                  },
                  [
                    E(
                      'select',
                      {
                        class: 'cbi-input-select',
                        change: (ev) => {
                          prof.routing_strategy_override = String(
                            ev.target.value || '',
                          );
                          defaultSecSelect.style.display =
                            prof.routing_strategy_override === 'full_tunnel'
                              ? 'inline-block'
                              : 'none';
                        },
                      },
                      [
                        [
                          '',
                          _tr(
                            'Обычная (мгновенно, 0 мс)',
                            'Standard (instant, 0 ms)',
                          ),
                        ],
                        [
                          'full_tunnel',
                          _tr(
                            'Весь трафик в туннель (БС)',
                            'Full tunnel (Whitelist)',
                          ),
                        ],
                        ['split', _tr('Принудительно Split', 'Force Split')],
                      ].map(([val, lbl]) =>
                        E(
                          'option',
                          {
                            value: val,
                            selected:
                              (prof.routing_strategy_override || '') === val
                                ? true
                                : undefined,
                          },
                          lbl,
                        ),
                      ),
                    ),
                    defaultSecSelect,
                  ],
                ),
                E(
                  'div',
                  {
                    style:
                      'display:flex;gap:8px;align-items:center;justify-content:flex-end;flex-wrap:wrap;',
                  },
                  [
                    E(
                      'label',
                      {
                        style:
                          'display:flex;align-items:center;gap:4px;font-size:12px;margin:0;',
                      },
                      [
                        E('input', {
                          type: 'checkbox',
                          checked:
                            prof.kick_connections !== 'none' ? true : undefined,
                          change: (ev) => {
                            prof.kick_connections = ev.target.checked
                              ? 'affected'
                              : 'none';
                          },
                        }),
                        _tr('Сброс сессий', 'Drop old conns'),
                      ],
                    ),
                    E(
                      'button',
                      {
                        type: 'button',
                        class: 'btn cbi-button cbi-button-remove',
                        click: () => {
                          draftProfiles.splice(idx, 1);
                          render();
                        },
                      },
                      _tr('Удалить', 'Delete'),
                    ),
                  ],
                ),
                probePanel,
              ],
            ),
          );
        });
      }

      children.push(
        E(
          'div',
          {
            style:
              'display:flex;justify-content:space-between;align-items:center;gap:8px;margin-top:8px;',
          },
          [
            E(
              'span',
              { style: 'font-size:12px;opacity:0.7;' },
              _tr(
                'Переключение секций (другой узел, Direct или отключение) настраивается внутри каждой секции → Условия.',
                'Per-section redirects (backup section, Direct, or disable) are configured inside each section → Conditions.',
              ),
            ),
            E(
              'button',
              {
                type: 'button',
                class: 'btn cbi-button cbi-button-save',
                click: async () => {
                  if (busy) return;
                  busy = true;
                  try {
                    stateOverview = await apiJson(
                      '/api/routing-profiles/save',
                      'POST',
                      {
                        profiles: draftProfiles,
                      },
                    );
                    draftProfiles = (stateOverview.profiles || []).map((p) => ({
                      ...p,
                    }));
                    if (
                      typeof window !== 'undefined' &&
                      typeof window.dispatchEvent === 'function'
                    ) {
                      window.dispatchEvent(
                        new CustomEvent('tachyon:routing-profiles-changed', {
                          detail: stateOverview,
                        }),
                      );
                    }
                    ui.addNotification(
                      null,
                      E(
                        'p',
                        _tr(
                          'Сценарии маршрутизации сохранены и применены.',
                          'Routing profiles saved and applied.',
                        ),
                      ),
                      'info',
                    );
                  } catch (e) {
                    ui.addNotification(null, E('p', String(e)), 'danger');
                  } finally {
                    busy = false;
                    render();
                  }
                },
              },
              _tr('Сохранить сценарии', 'Save Scenarios'),
            ),
          ],
        ),
      );

      while (root.firstChild) root.removeChild(root.firstChild);
      children.forEach((c) => root.appendChild(c));
    };

    void apiJson('/api/routing-profiles')
      .then((res) => {
        stateOverview = res;
        draftProfiles = (res.profiles || []).map((p) => ({ ...p }));
        render();
      })
      .catch(() => {
        while (root.firstChild) root.removeChild(root.firstChild);
        root.appendChild(
          E(
            'div',
            { style: 'font-size:12px;opacity:0.75;' },
            _tr(
              'Сценарии станут доступны после запуска службы tachyon.',
              'Routing profiles require the tachyon daemon.',
            ),
          ),
        );
      });

    return root;
  };

  o = section.taboption(
    'network',
    form.Flag,
    'route_router_traffic',
    _("Route Router's Own Traffic"),
    _(
      'Route local traffic originating directly from the router (e.g. wget, curl, opkg, torrent clients on the router) through Tachyon.',
    ),
  );
  configureDownloadViaProxyFlag(o, 'route_router_traffic_section');

  o = section.taboption(
    'network',
    form.ListValue,
    'route_router_traffic_section',
    _('Router Traffic Target Section'),
    _("Select the section to route router's own traffic through."),
  );
  o.depends('route_router_traffic', '1');
  configureDownloadSectionOption(
    o,
    'route_router_traffic_section',
    capabilities,
    'route_router_traffic',
  );

  o = section.taboption(
    'network',
    form.Flag,
    'tcp_bbr',
    _tr('TCP BBR (контроль перегрузки ядра)', 'TCP BBR Congestion Control'),
    _tr(
      'Включает алгоритм управления перегрузкой TCP BBR на уровне ядра Linux (при наличии поддержки bbr и планировщика fq или fq_codel) для более стабильной пропускной способности на каналах с потерями и высокой задержкой. Если модуль ядра отсутствует, настройка безопасно пропускается.',
      'Enables Linux kernel TCP BBR congestion control (when bbr and fq or fq_codel qdisc are supported by the kernel) for higher throughput on high-latency or lossy links. Safely skipped if kernel support is unavailable.',
    ),
  );
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.ListValue,
    'tailscale_web_access',
    _('Tailscale Web UI Access (:1680)'),
    _(
      'Trust Tailscale peers (100.64.0.0/10 and fd7a:115c:a1e0::/48) to open the Web UI on port 1680 without a password or token. In Auto mode this is active only when a Tailscale interface, firewall zone, or Tailscale node is configured on the router.',
    ),
  );
  o.value('auto', _('Auto (when Tailscale is active)'));
  o.value('1', _('On (always trust 100.64.0.0/10)'));
  o.value('0', _('Off (require password or token)'));
  o.default = 'auto';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.Value,
    'luci_launcher_url',
    _('LuCI Launcher URL'),
    _(
      'Custom HTTP or HTTPS URL used when opening Tachyon from LuCI (Services -> Tachyon). Leave empty to use http://<router-host>:1680 automatically.',
    ),
  );
  o.placeholder = 'https://tachyon.example.com';
  o.rmempty = true;
  o.validate = function (_section_id, value) {
    const trimmed = `${value ?? ''}`.trim();
    if (!trimmed) return true;
    if (/[\s\u0000-\u001F\u007F]/.test(trimmed)) {
      return _('URL must not contain spaces or control characters');
    }
    try {
      const parsed = new URL(trimmed);
      if (
        (parsed.protocol === 'http:' || parsed.protocol === 'https:') &&
        Boolean(parsed.hostname)
      ) {
        return true;
      }
    } catch {
      // Fall through to validation message below
    }
    return _(
      'Use a valid HTTP or HTTPS URL (e.g. https://tachyon.example.com)',
    );
  };

  o = section.taboption(
    'services',
    form.Flag,
    'luci_launcher_auto_open',
    _('Auto-open panel from LuCI'),
    _(
      'Automatically open the Tachyon web panel in a new tab when visiting Services -> Tachyon in LuCI. Disable to show manual launch buttons only.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.Flag,
    'enable_yacd',
    _('Enable YACD'),
    `<a href="${main.getClashUIUrl()}" target="_blank">${main.getClashUIUrl()}</a>`,
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.Flag,
    'enable_yacd_wan_access',
    _('Enable YACD WAN Access'),
    _(
      'Allows access to YACD from the WAN. Make sure to open the appropriate port in your firewall.',
    ),
  );
  o.depends('enable_yacd', '1');
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.Value,
    'yacd_secret_key',
    _('YACD Secret Key'),
    _(
      'Secret key for authenticating access to YACD and Clash API (required when YACD WAN access is enabled, optional for LAN).',
    ),
  );
  o.depends('enable_yacd', '1');
  o.rmempty = true;
  o.validate = function (section_id, value) {
    if (
      typeof document !== 'undefined' &&
      document.body?.getAttribute('data-tachyon-ui-mode') === 'simple'
    ) {
      return true;
    }
    if (
      this.section.formvalue(section_id, 'enable_yacd') === '1' &&
      this.section.formvalue(section_id, 'enable_yacd_wan_access') === '1' &&
      (!value || !`${value}`.trim())
    ) {
      return _('Secret key is required when YACD WAN access is enabled');
    }
    return true;
  };

  o = section.taboption(
    'services',
    form.ListValue,
    'disable_quic',
    _('Disable QUIC'),
    _tr(
      'Отключение QUIC улучшает совместимость видеосервисов. Режим «Только для прокси» блокирует UDP/443 только на туннелируемом трафике; режим «Да (весь трафик)» режет любой UDP/443 на маршруте и несовместим с SSL-VPN / DTLS (Cisco AnyConnect и аналоги) — для них используйте «Только для прокси» или добавьте шлюзы ниже.',
      'Disable the QUIC protocol to improve compatibility or fix issues with video streaming. "Only for proxy" rejects QUIC only on proxied traffic; "Yes (all traffic)" drops all UDP/443 and is incompatible with SSL-VPN / DTLS (AnyConnect and similar) unless bypassed via Corporate VPN Gateways.',
    ),
  );
  o.value('off', _('No'));
  o.value('tunneled', _('Only for proxy'));
  o.value('all', _('Yes (all traffic)'));
  o.default = 'off';
  o.rmempty = false;
  o.cfgvalue = function (section_id) {
    const value = uci.get(UCI_PACKAGE, section_id, 'disable_quic');
    // legacy flag values keep their meaning across the mode split
    if (
      value === 'tunneled' ||
      value === '1' ||
      value === 'true' ||
      value === 'yes' ||
      value === 'on'
    )
      return 'tunneled';
    return value === 'all' ? 'all' : 'off';
  };

  o = section.taboption(
    'services',
    form.Flag,
    'block_doh',
    _('Block DoH'),
    _(
      'Block well-known DNS-over-HTTPS resolver IPs so LAN clients cannot bypass the router DNS',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.ListValue,
    'dns_intercept_all',
    _('Intercept All LAN DNS'),
    _(
      'Redirect every LAN DNS query (port 53) to the router resolver, refuse DNS-over-TLS (853) and block well-known DNS-over-HTTPS resolvers, so clients with their own DNS cannot bypass domain sections. Excluded clients are not affected.',
    ),
  );
  o.value('auto', _('Auto (on while a section is Fail-Closed)'));
  o.value('1', _('On'));
  o.value('0', _('Off'));
  o.default = 'auto';
  o.rmempty = false;
  guardFailClosedChange(
    o,
    (value) => value === '0',
    _(
      'With the intercept off, clients using their own DNS get real addresses and skip domain-based sections.',
    ),
  );
  // Auto follows Fail-Closed at runtime (service/kill_switch.uc); say so loudly,
  // since the stored value alone reads as a plain default.
  const dnsFailClosedSections = failClosedSectionNames();
  if (dnsFailClosedSections.length > 0) {
    o.description +=
      ' <strong>' +
      _(
        'Fail-Closed is set in sections %h, so in Auto mode the intercept is ON now. Choose Off if clients need their own DNS (for example a VPN app).',
      ).format(dnsFailClosedSections.join(', ')) +
      '</strong>';
  }

  o = section.taboption(
    'services',
    form.Flag,
    'wifi_calling_direct',
    _('Wi-Fi Calling Direct (VoWiFi)'),
    _(
      'Route IPsec IKEv2 / ESP-in-UDP (UDP 500, 4500) directly via WAN so mobile Wi-Fi Calling works reliably without VPN interference',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.Flag,
    'corporate_vpn_direct',
    _tr(
      'Корпоративный VPN напрямую (SSL-VPN / AnyConnect)',
      'Corporate VPN Direct (SSL-VPN / DTLS)',
    ),
    _tr(
      'Пропускать трафик корпоративных VPN-шлюзов (UDP/TCP 443 DTLS/TLS и UDP 500/4500) напрямую через WAN в обход перехвата и правила Disable QUIC.',
      'Route corporate VPN gateways (DTLS UDP/443, TLS, IKEv2 UDP 500/4500) directly via WAN before TPROXY/TUN and Disable QUIC.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.DynamicList,
    'corporate_vpn_gateways',
    _tr(
      'Шлюзы корпоративного VPN (IP / CIDR / домены)',
      'Corporate VPN Gateways (IP / CIDR / Domains)',
    ),
    _tr(
      'Адреса или домены корпоративных шлюзов AnyConnect/GlobalProtect/Fortinet, которые всегда идут напрямую через WAN.',
      'Gateway IP addresses, CIDRs, or hostnames for corporate SSL-VPN clients to always bypass interception.',
    ),
  );
  o.depends('corporate_vpn_direct', '1');
  o.rmempty = true;
  o.placeholder = 'vpn.company.com, 198.51.100.10';

  o = section.taboption(
    'services',
    form.ListValue,
    'bittorrent_policy',
    _('BitTorrent / P2P Policy'),
    _(
      'Control how BitTorrent and P2P traffic is handled: allow normal routing, force direct via WAN to prevent VPN bans, or block completely.',
    ),
  );
  o.value('off', _('Off (Allow)'));
  o.value('direct', _('Direct (Bypass Proxy / Leak Protection)'));
  o.value('block', _('Block BitTorrent Traffic'));
  o.default = 'off';
  o.rmempty = false;
  o.cfgvalue = function (section_id) {
    const val = uci.get(UCI_PACKAGE, section_id, 'bittorrent_policy');
    if (val === 'direct' || val === 'block' || val === 'off') return val;
    const legacy = uci.get(UCI_PACKAGE, section_id, 'isolate_p2p');
    return legacy === '1' ? 'direct' : 'off';
  };
  o.write = function (section_id, value) {
    uci.set(UCI_PACKAGE, section_id, 'bittorrent_policy', value);
    uci.set(
      UCI_PACKAGE,
      section_id,
      'isolate_p2p',
      value === 'direct' ? '1' : '0',
    );
  };

  o = section.taboption(
    'services',
    form.Value,
    'p2p_ports',
    _('P2P Client Ports'),
    _(
      'Pin P2P policy to the torrent client\'s own ports, comma separated. Each entry is "proto", "proto:port" or "proto:port-port" (tcp/udp). Without a port the whole protocol is matched.',
    ),
  );
  o.depends('bittorrent_policy', 'direct');
  o.depends('bittorrent_policy', 'block');
  o.placeholder = 'tcp:6881,udp:6881-6889';
  o.validate = function (_section_id, value) {
    if (!value || !value.trim()) {
      return true;
    }

    const entries = value.split(',');
    for (const entry of entries) {
      const trimmed = entry.trim();
      if (
        !/^((tcp|udp):)?[0-9]{1,5}(-[0-9]{1,5})?$|^(tcp|udp)$/.test(trimmed)
      ) {
        return _(
          'Each entry must be "proto", "proto:port" or "proto:port-port" (tcp/udp), e.g. tcp:6881,udp:6881-6889',
        );
      }

      const portSpec = trimmed.includes(':')
        ? trimmed.split(':')[1]
        : /^[0-9]/.test(trimmed)
          ? trimmed
          : null;
      if (!portSpec) {
        continue;
      }

      const bounds = portSpec.split('-').map(Number);
      if (
        bounds.some(
          (port) => !Number.isInteger(port) || port < 1 || port > 65535,
        )
      ) {
        return _('Ports must be between 1 and 65535');
      }

      if (bounds.length === 2 && bounds[0] > bounds[1]) {
        return _('Port range start must not exceed its end');
      }
    }

    return true;
  };

  o = section.taboption(
    'services',
    form.Flag,
    'desync_addr_health',
    _tr(
      'Автоматически переключаться с проблемных адресов (Desync)',
      'Automatically Switch Away From Degraded IPs (Desync)',
    ),
    _tr(
      'Отслеживает отказы по конкретным IP (например, узлы CDN) и временно уводит проблемный адрес в конец списка без блокировки всего хоста.',
      'Tracks per-IP failures (e.g. CDN edge nodes) and softly deprioritizes failing addresses in memory without blocking the entire host.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.Value,
    'desync_addr_fail_threshold',
    _tr(
      'Порог отказов до карантина IP',
      'Failure Threshold Before Deprioritizing IP',
    ),
  );
  o.depends('desync_addr_health', '1');
  o.datatype = 'range(1,10)';
  o.default = '3';
  o.rmempty = true;

  o = section.taboption(
    'services',
    form.Value,
    'desync_addr_quarantine_secs',
    _tr(
      'Длительность карантина адреса (сек)',
      'Address Quarantine Duration (s)',
    ),
  );
  o.depends('desync_addr_health', '1');
  o.datatype = 'range(60,7200)';
  o.default = '600';
  o.rmempty = true;

  o = section.taboption(
    'services',
    form.Flag,
    'desync_addr_probe_attribution',
    _tr(
      'Проверять причину контрольной пробой',
      'Verify Failure Cause via Control Probe',
    ),
    _tr(
      'Перед переводом IP в карантин проверяет, проблема на стороне самого адреса или выбранного профиля десинхронизации.',
      'Runs a direct control ClientHello probe before deprioritizing an IP to separate address issues from strategy mismatches.',
    ),
  );
  o.depends('desync_addr_health', '1');
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.Flag,
    'priority_desync_degradation_failover',
    _tr(
      'Резервный перенос при деградации потока Desync',
      'Priority Failover on Desync Stream Degradation',
    ),
    _tr(
      'При замирании потоков (~16 КиБ), дросселировании скорости или обрывах после рукопожатия через Desync подтверждает деградацию контрольной пробой и временно переводит группу приоритета на резервный прокси с автовозвратом.',
      'Confirms post-handshake Desync stream stalls (~16 KiB), throttling, or resets via probe and temporarily fails over the priority group to backup proxies with cooldown recovery.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'services',
    form.Value,
    'desync_extra',
    _tr(
      'Дополнительные параметры Desync (JSON)',
      'Extra Desync Parameters (JSON)',
    ),
    _tr(
      'Необязательный JSON-объект дополнительных полей outbound типа desync в конфигурации tachyon-core (например: {"repeats": 2}).',
      'Optional JSON object merged into desync outbounds in tachyon-core config (e.g. {"repeats": 2}).',
    ),
  );
  o.rmempty = true;
  o.placeholder = '{"repeats": 2}';
  o.validate = function (_section_id, value) {
    const raw = `${value || ''}`.trim();
    if (!raw) return true;
    try {
      const parsed = JSON.parse(raw);
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
        return _tr(
          'Ожидается JSON-объект, например {"repeats": 2}',
          'Expected a JSON object, e.g. {"repeats": 2}',
        );
      }
      return true;
    } catch {
      return _tr('Некорректный JSON', 'Invalid JSON');
    }
  };

  /* @tachyon-full-only:start */
  if (typeof main.isLightEdition !== 'function' || !main.isLightEdition()) {
    o = section.taboption(
      'services',
      form.DummyValue,
      '_tachyon_stream_panel',
      _tr(
        'Tachyon Stream (торрент-стример)',
        'Tachyon Stream (Torrent Streamer)',
      ),
    );
    o.cfgvalue = function () {
      return '';
    };
    o.write = function () {};
    o.remove = function () {};
    o.renderWidget = function (section_id) {
      const card = E('div', {
        id: 'tachyon-stream-status-card',
        class: 'tachyon-stream-card',
      });

      // 1. Intro & clear explanation
      const introBox = E('div', { class: 'tachyon-stream-intro' }, [
        E(
          'p',
          { class: 'tachyon-stream-intro-text' },
          _tr(
            'Собственный легковесный торрент-стример на Pure Rust, встроенный в Tachyon Full и совместимый с API TorrServer (без сторонних пакетов и Go-бинарников). Позволяет смотреть фильмы и сериалы с торрентов онлайн на Smart TV, приставках и в приложениях Lampa, Num, Kodi, VLC без скачивания файла. Кэш хранится в ОЗУ или на внешнем USB с защитой флеш-памяти роутера. Пока служба выключена, она не запущена и не расходует ОЗУ.',
            'Built-in Pure-Rust torrent streamer integrated into Tachyon Full and compatible with the TorrServer HTTP/Range API (zero extra packages or Go binaries). Lets you stream torrents online to Smart TV, Lampa, Num, Kodi, or VLC without saving the file first. Keeps cache in RAM or on an external USB drive with router flash protection. Uses zero RAM while stopped.',
          ),
        ),
        E('div', { class: 'tachyon-stream-tags' }, [
          E('span', { class: 'tachyon-stream-tag' }, 'Pure Rust'),
          E('span', { class: 'tachyon-stream-tag' }, 'TorrServer API'),
          E(
            'span',
            { class: 'tachyon-stream-tag' },
            'Lampa · Num · Kodi · VLC · DLNA',
          ),
          E(
            'span',
            { class: 'tachyon-stream-tag' },
            _tr('Защита NAND-памяти', 'NAND Flash Guard'),
          ),
        ]),
      ]);

      // 2. Live status row
      const statusRow = E('div', { class: 'tachyon-stream-status-row' });
      const badgeWrap = E('span', { class: 'tachyon-stream-badge' });
      const dot = E('span', { class: 'tachyon-stream-dot' });
      const badgeLabel = E('span', {}, _tr('Проверка…', 'Checking…'));
      badgeWrap.appendChild(dot);
      badgeWrap.appendChild(badgeLabel);

      const detailLine = E(
        'span',
        { class: 'tachyon-stream-detail' },
        _tr('Опрос службы…', 'Querying service…'),
      );
      statusRow.appendChild(badgeWrap);
      statusRow.appendChild(detailLine);

      // 3. Player endpoint strip (shown while running)
      const endpointRow = E('div', {
        class: 'tachyon-stream-endpoint',
        hidden: true,
      });
      const endpointCode = E('code', {}, 'http://127.0.0.1:8090/');
      const endpointLabel = E(
        'div',
        { class: 'tachyon-stream-endpoint-label' },
        [
          E(
            'span',
            {},
            _tr(
              'Адрес для Lampa / TorrServe / Kodi:',
              'Player URL (Lampa / TorrServe / Kodi):',
            ),
          ),
          endpointCode,
        ],
      );
      const btnCopyEndpoint = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button',
        },
        _tr('Скопировать', 'Copy'),
      );
      endpointRow.appendChild(endpointLabel);
      endpointRow.appendChild(btnCopyEndpoint);

      // 4. Service actions
      const actionsRow = E('div', { class: 'tachyon-stream-actions' });
      const btnStart = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button cbi-button-action',
          hidden: true,
        },
        _tr('Включить и запустить', 'Enable & Start'),
      );
      const btnRestart = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button',
          hidden: true,
        },
        _tr('Перезапустить', 'Restart'),
      );
      const btnStop = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button cbi-button-negative',
          hidden: true,
        },
        _tr('Остановить', 'Stop'),
      );
      const btnRefresh = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button',
        },
        _tr('Обновить статус', 'Refresh'),
      );
      const openLink = E(
        'a',
        {
          href: '#',
          target: '_blank',
          rel: 'noopener noreferrer',
          class: 'btn cbi-button cbi-button-action',
          style: 'text-decoration:none;',
          hidden: true,
        },
        _tr('Открыть веб-панель', 'Open Web Panel'),
      );

      actionsRow.appendChild(btnStart);
      actionsRow.appendChild(openLink);
      actionsRow.appendChild(btnRestart);
      actionsRow.appendChild(btnStop);
      actionsRow.appendChild(btnRefresh);

      // 5. Settings block
      const settingsBox = E('div', {
        class: 'tachyon-stream-settings',
        hidden: true,
      });
      const settingsHead = E('div', { class: 'tachyon-stream-settings-head' }, [
        E(
          'span',
          { class: 'tachyon-stream-settings-title' },
          _tr('Параметры Tachyon Stream', 'Tachyon Stream Settings'),
        ),
      ]);

      const makeInput = (type, placeholder, extraAttrs = {}) =>
        E('input', {
          type,
          class: 'tachyon-stream-input',
          placeholder: placeholder || '',
          ...extraAttrs,
        });

      const inpPort = makeInput('number', '8090', { min: '1', max: '65535' });
      const inpCacheMb = makeInput('number', '32', { min: '4', max: '512' });
      const inpReadahead = makeInput('number', '8', { min: '2', max: '64' });
      const inpConnLimit = makeInput('number', '24', { min: '2', max: '128' });
      const inpTotalPeers = makeInput('number', '64', { min: '4', max: '256' });
      const inpIdleTimeout = makeInput('number', '45', {
        min: '5',
        max: '3600',
      });
      const inpDiskPath = makeInput('text', '/mnt/sda1/stream-cache');
      const inpUser = makeInput('text', _tr('необязательно', 'optional'), {
        autocomplete: 'off',
        spellcheck: 'false',
      });
      const inpPass = makeInput('password', _tr('необязательно', 'optional'), {
        autocomplete: 'new-password',
        'data-1p-ignore': 'true',
        'data-lpignore': 'true',
      });

      const wrapField = (label, inputEl, hint = '') =>
        E('label', { class: 'tachyon-stream-field' }, [
          E('span', { class: 'tachyon-stream-field-label' }, label),
          inputEl,
          ...(hint
            ? [E('span', { class: 'tachyon-stream-field-hint' }, hint)]
            : []),
        ]);

      const settingsGrid = E('div', { class: 'tachyon-stream-settings-grid' }, [
        wrapField(
          _tr('Порт HTTP / API', 'HTTP / API Port'),
          inpPort,
          _tr(
            'Диапазон 1..65535 (по умолчанию 8090). При смене запущенный сервис перезапустится.',
            'Range 1..65535 (default 8090). Restarts automatically if running.',
          ),
        ),
        wrapField(
          _tr('Кэш в ОЗУ (МиБ)', 'RAM Cache (MiB)'),
          inpCacheMb,
          _tr(
            'От 4 до 512 МиБ (по умолчанию 32).',
            '4 to 512 MiB (default 32).',
          ),
        ),
        wrapField(
          _tr('Предзагрузка (кусков)', 'Readahead (pieces)'),
          inpReadahead,
          _tr('От 2 до 64 (по умолчанию 8).', '2 to 64 (default 8).'),
        ),
        wrapField(
          _tr('Пиров на раздачу', 'Peers per Torrent'),
          inpConnLimit,
          _tr('От 2 до 128 (по умолчанию 24).', '2 to 128 (default 24).'),
        ),
        wrapField(
          _tr('Макс. соединений (conntrack)', 'Max Total Peers'),
          inpTotalPeers,
          _tr(
            'Общий лимит пиров для защиты таблицы conntrack (4..256).',
            'Global peer cap for router conntrack safety (4..256).',
          ),
        ),
        wrapField(
          _tr('Таймаут простоя (сек)', 'Idle Timeout (s)'),
          inpIdleTimeout,
          _tr(
            'Отключать рой при отсутствии запросов плеера (5..3600).',
            'Close idle swarm when player disconnects (5..3600).',
          ),
        ),
        wrapField(
          _tr('Путь USB-кэша (опционально)', 'USB Cache Path (optional)'),
          inpDiskPath,
          _tr(
            'Только внешний накопитель (ext4/exfat/ntfs). Внутренняя NAND-память запрещена.',
            'External storage only. Internal router flash (NAND) is automatically blocked.',
          ),
        ),
        wrapField(
          _tr('Логин веб-панели / API', 'Web / API Username'),
          inpUser,
          _tr(
            'Оставьте пустым для доступа без пароля.',
            'Leave blank to disable auth.',
          ),
        ),
        wrapField(
          _tr('Пароль веб-панели / API', 'Web / API Password'),
          inpPass,
          _tr(
            'Basic Auth для веб-интерфейса и плееров.',
            'HTTP Basic Auth password.',
          ),
        ),
      ]);

      const makeSwitch = (label, checkedDefault = false) => {
        const cb = E('input', {
          type: 'checkbox',
          ...(checkedDefault ? { checked: true } : {}),
        });
        const node = E('label', { class: 'tachyon-stream-switch' }, [
          cb,
          E('span', {}, label),
        ]);
        return { cb, node };
      };

      const swDirect = makeSwitch(
        _tr(
          'Торрент-трафик напрямую (мимо прокси)',
          'Route Torrent Traffic Direct (Bypass Proxy)',
        ),
        false,
      );
      const swDht = makeSwitch(
        _tr('DHT (поиск пиров без трекеров)', 'Enable DHT (Trackerless Peers)'),
        true,
      );
      const swDlna = makeSwitch(
        _tr('DLNA / UPnP сервер для Smart TV', 'Enable DLNA / UPnP Server'),
        false,
      );

      const switchesRow = E('div', { class: 'tachyon-stream-switches' }, [
        swDirect.node,
        swDht.node,
        swDlna.node,
      ]);

      const settingsFooter = E('div', {
        class: 'tachyon-stream-settings-footer',
      });
      const btnSaveSettings = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button cbi-button-action',
        },
        _tr('Сохранить настройки', 'Save Settings'),
      );
      const btnResetSettings = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button',
        },
        _tr('Сбросить по умолчанию', 'Reset Defaults'),
      );
      const statusMsg = E('div', {
        class: 'tachyon-stream-msg',
        hidden: true,
      });

      settingsFooter.appendChild(btnSaveSettings);
      settingsFooter.appendChild(btnResetSettings);

      settingsBox.appendChild(settingsHead);
      settingsBox.appendChild(settingsGrid);
      settingsBox.appendChild(switchesRow);
      settingsBox.appendChild(settingsFooter);

      card.appendChild(introBox);
      card.appendChild(statusRow);
      card.appendChild(endpointRow);
      card.appendChild(actionsRow);
      card.appendChild(settingsBox);
      card.appendChild(statusMsg);

      const isRuLang = () => _tr('1', '0') === '1';
      let settingsHydrated = false;
      let latestEndpointUrl = 'http://127.0.0.1:8090/';

      const showMsg = (text, isError) => {
        statusMsg.textContent = text || '';
        statusMsg.className = isError
          ? 'tachyon-stream-msg tachyon-stream-msg--err'
          : 'tachyon-stream-msg tachyon-stream-msg--ok';
        statusMsg.hidden = !text;
      };

      const setButtonsBusy = (busy) => {
        btnStart.disabled = busy;
        btnRestart.disabled = busy;
        btnStop.disabled = busy;
        btnRefresh.disabled = busy;
        btnSaveSettings.disabled = busy;
        btnResetSettings.disabled = busy;
      };

      const syncUciSnapshot = (payload) => {
        if (
          !section_id ||
          typeof uci === 'undefined' ||
          !uci ||
          typeof uci.set !== 'function'
        ) {
          return;
        }
        const portVal = Number(payload?.port || 8090);
        if (Number.isInteger(portVal) && portVal >= 1 && portVal <= 65535) {
          uci.set(UCI_PACKAGE, section_id, 'stream_port', String(portVal));
        }
        if (typeof payload?.enabled === 'boolean') {
          uci.set(
            UCI_PACKAGE,
            section_id,
            'stream_enabled',
            payload.enabled ? '1' : '0',
          );
        }
        const directBypass =
          payload?.direct_bypass ?? payload?.settings?.direct_bypass;
        if (typeof directBypass === 'boolean') {
          uci.set(
            UCI_PACKAGE,
            section_id,
            'torrserver_direct_enabled',
            directBypass ? '1' : '0',
          );
        }
      };

      const populateSettingsForm = (payload, force = false) => {
        const s = payload?.settings || {};
        const formFocused =
          typeof document !== 'undefined' &&
          document.activeElement &&
          settingsBox.contains(document.activeElement);
        if (!force && settingsHydrated && formFocused) {
          return;
        }
        inpPort.value = String(payload?.port || 8090);
        inpCacheMb.value = String(s.cache_size_mb ?? 32);
        inpReadahead.value = String(s.readahead_pieces ?? 8);
        inpConnLimit.value = String(s.connections_limit ?? 24);
        inpTotalPeers.value = String(s.max_total_peers ?? 64);
        inpIdleTimeout.value = String(s.disconnect_timeout_secs ?? 45);
        inpDiskPath.value = String(s.disk_cache_path ?? '');
        inpUser.value = String(s.username ?? '');
        inpPass.value = String(s.password ?? '');
        swDirect.cb.checked = Boolean(
          payload?.direct_bypass ?? s.direct_bypass ?? false,
        );
        swDht.cb.checked =
          s.enable_dht === undefined ? true : Boolean(s.enable_dht);
        swDlna.cb.checked = Boolean(s.enable_dlna ?? false);
        settingsHydrated = true;
      };

      const renderStatus = (payload, forceSettings = false) => {
        const host =
          typeof window !== 'undefined' && window.location
            ? window.location.hostname
            : '127.0.0.1';
        const summary =
          typeof main.summarizeStreamStatus === 'function'
            ? main.summarizeStreamStatus(payload, isRuLang(), host)
            : {
                stateKind:
                  payload?.available === false
                    ? 'unavailable'
                    : payload?.running
                      ? 'running'
                      : 'stopped',
                badgeLabel:
                  payload?.available === false
                    ? _tr('Недоступно (Full)', 'Unavailable (Full only)')
                    : payload?.running
                      ? _tr('Работает', 'Running')
                      : _tr('Выключен', 'Stopped'),
                detailLine: `Port ${payload?.port || 8090}`,
                port: payload?.port || 8090,
                webUrl:
                  typeof main.buildStreamWebUrl === 'function'
                    ? main.buildStreamWebUrl(host, payload?.port || 8090)
                    : `http://${host}:${payload?.port || 8090}/`,
                showStart: payload?.available !== false && !payload?.running,
                showRestart:
                  payload?.available !== false && Boolean(payload?.running),
                showStop:
                  payload?.available !== false && Boolean(payload?.running),
                showOpenWeb:
                  payload?.available !== false && Boolean(payload?.running),
                showSettings: payload?.available !== false,
              };

        badgeLabel.textContent = summary.badgeLabel;
        detailLine.textContent = summary.detailLine;
        latestEndpointUrl = summary.webUrl;
        endpointCode.textContent = summary.webUrl;
        openLink.setAttribute('href', summary.webUrl);

        dot.style.background =
          summary.stateKind === 'running'
            ? 'var(--success, #30d158)'
            : summary.stateKind === 'stopped'
              ? 'var(--warn, #ff9f0a)'
              : 'var(--text3, #7f7f84)';

        btnStart.hidden = !summary.showStart;
        btnRestart.hidden = !summary.showRestart;
        btnStop.hidden = !summary.showStop;
        openLink.hidden = !summary.showOpenWeb;
        endpointRow.hidden = !summary.showOpenWeb;
        settingsBox.hidden = !summary.showSettings;

        if (summary.showSettings) {
          populateSettingsForm(payload, forceSettings || !settingsHydrated);
        }
        syncUciSnapshot(payload);
      };

      const fetchStatus = async (forceSettings = false) => {
        showMsg('', false);
        try {
          const res = await fetch('/api/stream/status', {
            method: 'GET',
            credentials: 'same-origin',
            cache: 'no-store',
          });
          const data = await res.json().catch(() => null);
          if (!res.ok || !data) {
            throw new Error((data && data.error) || `HTTP ${res.status}`);
          }
          renderStatus(data, forceSettings);
        } catch (err) {
          badgeLabel.textContent = _tr('Нет связи с API', 'API unavailable');
          detailLine.textContent = '';
          dot.style.background = 'var(--text3, #7f7f84)';
          btnStart.hidden = true;
          btnRestart.hidden = true;
          btnStop.hidden = true;
          openLink.hidden = true;
          endpointRow.hidden = true;
          settingsBox.hidden = true;
          showMsg(String((err && err.message) || err || ''), true);
        }
      };

      const runAction = async (action) => {
        setButtonsBusy(true);
        showMsg('', false);
        try {
          const res = await fetch('/api/stream/action', {
            method: 'POST',
            credentials: 'same-origin',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ action }),
          });
          const data = await res.json().catch(() => null);
          if (!res.ok || !data || data.ok === false) {
            throw new Error((data && data.error) || `HTTP ${res.status}`);
          }
          renderStatus(data, false);
        } catch (err) {
          showMsg(String((err && err.message) || err || ''), true);
        } finally {
          setButtonsBusy(false);
        }
      };

      const saveSettings = async (reset = false) => {
        showMsg('', false);
        let payloadBody = { reset: true };
        if (!reset) {
          const rawInput = {
            port: inpPort.value,
            direct_bypass: swDirect.cb.checked,
            cache_size_mb: inpCacheMb.value,
            readahead_pieces: inpReadahead.value,
            connections_limit: inpConnLimit.value,
            max_total_peers: inpTotalPeers.value,
            disconnect_timeout_secs: inpIdleTimeout.value,
            enable_dht: swDht.cb.checked,
            enable_dlna: swDlna.cb.checked,
            disk_cache_path: inpDiskPath.value,
            username: inpUser.value,
            password: inpPass.value,
          };
          if (typeof main.normalizeStreamSettingsInput === 'function') {
            const check = main.normalizeStreamSettingsInput(
              rawInput,
              isRuLang(),
            );
            if (!check.ok) {
              showMsg(check.error, true);
              return;
            }
            payloadBody = {
              port: check.value.port,
              direct_bypass: check.value.direct_bypass,
              settings: check.value,
            };
          } else {
            payloadBody = {
              port: Number(inpPort.value) || 8090,
              direct_bypass: swDirect.cb.checked,
              settings: rawInput,
            };
          }
        }

        setButtonsBusy(true);
        try {
          const res = await fetch('/api/stream/settings', {
            method: 'POST',
            credentials: 'same-origin',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify(payloadBody),
          });
          const data = await res.json().catch(() => null);
          if (!res.ok || !data || data.ok === false) {
            throw new Error((data && data.error) || `HTTP ${res.status}`);
          }
          renderStatus(data, true);
          showMsg(
            reset
              ? _tr(
                  'Настройки сброшены по умолчанию',
                  'Stream settings reset to defaults',
                )
              : _tr(
                  'Настройки Tachyon Stream сохранены',
                  'Tachyon Stream settings saved',
                ),
            false,
          );
        } catch (err) {
          showMsg(String((err && err.message) || err || ''), true);
        } finally {
          setButtonsBusy(false);
        }
      };

      btnCopyEndpoint.addEventListener('click', () => {
        const origText = _tr('Скопировать', 'Copy');
        const copiedText = _tr('Скопировано', 'Copied');
        const done = () => {
          btnCopyEndpoint.textContent = copiedText;
          setTimeout(() => {
            btnCopyEndpoint.textContent = origText;
          }, 1600);
        };
        if (navigator.clipboard && navigator.clipboard.writeText) {
          void navigator.clipboard
            .writeText(latestEndpointUrl)
            .then(done)
            .catch(() => {
              showMsg(latestEndpointUrl, false);
            });
        } else {
          showMsg(latestEndpointUrl, false);
        }
      });

      btnStart.addEventListener('click', () => void runAction('start'));
      btnRestart.addEventListener('click', () => void runAction('restart'));
      btnStop.addEventListener('click', () => void runAction('stop'));
      btnRefresh.addEventListener('click', () => void fetchStatus(true));
      btnSaveSettings.addEventListener('click', () => void saveSettings(false));
      btnResetSettings.addEventListener('click', () => void saveSettings(true));

      void fetchStatus(true);
      return card;
    };

    o = section.taboption(
      'services',
      form.DummyValue,
      '_tachyon_tv_skip_panel',
      _tr('Помощник YouTube для Smart TV', 'Smart TV YouTube Assistant'),
    );
    o.render = function () {
      const card = E('div', { class: 'tachyon-stream-card' });

      const introBox = E('div', { class: 'tachyon-stream-intro' }, [
        E(
          'div',
          { class: 'tachyon-stream-intro-title' },
          _tr(
            'Что такое Tachyon TV и как это работает?',
            'What is Tachyon TV and how does it work?',
          ),
        ),
        E(
          'div',
          { class: 'tachyon-stream-intro-desc' },
          _tr(
            'Встроенный сервис роутера (Pure Rust) подключается к приложению YouTube на вашем Smart TV, консоли или приставке через официальный YouTube Lounge и автоматически перематывает спонсорские интеграции, интро и рекламные паузы (в том числе приглушает рекламу без кнопки пропуска). Ничего устанавливать на телевизор не нужно.',
            'Built-in Pure Rust router service connects to the YouTube app on your Smart TV, console, or streaming box via YouTube Lounge and automatically skips sponsor segments, intros, and ads (muting unskippable ads). Nothing needs to be installed on the TV.',
          ),
        ),
        E('div', { class: 'tachyon-stream-intro-tags' }, [
          E(
            'span',
            { class: 'tachyon-stream-tag' },
            _tr('Автопоиск Smart TV в LAN', 'LAN Smart TV Discovery'),
          ),
          E(
            'span',
            { class: 'tachyon-stream-tag' },
            _tr('Привязка по ТВ-коду', 'TV Code Pairing'),
          ),
          E(
            'span',
            { class: 'tachyon-stream-tag' },
            _tr('Пропуск сегментов и рекламы', 'Sponsor & Ad Skip'),
          ),
        ]),
      ]);

      const statusRow = E('div', { class: 'tachyon-stream-status-row' });
      const badgeEl = E('span', { class: 'tachyon-stream-badge is-loading' });
      const badgeDot = E('span', { class: 'tachyon-stream-badge-dot' });
      const badgeText = E(
        'span',
        {},
        _tr('Проверка статуса...', 'Checking status...'),
      );
      badgeEl.appendChild(badgeDot);
      badgeEl.appendChild(badgeText);

      const metaEl = E('span', { class: 'tachyon-stream-meta' }, '');
      statusRow.appendChild(badgeEl);
      statusRow.appendChild(metaEl);

      const makeBtn = (label, cls = 'btn cbi-button') =>
        E('button', { type: 'button', class: cls }, label);

      const btnStart = makeBtn(
        _tr('Запустить', 'Start'),
        'btn cbi-button cbi-button-apply',
      );
      const btnRestart = makeBtn(_tr('Перезапустить', 'Restart'));
      const btnStop = makeBtn(
        _tr('Остановить', 'Stop'),
        'btn cbi-button cbi-button-remove',
      );
      const btnRefresh = makeBtn(_tr('Обновить', 'Refresh'));
      const btnDiscover = makeBtn(
        _tr('Найти Smart TV в сети', 'Discover LAN TVs'),
        'btn cbi-button cbi-button-action',
      );

      const actionsRow = E('div', { class: 'tachyon-stream-actions' }, [
        btnStart,
        btnRestart,
        btnStop,
        btnRefresh,
        btnDiscover,
      ]);

      const discoverListEl = E('div', {
        style: 'margin-top:8px;display:none;flex-direction:column;gap:6px;',
      });

      const pairBox = E('div', { class: 'tachyon-stream-settings' }, [
        E('div', { class: 'tachyon-stream-settings-head' }, [
          E(
            'span',
            { class: 'tachyon-stream-settings-title' },
            _tr('Привязка телевизора по ТВ-коду', 'Pair TV via Code'),
          ),
          E(
            'span',
            { class: 'tachyon-stream-meta' },
            _tr(
              'YouTube на ТВ -> Настройки -> Связь по ТВ-коду',
              'YouTube on TV -> Settings -> Link with TV code',
            ),
          ),
        ]),
      ]);

      const inpTvCode = E('input', {
        type: 'text',
        class: 'cbi-input-text tachyon-stream-input',
        placeholder: _tr('Например: 123 456 789 012', 'e.g. 123 456 789 012'),
        autocomplete: 'off',
      });
      const inpTvName = E('input', {
        type: 'text',
        class: 'cbi-input-text tachyon-stream-input',
        placeholder: _tr(
          'Название (например: Гостиная LG)',
          'Name (e.g. Living Room TV)',
        ),
        autocomplete: 'off',
      });
      const btnPairCode = makeBtn(
        _tr('Привязать ТВ', 'Pair TV'),
        'btn cbi-button cbi-button-action',
      );

      pairBox.appendChild(
        E('div', { class: 'tachyon-stream-settings-grid' }, [
          E('label', { class: 'tachyon-stream-field' }, [
            E(
              'span',
              { class: 'tachyon-stream-field-label' },
              _tr('ТВ-код (9–12 цифр)', 'TV Code (9-12 digits)'),
            ),
            inpTvCode,
          ]),
          E('label', { class: 'tachyon-stream-field' }, [
            E(
              'span',
              { class: 'tachyon-stream-field-label' },
              _tr('Имя устройства (опционально)', 'Device Name (optional)'),
            ),
            inpTvName,
          ]),
        ]),
      );
      pairBox.appendChild(
        E('div', { class: 'tachyon-stream-settings-footer' }, [btnPairCode]),
      );

      const devicesBox = E('div', { class: 'tachyon-stream-settings' }, [
        E('div', { class: 'tachyon-stream-settings-head' }, [
          E(
            'span',
            { class: 'tachyon-stream-settings-title' },
            _tr('Привязанные устройства', 'Paired Devices'),
          ),
        ]),
      ]);
      const devicesListEl = E('div', {
        style: 'display:flex;flex-direction:column;gap:8px;',
      });
      devicesBox.appendChild(devicesListEl);

      const settingsBox = E('div', { class: 'tachyon-stream-settings' }, [
        E('div', { class: 'tachyon-stream-settings-head' }, [
          E(
            'span',
            { class: 'tachyon-stream-settings-title' },
            _tr('Фильтры и параметры пропуска', 'Skip Filters & Parameters'),
          ),
        ]),
      ]);

      const isRuLang = () => _tr('1', '0') === '1';
      const categoryDefs = Array.isArray(main.TV_SKIP_CATEGORIES)
        ? main.TV_SKIP_CATEGORIES
        : [
            {
              id: 'sponsor',
              labelEn: 'Sponsor',
              labelRu: 'Спонсорские вставки',
            },
            { id: 'selfpromo', labelEn: 'Self-promo', labelRu: 'Самореклама' },
            { id: 'interaction', labelEn: 'Interaction', labelRu: 'Призывы' },
            { id: 'intro', labelEn: 'Intro', labelRu: 'Заставки' },
            { id: 'outro', labelEn: 'Outro', labelRu: 'Титры' },
            { id: 'preview', labelEn: 'Preview', labelRu: 'Анонсы' },
            {
              id: 'music_offtopic',
              labelEn: 'Non-music',
              labelRu: 'Немузыкальные',
            },
            { id: 'filler', labelEn: 'Filler', labelRu: 'Оффтоп' },
          ];

      const catCheckboxes = new Map();
      const catGrid = E(
        'div',
        { class: 'tachyon-stream-switches', style: 'margin-bottom:10px;' },
        categoryDefs.map((cat) => {
          const cb = E('input', { type: 'checkbox' });
          catCheckboxes.set(cat.id, cb);
          return E('label', { class: 'tachyon-stream-switch' }, [
            cb,
            E('span', {}, isRuLang() ? cat.labelRu : cat.labelEn),
          ]);
        }),
      );

      const cbSkipAds = E('input', { type: 'checkbox' });
      const cbMuteAds = E('input', { type: 'checkbox' });
      const adsSwitches = E('div', { class: 'tachyon-stream-switches' }, [
        E('label', { class: 'tachyon-stream-switch' }, [
          cbSkipAds,
          E(
            'span',
            {},
            _tr(
              'Автоматически нажимать «Пропустить рекламу»',
              'Auto-click "Skip Ad"',
            ),
          ),
        ]),
        E('label', { class: 'tachyon-stream-switch' }, [
          cbMuteAds,
          E(
            'span',
            {},
            _tr(
              'Приглушать звук на время рекламы без пропуска',
              'Mute audio during unskippable ads',
            ),
          ),
        ]),
      ]);

      const inpMinSeg = E('input', {
        type: 'number',
        class: 'cbi-input-text tachyon-stream-input',
        min: '0.5',
        max: '30',
        step: '0.5',
        placeholder: '2.0',
      });
      const inpSkipLead = E('input', {
        type: 'number',
        class: 'cbi-input-text tachyon-stream-input',
        min: '0',
        max: '5',
        step: '0.1',
        placeholder: '0.4',
      });
      const inpWhitelist = E('textarea', {
        class: 'cbi-input-text tachyon-stream-input',
        rows: '2',
        placeholder: _tr(
          'Каналы-исключения (через запятую или с новой строки)',
          'Whitelisted channel names (comma or newline separated)',
        ),
        style: 'min-height:54px;resize:vertical;',
      });

      const paramsGrid = E('div', { class: 'tachyon-stream-settings-grid' }, [
        E('label', { class: 'tachyon-stream-field' }, [
          E(
            'span',
            { class: 'tachyon-stream-field-label' },
            _tr('Мин. длительность сегмента (сек)', 'Min segment length (s)'),
          ),
          inpMinSeg,
        ]),
        E('label', { class: 'tachyon-stream-field' }, [
          E(
            'span',
            { class: 'tachyon-stream-field-label' },
            _tr('Упреждение перемотки (сек)', 'Skip lead time (s)'),
          ),
          inpSkipLead,
        ]),
        E(
          'label',
          {
            class: 'tachyon-stream-field',
            style: 'grid-column:1 / -1;',
          },
          [
            E(
              'span',
              { class: 'tachyon-stream-field-label' },
              _tr(
                'Белый список каналов (не перематывать)',
                'Whitelisted Channels',
              ),
            ),
            inpWhitelist,
          ],
        ),
      ]);

      const btnSaveSettings = makeBtn(
        _tr('Сохранить настройки', 'Save Settings'),
        'btn cbi-button cbi-button-action',
      );
      const statusMsg = E('div', {
        class: 'tachyon-stream-msg',
        hidden: true,
      });

      settingsBox.appendChild(catGrid);
      settingsBox.appendChild(adsSwitches);
      settingsBox.appendChild(paramsGrid);
      settingsBox.appendChild(
        E('div', { class: 'tachyon-stream-settings-footer' }, [
          btnSaveSettings,
        ]),
      );

      card.appendChild(introBox);
      card.appendChild(statusRow);
      card.appendChild(actionsRow);
      card.appendChild(discoverListEl);
      card.appendChild(pairBox);
      card.appendChild(devicesBox);
      card.appendChild(settingsBox);
      card.appendChild(statusMsg);

      let busy = false;
      let hydrated = false;
      let lastAvailable = true;
      let lastRunning = false;

      const syncActionButtons = () => {
        if (!lastAvailable) {
          btnStart.disabled = true;
          btnRestart.disabled = true;
          btnStop.disabled = true;
          btnRefresh.disabled = true;
          btnDiscover.disabled = true;
          btnPairCode.disabled = true;
          btnSaveSettings.disabled = true;
          return;
        }
        btnStart.disabled = busy || lastRunning;
        btnRestart.disabled = busy || !lastRunning;
        btnStop.disabled = busy || !lastRunning;
        btnRefresh.disabled = busy;
        btnDiscover.disabled = busy;
        btnPairCode.disabled = busy;
        btnSaveSettings.disabled = busy;
      };

      const setMsg = (text, kind = '') => {
        statusMsg.textContent = text;
        statusMsg.hidden = !text;
        statusMsg.className = 'tachyon-stream-msg';
        if (kind) statusMsg.classList.add(`is-${kind}`);
      };

      const renderDevicesList = (devices) => {
        devicesListEl.replaceChildren();
        if (!Array.isArray(devices) || devices.length === 0) {
          devicesListEl.appendChild(
            E(
              'div',
              { class: 'tachyon-stream-meta' },
              _tr(
                'Пока нет привязанных телевизоров. Нажмите «Найти Smart TV в сети» или введите ТВ-код выше.',
                'No paired TVs yet. Click "Discover LAN TVs" or enter a TV code above.',
              ),
            ),
          );
          return;
        }
        for (const dev of devices) {
          const statusLabel =
            typeof main.formatTvDeviceStatus === 'function'
              ? main.formatTvDeviceStatus(dev, isRuLang())
              : dev.connected
                ? _tr('Подключён', 'Connected')
                : _tr('Ожидание', 'Waiting');
          const row = E('div', {
            style:
              'display:flex;align-items:center;justify-content:space-between;gap:10px;padding:8px 10px;border:1px solid var(--border-color-low,rgba(128,128,128,0.22));border-radius:8px;flex-wrap:wrap;',
          });
          const left = E('div', { style: 'min-width:0;flex:1 1 220px;' }, [
            E(
              'div',
              { style: 'font-weight:600;font-size:13px;' },
              `${dev.name || dev.screen_id || dev.id}`,
            ),
            E(
              'div',
              { class: 'tachyon-stream-meta' },
              [
                statusLabel,
                dev.channel_name ? ` · ${dev.channel_name}` : '',
                ` · ${_tr('сегментов', 'segments')}: ${dev.skipped_segments || 0}`,
                ` · ${_tr('реклам', 'ads')}: ${dev.skipped_ads || 0}`,
                dev.last_error ? ` · ${dev.last_error}` : '',
              ].join(''),
            ),
          ]);
          const btnToggle = makeBtn(
            dev.enabled ? _tr('Выкл', 'Disable') : _tr('Вкл', 'Enable'),
          );
          const btnDel = makeBtn(
            _tr('Удалить', 'Remove'),
            'btn cbi-button cbi-button-remove',
          );
          btnToggle.addEventListener('click', () => {
            void callApi('/api/tv-skip/devices/toggle', 'POST', {
              id: dev.id,
              enabled: !dev.enabled,
            });
          });
          btnDel.addEventListener('click', () => {
            void callApi('/api/tv-skip/devices/delete', 'POST', {
              id: dev.id,
            });
          });
          row.appendChild(left);
          row.appendChild(
            E('div', { style: 'display:flex;gap:6px;align-items:center;' }, [
              btnToggle,
              btnDel,
            ]),
          );
          devicesListEl.appendChild(row);
        }
      };

      const renderStatus = (data, forceSettings = false) => {
        badgeEl.className = 'tachyon-stream-badge';
        const running = Boolean(data?.running);
        const available = data?.available !== false;
        lastRunning = running;
        lastAvailable = available;
        if (!available) {
          badgeEl.classList.add('is-missing');
          badgeText.textContent = _tr(
            'Доступно только в Full',
            'Full Edition Only',
          );
        } else if (running) {
          badgeEl.classList.add('is-running');
          badgeText.textContent = _tr('Сервис активен', 'Service Running');
        } else {
          badgeEl.classList.add('is-stopped');
          badgeText.textContent = _tr('Остановлен', 'Stopped');
        }
        metaEl.textContent = _tr(
          `Пропущено сегментов: ${data?.total_skipped_segments || 0} · реклам: ${data?.total_skipped_ads || 0}`,
          `Skipped segments: ${data?.total_skipped_segments || 0} · ads: ${data?.total_skipped_ads || 0}`,
        );
        syncActionButtons();

        renderDevicesList(data?.devices || []);

        const s = data?.settings;
        if (s && (!hydrated || forceSettings)) {
          hydrated = true;
          const activeCats = new Set(
            Array.isArray(s.categories) ? s.categories : [],
          );
          catCheckboxes.forEach((cb, id) => {
            cb.checked = activeCats.has(id);
          });
          cbSkipAds.checked = s.skip_ads !== false;
          cbMuteAds.checked = s.mute_ads !== false;
          inpMinSeg.value = String(s.min_segment_secs ?? 2.0);
          inpSkipLead.value = String(s.skip_lead_secs ?? 0.4);
          inpWhitelist.value = Array.isArray(s.channel_whitelist)
            ? s.channel_whitelist.join('\n')
            : '';
        }
      };

      const callApi = async (
        url,
        method = 'GET',
        body = null,
        forceSettings = false,
        applyStatus = true,
      ) => {
        busy = true;
        syncActionButtons();
        try {
          const resp = await fetch(url, {
            method,
            headers: body ? { 'Content-Type': 'application/json' } : undefined,
            body: body ? JSON.stringify(body) : undefined,
            cache: 'no-store',
          });
          const data = await resp.json().catch(() => ({}));
          if (!resp.ok || data.ok === false) {
            throw new Error(data.error || `HTTP ${resp.status}`);
          }
          if (applyStatus) {
            renderStatus(data, forceSettings);
          }
          return data;
        } catch (err) {
          setMsg(err?.message || String(err), 'error');
          return null;
        } finally {
          busy = false;
          syncActionButtons();
        }
      };

      btnStart.addEventListener('click', () => {
        setMsg('');
        void callApi('/api/tv-skip/action', 'POST', { action: 'start' });
      });
      btnRestart.addEventListener('click', () => {
        setMsg('');
        void callApi('/api/tv-skip/action', 'POST', { action: 'restart' });
      });
      btnStop.addEventListener('click', () => {
        setMsg('');
        void callApi('/api/tv-skip/action', 'POST', { action: 'stop' });
      });
      btnRefresh.addEventListener('click', () => {
        setMsg('');
        void callApi('/api/tv-skip/status', 'GET', null, false);
      });

      btnDiscover.addEventListener('click', async () => {
        setMsg(
          _tr(
            'Поиск Smart TV и Android TV в локальной сети (SSDP/mDNS/LAN)...',
            'Scanning LAN for Smart TVs and Android TVs (SSDP/mDNS/LAN)...',
          ),
        );
        const res = await callApi(
          '/api/tv-skip/discover',
          'GET',
          null,
          false,
          false,
        );
        discoverListEl.replaceChildren();
        const found = Array.isArray(res?.devices) ? res.devices : [];
        if (found.length === 0) {
          discoverListEl.style.display = 'none';
          setMsg(
            _tr(
              'Smart TV или Android TV в локальной сети не найдены. Убедитесь, что устройства находятся в той же сети, и при необходимости введите ТВ-код ниже.',
              'No Smart TV or Android TV devices found on LAN. Make sure devices are on the same network, or enter TV Code below.',
            ),
          );
          return;
        }
        setMsg('');
        discoverListEl.style.display = 'flex';
        for (const item of found) {
          const hasScreenId = Boolean(
            item.screen_id && String(item.screen_id).trim(),
          );
          const ipOrLoc = item.ip || item.location || item.screen_id || '';
          const btnAction = makeBtn(
            hasScreenId
              ? _tr('Добавить', 'Add')
              : _tr('По ТВ-коду', 'Use TV code'),
            hasScreenId ? 'btn cbi-button cbi-button-apply' : 'btn cbi-button',
          );
          btnAction.addEventListener('click', async () => {
            if (!hasScreenId) {
              if (item.name) {
                inpTvName.value = String(item.name);
              }
              inpTvCode.focus();
              setMsg(
                _tr(
                  `Откройте YouTube на «${item.name}» → Настройки → Связь по ТВ-коду и введите код ниже.`,
                  `Open YouTube on "${item.name}" → Settings → Link with TV code and enter it below.`,
                ),
              );
              return;
            }
            const paired = await callApi('/api/tv-skip/pair', 'POST', {
              screen_id: item.screen_id,
              name: item.name,
            });
            if (paired) {
              setMsg(
                _tr(
                  `Устройство ${item.name} привязано.`,
                  `Paired ${item.name}.`,
                ),
                'success',
              );
            }
          });
          const titleLine = E(
            'div',
            { style: 'font-size:12px;font-weight:500;' },
            ipOrLoc
              ? `${item.name} (${ipOrLoc})`
              : String(item.name || 'Smart TV'),
          );
          const infoChildren = hasScreenId
            ? [titleLine]
            : [
                titleLine,
                E(
                  'div',
                  { style: 'font-size:11px;opacity:0.78;' },
                  _tr(
                    'YouTube не запущен или не отдаёт ID экрана по LAN — откройте YouTube на ТВ и повторите поиск или свяжите по ТВ-коду',
                    'YouTube is closed or hides LAN screen ID — open YouTube on TV and rescan, or link via TV code',
                  ),
                ),
              ];
          discoverListEl.appendChild(
            E(
              'div',
              {
                style:
                  'display:flex;align-items:center;justify-content:space-between;gap:8px;padding:6px 10px;border:1px dashed var(--border-color-low,rgba(128,128,128,0.28));border-radius:8px;',
              },
              [
                E(
                  'div',
                  { style: 'display:flex;flex-direction:column;gap:2px;' },
                  infoChildren,
                ),
                btnAction,
              ],
            ),
          );
        }
      });

      btnPairCode.addEventListener('click', async () => {
        const rawCode = inpTvCode.value || '';
        const normalized =
          typeof main.normalizeTvPairingCode === 'function'
            ? main.normalizeTvPairingCode(rawCode)
            : rawCode.replace(/\D+/g, '');
        if (!normalized) {
          setMsg(
            _tr(
              'Введите корректный ТВ-код из 9–12 цифр из настроек YouTube на телевизоре.',
              'Enter a valid 9-12 digit TV code from YouTube settings on your TV.',
            ),
            'error',
          );
          return;
        }
        inpTvCode.value = normalized;
        setMsg(_tr('Привязка телевизора...', 'Pairing TV...'));
        const res = await callApi('/api/tv-skip/pair', 'POST', {
          tv_code: normalized.replace(/\D+/g, ''),
          name: (inpTvName.value || '').trim(),
        });
        if (res) {
          inpTvCode.value = '';
          inpTvName.value = '';
          setMsg(
            _tr(
              'Телевизор привязан и добавлен в мониторинг.',
              'TV paired successfully.',
            ),
            'success',
          );
        }
      });

      btnSaveSettings.addEventListener('click', async () => {
        const categories = [];
        catCheckboxes.forEach((cb, id) => {
          if (cb.checked) categories.push(id);
        });
        const whitelist =
          typeof main.parseChannelWhitelist === 'function'
            ? main.parseChannelWhitelist(inpWhitelist.value || '')
            : (inpWhitelist.value || '')
                .split(/[\n,;]+/)
                .map((s) => s.trim())
                .filter(Boolean);
        const res = await callApi(
          '/api/tv-skip/settings',
          'POST',
          {
            enabled: true,
            categories,
            skip_ads: cbSkipAds.checked,
            mute_ads: cbMuteAds.checked,
            min_segment_secs: Number(inpMinSeg.value) || 2.0,
            skip_lead_secs: Number(inpSkipLead.value) || 0.4,
            channel_whitelist: whitelist,
          },
          true,
        );
        if (res) {
          setMsg(
            _tr(
              'Настройки Tachyon TV сохранены.',
              'Tachyon TV settings saved.',
            ),
            'success',
          );
        }
      });

      void callApi('/api/tv-skip/status', 'GET', null, true);
      return card;
    };
  }
  /* @tachyon-full-only:end */

  o = section.taboption(
    'updates',
    form.Flag,
    'list_update_enabled',
    _('Enable list updates'),
    _('Enable automatic updates for remote lists and rule sets'),
  );
  o.default = '1';
  o.rmempty = false;

  // ── GitHub API token (issue #226) ─────────────────────────────────────────
  // GitHub counts the unauthenticated API budget per IP. Everyone behind the
  // same exit node (WARP, CGNAT) shares 60 requests/hour; a personal access
  // token lifts that to 5000 per account without any other change.
  const isValidGithubToken = function (val) {
    return /^(?:gh[pousr]_[A-Za-z0-9_]{36,255}|github_pat_[A-Za-z0-9_]{22,255}|[A-Fa-f0-9]{40})$/.test(
      val,
    );
  };
  o = section.taboption(
    'updates',
    form.Value,
    'github_token',
    _('GitHub API Token (optional)'),
    _(
      'Personal access token to avoid the 60 req/hour per-IP GitHub API limit during update checks. Leave empty if update checks work fine.',
    ),
  );
  o.password = true;
  o.rmempty = true;
  o.cfgvalue = function (section_id) {
    const raw = (uci.get(UCI_PACKAGE, section_id, 'github_token') || '').trim();
    if (raw !== '' && !isValidGithubToken(raw)) {
      uci.unset(UCI_PACKAGE, section_id, 'github_token');
      return '';
    }
    return raw;
  };
  o.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (val && isValidGithubToken(val)) {
      uci.set(UCI_PACKAGE, section_id, 'github_token', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'github_token');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'github_token');
  };
  o.validate = function (section_id, value) {
    const v = (value || '').trim();
    if (v !== '' && !isValidGithubToken(v))
      return _(
        'Does not look like a GitHub token (expected ghp_… / github_pat_… or a 40-hex classic token)',
      );
    return true;
  };
  disablePasswordAutofill(o);

  o = section.taboption(
    'updates',
    form.Value,
    'update_interval',
    _('List Update Frequency'),
    _('Use duration format like 1d, 12h or 30m'),
  );
  o.depends('list_update_enabled', '1');
  o.placeholder = '1d';
  o.default = '1d';
  o.rmempty = false;
  o.cfgvalue = function (section_id) {
    return uci.get(UCI_PACKAGE, section_id, 'update_interval') || '1d';
  };
  o.write = function (section_id, value) {
    const normalized = value ? `${value}`.trim() : '';

    if (normalized.length) {
      uci.set(UCI_PACKAGE, section_id, 'update_interval', normalized);
    } else {
      uci.set(UCI_PACKAGE, section_id, 'update_interval', '1d');
    }
  };
  o.validate = function (_section_id, value) {
    const normalized = value ? `${value}`.trim() : '';

    if (!normalized.length) {
      return _('Use duration format like 1d, 12h or 30m');
    }

    if (isCoreDuration(normalized)) {
      return true;
    }

    return _('Use duration format like 1d, 12h or 30m');
  };

  const updateListsBtn = section.taboption(
    'updates',
    form.Button,
    '_update_lists_now',
    _('Manual list update'),
    _('Force immediate download and refresh of all remote lists and rule sets'),
  );
  updateListsBtn.inputtitle = _('Update lists now');
  updateListsBtn.inputstyle = 'action';
  updateListsBtn.depends('list_update_enabled', '1');
  updateListsBtn.onclick = function () {
    const steps = [
      { key: 'starting', label: _('Preparing') },
      { key: 'downloading', label: _('Downloading lists') },
      { key: 'applying', label: _('Applying rules') },
    ];

    function renderStepIcon(state) {
      if (state === 'done')
        return E(
          'span',
          {
            style:
              'display: inline-flex; align-items: center; color: var(--color-green-base, #2ecc71); font-weight: 600;',
          },
          [
            typeof main !== 'undefined' && main.renderCheckIcon
              ? main.renderCheckIcon(14)
              : '\u2713',
          ],
        );
      if (state === 'error')
        return E(
          'span',
          {
            style:
              'display: inline-flex; align-items: center; color: var(--color-red-base, #e74c3c); font-weight: 600;',
          },
          [
            typeof main !== 'undefined' && main.renderXIcon
              ? main.renderXIcon(14)
              : '\u2717',
          ],
        );
      if (state === 'active')
        return E(
          'span',
          {
            class: 'spinning',
            style:
              'display: inline-flex; align-items: center; color: var(--color-blue-base, #3498db);',
          },
          [
            typeof main !== 'undefined' && main.renderRotateCcwIcon24
              ? main.renderRotateCcwIcon24()
              : '\u25CB',
          ],
        );
      return E(
        'span',
        {
          style:
            'display: inline-flex; align-items: center; color: var(--text-color-medium, #999);',
        },
        '\u25CB',
      );
    }

    const stepsContainer = E('div', {
      style: 'display: flex; flex-direction: column; gap: 8px; margin: 12px 0;',
    });
    const stepEls = steps.map((step) => {
      const row = E(
        'div',
        {
          style:
            'display: flex; align-items: center; gap: 8px; padding: 4px 0; transition: opacity 0.3s;',
        },
        [
          renderStepIcon('pending'),
          E(
            'span',
            {
              style: 'font-size: 13px; color: var(--text-color-medium, #666);',
            },
            step.label,
          ),
        ],
      );
      stepsContainer.appendChild(row);
      return {
        el: row,
        iconEl: row.childNodes[0],
        labelEl: row.childNodes[1],
        key: step.key,
      };
    });

    const detailText = E(
      'p',
      {
        style:
          'margin: 4px 0 0; font-size: 12px; color: var(--text-color-medium, #999); min-height: 18px;',
      },
      _('Starting lists update...'),
    );

    let pollTimer = null;
    let pollAttempts = 0;
    const maxPollAttempts = 120;

    function stopPolling() {
      if (pollTimer) {
        window.clearInterval(pollTimer);
        pollTimer = null;
      }
    }

    function updateSteps(progress) {
      let reached = false;
      for (const s of stepEls) {
        if (s.key === progress) {
          s.iconEl.replaceChildren(renderStepIcon('active'));
          s.labelEl.style.color = 'var(--text-color-high, #333)';
          s.labelEl.style.fontWeight = '500';
          reached = true;
        } else if (!reached) {
          s.iconEl.replaceChildren(renderStepIcon('done'));
          s.labelEl.style.color = 'var(--text-color-medium, #999)';
          s.labelEl.style.fontWeight = 'normal';
        } else {
          s.iconEl.replaceChildren(renderStepIcon('pending'));
          s.labelEl.style.color = 'var(--text-color-medium, #999)';
          s.labelEl.style.fontWeight = 'normal';
        }
      }
    }

    function markAllDone() {
      for (const s of stepEls) {
        s.iconEl.replaceChildren(renderStepIcon('done'));
        s.labelEl.style.color = 'var(--text-color-medium, #999)';
      }
    }

    function markError(failedKey) {
      let found = false;
      for (const s of stepEls) {
        if (s.key === failedKey) {
          s.iconEl.replaceChildren(renderStepIcon('error'));
          s.labelEl.style.color = 'var(--color-red-base, #e74c3c)';
          found = true;
        } else if (!found) {
          s.iconEl.replaceChildren(renderStepIcon('done'));
        }
      }
    }

    const closeBtn = E(
      'button',
      {
        class: 'btn cbi-button cbi-button-neutral',
        type: 'button',
        click: function () {
          stopPolling();
          ui.hideModal();
          ui.addNotification(
            null,
            E('p', _('Lists update is continuing in the background.')),
            'info',
          );
        },
      },
      _('Close'),
    );

    const modalBody = E(
      'div',
      { style: 'display: flex; flex-direction: column; gap: 4px;' },
      [stepsContainer, detailText],
    );

    ui.showModal(_('Updating lists...'), [
      modalBody,
      E(
        'div',
        { class: 'button-row', style: 'margin-top: 16px; text-align: right;' },
        [closeBtn],
      ),
    ]);

    let checkInFlight = false;
    let listModalSeenActive = false;

    function isListModalActive() {
      if (!modalBody.isConnected) return false;
      const overlayActive =
        typeof document === 'undefined' ||
        !document.body ||
        Boolean(document.body.classList?.contains?.('modal-overlay-active'));
      if (overlayActive) {
        listModalSeenActive = true;
      } else if (listModalSeenActive) {
        return false;
      }
      return true;
    }

    function checkStatus() {
      if (checkInFlight) return;
      if (!isListModalActive()) {
        stopPolling();
        return;
      }
      checkInFlight = true;
      pollAttempts++;
      return fs
        .exec('/usr/bin/tachyon', ['list_update_status'])
        .then(function (res) {
          if (!isListModalActive()) {
            stopPolling();
            return;
          }
          let data = {};
          try {
            data = JSON.parse((res.stdout || '').trim() || '{}');
          } catch (e) {}

          if (data.running) {
            if (data.progress) {
              updateSteps(data.progress);
            }
            if (data.message) {
              detailText.textContent = _(data.message) || data.message;
            }
            if (pollAttempts >= maxPollAttempts) {
              stopPolling();
              if (modalBody.isConnected) ui.hideModal();
              ui.addNotification(
                null,
                E(
                  'p',
                  _(
                    'Lists update is still running in background. You can check system logs.',
                  ),
                ),
                'info',
              );
            }
          } else {
            stopPolling();
            if (data.success !== false) {
              markAllDone();
              detailText.textContent = _(
                'Lists and rule sets successfully updated!',
              );
              detailText.style.color = 'var(--color-green-base, #2ecc71)';
              setTimeout(function () {
                if (modalBody.isConnected) ui.hideModal();
                ui.addNotification(
                  null,
                  E('p', _('Lists and rule sets successfully updated!')),
                  'info',
                );
              }, 1200);
            } else {
              if (data.progress) markError(data.progress);
              detailText.textContent = data.message || _('Update failed');
              detailText.style.color = 'var(--color-red-base, #e74c3c)';
              setTimeout(function () {
                if (modalBody.isConnected) ui.hideModal();
                ui.addNotification(
                  null,
                  E(
                    'p',
                    _('Error updating lists:') +
                      ' ' +
                      (data.message || _('Update failed')),
                  ),
                  'error',
                );
              }, 2000);
            }
          }
        })
        .catch(function () {
          if (pollAttempts >= maxPollAttempts) {
            stopPolling();
            if (modalBody.isConnected) ui.hideModal();
          }
        })
        .finally(function () {
          checkInFlight = false;
        });
    }

    return fs
      .exec('/usr/bin/tachyon', ['list_update_async'])
      .then(function () {
        pollTimer = window.setInterval(checkStatus, 2000);
      })
      .catch(function (err) {
        ui.hideModal();
        ui.addNotification(
          null,
          E('p', _('Error updating lists:') + ' ' + (err.message || err)),
          'error',
        );
      });
  };

  o = section.taboption(
    'updates',
    form.Flag,
    'download_all_presets',
    _('Pre-download all preset lists'),
    _(
      'Cache all built-in lists, databases, and remote lists configured in sections. Recommended if you have plenty of storage space or USB drive.',
    ),
  );
  o.depends('list_update_enabled', '1');
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'updates',
    form.ListValue,
    'component_update_channel',
    _('Update channel'),
    _(
      'Choose whether to receive stable releases only or include beta and RC pre-releases',
    ),
  );
  o.value('auto', _('Auto (match installed build)'));
  o.value('stable', _('Stable releases only'));
  o.value('beta', _('Beta and RC (pre-releases)'));
  o.default = 'auto';
  o.rmempty = false;

  o = section.taboption(
    'updates',
    form.Flag,
    'component_update_check_enabled',
    _('Automatic component update checks'),
    _('Automatically check installed components for new versions'),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'updates',
    form.Value,
    'component_update_check_interval',
    _('Component update check interval'),
    _('Use duration format like 1d, 12h or 30m'),
  );
  o.depends('component_update_check_enabled', '1');
  o.placeholder = '1d';
  o.default = '1d';
  o.rmempty = false;
  o.cfgvalue = function (section_id) {
    return (
      uci.get(UCI_PACKAGE, section_id, 'component_update_check_interval') ||
      '1d'
    );
  };
  o.write = function (section_id, value) {
    const normalized = value ? `${value}`.trim() : '';
    uci.set(
      UCI_PACKAGE,
      section_id,
      'component_update_check_interval',
      normalized.length ? normalized : '1d',
    );
  };
  o.validate = function (_section_id, value) {
    const normalized = value ? `${value}`.trim() : '';

    if (normalized.length && isCoreDuration(normalized)) {
      return true;
    }

    return _('Use duration format like 1d, 12h or 30m');
  };

  o = section.taboption(
    'updates',
    form.Flag,
    'component_auto_update_enabled',
    _('Automatic component updates'),
    _('Automatically download and install new versions of components'),
  );
  o.depends('component_update_check_enabled', '1');
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'updates',
    form.ListValue,
    'component_auto_update_mode',
    _('Auto-update mode'),
    _(
      'Choose whether to install updates immediately when detected or at a scheduled time (e.g. maintenance window)',
    ),
  );
  o.depends('component_auto_update_enabled', '1');
  o.value('immediate', _('Immediately upon release'));
  o.value('schedule', _('By schedule'));
  o.default = 'immediate';
  o.rmempty = false;

  o = section.taboption(
    'updates',
    form.Value,
    'component_auto_update_time',
    _('Scheduled auto-update time'),
    _(
      'Time of day to run scheduled component updates in HH:MM (24h) format, e.g. 04:00',
    ),
  );
  o.depends({
    component_auto_update_enabled: '1',
    component_auto_update_mode: 'schedule',
  });
  o.placeholder = '04:00';
  o.default = '04:00';
  o.rmempty = false;
  o.validate = function (_section_id, value) {
    const normalized = value ? `${value}`.trim() : '';
    if (/^([01]?[0-9]|2[0-3]):[0-5][0-9]$/.test(normalized)) {
      return true;
    }
    return _('Enter a valid time in HH:MM format (00:00 to 23:59)');
  };

  const validateWindowTime = function (_section_id, value) {
    const normalized = value ? `${value}`.trim() : '';
    if (
      normalized === '' ||
      /^([01]?[0-9]|2[0-3]):[0-5][0-9]$/.test(normalized)
    ) {
      return true;
    }
    return _('Enter a valid time in HH:MM format (00:00 to 23:59)');
  };

  o = section.taboption(
    'updates',
    form.Value,
    'component_auto_update_window_start',
    _('Update window start'),
    _(
      'Start of the daily update window in HH:MM (24h). Inside the window the router waits for a quiet moment instead of updating at a fixed minute. Empty uses the scheduled time above.',
    ),
  );
  o.depends({
    component_auto_update_enabled: '1',
    component_auto_update_mode: 'schedule',
  });
  o.placeholder = '04:00';
  o.rmempty = true;
  o.validate = validateWindowTime;

  o = section.taboption(
    'updates',
    form.Value,
    'component_auto_update_window_end',
    _('Update window end'),
    _(
      'End of the daily update window in HH:MM (24h). An end earlier than the start means the window crosses midnight, e.g. 22:00 to 06:00. Empty means one hour after the start.',
    ),
  );
  o.depends({
    component_auto_update_enabled: '1',
    component_auto_update_mode: 'schedule',
  });
  o.placeholder = '05:00';
  o.rmempty = true;
  o.validate = validateWindowTime;

  o = section.taboption(
    'updates',
    form.Value,
    'component_auto_update_max_connections',
    _('Max active connections'),
    _(
      'Skip scheduled updates while the core has more active connections than this. 0 disables the limit.',
    ),
  );
  o.depends({
    component_auto_update_enabled: '1',
    component_auto_update_mode: 'schedule',
  });
  o.datatype = 'uinteger';
  o.placeholder = '0';
  o.rmempty = true;

  o = section.taboption(
    'updates',
    form.Value,
    'component_auto_update_max_clients',
    _('Max active clients'),
    _(
      'Skip scheduled updates while more LAN clients have active connections. 0 disables the limit.',
    ),
  );
  o.depends({
    component_auto_update_enabled: '1',
    component_auto_update_mode: 'schedule',
  });
  o.datatype = 'uinteger';
  o.placeholder = '0';
  o.rmempty = true;

  o = section.taboption(
    'updates',
    form.MultiValue,
    'component_auto_update_targets',
    _('Eligible components for auto-update'),
    _('Select which components are permitted to update automatically'),
  );
  o.depends('component_auto_update_enabled', '1');
  o.value('all', _('All components'));
  o.value('tachyon', _('Tachyon'));
  o.value('tachyon-core', _('Tachyon Core'));
  o.value('luci_app_tachyon', _('LuCI Web UI'));
  o.default = ['all'];
  o.rmempty = false;

  o = section.taboption(
    'updates',
    form.Flag,
    'component_backup_enabled',
    _('Save component backup before update'),
    _(
      'Keep the previous working binary/package on the router flash for instant offline rollback if needed. Consumes extra storage.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'updates',
    form.Value,
    'latency_test_url',
    _('Latency test URL'),
    _(
      'Default address for checking server availability and latency. URLTest uses its own address.',
    ),
  );
  latencyTestUrlChoices().forEach((value) => o.value(value));
  o.default =
    main.DEFAULT_LATENCY_TEST_URL || 'https://www.gstatic.com/generate_204';
  o.rmempty = false;
  o.validate = function (_section_id, value) {
    return validateLatencyTestUrl(value);
  };

  o = section.taboption(
    'updates',
    form.ListValue,
    'latency_test_mode',
    _('Latency Measurement Mode'),
    _(
      'Standard measures full connection establishment + HTTP HEAD request. KeepAlive / Warm Latency (via experimental.unified_delay) measures the 2nd HTTP HEAD request over an already established TLS session (similar to Happ KeepAlive mode; does not reflect initial handshake RTT).',
    ),
  );
  o.default = 'standard';
  o.rmempty = false;
  o.value('standard', _('Standard (Handshake + HTTP HEAD)'));
  o.value('keepalive', _('KeepAlive / Warm Latency (Established Session)'));

  o = section.taboption(
    'updates',
    form.Flag,
    'download_lists_via_proxy',
    _('Download lists through a section'),
    _('Download remote lists and rule sets via the selected section'),
  );
  configureDownloadViaProxyFlag(o, 'download_lists_via_proxy_section');

  o = section.taboption(
    'updates',
    form.ListValue,
    'download_lists_via_proxy_section',
    _('Download lists through'),
  );
  o.depends('download_lists_via_proxy', '1');
  configureDownloadSectionOption(
    o,
    'download_lists_via_proxy_section',
    capabilities,
    'download_lists_via_proxy',
  );

  o = section.taboption(
    'updates',
    form.Flag,
    'download_components_via_proxy',
    _('Download components through a section'),
    _('Download component packages via the selected section'),
  );
  configureDownloadViaProxyFlag(o, 'download_components_via_proxy_section');

  o = section.taboption(
    'updates',
    form.ListValue,
    'download_components_via_proxy_section',
    _('Download components through'),
  );
  o.depends('download_components_via_proxy', '1');
  configureDownloadSectionOption(
    o,
    'download_components_via_proxy_section',
    capabilities,
    'download_components_via_proxy',
  );

  o = section.taboption(
    'advanced',
    form.Flag,
    'lite_mode',
    _tr(
      'Tachyon Lite (Эко-режим для слабых MIPS/MIPSEL роутеров)',
      'Tachyon Lite (Eco Mode for Low-Power MIPS/MIPSEL Routers)',
    ),
    _tr(
      'Комплексная защита слабых процессоров (QCA9531 / MT7628, 650 МГц) от 100% загрузки и отвала Wi-Fi/LuCI при прокачке трафика (VLESS WS, Hysteria2): понижает приоритет прокси (nice 15), включает мгновенный пропуск установленных сессий через ct mark Short-Circuit + connlimit в nftables, ужимает таймауты conntrack (600с / буферы 256КБ) и замораживает фоновые проверки при активном трафике.',
      'Comprehensive stabilization for low-power MIPS/MIPSEL routers (QCA9531 / MT7628, 650 MHz) to prevent 100% CPU lockups and Wi-Fi/LuCI drops under heavy VLESS WS / Hysteria2 traffic: lowers proxy priority (nice 15), enables nftables ct mark Short-Circuit + connlimit, tightens conntrack timeouts (600s / 256KB buffers), and hibernates background probes during active traffic.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'advanced',
    form.Flag,
    'dont_touch_dhcp',
    _('Dont Touch My DHCP!'),
    _('Tachyon will not modify your DHCP configuration'),
  );
  o.default = '0';
  o.rmempty = false;
  guardFailClosedChange(
    o,
    (value) => value === '1',
    _(
      'Without Tachyon managing dnsmasq, LAN clients stop getting answers through Tachyon and skip domain-based sections.',
    ),
  );

  o = section.taboption(
    'advanced',
    form.Flag,
    'section_failover_enabled',
    _('Auto-failover of proxy sections'),
    _(
      'Watchdog probes every Connection section; when the active one fails several checks in a row, traffic switches to a healthy backup and Telegram is notified. Requires a config reload to take effect.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'advanced',
    form.Value,
    'section_failover_threshold',
    _('Failover failure threshold'),
    _('Number of consecutive failed probes before switching sections'),
  );
  o.depends('section_failover_enabled', '1');
  o.default = '3';
  o.placeholder = '3';
  o.rmempty = false;
  o.datatype = 'range(1,30)';

  o = section.taboption(
    'advanced',
    form.ListValue,
    'config_path',
    _('Config File Path'),
    _(
      'Select path for tachyon-core config file. Change this ONLY if you know what you are doing',
    ),
  );
  o.value('/etc/tachyon/tachyon.yaml', 'Flash (/etc/tachyon/tachyon.yaml)');
  o.value(
    '/tmp/tachyon-core/tachyon.yaml',
    'RAM (/tmp/tachyon-core/tachyon.yaml)',
  );
  o.value(
    '/etc/tachyon-core/config.json',
    'Flash (/etc/tachyon-core/config.json, legacy)',
  );
  o.value(
    '/tmp/tachyon-core/config.json',
    'RAM (/tmp/tachyon-core/config.json, legacy)',
  );
  o.default = '/etc/tachyon/tachyon.yaml';
  o.rmempty = false;

  o = section.taboption(
    'advanced',
    form.Value,
    'cache_path',
    _('Cache File Path'),
    _(
      'Select or enter path for tachyon-core cache file. Change this ONLY if you know what you are doing',
    ),
  );
  o.value(
    '/usr/share/tachyon-core/cache.db',
    'Flash (/usr/share/tachyon-core/cache.db)',
  );
  o.value('/tmp/tachyon-core/cache.db', 'RAM (/tmp/tachyon-core/cache.db)');
  o.default = '/tmp/tachyon-core/cache.db';
  o.rmempty = false;
  o.validate = function (section_id, value) {
    if (!value) {
      return _('Cache file path cannot be empty');
    }

    if (!value.startsWith('/')) {
      return _('Path must be absolute (start with /)');
    }

    if (!value.endsWith('cache.db')) {
      return _('Path must end with cache.db');
    }

    const parts = value.split('/').filter(Boolean);
    if (parts.length < 2) {
      return _('Path must contain at least one directory (like /tmp/cache.db)');
    }

    return true;
  };

  o = section.taboption(
    'advanced',
    form.Flag,
    'adaptive_checkpoint_enabled',
    _('Save Adaptive Profiles to External Storage'),
    _(
      'Opt-in versioned snapshots of learned Adaptive profiles on mounted external storage (USB). The working cache stays strictly in RAM (/tmp); keeps 2 newest SHA-256 verified generations and restores on cold start before traffic begins.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'advanced',
    form.Value,
    'adaptive_checkpoint_dir',
    _('Adaptive Checkpoints Directory (External Storage)'),
    _(
      'Directory on mounted external storage (for example /mnt/usb/tachyon-adaptive). Internal flash, overlay, and /tmp paths are blocked to protect flash memory.',
    ),
  );
  o.placeholder = '/mnt/usb/tachyon-adaptive';
  o.depends('adaptive_checkpoint_enabled', '1');
  o.validate = function (_section_id, value) {
    const v = String(value || '').trim();
    if (!v) return true;
    if (!v.startsWith('/')) {
      return _('Path must be absolute (start with /)');
    }
    if (v.includes('..')) {
      return _('Path must not contain ..');
    }
    return true;
  };

  o = section.taboption(
    'advanced',
    form.Value,
    'adaptive_checkpoint_interval_secs',
    _('Adaptive Checkpoint Interval (seconds)'),
    _(
      'Minimum interval between external storage writes when Adaptive revision changes (300 to 86400 seconds, default 1800).',
    ),
  );
  o.datatype = 'range(300,86400)';
  o.default = '1800';
  o.placeholder = '1800';
  o.depends('adaptive_checkpoint_enabled', '1');

  o = section.taboption(
    'advanced',
    form.DummyValue,
    '_adaptive_checkpoint_panel',
    _('Adaptive Checkpoints Status'),
  );
  o.cfgvalue = function () {
    return '';
  };
  o.renderWidget = function () {
    const statusBox = E(
      'div',
      {
        style:
          'font-size:12px;line-height:1.45;opacity:.9;margin-bottom:8px;word-break:break-word;',
      },
      _('Checking Adaptive checkpoint capability...'),
    );
    const saveBtn = E(
      'button',
      {
        type: 'button',
        class: 'cbi-button cbi-button-action',
      },
      _('Save snapshot now'),
    );
    const refreshBtn = E(
      'button',
      {
        type: 'button',
        class: 'cbi-button',
      },
      _('Refresh'),
    );

    const loadStatus = async () => {
      try {
        const res = await fetch('/api/desync/checkpoint/status', {
          credentials: 'same-origin',
        });
        const data = await res.json();
        if (!data || !data.core_supported) {
          statusBox.textContent =
            (data && data.unavailable_reason) ||
            _(
              'Current tachyon-core version does not support versioned Adaptive profile export.',
            );
          saveBtn.disabled = true;
          return;
        }
        const rev = Number(data.core?.revision || 0);
        const entries = Number(data.core?.entry_count || 0);
        const gens = Array.isArray(data.generations) ? data.generations : [];
        const mountText = data.mount_valid
          ? _('External storage ready')
          : data.mount_error || _('External storage not mounted');
        const restoreState = data.core?.last_restore?.state || 'idle';
        statusBox.textContent = `${_('Core support')}: v${data.core?.schema_version || 1} | ${_('Revision')}: ${rev} | ${_('Profiles')}: ${entries} | ${_('Stored generations')}: ${gens.length}/2 | ${mountText} | ${_('Cold-start restore')}: ${restoreState}`;
        saveBtn.disabled = !data.mount_valid;
      } catch (err) {
        statusBox.textContent = `${_('Failed to load checkpoint status')}: ${err?.message || err}`;
      }
    };

    saveBtn.addEventListener('click', async () => {
      saveBtn.disabled = true;
      try {
        const res = await fetch('/api/desync/checkpoint/save', {
          method: 'POST',
          credentials: 'same-origin',
          headers: { 'Content-Type': 'application/json' },
          body: '{}',
        });
        const data = await res.json();
        if (data && data.ok) {
          statusBox.textContent = data.saved
            ? `${_('Snapshot saved')}: rev ${data.generation?.revision || 0} (${data.generation?.entry_count || 0})`
            : `${_('Snapshot skipped')}: ${data.reason || 'up to date'}`;
        } else {
          statusBox.textContent =
            (data && data.error) || _('Failed to save snapshot');
        }
      } catch (err) {
        statusBox.textContent = `${_('Failed to save snapshot')}: ${err?.message || err}`;
      } finally {
        await loadStatus();
      }
    });
    refreshBtn.addEventListener('click', () => {
      void loadStatus();
    });

    void loadStatus();
    return E('div', { style: 'max-width:680px;' }, [
      statusBox,
      E('div', { style: 'display:flex;gap:8px;flex-wrap:wrap;' }, [
        saveBtn,
        refreshBtn,
      ]),
    ]);
  };

  o = section.taboption(
    'advanced',
    form.ListValue,
    'log_level',
    _('Log Level'),
    _('Select the log level for Tachyon Core'),
  );
  o.value('trace', 'Trace');
  o.value('debug', 'Debug');
  o.value('info', 'Info');
  o.value('warn', 'Warn');
  o.value('error', 'Error');
  o.value('fatal', 'Fatal');
  o.cfgvalue = function (section_id, set_value) {
    const val =
      arguments.length >= 2
        ? form.ListValue.prototype.cfgvalue.call(this, section_id, set_value)
        : form.ListValue.prototype.cfgvalue.call(this, section_id);
    return val === 'panic' ? 'fatal' : val;
  };
  o.default = 'warn';
  o.rmempty = false;

  // Anonymization and Security
  o = section.taboption(
    'advanced',
    form.ListValue,
    'webrtc_leak_protect',
    _('WebRTC Leak Protection'),
    _(
      'Detects and drops STUN/TURN packets in nftables to prevent real IP leaks via WebRTC.',
    ),
  );
  o.value('auto', _('Auto (on while a section is Fail-Closed)'));
  o.value('1', _('On'));
  o.value('0', _('Off'));
  o.default = 'auto';
  o.rmempty = false;
  guardFailClosedChange(
    o,
    (value) => value === '0',
    _(
      'With WebRTC protection off, a site opened through the proxy can learn the real address over STUN.',
    ),
  );
  // Auto follows Fail-Closed at runtime (service/kill_switch.uc).
  const webrtcFailClosedSections = failClosedSectionNames();
  if (webrtcFailClosedSections.length > 0) {
    o.description +=
      ' <strong>' +
      _(
        'Fail-Closed is set in sections %h, so in Auto mode WebRTC protection is ON now. Choose Off if direct calls or games need STUN.',
      ).format(webrtcFailClosedSections.join(', ')) +
      '</strong>';
  }

  const webrtcStunExceptionsOpt = section.taboption(
    'advanced',
    form.DummyValue,
    '_webrtc_stun_exceptions_panel',
    _tr('Исключения STUN (WebRTC)', 'STUN Exceptions (WebRTC)'),
  );
  webrtcStunExceptionsOpt.rawhtml = true;
  webrtcStunExceptionsOpt.renderWidget = function () {
    const root = E(
      'div',
      {
        class: 'tachyon-webrtc-stun-exceptions-card',
        style:
          'border:1px solid rgba(128,128,128,0.28);border-radius:8px;padding:12px;background:rgba(128,128,128,0.04);display:flex;flex-direction:column;gap:10px;',
      },
      [
        E(
          'div',
          { style: 'opacity:0.75;' },
          _tr('Загрузка исключений STUN…', 'Loading STUN exceptions…'),
        ),
      ],
    );

    let draftExceptions: Array<{
      id: string;
      enabled: boolean;
      label: string;
      source: string;
      target_mode: string;
      target_cidrs: string[];
      udp_ports: number[];
    }> = [];
    let derpInfo: {
      present?: boolean;
      updated_at?: number;
      ipv4_count?: number;
      ipv6_count?: number;
    } = {};
    let countersMap: Record<string, { packets: number; bytes: number }> = {};
    let busy = false;
    let statusMsg = '';
    let statusColor = 'inherit';

    const apiJson = async (
      url: string,
      method = 'GET',
      bodyObj: unknown = null,
    ) => {
      const res = await fetch(url, {
        method,
        credentials: 'same-origin',
        headers: bodyObj ? { 'Content-Type': 'application/json' } : undefined,
        body: bodyObj ? JSON.stringify(bodyObj) : undefined,
      });
      return res.json();
    };

    const formatDerpStatus = () => {
      if (!derpInfo?.present) {
        return _tr(
          'Кеш Tailscale DERP: не загружен (правила DERP закрыты до обновления)',
          'Tailscale DERP cache: empty (DERP rules stay closed until refreshed)',
        );
      }
      const ts = derpInfo.updated_at
        ? new Date(derpInfo.updated_at * 1000).toLocaleString()
        : '—';
      return _tr(
        `Кеш Tailscale DERP: IPv4 ${derpInfo.ipv4_count ?? 0}, IPv6 ${derpInfo.ipv6_count ?? 0}, обновлён ${ts}`,
        `Tailscale DERP cache: IPv4 ${derpInfo.ipv4_count ?? 0}, IPv6 ${derpInfo.ipv6_count ?? 0}, updated ${ts}`,
      );
    };

    const render = () => {
      const rows = draftExceptions.map((exc, idx) => {
        const cnt = countersMap[exc.id] || { packets: 0, bytes: 0 };
        const enabledInput = E('input', {
          type: 'checkbox',
          checked: exc.enabled ? 'checked' : undefined,
          change: (ev: Event) => {
            exc.enabled = Boolean((ev.target as HTMLInputElement).checked);
          },
        }) as HTMLInputElement;
        const labelInput = E('input', {
          type: 'text',
          class: 'cbi-input-text',
          style: 'width:130px;',
          placeholder: _tr('Метка', 'Label'),
          value: exc.label || '',
          input: (ev: Event) => {
            exc.label = (ev.target as HTMLInputElement).value;
          },
        }) as HTMLInputElement;
        const sourceInput = E('input', {
          type: 'text',
          class: 'cbi-input-text',
          style: 'width:155px;',
          placeholder: '192.168.1.50 / MAC',
          value: exc.source || '',
          input: (ev: Event) => {
            exc.source = (ev.target as HTMLInputElement).value;
          },
        }) as HTMLInputElement;
        const modeSelect = E(
          'select',
          {
            class: 'cbi-input-select',
            style: 'width:140px;',
            change: (ev: Event) => {
              exc.target_mode = (ev.target as HTMLSelectElement).value;
              render();
            },
          },
          [
            E(
              'option',
              {
                value: 'cidr',
                selected:
                  exc.target_mode !== 'tailscale_derp' ? 'selected' : undefined,
              },
              'IP / CIDR',
            ),
            E(
              'option',
              {
                value: 'tailscale_derp',
                selected:
                  exc.target_mode === 'tailscale_derp' ? 'selected' : undefined,
              },
              'Tailscale DERP',
            ),
          ],
        ) as HTMLSelectElement;
        const targetsInput = E('input', {
          type: 'text',
          class: 'cbi-input-text',
          style: 'width:190px;',
          placeholder: '203.0.113.0/24, 198.51.100.1',
          disabled:
            exc.target_mode === 'tailscale_derp' ? 'disabled' : undefined,
          value:
            exc.target_mode === 'tailscale_derp'
              ? _tr('Авто (DERP-карта)', 'Auto (DERP map)')
              : (exc.target_cidrs || []).join(', '),
          input: (ev: Event) => {
            exc.target_cidrs = (ev.target as HTMLInputElement).value
              .split(',')
              .map((s) => s.trim())
              .filter(Boolean);
          },
        }) as HTMLInputElement;
        const portsInput = E('input', {
          type: 'text',
          class: 'cbi-input-text',
          style: 'width:90px;',
          placeholder: '3478',
          value: (exc.udp_ports || [3478]).join(', '),
          input: (ev: Event) => {
            exc.udp_ports = (ev.target as HTMLInputElement).value
              .split(',')
              .map((s) => Number(s.trim()))
              .filter((n) => Number.isInteger(n) && n >= 1 && n <= 65535);
          },
        }) as HTMLInputElement;

        return E(
          'div',
          {
            style:
              'display:flex;flex-wrap:wrap;gap:6px;align-items:center;padding:8px;border:1px solid rgba(128,128,128,0.2);border-radius:6px;',
          },
          [
            enabledInput,
            labelInput,
            sourceInput,
            modeSelect,
            targetsInput,
            portsInput,
            E(
              'span',
              {
                style: 'font-size:11px;opacity:0.8;min-width:110px;',
              },
              `${cnt.packets} pkts / ${cnt.bytes} B`,
            ),
            E(
              'button',
              {
                type: 'button',
                class: 'cbi-button cbi-button-remove',
                click: () => {
                  draftExceptions.splice(idx, 1);
                  render();
                },
              },
              _tr('Удалить', 'Remove'),
            ),
          ],
        );
      });

      const warnBanner = E(
        'div',
        {
          style:
            'padding:8px 10px;border-radius:6px;border:1px solid rgba(217,119,6,0.45);background:rgba(217,119,6,0.1);font-size:12px;line-height:1.4;',
        },
        _tr(
          'Внимание: на уровне роутера исключение STUN действует на все приложения выбранного устройства (по IP/CIDR/MAC), а не только на одну программу.',
          'Warning: at the router level a STUN exception applies to all applications on the selected device (by IP/CIDR/MAC), not just a single program.',
        ),
      );

      const derpRow = E(
        'div',
        {
          style:
            'display:flex;flex-wrap:wrap;gap:8px;align-items:center;justify-content:space-between;font-size:12px;',
        },
        [
          E('span', { style: 'opacity:0.85;' }, formatDerpStatus()),
          E(
            'button',
            {
              type: 'button',
              class: 'cbi-button cbi-button-action',
              disabled: busy ? 'disabled' : undefined,
              click: async () => {
                if (busy) return;
                busy = true;
                statusMsg = _tr(
                  'Обновление списка Tailscale DERP…',
                  'Refreshing Tailscale DERP map…',
                );
                statusColor = 'inherit';
                render();
                try {
                  const res = await apiJson(
                    '/api/webrtc/stun-exceptions/refresh-derp',
                    'POST',
                  );
                  if (res?.ok) {
                    derpInfo = res.derp || {};
                    statusMsg = _tr(
                      'Список Tailscale DERP обновлён.',
                      'Tailscale DERP map refreshed.',
                    );
                    statusColor = '#16a34a';
                  } else {
                    statusMsg = String(res?.error || 'refresh failed');
                    statusColor = '#dc2626';
                  }
                } catch (e) {
                  statusMsg = String(e);
                  statusColor = '#dc2626';
                } finally {
                  busy = false;
                  render();
                }
              },
            },
            _tr(
              'Обновить список Tailscale DERP',
              'Refresh Tailscale DERP list',
            ),
          ),
        ],
      );

      const actionsRow = E(
        'div',
        { style: 'display:flex;flex-wrap:wrap;gap:8px;align-items:center;' },
        [
          E(
            'button',
            {
              type: 'button',
              class: 'cbi-button cbi-button-add',
              click: () => {
                draftExceptions.push({
                  id: `exc_${Date.now().toString(36)}`,
                  enabled: true,
                  label: '',
                  source: '',
                  target_mode: 'tailscale_derp',
                  target_cidrs: [],
                  udp_ports: [3478],
                });
                render();
              },
            },
            _tr('Добавить исключение', 'Add exception'),
          ),
          E(
            'button',
            {
              type: 'button',
              class: 'cbi-button cbi-button-save',
              disabled: busy ? 'disabled' : undefined,
              click: async () => {
                if (busy) return;
                busy = true;
                statusMsg = _tr('Сохранение…', 'Saving…');
                statusColor = 'inherit';
                render();
                try {
                  const res = await apiJson(
                    '/api/webrtc/stun-exceptions',
                    'POST',
                    { exceptions: draftExceptions },
                  );
                  if (res?.ok) {
                    draftExceptions = Array.isArray(res.exceptions)
                      ? res.exceptions
                      : draftExceptions;
                    statusMsg = _tr(
                      'Исключения STUN сохранены и применены.',
                      'STUN exceptions saved and applied.',
                    );
                    statusColor = '#16a34a';
                  } else {
                    statusMsg = String(res?.error || 'save failed');
                    statusColor = '#dc2626';
                  }
                } catch (e) {
                  statusMsg = String(e);
                  statusColor = '#dc2626';
                } finally {
                  busy = false;
                  render();
                }
              },
            },
            _tr('Сохранить исключения', 'Save exceptions'),
          ),
          statusMsg
            ? E(
                'span',
                { style: `font-size:12px;color:${statusColor};` },
                statusMsg,
              )
            : E('span', {}, ''),
        ],
      );

      root.innerHTML = '';
      root.appendChild(warnBanner);
      root.appendChild(derpRow);
      if (rows.length > 0) {
        rows.forEach((r) => root.appendChild(r));
      } else {
        root.appendChild(
          E(
            'div',
            { style: 'font-size:12px;opacity:0.7;' },
            _tr(
              'Исключения не настроены — все STUN-пакеты блокируются защитой WebRTC.',
              'No exceptions configured — all STUN packets are blocked by WebRTC protection.',
            ),
          ),
        );
      }
      root.appendChild(actionsRow);
    };

    void apiJson('/api/webrtc/stun-exceptions')
      .then((res) => {
        if (res?.ok) {
          draftExceptions = Array.isArray(res.exceptions) ? res.exceptions : [];
          derpInfo = res.derp || {};
          countersMap = res.counters || {};
        }
        render();
      })
      .catch(() => render());

    return root;
  };

  o = section.taboption(
    'advanced',
    form.Flag,
    'dns_doq_ech',
    _('Strict ECH + DoQ DNS Enforcer'),
    _(
      'Forces Tachyon Core to tunnel DNS requests via DoQ with Encrypted Client Hello (ECH) for SNI hiding.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.taboption(
    'advanced',
    form.ListValue,
    'qos_priority_engine',
    _('QoS Priority Engine (DSCP)'),
    _(
      'Prioritizes interactive DNS, VoIP/WebRTC and gaming via DSCP marking in nftables. Works cooperatively with OpenWrt SQM (CAKE/FQ_CoDel) without bufferbloat degradation.',
    ),
  );
  o.value('auto', _('Auto (cooperative with SQM/CAKE)'));
  o.value('1', _('Enabled (always prioritize)'));
  o.value('0', _('Disabled'));
  o.default = 'auto';
  o.rmempty = false;
  o.cfgvalue = function (section_id) {
    const v = uci.get(UCI_PACKAGE, section_id, 'qos_priority_engine');
    return v === undefined || v === null || v === '' ? 'auto' : v;
  };

  // WARP Generator Proxy Section
  o = section.taboption(
    'advanced',
    form.ListValue,
    'warp_proxy_section',
    _('WARP Generator Proxy Section'),
    _(
      'Section used for Cloudflare WARP API registration. If your ISP blocks Cloudflare API on WAN, select a proxy section (with Mixed proxy enabled) or a tunnel interface section (WireGuard / AmneziaWG / VPN). Leave empty to use direct WAN / default mixed proxy.',
    ),
  );
  o.value('', _('Default (Direct WAN / Default mixed proxy)'));
  o.cfgvalue = function (section_id) {
    return (
      uci.get(UCI_PACKAGE, section_id, 'warp_proxy_section') ||
      uci.get(UCI_PACKAGE, 'settings', 'warp_proxy_section') ||
      ''
    );
  };
  o.load = function (section_id) {
    const sections = this.map?.data?.state?.values?.[UCI_PACKAGE] ?? {};
    this.keylist = [];
    this.vallist = [];
    this.value('', _('Default (Direct WAN / Default mixed proxy)'));
    for (const secName in sections) {
      const sec = sections[secName];
      if (sec['.type'] === 'section' && sec.enabled !== '0') {
        const action = sec.action || 'section';
        const iface = sec.section_interface || sec.interface || '';
        const desc = iface ? ` (${action}: ${iface})` : ` (${action})`;
        this.value(secName, `${_('Section')}: ${sec.label || secName}${desc}`);
      }
    }

    const currentVal = this.cfgvalue(section_id);
    if (currentVal && !this.keylist.includes(currentVal)) {
      this.value(currentVal, `${_('Interface')}: ${currentVal}`);
    }

    if (
      typeof network !== 'undefined' &&
      typeof network.getDevices === 'function'
    ) {
      network
        .getDevices()
        .then(
          L.bind(function (devices) {
            (devices || []).forEach((dev) => {
              const name =
                typeof dev.getName === 'function' ? dev.getName() : dev.name;
              if (name && name !== 'lo' && !this.keylist.includes(name)) {
                const type =
                  typeof dev.getTypeI18n === 'function'
                    ? dev.getTypeI18n()
                    : typeof dev.getType === 'function'
                      ? dev.getType()
                      : '';
                const desc = type ? ` (${type})` : '';
                this.value(name, `${_('Interface')}: ${name}${desc}`);
              }
            });
          }, this),
        )
        .catch(() => null);
    }

    return currentVal;
  };
  o.write = function (section_id, value) {
    const normalized = value ? `${value}`.trim() : '';
    if (normalized) {
      uci.set(UCI_PACKAGE, section_id, 'warp_proxy_section', normalized);
      if (section_id !== 'settings' && uci.get(UCI_PACKAGE, 'settings')) {
        uci.set(UCI_PACKAGE, 'settings', 'warp_proxy_section', normalized);
      }
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'warp_proxy_section');
      if (section_id !== 'settings' && uci.get(UCI_PACKAGE, 'settings')) {
        uci.unset(UCI_PACKAGE, 'settings', 'warp_proxy_section');
      }
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'warp_proxy_section');
    if (section_id !== 'settings' && uci.get(UCI_PACKAGE, 'settings')) {
      uci.unset(UCI_PACKAGE, 'settings', 'warp_proxy_section');
    }
  };

  const resetOpt = section.taboption(
    'advanced',
    form.DummyValue,
    '_reset_settings',
    _('Reset Settings'),
    _(
      'Restores the Tachyon factory defaults: all rules, subscriptions, custom DNS servers and other options will be lost.',
    ),
  );
  resetOpt.rawhtml = true;
  resetOpt.cfgvalue = function () {
    return createResetSettingsWidget();
  };
  resetOpt.renderWidget = function () {
    return createResetSettingsWidget();
  };

  const snapshotsOpt = section.taboption(
    'advanced',
    form.DummyValue,
    '_snapshots',
    _('Config Snapshots'),
    _(
      'Save a snapshot of the working config and restore it later if something breaks.',
    ),
  );
  snapshotsOpt.rawhtml = true;
  snapshotsOpt.cfgvalue = function () {
    return createSnapshotsWidget();
  };
  snapshotsOpt.renderWidget = function () {
    return createSnapshotsWidget();
  };

  function createRecoveryBundleWidget() {
    const wrap = E('div', {
      id: 'tachyon-recovery-bundle-widget',
      style: 'display:flex;flex-direction:column;gap:8px;max-width:680px;',
    });

    const secretsLabel = E(
      'label',
      {
        style: 'display:inline-flex;align-items:center;gap:6px;cursor:pointer;',
      },
      [
        E('input', {
          type: 'checkbox',
          id: 'tachyon-recovery-include-secrets',
        }),
        E(
          'span',
          {},
          _tr(
            'Включить секреты, пароли и ключи',
            'Include secrets, passwords and keys',
          ),
        ),
      ],
    );

    const usbInput = E('input', {
      type: 'text',
      id: 'tachyon-recovery-usb-path',
      class: 'cbi-input-text',
      placeholder: '/mnt/sda1/tachyon-recovery.json',
      style: 'min-width:260px;font-variant-numeric:tabular-nums;',
    });

    const btnDownload = E(
      'button',
      { type: 'button', class: 'btn cbi-button cbi-button-action' },
      _tr('Скачать JSON', 'Download JSON'),
    );
    const btnSaveUsb = E(
      'button',
      { type: 'button', class: 'btn cbi-button cbi-button-positive' },
      _tr('Сохранить на USB/диск', 'Save to USB/Disk'),
    );
    const fileInput = E('input', {
      type: 'file',
      accept: '.json,application/json',
      style: 'display:none;',
    });
    const btnVerify = E(
      'button',
      { type: 'button', class: 'btn cbi-button cbi-button-neutral' },
      _tr('Проверить файл', 'Verify Bundle File'),
    );

    const statusEl = E('div', {
      style:
        'font-size:12px;line-height:1.45;opacity:0.9;font-variant-numeric:tabular-nums;white-space:pre-wrap;',
    });

    function setStatus(text, isError) {
      statusEl.textContent = text;
      statusEl.style.color = isError ? 'var(--tachyon-danger, #dc2626)' : '';
    }

    function includeSecretsChecked() {
      const cb = wrap.querySelector('#tachyon-recovery-include-secrets');
      return Boolean(cb && cb.checked);
    }

    btnDownload.addEventListener('click', function () {
      const inc = includeSecretsChecked() ? '1' : '0';
      setStatus(
        _tr('Подготовка пакета...', 'Building recovery bundle...'),
        false,
      );
      fetch('/api/recovery/bundle?include_secrets=' + inc, {
        credentials: 'same-origin',
      })
        .then(function (r) {
          return r.json();
        })
        .then(function (data) {
          if (!data || !data.ok || !data.bundle) {
            throw new Error((data && data.error) || 'Failed to build bundle');
          }
          const blob = new Blob([JSON.stringify(data.bundle, null, 2)], {
            type: 'application/json',
          });
          const url = URL.createObjectURL(blob);
          const a = document.createElement('a');
          a.href = url;
          a.download =
            'tachyon-recovery-' +
            new Date().toISOString().slice(0, 19).replace(/[:T]/g, '-') +
            '.json';
          document.body.appendChild(a);
          a.click();
          a.remove();
          URL.revokeObjectURL(url);
          const fileCount = Array.isArray(data.bundle.files)
            ? data.bundle.files.length
            : 0;
          const shaShort = String(data.bundle.manifest_sha256 || '').slice(
            0,
            12,
          );
          setStatus(
            _tr(
              'Пакет сформирован: файлов ' +
                fileCount +
                ', SHA-256 ' +
                shaShort +
                '...',
              'Bundle ready: ' +
                fileCount +
                ' files, SHA-256 ' +
                shaShort +
                '...',
            ),
            false,
          );
        })
        .catch(function (err) {
          setStatus(
            _tr('Ошибка формирования: ', 'Export error: ') +
              (err && err.message ? err.message : String(err)),
            true,
          );
        });
    });

    btnSaveUsb.addEventListener('click', function () {
      const savePath = (usbInput.value || '').trim();
      if (!savePath) {
        setStatus(
          _tr(
            'Укажите путь под /mnt/ или /tmp/ (например /mnt/sda1/tachyon-recovery.json).',
            'Specify a path under /mnt/ or /tmp/ (e.g. /mnt/sda1/tachyon-recovery.json).',
          ),
          true,
        );
        return;
      }
      setStatus(_tr('Сохранение на диск...', 'Saving to disk...'), false);
      fetch('/api/recovery/bundle', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          include_secrets: includeSecretsChecked(),
          save_path: savePath,
        }),
      })
        .then(function (r) {
          return r.json();
        })
        .then(function (data) {
          if (!data || !data.ok) {
            throw new Error((data && data.error) || 'Failed to save bundle');
          }
          const shaShort = String(
            (data.bundle && data.bundle.manifest_sha256) || '',
          ).slice(0, 12);
          setStatus(
            _tr('Сохранено в ', 'Saved to ') +
              (data.saved_path || savePath) +
              ' (SHA-256 ' +
              shaShort +
              '...)',
            false,
          );
        })
        .catch(function (err) {
          setStatus(
            _tr('Ошибка сохранения: ', 'Save error: ') +
              (err && err.message ? err.message : String(err)),
            true,
          );
        });
    });

    btnVerify.addEventListener('click', function () {
      fileInput.value = '';
      fileInput.click();
    });

    fileInput.addEventListener('change', function () {
      const file = fileInput.files && fileInput.files[0];
      if (!file) return;
      file.text().then(function (raw) {
        let parsed;
        try {
          parsed = JSON.parse(raw);
        } catch (e) {
          setStatus(_tr('Некорректный JSON-файл', 'Invalid JSON file'), true);
          return;
        }
        setStatus(
          _tr('Проверка контрольных сумм...', 'Verifying checksums...'),
          false,
        );
        fetch('/api/recovery/verify', {
          method: 'POST',
          credentials: 'same-origin',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(parsed),
        })
          .then(function (r) {
            return r.json();
          })
          .then(function (res) {
            if (res && res.valid) {
              setStatus(
                _tr(
                  'Проверка пройдена: файлов ' +
                    (res.checked_files || 0) +
                    ', манифест SHA-256 корректен.',
                  'Verification passed: ' +
                    (res.checked_files || 0) +
                    ' files verified, manifest SHA-256 valid.',
                ),
                false,
              );
            } else {
              const errs = Array.isArray(res && res.errors)
                ? res.errors.join('; ')
                : 'Verification failed';
              setStatus(
                _tr('Обнаружены ошибки целостности: ', 'Integrity errors: ') +
                  errs,
                true,
              );
            }
          })
          .catch(function (err) {
            setStatus(
              _tr('Ошибка проверки: ', 'Verify error: ') +
                (err && err.message ? err.message : String(err)),
              true,
            );
          });
      });
    });

    wrap.appendChild(secretsLabel);
    wrap.appendChild(
      E(
        'div',
        { style: 'display:flex;flex-wrap:wrap;gap:8px;align-items:center;' },
        [btnDownload, usbInput, btnSaveUsb, btnVerify, fileInput],
      ),
    );
    wrap.appendChild(statusEl);
    return wrap;
  }

  const recoveryBundleOpt = section.taboption(
    'advanced',
    form.DummyValue,
    '_recovery_bundle',
    _tr('Пакет восстановления (Recovery Bundle)', 'Recovery Bundle'),
    _tr(
      'Экспорт полного пакета конфигурации с контрольными суммами SHA-256 (с опциональным исключением секретов), сохранение на USB-носитель и проверка целостности.',
      'Export a complete configuration bundle with SHA-256 checksums (optionally redacting secrets), save to USB storage, and verify bundle integrity.',
    ),
  );
  recoveryBundleOpt.rawhtml = true;
  recoveryBundleOpt.cfgvalue = function () {
    return createRecoveryBundleWidget();
  };
  recoveryBundleOpt.renderWidget = function () {
    return createRecoveryBundleWidget();
  };

  o = section.taboption(
    'advanced',
    form.Value,
    'clash_mode',
    _tr(
      'Режим маршрутизации ядра (clash_mode)',
      'Core Routing Mode (clash_mode)',
    ),
    _tr(
      'Начальный режим Clash API (rule, global, direct или пользовательский слаг). Во время работы переключается мгновенно с главной панели без перезапуска ядра.',
      'Initial Clash API mode (rule, global, direct, or a custom mode slug). Can be switched live from the dashboard without restarting the core.',
    ),
  );
  o.default = 'rule';
  o.placeholder = 'rule';
  o.value('rule', 'rule');
  o.value('global', 'global');
  o.value('direct', 'direct');
  o.rmempty = true;

  o = section.taboption(
    'advanced',
    form.Value,
    'core_overlay_path',
    _tr(
      'Файл-оверлей конфигурации (--overlay)',
      'Config Overlay File (--overlay)',
    ),
    _tr(
      'Необязательный путь к пользовательскому JSON-файлу правок, накладываемому поверх сгенерированной конфигурации ядра при запуске и проверке.',
      'Optional JSON overlay file path merged on top of the auto-generated core configuration during validation and startup.',
    ),
  );
  o.placeholder = '/etc/tachyon/overlay.json';
  o.rmempty = true;

  o = section.taboption(
    'ai',
    form.Flag,
    'enable_watchdog',
    _('Enable Watchdog'),
    _(
      'Enables the background watchdog process to monitor services and auto-recover on failures.',
    ),
  );
  o.default = '1';
  o.rmempty = false;

  o = section.taboption(
    'ai',
    form.ListValue,
    'self_heal_mode',
    _('Self-Healing Mode'),
    _(
      'Controls which recovery actions Watchdog may execute automatically without manual confirmation.',
    ),
  );
  o.depends('enable_watchdog', '1');
  o.value('observe', _('Observe only (no auto-fixes)'));
  o.value('safe_auto', _('Safe auto-repair (recommended)'));
  o.value('full_auto', _('Full auto-repair (including DNS/config fallbacks)'));
  o.default = 'safe_auto';
  o.rmempty = false;

  const hasAiDoctorFeature =
    typeof main === 'undefined' ||
    typeof main.hasEditionFeature !== 'function' ||
    main.hasEditionFeature('ai_doctor', capabilities?.edition);
  const hasSmartDetectFeature =
    typeof main === 'undefined' ||
    typeof main.hasEditionFeature !== 'function' ||
    main.hasEditionFeature('smart_detect', capabilities?.edition);
  const hasMonitoringFullFeature =
    typeof main === 'undefined' ||
    typeof main.hasEditionFeature !== 'function' ||
    main.hasEditionFeature('monitoring_full', capabilities?.edition);

  /* @tachyon-full-only:start */
  if (hasAiDoctorFeature) {
    // AI Agent API Settings
    o = section.taboption(
      'ai',
      form.Value,
      'agent_api_token',
      _('AI Agent REST API Bearer Token'),
      _(
        'Secret token for authorizing WRITE operations (POST/PUT) on /cgi-bin/tachyon-agent/. Leave empty if auth is not required.',
      ),
    );
    o.password = true;
    o.rmempty = true;
    disablePasswordAutofill(o);

    // AI Doctor (ChatGPT / LLM Integration)
    o = section.taboption(
      'ai',
      form.Flag,
      'enable_ai_doctor',
      _('Enable AI Doctor (ChatGPT / LLM Analysis)'),
      _(
        'Allows Tachyon to send diagnostic snapshots to ChatGPT or DeepSeek API for intelligent root-cause analysis and auto-repair recommendations.',
      ),
    );
    o.default = '0';
    o.rmempty = false;

    o = section.taboption(
      'ai',
      form.ListValue,
      'ai_doctor_provider',
      _('AI Provider'),
      _('Select AI LLM provider for diagnostics'),
    );
    o.depends('enable_ai_doctor', '1');
    o.value('openai', 'OpenAI (ChatGPT)');
    o.value('anthropic', 'Anthropic (Claude API)');
    o.value('deepseek', 'DeepSeek API');
    o.value('openrouter', 'OpenRouter (openrouter.ai)');
    o.value('gemini', _('Google Gemini API (gemini-2.5-flash / pro)'));
    o.value('ollama', _('Ollama (Local PC / Server)'));
    o.value('lmstudio', _('LM Studio (Local PC / Server)'));
    o.value('custom', _('Custom OpenAI-Compatible API'));
    o.default = 'openai';

    o = section.taboption(
      'ai',
      form.Value,
      'ai_doctor_model',
      _('AI Model'),
      _(
        'Model name to use. Leave empty to auto-detect or use provider default (gpt-4o-mini / claude-haiku-4-5 / deepseek-chat / gemini-2.5-flash / llama3.2).',
      ),
    );
    o.depends('enable_ai_doctor', '1');
    o.rmempty = true;
    o.placeholder = _('(provider default)');

    o = section.taboption(
      'ai',
      form.ListValue,
      'ai_doctor_lang',
      _('AI Doctor Language'),
      _('Language for AI Doctor diagnosis responses'),
    );
    o.depends('enable_ai_doctor', '1');
    o.value('ru', 'Русский (Russian)');
    o.value('en', 'English');
    o.default = 'ru';

    o = section.taboption(
      'ai',
      form.Value,
      'ai_doctor_timeout',
      _tr('Таймаут запроса AI Doctor (сек)', 'AI Doctor Request Timeout (s)'),
      _tr(
        'Максимальное время ожидания ответа от LLM-провайдера в секундах (от 10 до 300). Полезно увеличить для локальных моделей (Ollama / LM Studio).',
        'Maximum HTTP timeout waiting for the LLM provider response in seconds (10 to 300). Increase for slower local models.',
      ),
    );
    o.depends('enable_ai_doctor', '1');
    o.datatype = 'range(10,300)';
    o.default = '30';
    o.rmempty = true;

    o = section.taboption(
      'ai',
      form.Value,
      'ai_doctor_api_key',
      _('AI API Key'),
      _(
        'API Key for OpenAI (sk-...), Anthropic, DeepSeek, OpenRouter, or Gemini (optional for Ollama / LM Studio)',
      ),
    );
    o.depends('enable_ai_doctor', '1');
    o.password = true;
    o.rmempty = true;
    disablePasswordAutofill(o);

    o = section.taboption(
      'ai',
      form.Value,
      'ai_doctor_custom_url',
      _('Custom API Endpoint URL'),
      _(
        'Custom OpenAI-compatible API endpoint or base URL (e.g. http://192.168.1.100:1234 or http://192.168.1.100:11434/v1/chat/completions). Leave empty to use official provider URL.',
      ),
    );
    o.depends('enable_ai_doctor', '1');
    o.rmempty = true;
    o.placeholder = 'http://192.168.1.100:1234/v1/chat/completions';

    // RAG (Knowledge Base Retrieval)
    o = section.taboption(
      'ai',
      form.Flag,
      'enable_rag',
      _('Enable RAG (Knowledge Base Retrieval)'),
      _(
        'Pre-built index of Tachyon documentation chunks. When enabled, AI Doctor searches relevant docs before generating a diagnosis.',
      ),
    );
    o.default = '0';
    o.rmempty = false;
  }
  /* @tachyon-full-only:end */

  // Watchdog runtime status & controls
  const wdStatusOpt = section.taboption(
    'ai',
    form.DummyValue,
    '_watchdog_status',
    _('Watchdog Status'),
  );
  wdStatusOpt.rawhtml = true;
  wdStatusOpt.cfgvalue = function () {
    return createWatchdogStatusWidget();
  };
  wdStatusOpt.depends('enable_watchdog', '1');

  // ─── AI Watchdog Settings ──────────────────────────────────────────────────

  // Proxy Health Monitor
  o = section.taboption(
    'ai',
    form.Flag,
    'ai_proxy_health_enabled',
    _('Enable Proxy Health Monitor'),
    _(
      'Periodically checks if the proxy is responding. Restarts Tachyon after consecutive failures.',
    ),
  );
  o.default = '1';
  o.rmempty = false;
  o.depends('enable_watchdog', '1');

  o = section.taboption(
    'ai',
    form.Value,
    'ai_proxy_health_interval',
    _('Proxy Health Check Interval (s)'),
    _('How often to check proxy health in seconds (fast tier, default 60).'),
  );
  o.default = '60';
  o.datatype = 'min(15)';
  o.depends('ai_proxy_health_enabled', '1');

  o = section.taboption(
    'ai',
    form.Value,
    'ai_proxy_health_fail_threshold',
    _('Proxy Fail Threshold'),
    _('Number of consecutive failures before restarting (default 3).'),
  );
  o.default = '3';
  o.datatype = 'min(1)';
  o.depends('ai_proxy_health_enabled', '1');

  o = section.taboption(
    'ai',
    form.Value,
    'ai_proxy_health_url',
    _('Proxy Health Check URL'),
    _('URL to test through the proxy (default: Cloudflare 204).'),
  );
  o.default = 'https://cp.cloudflare.com/generate_204';
  o.depends('ai_proxy_health_enabled', '1');

  o = section.taboption(
    'ai',
    form.Flag,
    'emergency_direct_bypass',
    _('Emergency Direct Bypass'),
    _(
      'When every recovery attempt fails, route all traffic directly and resolve DNS via WAN to keep the Internet working. Disable to block instead (kill-switch for all sections). Always off while any section uses Fail-Closed.',
    ),
  );
  o.default = '1';
  o.rmempty = false;
  o.depends('enable_watchdog', '1');
  // Fail-Closed sections veto the bypass at runtime (service/kill_switch.uc)
  // whatever is stored here, so show the effective state instead of a ticked
  // box. The stored value is left alone: it applies again once no section is
  // Fail-Closed.
  showForcedByFailClosed(
    o,
    '0',
    _('Off now: Fail-Closed is set in sections: %s.'),
  );

  // DNS Continuous Check
  o = section.taboption(
    'ai',
    form.Flag,
    'ai_dns_continuous_enabled',
    _('Enable DNS Continuous Check'),
    _(
      'Faster DNS health monitoring than the default cycle. Switches bootstrap DNS on failure.',
    ),
  );
  o.default = '1';
  o.rmempty = false;
  o.depends('enable_watchdog', '1');

  o = section.taboption(
    'ai',
    form.Value,
    'ai_dns_interval',
    _('DNS Check Interval (s)'),
    _('How often to check DNS health in seconds (default 180).'),
  );
  o.default = '180';
  o.datatype = 'min(30)';
  o.depends('ai_dns_continuous_enabled', '1');

  // Reload Dedup
  o = section.taboption(
    'ai',
    form.Flag,
    'ai_reload_dedup_enabled',
    _('Enable Firewall Reload Dedup'),
    _(
      'Prevents multiple reload_firewall calls within 120 seconds to avoid connection drops.',
    ),
  );
  o.default = '1';
  o.rmempty = false;
  o.depends('enable_watchdog', '1');

  // Metrics
  o = section.taboption(
    'ai',
    form.Flag,
    'ai_metrics_enabled',
    _('Enable Health Metrics'),
    _(
      'Records proxy/DNS latency and health status in hourly buckets for analysis.',
    ),
  );
  o.default = '1';
  o.rmempty = false;
  o.depends('enable_watchdog', '1');

  o = section.taboption(
    'ai',
    form.Value,
    'ai_metrics_retention_hours',
    _('Metrics Retention (hours)'),
    _('How many hours of metrics to keep (default 24).'),
  );
  o.default = '24';
  o.datatype = 'min(1)';
  o.depends('ai_metrics_enabled', '1');

  // Smart Cooldowns
  o = section.taboption(
    'ai',
    form.Flag,
    'ai_smart_cooldowns_enabled',
    _('Enable Smart Cooldowns'),
    _(
      'Use 3-tier check intervals: fast (15s), normal (120s), slow (300s) instead of a single interval.',
    ),
  );
  o.default = '1';
  o.rmempty = false;
  o.depends('enable_watchdog', '1');

  // Config Validation
  o = section.taboption(
    'ai',
    form.Flag,
    'ai_config_validation_enabled',
    _('Enable Config Validation'),
    _(
      'Validates Tachyon Core config before restart to prevent boot loops on broken configs.',
    ),
  );
  o.default = '1';
  o.rmempty = false;
  o.depends('enable_watchdog', '1');

  // Graceful Degradation
  o = section.taboption(
    'ai',
    form.Flag,
    'ai_graceful_degradation_enabled',
    _('Enable Graceful Degradation'),
    _(
      'If one health check fails with an error, continue running other checks instead of stopping.',
    ),
  );
  o.default = '1';
  o.rmempty = false;
  o.depends('enable_watchdog', '1');

  /* @tachyon-full-only:start */
  if (hasSmartDetectFeature) {
    // Persistent Smart Detect
    o = section.taboption(
      'ai',
      form.Flag,
      'ai_persistent_smart_detect',
      _('Persistent Smart Detect'),
      _(
        'Store auto-detected domains in /etc instead of /tmp to survive reboots.',
      ),
    );
    o.default = '1';
    o.rmempty = false;
    o.depends('enable_watchdog', '1');
  }
  /* @tachyon-full-only:end */

  // Adaptive Intervals
  o = section.taboption(
    'ai',
    form.Flag,
    'ai_adaptive_intervals_enabled',
    _('Enable Adaptive Intervals'),
    _(
      'Automatically increase check intervals when healthy (to 5 min) and decrease on problems (to 120s).',
    ),
  );
  o.default = '0';
  o.rmempty = false;
  o.depends('enable_watchdog', '1');

  /* @tachyon-full-only:start */
  if (hasMonitoringFullFeature) {
    // Causal Service Health FSM Mode (Monitoring Full only)
    o = section.taboption(
      'ai',
      form.ListValue,
      'service_health_mode',
      _('Service Health Mode'),
      _(
        'Tracks causal section and root-cause telemetry (WAN vs DNS vs firewall vs node leaf) without interfering with manual pins or Kill Switch. Assist mode additionally clears stalled flows when a healthy backup exists.',
      ),
    );
    o.value('off', _('Off (Default)'));
    o.value('diagnostic', _('Diagnostic (Observe Only)'));
    o.value('assist', _('Assist (Bounded Safe Recovery)'));
    o.default = 'off';
    o.rmempty = false;
    o.depends('enable_watchdog', '1');

    // Bounded Adaptive Probe Scheduler (Monitoring Full only)
    o = section.taboption(
      'ai',
      form.Flag,
      'adaptive_probes_enabled',
      _('Adaptive Probe Scheduling'),
      _(
        'Reduces idle diagnostic polling with backoff (WAN/DNS up to 60s, diagnostic up to 300s) while snapping to 15s on faults and preserving 5s Native Priority failover intact.',
      ),
    );
    o.default = '0';
    o.rmempty = false;
    o.depends('enable_watchdog', '1');
  }
  /* @tachyon-full-only:end */

  // Anomaly Detection
  o = section.taboption(
    'ai',
    form.Flag,
    'ai_anomaly_detection_enabled',
    _('Enable Anomaly Detection'),
    _(
      'Monitors Tachyon Core reconnect frequency. Alerts if too many reconnects per hour.',
    ),
  );
  o.default = '0';
  o.rmempty = false;
  o.depends('enable_watchdog', '1');

  o = section.taboption(
    'ai',
    form.Value,
    'ai_anomaly_reconnect_threshold',
    _('Reconnect Threshold'),
    _('Max reconnects per hour before alert (default 5).'),
  );
  o.default = '5';
  o.datatype = 'min(1)';
  o.depends('ai_anomaly_detection_enabled', '1');

  // ─── End AI Watchdog Settings ──────────────────────────────────────────────

  /* @tachyon-full-only:start */
  if (hasSmartDetectFeature) {
    // Smart Detect
    o = section.taboption(
      'services',
      form.Flag,
      'smart_detect',
      _('Enable Smart Detect'),
      _(
        'Auto-detects domains unreachable directly and adds them to the selected target proxy section below (or the first working section from the test list). Block, Bypass, Direct, DNS, and Core Desync sections are never used.',
      ),
    );
    o.default = '0';
    o.rmempty = false;

    // Default is the upstream 1.4.4 detector; Plus is explicitly opt-in.
    const smartDetectDescriptions = {
      default: _(
        'Default: uses Tachyon Core anomaly counters (2+ failures) and failed /tachyon/flight records, then verifies direct vs proxy reachability via HTTPS HEAD batch probes with a short recheck. Root-domain expansion via Public Suffix List is controlled by the option below.',
      ),
      plus: _(
        'Plus: lowers the anomaly threshold to 1 failure and additionally inspects repeated short completed direct TProxy/eBPF/TUN sessions in /tachyon/flight (up to 256 recent records) for HTTPS HEAD batch probing with a short recheck. Root-domain expansion via Public Suffix List is controlled by the option below.',
      ),
    };
    o = section.taboption(
      'services',
      form.ListValue,
      'smart_detect_mode',
      _('Smart Detect mode'),
      smartDetectDescriptions.default,
    );
    o.value('default', _('Default (upstream)'));
    o.value('plus', _('Plus'));
    o.default = 'default';
    o.rmempty = false;
    o.depends('smart_detect', '1');
    o.cfgvalue = function (section_id) {
      return uci.get(UCI_PACKAGE, section_id, 'smart_detect_mode') === 'plus'
        ? 'plus'
        : 'default';
    };
    const smartDetectRenderWidget = o.renderWidget;
    o.renderWidget = function (section_id, option_index, cfgvalue) {
      this.description =
        smartDetectDescriptions[cfgvalue === 'plus' ? 'plus' : 'default'];
      return smartDetectRenderWidget.call(
        this,
        section_id,
        option_index,
        cfgvalue,
      );
    };
    o.onchange = function (_ev, section_id, value) {
      this.description =
        smartDetectDescriptions[value === 'plus' ? 'plus' : 'default'];
      const field = this.map.findElement('data-field', this.cbid(section_id));
      const description =
        field && field.querySelector('.cbi-value-description');
      if (description) description.textContent = this.description;
    };

    // Smart Detect target section (explicit single destination or Auto priority list)
    const sdTargetOpt = section.taboption(
      'services',
      form.ListValue,
      'smart_detect_section',
      _('Target section for detected domains'),
      _(
        'Choose a specific proxy section where all detected domains will be added, or leave Auto to test the checked sections below top-to-bottom. Block, Bypass, Direct, DNS, and Core Desync sections are excluded.',
      ),
    );
    sdTargetOpt.value('', _('Auto (first working from test list below)'));
    getEligibleSmartDetectSections().forEach(function (sec) {
      const secName = sec['.name'];
      const secLabel =
        sec.label && sec.label !== secName
          ? `${sec.label} (${secName})`
          : secName;
      sdTargetOpt.value(secName, secLabel);
    });
    sdTargetOpt.default = '';
    sdTargetOpt.rmempty = true;
    sdTargetOpt.depends('smart_detect', '1');

    // Smart Detect sections (domain test order)
    const sdSectionsOpt = section.taboption(
      'services',
      form.Value,
      '_smart_detect_sections',
      _('Domain test sections'),
      _(
        'Select and order proxy sections tested top-to-bottom when Target section is set to Auto. Non-tunnel sections (Block, Bypass, Direct, DNS, Core Desync) are excluded automatically.',
      ),
    );
    sdSectionsOpt.rawhtml = true;
    sdSectionsOpt.depends({ smart_detect: '1', smart_detect_section: '' });
    sdSectionsOpt.renderWidget = function (section_id, option_index, cfgvalue) {
      return createSmartDetectSectionsWidget(section_id);
    };
    sdSectionsOpt.formvalue = function (section_id) {
      const el = document.getElementById(
        'smart-detect-sections-widget-' + section_id,
      );
      return el ? el.value : [];
    };
    sdSectionsOpt.write = function (section_id, formvalue) {
      if (Array.isArray(formvalue) && formvalue.length > 0) {
        uci.set(UCI_PACKAGE, section_id, 'smart_detect_sections', formvalue);
      } else {
        uci.unset(UCI_PACKAGE, section_id, 'smart_detect_sections');
      }
    };
    sdSectionsOpt.remove = function (section_id) {
      uci.unset(UCI_PACKAGE, section_id, 'smart_detect_sections');
    };

    const sdExpandOpt = section.taboption(
      'services',
      form.Flag,
      'smart_detect_expand_to_root',
      _('Expand detected subdomains to root domain'),
      _(
        'When enabled, detecting a blocked subdomain (e.g. sub.example.com) adds the entire base domain (example.com), unless this would include an excluded subdomain. When disabled, only the specific subdomain is routed through the proxy.',
      ),
    );
    sdExpandOpt.default = '1';
    sdExpandOpt.rmempty = false;
    sdExpandOpt.depends('smart_detect', '1');

    const sdExcludeOpt = section.taboption(
      'services',
      form.DynamicList,
      'smart_detect_exclude',
      _('Excluded domains from Smart Detect'),
      _(
        'Domains and subdomains that should never be automatically proxied by Smart Detect (e.g. yandex.net, mail.ru, vk.com).',
      ),
    );
    sdExcludeOpt.placeholder = 'example.com';
    sdExcludeOpt.depends('smart_detect', '1');

    const sdExcludeListsOpt = section.taboption(
      'services',
      form.DynamicList,
      'smart_detect_exclude_lists',
      _('Preset exclusions for Smart Detect'),
      _tr(
        'Выбранные пресеты исключают свои домены и поддомены из автоматического добавления Smart Detect. Для исключения российских сайтов из автодетекта выбирайте списки Direct-маршрутизации для РФ — «Белый список РФ (Direct)» (ru_whitelist) и «Только из РФ (Direct)» (ru_only_inside), чтобы они не попадали в прокси-маршрут при временных сбоях. Список «Россия (внутри)» (russia_inside) содержит ресурсы с ограничениями доступа и не предназначен для исключения российских сайтов. Ручные правила и ранее добавленные домены сохраняются.',
        'Selected presets exclude their domains and subdomains from automatic Smart Detect additions. To exclude Russian websites from auto-detection, choose Russian Direct-routing lists — "RU Whitelist (Direct)" (ru_whitelist) and "Only from RU (Direct)" (ru_only_inside) — so they are not routed through a proxy during temporary outages. The "Russia (inside)" (russia_inside) list contains resources with access restrictions and is not intended for excluding Russian websites. Manual routing rules and previously added domains are kept.',
      ),
    );
    sdExcludeListsOpt.placeholder = _('Service list');
    sdExcludeListsOpt.depends('smart_detect', '1');
    const sdIpOnlyPresets = new Set([
      'cloudflare',
      'cloudfront',
      'aws',
      'gcp',
      'akamai',
      'hetzner',
      'ovh',
      'digitalocean',
    ]);
    const sdPresetChoices = Object.entries(main.DOMAIN_LIST_OPTIONS).filter(
      ([name]) => !sdIpOnlyPresets.has(name),
    );
    const sdRecommendedLabel = _tr('Рекомендуется', 'Recommended');
    const sdRecommendedPresets = new Set(['ru_whitelist', 'ru_only_inside']);
    sdPresetChoices.forEach(([name, label]) => {
      const displayLabel = sdRecommendedPresets.has(name)
        ? `${label} (${sdRecommendedLabel})`
        : label;
      sdExcludeListsOpt.value(name, displayLabel);
    });
    sdExcludeListsOpt.validate = function (_section_id, value) {
      const names = Array.isArray(value) ? value : value ? [value] : [];
      return names.every((name) =>
        sdPresetChoices.some(([key]) => key === name),
      )
        ? true
        : _('Select a predefined domain list');
    };
    if (
      typeof main !== 'undefined' &&
      main &&
      typeof main.attachSearchableMultiSelectToOption === 'function'
    ) {
      main.attachSearchableMultiSelectToOption(sdExcludeListsOpt);
    }

    function createSmartDetectDomainsWidget() {
      const autoCollapseThreshold =
        typeof main.SMART_DETECT_AUTO_COLLAPSE_THRESHOLD === 'number'
          ? main.SMART_DETECT_AUTO_COLLAPSE_THRESHOLD
          : 12;
      const renderLimit =
        typeof main.SMART_DETECT_RENDER_LIMIT === 'number'
          ? main.SMART_DETECT_RENDER_LIMIT
          : 200;

      const allSections = uci.sections(UCI_PACKAGE, 'section') || [];
      const entries = main.collectSmartDetectDomains(allSections);

      if (entries.length === 0) {
        return E(
          'em',
          {
            style: 'color:var(--text-color-medium,#888);font-size:0.9rem;',
          },
          _('No domains detected yet'),
        );
      }

      const sectionSummaries = main.summarizeSmartDetectSections(entries);
      let activeSection = '__all__';
      let searchQuery = '';
      let expanded = entries.length <= autoCollapseThreshold;
      let showAll = false;

      const root = E('div', {
        id: 'tachyon-smart-detect-domains-widget',
        style:
          'border:1px solid var(--border-color-medium,rgba(148,163,184,0.22));border-radius:10px;background:var(--background-color-low,rgba(255,255,255,0.02));overflow:hidden;',
      });

      const header = E('div', {
        style:
          'display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:6px;padding:8px 10px;',
      });
      const filterBar = E('div', {
        style: 'display:flex;align-items:center;flex-wrap:wrap;gap:5px;',
      });
      const actionsBar = E('div', {
        style: 'display:flex;align-items:center;gap:6px;margin-left:auto;',
      });

      const body = E('div', {
        style:
          'border-top:1px solid var(--border-color-medium,rgba(148,163,184,0.16));padding:8px 10px 10px;',
      });

      const searchRow = E('div', {
        style:
          'display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:8px;margin-bottom:8px;',
      });
      const searchInput = E('input', {
        type: 'search',
        class: 'cbi-input-text',
        placeholder: _('Search domains…'),
        style:
          'flex:1;min-width:180px;max-width:340px;height:30px;padding:4px 8px;font-size:12px;',
      });
      const countMeta = E('span', {
        style:
          'font-size:12px;color:var(--text-color-medium,#888);white-space:nowrap;',
      });

      const chipsContainer = E('div', {
        style:
          'display:flex;flex-wrap:wrap;gap:6px;max-height:260px;overflow-y:auto;padding:2px 0;align-content:flex-start;',
      });

      const copyBtn = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button',
          style: 'font-size:12px;padding:3px 9px;min-height:26px;',
        },
        _('Copy'),
      );
      const toggleBtn = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button',
          style: 'font-size:12px;padding:3px 9px;min-height:26px;',
        },
        expanded ? _('Hide') : _('Show'),
      );

      let copyResetTimer = null;

      function getFiltered() {
        return main.filterSmartDetectDomains(entries, {
          section: activeSection,
          query: searchQuery,
        });
      }

      function renderHeaderFilters() {
        filterBar.innerHTML = '';

        const makeFilterBtn = function (sectionKey, labelText) {
          const isActive = activeSection === sectionKey;
          const btn = E(
            'button',
            {
              type: 'button',
              class: isActive
                ? 'btn cbi-button cbi-button-action'
                : 'btn cbi-button',
              style:
                'font-size:12px;padding:3px 9px;min-height:26px;line-height:1.25;',
            },
            labelText,
          );
          btn.addEventListener('click', function () {
            if (sectionKey === '__all__') {
              activeSection = '__all__';
            } else if (activeSection === sectionKey) {
              activeSection = '__all__';
            } else {
              activeSection = sectionKey;
              expanded = true;
            }
            showAll = false;
            renderState();
          });
          return btn;
        };

        filterBar.appendChild(
          makeFilterBtn('__all__', `${_('All')} (${entries.length})`),
        );
        sectionSummaries.forEach(function (summary) {
          filterBar.appendChild(
            makeFilterBtn(
              summary.section,
              `${summary.label} (${summary.count})`,
            ),
          );
        });
      }

      function renderChips() {
        const filtered = getFiltered();
        const showSectionBadge =
          activeSection === '__all__' && sectionSummaries.length > 1;
        const limit = showAll ? filtered.length : renderLimit;
        const visible = filtered.slice(0, limit);

        if (filtered.length !== entries.length || searchQuery.trim()) {
          countMeta.textContent = `${filtered.length} / ${entries.length}`;
          countMeta.style.display = '';
        } else {
          countMeta.textContent = '';
          countMeta.style.display = 'none';
        }

        chipsContainer.innerHTML = '';
        if (filtered.length === 0) {
          chipsContainer.appendChild(
            E(
              'em',
              {
                style:
                  'color:var(--text-color-medium,#888);font-size:12px;padding:4px 0;',
              },
              _('No matching domains'),
            ),
          );
          return;
        }

        const frag = document.createDocumentFragment();
        visible.forEach(function (item) {
          const chipChildren = [
            E(
              'code',
              {
                style:
                  'font-size:12px;word-break:break-all;background:none;padding:0;border:0;',
              },
              item.domain,
            ),
          ];
          if (showSectionBadge) {
            chipChildren.push(
              E(
                'span',
                {
                  style:
                    'font-size:10px;opacity:0.75;padding:1px 5px;border-radius:4px;background:rgba(148,163,184,0.16);white-space:nowrap;',
                },
                item.sectionLabel,
              ),
            );
          }
          frag.appendChild(
            E(
              'span',
              {
                style:
                  'display:inline-flex;align-items:center;gap:6px;padding:3px 8px;border-radius:6px;font-size:12px;border:1px solid var(--border-color-medium,rgba(148,163,184,0.2));background:var(--background-color-high,rgba(148,163,184,0.08));max-width:100%;',
              },
              chipChildren,
            ),
          );
        });

        if (filtered.length > visible.length) {
          const remaining = filtered.length - visible.length;
          const showAllBtn = E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button',
              style: 'font-size:12px;padding:3px 9px;min-height:26px;',
            },
            `${_('Show all')} (+${remaining})`,
          );
          showAllBtn.addEventListener('click', function () {
            showAll = true;
            renderChips();
          });
          frag.appendChild(showAllBtn);
        }

        chipsContainer.appendChild(frag);
      }

      function renderState() {
        renderHeaderFilters();
        toggleBtn.textContent = expanded ? _('Hide') : _('Show');
        body.style.display = expanded ? '' : 'none';
        searchRow.style.display = entries.length > 6 ? 'flex' : 'none';
        if (expanded) {
          renderChips();
        }
      }

      searchInput.addEventListener('input', function () {
        searchQuery = searchInput.value || '';
        showAll = false;
        renderChips();
      });

      toggleBtn.addEventListener('click', function () {
        expanded = !expanded;
        renderState();
      });

      copyBtn.addEventListener('click', function () {
        const filtered = getFiltered();
        const text = filtered.map((item) => item.domain).join('\n');
        const markCopied = function () {
          copyBtn.textContent = _('Copied');
          if (copyResetTimer) clearTimeout(copyResetTimer);
          copyResetTimer = setTimeout(function () {
            copyBtn.textContent = _('Copy');
          }, 1500);
        };
        const copyFallback = function () {
          const ta = document.createElement('textarea');
          ta.value = text;
          ta.style.position = 'fixed';
          ta.style.opacity = '0';
          document.body.appendChild(ta);
          ta.select();
          try {
            document.execCommand('copy');
          } catch {
            // ignore clipboard fallback failure
          }
          document.body.removeChild(ta);
          markCopied();
        };
        if (
          navigator.clipboard &&
          typeof navigator.clipboard.writeText === 'function'
        ) {
          navigator.clipboard
            .writeText(text)
            .then(markCopied)
            .catch(copyFallback);
          return;
        }
        copyFallback();
      });

      actionsBar.appendChild(copyBtn);
      actionsBar.appendChild(toggleBtn);
      header.appendChild(filterBar);
      header.appendChild(actionsBar);
      searchRow.appendChild(searchInput);
      searchRow.appendChild(countMeta);
      body.appendChild(searchRow);
      body.appendChild(chipsContainer);
      root.appendChild(header);
      root.appendChild(body);

      renderState();
      return root;
    }

    const sdDomainsOpt = section.taboption(
      'services',
      form.DummyValue,
      '_smart_detect_domains',
      _('Auto-detected domains'),
      _(
        'List of domains automatically detected and the section they were added to. To edit or remove them, open the routing rules of the respective section.',
      ),
    );
    sdDomainsOpt.depends('smart_detect', '1');
    sdDomainsOpt.rawhtml = true;
    sdDomainsOpt.renderWidget = function () {
      return createSmartDetectDomainsWidget();
    };
    sdDomainsOpt.write = function () {};
    sdDomainsOpt.remove = function () {};
  }
  /* @tachyon-full-only:end */

  preserveHiddenTabOptions(section);
}

/* @tachyon-full-only:start */
function createTelegramStatusWidget() {
  const wrapper = E('div', {
    id: 'tachyon-telegram-status-widget',
    style:
      'display:flex;align-items:center;gap:12px;padding:10px 0;flex-wrap:wrap;',
  });

  const indicator = E('span', {
    id: 'tachyon-telegram-status-indicator',
    style:
      'display:inline-flex;align-items:center;gap:6px;font-weight: 600;font-size:14px;',
  });

  const dot = E('span', {
    id: 'tachyon-telegram-status-dot',
    style:
      'display:inline-block;width:10px;height:10px;border-radius:50%;background:#aaa;',
  });

  const statusText = E('span', {
    id: 'tachyon-telegram-status-text',
  });
  statusText.textContent = _('Checking…');

  indicator.appendChild(dot);
  indicator.appendChild(statusText);

  const btnStart = E('button', {
    id: 'tachyon-telegram-btn-start',
    class: 'btn cbi-button cbi-button-action',
    style: 'display:none;',
  });
  btnStart.textContent = _('Start bot');

  const btnStop = E('button', {
    id: 'tachyon-telegram-btn-stop',
    class: 'btn cbi-button cbi-button-negative',
    style: 'display:none;',
  });
  btnStop.textContent = _('Stop bot');

  const statusMsg = E('span', {
    id: 'tachyon-telegram-status-msg',
    style: 'font-size:12px;color:var(--text-color-medium,#888);',
  });

  let lastKnownBotUsername = '';

  function parseTelegramStatusPayload(raw) {
    const out = (raw || '').trim();
    if (!out) {
      return {
        hasStatus: false,
        running: false,
        pid: null,
        botUsername: '',
        configured: null,
        error: '',
      };
    }
    if (out.startsWith('{')) {
      try {
        const parsed = JSON.parse(out);
        const hasStatusField =
          typeof parsed.running === 'boolean' ||
          typeof parsed.status === 'string';
        const running =
          typeof parsed.running === 'boolean'
            ? parsed.running
            : String(parsed.status || '').toLowerCase() === 'running';
        const pid =
          parsed.pid !== undefined &&
          parsed.pid !== null &&
          String(parsed.pid).trim() !== ''
            ? String(parsed.pid).trim()
            : null;
        const botUsername =
          typeof parsed.bot_username === 'string'
            ? parsed.bot_username.replace(/^@+/, '').trim()
            : '';
        const configured =
          typeof parsed.configured === 'boolean' ? parsed.configured : null;
        const error =
          typeof parsed.error === 'string' ? parsed.error.trim() : '';
        return {
          hasStatus: hasStatusField,
          running,
          pid,
          botUsername,
          configured,
          error,
        };
      } catch (_e) {
        // Fall through to plain-text parsing
      }
    }
    const pidMatch = out.match(/\(pid\s+(\d+)\)/i);
    const pid = pidMatch ? pidMatch[1] : null;
    const lower = out.toLowerCase();
    const isRunning = /^running\b/.test(lower);
    const isStopped = /^stopped\b/.test(lower);
    return {
      hasStatus: isRunning || isStopped,
      running: isRunning,
      pid,
      botUsername: '',
      configured: null,
      error: '',
    };
  }

  function applyStatus(running, pid, botUsername) {
    if (running) {
      const cleanUser =
        typeof botUsername === 'string'
          ? botUsername.replace(/^@+/, '').trim()
          : '';
      if (cleanUser) {
        lastKnownBotUsername = cleanUser;
      }
      const displayUser = cleanUser || lastKnownBotUsername;
      dot.style.background = 'var(--success, #4caf50)';
      let label = _('Running');
      if (displayUser) {
        label += ' @' + displayUser;
      }
      if (pid) {
        label += ' (PID ' + pid + ')';
      }
      statusText.textContent = label;
      btnStart.style.display = 'none';
      btnStart.disabled = false;
      btnStop.style.display = '';
      btnStop.disabled = false;
    } else {
      lastKnownBotUsername = '';
      dot.style.background = 'var(--danger, #f44336)';
      statusText.textContent = _('Stopped');
      btnStart.style.display = '';
      btnStart.disabled = false;
      btnStop.style.display = 'none';
      btnStop.disabled = false;
    }
  }

  let tgInFlight = false;
  let tgHasMounted = false;
  let tgLoadedOnce = false;
  let tgVisible = typeof IntersectionObserver === 'undefined';

  function refreshStatus(force) {
    if (tgInFlight) return Promise.resolve();
    if (!force && (!wrapper.isConnected || !tgVisible || document.hidden)) {
      return Promise.resolve();
    }
    tgInFlight = true;
    tgLoadedOnce = true;
    return fs
      .exec('/usr/bin/tachyon', ['telegram_status'])
      .then(function (res) {
        const parsed = parseTelegramStatusPayload(res && res.stdout);
        if (!parsed.hasStatus && res && res.code !== 0) {
          dot.style.background = 'var(--text3, #aaa)';
          statusText.textContent = _('Unknown');
          return;
        }
        applyStatus(parsed.running, parsed.pid, parsed.botUsername);
      })
      .catch(function () {
        dot.style.background = 'var(--text3, #aaa)';
        statusText.textContent = _('Unknown');
      })
      .finally(function () {
        tgInFlight = false;
      });
  }

  btnStart.addEventListener('click', function () {
    btnStart.disabled = true;
    statusMsg.textContent = _('Starting…');
    fs.exec('/usr/bin/tachyon', ['telegram_start'])
      .then(function (res) {
        const parsed = parseTelegramStatusPayload(res && res.stdout);
        if (parsed.hasStatus) {
          applyStatus(parsed.running, parsed.pid, parsed.botUsername);
          if (!parsed.running && parsed.configured === false) {
            statusMsg.textContent = _(
              'Configure Bot Token and Admin Chat IDs first',
            );
          } else if (parsed.error) {
            statusMsg.textContent = parsed.error;
          } else {
            statusMsg.textContent = '';
          }
          if (parsed.running && !parsed.pid) {
            return refreshStatus(true);
          }
          return Promise.resolve();
        }
        if (res && res.code !== 0) {
          statusMsg.textContent = _('Failed to start bot');
          btnStart.disabled = false;
          return Promise.resolve();
        }
        statusMsg.textContent = '';
        return refreshStatus(true);
      })
      .catch(function () {
        statusMsg.textContent = _('Failed to start bot');
        btnStart.disabled = false;
      });
  });

  btnStop.addEventListener('click', function () {
    btnStop.disabled = true;
    statusMsg.textContent = _('Stopping…');
    fs.exec('/usr/bin/tachyon', ['telegram_stop'])
      .then(function (res) {
        const parsed = parseTelegramStatusPayload(res && res.stdout);
        if (parsed.hasStatus) {
          applyStatus(parsed.running, parsed.pid, parsed.botUsername);
          statusMsg.textContent = parsed.error || '';
          return Promise.resolve();
        }
        if (res && res.code !== 0) {
          statusMsg.textContent = _('Failed to stop bot');
          btnStop.disabled = false;
          return Promise.resolve();
        }
        statusMsg.textContent = '';
        return refreshStatus(true);
      })
      .catch(function () {
        statusMsg.textContent = _('Failed to stop bot');
        btnStop.disabled = false;
      });
  });

  wrapper.appendChild(indicator);
  wrapper.appendChild(btnStart);
  wrapper.appendChild(btnStop);
  wrapper.appendChild(statusMsg);

  let tgVisibilityObserver = null;
  if (typeof IntersectionObserver !== 'undefined') {
    tgVisibilityObserver = new IntersectionObserver(function (entries) {
      tgVisible = entries.some((e) => e.isIntersecting);
      if (tgVisible && !tgLoadedOnce) {
        refreshStatus(true);
      }
    });
    tgVisibilityObserver.observe(wrapper);
  } else {
    refreshStatus(true);
  }

  // Refresh every 10s while visible
  const timer = setInterval(function () {
    if (wrapper.isConnected) {
      tgHasMounted = true;
    } else if (tgHasMounted) {
      clearInterval(timer);
      if (tgVisibilityObserver) tgVisibilityObserver.disconnect();
      return;
    }
    if (typeof document !== 'undefined' && document.hidden) return;
    refreshStatus(false);
  }, 10000);

  return wrapper;
}

function createTelegramContent(section) {
  // Виджет статуса бота: показывает состояние и кнопки управления
  const statusOpt = section.option(
    form.DummyValue,
    '_telegram_status',
    _('Bot Status'),
  );
  statusOpt.rawhtml = true;
  statusOpt.cfgvalue = function () {
    return createTelegramStatusWidget();
  };

  let o = section.option(
    form.Flag,
    'enabled',
    _('Enable Telegram Bot'),
    _(
      'Enables the background daemon that polls Telegram for commands and sends notifications.',
    ),
  );
  o.default = '0';
  o.rmempty = false;

  o = section.option(
    form.Value,
    'bot_token',
    _('Telegram Bot Token'),
    _('Enter the API token obtained from @BotFather.'),
  );
  o.password = true;
  o.rmempty = true;
  o.validate = function (section_id, value) {
    if (this.section.formvalue(section_id, 'enabled') === '1' && !value) {
      return _('Token is required when the bot is enabled');
    }
    return true;
  };
  disablePasswordAutofill(o);
  o.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (val) {
      uci.set(UCI_PACKAGE, section_id, 'bot_token', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'bot_token');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'bot_token');
  };

  o = section.option(
    form.Value,
    'admin_ids',
    _('Administrator Chat IDs'),
    _(
      'Comma-separated list of Telegram user IDs authorized to control the bot.',
    ),
  );
  o.rmempty = true;
  o.cfgvalue = function (section_id) {
    const raw = uci.get(UCI_PACKAGE, section_id, 'admin_ids');
    if (Array.isArray(raw)) {
      return raw.join(', ');
    }
    if (typeof raw === 'string') {
      return raw
        .split(/[\s,]+/)
        .filter(Boolean)
        .join(', ');
    }
    return raw;
  };
  o.validate = function (section_id, value) {
    if (this.section.formvalue(section_id, 'enabled') === '1') {
      const trimmed = value ? `${value}`.trim() : '';
      if (!trimmed) {
        return _('At least one Admin Chat ID is required');
      }
      const parts = trimmed.split(/[\s,]+/).filter(Boolean);
      if (parts.length === 0 || parts.some((p) => !/^-?[0-9]+$/.test(p))) {
        return _('Must be a comma-separated list of numeric IDs');
      }
    }
    return true;
  };
  o.write = function (section_id, value) {
    const trimmed = value ? `${value}`.trim() : '';
    if (trimmed) {
      const parts = trimmed.split(/[\s,]+/).filter(Boolean);
      uci.set(UCI_PACKAGE, section_id, 'admin_ids', parts.join(','));
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'admin_ids');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'admin_ids');
  };

  o = section.option(
    form.Value,
    'router_name',
    _('Router Name'),
    _(
      'Optional name displayed at the top of all Telegram bot messages to identify this router when multiple routers share the same bot token.',
    ),
  );
  o.placeholder = _('Home Router / Office / Dacha');
  o.rmempty = true;
  o.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (val) {
      uci.set(UCI_PACKAGE, section_id, 'router_name', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'router_name');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'router_name');
  };

  o = section.option(
    form.Value,
    'poll_interval',
    _('Polling Interval (seconds)'),
    _('How often to check Telegram for new messages (default: 5).'),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '5';
  o.rmempty = true;
  o.validate = function (section_id, value) {
    if (this.section.formvalue(section_id, 'enabled') !== '1' || !value) {
      return true;
    }
    const val = parseInt(value);
    if (isNaN(val) || val < 1) {
      return _('Polling interval must be at least 1 second');
    }
    return true;
  };
  o.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (val && val !== '5') {
      uci.set(UCI_PACKAGE, section_id, 'poll_interval', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'poll_interval');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'poll_interval');
  };

  o = section.option(
    form.Flag,
    'notify_crash',
    _('Notify on Core Crashes'),
    _(
      'Send a Telegram notification if Tachyon Core or nftables rules crash and get auto-restored.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_restart',
    _('Notify on Service Restarts'),
    _(
      'Send a Telegram notification if the Tachyon service is restarted by the watchdog.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_server_switch',
    _('Notify on Server Switches'),
    _(
      'Send a Telegram notification when a URLTest group switches to a new server.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_subscription',
    _('Notify on Subscription Updates'),
    _(
      'Send a Telegram notification when proxy subscriptions are successfully updated.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_cert',
    _('Notify on Certificate Warnings'),
    _(
      'Send a Telegram notification if SSL/TLS certificates are close to expiration.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_dns_leak',
    _('Notify on DNS Leaks'),
    _('Send a Telegram notification if a potential DNS leak is detected.'),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_auto_update',
    _('Notify on Automatic Updates'),
    _(
      'Send a Telegram notification when components are automatically updated.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_smart_detect',
    _tr('Уведомления Smart Detect', 'Notify on Smart Detect'),
    _tr(
      'Отправлять сообщение в Telegram при автоматическом добавлении домена через Smart Detect.',
      'Send a Telegram notification when Smart Detect automatically adds a domain.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_failover',
    _tr(
      'Уведомления Failover и Fail Policy',
      'Notify on Failover & Fail Policy',
    ),
    _tr(
      'Отправлять сообщение при переключении активной секции или срабатывании политики отказа.',
      'Send a Telegram notification on section failover switches or fail policy transitions.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_wan',
    _tr('Уведомления WAN и интерфейсов', 'Notify on WAN & Interfaces'),
    _tr(
      'Отправлять сообщение при изменении состояния интерфейсов WAN, WAN Failover и попытках восстановления шлюза.',
      'Send a Telegram notification on WAN interface up/down events, WAN Failover, and gateway recovery.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_update_available',
    _tr('Уведомления о доступных обновлениях', 'Notify on Available Updates'),
    _tr(
      'Отправлять сообщение в Telegram при обнаружении новых версий компонентов.',
      'Send a Telegram notification when component updates become available.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_parental',
    _tr('Уведомления квот и расписаний', 'Notify on Quotas & Schedules'),
    _tr(
      'Отправлять сообщения при превышении квот устройств, гостевого режима и срабатывании расписаний.',
      'Send Telegram notifications for device/guest quota events and schedule activity.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_route_alert',
    _tr(
      'Уведомления о сбоях связи с API бота',
      'Notify on Bot API Route Alerts',
    ),
    _tr(
      'Отправлять предупреждение при повторяющихся ошибках соединения с Telegram Bot API.',
      'Send a warning when Telegram Bot API polling fails repeatedly.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Flag,
    'notify_fleet',
    _tr('Уведомления о роутерах (Fleet)', 'Notify on Fleet Router Alerts'),
    _tr(
      'Отправлять алерты о доступности и состоянии удалённых роутеров.',
      'Send Telegram notifications when managed fleet routers go offline or recover.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.Value,
    'alert_cooldown_secs',
    _tr('Кулдаун уведомлений (сек)', 'Alert Cooldown (seconds)'),
    _tr(
      'Минимальный интервал между повторяющимися уведомлениями одного типа (30..86400 сек, по умолчанию 300).',
      'Minimum interval between repeated alerts of the same kind (30..86400s, default 300).',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '300';
  o.placeholder = '300';
  o.datatype = 'range(30,86400)';
  o.rmempty = true;

  o = section.option(
    form.ListValue,
    'bot_proxy_section',
    _('Proxy Section for Bot'),
    _(
      'Route bot API requests through a selected section (e.g. Main), Direct WAN without proxy, or leave Default (auto) to use the internal mixed proxy.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '';
  o.rmempty = true;
  o.value('', _('Default (auto — service mixed proxy)'));
  o.value('direct', _('Direct WAN (no proxy)'));
  o.value(
    'fallback_socks',
    _tr('Резервный SOCKS5 прокси', 'Fallback SOCKS5 Proxy'),
  );
  o.cfgvalue = function () {
    return uci.get(UCI_PACKAGE, 'telegram', 'bot_proxy_section') || '';
  };
  o.load = function () {
    this.keylist = [];
    this.vallist = [];
    this.value('', _('Default (auto — service mixed proxy)'));
    this.value('direct', _('Direct WAN (no proxy)'));
    this.value(
      'fallback_socks',
      _tr('Резервный SOCKS5 прокси', 'Fallback SOCKS5 Proxy'),
    );

    const sections = this.map?.data?.state?.values?.[UCI_PACKAGE] ?? {};
    const curVal = (
      uci.get(UCI_PACKAGE, 'telegram', 'bot_proxy_section') || ''
    ).trim();
    let matchedKey = '';

    for (const secName in sections) {
      const sec = sections[secName];
      if (!sec || sec['.type'] !== 'section' || sec.enabled === '0') {
        continue;
      }
      const act = String(sec.action || sec.connection_type || '').toLowerCase();
      if (
        act === 'block' ||
        act === 'direct' ||
        act === 'hosts' ||
        act === 'dns'
      ) {
        continue;
      }
      const secLabel = sec.label || sec.name || secName;
      this.value(secName, secLabel);
      if (
        curVal &&
        !matchedKey &&
        (secName === curVal || secLabel.toLowerCase() === curVal.toLowerCase())
      ) {
        matchedKey = secName;
      }
    }

    if (curVal.toLowerCase() === 'direct') {
      return 'direct';
    }
    if (curVal.toLowerCase() === 'fallback_socks') {
      return 'fallback_socks';
    }
    if (curVal) {
      if (matchedKey) {
        return matchedKey;
      }
      if (this.keylist.indexOf(curVal) === -1) {
        this.value(curVal, curVal);
      }
      return curVal;
    }
    return '';
  };
  o.write = function (_section_id, value) {
    const normalized = value ? `${value}`.trim() : '';
    if (normalized) {
      uci.set(UCI_PACKAGE, 'telegram', 'bot_proxy_section', normalized);
    } else {
      uci.unset(UCI_PACKAGE, 'telegram', 'bot_proxy_section');
    }
  };
  o.remove = function () {
    uci.unset(UCI_PACKAGE, 'telegram', 'bot_proxy_section');
  };

  o = section.option(
    form.ListValue,
    'language',
    _('Bot Language'),
    _('Language for Telegram bot replies and notifications.'),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '';
  o.rmempty = true;
  o.value('', _('Auto (follow LuCI)'));
  o.value('en', 'English');
  o.value('ru', 'Русский');
  o.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (val) {
      uci.set(UCI_PACKAGE, section_id, 'language', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'language');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'language');
  };

  o = section.option(
    form.ListValue,
    'marker_style',
    _('Status Markers'),
    _(
      'How status markers look in bot messages: plain text ([OK], [!], [ON]) or emoji (✅, ⚠️, 🟢).',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '';
  o.rmempty = true;
  o.value('', _('Text: [OK] [!] [ON]'));
  o.value('emoji', _('Emoji: ✅ ⚠️ 🟢'));
  o.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (val) {
      uci.set(UCI_PACKAGE, section_id, 'marker_style', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'marker_style');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'marker_style');
  };

  o = section.option(
    form.Value,
    'fallback_socks',
    _('Fallback SOCKS5 Proxy'),
    _(
      'Optional SOCKS5 proxy address (host:port, for example 127.0.0.1:1080) used when connecting to Telegram API.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.placeholder = '127.0.0.1:1080';
  o.rmempty = true;
  o.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (val) {
      uci.set(UCI_PACKAGE, section_id, 'fallback_socks', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'fallback_socks');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'fallback_socks');
  };

  const validateHourOption = (value: string) => {
    const raw = value ? `${value}`.trim() : '';
    if (!raw) return true;
    if (!/^[0-9]+$/.test(raw)) return _('Enter an hour from 0 to 23');
    const num = parseInt(raw, 10);
    if (isNaN(num) || num < 0 || num > 23) {
      return _('Enter an hour from 0 to 23');
    }
    return true;
  };

  const validateHourOrTimeOption = (value: string) => {
    const raw = value ? `${value}`.trim() : '';
    if (!raw) return true;
    if (/^[0-9]{1,2}$/.test(raw)) {
      const hour = parseInt(raw, 10);
      if (hour >= 0 && hour <= 23) return true;
    } else {
      const match = /^([0-9]{1,2}):([0-9]{2})$/.exec(raw);
      if (match) {
        const hour = parseInt(match[1], 10);
        const minute = parseInt(match[2], 10);
        if (hour >= 0 && hour <= 23 && minute >= 0 && minute <= 59) {
          return true;
        }
      }
    }
    return _('Enter time as H or HH:MM (e.g. 23 or 23:00)');
  };

  o = section.option(
    form.Flag,
    'daily_report_enabled',
    _('Daily Status Report'),
    _('Send a daily summary of system health and proxy status to Telegram.'),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '0';
  o.rmempty = false;

  o = section.option(
    form.Value,
    'daily_report_hour',
    _('Daily Report Hour (0-23)'),
    _('Hour of the day to send the daily report (default: 8).'),
  );
  o.depends({ enabled: '1', daily_report_enabled: '1' });
  o.retain = true;
  o.default = '8';
  o.placeholder = '8';
  o.rmempty = true;
  o.validate = function (_section_id, value) {
    return validateHourOption(value);
  };
  o.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (val && val !== '8') {
      uci.set(UCI_PACKAGE, section_id, 'daily_report_hour', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'daily_report_hour');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'daily_report_hour');
  };

  o = section.option(
    form.Flag,
    'quiet_hours_enabled',
    _('Quiet Hours'),
    _(
      'Suppress non-critical Telegram notifications during the configured night window.',
    ),
  );
  o.depends('enabled', '1');
  o.retain = true;
  o.default = '0';
  o.rmempty = false;

  o = section.option(
    form.Value,
    'quiet_hours_start',
    _('Quiet Hours Start'),
    _('Start time in H or HH:MM format, e.g. 23 or 23:00 (default: 23:00).'),
  );
  o.depends({ enabled: '1', quiet_hours_enabled: '1' });
  o.retain = true;
  o.default = '23:00';
  o.placeholder = '23:00';
  o.rmempty = true;
  o.validate = function (_section_id, value) {
    return validateHourOrTimeOption(value);
  };
  o.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (val && val !== '23:00' && val !== '23') {
      uci.set(UCI_PACKAGE, section_id, 'quiet_hours_start', val);
    } else if (val === '23') {
      uci.set(UCI_PACKAGE, section_id, 'quiet_hours_start', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'quiet_hours_start');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'quiet_hours_start');
  };

  o = section.option(
    form.Value,
    'quiet_hours_end',
    _('Quiet Hours End'),
    _('End time in H or HH:MM format, e.g. 7 or 07:00 (default: 07:00).'),
  );
  o.depends({ enabled: '1', quiet_hours_enabled: '1' });
  o.retain = true;
  o.default = '07:00';
  o.placeholder = '07:00';
  o.rmempty = true;
  o.validate = function (_section_id, value) {
    return validateHourOrTimeOption(value);
  };
  o.write = function (section_id, value) {
    const val = value ? `${value}`.trim() : '';
    if (
      val &&
      val !== '07:00' &&
      val !== '7:00' &&
      val !== '7' &&
      val !== '07'
    ) {
      uci.set(UCI_PACKAGE, section_id, 'quiet_hours_end', val);
    } else if (val === '7' || val === '07' || val === '7:00') {
      uci.set(UCI_PACKAGE, section_id, 'quiet_hours_end', val);
    } else {
      uci.unset(UCI_PACKAGE, section_id, 'quiet_hours_end');
    }
  };
  o.remove = function (section_id) {
    uci.unset(UCI_PACKAGE, section_id, 'quiet_hours_end');
  };

  o = section.option(
    form.Flag,
    'quiet_hours_critical_bypass',
    _tr(
      'Пропускать критические алерты в тихие часы',
      'Allow Critical Alerts During Quiet Hours',
    ),
    _tr(
      'Отправлять сообщения о сбоях ядра, утечках DNS и потере WAN даже в тихие часы.',
      'Deliver critical core crash, DNS leak, and WAN outage alerts during quiet hours.',
    ),
  );
  o.depends({ enabled: '1', quiet_hours_enabled: '1' });
  o.retain = true;
  o.default = '1';
  o.rmempty = false;

  // ── Telegram API Connection Test ──────────────────────────────────────────

  function translateTelegramDiagMessage(rawText) {
    const text = String(rawText || '').trim();
    if (!text) return _('OK');
    const direct = _(text);
    if (direct !== text) return direct;

    const adminMatch = text.match(/^Admin Chat IDs configured\s*\((.+)\)$/);
    if (adminMatch) {
      return `${_('Admin Chat IDs configured')} (${adminMatch[1]})`;
    }
    const portMatch = text.match(/^Proxy port (\d+) is listening$/);
    if (portMatch) {
      return `${_('Proxy port')} ${portMatch[1]} ${_('is listening')}`;
    }
    const proxyWorkMatch = text.match(
      /^Proxy route to Telegram API works\s*\((.+)\)$/,
    );
    if (proxyWorkMatch) {
      return `${_('Proxy route to Telegram API works')} (${proxyWorkMatch[1]})`;
    }
    const directWorkMatch = text.match(
      /^Direct (?:IPv4 )?route to Telegram API works\s*\((.+)\)$/,
    );
    if (directWorkMatch) {
      return `${_('Direct IPv4 to Telegram API works')} (${directWorkMatch[1]})`;
    }
    return text;
  }

  const testOpt = section.option(
    form.DummyValue,
    '_test_telegram_connection',
    _('Test Telegram Connection'),
  );
  testOpt.rawhtml = true;
  testOpt.cfgvalue = function () {
    const wrapper = E('div', { style: 'margin-top: 8px;' });
    const createBtnContent = (isTesting) => {
      const icon = isTesting
        ? typeof main !== 'undefined' && main.renderHourglassIcon
          ? main.renderHourglassIcon(14)
          : renderFallbackHourglassSvg(14)
        : typeof main !== 'undefined' && main.renderPlugIcon
          ? main.renderPlugIcon(14)
          : null;
      const label = isTesting ? _('Testing…') : _('Test Connection');
      return [icon, E('span', { style: 'margin-left: 6px;' }, label)].filter(
        Boolean,
      );
    };

    const btn = E(
      'button',
      {
        class: 'btn cbi-button cbi-button-action',
        type: 'button',
        id: 'tachyon-telegram-test-btn',
        style: 'display: inline-flex; align-items: center;',
      },
      createBtnContent(false),
    );
    const result = E('div', {
      id: 'tachyon-telegram-test-result',
      style:
        'margin-top: 8px; font-family: var(--mono); font-size: 12px; display: none;',
    });
    wrapper.appendChild(btn);
    wrapper.appendChild(result);

    const resetBtn = () => {
      btn.disabled = false;
      while (btn.firstChild) btn.removeChild(btn.firstChild);
      createBtnContent(false).forEach((el) => btn.appendChild(el));
    };

    btn.addEventListener('click', function () {
      btn.disabled = true;
      while (btn.firstChild) btn.removeChild(btn.firstChild);
      createBtnContent(true).forEach((el) => btn.appendChild(el));

      result.style.display = 'block';
      while (result.firstChild) result.removeChild(result.firstChild);
      result.appendChild(E('div', {}, _('Running diagnostics…')));

      fs.exec('/usr/bin/tachyon', ['telegram_diagnose'])
        .then(function (res) {
          var data;
          try {
            data = JSON.parse(res.stdout || '{}');
          } catch (e) {
            data = null;
          }

          while (result.firstChild) result.removeChild(result.firstChild);

          if (!data || !Array.isArray(data.checks)) {
            const failIcon =
              typeof main !== 'undefined' && main.renderXIcon
                ? main.renderXIcon(14)
                : renderFallbackXSvg(14);
            result.appendChild(
              E(
                'div',
                {
                  style:
                    'display: flex; align-items: center; gap: 6px; color: var(--error-color, #e53935);',
                },
                [
                  failIcon,
                  E(
                    'span',
                    {},
                    _(
                      'Failed to run diagnostics — is the tachyon binary installed?',
                    ),
                  ),
                ],
              ),
            );
            resetBtn();
            return;
          }

          data.checks.forEach(function (c) {
            const icon = c.ok
              ? typeof main !== 'undefined' && main.renderCheckIcon
                ? main.renderCheckIcon(14)
                : renderFallbackCheckSvg(14)
              : typeof main !== 'undefined' && main.renderXIcon
                ? main.renderXIcon(14)
                : renderFallbackXSvg(14);
            const rawMsg =
              c && (c.message || c.name) ? c.message || c.name : 'OK';
            const translatedDirect = _(rawMsg);
            const checkLabel =
              translatedDirect !== rawMsg
                ? translatedDirect
                : translateTelegramDiagMessage(rawMsg);
            result.appendChild(
              E(
                'div',
                {
                  style: `display: flex; align-items: center; gap: 6px; margin-bottom: 4px; color: ${
                    c.ok
                      ? 'var(--success-color, #28a745)'
                      : 'var(--error-color, #e53935)'
                  };`,
                },
                [icon, E('span', {}, checkLabel)],
              ),
            );
          });

          const cleanBotUser =
            typeof data.bot_username === 'string'
              ? data.bot_username.replace(/^@+/, '').trim()
              : '';
          const botSuffix = cleanBotUser ? ` (@${cleanBotUser})` : '';

          if (data.ok) {
            const passIcon =
              typeof main !== 'undefined' && main.renderCheckIcon
                ? main.renderCheckIcon(14)
                : renderFallbackCheckSvg(14);
            result.appendChild(
              E(
                'div',
                {
                  style:
                    'display: flex; align-items: center; gap: 6px; margin-top: 6px; font-weight: 600; color: var(--success-color, #28a745);',
                },
                [
                  passIcon,
                  E(
                    'span',
                    {},
                    _(
                      'All checks passed — Telegram bot should work correctly',
                    ) + botSuffix,
                  ),
                ],
              ),
            );
          } else {
            const warnIcon =
              typeof main !== 'undefined' && main.renderXIcon
                ? main.renderXIcon(14)
                : renderFallbackXSvg(14);
            result.appendChild(
              E(
                'div',
                {
                  style:
                    'display: flex; align-items: center; gap: 6px; margin-top: 6px; font-weight: 600; color: var(--error-color, #e53935);',
                },
                [
                  warnIcon,
                  E(
                    'span',
                    {},
                    _('Some checks failed — review the items above') +
                      botSuffix,
                  ),
                ],
              ),
            );
          }
          resetBtn();
        })
        .catch(function () {
          while (result.firstChild) result.removeChild(result.firstChild);
          const failIcon =
            typeof main !== 'undefined' && main.renderXIcon
              ? main.renderXIcon(14)
              : renderFallbackXSvg(14);
          result.appendChild(
            E(
              'div',
              {
                style:
                  'display: flex; align-items: center; gap: 6px; color: var(--error-color, #e53935);',
              },
              [
                failIcon,
                E(
                  'span',
                  {},
                  _(
                    'Failed to run diagnostics — is the tachyon binary installed?',
                  ),
                ),
              ],
            ),
          );
          resetBtn();
        });
    });

    return wrapper;
  };

  preserveHiddenTabOptions(section);
}
/* @tachyon-full-only:end */

const EntryPoint = {
  createSettingsContent,
  createTelegramContent:
    typeof createTelegramContent === 'function'
      ? createTelegramContent
      : () => {},
  preserveHiddenTabOptions,
};

export default baseclass.extend(EntryPoint);
