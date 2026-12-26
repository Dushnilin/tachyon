// @ts-nocheck
/* eslint-disable */
import { baseclass, form, fs, uci } from '../../runtime';
import * as main from '../main';
/* eslint-disable */
// @ts-nocheck

const UCI_PACKAGE = main.TACHYON_UCI_PACKAGE || 'tachyon';
const SECTION_CACHE_DIR = '/var/run/tachyon/section-cache';
const SUB_CACHE_DIR = '/etc/tachyon/subscription-cache';
const TMP_SUB_CACHE_DIR = '/tmp/tachyon-core/subscriptions';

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

const COMMON_COUNTRIES = [
  ['NL', '🇳🇱 Netherlands (NL)'],
  ['DE', '🇩🇪 Germany (DE)'],
  ['FI', '🇫🇮 Finland (FI)'],
  ['FR', '🇫🇷 France (FR)'],
  ['GB', '🇬🇧 United Kingdom (GB)'],
  ['US', '🇺🇸 United States (US)'],
  ['SE', '🇸🇪 Sweden (SE)'],
  ['PL', '🇵🇱 Poland (PL)'],
  ['EE', '🇪🇪 Estonia (EE)'],
  ['LV', '🇱🇻 Latvia (LV)'],
  ['LT', '🇱🇹 Lithuania (LT)'],
  ['CH', '🇨🇭 Switzerland (CH)'],
  ['AT', '🇦🇹 Austria (AT)'],
  ['CZ', '🇨🇿 Czechia (CZ)'],
  ['TR', '🇹🇷 Turkey (TR)'],
  ['KZ', '🇰🇿 Kazakhstan (KZ)'],
  ['SG', '🇸🇬 Singapore (SG)'],
  ['JP', '🇯🇵 Japan (JP)'],
  ['HK', '🇭🇰 Hong Kong (HK)'],
  ['RU', '🇷🇺 Russia (RU)'],
  ['UA', '🇺🇦 Ukraine (UA)'],
  ['BY', '🇧🇾 Belarus (BY)'],
];

const PROTOCOL_CHOICES = [
  ['vless', 'VLESS'],
  ['hysteria2', 'Hysteria2'],
  ['tuic', 'TUIC'],
  ['trojan', 'Trojan'],
  ['vmess', 'VMess'],
  ['shadowsocks', 'Shadowsocks'],
  ['anytls', 'AnyTLS'],
  ['naive', 'NaiveProxy'],
  ['amneziawg', 'AmneziaWG / WireGuard'],
  ['wireguard', 'WireGuard'],
  ['openvpn', 'OpenVPN'],
  ['fptn', 'FPTN'],
  ['mieru', 'Mieru'],
  ['trusttunnel', 'TrustTunnel'],
  ['masque', 'MASQUE'],
  ['openconnect', 'OpenConnect'],
  ['shadowtls', 'ShadowTLS'],
  ['snell', 'Snell'],
  ['warp', 'WARP'],
  ['tewfai', 'TewFai'],
  ['csqtt', 'CSQTT'],
  ['tailscale', 'Tailscale'],
  ['tor', 'Tor'],
  ['desync', 'Native Desync'],
  ['socks', 'SOCKS5 / Tor'],
  ['http', 'HTTP'],
  ['direct', 'Direct'],
];

const TRANSPORT_CHOICES = [
  ['tcp', 'TCP'],
  ['ws', 'WebSocket'],
  ['grpc', 'gRPC'],
  ['http', 'HTTP'],
  ['httpupgrade', 'HTTPUpgrade'],
  ['quic', 'QUIC'],
  ['kcp', 'KCP (mKCP)'],
  ['xhttp', 'XHTTP'],
];

const SECURITY_CHOICES = [
  ['none', _('None')],
  ['tls', 'TLS'],
  ['reality', 'Reality'],
];

const PORT_CHOICES = [
  ['443', '443 (HTTPS)'],
  ['80', '80 (HTTP)'],
  ['8443', '8443'],
  ['2053', '2053 (Cloudflare)'],
  ['2083', '2083 (Cloudflare)'],
  ['2087', '2087 (Cloudflare)'],
  ['2096', '2096 (Cloudflare)'],
  ['8080', '8080'],
];

const URLTEST_URL_CHOICES = [
  'https://www.gstatic.com/generate_204',
  'https://cp.cloudflare.com/generate_204',
  'http://www.msftconnecttest.com/connecttest.txt',
  'https://captive.apple.com/hotspot-detect.html',
];

let cachedPoolChoices = null;
let cachedPoolFetchedAt = 0;

function isoToFlagEmoji(iso) {
  const code = String(iso || '')
    .trim()
    .toUpperCase();
  if (!/^[A-Z]{2}$/.test(code)) return '';
  return String.fromCodePoint(
    0x1f1e6 + (code.charCodeAt(0) - 65),
    0x1f1e6 + (code.charCodeAt(1) - 65),
  );
}

