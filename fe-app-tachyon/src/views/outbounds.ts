/* eslint-disable */
// @ts-nocheck
'use strict';
'require baseclass';
'require form';
'require fs';
'require network';
'require uci';
'require ui';
'require view.tachyon.main as main';

const UCI_PACKAGE = main.TACHYON_UCI_PACKAGE || 'tachyon';
const SECTION_CACHE_DIR = '/var/run/tachyon/section-cache';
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
  ['NL', '🇳🇱 NL'],
  ['DE', '🇩🇪 DE'],
  ['FI', '🇫🇮 FI'],
  ['FR', '🇫🇷 FR'],
  ['GB', '🇬🇧 GB'],
  ['US', '🇺🇸 US'],
  ['SE', '🇸🇪 SE'],
  ['PL', '🇵🇱 PL'],
  ['EE', '🇪🇪 EE'],
  ['LV', '🇱🇻 LV'],
  ['LT', '🇱🇹 LT'],
  ['CH', '🇨🇭 CH'],
  ['AT', '🇦🇹 AT'],
  ['CZ', '🇨🇿 CZ'],
  ['TR', '🇹🇷 TR'],
  ['KZ', '🇰🇿 KZ'],
  ['SG', '🇸🇬 SG'],
  ['JP', '🇯🇵 JP'],
  ['RU', '🇷🇺 RU'],
  ['UA', '🇺🇦 UA'],
  ['BY', '🇧🇾 BY'],
];

const PROTOCOL_CHOICES = [
  'vless',
  'hysteria2',
  'tuic',
  'trojan',
  'vmess',
  'shadowsocks',
  'anytls',
  'naive',
  'amneziawg',
  'wireguard',
  'openvpn',
  'fptn',
  'mieru',
  'trusttunnel',
  'masque',
  'openconnect',
  'shadowtls',
  'snell',
  'warp',
  'tewfai',
  'csqtt',
  'wdtt',
  'tailscale',
  'tor',
  'desync',
  'socks',
  'http',
  'direct',
];

const TRANSPORT_CHOICES = [
  'tcp',
  'ws',
  'grpc',
  'http',
  'httpupgrade',
  'quic',
  'kcp',
  'xhttp',
];

const SECURITY_CHOICES = ['none', 'tls', 'reality'];

const PORT_CHOICES = [
  '443',
  '80',
  '8443',
  '2053',
  '2083',
  '2087',
  '2096',
  '8080',
];

const DPI_SOURCE_TYPES = new Set(['desync']);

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

function poolServerName(rawName, rawPrefix) {
  const name = String(rawName || '').trim();
  const prefix = String(rawPrefix || '').trim();
  if (!name) return '';
  if (!prefix) return name;
  const fullPrefix = `${prefix}: `;
  if (name.startsWith(fullPrefix)) return name.slice(fullPrefix.length).trim();
  const bracketPrefix = `[${prefix}]`;
  if (name.startsWith(bracketPrefix))
    return name.slice(bracketPrefix.length).trim();
  const spacePrefix = `${prefix} `;
  if (name.startsWith(spacePrefix))
    return name.slice(spacePrefix.length).trim();
  return name;
}

function serverNameList(val) {
  if (!val) return [];
  if (Array.isArray(val))
    return val.map((v) => String(v).trim()).filter(Boolean);
  return String(val)
    .split(',')
    .map((v) => v.trim())
    .filter(Boolean);
}

function canonPoolServerName(value) {
  const raw = String(value || '').trim();
  if (!raw) return '';
  if (
    typeof main !== 'undefined' &&
    main &&
    typeof main.stripDynamicServerTelemetry === 'function'
  ) {
    return main.stripDynamicServerTelemetry(raw);
  }
  return raw;
}

function buildPoolServerFilterSets(listVal) {
  const rawSet = new Set();
  const canonSet = new Set();
  serverNameList(listVal).forEach((item) => {
    rawSet.add(item);
    const canon = canonPoolServerName(item);
    if (canon) canonSet.add(canon);
  });
  return { rawSet, canonSet };
}

function poolServerMatchesFilterSets(sets, candidates) {
  if (!sets || !sets.rawSet || !sets.rawSet.size) return false;
  for (let i = 0; i < candidates.length; i += 1) {
    const raw = String(candidates[i] || '').trim();
    if (!raw) continue;
    if (sets.rawSet.has(raw)) return true;
    const canon = canonPoolServerName(raw);
    if (canon && sets.canonSet.has(canon)) return true;
  }
  return false;
}

const SUB_CACHE_DIR = '/etc/tachyon/subscription-cache';

function extractFlagCountryIso(str) {
  const s = String(str || '');
  const cps = Array.from(s);
  for (let i = 0; i < cps.length - 1; i++) {
    const c1 = cps[i].codePointAt(0);
    const c2 = cps[i + 1].codePointAt(0);
    if (c1 >= 0x1f1e6 && c1 <= 0x1f1ff && c2 >= 0x1f1e6 && c2 <= 0x1f1ff) {
      return (
        String.fromCharCode(65 + (c1 - 0x1f1e6)) +
        String.fromCharCode(65 + (c2 - 0x1f1e6))
      );
    }
  }
  if (typeof main.detectOutboundCountry === 'function') {
    const detected = main.detectOutboundCountry({ displayName: s });
    if (detected && detected.code && detected.code !== 'OTHER') {
      return detected.code;
    }
  }
  return '';
}

function isFsNotFoundErr(err) {
  const msg = `${String((err && err.name) || '')} ${String((err && err.message) || err || '')}`;
  return /NotFoundError|ENOENT|No such file or directory|Object not found|-32000/i.test(
    msg,
  );
}

function readTextSafe(path, allowDirect = true) {
  return fs
    .read(path)
    .catch((err) =>
      allowDirect &&
      !isFsNotFoundErr(err) &&
      typeof fs.read_direct === 'function'
        ? fs.read_direct(path, 'text')
        : Promise.resolve(''),
    )
    .then((raw) => String(raw || ''))
    .catch(() => '');
}

function readJsonSafe(path, allowDirect = true) {
  return readTextSafe(path, allowDirect)
    .then((raw) => (raw.trim() ? JSON.parse(raw) : {}))
    .catch(() => ({}));
}

function loadGlobalPoolChoices() {
  const secNames = (uci.sections(UCI_PACKAGE, 'section') || [])
    .map((s) => s['.name'])
    .filter((n) => n && /^[A-Za-z0-9_-]+$/.test(n));
  if (!secNames.includes('Main')) secNames.unshift('Main');
  if (!secNames.includes('_sources')) secNames.unshift('_sources');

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
          readJsonSafe(`${SECTION_CACHE_DIR}/${secName}.json`, allowDirect),
        ),
      );
    });

  const readSubCaches = () =>
    Promise.all([
      fs.list(SUB_CACHE_DIR).catch(() => []),
      fs.list(TMP_SUB_CACHE_DIR).catch(() => []),
    ])
      .then(([etcEntries, tmpEntries]) => {
        const mergedEntries = [
          ...(Array.isArray(etcEntries)
            ? etcEntries.map((e) => ({ dir: SUB_CACHE_DIR, ent: e }))
            : []),
          ...(Array.isArray(tmpEntries)
            ? tmpEntries.map((e) => ({ dir: TMP_SUB_CACHE_DIR, ent: e }))
            : []),
        ];
        const jsonBaseMap = new Map();
        const urlDirByBase = new Map();
        const linkDirByBase = new Map();

        mergedEntries.forEach(({ dir, ent }) => {
          const fname = String((ent && ent.name) || '');
          if (fname.endsWith('.url')) {
            urlDirByBase.set(fname.slice(0, -4), dir);
          } else if (fname.endsWith('.links')) {
            linkDirByBase.set(fname.slice(0, -6), dir);
          } else if (
            fname.endsWith('.json') &&
            !fname.endsWith('.metadata.json') &&
            fname.includes('-subscription-')
          ) {
            const base = fname.slice(0, -5);
            const mtime = Number(ent.mtime || 0);
            const prev = jsonBaseMap.get(base);
            if (!prev || mtime >= prev.mtime) {
              jsonBaseMap.set(base, { base, dir, mtime });
            }
          }
        });

        const jsonInfos = Array.from(jsonBaseMap.values());
        return Promise.all(
          jsonInfos.map((ji) => {
            const uDir = urlDirByBase.get(ji.base);
            return (
              uDir
                ? readTextSafe(`${uDir}/${ji.base}.url`)
                : Promise.resolve('')
            ).then((u) => ({
              base: ji.base,
              dir: ji.dir,
              linksDir: linkDirByBase.get(ji.base) || ji.dir,
              url: u.trim(),
              mtime: ji.mtime,
            }));
          }),
        ).then((baseInfos) => {
          // Deduplicate by URL (keep newest mtime) so we don't read duplicate section copies
          const chosenByKey = new Map();
          baseInfos.forEach((info) => {
            const key = info.url || `base:${info.base}`;
            const prev = chosenByKey.get(key);
            if (!prev || info.mtime >= prev.mtime) {
              chosenByKey.set(key, info);
            }
          });
          const chosen = Array.from(chosenByKey.values());
          return Promise.all(
            chosen.map((info) =>
              Promise.all([
                readJsonSafe(`${info.dir}/${info.base}.json`),
                readTextSafe(`${info.linksDir}/${info.base}.links`),
              ]).then(([data, linksText]) => ({
                base: info.base,
                url: info.url,
                mtime: info.mtime,
                outbounds: Array.isArray(data && data.outbounds)
                  ? data.outbounds
                  : [],
                links: String(linksText || '')
                  .split(/\r?\n/)
                  .map((l) => l.trim())
                  .filter(Boolean),
              })),
            ),
          );
        });
      })
      .catch(() => []);

  return Promise.all([readSectionCaches(), readSubCaches()]).then(
    ([caches, subCaches]) => {
      const serverMap = new Map();
      const canonToMapKey = new Map();
      const countrySet = new Set();
      const prefixSet = new Set();
      const urlToSources = new Map();
      const sidToSource = new Map();

      const upsertServer = (name, details) => {
        let prefix = String(details.prefix || '').trim();
        const cleanName = poolServerName(name, prefix);
        if (!cleanName) return;

        if (!prefix) {
          for (const kp of prefixSet) {
            if (kp && serverMap.has(`[${kp}] ${cleanName}`)) {
              prefix = kp;
              break;
            }
          }
        } else if (serverMap.has(cleanName)) {
          const unprefixed = serverMap.get(cleanName);
          if (unprefixed && !unprefixed.prefix) {
            serverMap.delete(cleanName);
            const targetKey = `[${prefix}] ${cleanName}`;
            if (!serverMap.has(targetKey)) {
              serverMap.set(targetKey, unprefixed);
            }
          }
        }

        const baseMapKey =
          prefix &&
          !cleanName.startsWith(`${prefix}: `) &&
          !cleanName.startsWith(`[${prefix}]`)
            ? `[${prefix}] ${cleanName}`
            : cleanName;
        let mapKey = baseMapKey;
        const canonKeyName = canonPoolServerName(mapKey);
        const dProto = String(details.proto || '')
          .trim()
          .toLowerCase();
        const dPort = String(details.port || '').trim();
        const dLink = String(details.link || '').trim();
        const dRawTag = String(details.rawTag || '').trim();
        const canonIndexKey = canonKeyName
          ? `${prefix.toLowerCase()}|${dProto}|${dPort}|${canonKeyName}`
          : '';
        if (details.fromSubCache && canonIndexKey) {
          if (!canonToMapKey.has(canonIndexKey)) {
            canonToMapKey.set(canonIndexKey, mapKey);
          }
        } else if (
          details.fromSectionCache &&
          !serverMap.has(mapKey) &&
          canonIndexKey &&
          canonToMapKey.has(canonIndexKey)
        ) {
          mapKey = canonToMapKey.get(canonIndexKey);
        }
        const isSameServerEntry = (candidate) => {
          if (!candidate) return true;
          if (dLink && candidate.link) {
            return dLink === candidate.link;
          }
          if (dProto && candidate.proto && dProto !== candidate.proto) {
            return false;
          }
          if (dPort && candidate.port && dPort !== candidate.port) {
            return false;
          }
          if (
            !details.fromSectionCache &&
            dRawTag &&
            candidate.rawTag &&
            dRawTag !== candidate.rawTag
          ) {
            return false;
          }
          return true;
        };
        if (
          serverMap.has(mapKey) &&
          !isSameServerEntry(serverMap.get(mapKey))
        ) {
          let dupIdx = 2;
          while (dupIdx < 500) {
            const altKey = `${baseMapKey} (#${dupIdx})`;
            if (
              !serverMap.has(altKey) ||
              isSameServerEntry(serverMap.get(altKey))
            ) {
              mapKey = altKey;
              break;
            }
            dupIdx += 1;
          }
        }
        const existing = serverMap.get(mapKey);
        const proto = String(
          details.proto || (existing && existing.proto) || '',
        )
          .trim()
          .toLowerCase();
        const trans = String(
          details.trans || (existing && existing.trans) || '',
        )
          .trim()
          .toLowerCase();
        const sec = String(details.sec || (existing && existing.sec) || '')
          .trim()
          .toLowerCase();
        const port = String(
          details.port || (existing && existing.port) || '',
        ).trim();
        const effPrefix = String(
          prefix || (existing && existing.prefix) || '',
        ).trim();
        const link = String(
          details.link || (existing && existing.link) || '',
        ).trim();
        const country = String(
          details.country ||
            (existing && existing.country) ||
            extractFlagCountryIso(cleanName) ||
            '',
        )
          .trim()
          .toUpperCase();
        if (country.length === 2) countrySet.add(country);
        if (effPrefix) prefixSet.add(effPrefix);

        const pUp = proto.toUpperCase();
        const tUp = trans.toUpperCase();
        const badge =
          pUp && tUp && pUp !== tUp ? `${pUp}+${tUp}` : pUp || tUp || '';
        const label = badge ? `${mapKey} [${badge}]` : mapKey;
        const sourceIds = existing ? existing.sourceIds : new Set();
        if (details.sourceId) sourceIds.add(details.sourceId);
        const resolvedRawTag = String(
          details.rawTag || (existing && existing.rawTag) || '',
        ).trim();
        const entryValue =
          details.fromSectionCache && existing && existing.value
            ? existing.value
            : mapKey !== baseMapKey &&
                resolvedRawTag &&
                resolvedRawTag !== baseMapKey &&
                resolvedRawTag !== cleanName
              ? resolvedRawTag
              : baseMapKey;

        serverMap.set(mapKey, {
          mapKey,
          value: entryValue,
          rawName:
            details.fromSectionCache && existing && existing.rawName
              ? existing.rawName
              : cleanName,
          label:
            details.fromSectionCache && existing && existing.label
              ? existing.label
              : label,
          proto,
          trans,
          sec,
          port,
          prefix: effPrefix,
          link,
          rawTag: resolvedRawTag,
          country,
          sourceIds,
        });
      };

      (uci.sections(UCI_PACKAGE, 'outbound_source') || []).forEach((src) => {
        const sid = src['.name'];
        const pfx =
          src.prefix_nodes === '0' ? '' : String(src.node_prefix || '').trim();
        if (pfx) prefixSet.add(pfx);
        if (sid) sidToSource.set(sid, { sid, prefix: pfx });
        const stype = String(src.source_type || 'subscription').toLowerCase();

        if (stype === 'subscription') {
          const urls = [
            ...asArray(src.subscription_urls),
            ...(src.url ? [String(src.url).trim()] : []),
          ].filter(Boolean);
          const fallbackName = String(src.name || '').trim();
          if (
            urls.length === 0 &&
            (/^https?:\/\//i.test(fallbackName) ||
              /^(happ:\/\/)?crypt[2-5]?\//i.test(fallbackName))
          ) {
            urls.push(fallbackName);
          }
          urls.forEach((u) => {
            if (!urlToSources.has(u)) urlToSources.set(u, []);
            urlToSources.get(u).push({ sid, prefix: pfx });
          });
        }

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
          const m = String(link || '').match(/^([a-z0-9+-]+):\/\//i);
          const lproto = m ? m[1].toLowerCase() : '';
          if (lname) {
            upsertServer(poolServerName(lname, pfx), {
              proto: lproto,
              prefix: pfx,
              link,
              sourceId: sid,
            });
          }
        });
        if (stype === 'amnezia_config' || stype === 'awg') {
          const awgList = asRawList(
            src.amnezia_configs || src.selector_amnezia_configs,
          );
          if (awgList.length > 0) {
            awgList.forEach((entry, idx) => {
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
              let resolvedProto = 'amneziawg';
              if (
                stype === 'amnezia_config' &&
                typeof main !== 'undefined' &&
                typeof main.parseAmneziaEntryMeta === 'function'
              ) {
                const meta = main.parseAmneziaEntryMeta(entry, idx);
                if (meta && meta.protocol === 'WireGuard') {
                  resolvedProto = 'wireguard';
                }
              }
              if (cname) {
                upsertServer(cname, {
                  proto: resolvedProto,
                  prefix: pfx,
                  sourceId: sid,
                });
              }
            });
          } else if (sname) {
            let resolvedProto = 'amneziawg';
            const rawConfText = String(src.amnezia_conf_text || '').trim();
            if (
              stype === 'amnezia_config' &&
              rawConfText &&
              typeof main !== 'undefined' &&
              typeof main.parseAmneziaEntryMeta === 'function'
            ) {
              const meta = main.parseAmneziaEntryMeta(rawConfText, 0);
              if (meta && meta.protocol === 'WireGuard') {
                resolvedProto = 'wireguard';
              }
            }
            upsertServer(sname, {
              proto: resolvedProto,
              prefix: pfx,
              sourceId: sid,
            });
          }
        } else if (stype === 'masque') {
          const mqNames = main.extractMasqueNodeNames(src.masque_configs, {
            fallbackId: sid,
          });
          if (mqNames.length > 0) {
            mqNames.forEach((cname) => {
              upsertServer(cname, {
                proto: 'masque',
                prefix: pfx,
                sourceId: sid,
              });
            });
          } else if (sname) {
            upsertServer(sname, {
              proto: 'masque',
              prefix: pfx,
              sourceId: sid,
            });
          }
        } else if (
          stype !== 'subscription' &&
          stype !== 'proxy_links' &&
          stype !== 'amnezia_premium' &&
          stype !== 'warp_auto' &&
          sname
        ) {
          upsertServer(sname, {
            proto: stype,
            prefix: pfx,
            sourceId: sid,
          });
        }
      });

      // 1. Add all unfiltered servers from /etc/tachyon/subscription-cache
      (subCaches || []).forEach((sc) => {
        let matchedSources = sc.url && urlToSources.get(sc.url);
        if (!matchedSources && sc.base) {
          const baseMatch = String(sc.base).match(
            /^(?:src-|Pool_)(.+)-subscription-\d+$/,
          );
          if (baseMatch && sidToSource.has(baseMatch[1])) {
            matchedSources = [sidToSource.get(baseMatch[1])];
          }
        }
        if (!matchedSources) {
          matchedSources = [{ sid: '', prefix: '' }];
        }
        const linkByTag = new Map();
        (sc.links || []).forEach((lnk) => {
          const hashIdx = lnk.indexOf('#');
          if (hashIdx >= 0) {
            const pushTag = (key) => {
              if (!key) return;
              const arr = linkByTag.get(key) || [];
              arr.push(lnk);
              linkByTag.set(key, arr);
            };
            try {
              pushTag(decodeURIComponent(lnk.slice(hashIdx + 1)).trim());
            } catch (_e) {
              pushTag(lnk.slice(hashIdx + 1).trim());
            }
          }
        });
        const linkCursorByTag = new Map();
        const consumeLinkByTag = (key) => {
          const list = linkByTag.get(key);
          if (!list || !list.length) return '';
          const pos = linkCursorByTag.get(key) || 0;
          linkCursorByTag.set(key, pos + 1);
          return list[pos] || list[0] || '';
        };
        const leafOutbounds = (sc.outbounds || []).filter((ob) => {
          if (!ob || typeof ob !== 'object') return false;
          const rawTag = String(ob.remark || ob.tag || ob.name || '').trim();
          const proto = String(ob.type || '').toLowerCase();
          return (
            Boolean(rawTag) &&
            proto !== 'urltest' &&
            proto !== 'selector' &&
            proto !== 'direct'
          );
        });
        const positionalLinksAvailable =
          Array.isArray(sc.links) && sc.links.length === leafOutbounds.length;
        leafOutbounds.forEach((ob, idx) => {
          const rawTag = String(ob.remark || ob.tag || ob.name || '').trim();
          const proto = String(ob.type || '').toLowerCase();
          const trans = String(
            (ob.transport && ob.transport.type) || 'tcp',
          ).toLowerCase();
          const sec =
            ob.tls && ob.tls.enabled
              ? ob.tls.reality && ob.tls.reality.enabled
                ? 'reality'
                : 'tls'
              : 'none';
          const port = String(ob.server_port || ob.port || '');

          matchedSources.forEach((ms) => {
            const cleanName = poolServerName(rawTag, ms.prefix);
            const resolvedLink = String(
              ob.share_link ||
                ob.__tachyon_link ||
                ob.link ||
                (positionalLinksAvailable && sc.links[idx]
                  ? sc.links[idx]
                  : '') ||
                consumeLinkByTag(cleanName) ||
                (rawTag !== cleanName ? consumeLinkByTag(rawTag) : '') ||
                (Array.isArray(sc.links) &&
                sc.links.length >= leafOutbounds.length &&
                sc.links[idx]
                  ? sc.links[idx]
                  : '') ||
                '',
            ).trim();
            upsertServer(cleanName, {
              proto,
              trans,
              sec,
              port,
              prefix: ms.prefix,
              link: resolvedLink,
              sourceId: ms.sid,
              rawTag: String(ob.tag || rawTag || '').trim(),
              fromSubCache: true,
            });
          });
        });
      });

      const knownPrefixes = Array.from(prefixSet).filter(Boolean);

      // 2. Also merge servers and metadata from section-cache
      caches.forEach((c) => {
        const meta = (c && c.outboundMetadata) || {};
        const groups = (c && c.urltestGroups) || {};
        const pgroups = (c && c.priorityGroups) || {};
        const rawHidden = (c && c.hiddenOutboundTags) || {};
        const hiddenSet = new Set(
          Array.isArray(rawHidden) ? rawHidden : Object.keys(rawHidden),
        );
        const names =
          meta.names && Object.keys(meta.names).length
            ? meta.names
            : (c && c.names) || {};
        const countries =
          meta.countries && Object.keys(meta.countries).length
            ? meta.countries
            : (c && c.countries) || {};
        const protocols =
          meta.protocols && Object.keys(meta.protocols).length
            ? meta.protocols
            : (c && (c.protocols || c.types)) || {};
        const transports =
          meta.transports && Object.keys(meta.transports).length
            ? meta.transports
            : (c && c.transports) || {};
        const securities =
          meta.securities && Object.keys(meta.securities).length
            ? meta.securities
            : (c && c.securities) || {};
        const ports =
          meta.ports && Object.keys(meta.ports).length
            ? meta.ports
            : (c && c.ports) || {};
        const prefixes =
          meta.prefixes && Object.keys(meta.prefixes).length
            ? meta.prefixes
            : (c && c.prefixes) || {};
        const links =
          meta.links && Object.keys(meta.links).length
            ? meta.links
            : (c && (c.outboundLinks || c.links)) || {};

        Object.entries(names).forEach(([tag, rawName]) => {
          if (groups[tag] || pgroups[tag] || hiddenSet.has(tag)) return;
          if (
            tag === 'direct-out' ||
            tag === 'block-out' ||
            tag.endsWith('-urltest-out') ||
            tag.endsWith('-priority-out') ||
            tag.startsWith('bal-') ||
            tag.startsWith('lvl-')
          )
            return;
          let pfx = String(prefixes[tag] || '').trim();
          const rawStr = String(rawName || '').trim();
          if (!pfx && rawStr) {
            for (let i = 0; i < knownPrefixes.length; i++) {
              const kp = knownPrefixes[i];
              if (
                rawStr.startsWith(`${kp}: `) ||
                rawStr.startsWith(`[${kp}] `) ||
                rawStr.startsWith(`${kp} `)
              ) {
                pfx = kp;
                break;
              }
            }
          }
          const name = poolServerName(rawStr, pfx);
          if (!name) return;
          const proto = String(protocols[tag] || '').toLowerCase();
          if (
            proto === 'urltest' ||
            proto === 'selector' ||
            proto === 'direct' ||
            proto === 'dpi'
          )
            return;
          const trans = String(transports[tag] || '').toLowerCase();
          const sec = String(securities[tag] || '').toLowerCase();
          const port = String(ports[tag] || '');
          const link = String(links[tag] || '').trim();
          const country = String(countries[tag] || '')
            .trim()
            .toUpperCase();
          upsertServer(name, {
            proto,
            trans,
            sec,
            port,
            prefix: pfx,
            link,
            country,
            sourceId: String(
              (meta.source_ids && meta.source_ids[tag]) ||
                (c && c.source_ids && c.source_ids[tag]) ||
                '',
            ).trim(),
            fromSectionCache: true,
          });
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

      const servers = Array.from(serverMap.values())
        .map((s) => ({
          ...s,
          sourceIds: Array.from(s.sourceIds),
        }))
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

      const prefixes = Array.from(prefixSet).filter(Boolean);
      return { servers, countries, prefixes };
    },
  );
}

function portMatchesSpec(portStr, specList) {
  const p = Number(portStr);
  if (!portStr || !Number.isFinite(p)) return false;
  return specList.some((spec) => {
    const s = String(spec || '').trim();
    if (!s) return false;
    const rangeMatch = s.match(/^(\d+)\s*-\s*(\d+)$/);
    if (rangeMatch) {
      const lo = Number(rangeMatch[1]);
      const hi = Number(rangeMatch[2]);
      return p >= Math.min(lo, hi) && p <= Math.max(lo, hi);
    }
    return Number(s) === p;
  });
}

function filterPoolServersForGroup(poolServers, grp) {
  const list = Array.isArray(poolServers) ? poolServers : [];
  if (!grp) return list;
  const mode = String(grp.filter_mode || 'mixed').toLowerCase();
  const srcRefs = asArray(grp.source_refs);

  const incPfx = asArray(grp.include_prefixes).map((s) => s.toLowerCase());
  const excPfx = asArray(grp.exclude_prefixes).map((s) => s.toLowerCase());
  const incCountries = asArray(grp.include_countries).map((s) =>
    s.toUpperCase(),
  );
  const excCountries = asArray(grp.exclude_countries).map((s) =>
    s.toUpperCase(),
  );
  const incNameSets = buildPoolServerFilterSets(grp.include_outbounds);
  const excNameSets = buildPoolServerFilterSets(grp.exclude_outbounds);
  const incRx = asArray(grp.include_regex)
    .map((r) => {
      try {
        return new RegExp(r, 'i');
      } catch (_e) {
        return null;
      }
    })
    .filter(Boolean);
  const excRx = asArray(grp.exclude_regex)
    .map((r) => {
      try {
        return new RegExp(r, 'i');
      } catch (_e) {
        return null;
      }
    })
    .filter(Boolean);
  const incProto = asArray(grp.include_protocols).map((s) => s.toLowerCase());
  const excProto = asArray(grp.exclude_protocols).map((s) => s.toLowerCase());
  const incTrans = asArray(grp.include_transports).map((s) => s.toLowerCase());
  const excTrans = asArray(grp.exclude_transports).map((s) => s.toLowerCase());
  const incSec = asArray(grp.include_securities).map((s) => s.toLowerCase());
  const excSec = asArray(grp.exclude_securities).map((s) => s.toLowerCase());
  const incPorts = asArray(grp.include_ports);
  const excPorts = asArray(grp.exclude_ports);

  return list.filter((srv) => {
    if (
      srcRefs.length &&
      Array.isArray(srv.sourceIds) &&
      srv.sourceIds.length > 0 &&
      !srv.sourceIds.some((id) => srcRefs.includes(id))
    ) {
      return false;
    }
    if (mode === 'disabled') return true;

    const name = String(srv.value || '');
    const rawName = String(srv.rawName || name);
    const pfx = String(srv.prefix || '').toLowerCase();
    const cc = String(srv.country || extractFlagCountryIso(name)).toUpperCase();
    const proto = String(srv.proto || '').toLowerCase();
    const trans = String(srv.trans || '').toLowerCase();
    const sec = String(srv.sec || '').toLowerCase();
    const port = String(srv.port || '');

    if (mode === 'include' || mode === 'mixed') {
      if (incPfx.length && !incPfx.includes(pfx)) return false;
      if (incCountries.length && !incCountries.includes(cc)) return false;
      if (
        incNameSets.rawSet.size &&
        !poolServerMatchesFilterSets(incNameSets, [name, rawName])
      )
        return false;
      if (
        incRx.length &&
        !incRx.some((rx) => rx.test(name) || rx.test(rawName))
      )
        return false;
      if (incProto.length && !incProto.includes(proto)) return false;
      if (incTrans.length && !incTrans.includes(trans)) return false;
      if (incSec.length && !incSec.includes(sec)) return false;
      if (incPorts.length && !portMatchesSpec(port, incPorts)) return false;
    }

    if (mode === 'exclude' || mode === 'mixed') {
      if (excPfx.length && pfx && excPfx.includes(pfx)) return false;
      if (excCountries.length && cc && excCountries.includes(cc)) return false;
      if (poolServerMatchesFilterSets(excNameSets, [name, rawName]))
        return false;
      if (excRx.length && excRx.some((rx) => rx.test(name) || rx.test(rawName)))
        return false;
      if (excProto.length && proto && excProto.includes(proto)) return false;
      if (excTrans.length && trans && excTrans.includes(trans)) return false;
      if (excSec.length && sec && excSec.includes(sec)) return false;
      if (excPorts.length && portMatchesSpec(port, excPorts)) return false;
    }

    return true;
  });
}

function createChipToggleBar(inputEl, choices, isUpper) {
  const bar = E('div', {
    style: 'display: flex; flex-wrap: wrap; gap: 4px; margin-top: 6px;',
  });
  const render = () => {
    bar.innerHTML = '';
    const current = new Set(
      asArray(inputEl.value).map((v) => (isUpper ? v.toUpperCase() : v)),
    );
    choices.forEach((ch) => {
      const val = typeof ch === 'string' ? ch : ch.value;
      const lbl = typeof ch === 'string' ? ch : ch.label;
      const norm = isUpper ? val.toUpperCase() : val;
      const active = current.has(norm);
      bar.appendChild(
        E(
          'button',
          {
            type: 'button',
            class: 'btn cbi-button',
            style: `padding: 2px 8px; font-size: 11px; line-height: 1.4; border-radius: 999px; ${
              active
                ? 'background: rgba(10, 132, 255, 0.22); border-color: #0a84ff; font-weight: 600;'
                : 'opacity: 0.78;'
            }`,
            click: () => {
              const list = asArray(inputEl.value);
              const idx = list.findIndex(
                (x) => (isUpper ? x.toUpperCase() : x) === norm,
              );
              if (idx >= 0) list.splice(idx, 1);
              else list.push(norm);
              inputEl.value = list.join(', ');
              inputEl.dispatchEvent(new Event('input'));
              render();
            },
          },
          lbl,
        ),
      );
    });
  };
  inputEl.addEventListener('input', render);
  render();
  return { bar, render };
}

function createServerChecklistPicker(inputEl) {
  const BATCH_SIZE = 120;
  const SELECT_VISIBLE_LIMIT = 300;
  const container = E('div', {
    style: 'margin-top: 6px; min-width: 0; max-width: 100%;',
  });
  const summaryBar = E('div', {
    style:
      'display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 6px; margin-bottom: 6px;',
  });
  const selectedChipsBox = E('div', {
    class: 'tachyon-ms__chips',
    style: 'margin-bottom: 6px;',
  });
  const drawerWrap = E('div', {
    style:
      'border: 1px solid var(--border-strong, rgba(128,128,128,0.28)); border-radius: var(--r-btn, 8px); padding: 8px; background: var(--surface, rgba(128, 128, 128, 0.06));',
  });
  const searchRow = E('div', {
    style:
      'display: flex; align-items: center; gap: 6px; flex-wrap: wrap; margin-bottom: 6px;',
  });
  const searchInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    placeholder: _tr('Поиск серверов в пуле...', 'Search servers in pool...'),
    style: 'flex: 1; min-width: 160px; font-size: 12px; margin: 0;',
  });
  const searchClearBtn = E(
    'button',
    {
      type: 'button',
      class: 'btn cbi-button',
      title: _tr('Очистить поиск', 'Clear search'),
      style:
        'padding: 2px 8px; font-size: 12px; line-height: 1.4; display: none;',
    },
    '×',
  );
  const statsLabel = E(
    'span',
    {
      style:
        'font-size: 11px; font-variant-numeric: tabular-nums; color: var(--text2, #888); white-space: nowrap;',
    },
    '0 / 0',
  );
  const listBox = E('div', {
    class: 'tachyon-ms__list',
    style:
      'max-height: 240px; min-width: 0; max-width: 100%; box-sizing: border-box; overflow-x: hidden; overflow-y: auto; display: flex; flex-direction: column; gap: 3px;',
  });

  let allServers = [];
  let lastPoolCount = 0;
  let isListOpen = true;
  let visibleLimit = BATCH_SIZE;
  let lastFiltered = [];

  const updatePickerStats = (renderedCount, filteredCount, totalCount) => {
    const q = searchInput.value.trim();
    if (q) {
      statsLabel.textContent = `${filteredCount} / ${totalCount}`;
    } else if (renderedCount < filteredCount) {
      statsLabel.textContent = `${renderedCount} / ${filteredCount}`;
    } else {
      statsLabel.textContent = `${filteredCount}`;
    }
  };

  const setSelectedValues = (arr) => {
    inputEl.value = arr.join(', ');
    inputEl.dispatchEvent(new Event('input'));
  };

  const getMergedServers = () => {
    const selectedList = serverNameList(inputEl.value);
    const knownMap = new Map();
    allServers.forEach((s) => knownMap.set(s.value, s));
    const merged = [...allServers];
    selectedList.forEach((name) => {
      if (!knownMap.has(name)) {
        merged.unshift({
          value: name,
          label: name,
          proto: '',
          trans: '',
          isCustom: true,
        });
      }
    });
    return merged;
  };

  const buildServerRow = (srv, selected) => {
    const active = selected.has(srv.value);
    const cb = E('input', {
      type: 'checkbox',
      class: 'tachyon-ms__checkbox',
      'data-srv-value': srv.mapKey || srv.value,
      style: 'margin: 0; cursor: pointer; flex-shrink: 0;',
    });
    cb.checked = active;

    const protoBadge =
      srv.proto || srv.trans
        ? E(
            'span',
            { class: 'tachyon-ms__option-badge' },
            [srv.proto, srv.trans]
              .filter(Boolean)
              .map((x) => String(x).toUpperCase())
              .filter((v, i, a) => a.indexOf(v) === i)
              .join('+'),
          )
        : null;

    const pfxBadge = srv.prefix
      ? E(
          'span',
          {
            class: 'tachyon-ms__option-badge',
            style:
              'color: var(--accent, #0a84ff); border-color: color-mix(in srgb, var(--accent, #0a84ff) 35%, transparent);',
          },
          srv.prefix,
        )
      : null;

    const toggleSrv = (ev) => {
      if (ev) ev.stopPropagation();
      const cur = serverNameList(inputEl.value);
      const idx = cur.indexOf(srv.value);
      if (idx >= 0) cur.splice(idx, 1);
      else cur.push(srv.value);
      setSelectedValues(cur);
      renderList();
    };

    cb.addEventListener('click', toggleSrv);

    return E(
      'div',
      {
        class: `tachyon-ms__option${active ? ' is-selected' : ''}`,
        style: 'justify-content: space-between;',
        click: toggleSrv,
      },
      [
        E(
          'div',
          {
            style:
              'display: flex; align-items: center; gap: 8px; min-width: 0; flex: 1;',
          },
          [
            cb,
            E(
              'span',
              {
                class: 'tachyon-ms__option-label',
                style:
                  'font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;',
              },
              srv.mapKey || srv.value,
            ),
          ],
        ),
        E(
          'div',
          {
            style:
              'display: flex; align-items: center; gap: 4px; flex-shrink: 0;',
          },
          [pfxBadge, protoBadge].filter(Boolean),
        ),
      ],
    );
  };

  const appendMoreFooter = (filtered, renderedCount, selected) => {
    const existingMore = listBox.querySelector('.tachyon-ms__more-wrap');
    if (existingMore && existingMore.parentNode === listBox) {
      listBox.removeChild(existingMore);
    }
    if (renderedCount >= filtered.length) return;
    const remaining = filtered.length - renderedCount;
    const nextStep = Math.min(BATCH_SIZE, remaining);
    const moreBtn = E(
      'button',
      {
        type: 'button',
        class: 'tachyon-ms__more-btn',
        click: () => {
          const prevEnd = Math.min(lastFiltered.length, visibleLimit);
          visibleLimit += BATCH_SIZE;
          const nextEnd = Math.min(lastFiltered.length, visibleLimit);
          const curSelected = new Set(serverNameList(inputEl.value));
          const oldMore = listBox.querySelector('.tachyon-ms__more-wrap');
          if (oldMore && oldMore.parentNode === listBox) {
            listBox.removeChild(oldMore);
          }
          const frag = document.createDocumentFragment();
          for (let i = prevEnd; i < nextEnd; i += 1) {
            frag.appendChild(buildServerRow(lastFiltered[i], curSelected));
          }
          listBox.appendChild(frag);
          appendMoreFooter(lastFiltered, nextEnd, curSelected);
          updatePickerStats(nextEnd, lastFiltered.length, lastPoolCount);
        },
      },
      `${_tr('Показать ещё', 'Show more')} ${nextStep} (${_tr('осталось', 'remaining')}: ${remaining})`,
    );
    listBox.appendChild(
      E('div', { class: 'tachyon-ms__more-wrap' }, [moreBtn]),
    );
  };

  const selectFilteredBtn = E(
    'button',
    {
      type: 'button',
      class: 'btn cbi-button',
      style: 'padding: 2px 8px; font-size: 11px; line-height: 1.4;',
      click: () => {
        const q = searchInput.value.trim().toLowerCase();
        const merged = getMergedServers();
        lastPoolCount = merged.length;
        const filtered = q
          ? merged.filter(
              (s) =>
                s.label.toLowerCase().includes(q) ||
                s.value.toLowerCase().includes(q),
            )
          : merged;
        const cur = new Set(serverNameList(inputEl.value));
        filtered.forEach((s) => cur.add(s.value));
        setSelectedValues(Array.from(cur));
        renderList();
      },
    },
    _('Select matching'),
  );

  const renderList = () => {
    const selectedArr = serverNameList(inputEl.value);
    const selected = new Set(selectedArr);
    const merged = getMergedServers();
    lastPoolCount = merged.length;

    summaryBar.innerHTML = '';
    const countBadge = E(
      'span',
      {
        style: `font-size: 12px; font-weight: 600; font-variant-numeric: tabular-nums; padding: 2px 8px; border-radius: 6px; ${
          selected.size > 0
            ? 'background: color-mix(in srgb, var(--accent, #0a84ff) 14%, transparent); color: var(--accent, #0a84ff); border: 1px solid color-mix(in srgb, var(--accent, #0a84ff) 32%, transparent);'
            : 'color: var(--text2, #888);'
        }`,
      },
      selected.size > 0
        ? `${_('Selected servers')}: ${selected.size} / ${merged.length || selected.size}`
        : `${_('Selected servers')}: 0 (${_('Pool')}: ${merged.length})`,
    );

    const rightBtns = E('div', { style: 'display: flex; gap: 6px;' });
    if (selected.size > 0) {
      rightBtns.appendChild(
        E(
          'button',
          {
            type: 'button',
            class: 'btn cbi-button',
            style: 'padding: 2px 8px; font-size: 11px; line-height: 1.4;',
            click: () => {
              setSelectedValues([]);
              renderList();
            },
          },
          _('Clear all'),
        ),
      );
    }
    rightBtns.appendChild(
      E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button',
          style: 'padding: 2px 8px; font-size: 11px; line-height: 1.4;',
          click: () => {
            isListOpen = !isListOpen;
            drawerWrap.style.display = isListOpen ? '' : 'none';
            renderList();
          },
        },
        isListOpen
          ? `${_('Hide server list')} (${merged.length})`
          : `${_('Choose from server list')} (${merged.length})`,
      ),
    );
    summaryBar.appendChild(countBadge);
    summaryBar.appendChild(rightBtns);

    selectedChipsBox.innerHTML = '';
    if (selectedArr.length > 0) {
      selectedChipsBox.style.display = 'flex';
      const chipFrag = document.createDocumentFragment();
      selectedArr.forEach((name) => {
        const rmBtn = E(
          'button',
          {
            type: 'button',
            class: 'tachyon-ms__chip-remove',
            title: _('Click to remove server from selection'),
            click: () => {
              const next = serverNameList(inputEl.value).filter(
                (x) => x !== name,
              );
              setSelectedValues(next);
              renderList();
            },
          },
          '×',
        );
        chipFrag.appendChild(
          E('span', { class: 'tachyon-ms__chip' }, [
            E('span', { class: 'tachyon-ms__chip-label' }, name),
            rmBtn,
          ]),
        );
      });
      selectedChipsBox.appendChild(chipFrag);
    } else {
      selectedChipsBox.style.display = 'none';
    }

    const prevScrollTop = listBox.scrollTop || 0;
    const activeEl =
      typeof document !== 'undefined' ? document.activeElement : null;
    const focusedSrvValue =
      activeEl &&
      typeof listBox.contains === 'function' &&
      listBox.contains(activeEl) &&
      typeof activeEl.getAttribute === 'function'
        ? activeEl.getAttribute('data-srv-value')
        : null;

    listBox.innerHTML = '';
    if (!merged.length) {
      statsLabel.textContent = '0 / 0';
      selectFilteredBtn.style.display = 'none';
      listBox.appendChild(
        E(
          'span',
          { style: 'font-size: 11px; opacity: 0.65; padding: 4px;' },
          _(
            'No cached servers found yet — enter server names above or update subscriptions.',
          ),
        ),
      );
      return;
    }

    const q = searchInput.value.trim().toLowerCase();
    searchClearBtn.style.display = q ? '' : 'none';
    const filtered = q
      ? merged.filter(
          (s) =>
            s.label.toLowerCase().includes(q) ||
            s.value.toLowerCase().includes(q),
        )
      : merged;
    lastFiltered = filtered;

    const showSelectVisible =
      Boolean(q) || filtered.length <= SELECT_VISIBLE_LIMIT;
    selectFilteredBtn.style.display = showSelectVisible ? '' : 'none';
    selectFilteredBtn.disabled = filtered.length === 0;

    const sliceEnd = Math.min(filtered.length, visibleLimit);
    updatePickerStats(sliceEnd, filtered.length, merged.length);

    if (!filtered.length) {
      listBox.appendChild(
        E(
          'div',
          { class: 'tachyon-ms__empty' },
          _tr('Ничего не найдено', 'No matches found'),
        ),
      );
      return;
    }

    const frag = document.createDocumentFragment();
    for (let i = 0; i < sliceEnd; i += 1) {
      frag.appendChild(buildServerRow(filtered[i], selected));
    }
    listBox.appendChild(frag);
    appendMoreFooter(filtered, sliceEnd, selected);
    listBox.scrollTop = prevScrollTop;
    if (focusedSrvValue && typeof listBox.querySelectorAll === 'function') {
      const candidates = listBox.querySelectorAll('[data-srv-value]');
      for (let i = 0; i < candidates.length; i += 1) {
        if (
          candidates[i].getAttribute &&
          candidates[i].getAttribute('data-srv-value') === focusedSrvValue
        ) {
          try {
            candidates[i].focus({ preventScroll: true });
          } catch (_e) {
            if (typeof candidates[i].focus === 'function') {
              candidates[i].focus();
            }
          }
          break;
        }
      }
    }
  };

  searchClearBtn.addEventListener('click', () => {
    searchInput.value = '';
    visibleLimit = BATCH_SIZE;
    renderList();
    searchInput.focus();
  });

  listBox.addEventListener('scroll', () => {
    if (visibleLimit >= lastFiltered.length) return;
    if (listBox.scrollTop + listBox.clientHeight >= listBox.scrollHeight - 48) {
      const prevEnd = Math.min(lastFiltered.length, visibleLimit);
      visibleLimit += BATCH_SIZE;
      const nextEnd = Math.min(lastFiltered.length, visibleLimit);
      const selected = new Set(serverNameList(inputEl.value));
      const oldMore = listBox.querySelector('.tachyon-ms__more-wrap');
      if (oldMore && oldMore.parentNode === listBox) {
        listBox.removeChild(oldMore);
      }
      const frag = document.createDocumentFragment();
      for (let i = prevEnd; i < nextEnd; i += 1) {
        frag.appendChild(buildServerRow(lastFiltered[i], selected));
      }
      listBox.appendChild(frag);
      appendMoreFooter(lastFiltered, nextEnd, selected);
      updatePickerStats(nextEnd, lastFiltered.length, lastPoolCount);
    }
  });

  searchInput.addEventListener('input', () => {
    visibleLimit = BATCH_SIZE;
    renderList();
  });
  inputEl.addEventListener('input', renderList);
  searchRow.appendChild(searchInput);
  searchRow.appendChild(searchClearBtn);
  searchRow.appendChild(statsLabel);
  searchRow.appendChild(selectFilteredBtn);
  drawerWrap.appendChild(searchRow);
  drawerWrap.appendChild(listBox);

  container.appendChild(summaryBar);
  container.appendChild(selectedChipsBox);
  container.appendChild(drawerWrap);
  renderList();

  return {
    node: container,
    setServers(servers) {
      allServers = servers || [];
      renderList();
    },
  };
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

function asRawList(val) {
  if (!val) return [];
  if (Array.isArray(val))
    return val.map((v) => String(v).trim()).filter(Boolean);
  const s = String(val).trim();
  return s ? [s] : [];
}

function updateEntityListRef(entityType, refKey, targetId, selectedIds) {
  const want = new Set(asArray(selectedIds));
  (uci.sections(UCI_PACKAGE, entityType) || []).forEach((s) => {
    const sid = s['.name'];
    if (!sid) return;
    const current = asArray(s[refKey]);
    const has = current.includes(targetId);
    if (want.has(sid) && !has) {
      uci.set(UCI_PACKAGE, sid, refKey, [...current, targetId]);
    } else if (!want.has(sid) && has) {
      const next = current.filter((id) => id !== targetId);
      if (next.length) uci.set(UCI_PACKAGE, sid, refKey, next);
      else uci.unset(UCI_PACKAGE, sid, refKey);
    }
  });
}

function updateSectionsRef(refKey, targetId, selectedIds) {
  updateEntityListRef('section', refKey, targetId, selectedIds);
}

function updateBalancersRef(refKey, targetId, selectedIds) {
  updateEntityListRef('balancer', refKey, targetId, selectedIds);
}

function updateGroupsRef(refKey, targetId, selectedIds) {
  updateEntityListRef('outbound_group', refKey, targetId, selectedIds);
}

const amneziaPremiumLiveMetaBySection = new Map<string, any>();

function parseAmneziaPremiumMeta(raw: unknown): Record<string, any> | null {
  if (!raw) return null;
  let obj: unknown = raw;
  if (typeof raw === 'string') {
    const trimmed = raw.trim();
    if (!trimmed) return null;
    try {
      obj = JSON.parse(trimmed);
    } catch (_e) {
      return null;
    }
  }
  if (!obj || typeof obj !== 'object' || Array.isArray(obj)) {
    return null;
  }
  return obj as Record<string, any>;
}

function getAmneziaPremiumLocations(
  meta: Record<string, any> | null,
): Array<{ code: string; name: string; protocols: string[] }> {
  if (!meta) return [];
  const rawList = Array.isArray(meta.locations)
    ? meta.locations
    : Array.isArray(meta.available_countries)
      ? meta.available_countries
      : [];
  const out: Array<{ code: string; name: string; protocols: string[] }> = [];
  for (const item of rawList) {
    if (!item || typeof item !== 'object') continue;
    const code = String(item.country_code || item.code || '')
      .trim()
      .toUpperCase();
    const name = String(item.country_name || item.name || code || '').trim();
    const protocols = Array.isArray(item.protocols)
      ? item.protocols
          .map((p: unknown) => String(p || '').trim())
          .filter(Boolean)
      : [];
    if (code || name) {
      out.push({ code, name, protocols });
    }
  }
  return out;
}

function getAmneziaPremiumProtocols(
  meta: Record<string, any> | null,
): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const loc of getAmneziaPremiumLocations(meta)) {
    for (const p of loc.protocols) {
      const norm = p.toLowerCase();
      if (!seen.has(norm)) {
        seen.add(norm);
        out.push(p);
      }
    }
  }
  return out;
}

function formatAmneziaPremiumExpiry(meta: Record<string, any> | null): string {
  if (!meta) return '';
  const endDate = String(meta.end_date || '').trim();
  if (endDate) {
    const isoDay = endDate.match(/^(\d{4}-\d{2}-\d{2})/);
    return isoDay ? isoDay[1] : endDate;
  }
  const expUnix = Number(meta.expire_unix || 0);
  if (Number.isFinite(expUnix) && expUnix > 0) {
    try {
      return new Date(expUnix * 1000).toISOString().slice(0, 10);
    } catch (_e) {
      return '';
    }
  }
  return '';
}

function isAmneziaPremiumExpired(meta: Record<string, any> | null): boolean {
  if (!meta) return false;
  if (meta.expired === true || meta.is_expired === true) return true;
  const status = String(meta.subscription_status || '')
    .trim()
    .toLowerCase();
  if (status === 'expired' || status === 'inactive') return true;
  const expUnix = Number(meta.expire_unix || 0);
  return Number.isFinite(expUnix) && expUnix > 0 && expUnix * 1000 < Date.now();
}

function formatAmneziaPremiumTimestamp(unixSec: unknown): string {
  const n = Number(unixSec || 0);
  if (!Number.isFinite(n) || n <= 0) return '';
  try {
    return new Date(n * 1000).toLocaleString();
  } catch (_e) {
    return '';
  }
}

function getEffectiveAmneziaPremiumMeta(
  sectionId: string,
): Record<string, any> | null {
  return (
    amneziaPremiumLiveMetaBySection.get(sectionId) ||
    parseAmneziaPremiumMeta(
      uci.get(UCI_PACKAGE, sectionId, 'amnezia_premium_meta'),
    )
  );
}

function buildAmneziaPremiumSummaryBadgesHtml(sectionId: string): string {
  const text = summarizeOutboundSource(sectionId);
  const meta = getEffectiveAmneziaPremiumMeta(sectionId);
  if (!meta) {
    return `<span style="display:inline-block;max-width:340px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;vertical-align:bottom;" title="${escapeHtml(text)}">${escapeHtml(text)}</span>`;
  }
  const badges: string[] = [];
  const status = String(meta.subscription_status || '').trim();
  const expired = isAmneziaPremiumExpired(meta);
  if (status || expired) {
    const label = expired ? _tr('Истекла', 'Expired') : status;
    const bg = expired ? 'rgba(220,38,38,0.12)' : 'rgba(22,163,74,0.12)';
    const fg = expired ? '#dc2626' : '#16a34a';
    const bd = expired ? 'rgba(220,38,38,0.32)' : 'rgba(22,163,74,0.32)';
    badges.push(
      `<span style="display:inline-block;padding:1px 6px;border-radius:4px;font-size:11px;font-weight:600;background:${bg};color:${fg};border:1px solid ${bd};">${escapeHtml(label)}</span>`,
    );
  }
  const exp = formatAmneziaPremiumExpiry(meta);
  if (exp) {
    badges.push(
      `<span style="display:inline-block;padding:1px 6px;border-radius:4px;font-size:11px;background:rgba(100,116,139,0.12);border:1px solid rgba(100,116,139,0.28);">${escapeHtml(_tr('до', 'until') + ' ' + exp)}</span>`,
    );
  }
  if (
    typeof meta.active_device_count === 'number' &&
    typeof meta.max_device_count === 'number'
  ) {
    badges.push(
      `<span style="display:inline-block;padding:1px 6px;border-radius:4px;font-size:11px;background:rgba(37,99,235,0.1);color:#2563eb;border:1px solid rgba(37,99,235,0.28);">${meta.active_device_count}/${meta.max_device_count} ${escapeHtml(_tr('устр.', 'devices'))}</span>`,
    );
  }
  const locs = getAmneziaPremiumLocations(meta);
  if (locs.length > 0) {
    const locPreview = locs
      .slice(0, 4)
      .map((l) => {
        const tag = l.code || l.name;
        return l.protocols.length ? `${tag}(${l.protocols.join('/')})` : tag;
      })
      .join(', ');
    const more = locs.length > 4 ? ` +${locs.length - 4}` : '';
    const fullLocs = locs
      .map((l) => {
        const label =
          l.code && l.name && l.code !== l.name
            ? `${l.code} - ${l.name}`
            : l.name || l.code;
        return l.protocols.length
          ? `${label} [${l.protocols.join(', ')}]`
          : label;
      })
      .join('\n');
    badges.push(
      `<span style="display:inline-block;padding:1px 6px;border-radius:4px;font-size:11px;background:rgba(124,58,237,0.12);color:#7c3aed;border:1px solid rgba(124,58,237,0.28);" title="${escapeHtml(fullLocs)}">${escapeHtml(locPreview + more)}</span>`,
    );
  }
  const lastErr = String(meta.last_error || '').trim();
  if (lastErr) {
    badges.push(
      `<span style="display:inline-block;padding:1px 6px;border-radius:4px;font-size:11px;background:rgba(220,38,38,0.12);color:#dc2626;border:1px solid rgba(220,38,38,0.32);" title="${escapeHtml(lastErr)}">${escapeHtml(_tr('Ошибка', 'Error') + ': ' + shortenMiddle(lastErr, 30))}</span>`,
    );
  }
  return `<div style="display:flex;flex-direction:column;gap:4px;"><span style="display:inline-block;max-width:340px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;" title="${escapeHtml(text)}">${escapeHtml(text)}</span>${badges.length ? `<div style="display:flex;flex-wrap:wrap;gap:4px;">${badges.join('')}</div>` : ''}</div>`;
}

function shortenMiddle(str, maxLen) {
  const s = String(str || '').trim();
  if (s.length <= maxLen) return s;
  const head = Math.max(16, Math.floor(maxLen * 0.72));
  const tail = Math.max(6, maxLen - head - 1);
  return `${s.slice(0, head)}…${s.slice(-tail)}`;
}

function summarizeOutboundSource(sectionId) {
  const stype = (
    uci.get(UCI_PACKAGE, sectionId, 'source_type') || 'subscription'
  ).toLowerCase();
  const prefix = uci.get(UCI_PACKAGE, sectionId, 'node_prefix') || '';
  const prefixTag = prefix ? ` [${_('Prefix')}: ${prefix}]` : '';

  if (stype === 'subscription') {
    const subUrls = asArray(
      uci.get(UCI_PACKAGE, sectionId, 'subscription_urls'),
    );
    const url = uci.get(UCI_PACKAGE, sectionId, 'url') || subUrls[0] || '';
    const shortUrl = url ? shortenMiddle(url, 48) : _('Not set');
    const extraCount = subUrls.length > 1 ? ` (+${subUrls.length - 1})` : '';
    return `${_('Subscription')}: ${shortUrl}${extraCount}${prefixTag}`;
  }
  if (stype === 'proxy_links' || stype === 'links') {
    const links = asArray(
      uci.get(UCI_PACKAGE, sectionId, 'proxy_links') ||
        uci.get(UCI_PACKAGE, sectionId, 'selector_proxy_links'),
    );
    return `${_('Proxy Links')}: ${links.length}${prefixTag}`;
  }
  if (stype === 'amnezia_config') {
    const cfgs = asRawList(
      uci.get(UCI_PACKAGE, sectionId, 'amnezia_configs') ||
        uci.get(UCI_PACKAGE, sectionId, 'selector_amnezia_configs'),
    );
    return `Amnezia: ${cfgs.length || 1}${prefixTag}`;
  }
  if (stype === 'amnezia_premium') {
    const proto =
      String(
        uci.get(UCI_PACKAGE, sectionId, 'amnezia_premium_protocol') || 'auto',
      ).trim() || 'auto';
    const meta = getEffectiveAmneziaPremiumMeta(sectionId);
    const key = String(
      uci.get(UCI_PACKAGE, sectionId, 'amnezia_premium_key') || '',
    ).trim();
    const parts: string[] = [proto];
    if (meta) {
      if (meta.subscription_status) {
        parts.push(
          isAmneziaPremiumExpired(meta)
            ? _tr('истекла', 'expired')
            : String(meta.subscription_status),
        );
      }
      const exp = formatAmneziaPremiumExpiry(meta);
      if (exp) {
        parts.push(`${_tr('до', 'until')} ${exp}`);
      }
      if (
        typeof meta.active_device_count === 'number' &&
        typeof meta.max_device_count === 'number'
      ) {
        parts.push(
          `${meta.active_device_count}/${meta.max_device_count} ${_tr('устр.', 'devices')}`,
        );
      }
      const locs = getAmneziaPremiumLocations(meta);
      if (locs.length > 0) {
        parts.push(`${locs.length} ${_tr('лок.', 'loc.')}`);
      }
      if (meta.last_error) {
        parts.push(
          `${_tr('ошибка', 'error')}: ${shortenMiddle(String(meta.last_error), 28)}`,
        );
      }
    } else if (!key) {
      parts.push(_('Not set'));
    } else {
      parts.push(_tr('Ожидает синхронизации', 'Pending sync'));
    }
    return `Amnezia Premium (${parts.join(' · ')})${prefixTag}`;
  }
  if (stype === 'awg') {
    const srv =
      uci.get(UCI_PACKAGE, sectionId, 'awg_server_address') ||
      uci.get(UCI_PACKAGE, sectionId, 'server') ||
      '';
    const port =
      uci.get(UCI_PACKAGE, sectionId, 'awg_server_port') ||
      uci.get(UCI_PACKAGE, sectionId, 'server_port') ||
      '51820';
    return `AmneziaWG: ${srv ? `${srv}:${port}` : _('Configured')}${prefixTag}`;
  }
  if (stype === 'warp_auto') {
    const proto = String(
      uci.get(UCI_PACKAGE, sectionId, 'warp_auto_protocol') || 'auto',
    );
    const cnt = String(
      uci.get(UCI_PACKAGE, sectionId, 'warp_auto_count') || '3',
    );
    const rawIntv = uci.get(UCI_PACKAGE, sectionId, 'warp_auto_interval_mins');
    const intv =
      rawIntv === null || rawIntv === undefined || String(rawIntv).trim() === ''
        ? '360'
        : String(rawIntv).trim();
    const checks: string[] = [];
    const svcList =
      typeof main.parseServiceCsv === 'function'
        ? main.parseServiceCsv(
            uci.get(UCI_PACKAGE, sectionId, 'warp_auto_services'),
          )
        : [];
    const matchMode = String(
      uci.get(UCI_PACKAGE, sectionId, 'warp_auto_match_mode') || 'and',
    ).toUpperCase();
    if (svcList.length) checks.push(`${svcList.join('+')}[${matchMode}]`);
    if (uci.get(UCI_PACKAGE, sectionId, 'warp_auto_check_youtube') === '1')
      checks.push('YT');
    if (uci.get(UCI_PACKAGE, sectionId, 'warp_auto_check_discord') === '1')
      checks.push('DC');
    if (uci.get(UCI_PACKAGE, sectionId, 'warp_auto_check_telegram') === '1')
      checks.push('TG');
    const chkSuffix = checks.length ? ` · ${checks.join('+')}` : '';
    return `WARP Auto (${proto} · ${cnt} ${cnt === '1' ? 'slot' : 'slots'} · ${intv === '0' ? 'manual' : intv + 'm'}${chkSuffix})${prefixTag}`;
  }
  if (stype === 'fptn') {
    const tok = uci.get(UCI_PACKAGE, sectionId, 'access_token') || '';
    return `FPTN: ${tok ? tok.slice(0, 22) + '…' : _('Not set')}${prefixTag}`;
  }
  if (stype === 'tor') {
    const port = uci.get(UCI_PACKAGE, sectionId, 'tor_socks_port') || '9050';
    const host =
      String(uci.get(UCI_PACKAGE, sectionId, 'server') || '').trim() ||
      '127.0.0.1';
    return `Tor SOCKS5 (${host}:${port})${prefixTag}`;
  }
  if (stype === 'tailscale') {
    const hostname = String(
      uci.get(UCI_PACKAGE, sectionId, 'tailscale_hostname') || '',
    ).trim();
    const controlUrl = String(
      uci.get(UCI_PACKAGE, sectionId, 'tailscale_control_url') || '',
    ).trim();
    const hostPart = controlUrl
      ? controlUrl.replace(/^https?:\/\//i, '').replace(/\/+$/, '')
      : '';
    const detail =
      hostname &&
      hostPart &&
      controlUrl !== 'https://controlplane.tailscale.com'
        ? `${hostname} @ ${hostPart}`
        : hostname || hostPart || _('Tailscale');
    return `Tailscale Mesh (${detail})${prefixTag}`;
  }
  if (stype === 'interface') {
    const iface =
      uci.get(UCI_PACKAGE, sectionId, 'interface_name') ||
      uci.get(UCI_PACKAGE, sectionId, 'interface') ||
      '';
    return `${_('Network Interface')}: ${iface || _('Not set')}${prefixTag}`;
  }
  if (
    stype === 'outbound_json' ||
    stype === 'json' ||
    stype === 'custom_json'
  ) {
    const jsons = asRawList(uci.get(UCI_PACKAGE, sectionId, 'outbound_jsons'));
    const legacyJson = String(
      uci.get(UCI_PACKAGE, sectionId, 'custom_json') ||
        uci.get(UCI_PACKAGE, sectionId, 'outbound_json') ||
        '',
    ).trim();
    const count = jsons.length || (legacyJson ? 1 : 0);
    return `${_('JSON Outbounds')}: ${count || 1}${prefixTag}`;
  }
  if (stype === 'desync') {
    const preset = uci.get(UCI_PACKAGE, sectionId, 'desync_preset') || 'auto';
    const fooling = uci.get(UCI_PACKAGE, sectionId, 'desync_fooling') || '';
    const labelMap: Record<string, string> = {
      auto: 'Adaptive 2.0',
      gt1: 'GT1 (UDP Gaming)',
      gt2: 'GT2 (UDP Gaming)',
      gt3: 'GT3 (UDP Gaming)',
      gt4: 'GT4 (UDP Gaming)',
    };
    const label = labelMap[preset] || preset;
    return `Desync (${label}${fooling ? ', ' + fooling : ''})`;
  }
  if (stype === 'wdtt') {
    const uri = String(
      uci.get(UCI_PACKAGE, sectionId, 'warp_flow_uri') ||
        uci.get(UCI_PACKAGE, sectionId, 'csqtt_uri') ||
        '',
    ).trim();
    const srv = String(
      uci.get(UCI_PACKAGE, sectionId, 'server') ||
        uci.get(UCI_PACKAGE, sectionId, 'csqtt_server') ||
        '',
    ).trim();
    const detail = srv ? `: ${srv}` : uri ? ' (URI)' : '';
    return `WDTT${detail}${prefixTag}`;
  }
  if (stype === 'masque') {
    const mqRawList = asRawList(
      uci.get(UCI_PACKAGE, sectionId, 'masque_configs'),
    );
    if (mqRawList.length > 0) {
      const firstParsed = main.parseStoredMasqueEntry(mqRawList[0], 0);
      const firstEp = firstParsed
        ? `${firstParsed.server}:${firstParsed.server_port}`
        : '';
      const detail = firstEp
        ? ` (${firstEp}${mqRawList.length > 1 ? ', …' : ''})`
        : '';
      return `MASQUE: ${mqRawList.length}${detail}${prefixTag}`;
    }
    const srv =
      uci.get(UCI_PACKAGE, sectionId, 'server') ||
      uci.get(UCI_PACKAGE, sectionId, 'masque_server') ||
      '';
    const port =
      uci.get(UCI_PACKAGE, sectionId, 'server_port') ||
      uci.get(UCI_PACKAGE, sectionId, 'masque_server_port') ||
      uci.get(UCI_PACKAGE, sectionId, 'masque_port') ||
      '';
    const sni = String(
      uci.get(UCI_PACKAGE, sectionId, 'masque_sni') ||
        uci.get(UCI_PACKAGE, sectionId, 'sni') ||
        uci.get(UCI_PACKAGE, sectionId, 'tls_sni') ||
        '',
    ).trim();
    const vhttp = String(
      uci.get(UCI_PACKAGE, sectionId, 'masque_vhttp_mode') ||
        uci.get(UCI_PACKAGE, sectionId, 'masque_vhttp') ||
        'auto',
    ).trim();
    const ip4 = String(
      uci.get(UCI_PACKAGE, sectionId, 'masque_local_address') || '',
    ).trim();
    const ip6 = String(
      uci.get(UCI_PACKAGE, sectionId, 'masque_ipv6') || '',
    ).trim();
    const addr = srv ? `${srv}${port ? ':' + port : ''}` : _('Not set');
    const parts = [addr, `tls: ${sni || '—'}`, `vhttp: ${vhttp || 'auto'}`];
    if (ip4) parts.push(`ip: ${ip4}`);
    if (ip6) parts.push(`ipv6: ${ip6}`);
    return `MASQUE (${parts.join(' · ')})${prefixTag}`;
  }
  const srv =
    uci.get(UCI_PACKAGE, sectionId, 'server') ||
    uci.get(UCI_PACKAGE, sectionId, `${stype}_server`) ||
    '';
  const port =
    uci.get(UCI_PACKAGE, sectionId, 'server_port') ||
    uci.get(UCI_PACKAGE, sectionId, `${stype}_server_port`) ||
    uci.get(UCI_PACKAGE, sectionId, `${stype}_port`) ||
    '';
  return `${stype.toUpperCase()}${srv ? `: ${srv}${port ? ':' + port : ''}` : ''}${prefixTag}`;
}

function summarizeOutboundGroup(groupObj) {
  const parts = [];
  const srcs = asArray(groupObj.source_refs).map(
    (id) =>
      uci.get(UCI_PACKAGE, id, 'name') ||
      uci.get(UCI_PACKAGE, id, 'label') ||
      id,
  );
  parts.push(
    srcs.length
      ? `${_('Sources')}: ${srcs.join(', ')}`
      : `${_('Sources')}: ${_('All pool sources')}`,
  );
  const incPfx = asArray(groupObj.include_prefixes);
  if (incPfx.length) parts.push(`+${_('Prefix')}: ${incPfx.join(', ')}`);
  const excPfx = asArray(groupObj.exclude_prefixes);
  if (excPfx.length) parts.push(`-${_('Prefix')}: ${excPfx.join(', ')}`);
  const incC = asArray(groupObj.include_countries);
  if (incC.length)
    parts.push(`+${_('Flags')}: ${incC.join(', ').toUpperCase()}`);
  const excC = asArray(groupObj.exclude_countries);
  if (excC.length)
    parts.push(`-${_('Flags')}: ${excC.join(', ').toUpperCase()}`);
  const incSrv = serverNameList(groupObj.include_outbounds);
  if (incSrv.length) parts.push(`+${_('Servers')}: ${incSrv.length}`);
  const excSrv = serverNameList(groupObj.exclude_outbounds);
  if (excSrv.length) parts.push(`-${_('Servers')}: ${excSrv.length}`);
  const incRx = asArray(groupObj.include_regex);
  if (incRx.length) parts.push(`+${_('Regex')}: ${incRx.join(', ')}`);
  const excRx = asArray(groupObj.exclude_regex);
  if (excRx.length) parts.push(`-${_('Regex')}: ${excRx.join(', ')}`);
  const incProto = asArray(groupObj.include_protocols);
  if (incProto.length) parts.push(`+${_('Proto')}: ${incProto.join(', ')}`);
  const excProto = asArray(groupObj.exclude_protocols);
  if (excProto.length) parts.push(`-${_('Proto')}: ${excProto.join(', ')}`);
  const incTrans = asArray(groupObj.include_transports);
  if (incTrans.length) parts.push(`+${_('Transport')}: ${incTrans.join(', ')}`);
  const excTrans = asArray(groupObj.exclude_transports);
  if (excTrans.length) parts.push(`-${_('Transport')}: ${excTrans.join(', ')}`);
  const incSec = asArray(groupObj.include_securities);
  if (incSec.length) parts.push(`+${_('Security')}: ${incSec.join(', ')}`);
  const excSec = asArray(groupObj.exclude_securities);
  if (excSec.length) parts.push(`-${_('Security')}: ${excSec.join(', ')}`);
  const incPorts = asArray(groupObj.include_ports);
  if (incPorts.length) parts.push(`+${_('Ports')}: ${incPorts.join(', ')}`);
  const excPorts = asArray(groupObj.exclude_ports);
  if (excPorts.length) parts.push(`-${_('Ports')}: ${excPorts.join(', ')}`);
  return parts.join(' & ');
}

function showOutboundGroupModal(existingId, onSaved) {
  const isNew = !existingId;
  const grp = existingId ? uci.get(UCI_PACKAGE, existingId) || {} : {};

  const idInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: existingId || '',
    disabled: !isNew ? 'disabled' : null,
    placeholder: _('e.g. Unlim_RU or Fast_EU'),
    style: 'width: 100%;',
  });

  const nameInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: grp.name || existingId || '',
    placeholder: _('Display name, e.g. Unlim RU Servers'),
    style: 'width: 100%;',
  });

  const modeSelect = E(
    'select',
    { class: 'cbi-input-select', style: 'width: 100%;' },
    [
      E(
        'option',
        { value: 'mixed' },
        _('Include + Exclude (Intersection AND)'),
      ),
      E('option', { value: 'include' }, _('Include Only (Intersection AND)')),
      E('option', { value: 'exclude' }, _('Exclude Only')),
      E(
        'option',
        { value: 'disabled' },
        _('No Filter (All nodes from selected sources)'),
      ),
    ],
  );
  modeSelect.value = grp.filter_mode || 'mixed';

  const countryDetectSelect = E(
    'select',
    { class: 'cbi-input-select', style: 'width: 100%;' },
    [
      E('option', { value: 'flag_emoji' }, _('By flag emoji from name')),
      E('option', { value: 'country_is' }, _('Via country.is')),
    ],
  );
  countryDetectSelect.value = grp.detect_server_country || 'flag_emoji';

  const srcRefsInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.source_refs).join(', '),
    placeholder: _(
      'Comma-separated Outbound Source IDs (leave empty for all sources)',
    ),
    style: 'width: 100%;',
  });

  const incPfxInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.include_prefixes).join(', '),
    placeholder: _('e.g. Unlim, MainSub'),
    style: 'width: 100%;',
  });

  const excPfxInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.exclude_prefixes).join(', '),
    placeholder: _('e.g. Backup'),
    style: 'width: 100%;',
  });

  const incCountriesInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.include_countries).join(', '),
    placeholder: _('2-letter ISO codes, e.g. RU, NL, DE'),
    style: 'width: 100%;',
  });

  const excCountriesInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.exclude_countries).join(', '),
    placeholder: _('e.g. US, GB'),
    style: 'width: 100%;',
  });

  const incOutboundsInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: serverNameList(grp.include_outbounds).join(', '),
    placeholder: _(
      'Select servers below or enter comma-separated server names',
    ),
    style: 'width: 100%;',
  });

  const excOutboundsInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: serverNameList(grp.exclude_outbounds).join(', '),
    placeholder: _(
      'Select servers below or enter comma-separated server names',
    ),
    style: 'width: 100%;',
  });

  const incRegexInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.include_regex).join(', '),
    placeholder: _('e.g. torrent|gaming, VIP'),
    style: 'width: 100%;',
  });

  const excRegexInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.exclude_regex).join(', '),
    placeholder: _('e.g. \\|WL\\|, Bypass'),
    style: 'width: 100%;',
  });

  const incProtoInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.include_protocols).join(', '),
    placeholder: _('e.g. vless, hysteria2, amneziawg'),
    style: 'width: 100%;',
  });

  const excProtoInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.exclude_protocols).join(', '),
    placeholder: _('e.g. shadowsocks, socks'),
    style: 'width: 100%;',
  });

  const incTransInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.include_transports).join(', '),
    placeholder: _('e.g. tcp, ws, grpc, xhttp'),
    style: 'width: 100%;',
  });

  const excTransInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.exclude_transports).join(', '),
    placeholder: _('e.g. ws, grpc'),
    style: 'width: 100%;',
  });

  const incSecInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.include_securities).join(', '),
    placeholder: _('e.g. reality, tls, none'),
    style: 'width: 100%;',
  });

  const excSecInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.exclude_securities).join(', '),
    placeholder: _('e.g. none'),
    style: 'width: 100%;',
  });

  const incPortsInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.include_ports).join(', '),
    placeholder: _('e.g. 443, 8443, 2000-3000'),
    style: 'width: 100%;',
  });

  const excPortsInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: asArray(grp.exclude_ports).join(', '),
    placeholder: _('e.g. 80, 8080'),
    style: 'width: 100%;',
  });

  const usedSectionIds = existingId
    ? (uci.sections(UCI_PACKAGE, 'section') || [])
        .filter(
          (s) =>
            s['.name'] && asArray(s.outbound_group_refs).includes(existingId),
        )
        .map((s) => s['.name'])
    : [];

  const secRefsInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: usedSectionIds.join(', '),
    placeholder: _(
      'Optional: select routing Sections that should use this group',
    ),
    style: 'width: 100%;',
  });

  const sectionChoices = (uci.sections(UCI_PACKAGE, 'section') || [])
    .filter((s) => s['.name'])
    .map((s) => ({
      value: s['.name'],
      label: s.label || s.name || s['.name'],
    }));
  const secChips = createChipToggleBar(secRefsInput, sectionChoices, false);

  const sourceChoices = (uci.sections(UCI_PACKAGE, 'outbound_source') || [])
    .filter((s) => s['.name'])
    .map((s) => ({
      value: s['.name'],
      label: `${s.name || s.label || s['.name']}${s.node_prefix ? ' [' + s.node_prefix + ']' : ''}`,
    }));
  const srcChips = createChipToggleBar(srcRefsInput, sourceChoices, false);
  const incCountryChips = createChipToggleBar(
    incCountriesInput,
    COMMON_COUNTRIES.map(([value, label]) => ({ value, label })),
    true,
  );
  const excCountryChips = createChipToggleBar(
    excCountriesInput,
    COMMON_COUNTRIES.map(([value, label]) => ({ value, label })),
    true,
  );
  const protoChips = createChipToggleBar(
    incProtoInput,
    PROTOCOL_CHOICES.map((p) => ({ value: p, label: p.toUpperCase() })),
    false,
  );
  const excProtoChips = createChipToggleBar(
    excProtoInput,
    PROTOCOL_CHOICES.map((p) => ({ value: p, label: p.toUpperCase() })),
    false,
  );
  const incTransChips = createChipToggleBar(
    incTransInput,
    TRANSPORT_CHOICES.map((t) => ({ value: t, label: t.toUpperCase() })),
    false,
  );
  const excTransChips = createChipToggleBar(
    excTransInput,
    TRANSPORT_CHOICES.map((t) => ({ value: t, label: t.toUpperCase() })),
    false,
  );
  const incSecChips = createChipToggleBar(
    incSecInput,
    SECURITY_CHOICES.map((s) => ({ value: s, label: s.toUpperCase() })),
    false,
  );
  const excSecChips = createChipToggleBar(
    excSecInput,
    SECURITY_CHOICES.map((s) => ({ value: s, label: s.toUpperCase() })),
    false,
  );
  const incPortsChips = createChipToggleBar(
    incPortsInput,
    PORT_CHOICES.map((p) => ({ value: p, label: p })),
    false,
  );
  const excPortsChips = createChipToggleBar(
    excPortsInput,
    PORT_CHOICES.map((p) => ({ value: p, label: p })),
    false,
  );
  const incPfxWrap = E('div', {});
  const excPfxWrap = E('div', {});
  const incServerPicker = createServerChecklistPicker(incOutboundsInput);
  const excServerPicker = createServerChecklistPicker(excOutboundsInput);

  loadGlobalPoolChoices().then((pool) => {
    incServerPicker.setServers(pool.servers);
    excServerPicker.setServers(pool.servers);
    if (pool.prefixes.length) {
      incPfxWrap.appendChild(
        createChipToggleBar(incPfxInput, pool.prefixes, false).bar,
      );
      excPfxWrap.appendChild(
        createChipToggleBar(excPfxInput, pool.prefixes, false).bar,
      );
    }
  });

  const fieldRow = (label, input, hint, extraNode) =>
    E('div', { class: 'cbi-value' }, [
      E('label', { class: 'cbi-value-title' }, label),
      E(
        'div',
        { class: 'cbi-value-field', style: 'min-width: 0; max-width: 100%;' },
        [
          input,
          extraNode || '',
          hint ? E('div', { class: 'cbi-value-description' }, hint) : '',
        ],
      ),
    ]);

  ui.showModal(
    isNew
      ? _('Add Outbound Server Group')
      : `${_('Edit Outbound Group')}: ${grp.name || grp.label || existingId}`,
    [
      E('div', { class: 'cbi-section-node' }, [
        fieldRow(
          _('Group ID (UCI)'),
          idInput,
          _('Unique identifier (letters, digits, underscores).'),
        ),
        fieldRow(_('Display Name'), nameInput),
        fieldRow(
          _('Used in Sections'),
          secRefsInput,
          _(
            'Click sections below to attach this reusable server group to routing Sections.',
          ),
          secChips.bar,
        ),
        fieldRow(
          _('Source Pool References'),
          srcRefsInput,
          _(
            'Click sources below or leave empty to include all Global Outbound Sources.',
          ),
          srcChips.bar,
        ),
        fieldRow(
          _('Filter Mode'),
          modeSelect,
          _(
            'Non-empty include categories (Prefix, Country Flag, Servers, Regex, Protocol) are combined via logical AND (intersection).',
          ),
        ),
        fieldRow(_('Detect server country'), countryDetectSelect),
        fieldRow(
          _('Include Subscription Prefixes'),
          incPfxInput,
          null,
          incPfxWrap,
        ),
        fieldRow(
          _('Exclude Subscription Prefixes'),
          excPfxInput,
          null,
          excPfxWrap,
        ),
        fieldRow(
          _('Include Country Flags (ISO)'),
          incCountriesInput,
          null,
          incCountryChips.bar,
        ),
        fieldRow(
          _('Exclude Country Flags (ISO)'),
          excCountriesInput,
          null,
          excCountryChips.bar,
        ),
        fieldRow(
          _('Include Servers'),
          incOutboundsInput,
          _('Click servers from the pool below to include them in this group.'),
          incServerPicker.node,
        ),
        fieldRow(
          _('Exclude Servers'),
          excOutboundsInput,
          _(
            'Click servers from the pool below to exclude them from this group.',
          ),
          excServerPicker.node,
        ),
        fieldRow(_('Include Name Regex'), incRegexInput),
        fieldRow(_('Exclude Name Regex'), excRegexInput),
        fieldRow(_('Include Protocols'), incProtoInput, null, protoChips.bar),
        fieldRow(
          _('Exclude Protocols'),
          excProtoInput,
          null,
          excProtoChips.bar,
        ),
        fieldRow(
          _('Include Transports'),
          incTransInput,
          null,
          incTransChips.bar,
        ),
        fieldRow(
          _('Exclude Transports'),
          excTransInput,
          null,
          excTransChips.bar,
        ),
        fieldRow(
          _('Include Security Types'),
          incSecInput,
          null,
          incSecChips.bar,
        ),
        fieldRow(
          _('Exclude Security Types'),
          excSecInput,
          null,
          excSecChips.bar,
        ),
        fieldRow(_('Include Ports'), incPortsInput, null, incPortsChips.bar),
        fieldRow(_('Exclude Ports'), excPortsInput, null, excPortsChips.bar),
      ]),
      E(
        'div',
        {
          class: 'right',
          style:
            'margin-top: 12px; display: flex; justify-content: flex-end; gap: 8px;',
        },
        [
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button',
              click: () => ui.hideModal(),
            },
            _('Cancel'),
          ),
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button cbi-button-positive',
              click: () => {
                const rawId = (isNew ? idInput.value : existingId || '')
                  .trim()
                  .replace(/[^A-Za-z0-9_]/g, '_');
                if (!rawId) {
                  ui.addNotification(
                    null,
                    E('p', {}, _('Please enter a valid Group ID.')),
                    'error',
                  );
                  return;
                }
                if (isNew && uci.get(UCI_PACKAGE, rawId)) {
                  ui.addNotification(
                    null,
                    E('p', {}, _('A section with this ID already exists.')),
                    'error',
                  );
                  return;
                }
                if (isNew) {
                  uci.add(UCI_PACKAGE, 'outbound_group', rawId);
                }
                uci.set(UCI_PACKAGE, rawId, 'enabled', '1');
                uci.set(
                  UCI_PACKAGE,
                  rawId,
                  'name',
                  nameInput.value.trim() || rawId,
                );
                uci.set(UCI_PACKAGE, rawId, 'filter_mode', modeSelect.value);
                uci.set(
                  UCI_PACKAGE,
                  rawId,
                  'detect_server_country',
                  countryDetectSelect.value || 'flag_emoji',
                );

                const setListOrUnset = (key, rawText, upper) => {
                  const arr = asArray(rawText).map((v) =>
                    upper ? v.toUpperCase() : v,
                  );
                  if (arr.length) uci.set(UCI_PACKAGE, rawId, key, arr);
                  else uci.unset(UCI_PACKAGE, rawId, key);
                };

                const splitCsv = (val) =>
                  String(val || '')
                    .split(',')
                    .map((s) => s.trim())
                    .filter(Boolean);
                const setCsvListOrUnset = (key, rawText) => {
                  const arr = splitCsv(rawText);
                  if (arr.length) uci.set(UCI_PACKAGE, rawId, key, arr);
                  else uci.unset(UCI_PACKAGE, rawId, key);
                };

                const setServerListOrUnset = (key, rawText) => {
                  const arr = serverNameList(rawText);
                  if (arr.length) uci.set(UCI_PACKAGE, rawId, key, arr);
                  else uci.unset(UCI_PACKAGE, rawId, key);
                };

                updateSectionsRef(
                  'outbound_group_refs',
                  rawId,
                  secRefsInput.value,
                );
                setListOrUnset('source_refs', srcRefsInput.value, false);
                setCsvListOrUnset('include_prefixes', incPfxInput.value);
                setCsvListOrUnset('exclude_prefixes', excPfxInput.value);
                setListOrUnset(
                  'include_countries',
                  incCountriesInput.value,
                  true,
                );
                setListOrUnset(
                  'exclude_countries',
                  excCountriesInput.value,
                  true,
                );
                setServerListOrUnset(
                  'include_outbounds',
                  incOutboundsInput.value,
                );
                setServerListOrUnset(
                  'exclude_outbounds',
                  excOutboundsInput.value,
                );
                setCsvListOrUnset('include_regex', incRegexInput.value);
                setCsvListOrUnset('exclude_regex', excRegexInput.value);

                const incProtos = asArray(incProtoInput.value).map((p) =>
                  p.toLowerCase(),
                );
                const incTrans = asArray(incTransInput.value).map((t) =>
                  t.toLowerCase(),
                );
                const incSecs = asArray(incSecInput.value).map((s) =>
                  s.toLowerCase(),
                );
                const incPorts = asArray(incPortsInput.value);
                if (incProtos.length)
                  uci.set(UCI_PACKAGE, rawId, 'include_protocols', incProtos);
                else uci.unset(UCI_PACKAGE, rawId, 'include_protocols');
                if (incTrans.length)
                  uci.set(UCI_PACKAGE, rawId, 'include_transports', incTrans);
                else uci.unset(UCI_PACKAGE, rawId, 'include_transports');
                if (incSecs.length)
                  uci.set(UCI_PACKAGE, rawId, 'include_securities', incSecs);
                else uci.unset(UCI_PACKAGE, rawId, 'include_securities');
                if (incPorts.length)
                  uci.set(UCI_PACKAGE, rawId, 'include_ports', incPorts);
                else uci.unset(UCI_PACKAGE, rawId, 'include_ports');

                if (
                  incProtos.length ||
                  incTrans.length ||
                  incSecs.length ||
                  incPorts.length
                ) {
                  uci.set(UCI_PACKAGE, rawId, 'include_proxy_parameters', '1');
                } else {
                  uci.unset(UCI_PACKAGE, rawId, 'include_proxy_parameters');
                }

                const excProtos = asArray(excProtoInput.value).map((p) =>
                  p.toLowerCase(),
                );
                const excTrans = asArray(excTransInput.value).map((t) =>
                  t.toLowerCase(),
                );
                const excSecs = asArray(excSecInput.value).map((s) =>
                  s.toLowerCase(),
                );
                const excPorts = asArray(excPortsInput.value);
                if (excProtos.length)
                  uci.set(UCI_PACKAGE, rawId, 'exclude_protocols', excProtos);
                else uci.unset(UCI_PACKAGE, rawId, 'exclude_protocols');
                if (excTrans.length)
                  uci.set(UCI_PACKAGE, rawId, 'exclude_transports', excTrans);
                else uci.unset(UCI_PACKAGE, rawId, 'exclude_transports');
                if (excSecs.length)
                  uci.set(UCI_PACKAGE, rawId, 'exclude_securities', excSecs);
                else uci.unset(UCI_PACKAGE, rawId, 'exclude_securities');
                if (excPorts.length)
                  uci.set(UCI_PACKAGE, rawId, 'exclude_ports', excPorts);
                else uci.unset(UCI_PACKAGE, rawId, 'exclude_ports');

                if (
                  excProtos.length ||
                  excTrans.length ||
                  excSecs.length ||
                  excPorts.length
                ) {
                  uci.set(UCI_PACKAGE, rawId, 'exclude_proxy_parameters', '1');
                } else {
                  uci.unset(UCI_PACKAGE, rawId, 'exclude_proxy_parameters');
                }

                ui.hideModal();
                Promise.resolve(uci.save())
                  .then(() => {
                    if (
                      ui &&
                      ui.changes &&
                      typeof ui.changes.init === 'function'
                    )
                      ui.changes.init();
                  })
                  .catch(() => {});
                if (typeof onSaved === 'function') onSaved();
              },
            },
            _('Save Group'),
          ),
        ],
      ),
    ],
  );
}

function createOutboundGroupsAndProberPanel(sectionRef) {
  const wrapper = E('div', { class: 'tachyon-studio-aux-stack' });

  // Layer 2: Outbound Server Groups panel
  const groupsListWrap = E('div', { class: 'tachyon-studio-groups-grid' });
  let cachedPoolServers = [];
  const expandedGroupIds = new Set();
  let draggedGroupId = null;

  const refreshPoolAndRender = () => {
    loadGlobalPoolChoices()
      .then((pool) => {
        cachedPoolServers = (pool && pool.servers) || [];
        renderGroupsRows();
      })
      .catch(() => {
        renderGroupsRows();
      });
  };

  function moveGroup(fromId, toId) {
    if (!fromId || !toId || fromId === toId) return;
    const allIds = (uci.sections(UCI_PACKAGE, 'outbound_group') || [])
      .map((g) => g['.name'])
      .filter(Boolean);
    const fromIdx = allIds.indexOf(fromId);
    const toIdx = allIds.indexOf(toId);
    const after = fromIdx >= 0 && toIdx >= 0 && fromIdx < toIdx;
    uci.move(UCI_PACKAGE, fromId, toId, after);
    renderGroupsRows();
    Promise.resolve(uci.save())
      .then(() => {
        if (ui && ui.changes && typeof ui.changes.init === 'function')
          ui.changes.init();
      })
      .catch(() => {});
  }

  function renderGroupsRows() {
    groupsListWrap.innerHTML = '';
    const groups = uci.sections(UCI_PACKAGE, 'outbound_group') || [];
    if (!groups.length) {
      groupsListWrap.appendChild(
        E(
          'div',
          { class: 'tachyon-studio-empty tachyon-studio-empty--compact' },
          [
            E(
              'div',
              { class: 'tachyon-studio-empty__sub' },
              _(
                'No Outbound Groups defined yet. Create reusable filtered groups (by prefix, country flag, regex, protocol) to use in Sections and Priority Balancers.',
              ),
            ),
          ],
        ),
      );
      return;
    }

    groups.forEach((g, idx) => {
      const gid = g['.name'];
      const isExpanded = expandedGroupIds.has(gid);
      const matchedServers = filterPoolServersForGroup(cachedPoolServers, g);
      const usedSections = (uci.sections(UCI_PACKAGE, 'section') || [])
        .filter((s) => {
          if (!s['.name']) return false;
          if (
            asArray(s.outbound_group_refs).includes(gid) ||
            asArray(s.outbound_group_levels).includes(gid)
          ) {
            return true;
          }
          if (
            typeof s.balancer_settings === 'string' &&
            s.balancer_settings.includes(gid)
          ) {
            try {
              const bmap = JSON.parse(s.balancer_settings);
              if (bmap && typeof bmap === 'object') {
                return Object.values(bmap).some((cfg) =>
                  asArray(cfg && cfg.outbound_group_levels).includes(gid),
                );
              }
            } catch (_e) {}
          }
          return false;
        })
        .map((s) => ({
          id: s['.name'],
          name: s.label || s.name || s['.name'],
        }));
      const usedBalancers = (uci.sections(UCI_PACKAGE, 'balancer') || [])
        .filter(
          (b) =>
            b['.name'] &&
            (asArray(b.group_refs).includes(gid) ||
              asArray(b.outbound_group_levels).includes(gid)),
        )
        .map((b) => ({
          id: b['.name'],
          name: b.name || b.label || b['.name'],
        }));

      const sectionChips = [];
      usedSections.forEach((u) => {
        sectionChips.push(
          E(
            'span',
            {
              class: 'tachyon-studio-chip tachyon-studio-chip--section',
              title: `${_('Used in Section')}: ${u.name}`,
            },
            u.name,
          ),
        );
      });
      usedBalancers.forEach((b) => {
        sectionChips.push(
          E(
            'span',
            {
              class: 'tachyon-studio-chip tachyon-studio-chip--balancer',
              title: `${_('Used in Balancer')}: ${b.name}`,
            },
            [
              typeof main !== 'undefined' &&
              typeof main.renderScaleIcon === 'function'
                ? main.renderScaleIcon(11)
                : null,
              E('span', {}, b.name),
            ].filter(Boolean),
          ),
        );
      });
      if (!sectionChips.length) {
        sectionChips.push(
          E(
            'span',
            { class: 'tachyon-studio-chip tachyon-studio-chip--muted' },
            _('Not used'),
          ),
        );
      }

      const copyServerLinkToClipboard = (rawLink, btnEl) => {
        const text = String(rawLink || '').trim();
        if (!text) return;
        const markDone = () => {
          const orig = btnEl.innerHTML;
          btnEl.textContent = `✓ ${_('Copied')}`;
          setTimeout(() => {
            btnEl.innerHTML = orig;
          }, 1400);
        };
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard
            .writeText(text)
            .then(markDone)
            .catch(() => {});
          return;
        }
        try {
          const ta = document.createElement('textarea');
          ta.value = text;
          ta.style.position = 'fixed';
          ta.style.opacity = '0';
          document.body.appendChild(ta);
          ta.select();
          document.execCommand('copy');
          document.body.removeChild(ta);
          markDone();
        } catch (_e) {
          // ignore
        }
      };

      let groupExpanded = isExpanded;
      const expandedInspectorStyle =
        'display: flex; flex-direction: column; gap: 8px; margin-top: 10px; padding-top: 10px; border-top: 1px solid rgba(148, 163, 184, 0.16);';
      let card: HTMLElement | null = null;
      const toggleGroupExpanded = () => {
        const prevTop =
          card && typeof card.getBoundingClientRect === 'function'
            ? card.getBoundingClientRect().top
            : null;
        groupExpanded = !groupExpanded;
        if (groupExpanded) expandedGroupIds.add(gid);
        else expandedGroupIds.delete(gid);
        if (card) card.classList.toggle('is-expanded', groupExpanded);
        inspectorEl.setAttribute(
          'style',
          groupExpanded ? expandedInspectorStyle : 'display: none;',
        );
        chevronBtn.textContent = groupExpanded ? '▴' : '▾';
        if (
          prevTop !== null &&
          card &&
          typeof card.getBoundingClientRect === 'function'
        ) {
          const restoreAnchor = () => {
            if (!card) return;
            const nextTop = card.getBoundingClientRect().top;
            const delta = nextTop - prevTop;
            if (Math.abs(delta) > 1) {
              const mainContent = document.getElementById('maincontent');
              if (
                mainContent &&
                mainContent.scrollHeight > mainContent.clientHeight
              ) {
                mainContent.scrollTop += delta;
              }
              if (
                typeof window !== 'undefined' &&
                typeof window.scrollBy === 'function'
              ) {
                window.scrollBy(0, delta);
              }
            }
          };
          restoreAnchor();
          if (typeof requestAnimationFrame === 'function') {
            requestAnimationFrame(restoreAnchor);
          }
        }
      };

      const chevronBtn = E(
        'button',
        {
          type: 'button',
          class: 'tachyon-studio-action-btn',
          title: _('Show matching servers'),
          style: 'padding: 4px 8px; font-size: 12px;',
          click: (ev) => {
            ev.preventDefault();
            ev.stopPropagation();
            toggleGroupExpanded();
          },
        },
        groupExpanded ? '▴' : '▾',
      );

      const inspectorEl = E(
        'div',
        {
          class: 'tachyon-studio-source-inspector',
          style: groupExpanded ? expandedInspectorStyle : 'display: none;',
          click: (ev) => ev.stopPropagation(),
        },
        [
          E(
            'div',
            {
              style:
                'display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 6px;',
            },
            [
              E(
                'span',
                { style: 'font-size: 12px; font-weight: 600; opacity: 0.85;' },
                `${_('Matching servers in pool')} (${matchedServers.length}):`,
              ),
              E(
                'span',
                { style: 'font-size: 11px; opacity: 0.7;' },
                summarizeOutboundGroup(g),
              ),
            ],
          ),
          matchedServers.length > 0
            ? (() => {
                let sortCol = 'idx';
                let sortDir = 'asc';
                const tbody = E('tbody', {});
                const thIndicators = new Map();
                const indexedItems = matchedServers.map((srv, sIdx) => {
                  const pUp = String(srv.proto || '').toUpperCase();
                  const tUp = String(srv.trans || '').toUpperCase();
                  const badge =
                    pUp && tUp && pUp !== tUp
                      ? `${pUp} • ${tUp}`
                      : pUp || tUp || 'PROXY';
                  return {
                    srv,
                    origIdx: sIdx,
                    name: String(srv.value || srv.label || ''),
                    badge,
                  };
                });

                const populateRows = () => {
                  thIndicators.forEach((ind, col) => {
                    ind.textContent =
                      sortCol === col ? (sortDir === 'asc' ? ' ▲' : ' ▼') : '';
                  });
                  const sorted = [...indexedItems].sort((a, b) => {
                    let cmp = 0;
                    if (sortCol === 'idx') cmp = a.origIdx - b.origIdx;
                    else if (sortCol === 'name')
                      cmp = a.name.localeCompare(b.name, 'ru');
                    else if (sortCol === 'proto')
                      cmp = a.badge.localeCompare(b.badge, 'ru');
                    return sortDir === 'asc' ? cmp : -cmp;
                  });
                  tbody.replaceChildren(
                    ...sorted.map(({ srv, origIdx, badge }) => {
                      let resolvedLink = String(srv.link || '').trim();
                      if (!resolvedLink) {
                        try {
                          const storeMod = globalThis.tachyonStore || null;
                          const sectionsObj =
                            storeMod && typeof storeMod.get === 'function'
                              ? storeMod.get()?.connectionsWidget?.data
                                  ?.sections || {}
                              : {};
                          const srvName = String(
                            srv.value || srv.label || '',
                          ).trim();
                          for (const sec of Object.values(sectionsObj)) {
                            const obs = Array.isArray(sec?.outbounds)
                              ? sec.outbounds
                              : [];
                            for (const ob of obs) {
                              const n = String(
                                ob?.displayName || ob?.name || '',
                              ).trim();
                              if (
                                (n === srvName ||
                                  n.endsWith(`: ${srvName}`) ||
                                  n.endsWith(` ${srvName}`)) &&
                                ob?.link &&
                                String(ob.link).includes('://')
                              ) {
                                resolvedLink = String(ob.link).trim();
                                break;
                              }
                            }
                            if (resolvedLink) break;
                          }
                        } catch (_e) {
                          // ignore
                        }
                      }
                      return E('tr', {}, [
                        E(
                          'td',
                          { class: 'tachyon-studio-server-table__idx' },
                          String(origIdx + 1),
                        ),
                        E(
                          'td',
                          { class: 'tachyon-studio-server-table__name' },
                          srv.value || srv.label,
                        ),
                        E(
                          'td',
                          { class: 'tachyon-studio-server-table__proto' },
                          [
                            E(
                              'span',
                              {
                                class:
                                  'tachyon-studio-badge tachyon-studio-badge--proto',
                              },
                              badge,
                            ),
                          ],
                        ),
                        E(
                          'td',
                          {
                            class: 'tachyon-studio-server-table__actions',
                            style: 'text-align:right;',
                          },
                          resolvedLink
                            ? [
                                E(
                                  'button',
                                  {
                                    type: 'button',
                                    class:
                                      'tachyon-studio-action-btn tachyon-studio-copy-link-btn',
                                    title: _('Copy proxy link'),
                                    click: (ev) => {
                                      ev.preventDefault();
                                      ev.stopPropagation();
                                      copyServerLinkToClipboard(
                                        resolvedLink,
                                        ev.currentTarget,
                                      );
                                    },
                                  },
                                  [
                                    typeof main !== 'undefined' &&
                                    typeof main.renderCopyIcon === 'function'
                                      ? main.renderCopyIcon(12)
                                      : null,
                                    E('span', {}, _('Copy link')),
                                  ].filter(Boolean),
                                ),
                              ]
                            : [E('span', { style: 'opacity:0.45;' }, '—')],
                        ),
                      ]);
                    }),
                  );
                };

                const makeTh = (col, label) => {
                  const ind = E('span', {
                    style: 'font-size: 10px; opacity: 0.75;',
                  });
                  thIndicators.set(col, ind);
                  return E(
                    'th',
                    {
                      style: 'cursor: pointer; user-select: none;',
                      click: (ev) => {
                        ev.preventDefault();
                        ev.stopPropagation();
                        if (sortCol === col) {
                          sortDir = sortDir === 'asc' ? 'desc' : 'asc';
                        } else {
                          sortCol = col;
                          sortDir = 'asc';
                        }
                        populateRows();
                      },
                    },
                    [E('span', {}, label), ind],
                  );
                };

                populateRows();
                return E('div', { class: 'tachyon-studio-server-table-wrap' }, [
                  E('table', { class: 'tachyon-studio-server-table' }, [
                    E('thead', {}, [
                      E('tr', {}, [
                        makeTh('idx', '#'),
                        makeTh('name', _('Server')),
                        makeTh('proto', _('Protocol')),
                        E(
                          'th',
                          { style: 'text-align:right;' },
                          _('Proxy Link'),
                        ),
                      ]),
                    ]),
                    tbody,
                  ]),
                ]);
              })()
            : E(
                'div',
                { style: 'font-size: 12px; opacity: 0.68;' },
                _(
                  'No servers in the cached pool currently match these group filters.',
                ),
              ),
        ],
      );

      const orderControls = E(
        'div',
        {
          class: 'tachyon-studio-order',
          click: (ev) => ev.stopPropagation(),
        },
        [
          E(
            'span',
            {
              class: 'tachyon-studio-order__grip',
              title: _('Drag to reorder'),
            },
            '⋮⋮',
          ),
          E('span', { class: 'tachyon-studio-order__idx' }, `#${idx + 1}`),
          E('div', { class: 'tachyon-studio-order__arrows' }, [
            E(
              'button',
              {
                type: 'button',
                class: 'tachyon-studio-order__btn',
                disabled: idx === 0 ? 'disabled' : null,
                title: _('Move up'),
                click: (ev) => {
                  ev.preventDefault();
                  ev.stopPropagation();
                  if (idx > 0) moveGroup(gid, groups[idx - 1]['.name']);
                },
              },
              '↑',
            ),
            E(
              'button',
              {
                type: 'button',
                class: 'tachyon-studio-order__btn',
                disabled: idx === groups.length - 1 ? 'disabled' : null,
                title: _('Move down'),
                click: (ev) => {
                  ev.preventDefault();
                  ev.stopPropagation();
                  if (idx < groups.length - 1)
                    moveGroup(gid, groups[idx + 1]['.name']);
                },
              },
              '↓',
            ),
          ]),
        ],
      );

      card = E(
        'div',
        {
          class: `tachyon-studio-card tachyon-studio-card--group is-enabled ${
            groupExpanded ? 'is-expanded' : ''
          }`,
          draggable: 'true',
          style: 'cursor: pointer;',
          click: () => {
            toggleGroupExpanded();
          },
        },
        [
          E('div', { class: 'tachyon-studio-card__head' }, [
            E('div', { class: 'tachyon-studio-card__identity' }, [
              orderControls,
              E(
                'div',
                {
                  class:
                    'tachyon-studio-card__icon tachyon-studio-card__icon--proxy',
                },
                [main.renderFolderIcon(20)],
              ),
              E('div', { class: 'tachyon-studio-card__title-wrap' }, [
                E('div', { class: 'tachyon-studio-card__title-row' }, [
                  E(
                    'span',
                    { class: 'tachyon-studio-card__title' },
                    g.name || g.label || gid,
                  ),
                  E(
                    'span',
                    {
                      class: 'tachyon-studio-badge tachyon-studio-badge--proto',
                    },
                    _('FILTER GROUP'),
                  ),
                  E(
                    'span',
                    {
                      class:
                        'tachyon-studio-badge tachyon-studio-badge--transport',
                    },
                    `${_('Servers')}: ${matchedServers.length}`,
                  ),
                ]),
                E(
                  'div',
                  { class: 'tachyon-studio-card__sid' },
                  summarizeOutboundGroup(g),
                ),
                E(
                  'div',
                  {
                    style:
                      'display: flex; align-items: center; flex-wrap: wrap; gap: 4px; margin-top: 5px;',
                  },
                  [
                    E(
                      'span',
                      {
                        style:
                          'font-size: 10px; font-weight: 600; letter-spacing: 0.04em; opacity: 0.65; margin-right: 2px;',
                      },
                      `${_('Used in sections')}:`,
                    ),
                    ...sectionChips,
                  ],
                ),
              ]),
            ]),
            E(
              'div',
              {
                class: 'tachyon-studio-card__footer',
                click: (ev) => ev.stopPropagation(),
              },
              [
                E(
                  'button',
                  {
                    type: 'button',
                    class: 'tachyon-studio-action-btn',
                    title: _('Clone'),
                    click: (ev) => {
                      ev.stopPropagation();
                      const base = `${gid || 'grp'}`.replace(
                        /[^A-Za-z0-9_]/g,
                        '_',
                      );
                      let newGid = `${base}_copy`;
                      let idx = 1;
                      while (uci.get(UCI_PACKAGE, newGid)) {
                        idx += 1;
                        newGid = `${base}_copy${idx}`;
                      }
                      if (!uci.add(UCI_PACKAGE, 'outbound_group', newGid))
                        return;
                      Object.entries(g || {}).forEach(([k, v]) => {
                        if (k.startsWith('.')) return;
                        if (v === undefined || v === null) return;
                        uci.set(UCI_PACKAGE, newGid, k, v);
                      });
                      const baseName = g.name || g.label || gid;
                      uci.set(
                        UCI_PACKAGE,
                        newGid,
                        'name',
                        `${baseName} (Copy)`,
                      );
                      renderGroupsRows();
                      refreshProberGroupOptions();
                      Promise.resolve(uci.save())
                        .then(() => {
                          if (
                            ui &&
                            ui.changes &&
                            typeof ui.changes.init === 'function'
                          )
                            ui.changes.init();
                        })
                        .catch(() => {});
                    },
                  },
                  [
                    typeof main.renderCopyIcon === 'function'
                      ? main.renderCopyIcon(13)
                      : null,
                    E('span', {}, _('Clone')),
                  ].filter(Boolean),
                ),
                E(
                  'button',
                  {
                    type: 'button',
                    class:
                      'tachyon-studio-action-btn tachyon-studio-action-btn--primary',
                    click: (ev) => {
                      ev.stopPropagation();
                      showOutboundGroupModal(gid, () => {
                        refreshPoolAndRender();
                        refreshProberGroupOptions();
                      });
                    },
                  },
                  [
                    typeof main.renderSettingsIcon === 'function'
                      ? main.renderSettingsIcon(13)
                      : null,
                    E('span', {}, _('Edit')),
                  ].filter(Boolean),
                ),
                E(
                  'button',
                  {
                    type: 'button',
                    class:
                      'tachyon-studio-action-btn tachyon-studio-action-btn--danger',
                    title: _('Delete'),
                    click: (ev) => {
                      ev.stopPropagation();
                      updateSectionsRef('outbound_group_refs', gid, []);
                      updateBalancersRef('group_refs', gid, []);
                      updateBalancersRef('outbound_group_levels', gid, []);
                      uci.remove(UCI_PACKAGE, gid);
                      renderGroupsRows();
                      refreshProberGroupOptions();
                      Promise.resolve(uci.save())
                        .then(() => {
                          if (
                            ui &&
                            ui.changes &&
                            typeof ui.changes.init === 'function'
                          )
                            ui.changes.init();
                        })
                        .catch(() => {});
                    },
                  },
                  [main.renderTrashIcon(13)],
                ),
                chevronBtn,
              ],
            ),
          ]),
          inspectorEl,
        ],
      );

      card.addEventListener('dragstart', (ev) => {
        draggedGroupId = gid;
        card.classList.add('is-dragging');
        if (ev.dataTransfer) {
          ev.dataTransfer.effectAllowed = 'move';
          ev.dataTransfer.setData('text/plain', gid);
        }
      });
      card.addEventListener('dragend', () => {
        draggedGroupId = null;
        card.classList.remove('is-dragging');
      });
      card.addEventListener('dragover', (ev) => {
        if (!draggedGroupId || draggedGroupId === gid) return;
        ev.preventDefault();
        card.classList.add('is-drop-target');
      });
      card.addEventListener('dragleave', () => {
        card.classList.remove('is-drop-target');
      });
      card.addEventListener('drop', (ev) => {
        ev.preventDefault();
        card.classList.remove('is-drop-target');
        if (draggedGroupId && draggedGroupId !== gid) {
          moveGroup(draggedGroupId, gid);
        }
      });

      groupsListWrap.appendChild(card);
    });
  }

  const groupsSection = E(
    'div',
    { class: 'tachyon-studio-deck tachyon-studio-deck--outbound-groups' },
    [
      E('div', { class: 'tachyon-studio-toolbar' }, [
        E('div', { class: 'tachyon-studio-toolbar__top' }, [
          E('div', { class: 'tachyon-studio-toolbar__titles' }, [
            E(
              'span',
              { class: 'tachyon-studio-toolbar__kicker' },
              _('SERVER FILTERING • LAYER 2'),
            ),
            E(
              'h3',
              { class: 'tachyon-studio-toolbar__title' },
              _('Layer 2: Reusable Outbound Server Groups'),
            ),
            E(
              'p',
              { class: 'tachyon-studio-toolbar__subtitle' },
              _(
                'Filter servers from the global pool by subscription prefix, country flag, regular expression, or protocol. Multiple include filters in a group act as an intersection (AND).',
              ),
            ),
          ]),
          E('div', { class: 'tachyon-studio-toolbar__actions' }, [
            E(
              'button',
              {
                type: 'button',
                class: 'tachyon-studio-btn tachyon-studio-btn--primary',
                click: () =>
                  showOutboundGroupModal(null, () => {
                    refreshPoolAndRender();
                    refreshProberGroupOptions();
                  }),
              },
              `+ ${_('Add Outbound Group')}`,
            ),
          ]),
        ]),
      ]),
      groupsListWrap,
    ],
  );

  // Manual URL Reachability Tester panel
  const urlInput = E('input', {
    type: 'text',
    class: 'cbi-input-text',
    value: 'https://www.gstatic.com/generate_204',
    placeholder: _(
      'Target URL to test (e.g. https://rutracker.org or https://www.gstatic.com/generate_204)',
    ),
    style: 'flex: 2; min-width: 240px;',
  });

  const groupSelect = E('select', {
    class: 'cbi-input-select',
    style: 'min-width: 180px;',
  });

  function refreshProberGroupOptions() {
    const prev = groupSelect.value;
    groupSelect.innerHTML = '';
    groupSelect.appendChild(
      E('option', { value: '' }, _('All Active Outbound Servers')),
    );
    (uci.sections(UCI_PACKAGE, 'outbound_source') || []).forEach((src) => {
      const sid = src['.name'];
      if (!sid) return;
      const stypeRaw = String(src.source_type || 'subscription').toLowerCase();
      const stype = stypeRaw.toUpperCase();
      groupSelect.appendChild(
        E(
          'option',
          { value: `src:${sid}` },
          `${_('Source')}: ${src.name || src.label || sid} [${stype}]`,
        ),
      );
    });
    (uci.sections(UCI_PACKAGE, 'balancer') || []).forEach((bal) => {
      const bid = bal['.name'];
      if (!bid) return;
      groupSelect.appendChild(
        E(
          'option',
          { value: `bal:${bid}` },
          `${_('Auto-Select')}: ${bal.name || bal.label || bid}`,
        ),
      );
    });
    (uci.sections(UCI_PACKAGE, 'outbound_group') || []).forEach((g) => {
      const gid = g['.name'];
      groupSelect.appendChild(
        E(
          'option',
          { value: gid },
          `${_('Group')}: ${g.name || g.label || gid}`,
        ),
      );
    });
    if (prev) groupSelect.value = prev;
  }

  const probeResults = E('div', { style: 'margin-top: 10px; display: none;' });

  const probeBtn = E(
    'button',
    {
      type: 'button',
      class: 'btn cbi-button cbi-button-action',
      click: async () => {
        const targetUrl = urlInput.value.trim();
        if (!targetUrl) return;
        probeBtn.disabled = true;
        probeResults.style.display = 'block';
        probeResults.innerHTML = '';
        probeResults.appendChild(
          E('em', {}, _('Probing URL reachability across servers...')),
        );
        try {
          const probeArgs = [
            'probe_outbound_url',
            targetUrl,
            groupSelect.value || 'all',
            '1800',
          ];
          let data = null;
          if (typeof fs.exec_direct === 'function') {
            const rawOut = await fs.exec_direct(
              '/usr/bin/tachyon',
              probeArgs,
              'text',
            );
            data = rawOut ? JSON.parse(rawOut) : null;
          } else {
            const res = await fs.exec('/usr/bin/tachyon', probeArgs);
            data = res && res.stdout ? JSON.parse(res.stdout) : null;
          }
          probeResults.innerHTML = '';
          if (!data || !Array.isArray(data.results)) {
            probeResults.appendChild(
              E(
                'p',
                { class: 'alert-message warning' },
                _(
                  'Could not probe servers. Make sure Tachyon service is running.',
                ),
              ),
            );
            return;
          }

          probeResults.appendChild(
            E(
              'p',
              {},
              _('Reachable servers: %d / %d for %s').format(
                data.reachable_count || 0,
                data.total_count || 0,
                data.url || targetUrl,
              ),
            ),
          );

          const rows = data.results.map((r) => {
            const cc = String(r.country || '').trim();
            const countryText = /^[A-Z]{2}$/.test(cc)
              ? `${isoToFlagEmoji(cc)} ${cc}`
              : cc || '—';
            return E('tr', { class: 'tr' }, [
              E('td', { class: 'td' }, r.name || r.tag),
              E('td', { class: 'td' }, countryText),
              E('td', { class: 'td' }, r.prefix || r.source || '—'),
              E(
                'td',
                { class: 'td' },
                r.reachable
                  ? E(
                      'span',
                      {
                        style:
                          'color: var(--success-color, #27ae60); font-weight: 600; display: inline-flex; align-items: center; gap: 4px;',
                      },
                      [
                        typeof main.renderCheckIcon === 'function'
                          ? main.renderCheckIcon(12)
                          : null,
                        `${r.delay_ms} ms`,
                      ].filter(Boolean),
                    )
                  : E(
                      'span',
                      {
                        style:
                          'color: var(--error-color, #e74c3c); display: inline-flex; align-items: center; gap: 4px;',
                      },
                      [
                        typeof main.renderXIcon === 'function'
                          ? main.renderXIcon(12)
                          : null,
                        _('Unreachable'),
                      ].filter(Boolean),
                    ),
              ),
            ]);
          });

          probeResults.appendChild(
            E('table', { class: 'table cbi-section-table' }, [
              E('thead', {}, [
                E('tr', { class: 'tr cbi-section-table-titles' }, [
                  E('th', { class: 'th' }, _('Server')),
                  E('th', { class: 'th' }, _('Country')),
                  E('th', { class: 'th' }, _('Prefix / Source')),
                  E('th', { class: 'th' }, _('Status / Latency')),
                ]),
              ]),
              E('tbody', {}, rows),
            ]),
          );
        } catch (err) {
          probeResults.innerHTML = '';
          probeResults.appendChild(
            E(
              'p',
              { class: 'alert-message danger' },
              _('Probe error') + ': ' + (err?.message || String(err)),
            ),
          );
        } finally {
          probeBtn.disabled = false;
        }
      },
    },
    _('Check URL Reachability'),
  );

  const proberSection = E('div', { class: 'tachyon-studio-panel' }, [
    E('div', { class: 'tachyon-studio-panel__header' }, [
      E('div', { class: 'tachyon-studio-panel__titles' }, [
        E(
          'span',
          { class: 'tachyon-studio-toolbar__kicker' },
          _('LIVE CONNECTIVITY PROBER'),
        ),
        E(
          'h3',
          { class: 'tachyon-studio-panel__title' },
          _('Manual URL Reachability Tester'),
        ),
        E(
          'p',
          { class: 'tachyon-studio-panel__subtitle' },
          _(
            'Test which servers in the pool or in a specific Outbound Group can reach a given URL right now.',
          ),
        ),
      ]),
    ]),
    E('div', { class: 'tachyon-studio-panel__controls' }, [
      urlInput,
      groupSelect,
      probeBtn,
    ]),
    probeResults,
  ]);

  refreshPoolAndRender();
  refreshProberGroupOptions();

  wrapper.appendChild(groupsSection);
  wrapper.appendChild(proberSection);
  return wrapper;
}

function isProxyShareLinkUri(str) {
  return /^(?:vless|vmess|trojan|ss|ssr|hysteria2|hy2|tuic|anytls|naive\+(?:https|quic|h2|h3)|mieru|mierus|snell|trusttunnel|shadowtls|masque|tewfai|csqtt|wdtt|qwdtt|warp|wg|awg|wireguard|phobos|socks5?h?):\/\//i.test(
    String(str || '').trim(),
  );
}

function configureOutboundsSection(sectionRef) {
  const origAdd = sectionRef.handleAdd;
  sectionRef.handleAdd = function (ev, name) {
    const rawArg = String(name || '').trim();
    const res = origAdd.apply(this, arguments);
    const sources = uci.sections(UCI_PACKAGE, 'outbound_source') || [];
    const last = sources[sources.length - 1];
    if (last && last['.name']) {
      const sid = last['.name'];
      if (!last.enabled) {
        uci.set(UCI_PACKAGE, sid, 'enabled', '1');
      }
      if (!last.name) {
        uci.set(UCI_PACKAGE, sid, 'name', rawArg || sid);
      }
      const nm = String(
        rawArg || last.name || uci.get(UCI_PACKAGE, sid, 'name') || '',
      ).trim();
      const st = String(
        last.source_type ||
          uci.get(UCI_PACKAGE, sid, 'source_type') ||
          'subscription',
      ).toLowerCase();
      if (isProxyShareLinkUri(nm)) {
        let friendlyName = nm;
        const hashIdx = nm.indexOf('#');
        if (hashIdx >= 0 && hashIdx + 1 < nm.length) {
          try {
            const decoded = decodeURIComponent(nm.slice(hashIdx + 1)).trim();
            if (decoded) friendlyName = decoded;
          } catch (_e) {}
        }
        uci.set(UCI_PACKAGE, sid, 'source_type', 'proxy_links');
        uci.set(UCI_PACKAGE, sid, 'proxy_links', [nm]);
        uci.set(UCI_PACKAGE, sid, 'name', friendlyName);
      } else if (
        st === 'subscription' &&
        !last.url &&
        /^https?:\/\//i.test(nm)
      ) {
        uci.set(UCI_PACKAGE, sid, 'url', nm);
      }
    }
    return res;
  };

  const origRemove = sectionRef.remove;
  sectionRef.remove = function (sectionId) {
    const srcType = String(
      uci.get(UCI_PACKAGE, sectionId, 'source_type') || 'subscription',
    ).toLowerCase();
    const srcUrl = uci.get(UCI_PACKAGE, sectionId, 'url') || '';
    const srcIface = uci.get(UCI_PACKAGE, sectionId, 'interface_name') || '';

    (uci.sections(UCI_PACKAGE, 'section') || []).forEach((s) => {
      const sid = s['.name'];
      if (!sid) return;
      const cur = asArray(s.outbound_source_refs);
      const hasRef = cur.includes(sectionId);
      const isLegacyChild =
        sectionId === `src_${sid}_links` ||
        sectionId === `src_links_${sid}` ||
        sectionId === `src_${sid}_awg` ||
        sectionId === `src_awg_${sid}` ||
        sectionId === `src_amnezia_${sid}` ||
        sectionId === `src_${sid}_fptn` ||
        sectionId === `src_fptn_${sid}` ||
        sectionId === `src_${sid}_json` ||
        sectionId === `src_json_${sid}` ||
        sectionId === `src_${sid}_desync` ||
        sectionId === `src_desync_${sid}`;
      if (hasRef) {
        const next = cur.filter((id) => id !== sectionId);
        if (next.length)
          uci.set(UCI_PACKAGE, sid, 'outbound_source_refs', next);
        else uci.unset(UCI_PACKAGE, sid, 'outbound_source_refs');
      }
      if (hasRef || isLegacyChild) {
        try {
          if (
            typeof fs !== 'undefined' &&
            fs &&
            typeof fs.remove === 'function'
          ) {
            fs.remove(`/var/run/tachyon/section-cache/${sid}.json`).catch(
              () => null,
            );
          }
        } catch (_e) {}
        if (srcType === 'links' || srcType === 'proxy_links') {
          uci.unset(UCI_PACKAGE, sid, 'selector_proxy_links');
          uci.unset(UCI_PACKAGE, sid, 'selector_proxy_links_text');
          uci.unset(UCI_PACKAGE, sid, 'proxy_links');
          uci.unset(UCI_PACKAGE, sid, 'proxy_links_text');
        } else if (srcType === 'awg' || srcType === 'amnezia_config') {
          uci.unset(UCI_PACKAGE, sid, 'selector_amnezia_configs');
          uci.unset(UCI_PACKAGE, sid, 'amnezia_configs');
          uci.unset(UCI_PACKAGE, sid, 'amnezia_conf_text');
        } else if (srcType === 'fptn') {
          uci.unset(UCI_PACKAGE, sid, 'access_token');
        } else if (
          srcType === 'json' ||
          srcType === 'outbound_json' ||
          srcType === 'custom_json'
        ) {
          uci.unset(UCI_PACKAGE, sid, 'outbound_jsons');
          uci.unset(UCI_PACKAGE, sid, 'outbound_json');
          uci.unset(UCI_PACKAGE, sid, 'custom_json');
        }
      }
    });

    updateBalancersRef('source_refs', sectionId, []);
    updateBalancersRef('outbound_group_levels', sectionId, []);
    updateGroupsRef('source_refs', sectionId, []);
    updateGroupsRef('outbound_sources', sectionId, []);

    if (srcUrl) {
      (uci.sections(UCI_PACKAGE, 'subscription_url') || []).forEach((sub) => {
        if (
          sub['.name'] &&
          (sub.url === srcUrl || `src_${sub['.name']}` === sectionId)
        ) {
          uci.remove(UCI_PACKAGE, sub['.name']);
        }
      });
      (uci.sections(UCI_PACKAGE, 'section') || []).forEach((sec) => {
        const sid = sec['.name'];
        if (!sid) return;
        const rawUrls = uci.get(UCI_PACKAGE, sid, 'subscription_urls');
        const urls = Array.isArray(rawUrls)
          ? rawUrls
          : rawUrls
            ? String(rawUrls).split(/\s+/).filter(Boolean)
            : [];
        if (urls.includes(srcUrl)) {
          const nextUrls = urls.filter((u) => u !== srcUrl);
          if (nextUrls.length > 0) {
            uci.set(UCI_PACKAGE, sid, 'subscription_urls', nextUrls);
          } else {
            uci.unset(UCI_PACKAGE, sid, 'subscription_urls');
          }
          try {
            if (
              typeof fs !== 'undefined' &&
              fs &&
              typeof fs.remove === 'function'
            ) {
              fs.remove(`/var/run/tachyon/section-cache/${sid}.json`).catch(
                () => null,
              );
            }
          } catch (_e) {}
        }
      });
    }
    if (srcIface) {
      (uci.sections(UCI_PACKAGE, 'section_interface') || []).forEach((ifc) => {
        if (
          ifc['.name'] &&
          (ifc.name === srcIface || `src_${ifc['.name']}` === sectionId)
        ) {
          uci.remove(UCI_PACKAGE, ifc['.name']);
        }
      });
    }

    return origRemove
      ? origRemove.apply(this, arguments)
      : form.GridSection.prototype.remove.apply(this, arguments);
  };

  const origRenderRowActions = sectionRef.renderRowActions;
  sectionRef.renderRowActions = function (sectionId) {
    const els = origRenderRowActions
      ? origRenderRowActions.apply(this, arguments)
      : form.GridSection.prototype.renderRowActions.apply(this, arguments);
    const stype = String(
      uci.get(UCI_PACKAGE, sectionId, 'source_type') || '',
    ).toLowerCase();
    if (stype === 'amnezia_premium' && els && els.lastElementChild) {
      const div = els.lastElementChild;
      const syncBtn = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button cbi-button-action',
          title: _tr(
            'Синхронизировать локации и статус Amnezia Premium',
            'Sync Amnezia Premium locations and account status',
          ),
          style: 'margin-right:5px;',
          click: async function (ev) {
            ev.preventDefault();
            ev.stopPropagation();
            syncBtn.disabled = true;
            const prevLabel = syncBtn.textContent;
            syncBtn.textContent = _tr('Синхр...', 'Syncing...');
            try {
              const res = await fetch('/api/outbounds/amnezia-premium/sync', {
                method: 'POST',
                credentials: 'same-origin',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ source_id: sectionId }),
              });
              const json = await res.json().catch(() => null);
              if (json?.meta && typeof json.meta === 'object') {
                amneziaPremiumLiveMetaBySection.set(sectionId, json.meta);
              }
              if (!res.ok || !json?.ok) {
                throw new Error(
                  json?.error ||
                    _tr(
                      'Не удалось синхронизировать Amnezia Premium',
                      'Failed to sync Amnezia Premium source',
                    ),
                );
              }
              const nextMeta =
                json.meta ||
                ({
                  ...(json.account || {}),
                  locations: Array.isArray(json.locations)
                    ? json.locations
                    : [],
                  last_sync_unix: Math.floor(Date.now() / 1000),
                } as Record<string, any>);
              amneziaPremiumLiveMetaBySection.set(sectionId, nextMeta);
              const rowEl = syncBtn.closest('tr');
              if (rowEl) {
                const summaryCell = rowEl.querySelector(
                  `[data-name="_summary"], td[data-widget="_summary"]`,
                );
                if (summaryCell) {
                  summaryCell.innerHTML =
                    buildAmneziaPremiumSummaryBadgesHtml(sectionId);
                }
              }
              const locCount = Array.isArray(json.locations)
                ? json.locations.length
                : getAmneziaPremiumLocations(nextMeta).length;
              const nodeCount = Number(json.node_count || 0);
              const protos = Array.isArray(json.protocols)
                ? json.protocols.join(', ')
                : getAmneziaPremiumProtocols(nextMeta).join(', ');
              const devInfo =
                typeof nextMeta.active_device_count === 'number' &&
                typeof nextMeta.max_device_count === 'number'
                  ? ` (${nextMeta.active_device_count}/${nextMeta.max_device_count} ${_tr('устр.', 'devices')})`
                  : '';
              ui.addNotification(
                null,
                E(
                  'p',
                  {},
                  _tr(
                    `Amnezia Premium синхронизирован: ${nodeCount} узлов, ${locCount} локаций${protos ? ` [${protos}]` : ''}${devInfo}.`,
                    `Amnezia Premium synced: ${nodeCount} nodes, ${locCount} locations${protos ? ` [${protos}]` : ''}${devInfo}.`,
                  ),
                ),
                'info',
              );
            } catch (err: any) {
              const rowEl = syncBtn.closest('tr');
              if (rowEl) {
                const summaryCell = rowEl.querySelector(
                  `[data-name="_summary"], td[data-widget="_summary"]`,
                );
                if (summaryCell) {
                  summaryCell.innerHTML =
                    buildAmneziaPremiumSummaryBadgesHtml(sectionId);
                }
              }
              ui.addNotification(
                null,
                E(
                  'p',
                  {},
                  err?.message ||
                    _tr(
                      'Ошибка синхронизации Amnezia Premium',
                      'Amnezia Premium sync failed',
                    ),
                ),
                'error',
              );
            } finally {
              syncBtn.disabled = false;
              syncBtn.textContent = prevLabel;
            }
          },
        },
        _tr('Синхр.', 'Sync'),
      );
      const editBtn = div.querySelector('.cbi-button-edit');
      if (editBtn) {
        div.insertBefore(syncBtn, editBtn);
      } else {
        div.appendChild(syncBtn);
      }
    }
    return els;
  };

  const origRender = sectionRef.render;
  sectionRef.render = function () {
    return origRender.apply(this, arguments).then((node) => {
      if (node) {
        node.appendChild(createOutboundGroupsAndProberPanel(sectionRef));
      }
      return node;
    });
  };
}

function escapeHtml(str) {
  return String(str || '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function parseOpenvpnConfig(text) {
  const result = {};
  if (!text) return result;
  const extractTag = (tag) => {
    const re = new RegExp(`<${tag}>([\\s\\S]*?)<\\/${tag}>`, 'i');
    const m = text.match(re);
    return m ? m[1].trim() : null;
  };
  result.ca = extractTag('ca');
  result.cert = extractTag('cert');
  result.key = extractTag('key');
  result.tls_auth = extractTag('tls-auth');
  result.tls_crypt = extractTag('tls-crypt');

  const lines = text.split(/\r?\n/);
  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line || line.startsWith('#') || line.startsWith(';')) continue;
    if (line.startsWith('<')) continue;
    const parts = line.split(/\s+/);
    const directive = parts[0].toLowerCase();
    if (directive === 'remote' && parts.length >= 2) {
      result.server = parts[1];
      if (parts[2] && /^\d+$/.test(parts[2])) result.port = parts[2];
      if (parts[3])
        result.proto = parts[3].toLowerCase().startsWith('tcp') ? 'tcp' : 'udp';
    } else if (directive === 'proto' && parts[1]) {
      result.proto = parts[1].toLowerCase().startsWith('tcp') ? 'tcp' : 'udp';
    } else if (directive === 'port' && parts[1]) {
      result.port = parts[1];
    } else if (directive === 'cipher' && parts[1]) {
      result.cipher = parts[1];
    } else if (directive === 'auth' && parts[1]) {
      result.auth = parts[1];
    } else if (directive === 'tun-mtu' && parts[1]) {
      result.mtu = parts[1];
    } else if (directive === 'key-direction' && parts[1]) {
      result.key_direction = parts[1];
    }
  }
  return result;
}

function parseAwgConfigText(text) {
  if (
    typeof main !== 'undefined' &&
    typeof main.parseAwgConfigText === 'function'
  ) {
    return main.parseAwgConfigText(text);
  }
  const kv = {};
  const multiKeys = new Set([
    'address',
    'local_address',
    'ip',
    'client_ip',
    'allowedips',
    'allowed_ips',
    'dns',
  ]);
  String(text || '')
    .split(/\r?\n/)
    .forEach((raw) => {
      const trimmed = raw.trim();
      if (
        !trimmed ||
        trimmed.startsWith('#') ||
        trimmed.startsWith(';') ||
        /^\[[^\]]+\]$/.test(trimmed)
      )
        return;
      const eq = trimmed.indexOf('=');
      if (eq > 0) {
        const k = trimmed.slice(0, eq).trim().toLowerCase();
        const rawVal = trimmed.slice(eq + 1).trim();
        const v = rawVal.startsWith('<')
          ? rawVal
          : rawVal.replace(/[#;].*$/, '').trim();
        if (!v) return;
        kv[k] = multiKeys.has(k) && kv[k] ? `${kv[k]}, ${v}` : v;
      }
    });
  return kv;
}

const PREFIX_COLOR_PRESETS = [
  { label: _('Default'), bg: '', color: '' },
  { label: _('Blue'), bg: '#dbeafe', color: '#1e40af' },
  { label: _('Green'), bg: '#dcfce7', color: '#166534' },
  { label: _('Amber'), bg: '#fef3c7', color: '#92400e' },
  { label: _('Red'), bg: '#fee2e2', color: '#991b1b' },
  { label: _('Purple'), bg: '#f3e8ff', color: '#6b21a8' },
  { label: _('Cyan'), bg: '#cffafe', color: '#155e75' },
  { label: _('Pink'), bg: '#fce7f3', color: '#9d174d' },
  { label: _('Dark'), bg: '#1e293b', color: '#f8fafc' },
];

function getOutboundOptionSourceType(optionInstance, sectionId) {
  let raw = '';
  try {
    if (
      optionInstance &&
      optionInstance.section &&
      typeof optionInstance.section.formvalue === 'function'
    ) {
      raw = String(
        optionInstance.section.formvalue(sectionId, 'source_type') || '',
      );
    }
  } catch {
    // Fallback to UCI value when formvalue is unavailable
  }
  if (!raw) {
    raw = String(uci.get(UCI_PACKAGE, sectionId, 'source_type') || '');
  }
  return raw.trim().toLowerCase();
}

function setModalFieldValue(sectionRef, sectionId, optName, value) {
  uci.set(UCI_PACKAGE, sectionId, optName, value);
  try {
    const mapNode = document.querySelector('.cbi-modal') || document.body;
    const fieldId = `cbid.${UCI_PACKAGE}.${sectionId}.${optName}`;
    const containerEl = mapNode.querySelector(`[id="${fieldId}"]`);
    const fieldWrapEl = mapNode.querySelector(`[data-field="${fieldId}"]`);
    let uiEl = null;
    if (
      typeof L !== 'undefined' &&
      L.dom &&
      typeof L.dom.findClassInstance === 'function'
    ) {
      if (containerEl) {
        try {
          uiEl = L.dom.findClassInstance(containerEl);
        } catch (_e) {}
      }
      if (!uiEl && fieldWrapEl) {
        const inner = fieldWrapEl.querySelector(
          '.cbi-value-field > div, .cbi-value-field > input, .cbi-value-field > textarea, .cbi-value-field > select',
        );
        if (inner) {
          try {
            uiEl = L.dom.findClassInstance(inner);
          } catch (_e) {}
        }
      }
    }
    if (!uiEl) {
      const optObj =
        sectionRef &&
        Array.isArray(sectionRef.children) &&
        sectionRef.children.find((c) => c.option === optName);
      if (optObj && typeof optObj.getUIElement === 'function') {
        try {
          uiEl = optObj.getUIElement(sectionId);
        } catch (_e) {}
      }
    }
    if (uiEl && typeof uiEl.setValue === 'function') {
      uiEl.setValue(value);
    }
    if (!Array.isArray(value)) {
      const el =
        mapNode.querySelector(`[id="widget.${fieldId}"]`) ||
        mapNode.querySelector(
          `input[id="${fieldId}"], textarea[id="${fieldId}"], select[id="${fieldId}"]`,
        ) ||
        mapNode.querySelector(`[name="${fieldId}"]`) ||
        mapNode.querySelector(
          `[data-field="${fieldId}"] input:not([type="hidden"]), [data-field="${fieldId}"] textarea, [data-field="${fieldId}"] select`,
        );
      if (el && 'value' in el) {
        el.value = String(value ?? '');
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
      }
    }
  } catch (_e) {}
}

let outboundScannerEnginesPromise = null;
function resolveOutboundScannerEngines() {
  const sysInfo =
    main.store && typeof main.store.get === 'function'
      ? main.store.get().diagnosticsSystemInfo
      : null;
  if (sysInfo && (sysInfo.providerInfoLoaded || sysInfo.loaded)) {
    return Promise.resolve({
      desync: true,
    });
  }
  if (
    !outboundScannerEnginesPromise &&
    main.TachyonShellMethods &&
    typeof main.TachyonShellMethods.getFuzzerStrategies === 'function'
  ) {
    outboundScannerEnginesPromise =
      main.TachyonShellMethods.getFuzzerStrategies()
        .then((res) => {
          const av = res && res.success ? res.data?.available_engines : null;
          return {
            desync: Boolean(av?.desync),
          };
        })
        .catch(() => ({
          desync: false,
        }));
  }
  return (
    outboundScannerEnginesPromise ||
    Promise.resolve({
      desync: false,
    })
  );
}

function attachOutboundStrategyScannerButton(
  sectionRef,
  option,
  engineKey,
  _optName,
) {
  const origRender = option.renderWidget;
  option.renderWidget = function (sectionId, optionIndex, cfgvalue) {
    const node = origRender.call(this, sectionId, optionIndex, cfgvalue);
    if (!node || typeof main.renderStrategyFuzzerModal !== 'function') {
      return node;
    }

    const scanBtn = E(
      'button',
      {
        type: 'button',
        class: 'btn cbi-button cbi-button-action',
        style: 'margin-top: 6px; display: none; align-items: center; gap: 6px;',
      },
      _('Scan Strategies'),
    );

    const updateBtnVisibility = (av) => {
      if (!av || !av[engineKey]) {
        scanBtn.style.display = 'none';
        return;
      }
      scanBtn.style.display = 'inline-flex';
    };

    resolveOutboundScannerEngines()
      .then((av) => {
        updateBtnVisibility(av);
      })
      .catch(() => {});

    scanBtn.addEventListener('click', () => {
      resolveOutboundScannerEngines().then((availableEngines) => {
        if (!availableEngines[engineKey]) return;
        main.renderStrategyFuzzerModal([], {
          initialEngine: engineKey,
          initialRuleSection: sectionId,
          availableEngines,
          nestedModal: true,
          onApplyStrategy: (_eng, args) => {
            setModalFieldValue(
              sectionRef,
              sectionId,
              'desync_preset',
              'custom',
            );
            setModalFieldValue(sectionRef, sectionId, 'desync_opts', args);
          },
        });
      });
    });

    const btnWrap = E('div', { style: 'margin-top: 4px;' }, [scanBtn]);
    if (
      node.nodeName === 'INPUT' ||
      node.nodeName === 'TEXTAREA' ||
      node.nodeName === 'SELECT' ||
      typeof node.appendChild !== 'function'
    ) {
      return E('div', {}, [node, btnWrap]);
    }
    node.appendChild(btnWrap);
    return node;
  };
}

function createOutboundsContent(section) {
  section.tab('general', _('Source Settings'));
  section.tab('advanced', _('Advanced & Subscription Options'));

  const warpAutoSupported =
    typeof main.hasEditionFeature === 'function'
      ? main.hasEditionFeature('warp_auto')
      : true;
  const hasExistingWarpAuto = (
    uci.sections(UCI_PACKAGE, 'outbound_source') || []
  ).some((s) => String(s?.source_type || '').toLowerCase() === 'warp_auto');

  let o = section.taboption('general', form.Flag, 'enabled', _('Enable'));
  o.default = '1';
  o.rmempty = false;
  o.editable = true;
  o.width = '5rem';

  o = section.taboption(
    'general',
    form.Flag,
    'hidden',
    _('Hide on Dashboard'),
    _(
      'Hide this subscription or server on the Dashboard while keeping it active in routing',
    ),
  );
  o.default = '0';
  o.rmempty = false;
  o.editable = true;
  o.width = '6rem';

  o = section.taboption(
    'general',
    form.Value,
    'name',
    _('Connection Name'),
    _('Display name of this connection or server source in the global pool.'),
  );
  o.modalonly = true;
  o.rmempty = false;
  o.placeholder = _('e.g. Main Subscription, YouTube Desync, EU AWG');

  o = section.taboption(
    'general',
    form.ListValue,
    'source_type',
    _('Connection / Source Type'),
  );
  o.modalonly = true;
  o.default = 'subscription';
  o.value('subscription', _('Subscription URL'));
  o.value(
    'proxy_links',
    _('Proxy Share Links (vless://, hysteria2://, ss://, etc.)'),
  );
  o.value(
    'amnezia_config',
    _('Amnezia / AmneziaWG Multi-Config (vpn:// or .conf files)'),
  );
  o.value(
    'amnezia_premium',
    _tr(
      'Amnezia Premium (Ключ подписки vpn://)',
      'Amnezia Premium (vpn:// Subscription Key)',
    ),
  );
  o.value('awg', _('AmneziaWG / WireGuard (Tunnel Parameters)'));
  o.value('warp', 'Cloudflare WARP');
  if (warpAutoSupported || hasExistingWarpAuto) {
    o.value(
      'warp_auto',
      warpAutoSupported
        ? 'Cloudflare WARP Auto'
        : _tr(
            'Cloudflare WARP Auto (сохранено для Full)',
            'Cloudflare WARP Auto (Preserved for Full)',
          ),
    );
  }
  o.value('fptn', _('FPTN VPN (fptn:// Access Token)'));
  o.value('openvpn', 'OpenVPN (.ovpn)');
  o.value('anytls', 'AnyTLS');
  o.value('naive', 'NaiveProxy (HTTPS / QUIC)');
  o.value('mieru', 'Mieru');
  o.value('snell', 'Snell');
  o.value('masque', 'MASQUE (HTTP/3 QUIC)');
  o.value('openconnect', 'OpenConnect (Cisco AnyConnect / ocserv)');
  o.value('shadowtls', 'ShadowTLS v3');
  o.value('trusttunnel', 'TrustTunnel');
  o.value('tewfai', 'TewFai');
  o.value('csqtt', 'CSQTT / WDTT v3');
  o.value('desync', _('Desync (Built-in TCP/UDP Fragmentation)'));
  o.value('wdtt', _('WDTT (tachyon-core native)'));
  o.value('mtproto', _('Telegram WS Proxy / MTProto'));
  o.value('tor', _('Tor Network (SOCKS5)'));
  o.value('tailscale', _('Tailscale Mesh VPN'));
  o.value('interface', _('Network Interface (WireGuard / OpenVPN / TUN)'));
  o.value('outbound_json', _('Tachyon Core Outbound JSON'));
  const normalizeSourceTypeValue = (raw: unknown): string => {
    const st = String(raw || '')
      .trim()
      .toLowerCase();
    if (st === 'custom_json' || st === 'json') {
      return 'outbound_json';
    }
    return st || 'subscription';
  };
  o.load = function (sectionId) {
    return normalizeSourceTypeValue(
      uci.get(UCI_PACKAGE, sectionId, 'source_type'),
    );
  };
  o.cfgvalue = function (sectionId) {
    return normalizeSourceTypeValue(
      uci.get(UCI_PACKAGE, sectionId, 'source_type'),
    );
  };
  o.validate = function (sectionId, value) {
    const prevSt = normalizeSourceTypeValue(
      uci.get(UCI_PACKAGE, sectionId, 'source_type'),
    );
    const st = normalizeSourceTypeValue(value);
    if (!warpAutoSupported && st === 'warp_auto' && prevSt !== 'warp_auto') {
      return _tr(
        'Cloudflare WARP Auto доступен только в редакции Tachyon Full.',
        'Cloudflare WARP Auto is only available in Tachyon Full.',
      );
    }
    return true;
  };
  o.write = function (sectionId, value) {
    const prevSt = normalizeSourceTypeValue(
      uci.get(UCI_PACKAGE, sectionId, 'source_type'),
    );
    const st = normalizeSourceTypeValue(value);
    if (!warpAutoSupported && (prevSt === 'warp_auto' || st === 'warp_auto')) {
      return;
    }
    uci.set(UCI_PACKAGE, sectionId, 'source_type', st);
    if (st !== 'subscription') {
      uci.unset(UCI_PACKAGE, sectionId, 'url');
      uci.unset(UCI_PACKAGE, sectionId, 'subscription_urls');
      uci.unset(UCI_PACKAGE, sectionId, 'include_protocols');
      uci.unset(UCI_PACKAGE, sectionId, 'exclude_protocols');
    }
    if (st !== 'proxy_links' && st !== 'links') {
      uci.unset(UCI_PACKAGE, sectionId, 'proxy_links');
      uci.unset(UCI_PACKAGE, sectionId, 'proxy_links_text');
      uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links');
      uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links_text');
    }
    if (st !== 'amnezia_config' && st !== 'awg') {
      uci.unset(UCI_PACKAGE, sectionId, 'amnezia_configs');
      uci.unset(UCI_PACKAGE, sectionId, 'selector_amnezia_configs');
      uci.unset(UCI_PACKAGE, sectionId, 'amnezia_conf_text');
    }
    if (st !== 'amnezia_premium') {
      [
        'amnezia_premium_key',
        'amnezia_premium_protocol',
        'amnezia_premium_countries',
        'amnezia_premium_endpoint',
        'amnezia_premium_public_key',
        'amnezia_device_uuid',
        'amnezia_wg_privkey',
        'amnezia_xray_uuid',
        'amnezia_premium_meta',
      ].forEach((k) => uci.unset(UCI_PACKAGE, sectionId, k));
    }
    if (st !== 'outbound_json' && st !== 'json' && st !== 'custom_json') {
      uci.unset(UCI_PACKAGE, sectionId, 'outbound_jsons');
      uci.unset(UCI_PACKAGE, sectionId, 'outbound_json');
      uci.unset(UCI_PACKAGE, sectionId, 'custom_json');
    }
    if (st !== 'masque') {
      uci.unset(UCI_PACKAGE, sectionId, 'masque_configs');
    }
    if (st !== 'fptn') {
      uci.unset(UCI_PACKAGE, sectionId, 'access_token');
    }
    if (st !== 'tailscale') {
      uci.unset(UCI_PACKAGE, sectionId, 'tailscale_mode');
      uci.unset(UCI_PACKAGE, sectionId, 'tailscale_auth_key');
      uci.unset(UCI_PACKAGE, sectionId, 'tailscale_control_url');
      uci.unset(UCI_PACKAGE, sectionId, 'tailscale_hostname');
      uci.unset(UCI_PACKAGE, sectionId, 'tailscale_accept_routes');
      uci.unset(UCI_PACKAGE, sectionId, 'tailscale_accept_dns');
      uci.unset(UCI_PACKAGE, sectionId, 'tailscale_exit_node');
      uci.unset(UCI_PACKAGE, sectionId, 'tailscale_exit_node_allow_lan_access');
      uci.unset(UCI_PACKAGE, sectionId, 'tailscale_ephemeral');
    }
    if (st !== 'interface') {
      uci.unset(UCI_PACKAGE, sectionId, 'interface_name');
      uci.unset(UCI_PACKAGE, sectionId, 'interface');
    }
    if (st !== 'csqtt') {
      [
        'csqtt_server',
        'csqtt_server_port',
        'csqtt_port',
        'csqtt_password',
        'csqtt_mode',
        'csqtt_raw_port',
        'csqtt_wg_port',
        'csqtt_local_port',
        'csqtt_chunk1',
        'csqtt_wg_private_key',
        'csqtt_wg_peer_public_key',
        'csqtt_wg_address',
        'csqtt_uri',
      ].forEach((k) => uci.unset(UCI_PACKAGE, sectionId, k));
    }
    if (st !== 'csqtt' && st !== 'wdtt') {
      [
        'csqtt_obfs',
        'csqtt_hashes',
        'csqtt_workers',
        'csqtt_turn_transport',
        'csqtt_turn_server',
        'csqtt_turn_urls',
        'csqtt_turn_username',
        'csqtt_turn_password',
        'csqtt_vk_auth_mode',
        'csqtt_vk_cookie',
        'csqtt_vk_client_ids',
        'csqtt_mtu',
        'csqtt_device_id',
      ].forEach((k) => uci.unset(UCI_PACKAGE, sectionId, k));
    }
    if (st !== 'wdtt') {
      [
        'wdtt_native',
        'peer',
        'qwdtt_mode',
        'wdtt_workers',
        'wdtt_mtu',
        'warp_flow_device_id',
      ].forEach((k) => uci.unset(UCI_PACKAGE, sectionId, k));
      if (st !== 'csqtt') {
        uci.unset(UCI_PACKAGE, sectionId, 'warp_flow_uri');
      }
    }
    if (st !== 'warp_auto') {
      [
        'warp_auto_protocol',
        'warp_auto_count',
        'warp_auto_interval_mins',
        'warp_auto_scanner',
        ...(Array.isArray(main.WARP_AUTO_OVERRIDE_OPTION_KEYS)
          ? main.WARP_AUTO_OVERRIDE_OPTION_KEYS
          : []),
        'warp_auto_custom_targets',
        'warp_auto_conservative',
        'warp_auto_replace_degraded',
        'warp_auto_pinned_slots',
        'warp_auto_include_colos',
        'warp_auto_exclude_colos',
        'warp_auto_include_colo_countries',
        'warp_auto_exclude_colo_countries',
        'warp_auto_include_exit_countries',
        'warp_auto_exclude_exit_countries',
        'warp_auto_min_data_kb',
        'warp_auto_check_youtube',
        'warp_auto_check_discord',
        'warp_auto_check_telegram',
        'warp_auto_check_custom_url',
        'warp_auto_services',
        'warp_auto_match_mode',
        'warp_auto_resource_tier',
      ].forEach((k) => uci.unset(UCI_PACKAGE, sectionId, k));
    }
  };

  if (!warpAutoSupported) {
    o = section.taboption(
      'general',
      form.DummyValue,
      '_warp_auto_light_notice',
      _tr('Редакция Tachyon Light', 'Tachyon Light Edition'),
    );
    o.modalonly = true;
    o.depends('source_type', 'warp_auto');
    o.cfgvalue = () =>
      _tr(
        'WARP Auto отключён в редакции Tachyon Light. Все сохранённые настройки сохраняются без потерь и автоматически возобновятся после возврата на Full.',
        'WARP Auto is paused in Tachyon Light. Saved pool and service settings are preserved losslessly until you switch back to Full.',
      );
  }

  o = section.taboption(
    'general',
    form.DummyValue,
    '_used_in',
    _('Used in Sections'),
  );
  o.modalonly = false;
  o.cfgvalue = function (sectionId) {
    const used = [];
    (uci.sections(UCI_PACKAGE, 'section') || []).forEach((s) => {
      const sid = s['.name'];
      if (sid && asArray(s.outbound_source_refs).includes(sectionId)) {
        used.push(s.label || s.name || sid);
      }
    });
    return used.length ? used.join(', ') : '—';
  };

  o = section.taboption(
    'general',
    form.DynamicList,
    '_target_sections',
    _('Used in Sections'),
    _(
      'Optional: select which routing Sections directly use this connection (you can also pick connections inside each Section).',
    ),
  );
  o.modalonly = true;
  o.load = function (sectionId) {
    this.keylist = [];
    this.vallist = [];
    const used = [];
    (uci.sections(UCI_PACKAGE, 'section') || []).forEach((s) => {
      const sid = s['.name'];
      if (!sid) return;
      this.value(sid, s.label || s.name || sid);
      if (asArray(s.outbound_source_refs).includes(sectionId)) {
        used.push(sid);
      }
    });
    return used;
  };
  o.cfgvalue = function (sectionId) {
    const used = [];
    (uci.sections(UCI_PACKAGE, 'section') || []).forEach((s) => {
      const sid = s['.name'];
      if (sid && asArray(s.outbound_source_refs).includes(sectionId)) {
        used.push(sid);
      }
    });
    return used;
  };
  o.write = function (sectionId, value) {
    const want = new Set(asArray(value));
    const srcUrls = new Set(
      [
        String(uci.get(UCI_PACKAGE, sectionId, 'url') || '').trim(),
        ...asArray(uci.get(UCI_PACKAGE, sectionId, 'subscription_urls')).map(
          (u) => String(u || '').trim(),
        ),
      ].filter(Boolean),
    );
    (uci.sections(UCI_PACKAGE, 'section') || []).forEach((s) => {
      const sid = s['.name'];
      if (!sid) return;
      const cur = asArray(s.outbound_source_refs);
      const has = cur.includes(sectionId);
      if (want.has(sid) && !has) {
        uci.set(UCI_PACKAGE, sid, 'outbound_source_refs', [...cur, sectionId]);
      } else if (!want.has(sid) && has) {
        const next = cur.filter((id) => id !== sectionId);
        if (next.length)
          uci.set(UCI_PACKAGE, sid, 'outbound_source_refs', next);
        else uci.unset(UCI_PACKAGE, sid, 'outbound_source_refs');
        if (srcUrls.size > 0) {
          (uci.sections(UCI_PACKAGE, 'subscription_url') || []).forEach(
            (sub) => {
              const subId = sub ? sub['.name'] : null;
              if (
                subId &&
                String(sub.section || '').trim() === sid &&
                srcUrls.has(String(sub.url || '').trim())
              ) {
                uci.remove(UCI_PACKAGE, subId);
              }
            },
          );
        }
      }
    });
  };
  o.remove = function (sectionId) {
    this.write(sectionId, []);
  };
  if (typeof main.attachSearchableMultiSelectToOption === 'function') {
    main.attachSearchableMultiSelectToOption(o);
  }

  o = section.taboption(
    'general',
    form.DynamicList,
    '_target_groups',
    _('Used in Outbound Groups'),
    _(
      'Optional: select which Reusable Outbound Server Groups include this connection source in their pool.',
    ),
  );
  o.modalonly = true;
  o.load = function (sectionId) {
    this.keylist = [];
    this.vallist = [];
    const used = [];
    (uci.sections(UCI_PACKAGE, 'outbound_group') || []).forEach((g) => {
      const gid = g['.name'];
      if (!gid) return;
      this.value(gid, g.name || g.label || gid);
      if (asArray(g.source_refs).includes(sectionId)) {
        used.push(gid);
      }
    });
    return used;
  };
  o.cfgvalue = function (sectionId) {
    const used = [];
    (uci.sections(UCI_PACKAGE, 'outbound_group') || []).forEach((g) => {
      const gid = g['.name'];
      if (gid && asArray(g.source_refs).includes(sectionId)) {
        used.push(gid);
      }
    });
    return used;
  };
  o.write = function (sectionId, value) {
    const want = new Set(asArray(value));
    (uci.sections(UCI_PACKAGE, 'outbound_group') || []).forEach((g) => {
      const gid = g['.name'];
      if (!gid) return;
      const cur = asArray(g.source_refs);
      const has = cur.includes(sectionId);
      if (want.has(gid) && !has) {
        uci.set(UCI_PACKAGE, gid, 'source_refs', [...cur, sectionId]);
      } else if (!want.has(gid) && has) {
        const next = cur.filter((id) => id !== sectionId);
        if (next.length) uci.set(UCI_PACKAGE, gid, 'source_refs', next);
        else uci.unset(UCI_PACKAGE, gid, 'source_refs');
      }
    });
  };
  o.remove = function (sectionId) {
    this.write(sectionId, []);
  };
  if (typeof main.attachSearchableMultiSelectToOption === 'function') {
    main.attachSearchableMultiSelectToOption(o);
  }

  o = section.taboption('general', form.DummyValue, '_summary', _('Details'));
  o.modalonly = false;
  o.rawhtml = true;
  o.cfgvalue = function (sectionId) {
    const stype = String(
      uci.get(UCI_PACKAGE, sectionId, 'source_type') || 'subscription',
    ).toLowerCase();
    if (stype === 'amnezia_premium') {
      return buildAmneziaPremiumSummaryBadgesHtml(sectionId);
    }
    const text = summarizeOutboundSource(sectionId);
    const subUrls = asArray(
      uci.get(UCI_PACKAGE, sectionId, 'subscription_urls'),
    );
    const fullUrl =
      uci.get(UCI_PACKAGE, sectionId, 'url') || subUrls.join(', ') || text;
    return `<span style="display:inline-block;max-width:340px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;vertical-align:bottom;" title="${escapeHtml(fullUrl)}">${escapeHtml(text)}</span>`;
  };
  o.textvalue = function (sectionId) {
    return this.cfgvalue(sectionId);
  };

  // ── 1. Subscription URL ───────────────────────────────────────────────────
  o = section.taboption(
    'general',
    form.Value,
    'url',
    _('Subscription URL'),
    _('HTTP/HTTPS subscription link imported into the global connection pool.'),
  );
  o.modalonly = true;
  o.placeholder = 'https://example.com/sub';
  o.depends('source_type', 'subscription');
  o.cfgvalue = function (section_id: string) {
    const val = uci.get('tachyon', section_id, 'url');
    if (val) return val;
    const subUrls = asArray(
      uci.get('tachyon', section_id, 'subscription_urls'),
    );
    if (subUrls.length > 0) return subUrls[0];
    const st = uci.get('tachyon', section_id, 'source_type') || 'subscription';
    const nm = String(uci.get('tachyon', section_id, 'name') || '').trim();
    if (
      st === 'subscription' &&
      (/^https?:\/\//i.test(nm) || /^(happ:\/\/)?crypt[2-5]?\//i.test(nm))
    ) {
      uci.set('tachyon', section_id, 'url', nm);
      return nm;
    }
    return '';
  };
  o.write = function (section_id: string, value: string) {
    const trimmed = String(value || '').trim();
    if (trimmed) {
      uci.set('tachyon', section_id, 'url', trimmed);
      const existingList = asArray(
        uci.get('tachyon', section_id, 'subscription_urls'),
      );
      if (existingList.length <= 1) {
        uci.set('tachyon', section_id, 'subscription_urls', [trimmed]);
      } else if (!existingList.includes(trimmed)) {
        uci.set('tachyon', section_id, 'subscription_urls', [
          trimmed,
          ...existingList.slice(1),
        ]);
      }
    } else {
      uci.unset('tachyon', section_id, 'url');
      uci.unset('tachyon', section_id, 'subscription_urls');
    }
  };
  o.remove = function (section_id: string) {
    uci.unset('tachyon', section_id, 'url');
    uci.unset('tachyon', section_id, 'subscription_urls');
  };

  o = section.taboption(
    'general',
    form.DummyValue,
    '_subscription_benchmark',
    _tr('Быстрый бенчмарк узлов', 'Node Benchmark'),
    _tr(
      'Выполняет быстрый замер доступности и задержки всех узлов источника через встроенный benchmark движка.',
      'Runs a fast parallel connectivity and latency benchmark across nodes in this source via the core CLI.',
    ),
  );
  o.modalonly = true;
  o.depends('source_type', 'subscription');
  o.depends('source_type', 'proxy_links');
  o.cfgvalue = function () {
    return '';
  };
  o.renderWidget = function (sectionId) {
    const wrap = E('div', {
      style: 'display:flex;flex-direction:column;gap:8px;',
    });
    const outBox = E('div', {
      style:
        'font-size:12px;line-height:1.45;font-variant-numeric:tabular-nums;max-height:220px;overflow:auto;',
    });
    const runBtn = E(
      'button',
      {
        type: 'button',
        class: 'btn cbi-button cbi-button-action',
        style: 'align-self:flex-start;',
        click: async () => {
          runBtn.disabled = true;
          runBtn.textContent = _tr('Тестирование...', 'Benchmarking...');
          outBox.textContent = _tr(
            'Выполняется замер узлов...',
            'Probing subscription nodes...',
          );
          try {
            const payload = { source: sectionId, top: 20 };
            let data: any = null;
            if (typeof fetch === 'function') {
              try {
                const res = await fetch('/api/sources/benchmark', {
                  method: 'POST',
                  credentials: 'same-origin',
                  headers: { 'Content-Type': 'application/json' },
                  body: JSON.stringify(payload),
                });
                const json = await res.json().catch(() => null);
                if (res.ok && json) data = json;
                else if (json?.error) throw new Error(json.error);
              } catch (err) {
                if (typeof fs?.exec !== 'function') throw err;
              }
            }
            if (!data && typeof fs?.exec === 'function') {
              const execRes = await fs.exec('/usr/bin/tachyon', [
                'subscription_benchmark',
                JSON.stringify(payload),
              ]);
              if (execRes?.stdout) {
                data = JSON.parse(execRes.stdout);
              }
            }
            const rows: any[] = Array.isArray(data?.results)
              ? data.results
              : Array.isArray(data?.nodes)
                ? data.nodes
                : Array.isArray(data?.entries)
                  ? data.entries
                  : [];
            if (!rows.length) {
              outBox.textContent =
                (data && (data.error || data.message)) ||
                _tr(
                  'Узлы не найдены или недоступны.',
                  'No benchmark results returned.',
                );
            } else {
              const table = E(
                'table',
                { class: 'table', style: 'width:100%;' },
                [
                  E('tr', { class: 'tr table-titles' }, [
                    E('th', { class: 'th' }, _tr('Узел', 'Node')),
                    E('th', { class: 'th' }, _tr('Протокол', 'Type')),
                    E('th', { class: 'th' }, _tr('Задержка', 'Latency')),
                    E('th', { class: 'th' }, _tr('Статус', 'Status')),
                  ]),
                  ...rows.slice(0, 20).map((r: any) => {
                    const lat =
                      typeof r.delay_ms === 'number'
                        ? `${Math.round(r.delay_ms)} ms`
                        : typeof r.rtt_ms === 'number'
                          ? `${Math.round(r.rtt_ms)} ms`
                          : typeof r.latency_ms === 'number'
                            ? `${Math.round(r.latency_ms)} ms`
                            : '—';
                    const ok = r.ok !== false && !r.error;
                    return E('tr', { class: 'tr' }, [
                      E('td', { class: 'td' }, String(r.tag || r.name || '—')),
                      E(
                        'td',
                        { class: 'td' },
                        String(r.type || r.protocol || '—'),
                      ),
                      E('td', { class: 'td' }, lat),
                      E(
                        'td',
                        {
                          class: 'td',
                          style: ok
                            ? 'color:var(--tachyon-success,#16a34a);font-weight:600;'
                            : 'color:var(--tachyon-danger,#dc2626);',
                        },
                        ok ? 'OK' : String(r.error || 'FAIL'),
                      ),
                    ]);
                  }),
                ],
              );
              outBox.replaceChildren(table);
            }
          } catch (err: any) {
            outBox.textContent =
              err?.message ||
              _tr('Ошибка выполнения бенчмарка.', 'Benchmark failed.');
          } finally {
            runBtn.disabled = false;
            runBtn.textContent = _tr('Быстрый тест узлов', 'Benchmark Nodes');
          }
        },
      },
      _tr('Быстрый тест узлов', 'Benchmark Nodes'),
    );
    wrap.appendChild(runBtn);
    wrap.appendChild(outBox);
    return wrap;
  };

  o = section.taboption(
    'general',
    form.DynamicList,
    'merged_subscription_ids',
    _('Merged Subscriptions'),
    _(
      'Optional: combine nodes from additional subscription sources into this subscription.',
    ),
  );
  o.modalonly = true;
  o.depends('source_type', 'subscription');
  o.load = function (sectionId: string) {
    this.keylist = [];
    this.vallist = [];
    (uci.sections(UCI_PACKAGE, 'outbound_source') || []).forEach((s) => {
      const sid = s['.name'];
      if (!sid || sid === sectionId) return;
      const stype = String(s.source_type || 'subscription').toLowerCase();
      if (stype !== 'subscription') return;
      this.value(sid, s.name || s.label || sid);
    });
    return asArray(uci.get(UCI_PACKAGE, sectionId, 'merged_subscription_ids'));
  };
  if (typeof main.attachSearchableMultiSelectToOption === 'function') {
    main.attachSearchableMultiSelectToOption(o);
  }

  o = section.taboption(
    'general',
    form.Flag,
    'prefix_nodes',
    _('Add Prefix to Server Names'),
    _(
      'Prepend a custom badge/prefix to every server imported from this subscription.',
    ),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'subscription');
  o.depends('source_type', 'amnezia_premium');
  o.cfgvalue = function (sectionId) {
    const explicit = uci.get(UCI_PACKAGE, sectionId, 'prefix_nodes');
    if (explicit !== undefined && explicit !== null && explicit !== '')
      return explicit;
    return uci.get(UCI_PACKAGE, sectionId, 'node_prefix') ? '1' : '0';
  };

  o = section.taboption(
    'general',
    form.Value,
    'node_prefix',
    _('Server Name Prefix'),
    _(
      "Prefix prepended to servers from this subscription (e.g. 'Unlim') so Outbound Groups and Balancers can filter by prefix.",
    ),
  );
  o.modalonly = true;
  o.placeholder = _('e.g. Unlim');
  o.depends({ source_type: 'subscription', prefix_nodes: '1' });
  o.depends({ source_type: 'amnezia_premium', prefix_nodes: '1' });

  o = section.taboption(
    'general',
    form.Value,
    'node_prefix_bg',
    _('Prefix Badge Background Color'),
    _(
      'Select a preset background color or enter any HEX/CSS color (leave empty for automatic palette)',
    ),
  );
  o.modalonly = true;
  o.placeholder = '#dbeafe';
  o.depends({ source_type: 'subscription', prefix_nodes: '1' });
  o.depends({ source_type: 'amnezia_premium', prefix_nodes: '1' });

  o = section.taboption(
    'general',
    form.Value,
    'node_prefix_color',
    _('Prefix Badge Text Color'),
    _(
      'Select a preset text color or enter any HEX/CSS color (leave empty for automatic palette)',
    ),
  );
  o.modalonly = true;
  o.placeholder = '#1e40af';
  o.depends({ source_type: 'subscription', prefix_nodes: '1' });
  o.depends({ source_type: 'amnezia_premium', prefix_nodes: '1' });

  o = section.taboption(
    'general',
    form.DummyValue,
    '_prefix_color_presets',
    _('Prefix Color Presets'),
    _(
      'Click a ready-made badge theme or use the color pickers to set background and text colors',
    ),
  );
  o.modalonly = true;
  o.depends({ source_type: 'subscription', prefix_nodes: '1' });
  o.depends({ source_type: 'amnezia_premium', prefix_nodes: '1' });
  o.cfgvalue = function (sectionId) {
    const wrap = E('div', {
      style: 'display: flex; flex-wrap: wrap; gap: 6px; align-items: center;',
    });
    PREFIX_COLOR_PRESETS.forEach((preset) => {
      const btn = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button',
          style: `padding: 2px 10px; font-size: 12px; border-radius: 999px; ${
            preset.bg
              ? `background:${preset.bg};color:${preset.color};border-color:${preset.color};`
              : ''
          }`,
          click: () => {
            setModalFieldValue(section, sectionId, 'node_prefix_bg', preset.bg);
            setModalFieldValue(
              section,
              sectionId,
              'node_prefix_color',
              preset.color,
            );
          },
        },
        preset.label,
      );
      wrap.appendChild(btn);
    });
    return wrap;
  };

  o = section.taboption(
    'general',
    form.Flag,
    'subscription_update_enabled',
    _('Auto-update Subscription'),
    _('Update this subscription automatically'),
  );
  o.modalonly = true;
  o.default = '1';
  o.depends('source_type', 'subscription');
  o.depends('source_type', 'amnezia_premium');

  o = section.taboption(
    'general',
    form.Value,
    'subscription_update_interval',
    _('Update Interval'),
    _('Use duration format like 1d, 12h or 30m'),
  );
  o.modalonly = true;
  o.default = '1h';
  o.placeholder = '1h';
  o.depends({
    source_type: 'subscription',
    subscription_update_enabled: '1',
  });
  o.depends({
    source_type: 'amnezia_premium',
    subscription_update_enabled: '1',
  });

  o = section.taboption(
    'general',
    form.Value,
    'subscription_update_jitter',
    _('Update Interval Randomization (Jitter)'),
    _(
      'Add a randomized offset to automatic subscription updates (e.g. 15%, 25%, or 15m) so updates do not fire at fixed clock intervals.',
    ),
  );
  o.modalonly = true;
  o.default = '';
  o.placeholder = _('Disabled (Exact interval)');
  o.value('', _('Disabled (Exact interval)'));
  o.value('15%', _('±15% (Recommended — spreads auto-update load)'));
  o.value('25%', _('±25% (Medium randomization)'));
  o.value('40%', _('±40% (High randomization)'));
  o.depends({
    source_type: 'subscription',
    subscription_update_enabled: '1',
  });
  o.depends({
    source_type: 'amnezia_premium',
    subscription_update_enabled: '1',
  });

  o = section.taboption(
    'general',
    form.Flag,
    'download_via_proxy_enabled',
    _('Download Subscription via Proxy Section'),
    _('Download subscriptions via the selected section'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'subscription');
  o.depends('source_type', 'amnezia_premium');

  o = section.taboption(
    'general',
    form.ListValue,
    'download_via_proxy_section',
    _('Proxy Section for Download'),
    _('Select a section for downloading this subscription'),
  );
  o.modalonly = true;
  o.depends({
    source_type: 'subscription',
    download_via_proxy_enabled: '1',
  });
  o.depends({
    source_type: 'amnezia_premium',
    download_via_proxy_enabled: '1',
  });
  o.load = function (sectionId) {
    this.keylist = [];
    this.vallist = [];
    (uci.sections(UCI_PACKAGE, 'section') || []).forEach((s) => {
      const sid = s['.name'];
      if (sid) this.value(sid, s.label || s.name || sid);
    });
    return uci.get(UCI_PACKAGE, sectionId, 'download_via_proxy_section');
  };

  // ── 2. Proxy Share Links ──────────────────────────────────────────────────
  const getSourceProxyLinks = (sectionId) => {
    const items = [
      ...asArray(uci.get(UCI_PACKAGE, sectionId, 'proxy_links')),
      ...asArray(uci.get(UCI_PACKAGE, sectionId, 'selector_proxy_links')),
      ...String(uci.get(UCI_PACKAGE, sectionId, 'proxy_links_text') || '')
        .split(/\r?\n/)
        .map((s) => s.trim())
        .filter(Boolean),
      ...String(
        uci.get(UCI_PACKAGE, sectionId, 'selector_proxy_links_text') || '',
      )
        .split(/\r?\n/)
        .map((s) => s.trim())
        .filter(Boolean),
    ];
    if (items.length === 0) {
      const nm = String(uci.get(UCI_PACKAGE, sectionId, 'name') || '').trim();
      if (isProxyShareLinkUri(nm)) {
        uci.set(UCI_PACKAGE, sectionId, 'proxy_links', [nm]);
        return [nm];
      }
    }
    return Array.from(new Set(items));
  };

  const bulkModeSections = new Set<string>();

  o = section.taboption(
    'general',
    form.DynamicList,
    'proxy_links',
    _('Proxy Share Links'),
    _(
      'vless://, vmess://, trojan://, ss://, hysteria2://, tuic://, anytls://, naive+https://, mieru://, snell://, trusttunnel://, etc.',
    ),
  );
  o.modalonly = true;
  o.depends('source_type', 'proxy_links');
  o.cfgvalue = function (sectionId) {
    const all = getSourceProxyLinks(sectionId);
    if (all.length > 50) {
      bulkModeSections.add(sectionId);
      return [];
    }
    bulkModeSections.delete(sectionId);
    return all;
  };
  o.formvalue = function (sectionId) {
    const base = form.DynamicList.prototype.formvalue.apply(this, arguments);
    const list = Array.isArray(base) ? [...base] : base ? [String(base)] : [];
    const seen = new Set(list);
    try {
      const fieldId = this.cbid(sectionId);
      const wrap =
        typeof document !== 'undefined'
          ? document.getElementById(fieldId) ||
            document.querySelector(`[data-field="${fieldId}"]`)
          : null;
      if (wrap) {
        const textInputs = wrap.querySelectorAll('input[type="text"]');
        textInputs.forEach((inp) => {
          const val = String(inp.value || '').trim();
          if (val && !seen.has(val)) {
            seen.add(val);
            list.push(val);
          }
        });
      }
    } catch (_e) {}
    return list;
  };
  o.write = function (sectionId, value) {
    const list = asArray(value);
    if (list.length) {
      const next = bulkModeSections.has(sectionId)
        ? Array.from(new Set([...getSourceProxyLinks(sectionId), ...list]))
        : list;
      uci.set(UCI_PACKAGE, sectionId, 'proxy_links', next);
      uci.unset(UCI_PACKAGE, sectionId, 'proxy_links_text');
      uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links_text');
      uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links');
    }
  };
  o.remove = function (sectionId) {
    if (bulkModeSections.has(sectionId)) {
      try {
        const bulkId = `cbid.${UCI_PACKAGE}.${sectionId}._proxy_links_bulk`;
        const bulkEl =
          typeof document !== 'undefined'
            ? document.getElementById(`widget.${bulkId}`) ||
              document.querySelector(`textarea[name="${bulkId}"]`) ||
              document.querySelector(`[data-field="${bulkId}"] textarea`)
            : null;
        if (bulkEl && String(bulkEl.value || '').trim()) {
          return;
        }
      } catch (_e) {}
    }
    uci.unset(UCI_PACKAGE, sectionId, 'proxy_links');
    uci.unset(UCI_PACKAGE, sectionId, 'proxy_links_text');
    uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links_text');
    uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links');
  };

  o = section.taboption(
    'general',
    form.TextValue,
    '_proxy_links_bulk',
    _('Bulk Paste Share Links (Multiline)'),
    _(
      'Optionally paste multiple share links (one per line); they will be merged into Proxy Share Links on save.',
    ),
  );
  o.modalonly = true;
  o.rows = 8;
  o.depends('source_type', 'proxy_links');
  o.cfgvalue = function (sectionId) {
    const all = getSourceProxyLinks(sectionId);
    return all.length > 50 ? all.join('\n') : '';
  };
  o.write = function (sectionId, value) {
    const lines = String(value || '')
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (lines.length) {
      const existing = getSourceProxyLinks(sectionId);
      const merged =
        bulkModeSections.has(sectionId) || existing.length > 50
          ? Array.from(new Set(lines))
          : Array.from(new Set([...existing, ...lines]));
      uci.set(UCI_PACKAGE, sectionId, 'proxy_links', merged);
      uci.unset(UCI_PACKAGE, sectionId, 'proxy_links_text');
      uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links_text');
      uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links');
    } else if (bulkModeSections.has(sectionId)) {
      uci.unset(UCI_PACKAGE, sectionId, 'proxy_links');
      uci.unset(UCI_PACKAGE, sectionId, 'proxy_links_text');
      uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links_text');
      uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links');
    }
  };
  o.remove = function (sectionId) {
    if (!bulkModeSections.has(sectionId)) return;
    try {
      const listId = `cbid.${UCI_PACKAGE}.${sectionId}.proxy_links`;
      const listWrap =
        typeof document !== 'undefined'
          ? document.getElementById(listId) ||
            document.querySelector(`[data-field="${listId}"]`)
          : null;
      if (listWrap) {
        const hasItems = Array.from(
          listWrap.querySelectorAll('input[type="text"]'),
        ).some((inp) => String(inp.value || '').trim());
        if (hasItems) return;
      }
    } catch (_e) {}
    uci.unset(UCI_PACKAGE, sectionId, 'proxy_links');
    uci.unset(UCI_PACKAGE, sectionId, 'proxy_links_text');
    uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links_text');
    uci.unset(UCI_PACKAGE, sectionId, 'selector_proxy_links');
  };

  // ── 3. Amnezia / AmneziaWG Multi-Config (vpn:// or .conf files) ───────────
  const amneziaDraftBySection = new Map<string, string[]>();
  const amneziaAppendModeBySection = new Map<string, boolean>();
  const amneziaRendererBySection = new Map<string, () => void>();

  function getAmneziaCurrentDraft(sectionId: string): string[] {
    if (amneziaDraftBySection.has(sectionId)) {
      return amneziaDraftBySection.get(sectionId) || [];
    }
    const stored = asRawList(
      uci.get(UCI_PACKAGE, sectionId, 'amnezia_configs'),
    );
    if (stored.length > 0) {
      return stored;
    }
    const legacyText = String(
      uci.get(UCI_PACKAGE, sectionId, 'amnezia_conf_text') || '',
    ).trim();
    if (!legacyText) return [];
    const name = uci.get(UCI_PACKAGE, sectionId, 'name') || sectionId;
    return main.splitAmneziaTextEntries(legacyText, name).entries;
  }

  o = section.taboption(
    'general',
    form.Button,
    '_load_amnezia_confs',
    _('Upload WireGuard / AmneziaWG .conf Files'),
    _('Load .conf file(s) from your computer into this source.'),
  );
  o.modalonly = true;
  o.inputtitle = _('Load .conf File(s)');
  o.inputstyle = 'action';
  o.depends('source_type', 'amnezia_config');
  o.onclick = function (_ev, sectionId) {
    const fileInput = document.createElement('input');
    fileInput.type = 'file';
    fileInput.accept = '.conf,.wg,.txt';
    fileInput.multiple = true;
    fileInput.style.display = 'none';
    document.body.appendChild(fileInput);
    fileInput.addEventListener('change', () => {
      const files = Array.from(fileInput.files || []);
      if (!files.length) {
        document.body.removeChild(fileInput);
        return;
      }
      Promise.all(
        files.map(
          (file) =>
            new Promise<{ name: string; config: string } | null>((resolve) => {
              const reader = new FileReader();
              reader.onload = (e) =>
                resolve({
                  name: file.name.replace(/\.(conf|wg|txt)$/i, ''),
                  config: String((e.target && e.target.result) || '')
                    .replace(/\r\n?/g, '\n')
                    .trim(),
                });
              reader.onerror = () => resolve(null);
              reader.readAsText(file);
            }),
        ),
      ).then((loaded) => {
        const valid = loaded.filter(
          (item): item is { name: string; config: string } =>
            Boolean(item && item.config),
        );
        if (valid.length) {
          const appendMode = Boolean(amneziaAppendModeBySection.get(sectionId));
          const cur = getAmneziaCurrentDraft(sectionId);
          const next = main.applyAmneziaFileUpload({
            currentConfigs: cur,
            loadedFiles: valid,
            appendMode,
          });
          amneziaDraftBySection.set(sectionId, next);
          if (next.length) {
            uci.set(UCI_PACKAGE, sectionId, 'amnezia_configs', next);
          } else {
            uci.unset(UCI_PACKAGE, sectionId, 'amnezia_configs');
          }
          uci.unset(UCI_PACKAGE, sectionId, 'amnezia_conf_text');
          setModalFieldValue(section, sectionId, 'amnezia_conf_text', '');
          const rerender = amneziaRendererBySection.get(sectionId);
          if (rerender) rerender();
          ui.addNotification(
            null,
            E('p', _('Loaded %d configuration file(s).').format(valid.length)),
            'info',
          );
        }
        document.body.removeChild(fileInput);
      });
    });
    fileInput.click();
  };

  function validateAmneziaVpnLink(link: string): string | true {
    const vr = main.validateVpnUrl(main.compactVpnUri(link));
    return vr.valid
      ? true
      : vr.message ||
          _('Invalid vpn:// link; use a WG/AWG .conf or Amnezia export');
  }

  function normalizeAmneziaConfigEntry(
    rawEntry: unknown,
    defaultName: string,
  ): string[] {
    const trimmed = String(rawEntry || '').trim();
    if (!trimmed) return [];
    if (trimmed.startsWith('{')) {
      try {
        const parsed = JSON.parse(trimmed);
        if (
          parsed &&
          typeof parsed === 'object' &&
          typeof parsed.config === 'string' &&
          parsed.config.trim()
        ) {
          return [trimmed];
        }
      } catch (_e) {
        // Not valid JSON; fall through to text/URI splitting
      }
    }
    const normalized = trimmed.replace(/\r\n?/g, '\n');
    if (
      trimmed.startsWith('vpn://') &&
      !normalized.toLowerCase().includes('[interface]') &&
      !/\n\s*vpn:\/\//i.test(normalized)
    ) {
      return [main.compactVpnUri(trimmed)];
    }
    const split = main.splitAmneziaTextEntries(normalized, defaultName);
    return split.entries.length ? split.entries : [main.compactVpnUri(trimmed)];
  }

  o = section.taboption(
    'general',
    form.DynamicList,
    'amnezia_configs',
    _('Amnezia / AmneziaWG Configurations'),
    _(
      'Active tunnel configurations in this source. Pasting or uploading replaces the list unless append mode is enabled.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.depends('source_type', 'amnezia_config');
  o.cfgvalue = function (sectionId) {
    const stored = asRawList(
      uci.get(UCI_PACKAGE, sectionId, 'amnezia_configs'),
    );
    if (stored.length > 0) return stored;
    const legacyText = String(
      uci.get(UCI_PACKAGE, sectionId, 'amnezia_conf_text') || '',
    ).trim();
    if (!legacyText) return [];
    const name = uci.get(UCI_PACKAGE, sectionId, 'name') || sectionId;
    return normalizeAmneziaConfigEntry(legacyText, name);
  };
  o.renderWidget = function (sectionId, _optionIndex, cfgvalue) {
    const initial = main.dedupeAmneziaEntries(asRawList(cfgvalue));
    amneziaDraftBySection.set(sectionId, initial);
    if (!amneziaAppendModeBySection.has(sectionId)) {
      amneziaAppendModeBySection.set(sectionId, false);
    }

    const root = E('div', {
      class: 'tachyon-awg-config-manager',
      style: 'display:flex;flex-direction:column;gap:8px;width:100%;',
    });
    const listWrap = E('div', {
      style: 'display:flex;flex-direction:column;gap:6px;',
    });

    const syncDraftToUci = (nextList: string[]) => {
      const deduped = main.dedupeAmneziaEntries(nextList);
      amneziaDraftBySection.set(sectionId, deduped);
      if (deduped.length > 0) {
        uci.set(UCI_PACKAGE, sectionId, 'amnezia_configs', deduped);
      } else {
        uci.unset(UCI_PACKAGE, sectionId, 'amnezia_configs');
      }
      return deduped;
    };

    const renderList = () => {
      const items = amneziaDraftBySection.get(sectionId) || [];
      listWrap.innerHTML = '';
      if (!items.length) {
        listWrap.appendChild(
          E(
            'div',
            {
              style:
                'padding:10px 12px;border:1px dashed var(--border, rgba(255,255,255,0.14));border-radius:6px;font-size:12px;color:var(--text3, #9ca3af);',
            },
            _tr(
              'Нет сохранённых конфигов. Вставьте текст .conf или vpn:// в поле ниже.',
              'No saved configurations yet. Paste a .conf or vpn:// link below.',
            ),
          ),
        );
        return;
      }

      items.forEach((rawItem, idx) => {
        const meta = main.parseAmneziaEntryMeta(rawItem, idx);
        const isPrimary = idx === 0;
        const card = E('div', {
          class: 'tachyon-awg-config-card',
          style: `display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:8px;padding:8px 10px;border-radius:6px;background:var(--surface, rgba(255,255,255,0.03));border:1px solid ${
            isPrimary
              ? 'var(--accent, #0a84ff)'
              : 'var(--border, rgba(255,255,255,0.12))'
          };`,
        });

        const infoCol = E('div', {
          style:
            'display:flex;flex-wrap:wrap;align-items:center;gap:6px;min-width:0;flex:1 1 220px;',
        });
        infoCol.appendChild(
          E(
            'span',
            {
              style: `font-variant-numeric:tabular-nums;font-size:11px;font-weight:600;padding:2px 6px;border-radius:4px;${
                isPrimary
                  ? 'background:rgba(10,132,255,0.16);color:var(--accent, #409cff);'
                  : 'background:rgba(255,255,255,0.06);color:var(--text3, #9ca3af);'
              }`,
            },
            isPrimary ? `#1 · ${_tr('Активный', 'Active')}` : `#${idx + 1}`,
          ),
        );
        infoCol.appendChild(
          E(
            'span',
            {
              style:
                'font-size:12px;font-weight:600;color:var(--text, #f4f4f5);word-break:break-word;',
            },
            meta.name,
          ),
        );
        if (meta.endpoint) {
          infoCol.appendChild(
            E(
              'code',
              {
                style:
                  'font-size:11px;font-variant-numeric:tabular-nums;padding:1px 6px;border-radius:4px;background:rgba(0,0,0,0.22);color:var(--text2, #d4d4d8);',
              },
              meta.endpoint,
            ),
          );
        }
        infoCol.appendChild(
          E(
            'span',
            {
              style:
                'font-size:11px;padding:1px 6px;border-radius:4px;border:1px solid var(--border, rgba(255,255,255,0.12));color:var(--text3, #9ca3af);',
            },
            meta.protocol,
          ),
        );

        const actionsCol = E('div', {
          style: 'display:flex;align-items:center;gap:6px;flex-shrink:0;',
        });
        if (!isPrimary) {
          actionsCol.appendChild(
            E(
              'button',
              {
                type: 'button',
                class: 'btn cbi-button',
                style: 'padding:3px 8px;min-height:26px;font-size:11px;',
                click: (ev) => {
                  ev.preventDefault();
                  const updated = main.promoteAmneziaEntryToPrimary(
                    amneziaDraftBySection.get(sectionId) || [],
                    idx,
                  );
                  syncDraftToUci(updated);
                  renderList();
                },
              },
              _tr('Сделать основным', 'Set active'),
            ),
          );
        }
        actionsCol.appendChild(
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button cbi-button-remove',
              style: 'padding:3px 8px;min-height:26px;font-size:11px;',
              click: (ev) => {
                ev.preventDefault();
                const updated = main.removeAmneziaEntryAt(
                  amneziaDraftBySection.get(sectionId) || [],
                  idx,
                );
                syncDraftToUci(updated);
                renderList();
              },
            },
            _tr('Удалить', 'Remove'),
          ),
        );

        card.appendChild(infoCol);
        card.appendChild(actionsCol);
        listWrap.appendChild(card);
      });
    };

    amneziaRendererBySection.set(sectionId, renderList);
    renderList();

    const appendCheckbox = E('input', {
      type: 'checkbox',
      style: 'margin:0;',
      checked: amneziaAppendModeBySection.get(sectionId) ? '' : null,
      change: (ev) => {
        const input = ev.currentTarget as HTMLInputElement;
        amneziaAppendModeBySection.set(sectionId, Boolean(input.checked));
      },
    });
    const appendRow = E(
      'label',
      {
        style:
          'display:inline-flex;align-items:center;gap:8px;font-size:12px;color:var(--text2, #d4d4d8);cursor:pointer;user-select:none;',
      },
      [
        appendCheckbox,
        E(
          'span',
          {},
          _tr(
            'Добавлять новые конфиги в список (не заменять текущие)',
            'Append new configs to list instead of replacing',
          ),
        ),
      ],
    );

    root.appendChild(listWrap);
    root.appendChild(appendRow);
    return root;
  };
  o.formvalue = function (sectionId) {
    if (amneziaDraftBySection.has(sectionId)) {
      return amneziaDraftBySection.get(sectionId) || [];
    }
    return asRawList(this.cfgvalue(sectionId));
  };
  o.validate = function (_sectionId, value) {
    const items = Array.isArray(value)
      ? value
      : value !== undefined && value !== null
        ? [value]
        : [];
    for (const rawItem of items) {
      const trimmed = String(rawItem || '').trim();
      if (!trimmed) continue;
      if (trimmed.startsWith('{')) {
        let parsed: any = null;
        try {
          parsed = JSON.parse(trimmed);
        } catch (_e) {
          return _(
            'Invalid Amnezia configuration JSON: expected {name, config}.',
          );
        }
        if (
          !parsed ||
          typeof parsed !== 'object' ||
          typeof parsed.config !== 'string' ||
          !parsed.config.trim()
        ) {
          return _(
            'Invalid Amnezia configuration JSON: expected {name, config}.',
          );
        }
        const cfg = parsed.config.trim();
        if (cfg.startsWith('vpn://')) {
          const vpnCheck = validateAmneziaVpnLink(cfg);
          if (vpnCheck !== true) return vpnCheck;
        }
        continue;
      }
      const normalized = trimmed.replace(/\r\n?/g, '\n');
      if (
        trimmed.startsWith('vpn://') &&
        !normalized.toLowerCase().includes('[interface]') &&
        !/\n\s*vpn:\/\//i.test(normalized)
      ) {
        const vpnCheck = validateAmneziaVpnLink(trimmed);
        if (vpnCheck !== true) return vpnCheck;
        continue;
      }
      const parsed = main.splitAmneziaTextEntries(normalized);
      for (const link of parsed.vpnLinks) {
        const vpnCheck = validateAmneziaVpnLink(link);
        if (vpnCheck !== true) return vpnCheck;
      }
      if (
        parsed.confBody &&
        !parsed.confBody.toLowerCase().includes('[interface]')
      ) {
        return _(
          'Invalid Amnezia configuration: paste a vpn:// link or WireGuard / AmneziaWG .conf with [Interface].',
        );
      }
      if (!parsed.vpnLinks.length && !parsed.confBody) {
        return _(
          'Invalid Amnezia configuration: paste a vpn:// link or WireGuard / AmneziaWG .conf with [Interface].',
        );
      }
    }
    return true;
  };
  o.write = function (sectionId, value) {
    const name = uci.get(UCI_PACKAGE, sectionId, 'name') || sectionId;
    const normalizedItems: string[] = [];
    asRawList(value).forEach((entry) => {
      normalizeAmneziaConfigEntry(entry, name).forEach((item) => {
        normalizedItems.push(item);
      });
    });
    const deduped = main.dedupeAmneziaEntries(normalizedItems);
    amneziaDraftBySection.set(sectionId, deduped);
    if (deduped.length) {
      uci.set(UCI_PACKAGE, sectionId, 'amnezia_configs', deduped);
    } else {
      uci.unset(UCI_PACKAGE, sectionId, 'amnezia_configs');
    }
  };
  o.remove = function (sectionId) {
    amneziaDraftBySection.set(sectionId, []);
    uci.unset(UCI_PACKAGE, sectionId, 'amnezia_configs');
  };

  o = section.taboption(
    'general',
    form.TextValue,
    'amnezia_conf_text',
    _tr(
      'Новый конфиг WireGuard / AmneziaWG / Phobos (.conf или vpn:// / phobos://)',
      'New WireGuard / AmneziaWG / Phobos .conf or vpn:// / phobos:// Content',
    ),
    _tr(
      'Вставка текста заменяет текущий конфиг источника (если выше не включён режим добавления).',
      'Pasting configuration text replaces the current source config unless append mode is enabled above.',
    ),
  );
  o.modalonly = true;
  o.rows = 6;
  o.rmempty = true;
  o.depends('source_type', 'amnezia_config');
  o.cfgvalue = function () {
    return '';
  };
  o.validate = function (_sectionId, value) {
    const trimmed = String(value || '')
      .replace(/\r\n?/g, '\n')
      .trim();
    if (!trimmed) return true;
    const { vpnLinks, confBody } = main.splitAmneziaTextEntries(trimmed);
    for (const link of vpnLinks) {
      const vpnCheck = validateAmneziaVpnLink(link);
      if (vpnCheck !== true) return vpnCheck;
    }
    if (confBody && !confBody.toLowerCase().includes('[interface]')) {
      return _(
        'Configuration must contain [Interface] section or valid vpn:// links.',
      );
    }
    if (!vpnLinks.length && !confBody) {
      return _(
        'Configuration must contain [Interface] section or valid vpn:// links.',
      );
    }
    return true;
  };
  o.remove = function (sectionId) {
    uci.unset(UCI_PACKAGE, sectionId, 'amnezia_conf_text');
  };
  o.write = function (sectionId, value) {
    const trimmed = String(value || '')
      .replace(/\r\n?/g, '\n')
      .trim();
    if (!trimmed) {
      uci.unset(UCI_PACKAGE, sectionId, 'amnezia_conf_text');
      return;
    }
    const cur = amneziaDraftBySection.has(sectionId)
      ? amneziaDraftBySection.get(sectionId) || []
      : asRawList(uci.get(UCI_PACKAGE, sectionId, 'amnezia_configs'));
    const name = uci.get(UCI_PACKAGE, sectionId, 'name') || sectionId;
    const appendMode = Boolean(amneziaAppendModeBySection.get(sectionId));
    const { nextConfigs } = main.applyAmneziaConfTextUpdate({
      currentConfigs: cur,
      pastedText: trimmed,
      defaultName: name,
      appendMode,
      splitEntries: main.splitAmneziaTextEntries,
    });
    amneziaDraftBySection.set(sectionId, nextConfigs);
    if (nextConfigs.length) {
      uci.set(UCI_PACKAGE, sectionId, 'amnezia_configs', nextConfigs);
    } else {
      uci.unset(UCI_PACKAGE, sectionId, 'amnezia_configs');
    }
    uci.unset(UCI_PACKAGE, sectionId, 'amnezia_conf_text');
    const rerender = amneziaRendererBySection.get(sectionId);
    if (rerender) rerender();
  };

  // -- 3b. Amnezia Premium (vpn:// Subscription Key) --
  const readModalOptValue = (sectionId: string, optName: string): string => {
    try {
      const mapNode = document.querySelector('.cbi-modal') || document.body;
      const fieldId = `cbid.${UCI_PACKAGE}.${sectionId}.${optName}`;
      const directEl =
        (mapNode.querySelector(`[id="widget.${fieldId}"]`) as
          | HTMLInputElement
          | HTMLTextAreaElement
          | HTMLSelectElement
          | null) ||
        (mapNode.querySelector(
          `[data-field="${fieldId}"] textarea, [data-field="${fieldId}"] input, [data-field="${fieldId}"] select, [id="${fieldId}"] textarea, [id="${fieldId}"] input, [id="${fieldId}"] select`,
        ) as HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement | null);
      if (directEl && typeof directEl.value === 'string') {
        return directEl.value.trim();
      }
    } catch (_e) {}
    try {
      if (typeof section?.formvalue === 'function') {
        const fv = section.formvalue(sectionId, optName);
        if (fv !== undefined && fv !== null) return String(fv).trim();
      }
    } catch (_e) {}
    try {
      const optObj =
        section &&
        Array.isArray(section.children) &&
        section.children.find((c: any) => c.option === optName);
      if (optObj && typeof optObj.formvalue === 'function') {
        const fv = optObj.formvalue(sectionId);
        if (fv !== undefined && fv !== null) return String(fv).trim();
      }
    } catch (_e) {}
    return String(uci.get(UCI_PACKAGE, sectionId, optName) || '').trim();
  };

  o = section.taboption(
    'general',
    form.TextValue,
    'amnezia_premium_key',
    _tr(
      'Ключ подписки Amnezia Premium (vpn://)',
      'Amnezia Premium Key (vpn://)',
    ),
    _tr(
      'Вставьте ключ подписки Amnezia Premium (формат vpn://...). Ключ шифрования и локации будут загружены автоматически.',
      'Paste your Amnezia Premium subscription key (vpn://...). Gateway parameters and server locations will be synced automatically.',
    ),
  );
  o.modalonly = true;
  o.rows = 4;
  o.rmempty = true;
  o.placeholder = 'vpn://...';
  o.depends('source_type', 'amnezia_premium');
  o.cfgvalue = function (sectionId: string) {
    return String(uci.get(UCI_PACKAGE, sectionId, 'amnezia_premium_key') || '');
  };
  o.validate = function (sectionId: string, value: string) {
    if (getOutboundOptionSourceType(this, sectionId) !== 'amnezia_premium') {
      return true;
    }
    const trimmed = String(value || '').trim();
    if (!trimmed) {
      return _tr(
        'Укажите ключ подписки Amnezia Premium (vpn://...)',
        'Please enter the Amnezia Premium key (vpn://...)',
      );
    }
    if (trimmed === '[REDACTED]') {
      return true;
    }
    const epOverride = readModalOptValue(sectionId, 'amnezia_premium_endpoint');
    if (typeof main.validateAmneziaPremiumVpnUrl === 'function') {
      const vr = main.validateAmneziaPremiumVpnUrl(trimmed, {
        hasEndpointOverride: Boolean(epOverride),
      });
      return vr.valid ? true : vr.message || _('Invalid vpn:// key');
    }
    return /^vpn:\/\//i.test(trimmed)
      ? true
      : _tr(
          'Ключ Amnezia Premium должен начинаться с vpn://',
          'Amnezia Premium key must start with vpn://',
        );
  };
  o.write = function (sectionId: string, value: string) {
    const trimmed = String(value || '').trim();
    if (trimmed === '[REDACTED]') {
      return;
    }
    if (trimmed) {
      const compacted =
        typeof main.compactVpnUri === 'function'
          ? main.compactVpnUri(trimmed)
          : trimmed;
      uci.set(UCI_PACKAGE, sectionId, 'amnezia_premium_key', compacted);
    } else {
      uci.unset(UCI_PACKAGE, sectionId, 'amnezia_premium_key');
    }
  };
  o.remove = function (sectionId: string) {
    uci.unset(UCI_PACKAGE, sectionId, 'amnezia_premium_key');
  };
  {
    const keyOpt = o;
    const origKeyRender = keyOpt.renderWidget;
    keyOpt.renderWidget = function (sectionId, optionIndex, cfgvalue) {
      const node = origKeyRender.call(this, sectionId, optionIndex, cfgvalue);
      const previewBox = E('div', {
        style:
          'margin-top:6px;font-size:12px;line-height:1.45;color:var(--text2,#64748b);',
      });
      const inspectBtn = E(
        'button',
        {
          type: 'button',
          class: 'btn cbi-button cbi-button-action',
          style: 'margin-top:6px;',
          click: async () => {
            const widgetTa =
              node?.nodeName === 'TEXTAREA'
                ? (node as HTMLTextAreaElement)
                : (node?.querySelector?.(
                    'textarea',
                  ) as HTMLTextAreaElement | null);
            const rawKey =
              (widgetTa && typeof widgetTa.value === 'string'
                ? widgetTa.value.trim()
                : '') || readModalOptValue(sectionId, 'amnezia_premium_key');
            const endpointOv = readModalOptValue(
              sectionId,
              'amnezia_premium_endpoint',
            );
            const pubkeyOv = readModalOptValue(
              sectionId,
              'amnezia_premium_public_key',
            );
            if (!rawKey) {
              previewBox.replaceChildren(
                E(
                  'div',
                  { style: 'color:#dc2626;' },
                  _tr(
                    'Сначала вставьте ключ vpn://.',
                    'Please paste a vpn:// key first.',
                  ),
                ),
              );
              return;
            }
            if (rawKey === '[REDACTED]') {
              previewBox.replaceChildren(
                E(
                  'div',
                  { style: 'color:var(--text2,#64748b);' },
                  _tr(
                    'Ключ уже сохранён на сервере. Используйте кнопку «Синхронизировать» ниже или вставьте новый ключ для проверки.',
                    'Key is already saved on the server. Use Sync below or paste a new key to inspect it.',
                  ),
                ),
              );
              return;
            }
            inspectBtn.disabled = true;
            const prevText = inspectBtn.textContent;
            inspectBtn.textContent = _tr('Проверка...', 'Inspecting...');
            previewBox.replaceChildren(
              E(
                'div',
                {},
                _tr('Разбор метаданных ключа...', 'Inspecting key metadata...'),
              ),
            );
            try {
              const res = await fetch(
                '/api/outbounds/amnezia-premium/inspect',
                {
                  method: 'POST',
                  credentials: 'same-origin',
                  headers: { 'Content-Type': 'application/json' },
                  body: JSON.stringify({
                    key:
                      typeof main.compactVpnUri === 'function'
                        ? main.compactVpnUri(rawKey)
                        : rawKey,
                    endpoint: endpointOv || undefined,
                    public_key: pubkeyOv || undefined,
                  }),
                },
              );
              const json = await res.json().catch(() => null);
              if (!res.ok || !json?.ok) {
                throw new Error(
                  json?.error ||
                    _tr('Не удалось проверить ключ', 'Failed to inspect key'),
                );
              }
              const info = json.info || {};
              const protos = Array.isArray(json.available_protocols)
                ? json.available_protocols
                : [];
              const countries = Array.isArray(info.available_countries)
                ? info.available_countries
                : [];
              const items: any[] = [
                E(
                  'div',
                  {
                    style: 'color:#16a34a;font-weight:600;margin-bottom:4px;',
                  },
                  _tr(
                    'Ключ Amnezia Premium валиден',
                    'Amnezia Premium key is valid',
                  ),
                ),
                E(
                  'div',
                  {},
                  `${_tr('Сервис', 'Service')}: ${String(info.service_type || 'amnezia-premium')} | ${_tr('Шлюз', 'Gateway')}: ${String(info.api_endpoint || '-')}`,
                ),
              ];
              if (protos.length || info.default_protocol) {
                items.push(
                  E(
                    'div',
                    {},
                    `${_tr('Протоколы', 'Protocols')}: ${protos.length ? protos.join(', ') : String(info.default_protocol || 'awg')}`,
                  ),
                );
              }
              if (countries.length > 0) {
                const countryNames = countries
                  .slice(0, 10)
                  .map((c: any) => {
                    const cc = String(
                      c.country_code || c.code || '',
                    ).toUpperCase();
                    const nm = String(c.country_name || c.name || cc);
                    return cc && nm !== cc ? `${cc} (${nm})` : nm || cc;
                  })
                  .filter(Boolean);
                const extra =
                  countries.length > 10 ? ` +${countries.length - 10}` : '';
                items.push(
                  E(
                    'div',
                    {},
                    `${_tr('Локации в ключе', 'Countries in key')} (${countries.length}): ${countryNames.join(', ')}${extra}`,
                  ),
                );
              }
              previewBox.replaceChildren(...items);
            } catch (err: any) {
              previewBox.replaceChildren(
                E(
                  'div',
                  { style: 'color:#dc2626;' },
                  err?.message ||
                    _tr('Ошибка проверки ключа', 'Key inspection failed'),
                ),
              );
            } finally {
              inspectBtn.disabled = false;
              inspectBtn.textContent = prevText;
            }
          },
        },
        _tr('Проверить ключ', 'Inspect key'),
      );

      const extraWrap = E('div', { style: 'width:100%;' }, [
        inspectBtn,
        previewBox,
      ]);
      if (
        node.nodeName === 'INPUT' ||
        node.nodeName === 'TEXTAREA' ||
        node.nodeName === 'SELECT' ||
        typeof node.appendChild !== 'function'
      ) {
        return E('div', { style: 'width:100%;' }, [node, extraWrap]);
      }
      node.appendChild(extraWrap);
      return node;
    };
  }

  o = section.taboption(
    'general',
    form.ListValue,
    'amnezia_premium_protocol',
    _tr('Протокол Amnezia Premium', 'Amnezia Premium Protocol'),
    _tr(
      'Оставьте «Авто» для одного запроса конфигурации. Режим «Все доступные» применяется только при одной выбранной стране, чтобы не превышать лимиты шлюза.',
      'Keep "Auto" to issue a single config request. "All available" applies only when a single country is selected to avoid gateway rate limits.',
    ),
  );
  o.modalonly = true;
  o.default = 'auto';
  o.value(
    'auto',
    _tr('Авто (по умолчанию из ключа)', 'Auto (from key default)'),
  );
  o.value('awg', 'AmneziaWG (AWG)');
  o.value('vless', 'VLESS / Xray');
  o.value(
    'all',
    _tr(
      'Все доступные (только для 1 страны)',
      'All available (1 country only)',
    ),
  );
  o.depends('source_type', 'amnezia_premium');

  o = section.taboption(
    'general',
    form.Value,
    'amnezia_premium_countries',
    _tr(
      'Страны Amnezia Premium (до 3 кодов)',
      'Amnezia Premium Countries (up to 3)',
    ),
    _tr(
      'Коды стран через запятую (например, DE или DE, NL). Пусто — загружается только 1 первая доступная страна. Автообновление по таймеру отключено для защиты подписки от лимитов шлюза.',
      'Comma-separated country codes (for example, DE or DE, NL). Empty selects only the first available country. Scheduled auto-refresh is disabled to avoid gateway rate limits.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = 'DE';
  o.depends('source_type', 'amnezia_premium');
  o.cfgvalue = function (sectionId: string) {
    const raw = uci.get(UCI_PACKAGE, sectionId, 'amnezia_premium_countries');
    if (Array.isArray(raw)) {
      return raw
        .map((x) =>
          String(x || '')
            .trim()
            .toUpperCase(),
        )
        .filter(Boolean)
        .join(', ');
    }
    return String(raw || '').trim();
  };
  o.write = function (sectionId: string, value: string) {
    const list = Array.from(
      new Set(
        String(value || '')
          .split(/[\s,;]+/)
          .map((x) => x.trim().toUpperCase())
          .filter(Boolean),
      ),
    ).slice(0, 3);
    if (list.length === 0) {
      uci.unset(UCI_PACKAGE, sectionId, 'amnezia_premium_countries');
    } else {
      uci.set(UCI_PACKAGE, sectionId, 'amnezia_premium_countries', list);
    }
  };
  o.remove = function (sectionId: string) {
    uci.unset(UCI_PACKAGE, sectionId, 'amnezia_premium_countries');
  };
  o.validate = function (sectionId: string, value: string) {
    if (getOutboundOptionSourceType(this, sectionId) !== 'amnezia_premium') {
      return true;
    }
    const items = Array.from(
      new Set(
        String(value || '')
          .split(/[\s,;]+/)
          .map((x) => x.trim().toUpperCase())
          .filter(Boolean),
      ),
    );
    if (items.length > 3) {
      return _tr(
        'Можно выбрать не более 3 стран за одну синхронизацию.',
        'Select at most 3 countries per sync.',
      );
    }
    return true;
  };
  if (typeof o.renderWidget === 'function') {
    const origCountriesRenderWidget = o.renderWidget.bind(o);
    o.renderWidget = function (
      sectionId: string,
      optionIndex: number,
      cfgvalue: any,
    ) {
      const node = origCountriesRenderWidget(sectionId, optionIndex, cfgvalue);
      const locs = getAmneziaPremiumLocations(
        getEffectiveAmneziaPremiumMeta(sectionId),
      );
      if (!locs.length) return node;
      const chipWrap = E(
        'div',
        {
          style: 'display:flex;flex-wrap:wrap;gap:6px;margin-top:6px;',
        },
        locs.slice(0, 30).map((loc) => {
          const cc = String(loc.country_code || '')
            .trim()
            .toUpperCase();
          if (!cc) return '';
          const chip = E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button',
              style: 'padding:2px 8px;font-size:11px;',
              title: loc.country_name || cc,
              click: (ev: Event) => {
                ev.preventDefault();
                const input = (node as HTMLElement)?.querySelector?.(
                  'input[type="text"], input:not([type])',
                ) as HTMLInputElement | null;
                if (!input) return;
                const cur = Array.from(
                  new Set(
                    String(input.value || '')
                      .split(/[\s,;]+/)
                      .map((x) => x.trim().toUpperCase())
                      .filter(Boolean),
                  ),
                );
                const idx = cur.indexOf(cc);
                if (idx >= 0) {
                  cur.splice(idx, 1);
                } else if (cur.length < 3) {
                  cur.push(cc);
                } else {
                  showToast(
                    _tr(
                      'Лимит: не более 3 стран на источник Amnezia Premium.',
                      'Limit: at most 3 countries per Amnezia Premium source.',
                    ),
                    'warning',
                  );
                  return;
                }
                input.value = cur.join(', ');
                input.dispatchEvent(new Event('change', { bubbles: true }));
              },
            },
            loc.country_name ? `${cc} (${loc.country_name})` : cc,
          );
          return chip;
        }),
      );
      if (node && typeof node.appendChild === 'function') {
        node.appendChild(chipWrap);
        return node;
      }
      return E('div', { style: 'width:100%;' }, [node, chipWrap]);
    };
  }

  o = section.taboption(
    'general',
    form.Flag,
    '_amnezia_premium_overrides',
    _tr(
      'Переопределить адрес шлюза / публичный ключ (опционально)',
      'Advanced Gateway Overrides (Optional)',
    ),
    _tr(
      'Необязательно: официальный шлюз Amnezia Premium и резервные S3-релеи подключаются автоматически. Раскройте, чтобы указать собственный URL шлюза или RSA PEM ключ.',
      'Optional: the official Amnezia Premium gateway and S3 relay failover are used automatically. Expand only to override the gateway API endpoint or RSA public key PEM.',
    ),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'amnezia_premium');
  o.cfgvalue = function (sectionId: string) {
    const hasEp = Boolean(
      String(
        uci.get(UCI_PACKAGE, sectionId, 'amnezia_premium_endpoint') || '',
      ).trim(),
    );
    const hasPk = Boolean(
      String(
        uci.get(UCI_PACKAGE, sectionId, 'amnezia_premium_public_key') || '',
      ).trim(),
    );
    return hasEp || hasPk ? '1' : '0';
  };
  o.write = function () {};
  o.remove = function () {};

  o = section.taboption(
    'general',
    form.Value,
    'amnezia_premium_endpoint',
    _tr('URL шлюза API (override)', 'Gateway API Endpoint Override'),
    _tr(
      'Необязательно: переопределяет api_endpoint из ключа vpn://.',
      'Optional: overrides api_endpoint embedded in the vpn:// key.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = 'https://gw.example.com';
  o.depends({
    source_type: 'amnezia_premium',
    _amnezia_premium_overrides: '1',
  });
  o.validate = function (sectionId: string, value: string) {
    if (getOutboundOptionSourceType(this, sectionId) !== 'amnezia_premium') {
      return true;
    }
    const raw = String(value || '').trim();
    if (!raw) return true;
    return /^https?:\/\/\S+/i.test(raw)
      ? true
      : _tr(
          'URL шлюза должен начинаться с https:// или http://',
          'Gateway endpoint must start with https:// or http://',
        );
  };

  o = section.taboption(
    'general',
    form.TextValue,
    'amnezia_premium_public_key',
    _tr(
      'RSA публичный ключ шлюза (PEM, override)',
      'Gateway RSA Public Key (PEM Override)',
    ),
    _tr(
      'Необязательно: PEM-блок -----BEGIN PUBLIC KEY----- для шифрования запросов к шлюзу.',
      'Optional: RSA public key PEM block used to encrypt gateway API envelopes.',
    ),
  );
  o.modalonly = true;
  o.rows = 3;
  o.rmempty = true;
  o.placeholder = '-----BEGIN PUBLIC KEY-----\n...\n-----END PUBLIC KEY-----';
  o.depends({
    source_type: 'amnezia_premium',
    _amnezia_premium_overrides: '1',
  });
  o.write = function (sectionId: string, value: string) {
    const trimmed = String(value || '').trim();
    if (trimmed === '[REDACTED]') return;
    if (trimmed) {
      uci.set(UCI_PACKAGE, sectionId, 'amnezia_premium_public_key', trimmed);
    } else {
      uci.unset(UCI_PACKAGE, sectionId, 'amnezia_premium_public_key');
    }
  };

  o = section.taboption(
    'general',
    form.DummyValue,
    '_amnezia_premium_status',
    _tr('Статус аккаунта и локации', 'Account & Locations Status'),
  );
  o.modalonly = true;
  o.depends('source_type', 'amnezia_premium');
  o.cfgvalue = function () {
    return '';
  };
  o.renderWidget = function (sectionId: string) {
    const card = E('div', {
      style:
        'border:1px solid var(--border-color,rgba(148,163,184,0.3));border-radius:8px;padding:10px 12px;background:var(--card-bg,rgba(148,163,184,0.06));display:flex;flex-direction:column;gap:8px;width:100%;',
    });

    const renderCard = () => {
      const meta = getEffectiveAmneziaPremiumMeta(sectionId);
      const locs = getAmneziaPremiumLocations(meta);
      const protos = getAmneziaPremiumProtocols(meta);
      const exp = formatAmneziaPremiumExpiry(meta);
      const expired = isAmneziaPremiumExpired(meta);
      const lastSync = formatAmneziaPremiumTimestamp(meta?.last_sync_unix);
      const isSavedSection = Boolean(
        uci.get(UCI_PACKAGE, sectionId, 'source_type'),
      );

      const headerActions = E(
        'div',
        { style: 'display:flex;flex-wrap:wrap;gap:8px;align-items:center;' },
        [
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button cbi-button-action',
              disabled: !isSavedSection ? true : undefined,
              click: async (ev: Event) => {
                const btn = ev.currentTarget as HTMLButtonElement;
                btn.disabled = true;
                const orig = btn.textContent;
                btn.textContent = _tr('Синхронизация...', 'Syncing...');
                try {
                  const res = await fetch(
                    '/api/outbounds/amnezia-premium/sync',
                    {
                      method: 'POST',
                      credentials: 'same-origin',
                      headers: { 'Content-Type': 'application/json' },
                      body: JSON.stringify({ source_id: sectionId }),
                    },
                  );
                  const json = await res.json().catch(() => null);
                  if (json?.meta && typeof json.meta === 'object') {
                    amneziaPremiumLiveMetaBySection.set(sectionId, json.meta);
                  }
                  if (!res.ok || !json?.ok) {
                    throw new Error(
                      json?.error ||
                        _tr(
                          'Ошибка синхронизации Amnezia Premium',
                          'Amnezia Premium sync failed',
                        ),
                    );
                  }
                  renderCard();
                  ui.addNotification(
                    null,
                    E(
                      'p',
                      {},
                      _tr(
                        `Синхронизировано узлов: ${Number(json.node_count || 0)}`,
                        `Synced nodes: ${Number(json.node_count || 0)}`,
                      ),
                    ),
                    'info',
                  );
                } catch (err: any) {
                  renderCard();
                  ui.addNotification(
                    null,
                    E(
                      'p',
                      {},
                      err?.message ||
                        _tr(
                          'Ошибка синхронизации Amnezia Premium',
                          'Amnezia Premium sync failed',
                        ),
                    ),
                    'error',
                  );
                } finally {
                  btn.disabled = false;
                  btn.textContent = orig;
                }
              },
            },
            _tr('Синхронизировать сейчас', 'Sync Now'),
          ),
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button',
              disabled: !isSavedSection ? true : undefined,
              click: async (ev: Event) => {
                const btn = ev.currentTarget as HTMLButtonElement;
                btn.disabled = true;
                const orig = btn.textContent;
                btn.textContent = _tr('Обновление...', 'Rotating...');
                try {
                  const res = await fetch(
                    '/api/outbounds/amnezia-premium/sync',
                    {
                      method: 'POST',
                      credentials: 'same-origin',
                      headers: { 'Content-Type': 'application/json' },
                      body: JSON.stringify({
                        source_id: sectionId,
                        rotate_device: true,
                      }),
                    },
                  );
                  const json = await res.json().catch(() => null);
                  if (json?.meta && typeof json.meta === 'object') {
                    amneziaPremiumLiveMetaBySection.set(sectionId, json.meta);
                  }
                  if (!res.ok || !json?.ok) {
                    throw new Error(
                      json?.error ||
                        _tr(
                          'Не удалось перевыпустить устройство',
                          'Failed to rotate device',
                        ),
                    );
                  }
                  renderCard();
                  ui.addNotification(
                    null,
                    E(
                      'p',
                      {},
                      _tr(
                        'Учётные данные устройства перевыпущены и синхронизированы.',
                        'Device credentials rotated and synced.',
                      ),
                    ),
                    'info',
                  );
                } catch (err: any) {
                  renderCard();
                  ui.addNotification(
                    null,
                    E(
                      'p',
                      {},
                      err?.message ||
                        _tr(
                          'Ошибка перевыпуска устройства',
                          'Device rotation failed',
                        ),
                    ),
                    'error',
                  );
                } finally {
                  btn.disabled = false;
                  btn.textContent = orig;
                }
              },
            },
            _tr('Сменить устройство', 'Rotate Device'),
          ),
        ],
      );

      const children: any[] = [headerActions];

      if (!meta) {
        children.push(
          E(
            'div',
            { style: 'font-size:12px;color:var(--text2,#64748b);' },
            isSavedSection
              ? _tr(
                  'Метаданные ещё не загружены. Нажмите «Синхронизировать сейчас».',
                  'No account metadata synced yet. Click "Sync Now".',
                )
              : _tr(
                  'Сохраните источник, чтобы выполнить синхронизацию с Amnezia Premium Gateway.',
                  'Save this source first to sync with the Amnezia Premium Gateway.',
                ),
          ),
        );
        card.replaceChildren(...children);
        return;
      }

      const pills: any[] = [];
      if (meta.subscription_status || expired) {
        pills.push(
          E(
            'span',
            {
              style: `display:inline-block;padding:2px 8px;border-radius:4px;font-size:11px;font-weight:600;background:${expired ? 'rgba(220,38,38,0.12)' : 'rgba(22,163,74,0.12)'};color:${expired ? '#dc2626' : '#16a34a'};`,
            },
            `${_tr('Статус', 'Status')}: ${expired ? _tr('Истекла', 'Expired') : String(meta.subscription_status)}`,
          ),
        );
      }
      if (exp) {
        pills.push(
          E(
            'span',
            {
              style:
                'display:inline-block;padding:2px 8px;border-radius:4px;font-size:11px;background:rgba(100,116,139,0.12);',
            },
            `${_tr('Действует до', 'Expires')}: ${exp}`,
          ),
        );
      }
      if (
        typeof meta.active_device_count === 'number' &&
        typeof meta.max_device_count === 'number'
      ) {
        pills.push(
          E(
            'span',
            {
              style:
                'display:inline-block;padding:2px 8px;border-radius:4px;font-size:11px;background:rgba(37,99,235,0.1);color:#2563eb;',
            },
            `${_tr('Устройства', 'Devices')}: ${meta.active_device_count}/${meta.max_device_count}`,
          ),
        );
      }
      if (protos.length > 0) {
        pills.push(
          E(
            'span',
            {
              style:
                'display:inline-block;padding:2px 8px;border-radius:4px;font-size:11px;background:rgba(124,58,237,0.12);color:#7c3aed;',
            },
            `${_tr('Протоколы', 'Protocols')}: ${protos.join(', ')}`,
          ),
        );
      }
      if (pills.length > 0) {
        children.push(
          E('div', { style: 'display:flex;flex-wrap:wrap;gap:6px;' }, pills),
        );
      }

      if (meta.last_error) {
        children.push(
          E(
            'div',
            {
              style:
                'font-size:12px;color:#dc2626;background:rgba(220,38,38,0.08);padding:6px 8px;border-radius:6px;',
            },
            `${_tr('Последняя ошибка', 'Last error')}: ${String(meta.last_error)}`,
          ),
        );
      }

      if (locs.length > 0) {
        children.push(
          E(
            'div',
            { style: 'font-size:12px;font-weight:600;' },
            `${_tr('Доступные локации', 'Discovered Locations')} (${locs.length}):`,
          ),
        );
        children.push(
          E(
            'div',
            { style: 'display:flex;flex-wrap:wrap;gap:4px;' },
            locs.map((loc) =>
              E(
                'span',
                {
                  style:
                    'display:inline-block;padding:2px 6px;border-radius:4px;font-size:11px;border:1px solid rgba(148,163,184,0.35);',
                },
                `${loc.code || loc.name}${loc.name && loc.code && loc.name !== loc.code ? ` (${loc.name})` : ''}${loc.protocols.length ? `: ${loc.protocols.join('/')}` : ''}`,
              ),
            ),
          ),
        );
      }

      if (lastSync) {
        children.push(
          E(
            'div',
            { style: 'font-size:11px;color:var(--text2,#64748b);' },
            `${_tr('Последняя синхронизация', 'Last synced')}: ${lastSync}`,
          ),
        );
      }

      card.replaceChildren(...children);
    };

    renderCard();
    return card;
  };

  // ── 4. AmneziaWG / WireGuard (Tunnel Parameters) ──────────────────────────
  o = section.taboption(
    'general',
    form.Button,
    '_generate_warp',
    _('Cloudflare WARP Generator'),
    _(
      'Automatically register a free Cloudflare WARP account and fill AmneziaWG parameters.',
    ),
  );
  o.modalonly = true;
  o.inputtitle = _('Generate WARP Config');
  o.inputstyle = 'action';
  o.depends('source_type', 'awg');
  o.onclick = function (ev, sectionId) {
    const btn = ev && ev.target ? ev.target : null;
    if (btn) btn.disabled = true;
    return fs
      .exec('/usr/bin/tachyon', ['generate_warp'])
      .then((res) => {
        const data = JSON.parse((res && res.stdout) || '{}');
        if (
          !data ||
          data.error ||
          data.success === false ||
          !data.private_key
        ) {
          throw new Error(
            (data && (data.error || data.message)) ||
              _('Failed to generate WARP configuration'),
          );
        }
        setModalFieldValue(
          section,
          sectionId,
          'awg_private_key',
          data.private_key,
        );
        setModalFieldValue(
          section,
          sectionId,
          'awg_peer_public_key',
          data.peer_public_key || data.public_key || '',
        );
        setModalFieldValue(
          section,
          sectionId,
          'awg_server_address',
          data.server_address || data.server || 'engage.cloudflareclient.com',
        );
        setModalFieldValue(
          section,
          sectionId,
          'awg_server_port',
          String(data.server_port || 2408),
        );
        const addrs = [];
        if (data.local_address) {
          String(data.local_address)
            .split(/[\s,]+/)
            .map((s) => s.trim())
            .filter(Boolean)
            .forEach((a) => {
              if (!addrs.includes(a)) addrs.push(a);
            });
        }
        if (data.ipv6_address) {
          String(data.ipv6_address)
            .split(/[\s,]+/)
            .map((s) => s.trim())
            .filter(Boolean)
            .forEach((a) => {
              if (!addrs.includes(a)) addrs.push(a);
            });
        }
        if (addrs.length) {
          setModalFieldValue(section, sectionId, 'awg_local_address', addrs);
        }
        if (data.mtu) {
          setModalFieldValue(section, sectionId, 'awg_mtu', String(data.mtu));
        }
        if (
          typeof main !== 'undefined' &&
          typeof main.extractWarpAwgFields === 'function'
        ) {
          const awgFields = main.extractWarpAwgFields(data);
          if (awgFields.reserved) {
            setModalFieldValue(
              section,
              sectionId,
              'awg_reserved',
              awgFields.reserved,
            );
          }
          Object.entries(awgFields).forEach(([uciKey, val]) => {
            if (uciKey !== 'reserved') {
              setModalFieldValue(section, sectionId, uciKey, val);
            }
          });
        } else {
          const rawReserved =
            data.awg_reserved !== undefined
              ? data.awg_reserved
              : data.wg_reserved !== undefined
                ? data.wg_reserved
                : data.reserved;
          if (rawReserved !== undefined && rawReserved !== null) {
            const reservedStr = Array.isArray(rawReserved)
              ? rawReserved
                  .map((v) => String(v ?? '').trim())
                  .filter(Boolean)
                  .join(',')
              : String(rawReserved).trim();
            if (reservedStr) {
              setModalFieldValue(
                section,
                sectionId,
                'awg_reserved',
                reservedStr,
              );
            }
          }
          [
            ['awg_jc', 'jc'],
            ['awg_jmin', 'jmin'],
            ['awg_jmax', 'jmax'],
            ['awg_s1', 's1'],
            ['awg_s2', 's2'],
            ['awg_s3', 's3'],
            ['awg_s4', 's4'],
            ['awg_h1', 'h1'],
            ['awg_h2', 'h2'],
            ['awg_h3', 'h3'],
            ['awg_h4', 'h4'],
            ['awg_i1', 'i1'],
            ['awg_i2', 'i2'],
            ['awg_i3', 'i3'],
            ['awg_i4', 'i4'],
            ['awg_i5', 'i5'],
          ].forEach(([uciKey, altKey]) => {
            const val =
              data[uciKey] !== undefined ? data[uciKey] : data[altKey];
            if (val !== undefined && val !== null && String(val) !== '') {
              setModalFieldValue(section, sectionId, uciKey, String(val));
            }
          });
        }
        const epSuffix = data.endpoint
          ? ` (${data.endpoint}${data.rtt_ms != null ? `, ${data.rtt_ms} ms` : ''})`
          : '';
        ui.addNotification(
          null,
          E('p', _('WARP configuration generated and filled.') + epSuffix),
          'info',
        );
      })
      .catch((err) => {
        ui.addNotification(
          null,
          E('p', _('WARP generation failed: %s').format(err.message || err)),
          'error',
        );
      })
      .finally(() => {
        if (btn) btn.disabled = false;
      });
  };

  o = section.taboption(
    'general',
    form.Button,
    '_load_awg_conf',
    _('Import .conf File'),
    _(
      'Load an AmneziaWG or WireGuard .conf file to auto-fill all tunnel and obfuscation parameters.',
    ),
  );
  o.modalonly = true;
  o.inputtitle = _('Load .conf');
  o.inputstyle = 'action';
  o.depends('source_type', 'awg');
  o.onclick = function (ev, sectionId) {
    const fileInput = document.createElement('input');
    fileInput.type = 'file';
    fileInput.accept = '.conf,.wg,.txt';
    fileInput.style.display = 'none';
    document.body.appendChild(fileInput);
    fileInput.addEventListener('change', () => {
      const file = fileInput.files && fileInput.files[0];
      if (!file) {
        document.body.removeChild(fileInput);
        return;
      }
      const reader = new FileReader();
      reader.onload = (e) => {
        const content = String((e.target && e.target.result) || '');
        const kv = parseAwgConfigText(content);
        const rawAddr =
          kv.address || kv.local_address || kv.ip || kv.client_ip || '';
        if (rawAddr) {
          const addrs =
            typeof main !== 'undefined' &&
            typeof main.splitWgAddresses === 'function'
              ? main.splitWgAddresses(rawAddr)
              : String(rawAddr)
                  .split(/[\s,]+/)
                  .map((s) => s.trim())
                  .filter(Boolean);
          setModalFieldValue(section, sectionId, 'awg_local_address', addrs);
        }
        if (kv.privatekey)
          setModalFieldValue(
            section,
            sectionId,
            'awg_private_key',
            kv.privatekey,
          );
        if (kv.publickey)
          setModalFieldValue(
            section,
            sectionId,
            'awg_peer_public_key',
            kv.publickey,
          );
        if (kv.presharedkey)
          setModalFieldValue(
            section,
            sectionId,
            'awg_preshared_key',
            kv.presharedkey,
          );
        if (kv.mtu) setModalFieldValue(section, sectionId, 'awg_mtu', kv.mtu);
        if (kv.persistentkeepalive)
          setModalFieldValue(
            section,
            sectionId,
            'awg_keepalive',
            kv.persistentkeepalive,
          );
        if (kv.reserved) {
          const cleanedReserved = String(kv.reserved)
            .replace(/^\[|\]$/g, '')
            .split(/[\s,]+/)
            .map((s) => s.trim())
            .filter(Boolean)
            .join(',');
          if (cleanedReserved) {
            setModalFieldValue(
              section,
              sectionId,
              'awg_reserved',
              cleanedReserved,
            );
          }
        }
        if (kv.endpoint) {
          const parsedEndpoint = main.splitHostPort(kv.endpoint);
          if (parsedEndpoint) {
            setModalFieldValue(
              section,
              sectionId,
              'awg_server_address',
              parsedEndpoint.host,
            );
            if (parsedEndpoint.port) {
              setModalFieldValue(
                section,
                sectionId,
                'awg_server_port',
                parsedEndpoint.port,
              );
            }
          } else {
            setModalFieldValue(
              section,
              sectionId,
              'awg_server_address',
              kv.endpoint.replace(/^\[|\]$/g, ''),
            );
          }
        }
        [
          'jc',
          'jmin',
          'jmax',
          's1',
          's2',
          's3',
          's4',
          'h1',
          'h2',
          'h3',
          'h4',
          'i1',
          'i2',
          'i3',
          'i4',
          'i5',
          'j1',
          'j2',
          'j3',
          'itime',
        ].forEach((k) => {
          if (kv[k] !== undefined)
            setModalFieldValue(section, sectionId, `awg_${k}`, kv[k]);
        });
        if (kv.contentpaddingaddition)
          setModalFieldValue(
            section,
            sectionId,
            'awg_content_padding_addition',
            kv.contentpaddingaddition,
          );
        if (kv.headerprotectionkey)
          setModalFieldValue(
            section,
            sectionId,
            'awg_header_protection_key',
            kv.headerprotectionkey,
          );
        if (kv.rekeyaftertime)
          setModalFieldValue(
            section,
            sectionId,
            'awg_rekey_after_time',
            kv.rekeyaftertime,
          );
        if (kv.rekeytimeout)
          setModalFieldValue(
            section,
            sectionId,
            'awg_rekey_timeout',
            kv.rekeytimeout,
          );
        if (kv.rejectaftertime)
          setModalFieldValue(
            section,
            sectionId,
            'awg_reject_after_time',
            kv.rejectaftertime,
          );
        if (kv.keepalivetimeout)
          setModalFieldValue(
            section,
            sectionId,
            'awg_keepalive_timeout',
            kv.keepalivetimeout,
          );
        if (kv.maxhandshakeattempts)
          setModalFieldValue(
            section,
            sectionId,
            'awg_max_handshake_attempts',
            kv.maxhandshakeattempts,
          );
        if (kv.randomtrailers !== undefined)
          setModalFieldValue(
            section,
            sectionId,
            'awg_random_trailers',
            /^(1|true|yes|on)$/i.test(kv.randomtrailers) ? '1' : '0',
          );
        if (kv.disablecookies !== undefined)
          setModalFieldValue(
            section,
            sectionId,
            'awg_disable_cookies',
            /^(1|true|yes|on)$/i.test(kv.disablecookies) ? '1' : '0',
          );
        const detectedAwgVersion =
          typeof main !== 'undefined' &&
          typeof main.detectAwgVersionFromConf === 'function'
            ? main.detectAwgVersionFromConf(kv)
            : [
                  'randomtrailers',
                  'random_trailers',
                  'disablecookies',
                  'disable_cookies',
                  'rekeyaftertime',
                  'rekey_after_time',
                  'rekeytimeout',
                  'rekey_timeout',
                  'rejectaftertime',
                  'reject_after_time',
                  'keepalivetimeout',
                  'keepalive_timeout',
                  'maxhandshakeattempts',
                  'max_handshake_attempts',
                ].some(
                  (k) => kv[k] !== undefined && String(kv[k]).trim() !== '',
                )
              ? '3.1'
              : [
                    'headerprotectionkey',
                    'header_protection_key',
                    'contentpaddingaddition',
                    'content_padding_addition',
                  ].some(
                    (k) => kv[k] !== undefined && String(kv[k]).trim() !== '',
                  )
                ? '3.0'
                : '2.0';
        setModalFieldValue(
          section,
          sectionId,
          'awg_version',
          detectedAwgVersion,
        );
        ui.addNotification(
          null,
          E(
            'p',
            _('AmneziaWG configuration loaded from %s.').format(file.name),
          ),
          'info',
        );
        document.body.removeChild(fileInput);
      };
      reader.readAsText(file);
    });
    fileInput.click();
  };

  o = section.taboption(
    'general',
    form.DynamicList,
    'awg_local_address',
    _('Client Tunnel IP / CIDR'),
    _(
      'Interface IPv4/IPv6 addresses (e.g. 10.8.1.2/32 and 2606:4700:110::1/128).',
    ),
  );
  o.modalonly = true;
  o.placeholder = '10.8.1.2/32';
  o.depends('source_type', 'awg');
  o.load = function (section_id) {
    const raw =
      uci.get('tachyon', section_id, 'awg_local_address') ??
      uci.get('tachyon', section_id, 'wg_local_address');
    const items = Array.isArray(raw) ? raw : raw != null ? [raw] : [];
    const out = [];
    items.forEach((entry) => {
      String(entry || '')
        .split(/[\s,]+/)
        .map((s) => s.trim())
        .filter(Boolean)
        .forEach((addr) => {
          if (!out.includes(addr)) out.push(addr);
        });
    });
    return out;
  };
  o.write = function (section_id, formvalue) {
    const items = Array.isArray(formvalue)
      ? formvalue
      : formvalue != null
        ? [formvalue]
        : [];
    const out = [];
    items.forEach((entry) => {
      String(entry || '')
        .split(/[\s,]+/)
        .map((s) => s.trim())
        .filter(Boolean)
        .forEach((addr) => {
          if (!out.includes(addr)) out.push(addr);
        });
    });
    uci.unset('tachyon', section_id, 'wg_local_address');
    if (out.length > 0) {
      return uci.set('tachyon', section_id, 'awg_local_address', out);
    }
    return uci.unset('tachyon', section_id, 'awg_local_address');
  };
  o.remove = function (section_id) {
    uci.unset('tachyon', section_id, 'awg_local_address');
    uci.unset('tachyon', section_id, 'wg_local_address');
  };

  o = section.taboption(
    'general',
    form.Value,
    'awg_private_key',
    _('Client Private Key'),
  );
  o.modalonly = true;
  o.password = true;
  o.depends('source_type', 'awg');

  o = section.taboption(
    'general',
    form.Value,
    'awg_peer_public_key',
    _('Server Public Key'),
  );
  o.modalonly = true;
  o.depends('source_type', 'awg');

  o = section.taboption(
    'general',
    form.Value,
    'awg_preshared_key',
    _('Preshared Key (Optional)'),
  );
  o.modalonly = true;
  o.password = true;
  o.depends('source_type', 'awg');

  o = section.taboption(
    'general',
    form.Value,
    'awg_server_address',
    _('Server Endpoint Host / IP'),
  );
  o.modalonly = true;
  o.placeholder = '198.51.100.10';
  o.depends('source_type', 'awg');

  o = section.taboption(
    'general',
    form.Value,
    'awg_server_port',
    _('Server Endpoint Port'),
  );
  o.modalonly = true;
  o.default = '51820';
  o.rmempty = false;
  o.placeholder = '51820';
  o.depends('source_type', 'awg');

  o = section.taboption('general', form.Value, 'awg_mtu', _('Tunnel MTU'));
  o.modalonly = true;
  o.placeholder = '1408';
  o.depends('source_type', 'awg');

  o = section.taboption(
    'general',
    form.Value,
    'awg_keepalive',
    _('Persistent Keepalive (s)'),
  );
  o.modalonly = true;
  o.placeholder = '25';
  o.depends('source_type', 'awg');

  o = section.taboption(
    'general',
    form.Value,
    'awg_reserved',
    _('Reserved Bytes (Optional)'),
    _(
      '3-byte client identifier for Cloudflare WARP over AmneziaWG (e.g. 12,34,56 or base64).',
    ),
  );
  o.modalonly = true;
  o.placeholder = '12,34,56';
  o.depends('source_type', 'awg');
  o.load = function (section_id) {
    const raw =
      uci.get('tachyon', section_id, 'awg_reserved') ??
      uci.get('tachyon', section_id, 'wg_reserved');
    if (Array.isArray(raw)) {
      return raw
        .map((v) => String(v ?? '').trim())
        .filter(Boolean)
        .join(',');
    }
    return raw != null ? String(raw).trim() : '';
  };
  o.write = function (section_id, formvalue) {
    const trimmed = formvalue != null ? String(formvalue).trim() : '';
    uci.unset('tachyon', section_id, 'wg_reserved');
    if (trimmed) {
      return uci.set('tachyon', section_id, 'awg_reserved', trimmed);
    }
    return uci.unset('tachyon', section_id, 'awg_reserved');
  };
  o.remove = function (section_id) {
    uci.unset('tachyon', section_id, 'awg_reserved');
    uci.unset('tachyon', section_id, 'wg_reserved');
  };

  o = section.taboption(
    'general',
    form.ListValue,
    'awg_version',
    _('AmneziaWG Protocol Version'),
  );
  o.modalonly = true;
  o.default = '2.0';
  o.value('2.0', _('AWG 1.0 / 1.5 / 2.0 (Standard)'));
  o.value('3.0', _('AWG 3.0 (Header Protection & Timers)'));
  o.value('3.1', _('AWG 3.1 (Random Trailers & Cookie Control)'));
  o.depends('source_type', 'awg');
  o.write = function (section_id, formvalue) {
    return uci.set('tachyon', section_id, 'awg_version', formvalue);
  };

  [
    ['awg_jc', _('Jc (Junk Packet Count)'), '4'],
    ['awg_jmin', _('Jmin (Junk Min Size)'), '40'],
    ['awg_jmax', _('Jmax (Junk Max Size)'), '70'],
    ['awg_s1', _('S1 (Init Padding)'), '0'],
    ['awg_s2', _('S2 (Response Padding)'), '0'],
    ['awg_s3', _('S3 (Cookie Padding)'), '0'],
    ['awg_s4', _('S4 (Transport Padding)'), '0'],
    ['awg_h1', _('H1 (Init Header)'), '1'],
    ['awg_h2', _('H2 (Response Header)'), '2'],
    ['awg_h3', _('H3 (Cookie Header)'), '3'],
    ['awg_h4', _('H4 (Transport Header)'), '4'],
    ['awg_i1', _('I1 (Signature Packet 1)'), ''],
    ['awg_i2', _('I2 (Signature Packet 2)'), ''],
    ['awg_i3', _('I3 (Signature Packet 3)'), ''],
    ['awg_i4', _('I4 (Signature Packet 4)'), ''],
    ['awg_i5', _('I5 (Signature Packet 5)'), ''],
    ['awg_j1', _('J1 (Custom Junk 1)'), ''],
    ['awg_j2', _('J2 (Custom Junk 2)'), ''],
    ['awg_j3', _('J3 (Custom Junk 3)'), ''],
    ['awg_itime', _('Itime (Signature Timeout)'), ''],
  ].forEach(([key, title, ph]) => {
    o = section.taboption('general', form.Value, key, title);
    o.modalonly = true;
    if (ph) o.placeholder = ph;
    o.depends('source_type', 'awg');
  });

  [
    ['awg_header_protection_key', _('HeaderProtectionKey (Base64)'), ''],
    ['awg_content_padding_addition', _('ContentPaddingAddition'), '0'],
  ].forEach(([key, title, ph]) => {
    o = section.taboption('general', form.Value, key, title);
    o.modalonly = true;
    if (ph) o.placeholder = ph;
    o.depends({ source_type: 'awg', awg_version: '3.0' });
    o.depends({ source_type: 'awg', awg_version: '3.1' });
  });

  [
    ['awg_rekey_after_time', _('RekeyAfterTime (s)'), '120'],
    ['awg_rekey_timeout', _('RekeyTimeout (s)'), '5'],
    ['awg_reject_after_time', _('RejectAfterTime (s)'), '180'],
    ['awg_keepalive_timeout', _('KeepaliveTimeout (s)'), '10'],
    ['awg_max_handshake_attempts', _('MaxHandshakeAttempts'), '10'],
  ].forEach(([key, title, ph]) => {
    o = section.taboption('general', form.Value, key, title);
    o.modalonly = true;
    if (ph) o.placeholder = ph;
    o.depends({ source_type: 'awg', awg_version: '3.1' });
  });

  o = section.taboption(
    'general',
    form.Flag,
    'awg_random_trailers',
    _('RandomTrailers (AWG 3.1)'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends({ source_type: 'awg', awg_version: '3.1' });

  o = section.taboption(
    'general',
    form.Flag,
    'awg_disable_cookies',
    _('DisableCookies (AWG 3.1)'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends({ source_type: 'awg', awg_version: '3.1' });

  // ── 5. Cloudflare WARP ────────────────────────────────────────────────────
  o = section.taboption(
    'general',
    form.Button,
    '_generate_warp_proto',
    _('Cloudflare WARP Generator'),
    _(
      'Automatically register a free Cloudflare WARP account and fill all fields below.',
    ),
  );
  o.modalonly = true;
  o.inputtitle = _('Generate WARP Config');
  o.inputstyle = 'action';
  o.depends('source_type', 'warp');
  o.onclick = function (ev, sectionId) {
    const btn = ev && ev.target ? ev.target : null;
    if (btn) btn.disabled = true;
    return fs
      .exec('/usr/bin/tachyon', ['generate_warp'])
      .then((res) => {
        const data = JSON.parse((res && res.stdout) || '{}');
        if (
          !data ||
          data.error ||
          data.success === false ||
          !data.private_key
        ) {
          throw new Error(
            (data && (data.error || data.message)) ||
              _('Failed to generate WARP configuration'),
          );
        }
        setModalFieldValue(
          section,
          sectionId,
          'warp_private_key',
          data.private_key,
        );
        setModalFieldValue(
          section,
          sectionId,
          'warp_peer_public_key',
          data.peer_public_key || data.public_key || '',
        );
        setModalFieldValue(
          section,
          sectionId,
          'warp_server',
          data.server_address || data.server || 'engage.cloudflareclient.com',
        );
        setModalFieldValue(
          section,
          sectionId,
          'warp_server_port',
          String(data.server_port || 2408),
        );
        const addrs = [];
        if (data.local_address) {
          String(data.local_address)
            .split(/[\s,]+/)
            .map((s) => s.trim())
            .filter(Boolean)
            .forEach((a) => {
              if (!addrs.includes(a)) addrs.push(a);
            });
        }
        if (data.ipv6_address) {
          String(data.ipv6_address)
            .split(/[\s,]+/)
            .map((s) => s.trim())
            .filter(Boolean)
            .forEach((a) => {
              if (!addrs.includes(a)) addrs.push(a);
            });
        }
        if (addrs.length) {
          setModalFieldValue(section, sectionId, 'warp_local_address', addrs);
        }
        if (Array.isArray(data.reserved)) {
          setModalFieldValue(
            section,
            sectionId,
            'warp_reserved',
            data.reserved.join(','),
          );
        }
        if (data.mtu) {
          setModalFieldValue(section, sectionId, 'warp_mtu', String(data.mtu));
        }
        if (
          typeof main !== 'undefined' &&
          typeof main.extractWarpAwgFields === 'function'
        ) {
          const awgFields = main.extractWarpAwgFields(data);
          if (awgFields.reserved) {
            setModalFieldValue(
              section,
              sectionId,
              'warp_reserved',
              awgFields.reserved,
            );
          }
          Object.entries(awgFields).forEach(([k, val]) => {
            if (k !== 'reserved') {
              uci.set('tachyon', sectionId, k, val);
            }
          });
        } else {
          const awgKeys = [
            'awg_version',
            'awg_jc',
            'awg_jmin',
            'awg_jmax',
            'awg_s1',
            'awg_s2',
            'awg_s3',
            'awg_s4',
            'awg_h1',
            'awg_h2',
            'awg_h3',
            'awg_h4',
            'awg_i1',
            'awg_i2',
            'awg_i3',
            'awg_i4',
            'awg_i5',
          ];
          awgKeys.forEach((k) => {
            const val =
              data[k] !== undefined ? data[k] : data[k.replace(/^awg_/, '')];
            if (val !== undefined && val !== null && String(val) !== '') {
              uci.set('tachyon', sectionId, k, String(val));
            }
          });
        }
        const epSuffix = data.endpoint
          ? ` (${data.endpoint}${data.rtt_ms != null ? `, ${data.rtt_ms} ms` : ''})`
          : '';
        ui.addNotification(
          null,
          E('p', _('WARP configuration generated and filled.') + epSuffix),
          'info',
        );
      })
      .catch((err) => {
        ui.addNotification(
          null,
          E('p', _('WARP generation failed: %s').format(err.message || err)),
          'error',
        );
      })
      .finally(() => {
        if (btn) btn.disabled = false;
      });
  };

  o = section.taboption(
    'general',
    form.DynamicList,
    'warp_local_address',
    _('Client Tunnel IP / CIDR'),
  );
  o.modalonly = true;
  o.placeholder = '172.16.0.2/32';
  o.depends('source_type', 'warp');
  o.load = function (section_id) {
    const rawPrimary = uci.get('tachyon', section_id, 'warp_local_address');
    const items = [];
    if (rawPrimary !== undefined && rawPrimary !== null) {
      if (Array.isArray(rawPrimary)) items.push(...rawPrimary);
      else items.push(rawPrimary);
    } else {
      const legacyV4 = uci.get('tachyon', section_id, 'warp_ipv4');
      const legacyV6 = uci.get('tachyon', section_id, 'warp_ipv6');
      const legacyWg = uci.get('tachyon', section_id, 'wg_local_address');
      if (legacyV4) items.push(legacyV4);
      if (legacyV6) items.push(legacyV6);
      if (items.length === 0 && legacyWg !== undefined && legacyWg !== null) {
        if (Array.isArray(legacyWg)) items.push(...legacyWg);
        else items.push(legacyWg);
      }
    }
    const out = [];
    items.forEach((entry) => {
      String(entry || '')
        .split(/[\s,]+/)
        .map((s) => s.trim())
        .filter(Boolean)
        .forEach((addr) => {
          if (!out.includes(addr)) out.push(addr);
        });
    });
    return out;
  };
  o.write = function (section_id, formvalue) {
    const items = Array.isArray(formvalue)
      ? formvalue
      : formvalue != null
        ? [formvalue]
        : [];
    const out = [];
    items.forEach((entry) => {
      String(entry || '')
        .split(/[\s,]+/)
        .map((s) => s.trim())
        .filter(Boolean)
        .forEach((addr) => {
          if (!out.includes(addr)) out.push(addr);
        });
    });
    uci.unset('tachyon', section_id, 'warp_ipv4');
    uci.unset('tachyon', section_id, 'warp_ipv6');
    uci.unset('tachyon', section_id, 'wg_local_address');
    if (out.length > 0) {
      return uci.set('tachyon', section_id, 'warp_local_address', out);
    }
    return uci.unset('tachyon', section_id, 'warp_local_address');
  };
  o.remove = function (section_id) {
    uci.unset('tachyon', section_id, 'warp_local_address');
    uci.unset('tachyon', section_id, 'warp_ipv4');
    uci.unset('tachyon', section_id, 'warp_ipv6');
    uci.unset('tachyon', section_id, 'wg_local_address');
  };

  o = section.taboption(
    'general',
    form.Value,
    'warp_private_key',
    _('WARP Private Key'),
  );
  o.modalonly = true;
  o.password = true;
  o.depends('source_type', 'warp');

  o = section.taboption(
    'general',
    form.Value,
    'warp_peer_public_key',
    _('WARP Peer Public Key'),
  );
  o.modalonly = true;
  o.placeholder = 'bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=';
  o.depends('source_type', 'warp');

  o = section.taboption(
    'general',
    form.Value,
    'warp_server',
    _('WARP Endpoint Server'),
  );
  o.modalonly = true;
  o.placeholder = 'engage.cloudflareclient.com';
  o.depends('source_type', 'warp');

  o = section.taboption(
    'general',
    form.Value,
    'warp_server_port',
    _('WARP Endpoint Port'),
  );
  o.modalonly = true;
  o.placeholder = '2408';
  o.depends('source_type', 'warp');

  o = section.taboption(
    'general',
    form.Value,
    'warp_reserved',
    _('WARP Reserved Bytes'),
    _('3 comma-separated integers or Base64 client_id.'),
  );
  o.modalonly = true;
  o.placeholder = '0,0,0';
  o.depends('source_type', 'warp');

  o = section.taboption('general', form.Value, 'warp_mtu', _('MTU'));
  o.modalonly = true;
  o.placeholder = '1280';
  o.depends('source_type', 'warp');

  o = section.taboption(
    'general',
    form.Value,
    'warp_fake_packets',
    _('Fake Packets Count Range'),
  );
  o.modalonly = true;
  o.placeholder = '5-10';
  o.depends('source_type', 'warp');

  o = section.taboption(
    'general',
    form.Value,
    'warp_fake_packets_size',
    _('Fake Packets Size Range'),
  );
  o.modalonly = true;
  o.placeholder = '40-100';
  o.depends('source_type', 'warp');

  o = section.taboption(
    'general',
    form.Value,
    'warp_fake_packets_delay',
    _('Fake Packets Delay Range (ms)'),
  );
  o.modalonly = true;
  o.placeholder = '20-250';
  o.depends('source_type', 'warp');

  o = section.taboption(
    'general',
    form.Value,
    'warp_fake_packets_mode',
    _('Fake Packets Mode'),
  );
  o.modalonly = true;
  o.placeholder = 'm4';
  o.depends('source_type', 'warp');

  /* @tachyon-full-only:start */
  // ── 5b. Cloudflare WARP Auto (Managed Pool) ───────────────────────────────
  const _ensureWarpAutoSaStyles = () => {
    if (
      typeof document === 'undefined' ||
      typeof document.createElement !== 'function' ||
      !document.head
    ) {
      return;
    }
    const existing = document.getElementById('tachyon-warp-auto-sa-css');
    if (existing) existing.remove();
    const style = document.createElement('style');
    style.id = 'tachyon-warp-auto-sa-css';
    style.textContent = `
.tachyon-wa-select__native{display:none !important}
.tachyon-wa-select{position:relative;width:100%;min-width:0;max-width:100%;box-sizing:border-box}
.tachyon-wa-select__trigger{display:flex;align-items:center;justify-content:space-between;gap:8px;width:100%;min-height:36px;padding:6px 10px;border-radius:var(--r-btn,8px);border:1px solid var(--border-strong,rgba(255,255,255,.15));background:var(--surface,#141416);color:var(--text,#f5f5f7);font-size:13px;line-height:1.35;text-align:left;cursor:pointer;box-sizing:border-box;transition:border-color .14s ease,box-shadow .14s ease,background-color .14s ease}
.tachyon-wa-select__trigger:hover{border-color:var(--border-hi,rgba(255,255,255,.24))}
.tachyon-wa-select.is-open{z-index:3600}
.tachyon-wa-select.is-open>.tachyon-wa-select__trigger{border-color:var(--accent,#0a84ff);box-shadow:0 0 0 3px var(--accent-soft,rgba(10,132,255,.16))}
.tachyon-view .cbi-value:has(.tachyon-wa-select.is-open),#modal_overlay .cbi-value:has(.tachyon-wa-select.is-open),.cbi-modal .cbi-value:has(.tachyon-wa-select.is-open){position:relative !important;z-index:3500 !important}
.tachyon-wa-select__label{flex:1 1 auto;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.tachyon-wa-select__chev{flex:0 0 auto;display:inline-flex;align-items:center;justify-content:center;color:var(--text2,#a1a1a6);transition:transform .15s ease}
.tachyon-wa-select.is-open .tachyon-wa-select__chev{transform:rotate(180deg);color:var(--accent-text,#409cff)}
.tachyon-wa-select__panel{position:absolute;top:calc(100% + 4px);left:0;right:0;z-index:3600;max-height:240px;overflow-y:auto;padding:4px;border-radius:var(--r-btn,8px);border:1px solid var(--border-strong,rgba(255,255,255,.15));background:var(--surface,#141416);box-shadow:var(--shadow-popover,0 18px 44px rgba(0,0,0,.62));box-sizing:border-box;display:flex;flex-direction:column;gap:2px}
.tachyon-wa-select__panel[hidden]{display:none !important}
.tachyon-wa-select__opt{display:flex;align-items:center;justify-content:space-between;gap:8px;width:100%;padding:7px 10px;border:none;border-radius:6px;background:transparent;color:var(--text,#f5f5f7);font-size:13px;line-height:1.35;text-align:left;cursor:pointer;box-sizing:border-box;transition:background-color .12s ease,color .12s ease}
.tachyon-wa-select__opt:hover{background:var(--hover,#1c1c1f)}
.tachyon-wa-select__opt.is-selected{background:var(--accent-soft,rgba(10,132,255,.16));color:var(--accent-text,#409cff);font-weight:500}
.tachyon-wa-select__check{flex:0 0 auto;font-size:12px;opacity:.95}
.tachyon-warp-auto-widget{border:1px solid var(--border,rgba(255,255,255,.08));border-radius:var(--r-card,12px);padding:12px 14px;background:var(--surface,#141416);color:var(--text,#f5f5f7);font-size:12.5px;box-sizing:border-box}
.tachyon-wa-topbar{display:flex;flex-wrap:wrap;gap:8px;align-items:center;justify-content:space-between;margin-bottom:10px}
.tachyon-wa-pills{display:flex;flex-wrap:wrap;gap:6px;align-items:center}
.tachyon-wa-pill{display:inline-flex;align-items:center;gap:4px;padding:2px 8px;border-radius:var(--r-xs,6px);font-family:var(--sans,system-ui,-apple-system,sans-serif);font-size:11px;font-weight:500;line-height:1.4;font-variant-numeric:tabular-nums;border:1px solid var(--border,rgba(255,255,255,.08));background:var(--surface2,#1c1c1f);color:var(--text2,#a1a1a6)}
.tachyon-wa-pill--ok{color:var(--success,#30d158);border-color:var(--success-border,rgba(48,209,88,.34));background:var(--success-soft,rgba(48,209,88,.13))}
.tachyon-wa-pill--warn{color:var(--warn,#ff9f0a);border-color:var(--warn-border,rgba(255,159,10,.35));background:var(--warn-soft,rgba(255,159,10,.13))}
.tachyon-wa-pill--danger{color:var(--danger,#ff453a);border-color:var(--danger-border,rgba(255,69,58,.36));background:var(--danger-soft,rgba(255,69,58,.13))}
.tachyon-wa-pill--accent{color:var(--accent-text,#409cff);border-color:var(--accent-ring,rgba(10,132,255,.36));background:var(--accent-soft,rgba(10,132,255,.16))}
.tachyon-wa-err-box{margin-bottom:8px;padding:8px 10px;border-radius:var(--r-btn,8px);border:1px solid var(--danger-border,rgba(255,69,58,.36));background:var(--danger-soft,rgba(255,69,58,.13));color:var(--text,#f5f5f7);font-size:12px;line-height:1.4;overflow-wrap:anywhere;word-break:break-word}
.tachyon-wa-err-title{font-weight:500;color:var(--danger,#ff453a)}
.tachyon-wa-err-details{margin-top:4px;font-size:11px;color:var(--text2,#a1a1a6)}
.tachyon-wa-err-details summary{cursor:pointer;user-select:none}
.tachyon-wa-err-details pre{margin:6px 0 0;padding:8px;border-radius:6px;border:1px solid var(--border,rgba(255,255,255,.08));background:var(--bg,#0b0b0c);white-space:pre-wrap;overflow-wrap:anywhere;word-break:break-word;font-family:var(--mono,monospace);font-size:11px;color:var(--text2,#a1a1a6)}
.tachyon-wa-warn-box{margin-bottom:8px;padding:8px 10px;border-radius:var(--r-btn,8px);border:1px solid var(--warn-border,rgba(255,159,10,.35));background:var(--warn-soft,rgba(255,159,10,.13));color:var(--warn,#ff9f0a);font-size:12px;line-height:1.4}
.tachyon-wa-scan-meta{margin-bottom:8px;font-size:11.5px;color:var(--text2,#a1a1a6);font-variant-numeric:tabular-nums}
.tachyon-wa-table-wrap{overflow-x:auto;border:1px solid var(--border,rgba(255,255,255,.08));border-radius:var(--r-btn,8px);background:var(--bg,#0b0b0c)}
.tachyon-wa-slots-table{width:100%;border-collapse:collapse;font-size:12px}
.tachyon-wa-slots-table thead th{padding:7px 9px;text-align:left;font-size:11px;font-weight:600;color:var(--text3,#7f7f84);border-bottom:1px solid var(--border,rgba(255,255,255,.08));white-space:nowrap}
.tachyon-wa-slots-table tbody tr{border-top:1px solid var(--border,rgba(255,255,255,.08))}
.tachyon-wa-slots-table tbody tr:first-child{border-top:none}
.tachyon-wa-slots-table tbody tr:hover{background:var(--row-hover,rgba(255,255,255,.03))}
.tachyon-wa-slots-table tbody td{padding:7px 9px;vertical-align:middle}
.tachyon-wa-node-tag{font-family:var(--mono,monospace);font-size:12px;font-weight:500;color:var(--text,#f5f5f7);white-space:nowrap}
.tachyon-wa-node-sub{margin-top:2px;font-family:var(--mono,monospace);font-size:11px;color:var(--text2,#a1a1a6);white-space:nowrap}
.tachyon-wa-geo{white-space:nowrap;font-size:12px;color:var(--text2,#a1a1a6)}
.tachyon-wa-rtt{white-space:nowrap;font-variant-numeric:tabular-nums;font-size:12px;color:var(--text,#f5f5f7)}
.tachyon-wa-rtt-muted{color:var(--text3,#7f7f84)}
.tachyon-wa-badges{display:flex;flex-wrap:wrap;gap:4px;align-items:center}
.tachyon-wa-badge{display:inline-flex;align-items:center;gap:4px;padding:2px 8px;border-radius:var(--r-xs,6px);font-family:var(--sans,system-ui,-apple-system,sans-serif);font-size:11px;font-weight:500;line-height:1.4;font-variant-numeric:tabular-nums}
.tachyon-wa-details{margin-top:4px;font-size:11px;color:var(--text2,#a1a1a6)}
.tachyon-wa-details summary{cursor:pointer;user-select:none}
.tachyon-wa-slot-tag{display:inline-flex;align-items:center;gap:4px;padding:2px 8px;border-radius:var(--r-xs,6px);border:1px solid var(--accent-ring,rgba(10,132,255,.36));background:var(--accent-soft,rgba(10,132,255,.16));color:var(--accent-text,#409cff);font-family:var(--sans,system-ui,-apple-system,sans-serif);font-size:11px;font-weight:500;line-height:1.4;font-variant-numeric:tabular-nums}
.tachyon-wa-ghost-btn{padding:3px 9px !important;font-size:11px !important;background:transparent !important;color:var(--text2,#a1a1a6) !important;border:1px solid var(--border-strong,rgba(255,255,255,.15)) !important}
.tachyon-wa-ghost-btn:hover{background:var(--hover,#1c1c1f) !important;color:var(--text,#f5f5f7) !important}
.tachyon-wa-actions{display:flex;flex-wrap:wrap;gap:6px;margin-top:10px;padding-top:10px;border-top:1px solid var(--border,rgba(255,255,255,.08))}
.tachyon-wa-override-hdr{margin:6px 0 2px;padding:10px 12px;border-radius:var(--r-btn,8px);border:1px solid var(--border,rgba(255,255,255,.1));border-left:3px solid var(--accent,#0a84ff);background:var(--surface2,#1c1c1f);color:var(--text,#f5f5f7);font-size:12px;line-height:1.45}
.tachyon-wa-override-hdr--masque{border-left-color:var(--accent,#0a84ff);background:linear-gradient(90deg,var(--accent-soft,rgba(10,132,255,.11)),transparent 72%),var(--surface2,#1c1c1f)}
.tachyon-wa-override-hdr--awg{border-left-color:var(--success,#30d158);background:linear-gradient(90deg,var(--success-soft,rgba(48,209,88,.10)),transparent 72%),var(--surface2,#1c1c1f)}
.tachyon-wa-override-hdr__top{display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:6px;margin-bottom:4px}
.tachyon-wa-override-hdr__title{font-weight:600;font-size:12.5px;color:var(--text,#f5f5f7)}
.tachyon-wa-override-hdr__badge{display:inline-flex;align-items:center;padding:1px 8px;border-radius:999px;font-size:10.5px;font-weight:600;background:var(--accent-soft,rgba(10,132,255,.16));color:var(--accent-text,#409cff);border:1px solid var(--accent-ring,rgba(10,132,255,.35))}
.tachyon-wa-override-hdr--awg .tachyon-wa-override-hdr__badge{background:var(--success-soft,rgba(48,209,88,.13));color:var(--success,#30d158);border-color:var(--success-border,rgba(48,209,88,.34))}
.tachyon-wa-override-hdr__desc{color:var(--text2,#a1a1a6);font-size:11.5px;margin-bottom:6px}
.tachyon-wa-override-hdr__defaults{display:inline-block;padding:3px 7px;border-radius:6px;border:1px solid var(--border,rgba(255,255,255,.08));background:var(--bg,#0b0b0c);font-family:var(--mono,monospace);font-size:11px;color:var(--text2,#a1a1a6);word-break:break-word}
@media (max-width:768px){
  .tachyon-warp-auto-widget{padding:10px;font-size:12px}
  .tachyon-wa-topbar{flex-direction:column;align-items:stretch}
  .tachyon-wa-slots-table th,.tachyon-wa-slots-table td{padding:5px 6px;font-size:11px}
  .tachyon-wa-checks-col{min-width:190px}
}`;
    document.head.appendChild(style);
  };
  if (warpAutoSupported) _ensureWarpAutoSaStyles();

  const _enhanceWarpAutoSelect = (opt: any) => {
    const origRender = opt.renderWidget;
    if (typeof origRender !== 'function') return;
    opt.renderWidget = function (
      sectionId: string,
      optionIndex: number,
      cfgvalue: string,
    ) {
      const frameEl = origRender.call(this, sectionId, optionIndex, cfgvalue);
      if (
        !frameEl ||
        typeof frameEl.querySelector !== 'function' ||
        typeof document === 'undefined'
      ) {
        return frameEl;
      }
      const sel = frameEl.querySelector('select') as HTMLSelectElement | null;
      if (!sel) return frameEl;
      if (warpAutoSupported) _ensureWarpAutoSaStyles();

      sel.classList.add('tachyon-wa-select__native');
      sel.style.setProperty('display', 'none', 'important');
      sel.tabIndex = -1;
      sel.setAttribute('aria-hidden', 'true');

      const ns = 'http://www.w3.org/2000/svg';
      const chevIcon =
        typeof document.createElementNS === 'function'
          ? (() => {
              const svg = document.createElementNS(ns, 'svg');
              svg.setAttribute('width', '14');
              svg.setAttribute('height', '14');
              svg.setAttribute('viewBox', '0 0 24 24');
              svg.setAttribute('fill', 'none');
              svg.setAttribute('stroke', 'currentColor');
              svg.setAttribute('stroke-width', '2');
              svg.setAttribute('stroke-linecap', 'round');
              svg.setAttribute('stroke-linejoin', 'round');
              svg.setAttribute('aria-hidden', 'true');
              const p = document.createElementNS(ns, 'path');
              p.setAttribute('d', 'm6 9 6 6 6-6');
              svg.appendChild(p);
              return svg;
            })()
          : E('span', {}, '▾');

      const labelEl = E('span', { class: 'tachyon-wa-select__label' }, '');
      const triggerBtn = E(
        'button',
        {
          type: 'button',
          class: 'tachyon-wa-select__trigger',
          'aria-haspopup': 'listbox',
          'aria-expanded': 'false',
        },
        [labelEl, E('span', { class: 'tachyon-wa-select__chev' }, [chevIcon])],
      ) as HTMLButtonElement;
      const panelEl = E('div', {
        class: 'tachyon-wa-select__panel',
        role: 'listbox',
        hidden: '',
      }) as HTMLElement;
      const box = E('div', { class: 'tachyon-wa-select' }, [
        triggerBtn,
        panelEl,
      ]) as HTMLElement;

      const closePanel = () => {
        box.classList.remove('is-open');
        panelEl.hidden = true;
        triggerBtn.setAttribute('aria-expanded', 'false');
      };

      const renderOptions = () => {
        const curVal = sel.value;
        const selectedOpt =
          (sel.selectedIndex >= 0 ? sel.options[sel.selectedIndex] : null) ||
          sel.options[0] ||
          null;
        labelEl.textContent = selectedOpt ? selectedOpt.text : '';
        triggerBtn.disabled = Boolean(sel.disabled);

        const optNodes: any[] = [];
        for (let i = 0; i < sel.options.length; i++) {
          const op = sel.options[i];
          const isSel = op.value === curVal;
          optNodes.push(
            E(
              'button',
              {
                type: 'button',
                role: 'option',
                'aria-selected': isSel ? 'true' : 'false',
                class: `tachyon-wa-select__opt${isSel ? ' is-selected' : ''}`,
                click: (ev: Event) => {
                  ev.preventDefault();
                  ev.stopPropagation();
                  if (sel.disabled) return;
                  sel.value = op.value;
                  sel.dispatchEvent(new Event('change', { bubbles: true }));
                  renderOptions();
                  closePanel();
                  triggerBtn.focus();
                },
              },
              [
                E('span', { style: 'flex:1 1 auto;min-width:0;' }, op.text),
                ...(isSel
                  ? [E('span', { class: 'tachyon-wa-select__check' }, '✓')]
                  : []),
              ],
            ),
          );
        }
        panelEl.replaceChildren(...optNodes);
      };

      renderOptions();
      sel.addEventListener('change', renderOptions);

      triggerBtn.addEventListener('click', (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        if (sel.disabled) return;
        const willOpen = panelEl.hidden;
        if (typeof document.querySelectorAll === 'function') {
          document
            .querySelectorAll('.tachyon-wa-select.is-open')
            .forEach((el) => {
              if (el !== box) {
                el.classList.remove('is-open');
                const p = el.querySelector(
                  '.tachyon-wa-select__panel',
                ) as HTMLElement | null;
                const b = el.querySelector('.tachyon-wa-select__trigger');
                if (p) p.hidden = true;
                if (b) b.setAttribute('aria-expanded', 'false');
              }
            });
        }
        if (willOpen) {
          renderOptions();
          box.classList.add('is-open');
          panelEl.hidden = false;
          triggerBtn.setAttribute('aria-expanded', 'true');
        } else {
          closePanel();
        }
      });

      triggerBtn.addEventListener('keydown', (ev: KeyboardEvent) => {
        if (ev.key === 'Escape') closePanel();
      });
      panelEl.addEventListener('keydown', (ev: KeyboardEvent) => {
        if (ev.key === 'Escape') {
          closePanel();
          triggerBtn.focus();
        }
      });

      if (typeof document.addEventListener === 'function') {
        const onDocClick = (ev: MouseEvent) => {
          if (!box.isConnected) {
            document.removeEventListener('click', onDocClick);
            return;
          }
          if (!box.contains(ev.target as Node)) closePanel();
        };
        document.addEventListener('click', onDocClick);
      }

      frameEl.appendChild(box);
      return frameEl;
    };
  };

  const normalizeWaProto = (v?: string | null) =>
    typeof main.normalizeWarpAutoProtocol === 'function'
      ? main.normalizeWarpAutoProtocol(v)
      : String(v || 'auto')
          .trim()
          .toLowerCase() || 'auto';
  const warpAutoDefaultMasqueSni =
    main.WARP_AUTO_DEFAULT_MASQUE_SNI || 'consumer-masque.cloudflareclient.com';
  const warpAutoDefaultAwgI1 =
    main.WARP_AUTO_DEFAULT_AWG_I1 ||
    '<r 2><b 0x858000010001000000000669636c6f756403636f6d0000010001c00c000100010000105a00044d583737>';
  const warpAutoAwg31Def = main.WARP_AUTO_AWG31_DEFAULTS || {
    jc: '16',
    jmin: '40',
    jmax: '120',
    s1: '0',
    s2: '0',
    s3: '0',
    s4: '0',
    h1: '1',
    h2: '2',
    h3: '3',
    h4: '4',
    mtu: '1280',
    i1: warpAutoDefaultAwgI1,
  };
  const warpAutoAwg20Def = main.WARP_AUTO_AWG20_DEFAULTS || {
    jc: '4',
    jmin: '40',
    jmax: '70',
    s1: '0',
    s2: '0',
    h1: '1',
    h2: '2',
    h3: '3',
    h4: '4',
    mtu: '1280',
  };

  const syncWarpAutoAdvancedTransportUi = (
    sectionId: string,
    explicitProto?: string | null,
  ) => {
    if (typeof document === 'undefined') return;
    let rawProto = explicitProto;
    if (!rawProto) {
      const protoSel = document.querySelector(
        `#modal_overlay [data-field$=".${sectionId}.warp_auto_protocol"] select, [data-field="cbid.${UCI_PACKAGE}.${sectionId}.warp_auto_protocol"] select`,
      ) as HTMLSelectElement | null;
      rawProto =
        (protoSel && protoSel.value) ||
        uci.get(UCI_PACKAGE, sectionId, 'warp_auto_protocol') ||
        'auto';
    }
    const proto = normalizeWaProto(String(rawProto));
    const ph =
      typeof main.getWarpAutoAwgPlaceholders === 'function'
        ? main.getWarpAutoAwgPlaceholders(proto)
        : proto === 'awg20'
          ? warpAutoAwg20Def
          : warpAutoAwg31Def;
    const summary =
      typeof main.formatWarpAutoAwgDefaultsSummary === 'function'
        ? main.formatWarpAutoAwgDefaultsSummary(proto)
        : proto === 'awg20'
          ? 'Jc 4 · Jmin 40 · Jmax 70 · S1–S2 0 · H1–H4 1–4 · MTU 1280'
          : 'Jc 16 · Jmin 40 · Jmax 120 · S1–S4 0 · H1–H4 1–4 · MTU 1280 · I1 DNS · Pad 16-128';

    const setFieldPlaceholder = (optName: string, placeholderVal: string) => {
      const input = document.querySelector(
        `[data-field$=".${sectionId}.${optName}"] input[type="text"], [id="widget.cbid.${UCI_PACKAGE}.${sectionId}.${optName}"] input, [id="widget.cbid.${UCI_PACKAGE}.${sectionId}.${optName}"]`,
      ) as HTMLInputElement | null;
      if (input && 'placeholder' in input) {
        input.placeholder = placeholderVal;
      }
    };
    setFieldPlaceholder('warp_auto_awg_jc', ph.jc);
    setFieldPlaceholder('warp_auto_awg_jmax', ph.jmax);

    const mqHdr = document.querySelector(
      `[data-wa-masque-hdr="${sectionId}"]`,
    ) as HTMLElement | null;
    if (mqHdr) {
      const badge = mqHdr.querySelector(
        '[data-wa-hdr-badge]',
      ) as HTMLElement | null;
      if (badge) {
        badge.textContent =
          proto === 'auto'
            ? _tr('Ветка Auto · MASQUE', 'Auto Branch · MASQUE')
            : proto === 'masque-h2'
              ? 'MASQUE HTTP/2 TLS'
              : 'MASQUE HTTP/3 QUIC';
      }
    }

    const awgHdr = document.querySelector(
      `[data-wa-awg-hdr="${sectionId}"]`,
    ) as HTMLElement | null;
    if (awgHdr) {
      const badge = awgHdr.querySelector(
        '[data-wa-hdr-badge]',
      ) as HTMLElement | null;
      const defaultsPill = awgHdr.querySelector(
        '[data-wa-hdr-defaults]',
      ) as HTMLElement | null;
      if (badge) {
        badge.textContent =
          proto === 'awg20'
            ? 'AmneziaWG 2.0'
            : proto === 'auto'
              ? _tr('Ветка Auto · AWG 3.1', 'Auto Branch · AWG 3.1')
              : 'AmneziaWG 3.1';
      }
      if (defaultsPill) {
        defaultsPill.textContent = summary;
      }
    }
  };

  if (warpAutoSupported) {
    o = section.taboption(
      'general',
      form.ListValue,
      'warp_auto_protocol',
      _tr('Протокол WARP Auto', 'WARP Auto Protocol'),
      _tr(
        'Предпочтительный транспорт для автоматически поддерживаемого пула WARP.',
        'Preferred transport protocol for the auto-managed WARP pool.',
      ),
    );
    o.modalonly = true;
    o.default = 'auto';
    o.value(
      'auto',
      _tr(
        'Авто (AWG 3.1 (экспериментально) + MASQUE HTTP/3)',
        'Auto (AWG 3.1 (Experimental) + MASQUE HTTP/3)',
      ),
    );
    o.value(
      'awg20',
      _tr(
        'AmneziaWG 2.0 (классическая обфускация)',
        'AmneziaWG 2.0 (Classic Obfuscation)',
      ),
    );
    o.value(
      'awg31',
      _tr('AmneziaWG 3.1 (экспериментально)', 'AmneziaWG 3.1 (Experimental)'),
    );
    o.value('masque', 'MASQUE (HTTP/3 QUIC)');
    o.value('masque-h2', 'MASQUE (HTTP/2 TLS)');
    o.value('wg', _tr('WireGuard (стандартный)', 'WireGuard (Standard)'));
    o.depends('source_type', 'warp_auto');
    o.cfgvalue = (sectionId: string) =>
      normalizeWaProto(
        uci.get(UCI_PACKAGE, sectionId, 'warp_auto_protocol') || 'auto',
      );
    o.onchange = (_ev: Event, sectionId: string, value: string) => {
      syncWarpAutoAdvancedTransportUi(sectionId, value);
    };
    _enhanceWarpAutoSelect(o);

    o = section.taboption(
      'general',
      form.Value,
      'warp_auto_count',
      _tr('Количество активных узлов (N)', 'Target Active Slots (N)'),
      _tr(
        'Сколько рабочих WARP-подключений (слотов) автоматически поддерживать в источнике (1–16).',
        'Number of working WARP connections (slots) to maintain automatically (1–16).',
      ),
    );
    o.modalonly = true;
    o.default = '3';
    o.datatype = 'range(1,16)';
    o.placeholder = '3';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'general',
      form.Value,
      'warp_auto_interval_mins',
      _tr('Интервал проверки пула (мин)', 'Pool Maintenance Interval (mins)'),
      _tr(
        'Период фоновой проверки деградации (минимум 15 мин; 0 — только вручную). Консервативный режим не меняет исправные слоты.',
        'Background maintenance check interval (minimum 15 mins; 0 = manual only). Conservative mode preserves healthy slots.',
      ),
    );
    o.modalonly = true;
    o.default = '360';
    o.datatype = 'uinteger';
    o.placeholder = '360';
    o.depends('source_type', 'warp_auto');

    const serviceCatalogFallback = Array.isArray(main.FALLBACK_SERVICE_CATALOG)
      ? main.FALLBACK_SERVICE_CATALOG
      : [
          { id: 'telegram', title: 'Telegram', tier: 'service_specific_app' },
          { id: 'discord', title: 'Discord', tier: 'service_specific_app' },
          { id: 'youtube', title: 'YouTube', tier: 'service_specific_app' },
          {
            id: 'openai',
            title: 'OpenAI / ChatGPT',
            tier: 'service_specific_app',
          },
          { id: 'github', title: 'GitHub', tier: 'service_specific_app' },
          { id: 'whatsapp', title: 'WhatsApp', tier: 'service_specific_app' },
          { id: 'reddit', title: 'Reddit', tier: 'service_specific_app' },
        ];

    const servicePickerOption = section.taboption(
      'general',
      form.DynamicList,
      'warp_auto_services',
      _tr('Целевые сервисы (Service-Aware)', 'Target Services (Service-Aware)'),
      _tr(
        'Необязательно: выберите сервисы (Telegram, Discord, YouTube, OpenAI, списки TRS), работоспособность которых проверяется внутри туннеля до отбора.',
        'Optional: select services (Telegram, Discord, YouTube, OpenAI, or TRS lists) verified inside the tunnel before ranking.',
      ),
    );
    servicePickerOption.modalonly = true;
    servicePickerOption.depends('source_type', 'warp_auto');
    servicePickerOption.load = function (sectionId) {
      return typeof main.parseServiceCsv === 'function'
        ? main.parseServiceCsv(
            uci.get(UCI_PACKAGE, sectionId, 'warp_auto_services'),
          )
        : asArray(uci.get(UCI_PACKAGE, sectionId, 'warp_auto_services'));
    };
    servicePickerOption.write = function (sectionId, vals) {
      const clean =
        typeof main.parseServiceCsv === 'function'
          ? main.parseServiceCsv(vals)
          : asArray(vals);
      if (clean.length)
        uci.set(UCI_PACKAGE, sectionId, 'warp_auto_services', clean);
      else uci.unset(UCI_PACKAGE, sectionId, 'warp_auto_services');
    };
    servicePickerOption.remove = function (sectionId) {
      uci.unset(UCI_PACKAGE, sectionId, 'warp_auto_services');
    };
    const _toMultiSelectChoices = (items: any[]) =>
      (items || []).map((it) => ({
        value: String(it.id || ''),
        label: String(it.title || it.id || ''),
        badge:
          it.tier === 'generic_trs_limited' || it.has_deep_probes === false
            ? 'TRS Generic (limited)'
            : _tr('Профиль приложения', 'App Profile'),
        tierName: String(it.group || 'service'),
      }));
    _toMultiSelectChoices(serviceCatalogFallback).forEach((c) => {
      servicePickerOption.value(c.value, `${c.label} [${c.badge}]`);
    });
    let _catalogLoadedOnce = false;
    if (typeof main.attachSearchableMultiSelectToOption === 'function') {
      const msHandle = main.attachSearchableMultiSelectToOption(
        servicePickerOption,
        {
          allowCustom: true,
          choices: _toMultiSelectChoices(serviceCatalogFallback),
          placeholder: _tr('Выберите сервисы...', 'Select target services...'),
          searchPlaceholder: _tr(
            'Поиск сервиса или TRS...',
            'Search service or TRS list...',
          ),
          onBeforeOpen: async () => {
            if (_catalogLoadedOnce) return;
            try {
              const res = await fs.exec('/usr/bin/tachyon', [
                'warp_auto_services',
              ]);
              const parsed = JSON.parse((res && res.stdout) || '{}');
              if (
                parsed &&
                Array.isArray(parsed.services) &&
                parsed.services.length > 0
              ) {
                _catalogLoadedOnce = true;
                if (msHandle && typeof msHandle.updateChoices === 'function') {
                  msHandle.updateChoices(
                    _toMultiSelectChoices(parsed.services),
                  );
                }
              }
            } catch {}
          },
        },
      );
    }

    o = section.taboption(
      'general',
      form.ListValue,
      'warp_auto_match_mode',
      _tr('Режим совпадения сервисов', 'Service Match Mode'),
      _tr(
        'AND (по умолчанию) требует прохождения всех выбранных сервисов с ранней остановкой; ANY допускает совпадение хотя бы одного сервиса.',
        'AND (default) requires all selected services with early exit; ANY accepts candidates passing at least one service.',
      ),
    );
    o.modalonly = true;
    o.default = 'and';
    o.value(
      'and',
      _tr('AND — все выбранные сервисы', 'AND — all selected services'),
    );
    o.value(
      'any',
      _tr('ANY — любой из выбранных', 'ANY — any selected service'),
    );
    o.depends('source_type', 'warp_auto');
    _enhanceWarpAutoSelect(o);

    o = section.taboption(
      'general',
      form.ListValue,
      'warp_auto_resource_tier',
      _tr('Профиль проверок', 'Probe Profile'),
      _tr(
        'Баланс между скоростью отбора, нагрузкой на роутер и детальностью проверок сервисов.',
        'Balance between discovery speed, router load, and service probe depth.',
      ),
    );
    o.modalonly = true;
    o.default = '';
    o.value(
      '',
      _tr('Авто (рекомендуется · по ОЗУ)', 'Auto (recommended · by RAM)'),
    );
    o.value(
      'low',
      _tr(
        'Экономный (128 MiB · ориентир ~192 KiB)',
        'Light (128 MiB · ~192 KiB guide)',
      ),
    );
    o.value(
      'standard',
      _tr(
        'Сбалансированный (256 MiB · ориентир ~384 KiB)',
        'Balanced (256 MiB · ~384 KiB guide)',
      ),
    );
    o.value(
      'high',
      _tr(
        'Подробный (512 MiB+ · ориентир ~1 MiB)',
        'Detailed (512 MiB+ · ~1 MiB guide)',
      ),
    );
    o.depends('source_type', 'warp_auto');
    _enhanceWarpAutoSelect(o);

    o = section.taboption(
      'general',
      form.DummyValue,
      '_warp_auto_status',
      _tr('Статус и слоты WARP Auto', 'WARP Auto Pool Status'),
    );
    o.modalonly = true;
    o.depends('source_type', 'warp_auto');
    o.cfgvalue = function () {
      return '';
    };
    o.renderWidget = function (sectionId) {
      const wrap = E('div', {
        class: 'tachyon-warp-auto-widget',
      });

      let pollTimer: ReturnType<typeof setTimeout> | null = null;
      let lastPayload: any = null;
      let scanPending = false;
      let canceling = false;
      let wasRunning = false;

      const clearPoll = () => {
        if (pollTimer !== null) {
          clearTimeout(pollTimer);
          pollTimer = null;
        }
      };

      const schedulePoll = () => {
        clearPoll();
        pollTimer = setTimeout(() => {
          pollTimer = null;
          if (!wrap.isConnected) return;
          void loadStatus(true);
        }, 1500);
      };

      const renderState = (payload: any, busyText?: string) => {
        const effectivePayload = payload || lastPayload;
        if (payload) lastPayload = payload;
        const children: any[] = [];
        const src =
          (effectivePayload && effectivePayload.source) ||
          (effectivePayload &&
            Array.isArray(effectivePayload.sources) &&
            effectivePayload.sources.find(
              (s: any) => s.source_id === sectionId,
            )) ||
          null;
        const prog = src && src.scan_progress ? src.scan_progress : null;
        const isRunning = Boolean((prog && prog.running) || scanPending);

        const nativeVer = String(
          (effectivePayload && effectivePayload.native_scanner_version) || '',
        );
        const engineLabel = 'WARP Auto' + (nativeVer ? ` v${nativeVer}` : '');

        const healthyCount = src ? Number(src.healthy_slots || 0) : 0;
        const targetCount = src ? Number(src.target_count || 0) : 0;
        const progressLabel =
          prog && prog.running
            ? `${_tr('Сканирование', 'Scanning')}: ${prog.phase || 'running'}${prog.total ? ` (${prog.checked || 0}/${prog.total}${prog.found ? `, +${prog.found}` : ''})` : ''}`
            : busyText || '';

        const buttons: any[] = [
          E(
            'button',
            {
              type: 'button',
              class: 'cbi-button cbi-button-action',
              disabled: Boolean(isRunning || busyText) || undefined,
              click: () => void triggerScan(),
            },
            isRunning
              ? progressLabel || _tr('Сканирование...', 'Scanning...')
              : busyText || _tr('Сканировать / Починить', 'Scan / Repair Pool'),
          ),
        ];

        if (isRunning) {
          buttons.push(
            E(
              'button',
              {
                type: 'button',
                class: 'cbi-button cbi-button-negative',
                disabled: canceling || undefined,
                click: () => void cancelScan(),
              },
              canceling
                ? _tr('Отмена...', 'Cancelling...')
                : _tr('Отменить', 'Cancel'),
            ),
          );
        }

        const slots = (
          src && Array.isArray(src.slots) ? src.slots : []
        ) as any[];
        const hasServiceCheckResults = slots.some(
          (s) =>
            s &&
            ((s.service_evaluations &&
              Object.keys(s.service_evaluations).length > 0) ||
              Boolean(s.last_error)),
        );
        const hasResettableState = Boolean(
          src &&
            (src.last_error ||
              Number(src.last_candidates_count || 0) > 0 ||
              Number(src.last_duration_ms || 0) > 0 ||
              Number(src.partial_slots || 0) > 0 ||
              Number(src.stale_slots || 0) > 0 ||
              hasServiceCheckResults),
        );

        buttons.push(
          E(
            'button',
            {
              type: 'button',
              class: 'cbi-button tachyon-wa-ghost-btn',
              disabled: Boolean(busyText) || undefined,
              click: () => void loadStatus(false),
            },
            _tr('Обновить', 'Refresh'),
          ),
        );

        buttons.push(
          E(
            'button',
            {
              type: 'button',
              class: 'cbi-button tachyon-wa-ghost-btn',
              disabled:
                Boolean(isRunning || busyText || !hasResettableState) ||
                undefined,
              click: () => void resetScanState(),
            },
            _tr('Сбросить', 'Reset'),
          ),
        );

        const topBar = E('div', { class: 'tachyon-wa-topbar' }, [
          E('div', { class: 'tachyon-wa-pills' }, [
            E('span', { class: 'tachyon-wa-pill badge' }, engineLabel),
            src
              ? E(
                  'span',
                  {
                    class: `tachyon-wa-pill badge ${healthyCount > 0 ? 'tachyon-wa-pill--ok badge-ok' : 'tachyon-wa-pill--warn badge-warn'}`,
                  },
                  `${_tr('Здоровых слотов', 'Healthy slots')}: ${healthyCount}/${targetCount}`,
                )
              : E(
                  'span',
                  { style: 'color:var(--text3,#7f7f84);font-size:12px;' },
                  _tr(
                    'Сохраните источник и нажмите «Сканировать»',
                    'Save source first, then click Scan / Repair',
                  ),
                ),
            ...(src && Array.isArray(src.services) && src.services.length > 0
              ? [
                  E(
                    'span',
                    {
                      class: 'tachyon-wa-pill badge tachyon-wa-pill--accent',
                    },
                    `${_tr('Сервисы', 'Services')} (${String(src.match_mode || 'and').toUpperCase()}): ${src.qualified_slots || 0} OK · ${src.partial_slots || 0} partial${src.stale_slots ? ` · ${src.stale_slots} stale` : ''}${src.untested_slots ? ` · ${src.untested_slots} untested` : ''}`,
                  ),
                ]
              : []),
          ]),
          E('div', { class: 'tachyon-wa-pills' }, buttons),
        ]);
        children.push(topBar);

        const hasEvaluatedServiceResults = Boolean(
          src &&
            (Number(src.partial_slots || 0) > 0 ||
              Number(src.stale_slots || 0) > 0 ||
              slots.some(
                (s) =>
                  s &&
                  s.service_evaluations &&
                  Object.keys(s.service_evaluations).length > 0,
              )),
        );
        if (
          !isRunning &&
          src &&
          Array.isArray(src.services) &&
          src.services.length > 0 &&
          slots.length > 0 &&
          Number(src.qualified_slots || 0) === 0 &&
          hasEvaluatedServiceResults
        ) {
          children.push(
            E(
              'div',
              { class: 'tachyon-wa-warn-box' },
              _tr(
                'Ни один активный слот не прошёл полностью выбранную комбинацию сервисов. Нажмите «Сканировать» или откройте детали проверок ниже.',
                'No active slot currently matches all selected service requirements. Click Scan / Repair or inspect Check details below.',
              ),
            ),
          );
        }

        if (!isRunning && src && src.last_error) {
          const formatted =
            typeof main.formatWarpAutoErrorBanner === 'function'
              ? main.formatWarpAutoErrorBanner(String(src.last_error))
              : { summary: String(src.last_error), details: '' };
          const errChildren: any[] = [
            E('div', { class: 'tachyon-wa-err-title' }, formatted.summary),
          ];
          if (formatted.details) {
            errChildren.push(
              E('details', { class: 'tachyon-wa-err-details' }, [
                E(
                  'summary',
                  {},
                  _tr('Технические детали', 'Technical details'),
                ),
                E('pre', {}, formatted.details),
              ]),
            );
          }
          children.push(E('div', { class: 'tachyon-wa-err-box' }, errChildren));
        }

        if (
          src &&
          (src.last_candidates_count > 0 || src.last_duration_ms > 0)
        ) {
          const durSuffix = src.last_duration_ms
            ? ` · ${(Number(src.last_duration_ms) / 1000).toFixed(1)}s`
            : '';
          children.push(
            E(
              'div',
              { class: 'tachyon-wa-scan-meta' },
              `${_tr('Последнее сканирование', 'Last scan')}: ${_tr('кандидатов', 'candidates')} ${src.last_candidates_count} · ${_tr('гео/colo', 'geo')} ${src.filtered_out_geo} · ${_tr('данные', 'data')} ${src.filtered_out_data} · ${_tr('сервисы', 'apps')} ${src.filtered_out_apps}${durSuffix}`,
            ),
          );
        }

        if (slots.length > 0) {
          const rows = slots.map((slot) => {
            const checks: string[] = [];
            if (slot.data_ok) {
              checks.push(
                `${Math.round(Number(slot.data_bytes || 0) / 1024)}K`,
              );
            }
            if (slot.youtube_ok === true) checks.push('YT');
            else if (slot.youtube_ok === false) checks.push('!YT');
            if (slot.discord_ok === true) checks.push('DC');
            else if (slot.discord_ok === false) checks.push('!DC');
            if (slot.telegram_ok === true) checks.push('TG');
            else if (slot.telegram_ok === false) checks.push('!TG');
            if (slot.custom_url_ok === true) checks.push('URL');
            else if (slot.custom_url_ok === false) checks.push('!URL');

            const health = String(slot.health || 'empty');
            const healthBadgeClass =
              health === 'healthy'
                ? 'badge badge-ok tachyon-wa-pill tachyon-wa-pill--ok'
                : health === 'degraded' || health === 'suspect'
                  ? 'badge badge-warn tachyon-wa-pill tachyon-wa-pill--warn'
                  : health === 'unreachable'
                    ? 'badge badge-danger tachyon-wa-pill tachyon-wa-pill--danger'
                    : 'badge badge-off tachyon-wa-pill';

            const stateBadges: any[] = [
              E('span', { class: healthBadgeClass }, health),
            ];
            if (slot.manually_selected) {
              stateBadges.push(
                E('span', { class: 'badge tachyon-wa-slot-tag' }, 'active'),
              );
            }
            if (slot.failover_bound) {
              stateBadges.push(
                E('span', { class: 'badge tachyon-wa-slot-tag' }, 'failover'),
              );
            }

            const svcEvals =
              slot.service_evaluations &&
              typeof slot.service_evaluations === 'object'
                ? Object.values(slot.service_evaluations as Record<string, any>)
                : [];
            const svcCellChildren: any[] = [];
            if (
              svcEvals.length > 0 &&
              typeof main.classifyServiceBadge === 'function'
            ) {
              svcCellChildren.push(
                E(
                  'div',
                  { class: 'tachyon-wa-badges' },
                  svcEvals.map((ev: any) => {
                    const pres = main.classifyServiceBadge(ev);
                    return E(
                      'span',
                      {
                        class: 'tachyon-wa-badge',
                        style: `background:${pres.bg};color:${pres.fg};border:1px solid ${pres.border || 'var(--border,rgba(255,255,255,.08))'};`,
                        title:
                          ev.confidence_note || ev.failure_reason || pres.label,
                      },
                      `${ev.service_id}: ${pres.label}`,
                    );
                  }),
                ),
              );
              const detailLines = svcEvals
                .filter(
                  (ev: any) =>
                    (Array.isArray(ev.checks) && ev.checks.length > 0) ||
                    (Array.isArray(ev.verified_aspects) &&
                      ev.verified_aspects.length > 0) ||
                    (Array.isArray(ev.unverified_aspects) &&
                      ev.unverified_aspects.length > 0) ||
                    ev.confidence_note ||
                    ev.failure_reason,
                )
                .map((ev: any) => {
                  const sub = Array.isArray(ev.checks)
                    ? ev.checks
                        .map(
                          (c: any) =>
                            `${c.ok ? '✓' : '✗'} ${c.check_id}${c.status_code ? ` (${c.status_code})` : ''} ${c.elapsed_ms || 0}ms`,
                        )
                        .join(', ')
                    : '';
                  const vAsp =
                    Array.isArray(ev.verified_aspects) &&
                    ev.verified_aspects.length > 0
                      ? ` [✓ ${ev.verified_aspects.join(', ')}]`
                      : '';
                  const uAsp =
                    Array.isArray(ev.unverified_aspects) &&
                    ev.unverified_aspects.length > 0
                      ? ` [? ${ev.unverified_aspects.join(', ')}]`
                      : '';
                  const note = ev.failure_reason || ev.confidence_note || '';
                  return E(
                    'div',
                    {},
                    `${ev.service_id}: ${sub}${vAsp}${uAsp}${note ? ` — ${note}` : ''}`,
                  );
                });
              if (detailLines.length > 0) {
                svcCellChildren.push(
                  E('details', { class: 'tachyon-wa-details' }, [
                    E('summary', {}, _tr('Детали проверок', 'Check details')),
                    ...detailLines,
                  ]),
                );
              }
            } else {
              svcCellChildren.push(E('span', {}, checks.join(' ') || '—'));
            }

            return E('tr', {}, [
              E('td', {}, [
                E(
                  'div',
                  { class: 'tachyon-wa-node-tag' },
                  String(slot.tag || slot.slot),
                ),
                E(
                  'div',
                  { class: 'tachyon-wa-node-sub' },
                  `${slot.protocol || '—'} · ${slot.endpoint || '—'}`,
                ),
              ]),
              E(
                'td',
                { class: 'tachyon-wa-geo' },
                slot.colo
                  ? `${slot.colo} (${slot.colo_country || '?'}) → ${slot.exit_country || '?'}`
                  : '—',
              ),
              E(
                'td',
                {
                  class: slot.latency_ms
                    ? 'tachyon-wa-rtt'
                    : 'tachyon-wa-rtt tachyon-wa-rtt-muted',
                },
                slot.latency_ms
                  ? `${slot.latency_ms}ms / ${Number(slot.loss_pct || 0).toFixed(0)}%`
                  : '—',
              ),
              E('td', { class: 'tachyon-wa-checks-col' }, svcCellChildren),
              E(
                'td',
                { style: 'white-space:nowrap;' },
                E('div', { class: 'tachyon-wa-badges' }, stateBadges),
              ),
              E('td', {}, [
                E(
                  'button',
                  {
                    type: 'button',
                    class: 'cbi-button tachyon-wa-ghost-btn',
                    click: () =>
                      void togglePin(Number(slot.slot), !slot.pinned),
                  },
                  slot.pinned
                    ? _tr('Открепить', 'Unpin')
                    : _tr('Закрепить', 'Pin'),
                ),
              ]),
            ]);
          });
          children.push(
            E('div', { class: 'tachyon-wa-table-wrap' }, [
              E('table', { class: 'tachyon-wa-slots-table' }, [
                E('thead', {}, [
                  E('tr', {}, [
                    E('th', {}, _tr('Узел / Endpoint', 'Node / Endpoint')),
                    E('th', {}, 'Colo → Exit'),
                    E('th', {}, 'RTT / Loss'),
                    E('th', {}, _tr('Проверки', 'Checks')),
                    E('th', {}, _tr('Статус', 'State')),
                    E('th', {}, _tr('Пин', 'Pin')),
                  ]),
                ]),
                E('tbody', {}, rows),
              ]),
            ]),
          );

          const actionBar = E('div', { class: 'tachyon-wa-actions' }, [
            E(
              'button',
              {
                type: 'button',
                class: 'cbi-button tachyon-wa-ghost-btn',
                click: () => void deployAction('balancer', ''),
              },
              _tr('В балансировщик (urltest)', 'Deploy to urltest Balancer'),
            ),
            E(
              'button',
              {
                type: 'button',
                class: 'cbi-button tachyon-wa-ghost-btn',
                click: () => void openSectionDeployModal(),
              },
              _tr('Добавить в секцию', 'Deploy to Section'),
            ),
            E(
              'button',
              {
                type: 'button',
                class: 'cbi-button tachyon-wa-ghost-btn',
                click: () => void openSafeExportModal(),
              },
              _tr('Безопасный экспорт (без ключей)', 'Safe Export (redacted)'),
            ),
          ]);
          children.push(actionBar);
        }

        wrap.replaceChildren(...children);
      };

      const loadStatus = (fromPoll = false) => {
        if (!fromPoll && !scanPending) {
          renderState(null, _tr('Загрузка...', 'Loading...'));
        }
        return fs
          .exec('/usr/bin/tachyon', ['warp_auto_status', sectionId])
          .then((res) => {
            const data = JSON.parse((res && res.stdout) || '{}');
            const src =
              (data && data.source) ||
              (data &&
                Array.isArray(data.sources) &&
                data.sources.find((s: any) => s.source_id === sectionId)) ||
              null;
            const nowRunning = Boolean(
              src && src.scan_progress && src.scan_progress.running,
            );
            if (nowRunning) {
              wasRunning = true;
              scanPending = false;
              renderState(data);
              if (wrap.isConnected) schedulePoll();
            } else {
              const completedNow = wasRunning || scanPending;
              wasRunning = false;
              scanPending = false;
              canceling = false;
              clearPoll();
              renderState(data);
              if (completedNow && src && !src.last_error) {
                ui.addNotification(
                  null,
                  E(
                    'p',
                    _tr('Пул WARP Auto обновлён.', 'WARP Auto pool updated.'),
                  ),
                  'info',
                );
              }
            }
          })
          .catch(() => {
            scanPending = false;
            canceling = false;
            if (!fromPoll) renderState(null);
            else if (wrap.isConnected && wasRunning) schedulePoll();
          });
      };

      const triggerScan = () => {
        scanPending = true;
        wasRunning = true;
        renderState(null, _tr('Запуск сканирования...', 'Starting scan...'));
        return fs
          .exec('/usr/bin/tachyon', ['warp_auto_scan', sectionId, '0', 'async'])
          .then((res) => {
            const data = JSON.parse((res && res.stdout) || '{}');
            if (!data || data.ok === false || data.success === false) {
              throw new Error(
                (data && data.error) ||
                  _tr(
                    'Ошибка запуска сканирования WARP Auto',
                    'Failed to start WARP Auto scan',
                  ),
              );
            }
            if (data.source) {
              renderState(data);
            }
            return loadStatus(true);
          })
          .catch((err) => {
            scanPending = false;
            wasRunning = false;
            clearPoll();
            ui.addNotification(
              null,
              E(
                'p',
                `${_tr('WARP Auto ошибка', 'WARP Auto error')}: ${err.message || err}`,
              ),
              'error',
            );
            return loadStatus(false);
          });
      };

      const cancelScan = () => {
        canceling = true;
        renderState(null);
        return fs
          .exec('/usr/bin/tachyon', ['warp_auto_cancel', sectionId])
          .then(() => loadStatus(true))
          .catch(() => {
            canceling = false;
            return loadStatus(true);
          });
      };

      const resetScanState = () => {
        renderState(null, _tr('Сброс...', 'Resetting...'));
        return fs
          .exec('/usr/bin/tachyon', ['warp_auto_reset', sectionId])
          .then((res) => {
            const data = JSON.parse((res && res.stdout) || '{}');
            if (!data || data.ok === false || data.success === false) {
              throw new Error(
                (data && data.error) ||
                  _tr(
                    'Не удалось сбросить результаты сканирования',
                    'Failed to reset scan results',
                  ),
              );
            }
            if (data.source) {
              renderState(data);
            }
            ui.addNotification(
              null,
              E(
                'p',
                _tr(
                  'Результаты сканирования и уведомления сброшены.',
                  'Scan results and banners reset.',
                ),
              ),
              'info',
            );
            return loadStatus(false);
          })
          .catch((err) => {
            ui.addNotification(
              null,
              E(
                'p',
                `${_tr('WARP Auto ошибка', 'WARP Auto error')}: ${err.message || err}`,
              ),
              'error',
            );
            return loadStatus(false);
          });
      };

      const togglePin = (slot: number, pinned: boolean) => {
        renderState(null, _tr('Обновление...', 'Updating...'));
        return fs
          .exec('/usr/bin/tachyon', [
            'warp_auto_pin_slot',
            sectionId,
            String(slot),
            pinned ? '1' : '0',
          ])
          .then((res) => {
            const data = JSON.parse((res && res.stdout) || '{}');
            renderState(data);
          })
          .catch(() => loadStatus(false));
      };

      const deployAction = async (
        mode: 'section' | 'balancer',
        targetId: string,
      ) => {
        try {
          const payload =
            typeof main.buildDeployPayload === 'function'
              ? main.buildDeployPayload(sectionId, mode, targetId)
              : { source_id: sectionId, mode, target_id: targetId };
          const res = await fs.exec('/usr/bin/tachyon', [
            'warp_auto_deploy',
            JSON.stringify(payload),
          ]);
          const data = JSON.parse((res && res.stdout) || '{}');
          if (!data || data.ok === false) {
            throw new Error((data && data.error) || 'Deploy failed');
          }
          ui.addNotification(
            null,
            E(
              'p',
              `${_tr('Развёрнуто в', 'Deployed to')} ${data.mode}: ${data.target_id}`,
            ),
            'info',
          );
          void loadStatus(false);
        } catch (err: any) {
          ui.addNotification(
            null,
            E(
              'p',
              `${_tr('Ошибка развёртывания', 'Deploy error')}: ${err?.message || err}`,
            ),
            'error',
          );
        }
      };

      const openSectionDeployModal = () => {
        const secs = (uci.sections(UCI_PACKAGE, 'section') || []).filter(
          (s) => s && s['.name'],
        );
        if (secs.length === 0) {
          ui.addNotification(
            null,
            E(
              'p',
              _tr(
                'Секции маршрутизации не найдены.',
                'No routing sections found.',
              ),
            ),
            'warning',
          );
          return;
        }
        const sel = E(
          'select',
          { class: 'cbi-input-select', style: 'width:100%;margin-top:8px;' },
          secs.map((s) =>
            E(
              'option',
              { value: s['.name'] },
              `${s.label || s.name || s['.name']} (${s['.name']})`,
            ),
          ),
        );
        ui.showModal(
          _tr(
            'Добавить слоты WARP Auto в секцию',
            'Deploy WARP Auto Slots to Section',
          ),
          [
            E(
              'p',
              {},
              _tr(
                'Выберите целевую секцию маршрутизации:',
                'Choose target routing section:',
              ),
            ),
            sel,
            E(
              'div',
              {
                class: 'right',
                style:
                  'margin-top:12px;display:flex;gap:8px;justify-content:flex-end;',
              },
              [
                E(
                  'button',
                  {
                    type: 'button',
                    class: 'cbi-button',
                    click: () => ui.hideModal(),
                  },
                  _tr('Отмена', 'Cancel'),
                ),
                E(
                  'button',
                  {
                    type: 'button',
                    class: 'cbi-button cbi-button-action',
                    click: () => {
                      const chosen = String(
                        (sel as HTMLSelectElement).value || '',
                      );
                      ui.hideModal();
                      if (chosen) void deployAction('section', chosen);
                    },
                  },
                  _tr('Применить', 'Deploy'),
                ),
              ],
            ),
          ],
        );
      };

      const openSafeExportModal = async () => {
        try {
          const res = await fs.exec('/usr/bin/tachyon', [
            'warp_auto_export',
            sectionId,
          ]);
          const text = (res && res.stdout) || '{}';
          const pre = E(
            'textarea',
            {
              readonly: true,
              style:
                'width:100%;min-height:240px;font-family:monospace;font-size:11px;',
            },
            text,
          );
          ui.showModal(
            _tr(
              'Безопасный экспорт (ключевые секреты скрыты)',
              'Safe Export (Secrets Redacted)',
            ),
            [
              pre,
              E(
                'div',
                {
                  class: 'right',
                  style:
                    'margin-top:10px;display:flex;gap:8px;justify-content:flex-end;',
                },
                [
                  E(
                    'button',
                    {
                      type: 'button',
                      class: 'cbi-button cbi-button-action',
                      click: async () => {
                        let copied = false;
                        try {
                          if (
                            navigator.clipboard &&
                            navigator.clipboard.writeText
                          ) {
                            await navigator.clipboard.writeText(text);
                            copied = true;
                          }
                        } catch {
                          copied = false;
                        }
                        if (!copied && typeof document !== 'undefined') {
                          try {
                            const ta = document.createElement('textarea');
                            ta.value = text;
                            ta.setAttribute('readonly', 'true');
                            ta.style.position = 'fixed';
                            ta.style.opacity = '0';
                            document.body?.appendChild(ta);
                            ta.focus();
                            ta.select();
                            copied = Boolean(document.execCommand?.('copy'));
                            ta.remove();
                          } catch {
                            copied = false;
                          }
                        }
                        if (copied) {
                          ui.addNotification(
                            null,
                            E(
                              'p',
                              {},
                              _tr(
                                'JSON скопирован в буфер обмена',
                                'JSON copied to clipboard',
                              ),
                            ),
                            'info',
                          );
                        } else {
                          ui.addNotification(
                            null,
                            E(
                              'p',
                              {},
                              _tr(
                                'Не удалось скопировать автоматически — используйте кнопку «Скачать JSON» или скопируйте текст вручную',
                                'Copy blocked by browser context — use "Download JSON" or copy the text manually',
                              ),
                            ),
                            'warning',
                          );
                        }
                      },
                    },
                    _tr('Копировать', 'Copy JSON'),
                  ),
                  E(
                    'button',
                    {
                      type: 'button',
                      class: 'cbi-button',
                      click: () => {
                        try {
                          const blob = new Blob([text], {
                            type: 'application/json;charset=utf-8',
                          });
                          const url = URL.createObjectURL(blob);
                          const a = document.createElement('a');
                          a.href = url;
                          a.download = `warp-auto-${sectionId}-safe-export.json`;
                          document.body?.appendChild(a);
                          a.click();
                          a.remove();
                          window.setTimeout(
                            () => URL.revokeObjectURL(url),
                            1000,
                          );
                        } catch (dlErr: any) {
                          ui.addNotification(
                            null,
                            E(
                              'p',
                              {},
                              `${_tr('Ошибка скачивания', 'Download error')}: ${dlErr?.message || dlErr}`,
                            ),
                            'error',
                          );
                        }
                      },
                    },
                    _tr('Скачать JSON', 'Download JSON'),
                  ),
                  E(
                    'button',
                    {
                      type: 'button',
                      class: 'cbi-button',
                      click: () => ui.hideModal(),
                    },
                    _tr('Закрыть', 'Close'),
                  ),
                ],
              ),
            ],
          );
        } catch (err: any) {
          ui.addNotification(
            null,
            E(
              'p',
              `${_tr('Ошибка экспорта', 'Export error')}: ${err?.message || err}`,
            ),
            'error',
          );
        }
      };

      void loadStatus(false);
      return wrap;
    };
  }
  /* @tachyon-full-only:end */

  // ── 6. FPTN VPN ───────────────────────────────────────────────────────────
  o = section.taboption(
    'general',
    form.TextValue,
    'access_token',
    _('FPTN Access Token'),
    _('Paste fptn://, fptn:..., or fptnb:... access token.'),
  );
  o.modalonly = true;
  o.rows = 3;
  o.placeholder = 'fptn://...';
  o.depends('source_type', 'fptn');

  o = section.taboption(
    'general',
    form.ListValue,
    'bypass_method',
    _('FPTN Traffic Masking Method'),
  );
  o.modalonly = true;
  o.default = 'obfuscation';
  o.value('obfuscation', _('TLS Obfuscation (Default)'));
  o.value('split', _('TCP Fragmentation (Split)'));
  o.value('plain', _('Plain TLS'));
  o.value('auto-sni', _('Auto-SNI'));
  o.value('reality', _('REALITY Handshake'));
  o.depends('source_type', 'fptn');

  o = section.taboption(
    'general',
    form.Value,
    'preferred_server',
    _('Preferred FPTN Server (Optional)'),
    _('Optional server name or IP from the token to prefer.'),
  );
  o.modalonly = true;
  o.depends('source_type', 'fptn');

  // ── 7. OpenVPN (.ovpn) ────────────────────────────────────────────────────
  o = section.taboption(
    'general',
    form.Button,
    '_load_openvpn_conf',
    _('Import .ovpn File'),
    _(
      'Upload an OpenVPN .ovpn file from your computer to populate all settings and certificates.',
    ),
  );
  o.modalonly = true;
  o.inputtitle = _('Load .ovpn');
  o.inputstyle = 'action';
  o.depends('source_type', 'openvpn');
  o.onclick = function (ev, sectionId) {
    const fileInput = document.createElement('input');
    fileInput.type = 'file';
    fileInput.accept = '.ovpn,.conf,.txt';
    fileInput.style.display = 'none';
    document.body.appendChild(fileInput);
    fileInput.addEventListener('change', () => {
      const file = fileInput.files && fileInput.files[0];
      if (!file) {
        document.body.removeChild(fileInput);
        return;
      }
      const reader = new FileReader();
      reader.onload = (e) => {
        const content = String((e.target && e.target.result) || '');
        setModalFieldValue(section, sectionId, 'openvpn_config', content);
        const parsed = parseOpenvpnConfig(content);
        if (parsed.server)
          setModalFieldValue(
            section,
            sectionId,
            'openvpn_server',
            parsed.server,
          );
        if (parsed.port)
          setModalFieldValue(
            section,
            sectionId,
            'openvpn_server_port',
            parsed.port,
          );
        if (parsed.proto)
          setModalFieldValue(section, sectionId, 'openvpn_proto', parsed.proto);
        if (parsed.cipher)
          setModalFieldValue(
            section,
            sectionId,
            'openvpn_cipher',
            parsed.cipher,
          );
        if (parsed.auth)
          setModalFieldValue(section, sectionId, 'openvpn_auth', parsed.auth);
        if (parsed.mtu)
          setModalFieldValue(section, sectionId, 'openvpn_mtu', parsed.mtu);
        if (parsed.ca)
          setModalFieldValue(section, sectionId, 'openvpn_ca', parsed.ca);
        if (parsed.cert)
          setModalFieldValue(section, sectionId, 'openvpn_cert', parsed.cert);
        if (parsed.key)
          setModalFieldValue(section, sectionId, 'openvpn_key', parsed.key);
        if (parsed.tls_auth)
          setModalFieldValue(
            section,
            sectionId,
            'openvpn_tls_auth',
            parsed.tls_auth,
          );
        if (parsed.tls_crypt)
          setModalFieldValue(
            section,
            sectionId,
            'openvpn_tls_crypt',
            parsed.tls_crypt,
          );
        if (parsed.key_direction !== undefined)
          setModalFieldValue(
            section,
            sectionId,
            'openvpn_key_direction',
            parsed.key_direction,
          );
        ui.addNotification(
          null,
          E('p', _('OpenVPN configuration loaded from %s.').format(file.name)),
          'info',
        );
        document.body.removeChild(fileInput);
      };
      reader.readAsText(file);
    });
    fileInput.click();
  };

  o = section.taboption(
    'general',
    form.Value,
    'openvpn_server',
    _('OpenVPN Server Host / IP'),
  );
  o.modalonly = true;
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.Value,
    'openvpn_server_port',
    _('OpenVPN Server Port'),
  );
  o.modalonly = true;
  o.default = '1194';
  o.placeholder = '1194';
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.ListValue,
    'openvpn_proto',
    _('OpenVPN Protocol'),
  );
  o.modalonly = true;
  o.default = 'udp';
  o.value('udp', 'UDP');
  o.value('tcp', 'TCP');
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.Value,
    'openvpn_username',
    _('Username (Optional)'),
  );
  o.modalonly = true;
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.Value,
    'openvpn_password',
    _('Password (Optional)'),
  );
  o.modalonly = true;
  o.password = true;
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.Value,
    'openvpn_cipher',
    _('Data Cipher'),
  );
  o.modalonly = true;
  o.placeholder = 'AES-256-GCM';
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.Value,
    'openvpn_auth',
    _('Auth Digest'),
  );
  o.modalonly = true;
  o.placeholder = 'SHA256';
  o.depends('source_type', 'openvpn');

  o = section.taboption('general', form.Value, 'openvpn_mtu', _('Tunnel MTU'));
  o.modalonly = true;
  o.placeholder = '1500';
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.TextValue,
    'openvpn_ca',
    _('CA Certificate (<ca>)'),
  );
  o.modalonly = true;
  o.rows = 4;
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.TextValue,
    'openvpn_cert',
    _('Client Certificate (<cert>)'),
  );
  o.modalonly = true;
  o.rows = 4;
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.TextValue,
    'openvpn_key',
    _('Client Private Key (<key>)'),
  );
  o.modalonly = true;
  o.rows = 4;
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.TextValue,
    'openvpn_tls_auth',
    _('TLS-Auth Key (<tls-auth>)'),
  );
  o.modalonly = true;
  o.rows = 3;
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.TextValue,
    'openvpn_tls_crypt',
    _('TLS-Crypt Key (<tls-crypt>)'),
  );
  o.modalonly = true;
  o.rows = 3;
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.ListValue,
    'openvpn_key_direction',
    _('Key Direction'),
  );
  o.modalonly = true;
  o.value('', _('Default / Bi-directional'));
  o.value('0', '0');
  o.value('1', '1');
  o.depends('source_type', 'openvpn');

  o = section.taboption(
    'general',
    form.TextValue,
    'openvpn_config',
    _('Raw OpenVPN Configuration (.ovpn)'),
  );
  o.modalonly = true;
  o.rows = 6;
  o.depends('source_type', 'openvpn');

  // ── 8. Direct Protocol Outbounds (AnyTLS, Naive, Mieru, Snell, MASQUE, OpenConnect, ShadowTLS, TrustTunnel, TewFai)
  const directProtoTypes = [
    'anytls',
    'naive',
    'mieru',
    'trusttunnel',
    'tewfai',
    'csqtt',
    'masque',
    'openconnect',
    'shadowtls',
    'snell',
  ];
  o = section.taboption('general', form.Value, 'server', _('Server Host / IP'));
  o.modalonly = true;
  o.placeholder = 'example.com';
  directProtoTypes.forEach((t) => o.depends('source_type', t));
  // Tor SOCKS5 may live on another host (issue #577); empty keeps 127.0.0.1.
  o.depends('source_type', 'tor');
  // MTProto / Telegram WS Proxy: optional custom WS relay (empty = kws*.web.telegram.org) or MTProto server host.
  o.depends('source_type', 'mtproto');
  o.load = function (sectionId) {
    if (getOutboundOptionSourceType(this, sectionId) === 'csqtt') {
      return String(
        uci.get(UCI_PACKAGE, sectionId, 'csqtt_server') ||
          uci.get(UCI_PACKAGE, sectionId, 'server') ||
          '',
      );
    }
    return String(uci.get(UCI_PACKAGE, sectionId, 'server') || '');
  };
  o.cfgvalue = function (sectionId) {
    return this.load(sectionId);
  };
  o.write = function (sectionId, value) {
    const val = String(value || '').trim();
    if (getOutboundOptionSourceType(this, sectionId) === 'csqtt') {
      if (val) {
        uci.set(UCI_PACKAGE, sectionId, 'server', val);
        uci.set(UCI_PACKAGE, sectionId, 'csqtt_server', val);
      } else {
        uci.unset(UCI_PACKAGE, sectionId, 'server');
        uci.unset(UCI_PACKAGE, sectionId, 'csqtt_server');
      }
      return;
    }
    if (val) uci.set(UCI_PACKAGE, sectionId, 'server', val);
    else uci.unset(UCI_PACKAGE, sectionId, 'server');
  };
  o.remove = function (sectionId) {
    uci.unset(UCI_PACKAGE, sectionId, 'server');
    if (getOutboundOptionSourceType(this, sectionId) === 'csqtt') {
      uci.unset(UCI_PACKAGE, sectionId, 'csqtt_server');
    }
  };

  o = section.taboption('general', form.Value, 'server_port', _('Server Port'));
  o.modalonly = true;
  o.default = '443';
  o.placeholder = '443, 2000-2010';
  directProtoTypes.forEach((t) => o.depends('source_type', t));
  o.depends('source_type', 'mtproto');
  o.load = function (sectionId) {
    if (getOutboundOptionSourceType(this, sectionId) === 'csqtt') {
      return String(
        uci.get(UCI_PACKAGE, sectionId, 'csqtt_server_port') ||
          uci.get(UCI_PACKAGE, sectionId, 'csqtt_port') ||
          uci.get(UCI_PACKAGE, sectionId, 'server_port') ||
          '46000',
      );
    }
    const stored = uci.get(UCI_PACKAGE, sectionId, 'server_port');
    return stored != null && stored !== '' && String(stored) !== '0'
      ? String(stored)
      : String(this.default || '443');
  };
  o.cfgvalue = function (sectionId) {
    return this.load(sectionId);
  };
  o.write = function (sectionId, value) {
    const val = String(value || '').trim();
    if (getOutboundOptionSourceType(this, sectionId) === 'csqtt') {
      uci.unset(UCI_PACKAGE, sectionId, 'csqtt_port');
      if (val) {
        uci.set(UCI_PACKAGE, sectionId, 'server_port', val);
        uci.set(UCI_PACKAGE, sectionId, 'csqtt_server_port', val);
      } else {
        uci.unset(UCI_PACKAGE, sectionId, 'server_port');
        uci.unset(UCI_PACKAGE, sectionId, 'csqtt_server_port');
      }
      return;
    }
    if (val) uci.set(UCI_PACKAGE, sectionId, 'server_port', val);
    else uci.unset(UCI_PACKAGE, sectionId, 'server_port');
  };
  o.remove = function (sectionId) {
    uci.unset(UCI_PACKAGE, sectionId, 'server_port');
    if (getOutboundOptionSourceType(this, sectionId) === 'csqtt') {
      uci.unset(UCI_PACKAGE, sectionId, 'csqtt_server_port');
      uci.unset(UCI_PACKAGE, sectionId, 'csqtt_port');
    }
  };
  o.validate = function (_sectionId, value) {
    const raw = `${value || ''}`.trim();
    if (!raw) return true;
    const tokens = raw.split(/[\s,]+/).filter(Boolean);
    for (const tok of tokens) {
      if (/^[0-9]+$/.test(tok)) {
        const p = parseInt(tok, 10);
        if (p < 1 || p > 65535) {
          return _('Port must be between 1 and 65535');
        }
        continue;
      }
      const m = tok.match(/^([0-9]+)[-:]([0-9]+)$/);
      if (m) {
        const lo = parseInt(m[1], 10);
        const hi = parseInt(m[2], 10);
        if (lo >= 1 && hi >= lo && hi <= 65535) {
          continue;
        }
      }
      return _('Specify a port (1-65535) or port range (e.g. 2000-2010)');
    }
    return true;
  };

  o = section.taboption(
    'general',
    form.Value,
    'username',
    _('Username / UUID'),
  );
  o.modalonly = true;
  ['naive', 'mieru', 'trusttunnel', 'tewfai', 'openconnect'].forEach((t) =>
    o.depends('source_type', t),
  );

  o = section.taboption(
    'general',
    form.Value,
    'password',
    _('Password / Key / PSK'),
  );
  o.modalonly = true;
  o.password = true;
  directProtoTypes.forEach((t) => o.depends('source_type', t));
  o.depends('source_type', 'wdtt');
  o.depends({ source_type: 'mtproto', mtproto_telegram_ws: '0' });
  o.load = function (sectionId) {
    if (getOutboundOptionSourceType(this, sectionId) === 'csqtt') {
      return String(
        uci.get(UCI_PACKAGE, sectionId, 'csqtt_password') ||
          uci.get(UCI_PACKAGE, sectionId, 'password') ||
          '',
      );
    }
    return String(uci.get(UCI_PACKAGE, sectionId, 'password') || '');
  };
  o.cfgvalue = function (sectionId) {
    return this.load(sectionId);
  };
  o.write = function (sectionId, value) {
    const val = String(value || '').trim();
    if (getOutboundOptionSourceType(this, sectionId) === 'csqtt') {
      if (val) {
        uci.set(UCI_PACKAGE, sectionId, 'password', val);
        uci.set(UCI_PACKAGE, sectionId, 'csqtt_password', val);
      } else {
        uci.unset(UCI_PACKAGE, sectionId, 'password');
        uci.unset(UCI_PACKAGE, sectionId, 'csqtt_password');
      }
      return;
    }
    if (val) uci.set(UCI_PACKAGE, sectionId, 'password', val);
    else uci.unset(UCI_PACKAGE, sectionId, 'password');
  };
  o.remove = function (sectionId) {
    uci.unset(UCI_PACKAGE, sectionId, 'password');
    if (getOutboundOptionSourceType(this, sectionId) === 'csqtt') {
      uci.unset(UCI_PACKAGE, sectionId, 'csqtt_password');
    }
  };

  o = section.taboption(
    'general',
    form.Value,
    'sni',
    _('TLS SNI (Server Name)'),
  );
  o.modalonly = true;
  o.load = function (sectionId) {
    return String(
      uci.get(UCI_PACKAGE, sectionId, 'sni') ||
        uci.get(UCI_PACKAGE, sectionId, 'tls_sni') ||
        '',
    ).trim();
  };
  o.cfgvalue = function (sectionId) {
    return String(
      uci.get(UCI_PACKAGE, sectionId, 'sni') ||
        uci.get(UCI_PACKAGE, sectionId, 'tls_sni') ||
        '',
    ).trim();
  };
  o.write = function (sectionId, value) {
    const trimmed = String(value || '').trim();
    if (trimmed) {
      uci.set(UCI_PACKAGE, sectionId, 'sni', trimmed);
      uci.set(UCI_PACKAGE, sectionId, 'tls_sni', trimmed);
    } else {
      uci.unset(UCI_PACKAGE, sectionId, 'sni');
      uci.unset(UCI_PACKAGE, sectionId, 'tls_sni');
    }
  };
  o.remove = function (sectionId) {
    uci.unset(UCI_PACKAGE, sectionId, 'sni');
    uci.unset(UCI_PACKAGE, sectionId, 'tls_sni');
  };
  [
    'fptn',
    'anytls',
    'naive',
    'trusttunnel',
    'tewfai',
    'shadowtls',
    'masque',
  ].forEach((t) => o.depends('source_type', t));

  o = section.taboption(
    'general',
    form.Flag,
    'insecure',
    _('Skip TLS Certificate Verification (Insecure)'),
  );
  o.modalonly = true;
  o.default = '0';
  ['anytls', 'naive', 'trusttunnel', 'tewfai', 'masque', 'openconnect'].forEach(
    (t) => o.depends('source_type', t),
  );

  // AnyTLS extras
  o = section.taboption(
    'general',
    form.DynamicList,
    'anytls_alpn',
    _('TLS ALPN'),
  );
  o.modalonly = true;
  o.placeholder = 'h2';
  o.depends('source_type', 'anytls');

  o = section.taboption(
    'general',
    form.Value,
    'anytls_idle_session_check_interval',
    _('Idle Session Check Interval'),
  );
  o.modalonly = true;
  o.placeholder = '30s';
  o.depends('source_type', 'anytls');

  o = section.taboption(
    'general',
    form.Value,
    'anytls_idle_session_timeout',
    _('Idle Session Timeout'),
  );
  o.modalonly = true;
  o.placeholder = '30s';
  o.depends('source_type', 'anytls');

  o = section.taboption(
    'general',
    form.Value,
    'anytls_min_idle_session',
    _('Minimum Idle Sessions'),
  );
  o.modalonly = true;
  o.placeholder = '5';
  o.depends('source_type', 'anytls');

  // Snell extras
  o = section.taboption(
    'general',
    form.ListValue,
    'snell_version',
    _('Snell Protocol Version'),
  );
  o.modalonly = true;
  o.default = '4';
  o.value('4', 'v4');
  o.value('5', 'v5');
  o.value('6', 'v6');
  o.depends('source_type', 'snell');

  o = section.taboption(
    'general',
    form.ListValue,
    'snell_obfs',
    _('Obfuscation Mode'),
  );
  o.modalonly = true;
  o.value('', _('None'));
  o.value('http', 'HTTP');
  o.value('tls', 'TLS');
  o.depends('source_type', 'snell');

  o = section.taboption(
    'general',
    form.Value,
    'snell_obfs_host',
    _('Obfuscation Host'),
  );
  o.modalonly = true;
  o.depends('source_type', 'snell');

  o = section.taboption(
    'general',
    form.Flag,
    'snell_uot',
    _('UDP over TCP (UoT)'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'snell');

  // Mieru extras
  o = section.taboption(
    'general',
    form.ListValue,
    'mieru_transport',
    _('Mieru Transport'),
  );
  o.modalonly = true;
  o.default = 'TCP';
  o.value('TCP', 'TCP');
  o.value('UDP', 'UDP');
  o.depends('source_type', 'mieru');

  o = section.taboption(
    'general',
    form.ListValue,
    'mieru_multiplexing',
    _('Multiplexing Level'),
  );
  o.modalonly = true;
  o.value('', _('Default'));
  o.value('MULTIPLEXING_OFF', _('Off'));
  o.value('MULTIPLEXING_LOW', _('Low'));
  o.value('MULTIPLEXING_MIDDLE', _('Middle'));
  o.value('MULTIPLEXING_HIGH', _('High'));
  o.depends('source_type', 'mieru');

  o = section.taboption(
    'general',
    form.ListValue,
    'mieru_handshake_mode',
    _('Handshake Mode'),
  );
  o.modalonly = true;
  o.value('', _('Default'));
  o.value('HANDSHAKE_STANDARD', _('Standard'));
  o.value('HANDSHAKE_NO_WAIT', _('No Wait (0-RTT)'));
  o.depends('source_type', 'mieru');

  // NaiveProxy extras
  o = section.taboption(
    'general',
    form.Flag,
    'naive_quic',
    _('Use QUIC (HTTP/3)'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'naive');

  o = section.taboption(
    'general',
    form.ListValue,
    'naive_quic_congestion_control',
    _('QUIC Congestion Control'),
  );
  o.modalonly = true;
  o.value('', _('Default (BBR)'));
  o.value('bbr', 'BBR');
  o.value('bbr2', 'BBRv2');
  o.value('cubic', 'CUBIC');
  o.value('reno', 'Reno');
  o.depends({ source_type: 'naive', naive_quic: '1' });

  o = section.taboption(
    'general',
    form.Value,
    'naive_insecure_concurrency',
    _('Insecure Concurrency'),
  );
  o.modalonly = true;
  o.placeholder = '1';
  o.depends('source_type', 'naive');

  o = section.taboption(
    'general',
    form.Flag,
    'naive_udp_over_tcp',
    _('UDP over TCP'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'naive');

  o = section.taboption(
    'general',
    form.TextValue,
    'naive_extra_headers',
    _('Extra HTTP Headers'),
    _('One header per line (Header: Value).'),
  );
  o.modalonly = true;
  o.rows = 3;
  o.depends('source_type', 'naive');

  // MASQUE extras
  const masqueDraftBySection = new Map<string, string[]>();
  const masqueRendererBySection = new Map<string, () => void>();
  const masqueEditingIndexBySection = new Map<string, number | null>();
  const masqueFlushEditBySection = new Map<string, () => boolean>();
  const masqueHadNodesBySection = new Map<string, boolean>();
  const masqueInitialSnapshotBySection = new Map<
    string,
    { entries: string[]; prefix: string }
  >();
  const masquePendingRenamesBySection = new Map<
    string,
    Array<[string, string]>
  >();

  function getMasqueCurrentDraft(sectionId: string): string[] {
    if (masqueDraftBySection.has(sectionId)) {
      return masqueDraftBySection.get(sectionId) || [];
    }
    return asRawList(uci.get(UCI_PACKAGE, sectionId, 'masque_configs'));
  }

  function readMasqueModalScalar(sectionId: string, optName: string): string {
    try {
      if (typeof section.formvalue === 'function') {
        const fv = section.formvalue(sectionId, optName);
        if (fv !== undefined && fv !== null && String(fv).trim() !== '') {
          return String(fv).trim();
        }
      }
    } catch {
      // Fallback to UCI value when formvalue is unavailable
    }
    return String(uci.get(UCI_PACKAGE, sectionId, optName) || '').trim();
  }

  function readMasqueEffectivePrefix(
    sectionId: string,
    useForm: boolean,
  ): string {
    const enabled = useForm
      ? readMasqueModalScalar(sectionId, 'prefix_nodes')
      : String(uci.get(UCI_PACKAGE, sectionId, 'prefix_nodes') || '').trim();
    if (enabled !== '1') return '';
    return useForm
      ? readMasqueModalScalar(sectionId, 'node_prefix')
      : String(uci.get(UCI_PACKAGE, sectionId, 'node_prefix') || '').trim();
  }

  function clearMasqueScalarFields(sectionRef: any, sectionId: string) {
    const clearTextFields = [
      'server',
      'server_port',
      'masque_private_key',
      'masque_public_key',
      'masque_local_address',
      'masque_ipv6',
      'masque_uri',
      'masque_sni',
      'sni',
      'masque_mtu',
      'password',
    ];
    clearTextFields.forEach((opt) => {
      setModalFieldValue(sectionRef, sectionId, opt, '');
      uci.unset(UCI_PACKAGE, sectionId, opt);
    });
    setModalFieldValue(sectionRef, sectionId, 'insecure', '0');
    uci.unset(UCI_PACKAGE, sectionId, 'insecure');
    setModalFieldValue(sectionRef, sectionId, 'masque_profile', 'cloudflare');
    uci.unset(UCI_PACKAGE, sectionId, 'masque_profile');
    setModalFieldValue(sectionRef, sectionId, 'masque_vhttp_mode', 'auto');
    uci.unset(UCI_PACKAGE, sectionId, 'masque_vhttp_mode');
    uci.unset(UCI_PACKAGE, sectionId, 'masque_vhttp');
  }

  function rewriteUciListOrStringRef(
    sid: string,
    key: string,
    renameMap: Map<string, string>,
  ) {
    const raw = uci.get(UCI_PACKAGE, sid, key);
    if (Array.isArray(raw)) {
      let changed = false;
      const next = raw.map((item) => {
        const s = String(item ?? '');
        const mapped = main.rewriteMasqueNodeRef(s, renameMap);
        if (mapped !== s) changed = true;
        return mapped;
      });
      if (changed) uci.set(UCI_PACKAGE, sid, key, next);
      return;
    }
    if (typeof raw === 'string' && raw.trim()) {
      const mapped = main.rewriteMasqueNodeRef(raw, renameMap);
      if (mapped !== raw) uci.set(UCI_PACKAGE, sid, key, mapped);
    }
  }

  function propagateMasqueNodeRenames(renameMap: Map<string, string>) {
    if (!renameMap || renameMap.size === 0) return;

    (uci.sections(UCI_PACKAGE, 'balancer') || []).forEach((bal) => {
      const bid = bal['.name'];
      if (!bid) return;
      [
        'outbound_group_levels',
        'include_outbounds',
        'exclude_outbounds',
        'include_servers',
        'exclude_servers',
        'balancer_pool',
      ].forEach((k) => rewriteUciListOrStringRef(bid, k, renameMap));
    });

    (uci.sections(UCI_PACKAGE, 'outbound_group') || []).forEach((grp) => {
      const gid = grp['.name'];
      if (!gid) return;
      [
        'include_outbounds',
        'exclude_outbounds',
        'include_servers',
        'exclude_servers',
        'server_name',
      ].forEach((k) => rewriteUciListOrStringRef(gid, k, renameMap));
    });

    (uci.sections(UCI_PACKAGE, 'section') || []).forEach((sec) => {
      const sid = sec['.name'];
      if (!sid) return;
      [
        'outbound_group_levels',
        'active_selected_tag',
        'selected_node_tag',
        'dashboard_include_outbounds',
        'dashboard_exclude_outbounds',
        'include_outbounds',
        'exclude_outbounds',
        'include_servers',
        'exclude_servers',
        'server_name',
      ].forEach((k) => rewriteUciListOrStringRef(sid, k, renameMap));

      const rawBalSettings = uci.get(UCI_PACKAGE, sid, 'balancer_settings');
      if (typeof rawBalSettings === 'string' && rawBalSettings.trim()) {
        const bsRes = main.rewriteMasqueBalancerSettingsJson(
          rawBalSettings,
          renameMap,
        );
        if (bsRes.changed) {
          uci.set(UCI_PACKAGE, sid, 'balancer_settings', bsRes.value);
        }
      }

      const rules = asRawList(uci.get(UCI_PACKAGE, sid, 'server_domain_rules'));
      if (rules.length > 0) {
        const rulesRes = main.rewriteMasqueDomainRules(rules, renameMap);
        if (rulesRes.changed) {
          uci.set(UCI_PACKAGE, sid, 'server_domain_rules', rulesRes.value);
        }
      }
    });

    (uci.sections(UCI_PACKAGE, 'priority_level') || []).forEach((lvl) => {
      const lid = lvl['.name'];
      if (!lid) return;
      [
        'server_name',
        'include_outbounds',
        'exclude_outbounds',
        'include_servers',
        'exclude_servers',
        'outbound_tag',
        'outbounds',
      ].forEach((k) => rewriteUciListOrStringRef(lid, k, renameMap));
    });
  }

  o = section.taboption(
    'general',
    form.Button,
    '_import_usque_json',
    _('Import usque JSON'),
    _(
      'Load one or multiple Cloudflare WARP / usque JSON files. A single file auto-fills the form; multiple files create independent MASQUE nodes in this source.',
    ),
  );
  o.modalonly = true;
  o.inputtitle = _('Load JSON file(s)');
  o.inputstyle = 'action';
  o.depends('source_type', 'masque');
  o.onclick = function (_ev, sectionId) {
    const fileInput = document.createElement('input');
    fileInput.type = 'file';
    fileInput.accept = '.json,application/json';
    fileInput.multiple = true;
    fileInput.style.display = 'none';
    document.body.appendChild(fileInput);
    fileInput.addEventListener('change', () => {
      const files = Array.from(fileInput.files || []);
      if (!files.length) {
        document.body.removeChild(fileInput);
        return;
      }
      Promise.all(
        files.map(
          (file) =>
            new Promise<{ fileName: string; content: string }>((resolve) => {
              const reader = new FileReader();
              reader.onload = (e) =>
                resolve({
                  fileName: file.name,
                  content: String((e.target && e.target.result) || ''),
                });
              reader.onerror = () =>
                resolve({
                  fileName: file.name,
                  content: '',
                });
              reader.readAsText(file);
            }),
        ),
      ).then((loaded) => {
        const flusher = masqueFlushEditBySection.get(sectionId);
        if (flusher && !flusher()) {
          ui.addNotification(
            null,
            E(
              'p',
              { style: 'margin:0;' },
              _('Please fix invalid MASQUE node fields before importing.'),
            ),
            'warning',
          );
          document.body.removeChild(fileInput);
          return;
        }

        const curDraft = getMasqueCurrentDraft(sectionId);
        if (loaded.length === 1 && curDraft.length === 0) {
          const single = main.parseUsqueJsonToMasqueEntry(
            loaded[0].content,
            loaded[0].fileName,
          );
          if (!single.ok) {
            ui.addNotification(
              null,
              E(
                'p',
                {},
                `${_('Failed to parse usque config.json')}: ${main.translateMasqueErrorReason(single.errorCode, _tr)}`,
              ),
              'error',
            );
            document.body.removeChild(fileInput);
            return;
          }
          const ent = single.entry;
          setModalFieldValue(section, sectionId, 'server', ent.server);
          setModalFieldValue(
            section,
            sectionId,
            'server_port',
            String(ent.server_port),
          );
          setModalFieldValue(section, sectionId, 'masque_profile', ent.profile);
          if (ent.private_key) {
            setModalFieldValue(
              section,
              sectionId,
              'masque_private_key',
              ent.private_key,
            );
          }
          if (ent.public_key) {
            setModalFieldValue(
              section,
              sectionId,
              'masque_public_key',
              ent.public_key,
            );
          }
          if (ent.ip) {
            setModalFieldValue(
              section,
              sectionId,
              'masque_local_address',
              ent.ip,
            );
          }
          if (ent.ipv6) {
            setModalFieldValue(section, sectionId, 'masque_ipv6', ent.ipv6);
          }
          if (ent.mtu) {
            setModalFieldValue(
              section,
              sectionId,
              'masque_mtu',
              String(ent.mtu),
            );
          }
          if (ent.uri) {
            setModalFieldValue(section, sectionId, 'masque_uri', ent.uri);
          }
          if (ent.sni) {
            setModalFieldValue(section, sectionId, 'masque_sni', ent.sni);
            setModalFieldValue(section, sectionId, 'sni', ent.sni);
          }
          setModalFieldValue(
            section,
            sectionId,
            'masque_vhttp_mode',
            ent.vhttp || 'auto',
          );
          if (ent.tls_insecure) {
            setModalFieldValue(section, sectionId, 'insecure', '1');
          }
          ui.addNotification(
            null,
            E('p', {}, _('Imported usque config.json')),
            'info',
          );
          document.body.removeChild(fileInput);
          return;
        }

        const scalarExisting =
          curDraft.length === 0
            ? main.buildMasqueEntryFromScalarFields({
                name: readMasqueModalScalar(sectionId, 'name'),
                server: readMasqueModalScalar(sectionId, 'server'),
                server_port: readMasqueModalScalar(sectionId, 'server_port'),
                masque_profile: readMasqueModalScalar(
                  sectionId,
                  'masque_profile',
                ),
                masque_private_key: readMasqueModalScalar(
                  sectionId,
                  'masque_private_key',
                ),
                masque_public_key: readMasqueModalScalar(
                  sectionId,
                  'masque_public_key',
                ),
                masque_local_address: readMasqueModalScalar(
                  sectionId,
                  'masque_local_address',
                ),
                masque_ipv6: readMasqueModalScalar(sectionId, 'masque_ipv6'),
                masque_mtu: readMasqueModalScalar(sectionId, 'masque_mtu'),
                masque_uri: readMasqueModalScalar(sectionId, 'masque_uri'),
                masque_sni: readMasqueModalScalar(sectionId, 'masque_sni'),
                sni: readMasqueModalScalar(sectionId, 'sni'),
                masque_vhttp_mode: readMasqueModalScalar(
                  sectionId,
                  'masque_vhttp_mode',
                ),
                password: readMasqueModalScalar(sectionId, 'password'),
                insecure: readMasqueModalScalar(sectionId, 'insecure'),
              })
            : null;

        const outcome = main.applyMasqueBatchImportToSource({
          currentEntries: curDraft,
          scalarExisting,
          files: loaded,
        });
        masqueEditingIndexBySection.set(sectionId, null);

        if (outcome.changed) {
          masqueDraftBySection.set(sectionId, outcome.nextEntries);
          if (outcome.nextEntries.length > 0) {
            masqueHadNodesBySection.set(sectionId, true);
            clearMasqueScalarFields(section, sectionId);
          }
          const rerender = masqueRendererBySection.get(sectionId);
          if (rerender) rerender();
        }

        const summary = main.formatMasqueImportSummary(outcome.result, _tr);
        const toastText =
          summary.details.length > 0
            ? `${summary.headline} — ${summary.details.join('; ')}`
            : summary.headline;
        ui.addNotification(
          null,
          E('p', { style: 'margin:0;' }, toastText),
          summary.level,
        );
        document.body.removeChild(fileInput);
      });
    });
    fileInput.click();
  };

  o = section.taboption(
    'general',
    form.DynamicList,
    'masque_configs',
    _('MASQUE Nodes'),
    _(
      'Independent MASQUE nodes imported from multiple Cloudflare WARP / usque JSON files. When present, these nodes override the single-node fields below.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.depends('source_type', 'masque');
  o.cfgvalue = function (sectionId) {
    return asRawList(uci.get(UCI_PACKAGE, sectionId, 'masque_configs'));
  };
  o.renderWidget = function (sectionId, _optionIndex, cfgvalue) {
    const initial = main.dedupeMasqueEntries(asRawList(cfgvalue));
    masqueDraftBySection.set(sectionId, initial);
    masqueEditingIndexBySection.set(sectionId, null);
    masqueHadNodesBySection.set(sectionId, initial.length > 0);
    masqueInitialSnapshotBySection.set(sectionId, {
      entries: [...initial],
      prefix: readMasqueEffectivePrefix(sectionId, false),
    });
    masquePendingRenamesBySection.delete(sectionId);

    const root = E('div', {
      class: 'tachyon-masque-config-manager',
      style: 'display:flex;flex-direction:column;gap:8px;width:100%;',
    });
    const listWrap = E('div', {
      style:
        'display:flex;flex-direction:column;gap:6px;max-height:360px;overflow-y:auto;',
    });

    const setMasqueDraft = (nextList: string[]) => {
      masqueDraftBySection.set(sectionId, nextList);
      return nextList;
    };

    const renderList = () => {
      const items = masqueDraftBySection.get(sectionId) || [];
      const editingIdx = masqueEditingIndexBySection.get(sectionId) ?? null;
      masqueFlushEditBySection.delete(sectionId);
      listWrap.innerHTML = '';

      if (!items.length) {
        listWrap.appendChild(
          E(
            'div',
            {
              style:
                'padding:6px 10px;border:1px dashed var(--border, rgba(255,255,255,0.14));border-radius:6px;font-size:12px;color:var(--text3, #9ca3af);',
            },
            _tr(
              'Список пуст — для одного узла используйте поля ниже или выберите несколько JSON-файлов выше.',
              'Empty — use single-node fields below or select multiple JSON files above.',
            ),
          ),
        );
        return;
      }

      listWrap.appendChild(
        E(
          'div',
          {
            style:
              'font-size:11px;color:var(--text3, #9ca3af);display:flex;justify-content:space-between;align-items:center;',
          },
          [
            E(
              'span',
              {},
              _tr(
                `Узлов в источнике: ${items.length}`,
                `Nodes in source: ${items.length}`,
              ),
            ),
            E(
              'span',
              {},
              _tr(
                'Переопределяет одиночные поля ниже',
                'Overrides single-node fields below',
              ),
            ),
          ],
        ),
      );

      items.forEach((rawItem, idx) => {
        const entry = main.parseStoredMasqueEntry(rawItem, idx);
        if (!entry) return;
        const isEditing = editingIdx === idx;
        const card = E('div', {
          class: 'tachyon-awg-config-card',
          style: `display:flex;flex-direction:column;gap:8px;padding:8px 10px;border-radius:6px;background:var(--surface, rgba(255,255,255,0.03));border:1px solid ${
            isEditing
              ? 'var(--accent, #0a84ff)'
              : 'var(--border, rgba(255,255,255,0.12))'
          };`,
        });

        const topRow = E('div', {
          style:
            'display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:8px;',
        });

        const infoCol = E('div', {
          style:
            'display:flex;flex-wrap:wrap;align-items:center;gap:6px;min-width:0;flex:1 1 220px;',
        });
        infoCol.appendChild(
          E(
            'span',
            {
              style:
                'font-variant-numeric:tabular-nums;font-size:11px;font-weight:600;padding:2px 6px;border-radius:4px;background:rgba(255,255,255,0.06);color:var(--text3, #9ca3af);',
            },
            `#${idx + 1}`,
          ),
        );
        infoCol.appendChild(
          E(
            'span',
            {
              style:
                'font-size:12px;font-weight:600;color:var(--text, #f4f4f5);word-break:break-word;',
            },
            entry.name,
          ),
        );
        infoCol.appendChild(
          E(
            'code',
            {
              style:
                'font-size:11px;font-variant-numeric:tabular-nums;padding:1px 6px;border-radius:4px;background:rgba(0,0,0,0.22);color:var(--text2, #d4d4d8);',
            },
            `${entry.server}:${entry.server_port}`,
          ),
        );
        const metaParts = [entry.profile, entry.vhttp || 'auto'];
        if (entry.sni) metaParts.push(entry.sni);
        infoCol.appendChild(
          E(
            'span',
            {
              style:
                'font-size:11px;padding:1px 6px;border-radius:4px;border:1px solid var(--border, rgba(255,255,255,0.12));color:var(--text3, #9ca3af);',
            },
            `MASQUE · ${metaParts.join(' · ')}`,
          ),
        );

        const actionsCol = E('div', {
          style: 'display:flex;align-items:center;gap:6px;flex-shrink:0;',
        });
        actionsCol.appendChild(
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button',
              style: 'padding:3px 8px;min-height:26px;font-size:11px;',
              click: (ev) => {
                ev.preventDefault();
                masqueEditingIndexBySection.set(
                  sectionId,
                  isEditing ? null : idx,
                );
                renderList();
              },
            },
            isEditing ? _tr('Свернуть', 'Close') : _tr('Изменить', 'Edit'),
          ),
        );
        actionsCol.appendChild(
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button cbi-button-remove',
              style: 'padding:3px 8px;min-height:26px;font-size:11px;',
              click: (ev) => {
                ev.preventDefault();
                const prevItems = masqueDraftBySection.get(sectionId) || [];
                const updated = main.removeMasqueEntryAt(prevItems, idx);
                masqueEditingIndexBySection.set(sectionId, null);
                setMasqueDraft(updated);
                if (
                  updated.length === 0 &&
                  (prevItems.length > 0 ||
                    masqueHadNodesBySection.get(sectionId))
                ) {
                  clearMasqueScalarFields(section, sectionId);
                }
                renderList();
              },
            },
            _tr('Удалить', 'Remove'),
          ),
        );

        topRow.appendChild(infoCol);
        topRow.appendChild(actionsCol);
        card.appendChild(topRow);

        if (isEditing) {
          const mkField = (
            labelText: string,
            inputEl: HTMLElement,
          ): HTMLElement =>
            E(
              'label',
              {
                style:
                  'display:flex;flex-direction:column;gap:3px;font-size:11px;color:var(--text2, #d4d4d8);',
              },
              [E('span', {}, labelText), inputEl],
            );

          const nameInp = E('input', {
            type: 'text',
            class: 'cbi-input-text',
            value: entry.name,
            style: 'width:100%;',
          }) as HTMLInputElement;
          const serverInp = E('input', {
            type: 'text',
            class: 'cbi-input-text',
            value: entry.server,
            style: 'width:100%;',
          }) as HTMLInputElement;
          const portInp = E('input', {
            type: 'number',
            class: 'cbi-input-text',
            min: '1',
            max: '65535',
            value: String(entry.server_port),
            style: 'width:100%;',
          }) as HTMLInputElement;
          const profileSel = E(
            'select',
            { class: 'cbi-input-select', style: 'width:100%;' },
            [
              E(
                'option',
                {
                  value: 'cloudflare',
                  selected: entry.profile !== 'standard' ? '' : null,
                },
                'cloudflare',
              ),
              E(
                'option',
                {
                  value: 'standard',
                  selected: entry.profile === 'standard' ? '' : null,
                },
                'standard',
              ),
            ],
          ) as HTMLSelectElement;
          const vhttpSel = E(
            'select',
            { class: 'cbi-input-select', style: 'width:100%;' },
            ['auto', 'h3', 'h2'].map((mode) =>
              E(
                'option',
                {
                  value: mode,
                  selected: (entry.vhttp || 'auto') === mode ? '' : null,
                },
                mode,
              ),
            ),
          ) as HTMLSelectElement;
          const sniInp = E('input', {
            type: 'text',
            class: 'cbi-input-text',
            value: entry.sni,
            placeholder: 'www.apple.com',
            style: 'width:100%;',
          }) as HTMLInputElement;
          const ipInp = E('input', {
            type: 'text',
            class: 'cbi-input-text',
            value: entry.ip,
            placeholder: '172.16.0.2/32',
            style: 'width:100%;',
          }) as HTMLInputElement;
          const ipv6Inp = E('input', {
            type: 'text',
            class: 'cbi-input-text',
            value: entry.ipv6,
            style: 'width:100%;',
          }) as HTMLInputElement;
          const mtuInp = E('input', {
            type: 'number',
            class: 'cbi-input-text',
            min: '576',
            max: '65535',
            value: String(entry.mtu || 1280),
            style: 'width:100%;',
          }) as HTMLInputElement;
          const uriInp = E('input', {
            type: 'text',
            class: 'cbi-input-text',
            value: entry.uri,
            style: 'width:100%;',
          }) as HTMLInputElement;
          const privInp = E('input', {
            type: 'password',
            class: 'cbi-input-text',
            value: entry.private_key,
            autocomplete: 'off',
            style: 'width:100%;',
          }) as HTMLInputElement;
          const pubInp = E('input', {
            type: 'password',
            class: 'cbi-input-text',
            value: entry.public_key,
            autocomplete: 'off',
            style: 'width:100%;',
          }) as HTMLInputElement;

          const errBox = E('div', {
            style: 'display:none;font-size:11px;color:#ef4444;',
          });

          const commitInlineEdit = (): boolean => {
            const nextServer = String(serverInp.value || '').trim();
            const rawPortStr = String(portInp.value || '').trim();
            const nextPort = Number(rawPortStr);
            const nextMtu = Number(String(mtuInp.value || '').trim());
            if (!nextServer) {
              errBox.textContent = _tr(
                'Укажите хост или IP сервера',
                'Server host or IP is required',
              );
              errBox.style.display = 'block';
              return false;
            }
            if (
              !rawPortStr ||
              !Number.isInteger(nextPort) ||
              nextPort < 1 ||
              nextPort > 65535
            ) {
              errBox.textContent = _tr(
                'Порт должен быть от 1 до 65535',
                'Port must be between 1 and 65535',
              );
              errBox.style.display = 'block';
              return false;
            }
            const updatedEntry = {
              ...entry,
              name: String(nameInp.value || '').trim() || entry.name,
              server: nextServer,
              server_port: nextPort,
              profile:
                profileSel.value === 'standard'
                  ? ('standard' as const)
                  : ('cloudflare' as const),
              vhttp:
                vhttpSel.value === 'h3'
                  ? ('h3' as const)
                  : vhttpSel.value === 'h2'
                    ? ('h2' as const)
                    : ('auto' as const),
              sni: String(sniInp.value || '').trim(),
              ip: String(ipInp.value || '').trim(),
              ipv6: String(ipv6Inp.value || '').trim(),
              mtu:
                Number.isFinite(nextMtu) && nextMtu > 0
                  ? Math.min(65535, Math.round(nextMtu))
                  : 1280,
              uri: String(uriInp.value || '').trim(),
              private_key: String(privInp.value || '').trim(),
              public_key: String(pubInp.value || '').trim(),
            };
            const updateRes = main.updateMasqueEntryAt(
              masqueDraftBySection.get(sectionId) || [],
              idx,
              updatedEntry,
            );
            if (!updateRes.ok) {
              errBox.textContent = main.translateMasqueErrorReason(
                updateRes.errorCode,
                _tr,
              );
              errBox.style.display = 'block';
              return false;
            }
            errBox.style.display = 'none';
            if (entry.name !== updateRes.entry.name) {
              const pending =
                masquePendingRenamesBySection.get(sectionId) || [];
              pending.push([entry.name, updateRes.entry.name]);
              masquePendingRenamesBySection.set(sectionId, pending);
            }
            setMasqueDraft(updateRes.nextEntries);
            return true;
          };

          masqueFlushEditBySection.set(sectionId, commitInlineEdit);

          const editGrid = E(
            'div',
            {
              style:
                'display:grid;grid-template-columns:repeat(auto-fit,minmax(165px,1fr));gap:8px;padding-top:6px;border-top:1px solid var(--border, rgba(255,255,255,0.1));',
            },
            [
              mkField(_tr('Имя узла', 'Node Name'), nameInp),
              mkField(_tr('Сервер', 'Server'), serverInp),
              mkField(_tr('Порт', 'Port'), portInp),
              mkField(_tr('Профиль', 'Profile'), profileSel),
              mkField('vHTTP', vhttpSel),
              mkField('TLS SNI', sniInp),
              mkField('IPv4 / CIDR', ipInp),
              mkField('IPv6 / CIDR', ipv6Inp),
              mkField('MTU', mtuInp),
              mkField('URI', uriInp),
              mkField(_tr('Приватный ключ', 'Private Key'), privInp),
              mkField(_tr('Публичный ключ', 'Public Key'), pubInp),
            ],
          );

          const editFooter = E(
            'div',
            {
              style: 'display:flex;align-items:center;gap:8px;flex-wrap:wrap;',
            },
            [
              E(
                'button',
                {
                  type: 'button',
                  class: 'btn cbi-button cbi-button-apply',
                  style: 'padding:4px 10px;min-height:28px;font-size:12px;',
                  click: (ev) => {
                    ev.preventDefault();
                    if (commitInlineEdit()) {
                      masqueEditingIndexBySection.set(sectionId, null);
                      renderList();
                    }
                  },
                },
                _tr('Сохранить узел', 'Save node'),
              ),
              E(
                'button',
                {
                  type: 'button',
                  class: 'btn cbi-button',
                  style: 'padding:4px 10px;min-height:28px;font-size:12px;',
                  click: (ev) => {
                    ev.preventDefault();
                    masqueEditingIndexBySection.set(sectionId, null);
                    renderList();
                  },
                },
                _tr('Отмена', 'Cancel'),
              ),
              errBox,
            ],
          );

          card.appendChild(editGrid);
          card.appendChild(editFooter);
        }

        listWrap.appendChild(card);
      });
    };

    masqueRendererBySection.set(sectionId, renderList);
    renderList();
    root.appendChild(listWrap);
    return root;
  };
  o.formvalue = function (sectionId) {
    const flusher = masqueFlushEditBySection.get(sectionId);
    if (flusher && flusher()) {
      masqueFlushEditBySection.delete(sectionId);
    }
    if (masqueDraftBySection.has(sectionId)) {
      return masqueDraftBySection.get(sectionId) || [];
    }
    return asRawList(this.cfgvalue(sectionId));
  };
  o.validate = function (sectionId, value) {
    const flusher = masqueFlushEditBySection.get(sectionId);
    if (flusher && !flusher()) {
      return _('Please fix invalid MASQUE node fields before saving.');
    }
    const items = asRawList(value);
    for (let i = 0; i < items.length; i += 1) {
      const parsed = main.parseStoredMasqueEntry(items[i], i);
      if (!parsed) {
        return _('Invalid MASQUE node configuration entry.');
      }
      const valid = main.validateMasqueEntry(parsed);
      if (!valid.ok) {
        return `${parsed.name}: ${main.translateMasqueErrorReason(valid.errorCode, _tr)}`;
      }
    }
    return true;
  };
  o.write = function (sectionId, value) {
    const rawItems = asRawList(value);
    const snap = masqueInitialSnapshotBySection.get(sectionId);
    if (snap && snap.entries.length > 0 && rawItems.length > 0) {
      const nextPrefix = readMasqueEffectivePrefix(sectionId, true);
      const renameMap = main.computeMasqueNodeRenames(snap.entries, rawItems, {
        prevPrefix: snap.prefix,
        nextPrefix,
        explicitRenames: masquePendingRenamesBySection.get(sectionId) || [],
      });
      if (renameMap.size > 0) {
        propagateMasqueNodeRenames(renameMap);
      }
      masqueInitialSnapshotBySection.set(sectionId, {
        entries: [...rawItems],
        prefix: nextPrefix,
      });
    }
    masquePendingRenamesBySection.delete(sectionId);
    masqueDraftBySection.set(sectionId, rawItems);
    if (rawItems.length) {
      masqueHadNodesBySection.set(sectionId, true);
      uci.set(UCI_PACKAGE, sectionId, 'masque_configs', rawItems);
    } else {
      masqueHadNodesBySection.set(sectionId, false);
      uci.unset(UCI_PACKAGE, sectionId, 'masque_configs');
    }
  };
  o.remove = function (sectionId) {
    masqueDraftBySection.set(sectionId, []);
    masqueEditingIndexBySection.set(sectionId, null);
    masqueFlushEditBySection.delete(sectionId);
    masquePendingRenamesBySection.delete(sectionId);
    uci.unset(UCI_PACKAGE, sectionId, 'masque_configs');
  };

  o = section.taboption(
    'general',
    form.ListValue,
    'masque_profile',
    _('MASQUE Profile'),
  );
  o.modalonly = true;
  o.default = 'cloudflare';
  o.value('cloudflare', 'Cloudflare WARP (cf-connect-ip)');
  o.value('standard', 'Standard RFC 9484 (connect-ip)');
  o.depends('source_type', 'masque');

  o = section.taboption(
    'general',
    form.ListValue,
    'masque_vhttp_mode',
    _('HTTP Carrier (vHTTP)'),
  );
  o.modalonly = true;
  o.default = 'auto';
  o.value('auto', _('Auto (HTTP/3 → HTTP/2 fallback)'));
  o.value('h3', 'HTTP/3 (QUIC)');
  o.value('h2', 'HTTP/2 (TCP, Cloudflare)');
  o.depends('source_type', 'masque');
  o.load = function (sectionId) {
    const mode = String(
      uci.get(UCI_PACKAGE, sectionId, 'masque_vhttp_mode') || '',
    ).trim();
    if (mode) return mode;
    const legacy = String(
      uci.get(UCI_PACKAGE, sectionId, 'masque_vhttp') || '',
    ).trim();
    if (legacy === 'h3' || legacy === 'h2' || legacy === 'auto') return legacy;
    return 'auto';
  };
  o.cfgvalue = function (sectionId) {
    return this.load(sectionId);
  };
  o.write = function (sectionId, value) {
    const norm = String(value || 'auto').trim() || 'auto';
    uci.set(UCI_PACKAGE, sectionId, 'masque_vhttp_mode', norm);
    uci.set(UCI_PACKAGE, sectionId, 'masque_vhttp', '1');
  };

  o = section.taboption(
    'general',
    form.Value,
    'masque_private_key',
    _('Client Private Key (Base64 DER / PEM)'),
  );
  o.modalonly = true;
  o.password = true;
  o.depends('source_type', 'masque');

  o = section.taboption(
    'general',
    form.Value,
    'masque_public_key',
    _('Server Public Key (Base64 / PEM)'),
  );
  o.modalonly = true;
  o.password = true;
  o.depends('source_type', 'masque');

  o = section.taboption(
    'general',
    form.Value,
    'masque_local_address',
    _('Client Tunnel IPv4 / CIDR'),
  );
  o.modalonly = true;
  o.placeholder = '172.16.0.2/32';
  o.depends('source_type', 'masque');

  o = section.taboption(
    'general',
    form.Value,
    'masque_ipv6',
    _('Client Tunnel IPv6 / CIDR'),
  );
  o.modalonly = true;
  o.depends('source_type', 'masque');

  o = section.taboption('general', form.Value, 'masque_uri', _('MASQUE URI'));
  o.modalonly = true;
  o.placeholder =
    'https://example.com/.well-known/masque/udp/{target_host}/{target_port}/';
  o.depends('source_type', 'masque');

  o = section.taboption('general', form.Value, 'masque_mtu', _('MASQUE MTU'));
  o.modalonly = true;
  o.placeholder = '1280';
  o.depends('source_type', 'masque');

  o = section.taboption(
    'general',
    form.Value,
    'masque_sni',
    _('MASQUE TLS SNI'),
  );
  o.modalonly = true;
  o.placeholder = 'www.apple.com';
  o.depends('source_type', 'masque');

  // OpenConnect extras
  o = section.taboption(
    'general',
    form.ListValue,
    'openconnect_protocol',
    _('VPN Protocol'),
  );
  o.modalonly = true;
  o.default = 'anyconnect';
  o.value('anyconnect', 'Cisco AnyConnect / ocserv');
  o.value('globalprotect', 'Palo Alto GlobalProtect');
  o.value('gp', 'Palo Alto GlobalProtect (gp)');
  o.value('nc', 'Juniper Network Connect');
  o.value('pulse', 'Pulse Connect Secure');
  o.value('f5', 'F5 Big-IP');
  o.value('fortinet', 'Fortinet FortiGate');
  o.value('array', 'Array Networks');
  o.depends('source_type', 'openconnect');

  o = section.taboption(
    'general',
    form.Value,
    'openconnect_authgroup',
    _('Auth Group'),
  );
  o.modalonly = true;
  o.depends('source_type', 'openconnect');

  o = section.taboption(
    'general',
    form.Value,
    'openconnect_servercert',
    _('Server Certificate PIN (pin-sha256:...)'),
  );
  o.modalonly = true;
  o.depends('source_type', 'openconnect');

  o = section.taboption(
    'general',
    form.Flag,
    'openconnect_no_dtls',
    _('Disable DTLS (TCP/TLS Only)'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'openconnect');

  o = section.taboption(
    'general',
    form.Flag,
    'openconnect_hip_report',
    _tr(
      'Отправлять HIP-отчёт (GlobalProtect)',
      'Send GlobalProtect HIP Report',
    ),
    _tr(
      'Включает передачу Host Information Profile (HIP) для шлюзов Palo Alto GlobalProtect.',
      'Enables Host Information Profile (HIP) reporting required by GlobalProtect gateways.',
    ),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'openconnect');

  o = section.taboption(
    'general',
    form.DynamicList,
    'vpn_dns_domains',
    _tr('Домены корпоративного Split-DNS (VPN DNS)', 'VPN Split-DNS Domains'),
    _tr(
      'Суффиксы доменов (например: corp.local, intranet.company), которые направляются на внутренний DNS OpenVPN / OpenConnect туннеля.',
      'Domain suffixes (e.g. corp.local, intranet.company) routed directly to this OpenVPN / OpenConnect tunnel DNS resolver.',
    ),
  );
  o.modalonly = true;
  o.placeholder = 'corp.local';
  o.depends('source_type', 'openvpn');
  o.depends('source_type', 'openconnect');

  o = section.taboption(
    'general',
    form.Flag,
    'vpn_disable_default_resolvers',
    _tr(
      'Отключить DNS-резолверы, выданные туннелем (accept_default_resolvers=false)',
      'Ignore Tunnel-Pushed Default Resolvers',
    ),
    _tr(
      'Использовать только явно указанные правила без автоматического принятия корпоративных резолверов по умолчанию.',
      'Disables automatic acceptance of tunnel-pushed default DNS resolvers for this VPN client.',
    ),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'openvpn');
  o.depends('source_type', 'openconnect');

  // ShadowTLS extras
  o = section.taboption(
    'general',
    form.ListValue,
    'shadowtls_version',
    _('ShadowTLS Version'),
  );
  o.modalonly = true;
  o.default = '3';
  o.value('3', 'v3');
  o.value('2', 'v2');
  o.value('1', 'v1');
  o.depends('source_type', 'shadowtls');

  // TrustTunnel extras
  o = section.taboption(
    'general',
    form.Flag,
    'trusttunnel_quic',
    _('Use QUIC (HTTP/3)'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'trusttunnel');

  o = section.taboption(
    'general',
    form.Flag,
    'trusttunnel_health_check',
    _('Enable Health Check'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'trusttunnel');

  // TewFai extras
  o = section.taboption(
    'general',
    form.DynamicList,
    'tewfai_transport',
    _('Transport Race List'),
    _('Transports to race (e.g. tcp, quic, h3_datagram, h2, ws)'),
  );
  o.modalonly = true;
  o.value('tcp', 'TCP');
  o.value('quic', 'QUIC');
  o.value('h3_datagram', 'H3 Datagram');
  o.value('h3_stream', 'H3 Stream');
  o.value('h2', 'HTTP/2');
  o.value('ws', 'WebSocket');
  o.value('raw_tls', 'Raw TLS');
  o.depends('source_type', 'tewfai');
  if (typeof main.attachSearchableMultiSelectToOption === 'function') {
    main.attachSearchableMultiSelectToOption(o);
  }

  o = section.taboption(
    'general',
    form.ListValue,
    'tewfai_inner_cipher',
    _('Inner Cipher'),
  );
  o.modalonly = true;
  o.value('', _('Auto (Default)'));
  o.value('aes-256-gcm', 'AES-256-GCM');
  o.value('none', _('None'));
  o.depends('source_type', 'tewfai');

  o = section.taboption(
    'general',
    form.ListValue,
    'tewfai_morph_profile',
    _('Morph Profile'),
  );
  o.modalonly = true;
  o.value('', _('Auto / Adaptive Transformer (Default)'));
  o.value('auto', _('Auto / Adaptive Transformer'));
  o.value('browsing', _('Browsing'));
  o.value('video', _('Video'));
  o.value('webrtc', 'WebRTC');
  o.value('bulk', _('Bulk'));
  o.depends('source_type', 'tewfai');

  o = section.taboption(
    'general',
    form.Flag,
    'tewfai_desync_enabled',
    _('TCP Desync (First-Flight ClientHello Split)'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'tewfai');

  // CSQTT / WDTT v3 extras
  o = section.taboption(
    'general',
    form.ListValue,
    'csqtt_mode',
    _('CSQTT Mode'),
  );
  o.modalonly = true;
  o.default = 'csqtt';
  o.value('csqtt', 'csqtt (v2/v3)');
  o.value('csqtt_v1', 'csqtt_v1');
  o.value('wg', 'wg (WireGuard over UDP)');
  o.value('raw', 'raw (UDP)');
  o.depends('source_type', 'csqtt');

  o = section.taboption(
    'general',
    form.ListValue,
    'csqtt_obfs',
    _('Framing Profile (obfs)'),
  );
  o.modalonly = true;
  o.default = 'audio';
  o.value('audio', 'audio');
  o.value('video', 'video');
  o.value('unified', 'unified');
  o.depends('source_type', 'csqtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_raw_port',
    _('Raw UDP Port (optional)'),
  );
  o.modalonly = true;
  o.datatype = 'port';
  o.depends('source_type', 'csqtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_wg_port',
    _('WireGuard Port (wg mode, optional)'),
  );
  o.modalonly = true;
  o.datatype = 'port';
  o.placeholder = '56000';
  o.depends('source_type', 'csqtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_local_port',
    _('Local UDP Port (optional)'),
  );
  o.modalonly = true;
  o.datatype = 'port';
  o.depends('source_type', 'csqtt');

  o = section.taboption(
    'general',
    form.DynamicList,
    'csqtt_hashes',
    _('VK Call Hashes / Peer Hashes'),
    _(
      'VK call links (https://vk.com/call/join/...) or call hashes for VK TURN relay (whitelist mode).',
    ),
  );
  o.modalonly = true;
  o.placeholder = 'https://vk.com/call/join/...';
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption('general', form.Value, 'csqtt_workers', _('Workers'));
  o.modalonly = true;
  o.datatype = 'uinteger';
  o.placeholder = '1';
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption(
    'general',
    form.ListValue,
    'csqtt_turn_transport',
    _('TURN Transport'),
  );
  o.modalonly = true;
  o.value('', _('Auto / None'));
  o.value('auto', 'auto');
  o.value('tcp', 'tcp');
  o.value('udp', 'udp');
  o.value('tcp_tls', 'tcp_tls');
  o.value('tls', 'tls');
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_turn_server',
    _('TURN Server (optional)'),
  );
  o.modalonly = true;
  o.placeholder = 'turn.example.com:3478';
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption(
    'general',
    form.DynamicList,
    'csqtt_turn_urls',
    _('TURN URLs (optional)'),
  );
  o.modalonly = true;
  o.placeholder = 'turn:turn.example.com:3478?transport=udp';
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_turn_username',
    _('TURN Username (optional)'),
  );
  o.modalonly = true;
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_turn_password',
    _('TURN Password (optional)'),
  );
  o.modalonly = true;
  o.password = true;
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption(
    'general',
    form.ListValue,
    'csqtt_vk_auth_mode',
    _('VK Auth Mode'),
    _(
      'VK anonymous token endpoints may require captcha or cookies under rate-limiting. For higher reliability, supply VK Cookie in cookie mode, configure a custom TURN server/URLs, or use wg / raw direct UDP mode.',
    ),
  );
  o.modalonly = true;
  o.value('', _('Default'));
  o.value('vkcalls', 'vkcalls');
  o.value('legacy', 'legacy');
  o.value('cookie', 'cookie');
  o.value('oneme', 'oneme');
  o.value('max', 'max');
  o.value('yandex', 'yandex');
  o.value('telemost', 'telemost');
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_vk_cookie',
    _('VK Cookie (for cookie auth mode)'),
    _(
      'VK session Cookie header value used when VK Auth Mode is cookie (or auto-detected when non-empty).',
    ),
  );
  o.modalonly = true;
  o.password = true;
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption(
    'general',
    form.DynamicList,
    'csqtt_vk_client_ids',
    _('VK Client IDs (optional)'),
  );
  o.modalonly = true;
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption('general', form.Value, 'csqtt_mtu', _('MTU'));
  o.modalonly = true;
  o.datatype = 'uinteger';
  o.placeholder = '1350';
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption(
    'general',
    form.Flag,
    'csqtt_chunk1',
    _('Chunk1 Framing (chunk1)'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'csqtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_device_id',
    _('Device ID (optional)'),
  );
  o.modalonly = true;
  o.depends('source_type', 'csqtt');
  o.depends('source_type', 'wdtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_wg_private_key',
    _('WireGuard Private Key (wg mode, optional)'),
  );
  o.modalonly = true;
  o.password = true;
  o.depends('source_type', 'csqtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_wg_peer_public_key',
    _('WireGuard Peer Public Key (wg mode, optional)'),
  );
  o.modalonly = true;
  o.depends('source_type', 'csqtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_wg_address',
    _('WireGuard Tunnel Address (wg mode, optional)'),
  );
  o.modalonly = true;
  o.placeholder = '10.66.0.2/32';
  o.depends('source_type', 'csqtt');

  o = section.taboption(
    'general',
    form.Value,
    'csqtt_uri',
    _('CSQTT / WDTT URI (optional override)'),
  );
  o.modalonly = true;
  o.placeholder = 'csqtt://... or qwdtt://...';
  o.depends('source_type', 'csqtt');

  // WDTT (Native tachyon-core)
  o = section.taboption(
    'general',
    form.Value,
    'warp_flow_uri',
    _('WDTT / CSQTT URI'),
    _('Connection URI (wdtt://..., csqtt://..., or qwdtt://...).'),
  );
  o.modalonly = true;
  o.placeholder = 'wdtt://... or csqtt://...';
  o.depends('source_type', 'wdtt');

  // ── 9. Network Interface / Tailscale / Tor / JSON ─────────────────────────
  o = section.taboption(
    'general',
    form.Value,
    'tor_socks_port',
    _('Tor SOCKS5 Port'),
    _('Local Tor SOCKS5 port on router (default: 9050).'),
  );
  o.modalonly = true;
  o.rmempty = false;
  o.default = '9050';
  o.placeholder = '9050';
  o.depends('source_type', 'tor');

  // ── Telegram WS Proxy / MTProto ───────────────────────────────────────────
  o = section.taboption(
    'general',
    form.Flag,
    'mtproto_telegram_ws',
    _tr(
      'Telegram WS Proxy (WebSocket /apiws)',
      'Telegram WS Proxy (WebSocket /apiws)',
    ),
    _tr(
      'Нативный мост MTProto поверх TLS WebSocket (wss://kws{dc}.web.telegram.org/apiws). Оставьте поле «Сервер» пустым для прямых шлюзов Telegram или укажите свой WS-релей.',
      'Native MTProto over TLS WebSocket bridge (wss://kws{dc}.web.telegram.org/apiws). Leave Server empty for official Telegram WS gateways or set a custom WS relay.',
    ),
  );
  o.modalonly = true;
  o.default = '1';
  o.rmempty = false;
  o.depends('source_type', 'mtproto');

  o = section.taboption(
    'general',
    form.ListValue,
    'mtproto_ws_fallback',
    _tr('Поведение при сбое WebSocket', 'WebSocket Fallback'),
    _tr(
      'Выберите действие, если WS-соединение к DC Telegram недоступно: откат на прямой TCP или немедленный отказ без подвисания.',
      'Choose behavior if Telegram DC WebSocket is unreachable: fall back to direct TCP or fail fast.',
    ),
  );
  o.modalonly = true;
  o.default = 'direct';
  o.value(
    'direct',
    _tr(
      'Откат на прямой TCP (по умолчанию)',
      'Fallback to Direct TCP (Default)',
    ),
  );
  o.value(
    'reject',
    _tr('Только WebSocket (без прямого TCP)', 'WebSocket Only (No Direct TCP)'),
  );
  o.depends({ source_type: 'mtproto', mtproto_telegram_ws: '1' });

  o = section.taboption(
    'general',
    form.Value,
    'mtproto_ws_path',
    _tr('Путь WebSocket (опционально)', 'WebSocket Path (Optional)'),
  );
  o.modalonly = true;
  o.placeholder = '/apiws';
  o.rmempty = true;
  o.depends({ source_type: 'mtproto', mtproto_telegram_ws: '1' });

  o = section.taboption(
    'general',
    form.Value,
    'mtproto_ws_dc_ips',
    _tr('Привязка IP по DC (опционально)', 'Pinned DC IPs (Optional)'),
    _tr(
      'Прямые IP-адреса шлюзов Telegram при нестабильном DNS, например: 2=149.154.167.220, 4=149.154.167.91',
      'Direct Telegram gateway IPs when DNS is unreliable, e.g. 2=149.154.167.220, 4=149.154.167.91',
    ),
  );
  o.modalonly = true;
  o.placeholder = '2=149.154.167.220, 4=149.154.167.91';
  o.rmempty = true;
  o.depends({ source_type: 'mtproto', mtproto_telegram_ws: '1' });

  o = section.taboption(
    'general',
    form.ListValue,
    'mtproto_transport',
    _tr('Транспорт MTProto', 'MTProto Transport'),
  );
  o.modalonly = true;
  o.default = 'intermediate';
  o.value('intermediate', 'Intermediate');
  o.value('padded_intermediate', 'Padded Intermediate (dd)');
  o.value('abridged', 'Abridged');
  o.value('full', 'Full');
  o.depends({ source_type: 'mtproto', mtproto_telegram_ws: '0' });

  const INTERFACE_PRESETS = [
    ['wg0', 'wg0 (WireGuard)'],
    ['awg0', 'awg0 (AmneziaWG)'],
    ['tun0', 'tun0 (OpenVPN / TUN)'],
    ['tailscale0', 'tailscale0 (Tailscale)'],
    ['ovpn0', 'ovpn0 (OpenVPN)'],
    ['wan', 'wan (WAN)'],
    ['pppoe-wan', 'pppoe-wan (PPPoE WAN)'],
    ['eth0', 'eth0 (Ethernet 0)'],
    ['eth1', 'eth1 (Ethernet 1)'],
    ['br-lan', 'br-lan (LAN Bridge)'],
  ];

  function collectRouterInterfaceChoices(devices = []) {
    const map = new Map();
    (devices || []).forEach((dev) => {
      if (!dev || typeof dev.getName !== 'function') return;
      const name = String(dev.getName() || '').trim();
      if (!name || name === 'lo') return;
      const type =
        typeof dev.getType === 'function' ? String(dev.getType() || '') : '';
      if (type === 'alias') return;
      const i18n =
        typeof dev.getI18n === 'function' ? String(dev.getI18n() || '') : '';
      const up = typeof dev.isUp === 'function' && dev.isUp();
      const status = up ? '●' : '○';
      map.set(name, `${status} ${name}${i18n ? ` (${i18n})` : ''}`);
    });
    try {
      (uci.sections('network', 'interface') || []).forEach((sec) => {
        const sname = sec && sec['.name'];
        const devName = (sec && (sec.device || sec.ifname)) || sname;
        if (devName && devName !== 'loopback' && devName !== 'lo') {
          const d = String(devName).trim();
          if (d && !map.has(d)) {
            map.set(
              d,
              `${d}${sname && sname !== d ? ` (${sname})` : ''}${sec.proto ? ` [${sec.proto}]` : ''}`,
            );
          }
        }
        if (
          sname &&
          sname !== 'loopback' &&
          sname !== 'lo' &&
          !map.has(sname)
        ) {
          map.set(sname, `${sname}${sec.proto ? ` [${sec.proto}]` : ''}`);
        }
      });
    } catch (_e) {}
    INTERFACE_PRESETS.forEach(([val, lbl]) => {
      if (!map.has(val)) {
        map.set(val, lbl);
      }
    });
    return Array.from(map.entries()).map(([value, label]) => ({
      value,
      label,
    }));
  }

  o = section.taboption(
    'general',
    form.Value,
    'tailscale_auth_key',
    _('Tailscale auth key (optional)'),
    _(
      'Optional reusable or ephemeral pre-authentication key to join your Tailnet (e.g. tskey-auth-...). If omitted, an interactive login URL is printed in the service logs.',
    ) +
      ' <a href="https://login.tailscale.com/admin/settings/keys" target="_blank" rel="noopener noreferrer">' +
      _('Generate in Tailscale Admin Console') +
      '</a>',
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = 'tskey-auth-...';
  o.depends('source_type', 'tailscale');

  o = section.taboption(
    'general',
    form.Value,
    'tailscale_control_url',
    _('Tailscale control URL'),
  );
  o.default = 'https://controlplane.tailscale.com';
  o.placeholder = 'https://controlplane.tailscale.com';
  o.modalonly = true;
  o.rmempty = true;
  o.validate = function (_sectionId, value) {
    const raw = String(value || '').trim();
    if (!raw) return true;
    return /^https?:\/\/.+/i.test(raw)
      ? true
      : _('Control URL must start with http:// or https://');
  };
  o.depends('source_type', 'tailscale');

  o = section.taboption(
    'general',
    form.Value,
    'tailscale_hostname',
    _('Tailscale hostname'),
    _('Device hostname visible inside your tailnet (optional).'),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = 'tachyon-router';
  o.depends('source_type', 'tailscale');

  o = section.taboption(
    'general',
    form.Flag,
    'tailscale_accept_routes',
    _('Accept routes'),
    _('Accept subnet routes advertised by other tailnet nodes.'),
  );
  o.default = '1';
  o.modalonly = true;
  o.rmempty = false;
  o.depends('source_type', 'tailscale');

  o = section.taboption(
    'general',
    form.Flag,
    'tailscale_accept_dns',
    _('Accept Tailscale DNS (MagicDNS)'),
    _('Use DNS configuration advertised by the tailnet (MagicDNS).'),
  );
  o.default = '1';
  o.modalonly = true;
  o.rmempty = false;
  o.depends('source_type', 'tailscale');

  o = section.taboption(
    'general',
    form.Value,
    'tailscale_exit_node',
    _('Exit node'),
    _(
      'Optional tailnet peer hostname or Tailscale IP to route outbound traffic through.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = '100.64.0.10';
  o.depends('source_type', 'tailscale');

  o = section.taboption(
    'general',
    form.Flag,
    'tailscale_exit_node_allow_lan_access',
    _('Allow LAN access when using exit node'),
    _(
      'Allow direct access to local LAN subnets while forwarding outbound traffic through an exit node.',
    ),
  );
  o.default = '0';
  o.modalonly = true;
  o.rmempty = true;
  o.depends('source_type', 'tailscale');

  o = section.taboption(
    'general',
    form.Flag,
    'tailscale_ephemeral',
    _('Ephemeral node'),
    _(
      'Register as an ephemeral node that is automatically removed from the tailnet when the service stops.',
    ),
  );
  o.default = '0';
  o.modalonly = true;
  o.rmempty = true;
  o.depends('source_type', 'tailscale');

  o = section.taboption(
    'general',
    form.Value,
    'interface_name',
    _('Network Interface Name'),
    _(
      'Select any existing router interface or preset (e.g. wg0, awg0, tun0, wan, eth0, br-lan).',
    ),
  );
  o.modalonly = true;
  o.rmempty = false;
  o.placeholder = 'wg0';
  o.depends('source_type', 'interface');
  o.validate = function (sectionId, value) {
    const st = String(
      this.section.formvalue(sectionId, 'source_type') ||
        uci.get(UCI_PACKAGE, sectionId, 'source_type') ||
        '',
    )
      .trim()
      .toLowerCase();
    if (st === 'interface' && !String(value || '').trim()) {
      return _('Network Interface Name is required');
    }
    return true;
  };
  INTERFACE_PRESETS.forEach(([val, lbl]) => o.value(val, lbl));
  o.load = function (sectionId) {
    const self = this;
    const populate = (devs) => {
      self.keylist = [];
      self.vallist = [];
      collectRouterInterfaceChoices(devs).forEach((ch) => {
        self.value(ch.value, ch.label);
      });
    };
    const devPromise =
      network && typeof network.getDevices === 'function'
        ? Promise.resolve(network.getDevices()).catch(() => [])
        : Promise.resolve([]);
    return devPromise.then((devs) => {
      populate(devs || []);
      return uci.get(UCI_PACKAGE, sectionId, 'interface_name') || '';
    });
  };
  const origIfaceRenderWidget = o.renderWidget;
  o.renderWidget = function (sectionId, optionIndex, cfgvalue) {
    const self = this;
    if (!self.keylist || self.keylist.length <= INTERFACE_PRESETS.length) {
      collectRouterInterfaceChoices([]).forEach((ch) => {
        if (!self.keylist || !self.keylist.includes(ch.value)) {
          self.value(ch.value, ch.label);
        }
      });
    }
    const node = origIfaceRenderWidget.call(
      this,
      sectionId,
      optionIndex,
      cfgvalue,
    );
    const chipRow = E('div', {
      style: 'display:flex;flex-wrap:wrap;gap:4px;margin-top:6px;',
    });
    const renderChips = (choices) => {
      chipRow.innerHTML = '';
      choices.forEach((ch) => {
        chipRow.appendChild(
          E(
            'button',
            {
              type: 'button',
              class: 'btn cbi-button',
              style:
                'padding:2px 8px;font-size:11px;line-height:1.4;border-radius:999px;',
              click: (ev) => {
                ev.preventDefault();
                setModalFieldValue(
                  section,
                  sectionId,
                  'interface_name',
                  ch.value,
                );
              },
            },
            ch.label,
          ),
        );
      });
    };
    renderChips(collectRouterInterfaceChoices([]));
    if (network && typeof network.getDevices === 'function') {
      Promise.resolve(network.getDevices())
        .then((devs) => {
          const choices = collectRouterInterfaceChoices(devs || []);
          choices.forEach((ch) => {
            if (!self.keylist || !self.keylist.includes(ch.value)) {
              self.value(ch.value, ch.label);
            }
          });
          renderChips(choices);
        })
        .catch(() => {});
    }
    return E('div', {}, [node, chipRow]);
  };

  o = section.taboption(
    'general',
    form.Flag,
    'domain_resolver_enabled',
    _('Custom Domain Resolver for Interface'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'interface');

  o = section.taboption(
    'general',
    form.ListValue,
    'domain_resolver_dns_type',
    _('Resolver Protocol'),
  );
  o.modalonly = true;
  o.default = 'udp';
  o.value('udp', 'UDP');
  o.value('tcp', 'TCP');
  o.value('tls', 'DoT (TLS)');
  o.value('https', 'DoH (HTTPS)');
  o.depends({ source_type: 'interface', domain_resolver_enabled: '1' });

  o = section.taboption(
    'general',
    form.Value,
    'domain_resolver_dns_server',
    _('Resolver DNS Server'),
  );
  o.modalonly = true;
  o.placeholder = '1.1.1.1';
  o.depends({ source_type: 'interface', domain_resolver_enabled: '1' });

  o = section.taboption(
    'general',
    form.DynamicList,
    'outbound_jsons',
    _('Outbound JSON Objects'),
    _('Raw Tachyon Core outbound JSON objects.'),
  );
  o.modalonly = true;
  o.depends('source_type', 'outbound_json');
  o.depends('source_type', 'json');
  o.depends('source_type', 'custom_json');
  const readOutboundJsons = (sectionId: string): string[] => {
    const list = asRawList(uci.get(UCI_PACKAGE, sectionId, 'outbound_jsons'));
    if (list.length > 0) return list;
    const legacy = String(
      uci.get(UCI_PACKAGE, sectionId, 'custom_json') ||
        uci.get(UCI_PACKAGE, sectionId, 'outbound_json') ||
        '',
    ).trim();
    return legacy ? [legacy] : [];
  };
  o.load = function (sectionId) {
    return readOutboundJsons(sectionId);
  };
  o.cfgvalue = function (sectionId) {
    return readOutboundJsons(sectionId);
  };
  o.write = function (sectionId, value) {
    const items = asRawList(value)
      .map((s) => String(s || '').trim())
      .filter(Boolean);
    if (items.length > 0) {
      uci.set(UCI_PACKAGE, sectionId, 'outbound_jsons', items);
    } else {
      uci.unset(UCI_PACKAGE, sectionId, 'outbound_jsons');
    }
    uci.unset(UCI_PACKAGE, sectionId, 'custom_json');
    uci.unset(UCI_PACKAGE, sectionId, 'outbound_json');
  };
  o.remove = function (sectionId) {
    uci.unset(UCI_PACKAGE, sectionId, 'outbound_jsons');
    uci.unset(UCI_PACKAGE, sectionId, 'custom_json');
    uci.unset(UCI_PACKAGE, sectionId, 'outbound_json');
  };

  // ── 10. Native Desync Sources
  o = section.taboption(
    'general',
    form.ListValue,
    'desync_preset',
    _('Desync Preset'),
    _tr(
      'Профиль десинхронизации пакетов. В режиме Auto фоновый auto_tune сам подбирает стратегию на лету; кнопка ручного поиска стратегий — разовый тест для фиксации стратегии. Для голосовой связи Discord рекомендуется отдельный источник с пресетом discord (UDP Fake) и включёнными подсетями в условии.',
      'Packet desynchronization profile. In Auto mode, background auto_tune adapts strategies on the fly; the manual strategy finder is a one-shot tester to pin a fixed strategy. For Discord voice, use a dedicated source with the discord preset (UDP Fake) and subnets enabled in the traffic condition.',
    ),
  );
  o.modalonly = true;
  o.default = 'auto';
  o.value(
    'auto',
    _(
      'Adaptive 2.0 (Auto-learning: ClientHello clone + RAW inject + cache.db) — Recommended',
    ),
  );
  o.value('fake_split', _('Fake + Split (RAW Fake + MidSLD Split)'));
  o.value(
    'fake_disorder',
    _('Fake + Disorder (RAW Fake + Out-of-order MidSLD)'),
  );
  o.value(
    'multi_disorder',
    _('Multi-Disorder (TLSRec + Fake + 3-way Out-of-order Split)'),
  );
  o.value('multi_split', _('Multi-Split (3-way TLS Record + SNI + MidSLD)'));
  o.value('tlsrec', _('TLS Record Fragmentation (tlsrec, midsld)'));
  o.value('disorder', _('Disorder (Out-of-order TCP Split)'));
  o.value('split', _('TCP Split Only (midsld)'));
  o.value('fake', _('Fake Packet Injection Only (RAW/TTL)'));
  o.value('oob', _('TCP Urgent OOB Desync (midsld)'));
  o.value('gt1', _('GT1 — UDP Gaming: Min Ping (1 fake, packets 1-2)'));
  o.value('gt2', _('GT2 — UDP Gaming: Fast Connect (5 fakes, packets 1-2)'));
  o.value('gt3', _('GT3 — UDP Gaming: Extended Range (5 fakes, packets 1-3)'));
  o.value('gt4', _('GT4 — UDP Gaming: Max Redundancy (10 fakes, packets 1-4)'));
  o.value('custom', _('Custom Parameters'));
  o.depends('source_type', 'desync');
  attachOutboundStrategyScannerButton(section, o, 'desync', 'desync_preset');

  o = section.taboption(
    'general',
    form.ListValue,
    'desync_mode',
    _('Desync Mode'),
  );
  o.modalonly = true;
  o.default = 'fake_split';
  o.value('fake_split', _('fake_split (Fake + Split)'));
  o.value('fake_disorder', _('fake_disorder (Fake + Out-of-order Split)'));
  o.value('fakedsplit', _('fakedsplit (Fake + Split + Deep SeqOvl)'));
  o.value('fakeddisorder', _('fakeddisorder (Fake + Disorder + Deep SeqOvl)'));
  o.value('firstbyte', _('firstbyte (1B PSH=0 Pacing + TLS Minor)'));
  o.value(
    'multi_disorder',
    _('multi_disorder (TLSRec + Fake + 3-way Out-of-order Split)'),
  );
  o.value('multi_split', _('multi_split (3-way TLS Record + SNI + MidSLD)'));
  o.value('tlsrec', _('tlsrec (TLS Record Fragmentation)'));
  o.value('disorder', _('disorder (Out-of-order TCP Split)'));
  o.value('split', _('split (TCP Segment Split)'));
  o.value('fake', _('fake (Fake Packet Only)'));
  o.value('oob', _('oob (TCP Urgent OOB)'));
  o.value('disoob', _('disoob (Disorder + TCP Urgent OOB)'));
  o.value('none', _('none (UDP Desync Only, TCP Unchanged)'));
  o.depends({ source_type: 'desync', desync_preset: 'custom' });

  o = section.taboption(
    'general',
    form.ListValue,
    'desync_fooling',
    _('Fake Packet Fooling'),
    _(
      'Method used to ensure injected fake ClientHello is inspected by DPI but dropped by the destination server.',
    ),
  );
  o.modalonly = true;
  o.default = '';
  o.value('', _('Default (TCP MD5 / Auto)'));
  o.value('md5', _('TCP MD5 Signature (Option 19 via TCP_REPAIR)'));
  o.value('md5_badack', _('TCP MD5 + BadAck + TS-Up (Valid Checksum Combo)'));
  o.value('badack', _('Out-of-window TCP ACK + TS-Up (badack)'));
  o.value('datanoack', _('TCP Data Without ACK Flag + MD5 (datanoack)'));
  o.value('autottl', _('Auto-TTL (Calculated from kernel RTT hops)'));
  o.value('timestamp', _('TCP Timestamp PAWS (Backdated TSval)'));
  o.value('badseq', _('Out-of-window TCP Sequence (badseq)'));
  o.value('badsum', _('Invalid TCP Checksum (badsum)'));
  o.value(
    'badseq_badack_badsum',
    _('Compound BadSeq + BadAck + TS-Up + BadSum'),
  );
  o.value('pastseq', _('Past Sequence Offset (pastseq)'));
  o.value('randseq', _('Random Sequence Offset (randseq)'));
  o.value('tcbteardown', _('Pre-flight TCB Teardown (RST + FIN|ACK)'));
  o.value('ip6routing', _('IPv6 Routing Extension Header (ip6routing)'));
  o.value('ip6destopt', _('IPv6 Destination Options Header (ip6destopt)'));
  o.value('finrst', _('TCP FIN|RST Decoy Invalidator (finrst)'));
  o.value('hopbyhop', _('IPv6 Dual Hop-by-Hop Extension (hopbyhop2)'));
  o.depends({ source_type: 'desync', desync_preset: 'auto' });
  o.depends({ source_type: 'desync', desync_preset: 'custom' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_split' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_disorder' });
  o.depends({ source_type: 'desync', desync_preset: 'multi_disorder' });
  o.depends({ source_type: 'desync', desync_preset: 'fake' });

  o = section.taboption(
    'general',
    form.Flag,
    'desync_auto_tune',
    _('Adaptive 3.0 Auto-Learning (auto_tune)'),
    _(
      'Automatically rotate strategies on RST/cutoff/throttling (<45 KiB/s) and persist working profile per SNI in cache.db.',
    ),
  );
  o.modalonly = true;
  o.default = '1';
  o.depends({ source_type: 'desync', desync_preset: 'auto' });
  o.depends({ source_type: 'desync', desync_preset: 'custom' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_split' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_disorder' });
  o.depends({ source_type: 'desync', desync_preset: 'multi_disorder' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_split_pos',
    _('Split Position'),
    _(
      'midsld, sni, sniext+1, host+1, endhost-1, extlen, byte offset (1..1400), or comma-separated list (e.g. 1,sniext+1,midsld)',
    ),
  );
  o.modalonly = true;
  o.placeholder = 'midsld';
  o.value('midsld', _('midsld (Middle of SLD domain)'));
  o.value('sni', _('sni (Start of SNI extension)'));
  o.value('sniext+1', _('sniext+1 (1 byte into SNI extension)'));
  o.value('host+1', _('host+1 (1 byte into hostname)'));
  o.value('midsld-2', _('midsld-2 (2 bytes before MidSLD)'));
  o.value('midsld+2', _('midsld+2 (2 bytes after MidSLD)'));
  o.value('endhost-1', _('endhost-1 (1 byte before end of hostname)'));
  o.value('extlen', _('extlen (TLS extensions length field)'));
  o.value(
    'sni,endhost-1',
    _('sni,endhost-1 (HostFakeSplit: hostname boundaries)'),
  );
  o.value('1,midsld', _('1,midsld (Byte 1 + MidSLD)'));
  o.value('1,sniext+1,midsld', _('1,sniext+1,midsld (3-way compound split)'));
  o.value(
    '1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1',
    _(
      '1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1 (7-point deep split)',
    ),
  );
  o.value('1', _('1 (Byte 1 after header)'));
  o.value('2', _('2 (Byte 2)'));
  o.value('3', _('3 (Byte 3)'));
  o.depends({ source_type: 'desync', desync_preset: 'auto' });
  o.depends({ source_type: 'desync', desync_preset: 'custom' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_split' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_disorder' });
  o.depends({ source_type: 'desync', desync_preset: 'multi_disorder' });
  o.depends({ source_type: 'desync', desync_preset: 'multi_split' });
  o.depends({ source_type: 'desync', desync_preset: 'split' });
  o.depends({ source_type: 'desync', desync_preset: 'disorder' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_fake_ttl',
    _('Fake Packet TTL'),
  );
  o.modalonly = true;
  o.placeholder = '4';
  o.depends({ source_type: 'desync', desync_preset: 'auto' });
  o.depends({ source_type: 'desync', desync_preset: 'custom' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_split' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_disorder' });
  o.depends({ source_type: 'desync', desync_preset: 'fake' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_fake_sni',
    _tr(
      'Fake SNI (Белый список РФ / Custom)',
      'Fake SNI (RU Allowlist / Custom)',
    ),
    _(
      'Decoy hostname injected into fake ClientHello (choose a Russian whitelist domain or enter your own)',
    ),
  );
  o.modalonly = true;
  o.placeholder = 'ya.ru';
  o.value('', _('Auto (Clone target SNI / Whitelist pool)'));
  o.value('padencap', _('padencap (max.ru + TLS Padding 1:1 exact length)'));
  o.value('rndsni', _('rndsni (Random same-length ASCII SNI)'));
  o.value('ya.ru', 'ya.ru (Яндекс — Белый список РФ)');
  o.value('vk.com', 'vk.com (ВКонтакте — Белый список РФ)');
  o.value('max.ru', 'max.ru (MAX — Белый список РФ)');
  o.value('gosuslugi.ru', 'gosuslugi.ru (Госуслуги — Белый список РФ)');
  o.value('sberbank.ru', 'sberbank.ru (Сбербанк — Белый список РФ)');
  o.value('tbank.ru', 'tbank.ru (Т-Банк — Белый список РФ)');
  o.value('ozon.ru', 'ozon.ru (Ozon — Белый список РФ)');
  o.value('wildberries.ru', 'wildberries.ru (Wildberries — Белый список РФ)');
  o.value('rutube.ru', 'rutube.ru (Rutube — Белый список РФ)');
  o.value('dzen.ru', 'dzen.ru (Дзен — Белый список РФ)');
  o.value('avito.ru', 'avito.ru (Авито — Белый список РФ)');
  o.value('rzd.ru', 'rzd.ru (РЖД — Белый список РФ)');
  o.value('pochta.ru', 'pochta.ru (Почта России — Белый список РФ)');
  o.value('2gis.ru', '2gis.ru (2ГИС — Белый список РФ)');
  o.value('mail.ru', 'mail.ru (Mail.ru — Белый список РФ)');
  o.value('fonts.google.com', 'fonts.google.com (Google Fonts)');
  o.value('www.google.com', 'www.google.com (Google Global)');
  o.depends({ source_type: 'desync', desync_preset: 'auto' });
  o.depends({ source_type: 'desync', desync_preset: 'custom' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_split' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_disorder' });
  o.depends({ source_type: 'desync', desync_preset: 'fake' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_repeats',
    _('Fake Repeats'),
  );
  o.modalonly = true;
  o.placeholder = '2';
  o.depends({ source_type: 'desync', desync_preset: 'auto' });
  o.depends({ source_type: 'desync', desync_preset: 'custom' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_split' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_disorder' });
  o.depends({ source_type: 'desync', desync_preset: 'fake' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_split_delay_ms',
    _('Split Delay (ms)'),
  );
  o.modalonly = true;
  o.placeholder = '2';
  o.depends({ source_type: 'desync', desync_preset: 'auto' });
  o.depends({ source_type: 'desync', desync_preset: 'custom' });

  o = section.taboption(
    'general',
    form.Flag,
    'desync_tlsrec_first',
    _('TLS Record Split Before TCP Desync (tlsrec_first)'),
    _(
      'Fragment TLS ClientHello at the record layer before applying TCP split or fake injection.',
    ),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends({ source_type: 'desync', desync_preset: 'custom' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_split' });
  o.depends({ source_type: 'desync', desync_preset: 'fake_disorder' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_seqovl',
    _('TCP Sequence Overlap Bytes (seqovl)'),
    _('Prepend N decoy bytes via TCP sequence overlap (0 = disabled).'),
  );
  o.modalonly = true;
  o.datatype = 'range(0,1400)';
  o.placeholder = '0';
  o.depends({ source_type: 'desync', desync_preset: 'custom' });

  o = section.taboption(
    'general',
    form.Flag,
    'desync_syndata',
    _('TCP Fast Open SYN Data (syndata)'),
    _('Attach initial payload to TCP SYN packet when supported by kernel.'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends({ source_type: 'desync', desync_preset: 'custom' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_wsize',
    _('TCP Window Clamp Bytes (wsize)'),
    _(
      'Clamp TCP receive window (SO_RCVBUF) during handshake to segment ServerHello (0 = disabled).',
    ),
  );
  o.modalonly = true;
  o.datatype = 'uinteger';
  o.placeholder = '0';
  o.depends({ source_type: 'desync', desync_preset: 'custom' });

  o = section.taboption(
    'general',
    form.Flag,
    'desync_ipfrag',
    _('L3 IP Fragmentation (ipfrag)'),
    _('Fragment fake/split packets at IPv4/IPv6 network layer.'),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends({ source_type: 'desync', desync_preset: 'custom' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_udplen',
    _('UDP Fake Payload Size (udplen)'),
    _('Custom byte length for UDP fake packets (0 = default).'),
  );
  o.modalonly = true;
  o.datatype = 'range(0,1472)';
  o.placeholder = '0';
  o.depends({
    source_type: 'desync',
    desync_preset: 'custom',
    desync_udp_fake: '1',
  });

  o = section.taboption(
    'general',
    form.Flag,
    'desync_udp_fake',
    _('UDP Fake (QUIC / Voice)'),
  );
  o.modalonly = true;
  o.default = '1';
  o.depends({ source_type: 'desync', desync_preset: 'auto' });
  o.depends({ source_type: 'desync', desync_preset: 'custom' });
  o.depends({ source_type: 'desync', desync_preset: 'discord' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_udp_repeats',
    _('UDP Fake Repeats'),
  );
  o.modalonly = true;
  o.placeholder = '4';
  o.depends({
    source_type: 'desync',
    desync_preset: 'auto',
    desync_udp_fake: '1',
  });
  o.depends({
    source_type: 'desync',
    desync_preset: 'custom',
    desync_udp_fake: '1',
  });
  o.depends({
    source_type: 'desync',
    desync_preset: 'discord',
    desync_udp_fake: '1',
  });
  o.depends({ source_type: 'desync', desync_preset: 'gt1' });
  o.depends({ source_type: 'desync', desync_preset: 'gt2' });
  o.depends({ source_type: 'desync', desync_preset: 'gt3' });
  o.depends({ source_type: 'desync', desync_preset: 'gt4' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_udp_fake_payload',
    _('UDP Fake Payload (HEX)'),
    _('Custom UDP fake payload. Requires tachyon-core 0.5.9 or newer.'),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = '0x0001';
  o.depends({ source_type: 'desync', desync_udp_fake: '1' });
  o.depends({ source_type: 'desync', desync_preset: 'gt1' });
  o.depends({ source_type: 'desync', desync_preset: 'gt2' });
  o.depends({ source_type: 'desync', desync_preset: 'gt3' });
  o.depends({ source_type: 'desync', desync_preset: 'gt4' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_udp_out_range',
    _('UDP Fake Packet Range'),
    _(
      'Send UDP fakes before the first N packets or within an inclusive range. Requires tachyon-core 0.5.9 or newer.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = '1-2';
  o.depends({ source_type: 'desync', desync_udp_fake: '1' });
  o.depends({ source_type: 'desync', desync_preset: 'gt1' });
  o.depends({ source_type: 'desync', desync_preset: 'gt2' });
  o.depends({ source_type: 'desync', desync_preset: 'gt3' });
  o.depends({ source_type: 'desync', desync_preset: 'gt4' });

  o = section.taboption(
    'general',
    form.ListValue,
    'desync_udp_keep_socket',
    _('Keep UDP Socket'),
    _(
      'Retain the outbound socket if replies are delayed. Requires tachyon-core 0.5.9 or newer.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.value('', _('Default'));
  o.value('1', _('Enabled'));
  o.value('0', _('Disabled'));
  o.depends('source_type', 'desync');

  o = section.taboption(
    'general',
    form.Value,
    'desync_udp_fake_ttl',
    _('UDP Fake TTL'),
  );
  o.modalonly = true;
  o.placeholder = '3';
  o.depends({
    source_type: 'desync',
    desync_preset: 'auto',
    desync_udp_fake: '1',
  });
  o.depends({
    source_type: 'desync',
    desync_preset: 'custom',
    desync_udp_fake: '1',
  });
  o.depends({
    source_type: 'desync',
    desync_preset: 'discord',
    desync_udp_fake: '1',
  });
  o.depends({ source_type: 'desync', desync_preset: 'gt1' });
  o.depends({ source_type: 'desync', desync_preset: 'gt2' });
  o.depends({ source_type: 'desync', desync_preset: 'gt3' });
  o.depends({ source_type: 'desync', desync_preset: 'gt4' });

  o = section.taboption(
    'general',
    form.Value,
    'desync_opts',
    _('Desync Strategy String (Fuzzer / CLI)'),
  );
  o.modalonly = true;
  o.depends({ source_type: 'desync', desync_preset: 'custom' });

  // ── 11. Advanced & Subscription Options Tab ───────────────────────────────
  o = section.taboption(
    'advanced',
    form.Flag,
    'auto_user_agent',
    _('Automatic User-Agent'),
    _(
      'Try compatible User-Agent profiles automatically when downloading this subscription',
    ),
  );
  o.modalonly = true;
  o.default = '1';
  o.depends('source_type', 'subscription');

  o = section.taboption(
    'advanced',
    form.Value,
    'user_agent',
    _('Custom User-Agent / Client Profile'),
    _('Select a common client profile or enter a custom User-Agent'),
  );
  o.modalonly = true;
  o.value('tachyon-core', 'Tachyon Core (Default)');
  o.value('Happ/4.4.0', 'Happ (Happ/4.4.0)');
  o.value('Throne/1.4.6', 'Throne (Throne/1.4.6)');
  o.value('v2rayNG/2.3.15', 'v2rayNG (v2rayNG/2.3.15)');
  o.value('v2rayN/7.12', 'v2rayN (v2rayN/7.12)');
  o.value(
    'ClashMetaForAndroid/2.11.5.Meta',
    'Clash Meta for Android (2.11.5.Meta)',
  );
  o.value('FlClash/v0.8.72', 'FlClash (v0.8.72)');
  o.value('HiddifyNext/2.5.7', 'HiddifyNext (2.5.7)');
  o.value('Koala Clash/v0.2.8', 'Koala Clash (v0.2.8)');
  o.value('Mihomo/1.19.16', 'Mihomo (1.19.16)');
  o.value('Shadowrocket/2075', 'Shadowrocket (2075)');
  o.depends({ source_type: 'subscription', auto_user_agent: '0' });

  o = section.taboption(
    'advanced',
    form.Flag,
    'auto_hwid',
    _('Automatic HWID Header (x-hwid)'),
    _('Generate HWID from router hardware information for this subscription'),
  );
  o.modalonly = true;
  o.default = '1';
  o.depends('source_type', 'subscription');

  o = section.taboption(
    'advanced',
    form.Value,
    'hwid',
    _('Custom HWID (x-hwid)'),
    _('Enter the HWID sent with subscription requests'),
  );
  o.modalonly = true;
  o.placeholder = '16-64 hex characters';
  o.depends({ source_type: 'subscription', auto_hwid: '0' });

  o = section.taboption(
    'advanced',
    form.Button,
    '_generate_hwid',
    _('Generate Random HWID'),
    _('Generate a random 16-character hexadecimal HWID'),
  );
  o.modalonly = true;
  o.inputtitle = _('Generate HWID');
  o.inputstyle = 'action';
  o.depends({ source_type: 'subscription', auto_hwid: '0' });
  o.onclick = function (_ev, sectionId) {
    const bytes = new Uint8Array(8);
    if (typeof crypto !== 'undefined' && crypto.getRandomValues) {
      crypto.getRandomValues(bytes);
    } else {
      for (let i = 0; i < 8; i++) bytes[i] = Math.floor(Math.random() * 256);
    }
    const hex = Array.from(bytes)
      .map((b) => b.toString(16).padStart(2, '0'))
      .join('');
    setModalFieldValue(section, sectionId, 'hwid', hex);
  };

  o = section.taboption(
    'advanced',
    form.Flag,
    'custom_device_headers',
    _('Custom Device Metadata Headers'),
    _(
      'Send custom x-device-os, x-ver-os, x-device-model, and x-device-locale headers.',
    ),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'subscription');

  [
    ['device_os', _('Device OS (x-device-os)'), 'Android'],
    ['ver_os', _('OS Version (x-ver-os)'), '14'],
    ['device_model', _('Device Model (x-device-model)'), 'Pixel 8'],
    ['device_locale', _('Device Locale (x-device-locale)'), 'en-US'],
    ['app_version', _('App Version'), '3.7.1'],
    ['accept_language', _('Accept-Language Header'), 'en-US,en;q=0.9'],
  ].forEach(([key, title, ph]) => {
    o = section.taboption(
      'advanced',
      form.Value,
      key,
      title,
      _('Leave empty to omit this header'),
    );
    o.modalonly = true;
    o.placeholder = ph;
    o.depends({ source_type: 'subscription', custom_device_headers: '1' });
  });

  o = section.taboption(
    'advanced',
    form.Flag,
    'show_dashboard_metadata',
    _('Show Subscription Quota on Dashboard'),
    _('Show subscription metadata for this source on the dashboard'),
  );
  o.modalonly = true;
  o.default = '1';
  o.rmempty = false;
  o.depends('source_type', 'subscription');

  o = section.taboption(
    'advanced',
    form.Flag,
    'include_urltest_groups',
    _('Import URLTest / Selector Groups from Subscription'),
    _('Import URLTest groups returned by this subscription provider'),
  );
  o.modalonly = true;
  o.default = '1';
  o.rmempty = false;
  o.depends('source_type', 'subscription');

  o = section.taboption(
    'advanced',
    form.Flag,
    'hide_urltest_group_outbounds',
    _('Hide Individual Servers Inside Imported Groups'),
    _(
      'Hide individual nodes that are already included in imported subscription URLTest groups',
    ),
  );
  o.modalonly = true;
  o.default = '1';
  o.rmempty = false;
  o.depends({
    source_type: 'subscription',
    include_urltest_groups: '1',
  });

  o = section.taboption(
    'advanced',
    form.Value,
    'urltest_idle_timeout',
    _('Imported URLTest Idle Timeout'),
    _(
      'Stop checking imported URLTest groups when not used (e.g. 30m, 12h, 1d). Leave empty to use provider or default value.',
    ),
  );
  o.modalonly = true;
  o.placeholder = '30m';
  o.depends({
    source_type: 'subscription',
    include_urltest_groups: '1',
  });

  o = section.taboption(
    'advanced',
    form.Flag,
    'hide_detour_outbounds',
    _('Hide Intermediate Detour Outbounds'),
    _('Hide intermediate nodes used as detours by other subscription nodes'),
  );
  o.modalonly = true;
  o.default = '1';
  o.rmempty = false;
  o.depends('source_type', 'subscription');

  o = section.taboption(
    'advanced',
    form.Flag,
    'subscription_insecure',
    _('Skip TLS Verification when Downloading Subscription'),
    _(
      'Download this subscription without TLS certificate verification (for panels with self-signed or mismatched certificates)',
    ),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'subscription');
  o.depends('source_type', 'amnezia_premium');

  o = section.taboption(
    'advanced',
    form.Flag,
    'tls_insecure',
    _('Skip TLS Verification for Proxy Nodes (insecure)'),
    _(
      'Disable TLS certificate validation when connecting to proxy nodes imported from this source (only enable if a server uses a self-signed or mismatched certificate).',
    ),
  );
  o.modalonly = true;
  o.default = '0';
  o.depends('source_type', 'subscription');
  o.depends('source_type', 'proxy_links');

  o = section.taboption(
    'advanced',
    form.ListValue,
    'tls_fingerprint',
    _('TLS Fingerprint Override (uTLS)'),
    _(
      "Override the provider's uTLS fingerprint (fp) on imported TLS/REALITY nodes (for example, switching to Chrome if another fingerprint fails verification with REALITY + ML-KEM).",
    ),
  );
  o.modalonly = true;
  o.default = '';
  o.value('', _('Keep Provider Default'));
  o.value('chrome', _('Chrome (Recommended for REALITY + ML-KEM)'));
  o.value('firefox', 'Firefox');
  o.value('safari', 'Safari');
  o.value('ios', 'iOS');
  o.value('edge', 'Edge');
  o.value('android', 'Android');
  o.value('random', _('Random'));
  o.value('randomized', _('Randomized'));
  o.depends('source_type', 'subscription');
  o.depends('source_type', 'proxy_links');

  o = section.taboption(
    'advanced',
    form.ListValue,
    'tls_fragment_mode',
    _('ClientHello / TCP Fragmentation'),
    _(
      'Split TLS records or TCP segments during handshake on imported TLS/TCP nodes.',
    ),
  );
  o.modalonly = true;
  o.default = '';
  o.value('', _('Keep Provider Default'));
  o.value('tls_record', _('TLS Record Fragmentation (tls.record_fragment)'));
  o.value('tls_fragment', _('TLS Handshake Fragmentation (tls.fragment)'));
  o.value('tcp_fragment', _('TCP Segment Fragmentation (tcp_fragment)'));
  o.depends('source_type', 'subscription');
  o.depends('source_type', 'proxy_links');

  o = section.taboption(
    'advanced',
    form.Value,
    'tcp_fragment_length',
    _('TCP Fragment Length (bytes)'),
    _('Segment length or range in bytes for TCP fragmentation (e.g. 20-60).'),
  );
  o.modalonly = true;
  o.optional = true;
  o.placeholder = '20-60';
  o.depends({ source_type: 'subscription', tls_fragment_mode: 'tcp_fragment' });
  o.depends({ source_type: 'proxy_links', tls_fragment_mode: 'tcp_fragment' });
  o.validate = function (_section_id: string, value: string) {
    const val = String(value || '').trim();
    if (!val) return true;
    if (!/^[0-9]+(-[0-9]+)?$/.test(val)) {
      return _('Expected a byte count or range (e.g. 20-60)');
    }
    const parts = val.split('-');
    const lo = Number(parts[0]);
    const hi = parts.length > 1 ? Number(parts[1]) : lo;
    if (lo < 1 || hi < lo) {
      return _('Lower bound must be >= 1 and <= upper bound');
    }
    return true;
  };

  o = section.taboption(
    'advanced',
    form.Value,
    'tcp_fragment_delay',
    _('TCP Fragment Delay'),
    _('Delay or range between TCP segments (e.g. 0-2ms).'),
  );
  o.modalonly = true;
  o.optional = true;
  o.placeholder = '0-2ms';
  o.depends({ source_type: 'subscription', tls_fragment_mode: 'tcp_fragment' });
  o.depends({ source_type: 'proxy_links', tls_fragment_mode: 'tcp_fragment' });
  o.validate = function (_section_id: string, value: string) {
    const val = String(value || '').trim();
    if (!val) return true;
    const m = /^([0-9]+)(?:-([0-9]+))?(ms|s)?$/.exec(val);
    if (!m) {
      return _('Expected a duration or range (e.g. 0-2ms)');
    }
    const lo = Number(m[1]);
    const hi = m[2] !== undefined ? Number(m[2]) : lo;
    if (lo < 0 || hi < lo) {
      return _('Lower bound must be <= upper bound');
    }
    return true;
  };

  o = section.taboption(
    'advanced',
    form.DynamicList,
    'subscription_filter_include_keywords',
    _('Include Server Keywords'),
    _(
      'Only import subscription servers whose name matches at least one keyword.',
    ),
  );
  o.modalonly = true;
  o.depends('source_type', 'subscription');

  o = section.taboption(
    'advanced',
    form.DynamicList,
    'subscription_filter_exclude_keywords',
    _('Exclude Server Keywords'),
    _('Skip subscription servers whose name matches any of these keywords.'),
  );
  o.modalonly = true;
  o.depends('source_type', 'subscription');

  o = section.taboption(
    'advanced',
    form.MultiValue,
    'include_protocols',
    _tr('Включить протоколы', 'Include Protocols'),
    _tr(
      'Импортировать из подписки только серверы указанных протоколов.',
      'Only import subscription servers matching the selected protocols.',
    ),
  );
  o.modalonly = true;
  o.depends('source_type', 'subscription');
  [
    ['vless', 'VLESS'],
    ['vmess', 'VMess'],
    ['trojan', 'Trojan'],
    ['shadowsocks', 'Shadowsocks'],
    ['hysteria2', 'Hysteria2'],
    ['tuic', 'TUIC'],
    ['wireguard', 'WireGuard'],
    ['amneziawg', 'AmneziaWG'],
    ['anytls', 'AnyTLS'],
    ['naive', 'Naive'],
    ['socks', 'SOCKS5'],
    ['http', 'HTTP'],
  ].forEach(([val, lbl]) => o.value(val, lbl));

  o = section.taboption(
    'advanced',
    form.MultiValue,
    'exclude_protocols',
    _tr('Исключить протоколы', 'Exclude Protocols'),
    _tr(
      'Пропускать при импорте из подписки серверы указанных протоколов.',
      'Skip subscription servers matching any of the selected protocols.',
    ),
  );
  o.modalonly = true;
  o.depends('source_type', 'subscription');
  [
    ['vless', 'VLESS'],
    ['vmess', 'VMess'],
    ['trojan', 'Trojan'],
    ['shadowsocks', 'Shadowsocks'],
    ['hysteria2', 'Hysteria2'],
    ['tuic', 'TUIC'],
    ['wireguard', 'WireGuard'],
    ['amneziawg', 'AmneziaWG'],
    ['anytls', 'AnyTLS'],
    ['naive', 'Naive'],
    ['socks', 'SOCKS5'],
    ['http', 'HTTP'],
  ].forEach(([val, lbl]) => o.value(val, lbl));

  /* @tachyon-full-only:start */
  if (warpAutoSupported) {
    // ── WARP Auto Advanced Parameters ─────────────────────────────────────────
    o = section.taboption(
      'advanced',
      form.ListValue,
      'warp_auto_scanner',
      _tr('Движок сканирования WARP Auto', 'WARP Auto Scanner Engine'),
      _tr(
        'Используется сканер WARP Auto (реальные Noise/QUIC/TLS пробы) с проверкой соединений через ядро.',
        'Uses the WARP Auto scanner (real Noise/QUIC/TLS probes) with core connection verification.',
      ),
    );
    o.modalonly = true;
    o.default = 'auto';
    o.value('auto', _tr('Авто (WARP Auto)', 'Auto (WARP Auto)'));
    o.value(
      'built_in',
      _tr('Сканер WARP Auto + Ядро', 'WARP Auto Scanner + Core'),
    );
    o.depends('source_type', 'warp_auto');
    _enhanceWarpAutoSelect(o);

    o = section.taboption(
      'advanced',
      form.Flag,
      'warp_auto_conservative',
      _tr('Консервативное обновление слотов', 'Conservative Slot Updates'),
      _tr(
        'Не заменять исправные рабочие слоты ради более низкого пинга; заменять только недоступные или устойчиво деградировавшие.',
        'Keep healthy working slots untouched rather than chasing lower RTT; replace only unreachable or persistently degraded slots.',
      ),
    );
    o.modalonly = true;
    o.default = '1';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Flag,
      'warp_auto_replace_degraded',
      _tr('Заменять деградировавшие слоты', 'Replace Degraded Slots'),
      _tr(
        'По умолчанию заменяются только полностью недоступные слоты (unreachable). Включите, чтобы также заменять устойчиво деградировавшие слоты.',
        'By default only unreachable slots are replaced. Enable to also replace persistently degraded slots.',
      ),
    );
    o.modalonly = true;
    o.default = '0';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Value,
      'warp_auto_include_colos',
      _tr(
        'Фильтр Edge Node (Colo) — разрешить',
        'Include Cloudflare Edge Node (Colo)',
      ),
      _tr(
        'Необязательный список IATA-кодов пограничных узлов Cloudflare через запятую. По умолчанию пусто.',
        'Optional comma-separated Cloudflare edge Colo IATA codes to require. Empty allows all.',
      ),
    );
    o.modalonly = true;
    o.placeholder = 'FRA, AMS, WAW';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Value,
      'warp_auto_exclude_colos',
      _tr(
        'Фильтр Edge Node (Colo) — исключить',
        'Exclude Cloudflare Edge Node (Colo)',
      ),
      _tr(
        'Необязательный список IATA-кодов пограничных узлов для исключения (например DME). Жёстких исключений по умолчанию нет.',
        'Optional comma-separated edge Colo IATA codes to exclude (e.g. DME). No exclusions are hardcoded.',
      ),
    );
    o.modalonly = true;
    o.placeholder = 'DME, LED';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Value,
      'warp_auto_include_colo_countries',
      _tr(
        'Страна Edge Node (ColoCountry) — разрешить',
        'Include Edge Node Country (ColoCountry)',
      ),
      _tr(
        'Необязательные ISO2-коды стран пограничного узла через запятую.',
        'Optional comma-separated ISO2 country codes for the Cloudflare edge node location.',
      ),
    );
    o.modalonly = true;
    o.placeholder = 'DE, NL, PL';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Value,
      'warp_auto_exclude_colo_countries',
      _tr(
        'Страна Edge Node (ColoCountry) — исключить',
        'Exclude Edge Node Country (ColoCountry)',
      ),
      _tr(
        'Необязательные ISO2-коды стран пограничного узла для исключения.',
        'Optional comma-separated ISO2 country codes of edge node locations to exclude.',
      ),
    );
    o.modalonly = true;
    o.placeholder = 'RU';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Value,
      'warp_auto_include_exit_countries',
      _tr(
        'Выходной IP (ExitCountry) — разрешить',
        'Include Exit Country (ExitCountry)',
      ),
      _tr(
        'Необязательные ISO2-коды страны выходного IP (отличается от Colo: например Colo FRA может иметь ExitCountry RU).',
        'Optional comma-separated ISO2 exit-IP countries (independent of Colo; e.g. FRA colo may present ExitCountry RU).',
      ),
    );
    o.modalonly = true;
    o.placeholder = 'DE, NL, US';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Value,
      'warp_auto_exclude_exit_countries',
      _tr(
        'Выходной IP (ExitCountry) — исключить',
        'Exclude Exit Country (ExitCountry)',
      ),
      _tr(
        'Необязательные ISO2-коды страны выходного IP для исключения.',
        'Optional comma-separated ISO2 exit-IP countries to exclude.',
      ),
    );
    o.modalonly = true;
    o.placeholder = 'CN';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Value,
      'warp_auto_min_data_kb',
      _tr(
        'Минимум реального трафика (KiB)',
        'Minimum Verified Tunnel Transfer (KiB)',
      ),
      _tr(
        'Подтверждённый объём данных через туннель помимо handshake/RTT (от 8 до 4096 KiB, по умолчанию 64).',
        'Real payload bytes verified through the tunnel beyond handshake/RTT (8–4096 KiB, default 64).',
      ),
    );
    o.modalonly = true;
    o.default = '64';
    o.datatype = 'uinteger';
    o.placeholder = '64';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Flag,
      'warp_auto_check_youtube',
      _tr(
        'Прикладная проверка YouTube + googlevideo.com',
        'Verify YouTube + googlevideo.com',
      ),
      _tr(
        'Опциональная проверка внутри туннеля: доступность youtube.com и загрузка видеодиапазона googlevideo.com (~24 KiB) до ранжирования.',
        'Optional in-tunnel verification of both youtube.com and googlevideo.com media range transfer (~24 KiB) before ranking.',
      ),
    );
    o.modalonly = true;
    o.default = '0';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Flag,
      'warp_auto_check_discord',
      _tr('Прикладная проверка Discord', 'Verify Discord Access'),
      _tr(
        'Опциональная лёгкая проверка шлюза Discord (/api/v10/gateway) внутри туннеля.',
        'Optional lightweight Discord gateway check inside the tunnel before ranking candidates.',
      ),
    );
    o.modalonly = true;
    o.default = '0';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Flag,
      'warp_auto_check_telegram',
      _tr('Прикладная проверка Telegram', 'Verify Telegram Access'),
      _tr(
        'Опциональная лёгкая проверка доступности Telegram внутри туннеля.',
        'Optional lightweight Telegram web/handshake check inside the tunnel.',
      ),
    );
    o.modalonly = true;
    o.default = '0';
    o.depends('source_type', 'warp_auto');

    o = section.taboption(
      'advanced',
      form.Value,
      'warp_auto_check_custom_url',
      _tr('Пользовательский URL проверки', 'Custom Application Check URL'),
      _tr(
        'Необязательный публичный HTTPS/HTTP URL (приватные/локальные адреса запрещены).',
        'Optional public HTTPS/HTTP probe URL (private/loopback targets are blocked).',
      ),
    );
    o.modalonly = true;
    o.placeholder = 'https://example.com/robots.txt';
    o.depends('source_type', 'warp_auto');

    const warpAutoMasqueProtos = ['auto', 'masque', 'masque-h2'];
    const warpAutoAwgBaseProtos = ['auto', 'awg20', 'awg31'];
    const warpAutoAwg31Protos = ['auto', 'awg31'];
    const addWarpAutoProtoDepends = (opt: any, protos: string[]) => {
      protos.forEach((p) =>
        opt.depends({ source_type: 'warp_auto', warp_auto_protocol: p }),
      );
    };

    o = section.taboption(
      'advanced',
      form.DummyValue,
      '_warp_auto_masque_section_hdr',
      _tr('Переопределения MASQUE / TLS', 'MASQUE / TLS Overrides'),
    );
    o.modalonly = true;
    addWarpAutoProtoDepends(o, warpAutoMasqueProtos);
    o.cfgvalue = () => '';
    o.renderWidget = (sectionId: string) => {
      if (warpAutoSupported) _ensureWarpAutoSaStyles();
      const hdr = E(
        'div',
        {
          class: 'tachyon-wa-override-hdr tachyon-wa-override-hdr--masque',
          'data-wa-masque-hdr': sectionId,
        },
        [
          E('div', { class: 'tachyon-wa-override-hdr__top' }, [
            E(
              'span',
              { class: 'tachyon-wa-override-hdr__title' },
              _tr(
                'Параметры QUIC / TLS для MASQUE',
                'MASQUE QUIC / TLS Parameters',
              ),
            ),
            E(
              'span',
              {
                class: 'tachyon-wa-override-hdr__badge',
                'data-wa-hdr-badge': '1',
              },
              'MASQUE',
            ),
          ]),
          E(
            'div',
            { class: 'tachyon-wa-override-hdr__desc' },
            _tr(
              'Оставьте поле пустым для использования апстрим-дефолта и эвристик авто-сканера; заполненное значение принудительно применяется в профиле.',
              'Leave empty to use upstream defaults and auto-scanner heuristics; filled values forcefully override the runtime profile.',
            ),
          ),
          E(
            'div',
            { class: 'tachyon-wa-override-hdr__defaults' },
            `SNI: ${warpAutoDefaultMasqueSni}`,
          ),
        ],
      );
      if (typeof window !== 'undefined' && typeof setTimeout === 'function') {
        setTimeout(() => syncWarpAutoAdvancedTransportUi(sectionId), 0);
      }
      return hdr;
    };

    o = section.taboption(
      'advanced',
      form.Value,
      'warp_auto_sni',
      _tr('SNI для MASQUE', 'Custom MASQUE SNI'),
      _tr(
        'Опциональный TLS Server Name Indication для MASQUE. Пустое поле = апстрим-дефолт (consumer-masque.cloudflareclient.com) или эвристика авто-сканера.',
        'Optional TLS Server Name Indication for MASQUE. Empty = upstream default (consumer-masque.cloudflareclient.com) or auto-scanner heuristics.',
      ),
    );
    o.modalonly = true;
    o.optional = true;
    o.rmempty = true;
    o.retain = true;
    o.placeholder = warpAutoDefaultMasqueSni;
    addWarpAutoProtoDepends(o, warpAutoMasqueProtos);
    o.validate = (_sectionId: string, val: string) =>
      typeof main.validateWarpAutoHostname !== 'function' ||
      main.validateWarpAutoHostname(val)
        ? true
        : _tr(
            'Укажите корректное DNS-имя хоста для SNI (например, consumer-masque.cloudflareclient.com)',
            'Enter a valid DNS hostname for SNI (e.g. consumer-masque.cloudflareclient.com)',
          );

    o = section.taboption(
      'advanced',
      form.DummyValue,
      '_warp_auto_awg_section_hdr',
      _tr('Переопределения AmneziaWG', 'AmneziaWG Overrides'),
    );
    o.modalonly = true;
    addWarpAutoProtoDepends(o, warpAutoAwgBaseProtos);
    o.cfgvalue = () => '';
    o.renderWidget = (sectionId: string) => {
      if (warpAutoSupported) _ensureWarpAutoSaStyles();
      const initProto = normalizeWaProto(
        uci.get(UCI_PACKAGE, sectionId, 'warp_auto_protocol') || 'auto',
      );
      const initSummary =
        typeof main.formatWarpAutoAwgDefaultsSummary === 'function'
          ? main.formatWarpAutoAwgDefaultsSummary(initProto)
          : initProto === 'awg20'
            ? 'Jc 4 · Jmin 40 · Jmax 70 · S1–S2 0 · H1–H4 1–4 · MTU 1280'
            : 'Jc 16 · Jmin 40 · Jmax 120 · S1–S4 0 · H1–H4 1–4 · MTU 1280 · I1 DNS · Pad 16-128';
      const hdr = E(
        'div',
        {
          class: 'tachyon-wa-override-hdr tachyon-wa-override-hdr--awg',
          'data-wa-awg-hdr': sectionId,
        },
        [
          E('div', { class: 'tachyon-wa-override-hdr__top' }, [
            E(
              'span',
              { class: 'tachyon-wa-override-hdr__title' },
              _tr(
                'Переопределения обфускации AmneziaWG',
                'AmneziaWG Obfuscation Overrides',
              ),
            ),
            E(
              'span',
              {
                class: 'tachyon-wa-override-hdr__badge',
                'data-wa-hdr-badge': '1',
              },
              initProto === 'awg20' ? 'AmneziaWG 2.0' : 'AmneziaWG 3.1',
            ),
          ]),
          E(
            'div',
            { class: 'tachyon-wa-override-hdr__desc' },
            _tr(
              'Пустое поле использует пресет апстрима (отображается как плейсхолдер). Заполненное поле принудительно подставляется при сборке профиля и зондах WARP Auto.',
              'Empty fields inherit upstream presets (shown as placeholders). Populated fields forcefully override runtime config and WARP Auto probes.',
            ),
          ),
          E(
            'div',
            {
              class: 'tachyon-wa-override-hdr__defaults',
              'data-wa-hdr-defaults': '1',
            },
            initSummary,
          ),
        ],
      );
      if (typeof window !== 'undefined' && typeof setTimeout === 'function') {
        setTimeout(() => syncWarpAutoAdvancedTransportUi(sectionId), 0);
      }
      return hdr;
    };

    const registerWarpAutoAwgIntOption = (
      optName: string,
      title: string,
      desc: string,
      placeholder: string,
      min: number,
      max: number,
      protos: string[],
    ) => {
      const opt = section.taboption(
        'advanced',
        form.Value,
        optName,
        title,
        desc,
      );
      opt.modalonly = true;
      opt.optional = true;
      opt.rmempty = true;
      opt.retain = true;
      opt.placeholder = placeholder;
      addWarpAutoProtoDepends(opt, protos);
      opt.validate = (_sectionId: string, val: string) =>
        typeof main.validateWarpAutoOverrideInt !== 'function' ||
        main.validateWarpAutoOverrideInt(val, min, max)
          ? true
          : _tr(
              `Допустимо пустое поле (дефолт) или целое число от ${min} до ${max}`,
              `Must be empty (default) or an integer between ${min} and ${max}`,
            );
    };

    const registerWarpAutoAwgHOption = (
      optName: string,
      label: string,
      placeholder: string,
    ) => {
      const opt = section.taboption(
        'advanced',
        form.Value,
        optName,
        label,
        _tr(
          `Переопределение заголовка ${label}: ненулевое целое число или диапазон lo-hi (по умолчанию ${placeholder}).`,
          `${label} header override: non-zero integer or lo-hi range (default ${placeholder}).`,
        ),
      );
      opt.modalonly = true;
      opt.optional = true;
      opt.rmempty = true;
      opt.retain = true;
      opt.placeholder = placeholder;
      addWarpAutoProtoDepends(opt, warpAutoAwgBaseProtos);
      opt.validate = (_sectionId: string, val: string) =>
        typeof main.validateWarpAutoAwgHInput !== 'function' ||
        main.validateWarpAutoAwgHInput(val)
          ? true
          : _tr(
              'Оставьте пустым (дефолт) или укажите ненулевое число / диапазон (напр., 1 или 100-200)',
              'Leave empty (default) or enter a non-zero integer / range (e.g. 1 or 100-200)',
            );
    };

    const registerWarpAutoAwgCpsOption = (
      optName: string,
      title: string,
      desc: string,
      placeholder: string,
    ) => {
      const opt = section.taboption(
        'advanced',
        form.Value,
        optName,
        title,
        desc,
      );
      opt.modalonly = true;
      opt.optional = true;
      opt.rmempty = true;
      opt.retain = true;
      opt.placeholder = placeholder;
      addWarpAutoProtoDepends(opt, warpAutoAwg31Protos);
      opt.validate = (_sectionId: string, val: string) => {
        const s = String(val || '').trim();
        if (!s) return true;
        return s.length <= 2048 && !/[\r\n\0]/.test(s)
          ? true
          : _tr(
              'Максимум 2048 символов без управляющих переносов строк',
              'Maximum 2048 characters without control line breaks',
            );
      };
    };

    registerWarpAutoAwgIntOption(
      'warp_auto_awg_jc',
      _tr('Jc (кол-во мусорных пакетов)', 'Jc (Junk Packet Count)'),
      _tr(
        'Количество мусорных UDP-пакетов перед рукопожатием (AWG 3.1/Auto: 16, AWG 2.0: 4).',
        'Number of junk UDP packets sent before handshake (AWG 3.1/Auto: 16, AWG 2.0: 4).',
      ),
      warpAutoAwg31Def.jc,
      0,
      128,
      warpAutoAwgBaseProtos,
    );
    registerWarpAutoAwgIntOption(
      'warp_auto_awg_jmin',
      _tr('Jmin (мин. размер мусора)', 'Jmin (Min Junk Size)'),
      _tr(
        'Минимальный размер мусорного пакета в байтах (по умолчанию 40).',
        'Minimum junk packet size in bytes (default 40).',
      ),
      warpAutoAwg31Def.jmin,
      0,
      1280,
      warpAutoAwgBaseProtos,
    );
    registerWarpAutoAwgIntOption(
      'warp_auto_awg_jmax',
      _tr('Jmax (макс. размер мусора)', 'Jmax (Max Junk Size)'),
      _tr(
        'Максимальный размер мусорного пакета в байтах (AWG 3.1/Auto: 120, AWG 2.0: 70).',
        'Maximum junk packet size in bytes (AWG 3.1/Auto: 120, AWG 2.0: 70).',
      ),
      warpAutoAwg31Def.jmax,
      0,
      1280,
      warpAutoAwgBaseProtos,
    );
    registerWarpAutoAwgIntOption(
      'warp_auto_awg_s1',
      _tr('S1 (отступ Init)', 'S1 (Init Junk Prefix)'),
      _tr(
        'Случайный отступ в байтах перед пакетом Handshake Initiation (по умолчанию 0).',
        'Random junk padding bytes before Handshake Initiation (default 0).',
      ),
      warpAutoAwg31Def.s1,
      0,
      1132,
      warpAutoAwgBaseProtos,
    );
    registerWarpAutoAwgIntOption(
      'warp_auto_awg_s2',
      _tr('S2 (отступ Response)', 'S2 (Response Junk Prefix)'),
      _tr(
        'Случайный отступ в байтах перед пакетом Handshake Response (по умолчанию 0).',
        'Random junk padding bytes before Handshake Response (default 0).',
      ),
      warpAutoAwg31Def.s2,
      0,
      1188,
      warpAutoAwgBaseProtos,
    );
    registerWarpAutoAwgHOption('warp_auto_awg_h1', 'H1', warpAutoAwg31Def.h1);
    registerWarpAutoAwgHOption('warp_auto_awg_h2', 'H2', warpAutoAwg31Def.h2);
    registerWarpAutoAwgHOption('warp_auto_awg_h3', 'H3', warpAutoAwg31Def.h3);
    registerWarpAutoAwgHOption('warp_auto_awg_h4', 'H4', warpAutoAwg31Def.h4);
    registerWarpAutoAwgIntOption(
      'warp_auto_awg_mtu',
      _tr('MTU (туннельный MTU AWG)', 'MTU (AWG Tunnel MTU)'),
      _tr(
        'MTU туннеля для AmneziaWG (576–1500, апстрим-дефолт 1280).',
        'Tunnel MTU for AmneziaWG nodes (576–1500, upstream default 1280).',
      ),
      warpAutoAwg31Def.mtu,
      576,
      1500,
      warpAutoAwgBaseProtos,
    );

    // ── AWG 3.1 Extended Parameters ─────────────────────────────────────────
    registerWarpAutoAwgIntOption(
      'warp_auto_awg_s3',
      _tr('S3 (отступ Cookie · AWG 3.1)', 'S3 (Cookie Padding · AWG 3.1)'),
      _tr(
        'Дополнительный отступ перед пакетом Cookie Reply в AWG 3.1 (по умолчанию 0).',
        'Additional junk padding bytes before Cookie Reply in AWG 3.1 (default 0).',
      ),
      warpAutoAwg31Def.s3,
      0,
      1216,
      warpAutoAwg31Protos,
    );
    registerWarpAutoAwgIntOption(
      'warp_auto_awg_s4',
      _tr('S4 (отступ Data · AWG 3.1)', 'S4 (Data Padding · AWG 3.1)'),
      _tr(
        'Дополнительный отступ перед пакетом Transport Data в AWG 3.1 (по умолчанию 0).',
        'Additional junk padding bytes before Transport Data in AWG 3.1 (default 0).',
      ),
      warpAutoAwg31Def.s4,
      0,
      1248,
      warpAutoAwg31Protos,
    );
    registerWarpAutoAwgCpsOption(
      'warp_auto_awg_j1',
      _tr(
        'J1 (тег-цепочка обфускации · AWG 3.1)',
        'J1 (Obfuscation Chain · AWG 3.1)',
      ),
      _tr(
        'Опциональная CPS/random тег-цепочка J1 для AWG 3.1 (пусто = не отправляется).',
        'Optional AWG 3.1 J1 tag chain spec (empty = disabled).',
      ),
      '<r 16>',
    );
    registerWarpAutoAwgCpsOption(
      'warp_auto_awg_j2',
      _tr(
        'J2 (тег-цепочка обфускации · AWG 3.1)',
        'J2 (Obfuscation Chain · AWG 3.1)',
      ),
      _tr(
        'Опциональная CPS/random тег-цепочка J2 для AWG 3.1 (пусто = не отправляется).',
        'Optional AWG 3.1 J2 tag chain spec (empty = disabled).',
      ),
      '<c>',
    );
    registerWarpAutoAwgCpsOption(
      'warp_auto_awg_j3',
      _tr(
        'J3 (тег-цепочка обфускации · AWG 3.1)',
        'J3 (Obfuscation Chain · AWG 3.1)',
      ),
      _tr(
        'Опциональная CPS/random тег-цепочка J3 для AWG 3.1 (пусто = не отправляется).',
        'Optional AWG 3.1 J3 tag chain spec (empty = disabled).',
      ),
      '<t>',
    );
    registerWarpAutoAwgCpsOption(
      'warp_auto_awg_i1',
      _tr(
        'I1 (CPS-пакет имитации · AWG 3.1)',
        'I1 (CPS Mimicry Packet · AWG 3.1)',
      ),
      _tr(
        'Цепочка CPS-заголовка I1; пустое поле использует апстрим-пресет icloud.com DNS query.',
        'CPS signature chain I1; empty inherits upstream icloud.com DNS query preset.',
      ),
      warpAutoDefaultAwgI1,
    );
    registerWarpAutoAwgCpsOption(
      'warp_auto_awg_i2',
      _tr('I2 (CPS-пакет · AWG 3.1)', 'I2 (CPS Packet · AWG 3.1)'),
      _tr(
        'Опциональный дополнительный CPS-пакет I2 для AWG 3.1 (пусто = отключено).',
        'Optional secondary AWG 3.1 CPS packet I2 (empty = disabled).',
      ),
      '<r 32>',
    );
    registerWarpAutoAwgCpsOption(
      'warp_auto_awg_i3',
      _tr('I3 (CPS-пакет · AWG 3.1)', 'I3 (CPS Packet · AWG 3.1)'),
      _tr(
        'Опциональный CPS-пакет I3 для AWG 3.1 (пусто = отключено).',
        'Optional AWG 3.1 CPS packet I3 (empty = disabled).',
      ),
      '<b 0x...>',
    );
    registerWarpAutoAwgCpsOption(
      'warp_auto_awg_i4',
      _tr('I4 (CPS-пакет · AWG 3.1)', 'I4 (CPS Packet · AWG 3.1)'),
      _tr(
        'Опциональный CPS-пакет I4 для AWG 3.1 (пусто = отключено).',
        'Optional AWG 3.1 CPS packet I4 (empty = disabled).',
      ),
      '<c>',
    );
    registerWarpAutoAwgCpsOption(
      'warp_auto_awg_i5',
      _tr('I5 (CPS-пакет · AWG 3.1)', 'I5 (CPS Packet · AWG 3.1)'),
      _tr(
        'Опциональный CPS-пакет I5 для AWG 3.1 (пусто = отключено).',
        'Optional AWG 3.1 CPS packet I5 (empty = disabled).',
      ),
      '<t>',
    );

    o = section.taboption(
      'advanced',
      form.DynamicList,
      'warp_auto_custom_targets',
      _tr('Свои IP / CIDR / host:port', 'Custom Endpoint IPs / CIDRs'),
      _tr(
        'Дополнительные целевые IP, префиксы CIDR или пары IP:порт для проверки кандидатов.',
        'Additional candidate endpoint IPs, CIDRs, or IP:port pairs to probe.',
      ),
    );
    o.modalonly = true;
    o.placeholder = '188.114.96.0/24:2408';
    o.depends('source_type', 'warp_auto');
  }
  /* @tachyon-full-only:end */

  // Outbound Detour (Chain via another section)
  o = section.taboption(
    'advanced',
    form.Flag,
    'outbound_detour_enabled',
    _('Chain via Another Section (Detour)'),
    _(
      "Route this connection's upstream traffic through another routing Section.",
    ),
  );
  o.modalonly = true;
  o.default = '0';

  const sectionReferencesOutbound = (
    sec: Record<string, unknown>,
    outboundId: string,
  ): boolean => {
    if (!outboundId) return false;
    const direct = [sec['.name'], sec.outbound_source, sec.source_id];
    if (direct.some((v) => typeof v === 'string' && v.trim() === outboundId)) {
      return true;
    }
    const list = sec.outbound_sources;
    if (Array.isArray(list)) {
      return list.some((v) => typeof v === 'string' && v.trim() === outboundId);
    }
    if (typeof list === 'string') {
      return list
        .split(/[\s,]+/)
        .map((v) => v.trim())
        .includes(outboundId);
    }
    return false;
  };

  o = section.taboption(
    'advanced',
    form.ListValue,
    'outbound_detour_section',
    _('Detour Target Section'),
    _(
      'Select the routing Section through which this connection will establish its upstream tunnel.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.depends('outbound_detour_enabled', '1');
  o.load = function (sectionId) {
    this.keylist = [];
    this.vallist = [];
    this.value('', _('-- Select section --'));
    (uci.sections(UCI_PACKAGE, 'section') || []).forEach((s) => {
      const sid = s['.name'];
      if (sid && !sectionReferencesOutbound(s, sectionId)) {
        this.value(sid, s.label || s.name || sid);
      }
    });
    const current = uci.get(UCI_PACKAGE, sectionId, 'outbound_detour_section');
    if (
      typeof current === 'string' &&
      current &&
      !this.keylist.includes(current)
    ) {
      return '';
    }
    return current;
  };
  o.validate = function (sectionId, value) {
    const picked = typeof value === 'string' ? value.trim() : '';
    if (!picked) return true;
    const sec = (uci.sections(UCI_PACKAGE, 'section') || []).find(
      (s) => s['.name'] === picked,
    );
    if (sec && sectionReferencesOutbound(sec, sectionId)) {
      return _(
        'Cannot chain an outbound through a section that uses this outbound (detour cycle).',
      );
    }
    return true;
  };

  // Outbound Interface (bind_interface) — Issue #320
  o = section.taboption(
    'advanced',
    form.Value,
    'bind_interface',
    _('Outbound Interface (bind_interface)'),
    _(
      'Optional: bind this connection to a specific network interface (e.g. eth1, wan2, wg0). Leave empty for automatic routing.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = _('Automatic (default)');
  o.load = function (sectionId) {
    this.keylist = [];
    this.vallist = [];
    this.value('', _('Automatic (default)'));
    const seen = new Set<string>(['', 'lo', 'loopback']);
    (uci.sections('network', 'interface') || []).forEach((iface) => {
      const name = String(iface['.name'] || '').trim();
      const dev = String(iface.device || iface.ifname || '').trim();
      const candidate = dev && !dev.startsWith('@') ? dev : name;
      if (candidate && !seen.has(candidate)) {
        seen.add(candidate);
        const label =
          name && dev && name !== dev ? `${candidate} (${name})` : candidate;
        this.value(candidate, label);
      }
    });
    for (const preset of [
      'eth0',
      'eth1',
      'wan',
      'pppoe-wan',
      'wg0',
      'awg0',
      'tun0',
    ]) {
      if (!seen.has(preset)) {
        seen.add(preset);
        this.value(preset, preset);
      }
    }
    return uci.get(UCI_PACKAGE, sectionId, 'bind_interface') || '';
  };

  // Per-Server Outbound Interface Overrides — Issue #339
  o = section.taboption(
    'advanced',
    form.DynamicList,
    'server_interfaces',
    _('Per-Server Outbound Interface Overrides'),
    _(
      'Bind individual servers inside this subscription or share-link pool to specific network interfaces (format: ServerName=interface, e.g. NL-1=eth1 or DE=wg0). Overrides the default connection interface for matching nodes.',
    ),
  );
  o.modalonly = true;
  o.rmempty = true;
  o.placeholder = 'ServerName=eth1';
  o.depends('source_type', 'subscription');
  o.depends('source_type', 'proxy_links');
  o.load = function (sectionId) {
    this.keylist = [];
    this.vallist = [];
    const ifaces: string[] = [];
    const seenIfaces = new Set<string>(['', 'lo', 'loopback']);
    (uci.sections('network', 'interface') || []).forEach((iface) => {
      const name = String(iface['.name'] || '').trim();
      const dev = String(iface.device || iface.ifname || '').trim();
      const candidate = dev && !dev.startsWith('@') ? dev : name;
      if (candidate && !seenIfaces.has(candidate)) {
        seenIfaces.add(candidate);
        ifaces.push(candidate);
      }
    });
    for (const preset of ['eth0', 'eth1', 'wan', 'pppoe-wan', 'wg0', 'awg0']) {
      if (!seenIfaces.has(preset)) {
        seenIfaces.add(preset);
        ifaces.push(preset);
      }
    }
    const self = this;
    return loadGlobalPoolChoices()
      .then((pool) => {
        const servers = (pool && pool.servers) || [];
        const matched = servers.filter((srv) => {
          if (!srv || !srv.rawName) return false;
          const sids = srv.sourceIds;
          if (!sids) return true;
          if (sids instanceof Set) {
            return sids.size === 0 || sids.has(sectionId);
          }
          if (Array.isArray(sids)) {
            return sids.length === 0 || sids.includes(sectionId);
          }
          return true;
        });
        const listToUse = matched.length > 0 ? matched : servers.slice(0, 30);
        listToUse.slice(0, 40).forEach((srv) => {
          const sname = String(srv.rawName || '').trim();
          if (!sname) return;
          ifaces.slice(0, 6).forEach((ifc) => {
            const val = `${sname}=${ifc}`;
            self.value(val, `${sname} → ${ifc}`);
          });
        });
        return uci.get(UCI_PACKAGE, sectionId, 'server_interfaces') || [];
      })
      .catch(() => uci.get(UCI_PACKAGE, sectionId, 'server_interfaces') || []);
  };
  if (typeof main.attachSearchableMultiSelectToOption === 'function') {
    main.attachSearchableMultiSelectToOption(o, { allowCustom: true });
  }
}

export default baseclass.extend({
  configureOutboundsSection,
  createOutboundsContent,
});