function loadGlobalPoolChoices() {
  if (cachedPoolChoices && Date.now() - cachedPoolFetchedAt < 10000) {
    return Promise.resolve(cachedPoolChoices);
  }
  const secNames = (uci.sections(UCI_PACKAGE, 'section') || [])
    .map((s) => s['.name'])
    .filter((n) => n && /^[A-Za-z0-9_-]+$/.test(n));
  if (!secNames.includes('Main')) secNames.unshift('Main');
  if (!secNames.includes('_sources')) secNames.unshift('_sources');

  const isNotFoundErr = (err) => {
    const msg = `${String((err && err.name) || '')} ${String((err && err.message) || err || '')}`;
    return /NotFoundError|ENOENT|No such file or directory|Object not found|-32000/i.test(
      msg,
    );
  };

  const readJsonFile = (path, allowDirect = true) =>
    fs
      .read(path)
      .catch((err) =>
        allowDirect &&
        !isNotFoundErr(err) &&
        typeof fs.read_direct === 'function'
          ? fs.read_direct(path, 'text')
          : Promise.resolve('{}'),
      )
      .then((raw) => JSON.parse(raw || '{}'))
      .catch(() => ({}));

  const readSectionCaches = () =>
    (typeof fs.list === 'function'
      ? fs
          .list(SECTION_CACHE_DIR)
          .then((entries) =>
            Array.isArray(entries)
              ? new Set(
                  entries
                    .map((e) => String((e && e.name) || ''))
                    .filter(Boolean),
                )
              : null,
          )
          .catch(() => null)
      : Promise.resolve(null)
    ).then((existingFiles) => {
      const candidates =
        existingFiles !== null
          ? secNames.filter((secName) => existingFiles.has(`${secName}.json`))
          : secNames;
      const allowDirect = existingFiles !== null;
      return Promise.all(
        candidates.map((secName) =>
          readJsonFile(`${SECTION_CACHE_DIR}/${secName}.json`, allowDirect),
        ),
      );
    });

  const readSubCaches = () =>
    Promise.all([
      fs.list(SUB_CACHE_DIR).catch(() => []),
      fs.list(TMP_SUB_CACHE_DIR).catch(() => []),
    ])
      .then(([etcEntries, tmpEntries]) => {
        const merged = [
          ...(Array.isArray(etcEntries)
            ? etcEntries.map((e) => ({ dir: SUB_CACHE_DIR, ent: e }))
            : []),
          ...(Array.isArray(tmpEntries)
            ? tmpEntries.map((e) => ({ dir: TMP_SUB_CACHE_DIR, ent: e }))
            : []),
        ];
        const byName = new Map();
        merged.forEach(({ dir, ent }) => {
          const n = String((ent && ent.name) || '');
          if (
            n.endsWith('.json') &&
            !n.endsWith('.metadata.json') &&
            n.includes('-subscription-')
          ) {
            byName.set(n, `${dir}/${n}`);
          }
        });
        return Promise.all(
          Array.from(byName.values()).map((fpath) => readJsonFile(fpath)),
        );
      })
      .catch(() => []);

  return Promise.all([readSectionCaches(), readSubCaches()]).then(
    ([caches, subCaches]) => {
      const serverMap = new Map();
      const countrySet = new Set();
      const prefixSet = new Set();

      (uci.sections(UCI_PACKAGE, 'outbound_source') || []).forEach((src) => {
        if (src.node_prefix) prefixSet.add(String(src.node_prefix).trim());
        const stype = String(src.source_type || 'subscription').toLowerCase();
        const sname = String(src.name || src['.name'] || '').trim();
        const rawLinks = [
          ...asArray(src.proxy_links),
          ...asArray(src.selector_proxy_links),
          ...String(src.proxy_links_text || '')
            .split(/\r?\n/)
            .map((l) => l.trim())
            .filter(Boolean),
          ...String(src.selector_proxy_links_text || '')
            .split(/\r?\n/)
            .map((l) => l.trim())
            .filter(Boolean),
        ];
        Array.from(new Set(rawLinks)).forEach((link) => {
          const lname =
            (typeof main.getProxyUrlName === 'function' &&
              main.getProxyUrlName(link)) ||
            link;
          if (lname && !serverMap.has(lname)) {
            serverMap.set(lname, lname);
          }
        });
        if (stype === 'amnezia_config' || stype === 'awg') {
          const awgList = asArray(
            src.amnezia_configs || src.selector_amnezia_configs,
          );
          if (awgList.length > 0) {
            awgList.forEach((entry) => {
              let cname = sname;
              try {
                const parsed = JSON.parse(entry);
                if (
                  parsed &&
                  typeof parsed.name === 'string' &&
                  parsed.name.trim()
                ) {
                  cname = parsed.name.trim();
                }
              } catch (_e) {}
              if (cname && !serverMap.has(cname)) {
                serverMap.set(cname, `${cname} [AMNEZIAWG]`);
              }
            });
          } else if (sname && !serverMap.has(sname)) {
            serverMap.set(sname, `${sname} [AMNEZIAWG]`);
          }
        } else if (stype === 'masque') {
          const pfx =
            src.prefix_nodes === '0'
              ? ''
              : String(src.node_prefix || '').trim();
          const mqNames = main.extractMasqueNodeNames(src.masque_configs, {
            prefix: pfx,
            fallbackId: src['.name'],
          });
          if (mqNames.length > 0) {
            mqNames.forEach((cname) => {
              if (cname && !serverMap.has(cname)) {
                serverMap.set(cname, `${cname} [MASQUE]`);
              }
            });
          } else if (sname && !serverMap.has(sname)) {
            serverMap.set(sname, `${sname} [MASQUE]`);
          }
        } else if (
          stype !== 'subscription' &&
          stype !== 'proxy_links' &&
          sname
        ) {
          const badge = stype.toUpperCase();
          if (!serverMap.has(sname)) {
            serverMap.set(sname, `${sname} [${badge}]`);
          }
        }
      });

      (subCaches || []).forEach((sc) => {
        const outbounds = Array.isArray(sc && sc.outbounds) ? sc.outbounds : [];
        outbounds.forEach((ob) => {
          if (!ob || typeof ob !== 'object') return;
          const name = String(ob.tag || ob.name || '').trim();
          if (!name) return;
          const proto = String(ob.type || '').toUpperCase();
          if (proto === 'URLTEST' || proto === 'SELECTOR' || proto === 'DIRECT')
            return;
          const trans = String(
            (ob.transport && ob.transport.type) || '',
          ).toUpperCase();
          const badge =
            proto && trans && proto !== trans
              ? `${proto}+${trans}`
              : proto || trans;
          const label = badge ? `${name} [${badge}]` : name;
          if (!serverMap.has(name)) {
            serverMap.set(name, label);
          }
        });
      });

      caches.forEach((c) => {
        const meta = (c && c.outboundMetadata) || {};
        const groups = (c && c.urltestGroups) || {};
        const pgroups = (c && c.priorityGroups) || {};
        const rawHidden = (c && c.hiddenOutboundTags) || {};
        const hiddenSet = new Set(
          Array.isArray(rawHidden) ? rawHidden : Object.keys(rawHidden),
        );
        const names = meta.names || {};
        const countries = meta.countries || {};
        const protocols = meta.protocols || {};
        const transports = meta.transports || {};
        const prefixes = meta.prefixes || {};

        Object.entries(names).forEach(([tag, rawName]) => {
          if (groups[tag] || pgroups[tag] || hiddenSet.has(tag)) return;
          const name = String(rawName || '').trim();
          if (!name) return;
          const proto = String(protocols[tag] || '').toUpperCase();
          if (proto === 'URLTEST' || proto === 'SELECTOR') return;
          const trans = String(transports[tag] || '').toUpperCase();
          const pfx = String(prefixes[tag] || '').trim();
          const val =
            pfx && !name.startsWith(`${pfx}: `) && !name.startsWith(`[${pfx}]`)
              ? `[${pfx}] ${name}`
              : name;
          const badge =
            proto && trans && proto !== trans
              ? `${proto}+${trans}`
              : proto || trans;
          const label = badge ? `${val} [${badge}]` : val;
          if (!serverMap.has(val)) {
            serverMap.set(val, label);
          }
        });

        Object.values(countries).forEach((cc) => {
          const code = String(cc || '')
            .trim()
            .toUpperCase();
          if (code.length === 2) countrySet.add(code);
        });

        Object.values(prefixes).forEach((p) => {
          const pfx = String(p || '').trim();
          if (pfx) prefixSet.add(pfx);
        });
      });

      const servers = Array.from(serverMap.entries())
        .map(([value, label]) => ({ value, label }))
        .sort((a, b) => a.label.localeCompare(b.label));

      const countryMap = new Map(COMMON_COUNTRIES);
      countrySet.forEach((cc) => {
        if (!countryMap.has(cc)) {
          countryMap.set(cc, `${isoToFlagEmoji(cc)} ${cc}`);
        }
      });
      const countries = Array.from(countryMap.entries()).map(
        ([value, label]) => ({ value, label }),
      );

      const prefixes = Array.from(prefixSet)
        .filter(Boolean)
        .map((p) => ({ value: p, label: p }));

      cachedPoolChoices = { servers, countries, prefixes };
      cachedPoolFetchedAt = Date.now();
      return cachedPoolChoices;
    },
  );
}

function asArray(val) {
  if (!val) return [];
  if (Array.isArray(val))
    return val.map((v) => String(v).trim()).filter(Boolean);
  return String(val)
    .split(/[\s,]+/)
    .map((v) => v.trim())
    .filter(Boolean);
}

function parsePriorityLevelsList(raw) {
  if (!raw) return [];
  if (Array.isArray(raw))
    return raw.map((v) => String(v || '').trim()).filter(Boolean);
  const str = String(raw || '').trim();
  if (!str) return [];
  if (str.startsWith('srv:')) return [str];
  return asArray(str);
}

function asServerList(raw) {
  if (!raw) return [];
  if (Array.isArray(raw))
    return raw.map((v) => String(v || '').trim()).filter(Boolean);
  const str = String(raw || '').trim();
  return str ? [str] : [];
}

function sectionsUsingRef(refKey, targetId) {
  const result = [];
  (uci.sections(UCI_PACKAGE, 'section') || []).forEach((s) => {
    const sid = s['.name'];
    if (!sid) return;
    if (asArray(s[refKey]).includes(targetId)) {
      result.push(sid);
    }
  });
  return result;
}

function updateSectionsRef(refKey, targetId, selectedSectionIds) {
  const want = new Set(asArray(selectedSectionIds));
  (uci.sections(UCI_PACKAGE, 'section') || []).forEach((s) => {
    const sid = s['.name'];
    if (!sid) return;
    const current = asArray(s[refKey]);
    const has = current.includes(targetId);
    if (want.has(sid) && !has) {
      uci.set(UCI_PACKAGE, sid, refKey, [...current, targetId]);
      if (refKey === 'balancer_refs') {
        const curSelected = String(
          uci.get(UCI_PACKAGE, sid, 'active_selected_tag') || '',
        ).trim();
        if (!curSelected.startsWith(`bal-${sid}-`)) {
          uci.set(
            UCI_PACKAGE,
            sid,
            'active_selected_tag',
            `bal-${sid}-${targetId}`,
          );
        }
      }
    } else if (!want.has(sid) && has) {
      const next = current.filter((id) => id !== targetId);
      if (next.length) uci.set(UCI_PACKAGE, sid, refKey, next);
      else uci.unset(UCI_PACKAGE, sid, refKey);

      if (refKey === 'balancer_refs') {
        const curSelected = String(
          uci.get(UCI_PACKAGE, sid, 'active_selected_tag') || '',
        ).trim();
        if (curSelected === `bal-${sid}-${targetId}`) {
          if (next.length) {
            uci.set(
              UCI_PACKAGE,
              sid,
              'active_selected_tag',
              `bal-${sid}-${next[0]}`,
            );
          } else {
            uci.unset(UCI_PACKAGE, sid, 'active_selected_tag');
          }
        }
        const rawSettings = uci.get(UCI_PACKAGE, sid, 'balancer_settings');
        if (
          typeof rawSettings === 'string' &&
          rawSettings.trim().startsWith('{')
        ) {
          try {
            const parsed = JSON.parse(rawSettings);
            if (
              parsed &&
              typeof parsed === 'object' &&
              !Array.isArray(parsed) &&
              targetId in parsed
            ) {
              delete parsed[targetId];
              if (Object.keys(parsed).length) {
                uci.set(
                  UCI_PACKAGE,
                  sid,
                  'balancer_settings',
                  JSON.stringify(parsed),
                );
              } else {
                uci.unset(UCI_PACKAGE, sid, 'balancer_settings');
              }
            }
          } catch (_e) {}
        }
      }
    }
  });
}

function summarizeBalancer(sectionId) {
  const btype = (
    uci.get(UCI_PACKAGE, sectionId, 'balancer_type') || 'urltest'
  ).toLowerCase();
  const resolveEntityName = (id) => {
    if (id === 'direct') return _('Direct Connection (Fallback)');
    if (String(id).startsWith('srv:')) return String(id).slice(4);
    return (
      uci.get(UCI_PACKAGE, id, 'name') ||
      uci.get(UCI_PACKAGE, id, 'label') ||
      id
    );
  };
  if (btype === 'priority') {
    const balLevels = parsePriorityLevelsList(
      uci.get(UCI_PACKAGE, sectionId, 'outbound_group_levels'),
    );
    let fallbackSectionLevels = [];
    let overrideCount = 0;
    for (const sid of sectionsUsingRef('balancer_refs', sectionId)) {
      const rawSettings = uci.get(UCI_PACKAGE, sid, 'balancer_settings');
      let secConfigured = [];
      if (typeof rawSettings === 'string' && rawSettings.trim()) {
        try {
          const parsed = JSON.parse(rawSettings);
          const perBal =
            parsed && typeof parsed === 'object' ? parsed[sectionId] : null;
          secConfigured = parsePriorityLevelsList(
            perBal && perBal.outbound_group_levels,
          );
        } catch (_e) {}
      }
      if (!secConfigured.length) {
        secConfigured = parsePriorityLevelsList(
          uci.get(UCI_PACKAGE, sid, 'outbound_group_levels'),
        );
      }
      if (secConfigured.length) {
        overrideCount += 1;
        if (!fallbackSectionLevels.length) {
          fallbackSectionLevels = secConfigured;
        }
      }
    }
    const levelList = balLevels.length ? balLevels : fallbackSectionLevels;
    const levels = levelList.map(resolveEntityName);
    const interval =
      uci.get(UCI_PACKAGE, sectionId, 'active_check_interval') || '15s';
    const extraUrls = asArray(uci.get(UCI_PACKAGE, sectionId, 'health_urls'));
    const multiPart = extraUrls.length
      ? `, +${extraUrls.length} URL (${uci.get(UCI_PACKAGE, sectionId, 'multi_url_strategy') || 'worst_case'})`
      : '';
    const overrideSuffix =
      balLevels.length > 0 && overrideCount > 0
        ? `, +${overrideCount} ${_('section overrides')}`
        : balLevels.length === 0 && fallbackSectionLevels.length > 0
          ? ` (${_('section override')})`
          : '';
    return `${_('Priority Failover')} (${_('Tiers')}: ${levels.length ? levels.join(' → ') : _('Section Pool')}${overrideSuffix}, ${_('Check')}: ${interval}${multiPart})`;
  }
  const url =
    uci.get(UCI_PACKAGE, sectionId, 'testing_url') ||
    'https://www.gstatic.com/generate_204';
  const interval = uci.get(UCI_PACKAGE, sectionId, 'check_interval') || '3m';
  const tol = uci.get(UCI_PACKAGE, sectionId, 'tolerance') || '50';
  const activeCheck =
    uci.get(UCI_PACKAGE, sectionId, 'urltest_active_check_interval') || '';
  const extraUrls = asArray(uci.get(UCI_PACKAGE, sectionId, 'testing_urls'));
  const activePart = activeCheck
    ? `, ${_('Active Check')}: ${activeCheck}`
    : '';
  const multiPart = extraUrls.length
    ? `, +${extraUrls.length} URL (${uci.get(UCI_PACKAGE, sectionId, 'multi_url_strategy') || 'worst_case'})`
    : '';
  const parts = [
    `URLTest (${_('Interval')}: ${interval}, ${_('Tolerance')}: ${tol} ms${activePart}${multiPart})`,
  ];
  const fmode = uci.get(UCI_PACKAGE, sectionId, 'filter_mode') || 'disabled';
  if (fmode !== 'disabled') {
    const incC = asArray(uci.get(UCI_PACKAGE, sectionId, 'include_countries'));
    const excC = asArray(uci.get(UCI_PACKAGE, sectionId, 'exclude_countries'));
    const incO = asServerList(
      uci.get(UCI_PACKAGE, sectionId, 'include_outbounds'),
    );
    const excO = asServerList(
      uci.get(UCI_PACKAGE, sectionId, 'exclude_outbounds'),
    );
    const incR = asArray(uci.get(UCI_PACKAGE, sectionId, 'include_regex'));
    const excR = asArray(uci.get(UCI_PACKAGE, sectionId, 'exclude_regex'));
    if (incC.length) parts.push(`+${incC.join(',')}`);
    if (excC.length) parts.push(`-${excC.join(',')}`);
    if (incO.length) parts.push(`+${incO.length} ${_('srv')}`);
    if (excO.length) parts.push(`-${excO.length} ${_('srv')}`);
    if (incR.length) parts.push(`~/${incR.join('|')}/`);
    if (excR.length) parts.push(`!/${excR.join('|')}/`);
  }
  parts.push(url);
  return parts.join(' • ');
}

function configureBalancersSection(sectionRef) {
  const origAdd = sectionRef.handleAdd;
  sectionRef.handleAdd = function (ev, name) {
    const res = origAdd.apply(this, arguments);
    const sections = uci.sections(UCI_PACKAGE, 'balancer') || [];
    const last = sections[sections.length - 1];
    if (last && last['.name']) {
      const bid = last['.name'];
      if (!last.name) {
        uci.set(UCI_PACKAGE, bid, 'name', bid);
      }
    }
    return res;
  };

  const origRemove = sectionRef.remove;
  sectionRef.remove = function (section_id) {
    const bname = uci.get(UCI_PACKAGE, section_id, 'name') || section_id;
    updateSectionsRef('balancer_refs', section_id, []);
    for (const ut of uci.sections(UCI_PACKAGE, 'urltest') || []) {
      if (
        ut['.name'] &&
        ((ut.name || ut['.name']) === bname ||
          `bal_${ut['.name']}` === section_id)
      ) {
        uci.remove(UCI_PACKAGE, ut['.name']);
      }
    }
    for (const pg of uci.sections(UCI_PACKAGE, 'priority_group') || []) {
      if (
        pg['.name'] &&
        ((pg.name || pg['.name']) === bname ||
          `bal_prio_${pg['.name']}` === section_id)
      ) {
        const groupId = pg['.name'];
        (uci.sections(UCI_PACKAGE, 'priority_level') || [])
          .filter((level) => level.group === groupId)
          .forEach((level) => {
            if (level['.name']) uci.remove(UCI_PACKAGE, level['.name']);
          });
        uci.remove(UCI_PACKAGE, groupId);
      }
    }
    return origRemove
      ? origRemove.apply(this, arguments)
      : form.GridSection.prototype.remove.apply(this, arguments);
  };
}

function escapeHtml(str) {
  return String(str || '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function normalizeCachedPoolServerEntry(entry): [string, string] | null {
  if (!entry) return null;
  const srvName = Array.isArray(entry) ? entry[0] : entry.value;
  const srvLabel = Array.isArray(entry) ? entry[1] : entry.label;
  if (!srvName) return null;
  return [String(srvName), String(srvLabel || srvName).trim()];
}

function currentBalancerPriorityTierChoices(
  currentBalancerId,
  selectedValues = [],
) {
  const seen = new Set();
  const result = [];
  const pushChoice = (value, label, extra = {}) => {
    const v = `${value || ''}`.trim();
    if (!v || seen.has(v)) return;
    seen.add(v);
    result.push({ value: v, label: `${label || v}`.trim(), ...extra });
  };

  (uci.sections(UCI_PACKAGE, 'outbound_group') || []).forEach((g) => {
    const gid = g && g['.name'];
    if (!gid || g.enabled === '0') return;
    const tierName = `${g.name || g.label || gid}`.trim();
    pushChoice(gid, `${_('Group')}: ${tierName}`, {
      tierKind: 'group',
      tierName,
    });
  });

  (uci.sections(UCI_PACKAGE, 'balancer') || []).forEach((b) => {
    const bid = b && b['.name'];
    if (!bid || bid === currentBalancerId || b.enabled === '0') return;
    const btype = String(b.balancer_type || 'urltest').toLowerCase();
    if (btype === 'priority') return;
    const tierName = `${b.name || b.label || bid}`.trim();
    pushChoice(bid, `${_('Balancer')}: ${tierName} [URLTEST]`, {
      tierKind: 'balancer',
      tierName: `${tierName} [URLTEST]`,
    });
  });

  (uci.sections(UCI_PACKAGE, 'outbound_source') || []).forEach((src) => {
    const sid = src && src['.name'];
    if (!sid || src.enabled === '0') return;
    const stypeLower = String(src.source_type || 'subscription').toLowerCase();
    const pfx = src.node_prefix
      ? ` [${src.node_prefix}]`
      : ` [${stypeLower.toUpperCase()}]`;
    const tierName = `${src.name || src.label || sid}`.trim();
    pushChoice(sid, `${_('Source')}: ${tierName}${pfx}`, {
      tierKind: 'source',
      tierName: `${tierName}${pfx}`,
    });
  });

  if (cachedPoolChoices && Array.isArray(cachedPoolChoices.servers)) {
    cachedPoolChoices.servers.forEach((entry) => {
      const pair = normalizeCachedPoolServerEntry(entry);
      if (!pair) return;
      const [srvName, tierName] = pair;
      pushChoice(`srv:${srvName}`, `${_('Server')}: ${tierName}`, {
        tierKind: 'server',
        tierName,
      });
    });
  }

  pushChoice('direct', _('Direct Connection (Fallback)'), {
    tierKind: 'direct',
    tierName: _('Direct Connection (Fallback)'),
  });

  parsePriorityLevelsList(selectedValues).forEach((val) => {
    if (seen.has(val)) return;
    if (val === 'direct') {
      pushChoice('direct', _('Direct Connection (Fallback)'), {
        tierKind: 'direct',
        tierName: _('Direct Connection (Fallback)'),
      });
    } else if (val.startsWith('srv:')) {
      const rawName = val.slice(4);
      pushChoice(val, `${_('Server')}: ${rawName}`, {
        tierKind: 'server',
        tierName: rawName,
      });
    } else {
      const secType = uci.get(UCI_PACKAGE, val, '.type');
      const name =
        uci.get(UCI_PACKAGE, val, 'name') ||
        uci.get(UCI_PACKAGE, val, 'label') ||
        val;
      if (secType === 'outbound_group') {
        pushChoice(val, `${_('Group')}: ${name}`, {
          tierKind: 'group',
          tierName: name,
        });
      } else if (secType === 'balancer') {
        pushChoice(val, `${_('Balancer')}: ${name} [URLTEST]`, {
          tierKind: 'balancer',
          tierName: `${name} [URLTEST]`,
        });
      } else if (secType === 'outbound_source') {
        pushChoice(val, `${_('Source')}: ${name}`, {
          tierKind: 'source',
          tierName: name,
        });
      } else {
        pushChoice(val, name, { tierKind: 'other', tierName: name });
      }
    }
  });

  return result;
}

function createBalancersContent(section) {
  let o = section.option(form.Flag, 'enabled', _('Enable'));
  o.default = '1';
  o.rmempty = false;
  o.editable = true;
  o.width = '5rem';

  o = section.option(
    form.Value,
    'name',
    _('Balancer Name'),
    _(
      'Display name of this reusable selection policy (e.g. Fastest or Priority Failover).',
    ),
  );
  o.modalonly = true;
  o.rmempty = false;
  o.placeholder = _('e.g. Fastest');
  o.cfgvalue = function (sectionId) {
    return uci.get(UCI_PACKAGE, sectionId, 'name') || sectionId;
  };

  o = section.option(
    form.ListValue,
    'balancer_type',
    _('Balancer Type'),
    _tr(
      'Балансировщик задаёт политику выбора узлов. Один URLTest-балансировщик можно переиспользовать в разных секциях; в Priority-балансировщике общие уровни переключения можно задать прямо здесь (они применяются ко всем секциям с этим балансировщиком, если в секции не включено переопределение).',
      'A balancer defines the selection policy. One URLTest balancer can be reused across sections; in a Priority balancer you can configure shared failover tiers right here (inherited by all sections using this balancer unless overridden per section).',
    ),
  );
  o.modalonly = true;
  o.default = 'urltest';
  o.value('urltest', _('URLTest (Lowest Latency)'));
  o.value('priority', _('Priority (Ordered Failover Tiers)'));
  o.write = function (sectionId, value) {
    const normalized = String(value || 'urltest')
      .trim()
      .toLowerCase();
    uci.set(UCI_PACKAGE, sectionId, 'balancer_type', normalized);
    if (normalized === 'priority') {
      uci.set(UCI_PACKAGE, sectionId, 'mode', 'priority');
    } else if (
      String(uci.get(UCI_PACKAGE, sectionId, 'mode') || '')
        .trim()
        .toLowerCase() === 'priority'
    ) {
      uci.set(UCI_PACKAGE, sectionId, 'mode', 'least_test');
    }
  };

  o = section.option(
    form.ListValue,
    'mode',
    _('Selection Algorithm'),
    _(
      'Native Rust kernel balancing mode for URLTest pools: Stability filters out jittery/lossy nodes, Sticky pins flows via Rendezvous HRW hashing, Least Load spreads concurrent streams, Weighted distributes proportionally to 1/RTT², Passive quarantines nodes dropping streams early (< 64 KiB), and Hedged races a backup node when handshake stalls.',
    ),
  );
  o.modalonly = true;
  o.default = 'least_test';
  o.value('least_test', _('Fastest (Lowest RTT)'));
  o.value('stability', _('Stability (EWMA + RFC 3550 Jitter + Loss Penalty)'));
  o.value('sticky', _('Sticky Flow (Rendezvous HRW by Client / Domain)'));
  o.value('least_load', _('Least Load (Active Connections × RTT)'));
  o.value('weighted', _('Weighted (Smooth WRR by 1/RTT²)'));
  o.value('passive', _('Passive Circuit Breaker (Early-Abort Quarantine)'));
  o.value('hedged', _('Hedged (Happy Eyeballs Parallel Backup)'));
  o.value('throughput', _('Throughput (Active Bandwidth Decay)'));
  o.value('quota', _('Quota (Traffic Quota Balancer)'));
  o.value('round_robin', _('Round-Robin Pool'));
  o.value('failover', _('Failover (Pin Current Until Failure)'));
  o.depends('balancer_type', 'urltest');
  o.remove = function () {};

  o = section.option(
    form.DynamicList,
    'sticky_hash',
    _('Sticky Hash Components'),
    _(
      'Flow fields combined for Rendezvous HRW stickiness (domain is automatically normalized to eTLD+1 so subdomains stay on the same exit IP).',
    ),
  );
  o.modalonly = true;
  o.value('source_ip', _('Client LAN IP (source_ip)'));
  o.value('domain', _('Registrable Domain eTLD+1 (domain)'));
  o.value('dest_ip', _('Destination IP (dest_ip)'));
  o.value('dest_port', _('Destination Port (dest_port)'));
  o.value('process', _('Local Process (process)'));
  o.depends({ balancer_type: 'urltest', mode: 'sticky' });
  o.depends({ balancer_type: 'urltest', mode: 'round_robin' });
  if (typeof main.attachSearchableMultiSelectToOption === 'function') {
    main.attachSearchableMultiSelectToOption(o);
  }

  o = section.option(
    form.Value,
    'balancer_pool',
    _('Active Pool Size (Top N Nodes)'),
    _(
      'Maximum number of fastest healthy nodes included in the active balancing pool (0 or empty = all healthy nodes within tolerance).',
    ),
  );
  o.modalonly = true;
  o.placeholder = '4';
  o.depends({ balancer_type: 'urltest', mode: 'sticky' });
  o.depends({ balancer_type: 'urltest', mode: 'round_robin' });
  o.depends({ balancer_type: 'urltest', mode: 'least_load' });
  o.depends({ balancer_type: 'urltest', mode: 'weighted' });
  o.depends({ balancer_type: 'urltest', mode: 'hedged' });
  o.depends({ balancer_type: 'urltest', mode: 'throughput' });
  o.depends({ balancer_type: 'urltest', mode: 'quota' });

  o = section.option(
    form.Value,
    'quota_mib',
    _('Traffic Quota per Node (MiB)'),
    _(
      'Soft traffic cap per node in MiB before shifting new streams to remaining under-quota nodes.',
    ),
  );
  o.modalonly = true;
  o.placeholder = '10240';
  o.depends({ balancer_type: 'urltest', mode: 'quota' });

  o = section.option(form.DummyValue, '_used_in', _('Used in Sections'));
  o.modalonly = false;
  o.cfgvalue = function (sectionId) {
    const used = sectionsUsingRef('balancer_refs', sectionId).map(
      (sid) =>
        uci.get(UCI_PACKAGE, sid, 'label') ||
        uci.get(UCI_PACKAGE, sid, 'name') ||
        sid,
    );
    return used.length ? used.join(', ') : '—';
  };

  o = section.option(
    form.DynamicList,
    '_target_sections',
    _('Used in Sections'),
    _(
      "Select which routing Sections use this Balancer (automatically updates the section's Attached Balancers).",
    ),
  );
  o.modalonly = true;
  o.load = function (sectionId) {
    this.keylist = [];
    this.vallist = [];
    (uci.sections(UCI_PACKAGE, 'section') || []).forEach((s) => {
      const sid = s['.name'];
      if (!sid) return;
      this.value(sid, s.label || s.name || sid);
    });
    return sectionsUsingRef('balancer_refs', sectionId);
  };
  o.cfgvalue = function (sectionId) {
    return sectionsUsingRef('balancer_refs', sectionId);
  };
  o.write = function (sectionId, value) {
    updateSectionsRef('balancer_refs', sectionId, value);
  };
  o.remove = function (sectionId) {
    updateSectionsRef('balancer_refs', sectionId, []);
  };
  if (typeof main.attachSearchableMultiSelectToOption === 'function') {
    main.attachSearchableMultiSelectToOption(o);
  }

  o = section.option(form.DummyValue, '_summary', _('Policy Summary'));
  o.modalonly = false;
  o.rawhtml = true;
  o.cfgvalue = function (sectionId) {
    const text = summarizeBalancer(sectionId);
    return `<span style="display:inline-block;max-width:360px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;vertical-align:bottom;" title="${escapeHtml(text)}">${escapeHtml(text)}</span>`;
  };
  o.textvalue = function (sectionId) {
    return this.cfgvalue(sectionId);
  };

  // URLTest & Priority URL fields
  o = section.option(form.Value, 'testing_url', _('Testing URL'));
  o.modalonly = true;
  o.default = 'https://www.gstatic.com/generate_204';
  o.placeholder = 'https://www.gstatic.com/generate_204';
  o.depends('balancer_type', 'urltest');
  URLTEST_URL_CHOICES.forEach((u) => o.value(u));

  o = section.option(
    form.DynamicList,
    'testing_urls',
    _('Additional Testing URLs (Multi-URL)'),
    _(
      'Optional additional URLs to probe simultaneously with Testing URL. A server is considered fully healthy only when all configured URLs succeed (unless fallback activates).',
    ),
  );
  o.modalonly = true;
  o.placeholder = 'https://cp.cloudflare.com/generate_204';
  o.depends('balancer_type', 'urltest');
  URLTEST_URL_CHOICES.forEach((u) => o.value(u));
  if (typeof main.attachSearchableMultiSelectToOption === 'function') {
    main.attachSearchableMultiSelectToOption(o, { allowCustom: true });
  }

  o = section.option(
    form.DynamicList,
    'outbound_group_levels',
    _('Shared Priority Tiers (Groups / Sources / Servers)'),
    _tr(
      'Упорядоченный список Групп, Источников, отдельных серверов или «direct». Уровень 1 используется первым, при недоступности — переход к Уровню 2 и т.д. Эти уровни автоматически наследуются всеми секциями, использующими балансировщик (если в секции не включено собственное переопределение).',
      'Ordered list of Outbound Groups, Sources, individual Servers, or "direct". Tier 1 is tried first, then Tier 2, etc. Inherited automatically by all sections using this balancer unless overridden in a specific section.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = _('-- Add tier --');
  o.depends('balancer_type', 'priority');
  o.cfgvalue = function (sectionId) {
    return parsePriorityLevelsList(
      uci.get(UCI_PACKAGE, sectionId, 'outbound_group_levels'),
    );
  };
  o.write = function (sectionId, value) {
    const vals = parsePriorityLevelsList(value);
    if (vals.length) {
      uci.set(UCI_PACKAGE, sectionId, 'outbound_group_levels', vals);
    } else {
      uci.unset(UCI_PACKAGE, sectionId, 'outbound_group_levels');
    }
  };
  o.remove = function (sectionId) {
    uci.unset(UCI_PACKAGE, sectionId, 'outbound_group_levels');
  };
  o.renderWidget = function (section_id, _option_index, cfgvalue) {
    const values = parsePriorityLevelsList(
      cfgvalue != null ? cfgvalue : this.cfgvalue(section_id),
    );
    const choices = currentBalancerPriorityTierChoices(section_id, values);
    const labels = {};
    choices.forEach((choice) => {
      labels[choice.value] = choice.label;
    });
    const widget = new ui.DynamicList(values, labels, {
      id: this.cbid(section_id),
      sort: this.keylist,
      allowduplicates: this.allowduplicates,
      optional: true,
      datatype: this.datatype,
      placeholder: this.placeholder,
      disabled: this.readonly != null ? this.readonly : this.map.readonly,
    });
    const node = widget.render();
    let msHandle = null;
    const refreshChoices = () => {
      if (!node.isConnected) return;
      const curVals = parsePriorityLevelsList(widget.getValue());
      const nextChoices = currentBalancerPriorityTierChoices(
        section_id,
        curVals,
      );
      const nextLabels = {};
      nextChoices.forEach((choice) => {
        nextLabels[choice.value] = choice.label;
      });
      widget.choices = nextLabels;
      if (msHandle && typeof msHandle.refreshChoices === 'function') {
        msHandle.refreshChoices(nextChoices);
      }
    };
    if (typeof main.attachPriorityTiersEditor === 'function') {
      msHandle = main.attachPriorityTiersEditor(widget, node, {
        choices,
        allowCustom: true,
        placeholder: this.placeholder,
        disabled: this.readonly != null ? this.readonly : this.map.readonly,
        option: this,
        sectionId: section_id,
        onBeforeOpen: () => {
          loadGlobalPoolChoices().then(refreshChoices);
          refreshChoices();
        },
      });
    }
    loadGlobalPoolChoices().then(refreshChoices);
    return node;
  };

  o = section.option(form.Value, 'health_url', _('Health Check URL'));
  o.modalonly = true;
  o.default = 'https://www.gstatic.com/generate_204';
  o.placeholder = 'https://www.gstatic.com/generate_204';
  o.depends('balancer_type', 'priority');
  URLTEST_URL_CHOICES.forEach((u) => o.value(u));

  o = section.option(
    form.DynamicList,
    'health_urls',
    _('Additional Health Check URLs (Multi-URL)'),
    _(
      'Optional additional URLs to probe simultaneously with Health Check URL. If no server passes 100% of URLs, Fallback mode selects the server with the highest number of reachable URLs (> 0).',
    ),
  );
  o.modalonly = true;
  o.placeholder = 'https://cp.cloudflare.com/generate_204';
  o.depends('balancer_type', 'priority');
  URLTEST_URL_CHOICES.forEach((u) => o.value(u));
  if (typeof main.attachSearchableMultiSelectToOption === 'function') {
    main.attachSearchableMultiSelectToOption(o, { allowCustom: true });
  }

  o = section.option(
    form.ListValue,
    'multi_url_strategy',
    _('Multi-URL Evaluation Strategy'),
    _(
      'How combined latency is calculated across multiple URLs when selecting the best server. Note: background probe count scales with URL count (N servers × M URLs); if no server passes 100% of URLs, automatic partial-match Fallback is activated.',
    ),
  );
  o.modalonly = true;
  o.default = 'worst_case';
  o.value(
    'worst_case',
    _('Worst-case (Max latency across URLs — penalizes slow routes)'),
  );
  o.value('best_case', _('Best-case (Min latency across URLs)'));
  o.value(
    'best_case_target',
    _(
      'Best-case + Target check (100% URLs must pass, latency measured by primary URL #1)',
    ),
  );
  o.value('average', _('Average (Mean latency across all URLs)'));
  o.depends('balancer_type', 'urltest');
  o.depends('balancer_type', 'priority');

  o = section.option(
    form.DynamicList,
    'expected_status_by_url',
    _('Expected HTTP Status Codes by URL'),
    _(
      'Optional per-URL HTTP status validation without following redirects. Format: https://sentry.io=200,302. Leave empty to accept any HTTP response (100-599).',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = 'https://sentry.io=200,302';
  o.depends('balancer_type', 'urltest');
  o.depends('balancer_type', 'priority');
  o.validate = function (_section_id, value) {
    const raw = String(value || '').trim();
    if (!raw) return true;
    const eqIdx = raw.lastIndexOf('=');
    if (eqIdx <= 0) {
      return _(
        'Use format URL=code1,code2 (for example https://sentry.io=200,302)',
      );
    }
    const urlPart = raw.slice(0, eqIdx).trim();
    const codesPart = raw.slice(eqIdx + 1).trim();
    if (!/^https?:\/\/\S+$/i.test(urlPart)) {
      return _('URL must start with http:// or https://');
    }
    const codes = codesPart
      .split(/[,\s]+/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (!codes.length) {
      return _('Specify at least one HTTP status code (100-599)');
    }
    for (const c of codes) {
      const n = Number(c);
      if (!Number.isInteger(n) || n < 100 || n > 599) {
        return _('HTTP status codes must be integers between 100 and 599');
      }
    }
    return true;
  };

  o = section.option(
    form.Value,
    'check_interval',
    _('Check Interval'),
    _('Duration format like 1m, 3m, 30s.'),
  );
  o.modalonly = true;
  o.default = '3m';
  o.placeholder = '3m';
  o.rmempty = false;
  o.depends('balancer_type', 'urltest');

  o = section.option(
    form.Value,
    'check_interval_jitter',
    _('Check Interval Randomization (Jitter)'),
    _(
      'Randomize the URLTest interval across groups and reboots (e.g. 15%, 25%, or 30s) to avoid synchronized periodic probe bursts.',
    ),
  );
  o.modalonly = true;
  o.default = '';
  o.placeholder = _('Disabled (Exact interval)');
  o.value('', _('Disabled (Exact interval)'));
  o.value('15%', _('±15% (Recommended — spreads probe intervals)'));
  o.value('25%', _('±25% (Medium randomization)'));
  o.value('40%', _('±40% (High randomization)'));
  o.depends('balancer_type', 'urltest');

  o = section.option(
    form.Value,
    'urltest_active_check_interval',
    _('Active Check Interval'),
    _(
      'Optional fast background health check interval for the currently active server ONLY (e.g. 10s or 15s). Triggers an immediate failover check if the active server stops responding, without pinging the entire pool every few seconds.',
    ),
  );
  o.modalonly = true;
  o.placeholder = _('Disabled (e.g. 10s)');
  o.depends('balancer_type', 'urltest');
  o.cfgvalue = function (sectionId) {
    return (
      uci.get(UCI_PACKAGE, sectionId, 'urltest_active_check_interval') || ''
    );
  };
  o.write = function (sectionId, value) {
    const trimmed = String(value || '').trim();
    if (trimmed) {
      uci.set(UCI_PACKAGE, sectionId, 'urltest_active_check_interval', trimmed);
    } else {
      uci.unset(UCI_PACKAGE, sectionId, 'urltest_active_check_interval');
    }
    if (
      String(uci.get(UCI_PACKAGE, sectionId, 'balancer_type') || '')
        .trim()
        .toLowerCase() !== 'priority'
    ) {
      uci.unset(UCI_PACKAGE, sectionId, 'active_check_interval');
    }
  };
  o.remove = function (sectionId) {
    uci.unset(UCI_PACKAGE, sectionId, 'urltest_active_check_interval');
    if (
      String(uci.get(UCI_PACKAGE, sectionId, 'balancer_type') || '')
        .trim()
        .toLowerCase() !== 'priority'
    ) {
      uci.unset(UCI_PACKAGE, sectionId, 'active_check_interval');
    }
  };

  o = section.option(
    form.Value,
    'tolerance',
    _('Latency Tolerance (ms)'),
    _(
      'Minimum latency difference in ms required to switch servers. In strict Priority mode without switching to a faster node in the same tier, latency tolerance is not applied.',
    ),
  );
  o.modalonly = true;
  o.default = '50';
  o.placeholder = '50';
  o.depends('balancer_type', 'urltest');
  o.depends({
    balancer_type: 'priority',
    switch_to_faster_same_priority: '1',
  });

  o = section.option(form.Value, 'idle_timeout', _('Idle Timeout'));
  o.modalonly = true;
  o.default = '30m';
  o.placeholder = '30m';
  o.depends('balancer_type', 'urltest');

  o = section.option(
    form.Value,
    'active_check_interval',
    _('Active Check Interval'),
  );
  o.modalonly = true;
  o.default = '15s';
  o.placeholder = '15s';
  o.depends('balancer_type', 'priority');

  o = section.option(form.Value, 'check_timeout', _('Check Timeout'));
  o.modalonly = true;
  o.default = '3s';
  o.placeholder = '3s';
  o.depends('balancer_type', 'priority');

  o = section.option(
    form.Value,
    'recovery_check_interval',
    _('Recovery Check Interval'),
  );
  o.modalonly = true;
  o.default = '30s';
  o.placeholder = '30s';
  o.depends('balancer_type', 'priority');

  o = section.option(
    form.Flag,
    'pick_fastest',
    _('Select the fastest node'),
    _(
      'Pick the fastest server of the tier instead of the first working one. On by default - the first node in the filter order is not necessarily the quickest.',
    ),
  );
  o.modalonly = true;
  o.default = '1';
  o.rmempty = false;
  o.depends('balancer_type', 'priority');

  o = section.option(
    form.Flag,
    'switch_to_faster_same_priority',
    _('Pick Fastest Server Within Active Tier'),
    _(
      'Periodically check the current level and switch to a faster server even when the current one works.',
    ),
  );
  o.modalonly = true;
  o.default = '0';
  o.rmempty = false;
  o.depends('balancer_type', 'priority');

  o = section.option(
    form.Value,
    'fastest_check_interval',
    _('Faster server search interval'),
    _('Use duration format like 1d, 12h or 30m'),
  );
  o.modalonly = true;
  o.default = '3m';
  o.placeholder = '3m';
  o.depends({ balancer_type: 'priority', switch_to_faster_same_priority: '1' });

  o = section.option(
    form.Flag,
    'passive_check',
    _tr('Пассивная детекция сбоев', 'Passive Failure Detection'),
    _tr(
      'Позволяет отслеживать неудачные подключения между активными проверками и понижать приоритет проблемных серверов.',
      'Allow passive connection failure tracking to demote unhealthy servers between active health checks.',
    ),
  );
  o.modalonly = true;
  o.default = '1';
  o.rmempty = false;

  o = section.option(
    form.ListValue,
    'early_abort',
    _tr(
      'Раннее переключение при серии сбоев',
      'Early Abort on Consecutive Failures',
    ),
    _tr(
      'Автоматически переключает с активного узла после серии быстрых ошибок подключения. Режим «Авто» следует за настройкой пассивной детекции.',
      'Automatically switches away from the active node after consecutive early connection failures. Auto follows Passive Failure Detection.',
    ),
  );
  o.modalonly = true;
  o.value('', _tr('Авто', 'Auto'));
  o.value('1', _tr('Включено', 'Enabled'));
  o.value('0', _tr('Выключено', 'Disabled'));
  o.default = '';
  o.rmempty = true;

  o = section.option(
    form.Value,
    'early_abort_threshold',
    _tr(
      'Порог ошибок для раннего переключения',
      'Early Abort Failure Threshold',
    ),
    _tr(
      'Число подряд идущих сбоев до переключения активного узла (пусто — 6 по умолчанию).',
      'Consecutive failures before early abort switches the active node (leave empty for default 6).',
    ),
  );
  o.modalonly = true;
  o.datatype = 'uinteger';
  o.placeholder = '6';
  o.rmempty = true;

  o = section.option(
    form.Value,
    'early_abort_quarantine',
    _tr('Длительность карантина узла', 'Early Abort Quarantine Duration'),
    _tr(
      'Пауза перед повторной попыткой для узла, снятого по серии сбоев (например, 45s или 1m30s; пусто — 300s по умолчанию).',
      'Cooldown before retrying an early-aborted node (duration like 45s or 1m30s; leave empty for 300s default).',
    ),
  );
  o.modalonly = true;
  o.placeholder = '300s';
  o.rmempty = true;

  o = section.option(
    form.Flag,
    'interrupt_exist_connections',
    _('Interrupt Existing Connections on Switch'),
    _(
      'Close active TCP/UDP sessions routed through the previous node when the balancer switches to a new server so traffic immediately moves to the new route instead of staying on the old or stalled connection.',
    ),
  );
  o.modalonly = true;
  o.default = '1';
  o.rmempty = false;
  o.cfgvalue = function (sectionId) {
    const explicit = uci.get(
      UCI_PACKAGE,
      sectionId,
      'interrupt_exist_connections',
    );
    if (explicit !== null && explicit !== undefined && explicit !== '') {
      return explicit;
    }
    const btype = String(
      uci.get(UCI_PACKAGE, sectionId, 'balancer_type') || 'urltest',
    ).toLowerCase();
    const bmode = String(
      uci.get(UCI_PACKAGE, sectionId, 'mode') || 'least_test',
    ).toLowerCase();
    if (
      btype === 'urltest' &&
      [
        'stability',
        'sticky',
        'least_load',
        'weighted',
        'hedged',
        'throughput',
        'round_robin',
      ].includes(bmode)
    ) {
      return '0';
    }
    return '1';
  };
}

export default baseclass.extend({
  configureBalancersSection,
  createBalancersContent,
  normalizeCachedPoolServerEntry,
});
