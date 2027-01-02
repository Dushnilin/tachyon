import type { ComponentChildren } from 'preact';
import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import { IconChevronDown, IconCopy, IconEdit, IconGlobe, IconQrCode, IconShield, IconSparkles, IconTrash, IconZap } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { renderServiceGlyph } from '../../helpers/brandGlyphs';
import { qrSvgDataUri } from '../../helpers/qr';
import { tr } from '../../i18n';
import { appStore } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { dismissToast, showToast } from '../../store/toastStore';
import { asNumber, asString, decodeSubHeaderValue, prettyBytes } from '../dashboard/helpers';
import { entityId, entityLabel, makeId, parseStringList, refreshStoreSnapshot } from './types';

export { decodeSubHeaderValue, renderServiceGlyph };

export function indexRefsByEntity(
  list: JsonRecord[],
  getRefs: (rec: JsonRecord) => string[],
): Map<string, string[]> {
  const map = new Map<string, string[]>();
  for (const item of list) {
    const label = entityLabel(item);
    for (const ref of getRefs(item)) {
      const arr = map.get(ref) ?? [];
      if (!arr.includes(label)) arr.push(label);
      map.set(ref, arr);
    }
  }
  return map;
}

export function pluralRu(n: number, one: string, few: string, many: string): string {
  const a = Math.abs(Math.trunc(n)) % 100;
  const r = a % 10;
  return a >= 11 && a <= 19 ? many : r === 1 ? one : r >= 2 && r <= 4 ? few : many;
}

const routeBusyKeys = new Set<string>();
let routePendingOps = 0;
const routeBusyListeners = new Set<() => void>();

function emitRouteBusy(): void {
  for (const fn of routeBusyListeners) fn();
}

export function useRouteActionBusy(): { pendingOps: number; isBusy: (key?: string) => boolean } {
  const [, setTick] = useState(0);
  useEffect(() => {
    const fn = () => setTick((t) => t + 1);
    routeBusyListeners.add(fn);
    return () => {
      routeBusyListeners.delete(fn);
    };
  }, []);
  return {
    pendingOps: routePendingOps,
    isBusy: (key?: string) => (key ? routeBusyKeys.has(key) : routePendingOps > 0),
  };
}

export function RouteBusyBar() {
  const { pendingOps } = useRouteActionBusy();
  if (pendingOps <= 0) return null;
  return <div class="ty-route-busy-bar" data-route-busy-bar role="progressbar" aria-busy="true" />;
}

export interface RouteSaveOpts {
  busyKey?: string;
  pendingMsg?: string;
}

export async function execRouteSave(
  req: Promise<JsonRecord> | (() => Promise<JsonRecord>),
  okMsg?: string,
  failMsg?: string,
  opts?: RouteSaveOpts,
): Promise<boolean> {
  const key = opts?.busyKey?.trim();
  if (key && routeBusyKeys.has(key)) return false;
  if (key) routeBusyKeys.add(key);
  routePendingOps += 1;
  emitRouteBusy();
  const pendingId = opts?.pendingMsg ? showToast(opts.pendingMsg, 'info', 0) : '';
  try {
    const resp = await (typeof req === 'function' ? req() : req);
    if (resp.ok === false) {
      showToast(asString(resp.error, failMsg ?? tr('Ошибка', 'Error')), 'error');
      return false;
    }
    if (okMsg) showToast(okMsg, 'success');
    await refreshStoreSnapshot();
    return true;
  } catch (err) {
    showToast(err instanceof Error ? err.message : String(err), 'error');
    return false;
  } finally {
    if (pendingId) dismissToast(pendingId);
    routePendingOps = Math.max(0, routePendingOps - 1);
    if (key) routeBusyKeys.delete(key);
    emitRouteBusy();
  }
}

export const cloneRouteEntity = (
  rec: JsonRecord,
  prefix: string,
  save: (p: JsonRecord) => Promise<JsonRecord>,
  okMsg: string,
  busyKey?: string,
) => {
  const title = `${entityLabel(rec)} (${tr('копия', 'copy')})`;
  const copy: JsonRecord = { ...rec, id: makeId(prefix) };
  delete copy['.name'];
  if (prefix === 'sec') {
    copy.label = title;
    delete copy.name;
  } else {
    copy.name = title;
    delete copy.label;
  }
  return execRouteSave(() => save(copy), okMsg, undefined, {
    busyKey: busyKey ?? entityId(rec),
    pendingMsg: tr('Клонирование…', 'Cloning…'),
  });
};

export async function deleteRouteEntity(
  title: string,
  message: string,
  del: () => Promise<JsonRecord>,
  okMsg: string,
  busyKey?: string,
): Promise<boolean> {
  return (await confirmDialog({ title, message, danger: true, confirmLabel: tr('Удалить', 'Delete') }))
    ? execRouteSave(() => del(), okMsg, undefined, {
        busyKey,
        pendingMsg: tr('Удаление…', 'Deleting…'),
      })
    : false;
}

const pad2 = (n: number) => (n < 10 ? `0${n}` : String(n));

function normSec(raw?: number | string | null): number | undefined {
  const n = Number(raw);
  if (raw == null || raw === '' || !Number.isFinite(n) || n <= 0) return undefined;
  return n > 1e12 ? Math.floor(n / 1000) : Math.floor(n);
}

export function formatLocalDateTimeWithTz(unix?: number | string | null): string | undefined {
  const sec = normSec(unix);
  if (sec === undefined) return undefined;
  const d = new Date(sec * 1000);
  if (Number.isNaN(d.getTime())) return undefined;
  const off = -d.getTimezoneOffset();
  const abs = Math.abs(off);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())} (UTC${off >= 0 ? '+' : '-'}${Math.floor(abs / 60)}${abs % 60 ? `:${pad2(abs % 60)}` : ''})`;
}

export function formatSubscriptionExpiryState(input: {
  expire?: number | string | null;
  updatedAt?: number | string | null;
  updateError?: string | null;
}): { text: string; isWarning: boolean; updatedAtText?: string } {
  const exp = normSec(input.expire);
  const updatedAtText = formatLocalDateTimeWithTz(input.updatedAt);
  if (String(input.updateError || '').trim()) return { text: tr('Не удалось обновить', 'Refresh failed'), isWarning: true, updatedAtText };
  if (exp === undefined) return { text: tr('Не передан провайдером', 'Not provided'), isWarning: false, updatedAtText };
  const expired = exp <= Math.floor(Date.now() / 1000);
  const fmt = formatLocalDateTimeWithTz(exp);
  const lbl = expired ? tr('Истекла', 'Expired') : tr('Истекает', 'Expires');
  return { text: fmt ? `${lbl}: ${fmt}` : lbl, isWarning: expired, updatedAtText };
}

export const shortenUrl = (raw: string, head = 34, tail = 12) => {
  const s = raw.trim();
  return s.length <= head + tail + 3 ? s : `${s.slice(0, head)}…${s.slice(-tail)}`;
};

const BALANCER_BADGES: Record<string, [string, string, string]> = {
  stability: ['STABILITY', 'БЕЗ ДЖИТТЕРА', 'EWMA + JITTER'],
  sticky: ['STICKY', 'ПРИВЯЗКА СЕССИЙ', 'HRW AFFINITY'],
  least_load: ['LEAST LOAD', 'ПО НАГРУЗКЕ', 'ACTIVE × RTT'],
  weighted: ['WEIGHTED', 'ВЗВЕШЕННЫЙ 1/RTT²', 'SMOOTH WRR'],
  passive: ['PASSIVE', 'АВТОКАРАНТИН', 'CIRCUIT BREAKER'],
  hedged: ['HEDGED', 'ПАРАЛЛЕЛЬНЫЙ РЕЗЕРВ', 'HAPPY EYEBALLS'],
  throughput: ['THROUGHPUT', 'ПО СКОРОСТИ', 'PEAK BANDWIDTH'],
  quota: ['QUOTA', 'ПО КВОТЕ ТРАФИКА', 'TRAFFIC CAP'],
  round_robin: ['ROUND-ROBIN', 'ПО КРУГУ', 'ROUND-ROBIN'],
  random: ['RANDOM', 'СЛУЧАЙНЫЙ ПУЛ', 'RANDOM POOL'],
  failover: ['FAILOVER', 'ДО ОТКАЗА', 'PIN UNTIL DOWN'],
};

export function formatBalancerModeBadge(btype: string, modeRaw?: string): string {
  if (btype === 'priority') return `PRIORITY • ${tr('КАСКАД', 'CASCADE')}`;
  const t = BALANCER_BADGES[String(modeRaw || 'least_test').trim().toLowerCase()];
  return t ? `${t[0]} • ${tr(t[1], t[2])}` : `URLTEST • ${tr('АВТОВЫБОР', 'FASTEST PING')}`;
}

export interface ParsedSourceNode {
  tag: string;
  protocol: string;
  transport: string;
  security: string;
  port: string;
  country: string;
  link: string;
}

function parseLinkNode(raw: string, idx: number): ParsedSourceNode {
  const m = raw.match(/^([a-z0-9+.-]+):\/\//i);
  const hash = raw.indexOf('#');
  let tag = `${tr('Узел', 'Node')} #${idx + 1}`;
  if (hash >= 0) {
    try {
      tag = decodeURIComponent(raw.slice(hash + 1)) || tag;
    } catch {
      tag = raw.slice(hash + 1) || tag;
    }
  }
  const hostPort = raw.match(/@[^/?#]+:(\d+)/) ?? raw.match(/:\/\/[^/?#]+:(\d+)/);
  const secMatch = raw.match(/[?&]security=([^&#]+)/i);
  const typeMatch = raw.match(/[?&]type=([^&#]+)/i);
  return {
    tag,
    protocol: m ? m[1].toUpperCase() : 'NODE',
    transport: typeMatch ? typeMatch[1].toUpperCase() : '',
    security: secMatch ? secMatch[1].toUpperCase() : '',
    port: hostPort ? hostPort[1] : '',
    country: '',
    link: raw,
  };
}

export function extractSourceNodes(src: JsonRecord): ParsedSourceNode[] {
  const cached = Array.isArray(src.cached_nodes) ? src.cached_nodes : [];
  const out: ParsedSourceNode[] = [];
  for (let i = 0; i < cached.length; i += 1) {
    const raw = cached[i];
    if (typeof raw === 'string') {
      out.push(parseLinkNode(raw, i));
      continue;
    }
    if (!raw || typeof raw !== 'object') continue;
    const r = raw as JsonRecord;
    const trRec = r.transport && typeof r.transport === 'object' ? (r.transport as JsonRecord) : null;
    const tlsRec = r.tls && typeof r.tls === 'object' ? (r.tls as JsonRecord) : null;
    const realityRec = tlsRec?.reality && typeof tlsRec.reality === 'object' ? (tlsRec.reality as JsonRecord) : null;
    const secVal = realityRec?.enabled
      ? 'REALITY'
      : tlsRec?.enabled
        ? 'TLS'
        : asString(r.security, '').toUpperCase();
    const portNum = asNumber(r.server_port ?? r.port, 0);
    out.push({
      tag: asString(r.tag || r.name || r.label || r.server, `#${i + 1}`),
      protocol: asString(r.type || r.protocol, 'NODE').toUpperCase(),
      transport: asString(trRec?.type || r.network || r.transport).toUpperCase(),
      security: secVal,
      port: portNum > 0 ? String(portNum) : '',
      country: asString(r.country || r.country_flag).toUpperCase(),
      link: asString(r.link || r.url || r.uri),
    });
  }
  if (out.length === 0) {
    return parseStringList(src.proxy_links).map(parseLinkNode);
  }
  return out;
}

export function formatSubTrafficSummary(src: JsonRecord): string | null {
  const info = src.sub_userinfo && typeof src.sub_userinfo === 'object' ? (src.sub_userinfo as JsonRecord) : src;
  const up = asNumber(info.upload ?? src.sub_upload, -1);
  const dn = asNumber(info.download ?? src.sub_download, -1);
  const tot = asNumber(info.total ?? src.sub_total, -1);
  if (up < 0 && dn < 0 && tot < 0) return null;
  const used = Math.max(0, up) + Math.max(0, dn);
  return `${prettyBytes(used)} / ${tot <= 0 ? tr('Безлимит (∞)', 'Unlimited (∞)') : prettyBytes(tot)}`;
}

function portMatchesGroupSpec(portStr: string, specs: string[]): boolean {
  const p = Number(portStr);
  if (!portStr || !Number.isFinite(p)) return false;
  return specs.some((spec) => {
    const s = spec.trim();
    const m = s.match(/^(\d+)\s*-\s*(\d+)$/);
    if (m) {
      const lo = Number(m[1]);
      const hi = Number(m[2]);
      return p >= Math.min(lo, hi) && p <= Math.max(lo, hi);
    }
    return Number(s) === p;
  });
}

function compileOptRegex(raw: string): RegExp | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  try {
    return new RegExp(trimmed, 'i');
  } catch {
    return null;
  }
}

function compileOptRegexList(values: string[]): RegExp[] {
  const out: RegExp[] = [];
  for (const raw of values) {
    const rx = compileOptRegex(raw);
    if (rx) out.push(rx);
  }
  return out;
}

export function matchGroupNodes(grp: JsonRecord, sources: JsonRecord[]): ParsedSourceNode[] {
  const refs = new Set([
    ...parseStringList(grp.source_refs),
    ...parseStringList(grp.primary_refs),
    ...parseStringList(grp.backup_refs),
  ]);
  const pool = refs.size > 0 ? sources.filter((s) => refs.has(entityId(s))) : sources;
  const fm = asString(grp.filter_mode, 'mixed').trim().toLowerCase() || 'mixed';
  const applyInc = fm === 'include' || fm === 'mixed';
  const applyExc = fm === 'exclude' || fm === 'mixed';

  const incCountries = Array.from(
    new Set([
      ...parseStringList(grp.include_country_flags),
      ...parseStringList(grp.include_countries),
    ]),
  ).map((x) => x.toUpperCase());
  const excCountries = Array.from(
    new Set([
      ...parseStringList(grp.exclude_country_flags),
      ...parseStringList(grp.exclude_countries),
    ]),
  ).map((x) => x.toUpperCase());
  const incSrv = new Set(parseStringList(grp.include_servers).map((x) => x.toLowerCase()));
  const excSrv = new Set(parseStringList(grp.exclude_servers).map((x) => x.toLowerCase()));
  const incProto = parseStringList(grp.include_protocols).map((x) => x.toUpperCase());
  const excProto = parseStringList(grp.exclude_protocols).map((x) => x.toUpperCase());
  const incTrans = parseStringList(grp.include_transports).map((x) => x.toUpperCase());
  const excTrans = parseStringList(grp.exclude_transports).map((x) => x.toUpperCase());
  const incSec = parseStringList(grp.include_security_types).map((x) => x.toUpperCase());
  const excSec = parseStringList(grp.exclude_security_types).map((x) => x.toUpperCase());
  const incPorts = parseStringList(grp.include_ports);
  const excPorts = parseStringList(grp.exclude_ports);
  const incPrefs = parseStringList(grp.include_prefixes).map((x) => x.toLowerCase());
  const excPrefs = parseStringList(grp.exclude_prefixes).map((x) => x.toLowerCase());
  const incRxList = compileOptRegexList([
    ...parseStringList(grp.include_regex),
    asString(grp.include_name_regex),
  ]);
  const excRxList = compileOptRegexList([
    ...parseStringList(grp.exclude_regex),
    asString(grp.exclude_name_regex),
  ]);

  const out: ParsedSourceNode[] = [];
  for (const s of pool) {
    const srcPfx = asString(s.node_prefix).trim().toLowerCase();
    for (const n of extractSourceNodes(s)) {
      if (fm !== 'disabled') {
        const hay = `${n.tag} ${n.country}`.toUpperCase();
        const tagLow = n.tag.toLowerCase();
        if (applyInc) {
          if (incSrv.size && !incSrv.has(tagLow)) continue;
          if (incCountries.length && !incCountries.some((f) => n.country === f || hay.includes(f))) continue;
          if (incProto.length && !incProto.includes(n.protocol)) continue;
          if (incTrans.length && (!n.transport || !incTrans.includes(n.transport))) continue;
          if (incSec.length && (!n.security || !incSec.includes(n.security))) continue;
          if (incPorts.length && !portMatchesGroupSpec(n.port, incPorts)) continue;
          if (incPrefs.length && !incPrefs.some((p) => tagLow.includes(p) || (srcPfx && srcPfx === p))) continue;
          if (incRxList.length > 0 && !incRxList.some((rx) => rx.test(n.tag))) continue;
        }
        if (applyExc) {
          if (excSrv.size && excSrv.has(tagLow)) continue;
          if (excCountries.length && excCountries.some((f) => n.country === f || hay.includes(f))) continue;
          if (excProto.length && excProto.includes(n.protocol)) continue;
          if (excTrans.length && n.transport && excTrans.includes(n.transport)) continue;
          if (excSec.length && n.security && excSec.includes(n.security)) continue;
          if (excPorts.length && portMatchesGroupSpec(n.port, excPorts)) continue;
          if (excPrefs.length && excPrefs.some((p) => tagLow.includes(p) || (srcPfx && srcPfx === p))) continue;
          if (excRxList.length > 0 && excRxList.some((rx) => rx.test(n.tag))) continue;
        }
      }
      out.push(n);
    }
  }
  return out;
}

export function summarizeOutboundGroup(grp: JsonRecord, sources: JsonRecord[]): string[] {
  const parts: string[] = [];
  const srcIds = parseStringList(grp.source_refs);
  if (srcIds.length) {
    const names = srcIds.map((id) => entityLabel(sources.find((s) => entityId(s) === id) ?? { id }));
    parts.push(`${tr('Источники', 'Sources')}: ${names.slice(0, 2).join(', ')}${names.length > 2 ? ` +${names.length - 2}` : ''}`);
  }
  const incCountries = Array.from(
    new Set([
      ...parseStringList(grp.include_country_flags),
      ...parseStringList(grp.include_countries),
    ]),
  );
  const excCountries = Array.from(
    new Set([
      ...parseStringList(grp.exclude_country_flags),
      ...parseStringList(grp.exclude_countries),
    ]),
  );
  const incRegex = Array.from(
    new Set([
      ...parseStringList(grp.include_regex),
      ...(asString(grp.include_name_regex).trim() ? [asString(grp.include_name_regex).trim()] : []),
    ]),
  );
  const excRegex = Array.from(
    new Set([
      ...parseStringList(grp.exclude_regex),
      ...(asString(grp.exclude_name_regex).trim() ? [asString(grp.exclude_name_regex).trim()] : []),
    ]),
  );
  const pairs: Array<[string, string]> = [
    [tr('Страны', 'Countries'), incCountries.join(',')],
    [tr('Искл. страны', 'Excl. countries'), excCountries.join(',')],
    [tr('Протоколы', 'Protocols'), parseStringList(grp.include_protocols).join(',')],
    [tr('Искл. протоколы', 'Excl. protocols'), parseStringList(grp.exclude_protocols).join(',')],
    [tr('Транспорты', 'Transports'), parseStringList(grp.include_transports).join(',')],
    [tr('Искл. транспорты', 'Excl. transports'), parseStringList(grp.exclude_transports).join(',')],
    [tr('Защита', 'Security'), parseStringList(grp.include_security_types).join(',')],
    [tr('Искл. защита', 'Excl. security'), parseStringList(grp.exclude_security_types).join(',')],
    [tr('Порты', 'Ports'), parseStringList(grp.include_ports).join(',')],
    [tr('Искл. порты', 'Excl. ports'), parseStringList(grp.exclude_ports).join(',')],
    [tr('Серверы', 'Servers'), parseStringList(grp.include_servers).join(',')],
    [tr('Искл. серверы', 'Excl. servers'), parseStringList(grp.exclude_servers).join(',')],
    [tr('Префиксы', 'Prefixes'), parseStringList(grp.include_prefixes).join(',')],
    [tr('Искл. префиксы', 'Excl. prefixes'), parseStringList(grp.exclude_prefixes).join(',')],
    ['Regex +', incRegex.join(' | ')],
    ['Regex -', excRegex.join(' | ')],
  ];
  for (const [k, v] of pairs) if (v) parts.push(`${k}: ${v}`);
  return parts;
}

export function renderActionGlyph(action: string, hint = '', size = 16): ComponentChildren {
  const svc = renderServiceGlyph(hint, size);
  if (svc) return svc;
  if (action === 'desync' || action === 'priority') return <IconShield size={size} />;
  const p =
    action === 'block'
      ? <><circle cx="12" cy="12" r="9" /><line x1="6" y1="6" x2="18" y2="18" /></>
      : action === 'direct' || action === 'bypass'
        ? <path d="M7 17 17 7M8 7h9v9" />
        : action === 'dns' || action === 'hosts'
          ? <><circle cx="12" cy="12" r="9" /><polygon points="16,8 14,14 8,16 10,10" /></>
          : null;
  if (p) return <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">{p}</svg>;
  return action === 'main' || action === 'urltest' || action === 'proxy' ? <IconZap size={size} /> : <IconGlobe size={size} />;
}

export function StudioNodeTable({
  nodes,
  copiedKey,
  onCopy,
  sort,
  onSort,
}: {
  nodes: Array<ParsedSourceNode & { origIdx: number }>;
  copiedKey?: string;
  onCopy?: (key: string, link: string) => void;
  sort?: { col: 'idx' | 'tag' | 'proto'; asc: boolean };
  onSort?: (col: 'idx' | 'tag' | 'proto') => void;
}) {
  const arrow = (col: 'idx' | 'tag' | 'proto') =>
    sort?.col === col ? (sort.asc ? ' ▲' : ' ▼') : '';
  const thProps = (col: 'idx' | 'tag' | 'proto') =>
    onSort ? { class: 'is-sortable', onClick: () => onSort(col) } : {};
  return (
    <div class="tachyon-studio-server-table-wrap">
      <table class="tachyon-studio-server-table">
        <thead>
          <tr>
            <th {...thProps('idx')}>#{arrow('idx')}</th>
            <th {...thProps('tag')}>{tr('Сервер', 'Server')}{arrow('tag')}</th>
            <th {...thProps('proto')}>{tr('Протокол', 'Protocol')}{arrow('proto')}</th>
            {onCopy && <th>{tr('Ссылка прокси', 'Proxy Link')}</th>}
          </tr>
        </thead>
        <tbody>
          {nodes.map((n) => {
            const k = `${n.origIdx}`;
            return (
              <tr key={k}>
                <td class="tabnum">{n.origIdx}</td>
                <td>{n.tag}</td>
                <td>
                  <span class="tachyon-studio-badge tachyon-studio-badge--proto">
                    {n.protocol}{n.transport ? ` • ${n.transport}` : ''}
                  </span>
                </td>
                {onCopy && (
                  <td>
                    {n.link ? (
                      <button type="button" class="tachyon-studio-action-btn" onClick={() => onCopy(k, n.link)}>
                        {copiedKey === k ? tr('Скопировано!', 'Copied!') : tr('Копировать ссылку', 'Copy link')}
                      </button>
                    ) : '—'}
                  </td>
                )}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

export function StudioOrderControls({
  id,
  index,
  total,
  onMove,
}: {
  id: string;
  index: number;
  total: number;
  onMove?: (dir: number) => void;
}) {
  return (
    <div class="tachyon-studio-card__order">
      <span class="tachyon-studio-card__priority-badge">⋮⋮ #{index + 1}</span>
      {onMove && (
        <>
          <button
            type="button"
            class="tachyon-studio-order-btn"
            aria-label={tr('Поднять выше', 'Move up')}
            data-move-up={id}
            disabled={index <= 0}
            onClick={(e) => {
              e.stopPropagation();
              onMove(-1);
            }}
          >↑</button>
          <button
            type="button"
            class="tachyon-studio-order-btn"
            aria-label={tr('Опустить ниже', 'Move down')}
            data-move-down={id}
            disabled={index >= total - 1}
            onClick={(e) => {
              e.stopPropagation();
              onMove(1);
            }}
          >↓</button>
        </>
      )}
    </div>
  );
}

export function StudioDeckBody<T>({
  items,
  isActive,
  bodyClass,
  emptyText,
  forcedTrayOpen,
  renderItem,
}: {
  items: T[];
  isActive: (item: T) => boolean;
  bodyClass: string;
  emptyText: string;
  forcedTrayOpen?: boolean;
  renderItem: (item: T, idx: number, len: number) => ComponentChildren;
}) {
  if (items.length === 0) {
    return (
      <div class="tachyon-studio-empty tachyon-studio-empty--compact">
        <div class="tachyon-studio-empty__title">{emptyText}</div>
      </div>
    );
  }
  const active = items.filter(isActive);
  const disabled = items.filter((x) => !isActive(x));
  return (
    <>
      {active.length > 0 && (
        <div class={bodyClass}>{active.map((x, i) => renderItem(x, i, active.length))}</div>
      )}
      <StudioDisabledTray count={disabled.length} forcedOpen={forcedTrayOpen || active.length === 0}>
        <div class={bodyClass}>{disabled.map((x, i) => renderItem(x, i, disabled.length))}</div>
      </StudioDisabledTray>
    </>
  );
}

export function StudioSectionChips({
  names,
  emptyLabel,
  target = 'section:sections',
  cls = 'tachyon-studio-chip--section',
}: {
  names: string[];
  emptyLabel?: string;
  target?: string;
  cls?: string;
}) {
  if (!names.length) {
    return emptyLabel ? <span class="tachyon-studio-chip tachyon-studio-chip--muted">{emptyLabel}</span> : null;
  }
  return (
    <>
      {names.map((n) => (
        <button key={n} type="button" class={`tachyon-studio-chip ${cls}`} onClick={() => appStore.setState({ activeNav: target })}>
          {n}
        </button>
      ))}
    </>
  );
}

export function StudioCardActions({
  editAttr,
  onClone,
  onEdit,
  onDelete,
  afterDelete,
  expanded,
  onToggleExpand,
}: {
  editAttr?: Record<string, string>;
  onClone?: () => void;
  onEdit: () => void;
  onDelete: () => void;
  afterDelete?: ComponentChildren;
  expanded?: boolean;
  onToggleExpand?: () => void;
}) {
  return (
    <>
      {onClone && (
        <button type="button" class="tachyon-studio-action-btn" onClick={onClone}>
          <IconCopy size={12} />
        </button>
      )}
      <button type="button" class="tachyon-studio-action-btn tachyon-studio-action-btn--primary" {...editAttr} onClick={onEdit}>
        <IconEdit size={12} />
        <span>{tr('Изменить', 'Edit')}</span>
      </button>
      <button type="button" class="tachyon-studio-action-btn tachyon-studio-action-btn--danger" aria-label={tr('Удалить', 'Delete')} onClick={onDelete}>
        <IconTrash size={13} />
      </button>
      {afterDelete}
      {onToggleExpand && (
        <button type="button" class="tachyon-studio-action-btn" aria-expanded={expanded} onClick={onToggleExpand}>
          <span style={{ display: 'inline-flex', transform: expanded ? 'rotate(180deg)' : 'none' }}><IconChevronDown size={13} /></span>
        </button>
      )}
    </>
  );
}

export function StudioDisabledTray({
  count,
  forcedOpen,
  children,
}: {
  count: number;
  forcedOpen?: boolean;
  children: ComponentChildren;
}) {
  const [open, setOpen] = useState(false);
  if (count <= 0) return null;
  const isOpen = Boolean(forcedOpen || open);
  return (
    <div class="tachyon-studio-disabled-tray" data-disabled-tray>
      <button type="button" class="tachyon-studio-disabled-tray__toggle" aria-expanded={isOpen} onClick={() => setOpen((p) => !p)}>
        <span class="ty-row" style={{ gap: '8px' }}>
          <span>{tr('Отключённые', 'Disabled')}</span>
          <span class="tachyon-studio-disabled-tray__count">{count}</span>
        </span>
        <span style={{ display: 'inline-flex', transform: isOpen ? 'rotate(180deg)' : 'none' }}><IconChevronDown size={14} /></span>
      </button>
      {isOpen && <div class="tachyon-studio-disabled-tray__body is-open">{children}</div>}
    </div>
  );
}

export function useSavedOrder<T>(storageKey: string, items: T[], getId: (item: T) => string) {
  const [orderIds, setOrderIds] = useState<string[]>(() => {
    try {
      const raw = typeof localStorage !== 'undefined' ? localStorage.getItem(storageKey) : null;
      const parsed = raw ? JSON.parse(raw) : [];
      return Array.isArray(parsed) ? parsed.map(String) : [];
    } catch {
      return [];
    }
  });
  const ordered = useMemo(() => {
    if (!orderIds.length) return items;
    const rank = (it: T) => {
      const idx = orderIds.indexOf(getId(it));
      return idx >= 0 ? idx : orderIds.length + items.indexOf(it);
    };
    return [...items].sort((a, b) => rank(a) - rank(b));
  }, [items, orderIds, getId]);
  const persist = (ids: string[]) => {
    setOrderIds(ids);
    try {
      if (typeof localStorage !== 'undefined') localStorage.setItem(storageKey, JSON.stringify(ids));
    } catch {
      // ignore storage errors
    }
  };
  const moveBy = (id: string, dir: number) => {
    const ids = ordered.map(getId);
    const from = ids.indexOf(id);
    const to = from + dir;
    if (from < 0 || to < 0 || to >= ids.length) return;
    [ids[from], ids[to]] = [ids[to], ids[from]];
    persist(ids);
  };
  const moveTo = (fromId: string, targetId: string) => {
    const ids = ordered.map(getId);
    const from = ids.indexOf(fromId);
    const to = ids.indexOf(targetId);
    if (!fromId || fromId === targetId || from < 0 || to < 0) return;
    ids.splice(to, 0, ids.splice(from, 1)[0]);
    persist(ids);
  };
  return { ordered, moveBy, moveTo };
}

export function openSetupWizard(initialDirection: 'inbound' | 'outbound', onApplied?: () => void): void {
  void import('../wizard/ConnectionWizardModal').then((m) => {
    m.openConnectionWizardModal({
      initialDirection,
      onApplied: onApplied ?? (() => void refreshStoreSnapshot()),
    });
  });
}

function TicketModal({ id }: { id: string }) {
  const [out, setOut] = useState('');
  const [inp, setInp] = useState('');
  const [info, setInfo] = useState(() => tr('Загрузка...', 'Loading...'));
  const [qr, setQr] = useState('');

  useEffect(() => {
    let ok = true;
    endpoints.diagnostics.ticketExport().then(
      (res) => {
        if (!ok) return;
        const val = String(res.ticket ?? res.code ?? '');
        if (!val) return setInfo(asString(res.error, tr('Ошибка', 'Error')));
        setOut(val);
        const c = (res.counts as JsonRecord | undefined) ?? {};
        setInfo(
          tr(
            `Подписки: ${asNumber(c.subscriptions, 0)}, узлы: ${asNumber(c.nodes, 0)}, списки: ${asNumber(c.trs_lists, 0)}`,
            `Subscriptions: ${asNumber(c.subscriptions, 0)}, nodes: ${asNumber(c.nodes, 0)}, lists: ${asNumber(c.trs_lists, 0)}`,
          ),
        );
        try {
          setQr(qrSvgDataUri(val));
        } catch {
          setQr('');
        }
      },
      (err) => ok && setInfo(err instanceof Error ? err.message : tr('Ошибка', 'Error')),
    );
    return () => { ok = false; };
  }, []);

  const doImport = async () => {
    const val = inp.trim();
    if (!val) return;
    try {
      const res = await endpoints.diagnostics.ticketImport({ ticket: val });
      if (res.ok === false) return showToast(asString(res.error, tr('Ошибка', 'Error')), 'error');
      showToast(tr('Готово', 'Done'), 'success');
      closeModal(id);
      await refreshStoreSnapshot().catch(() => null);
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка', 'Error'), 'error');
    }
  };

  return (
    <div class="tachyon-studio-create" data-transfer-ticket-modal>
      <div class="ty-muted" style={{ fontSize: '12px' }}>{info}</div>
      {qr && (
        <img
          src={qr}
          alt="QR"
          width={220}
          height={220}
          style={{ alignSelf: 'center', background: '#ffffff', padding: '8px', borderRadius: '8px' }}
        />
      )}
      <textarea class="ty-textarea mono" rows={3} readOnly value={out} />
      <button type="button" class="btn btn-sm" disabled={!out} onClick={() => { void navigator.clipboard?.writeText(out); showToast(tr('Скопировано', 'Copied'), 'success'); }}>
        {tr('Копировать', 'Copy')}
      </button>
      <textarea class="ty-textarea mono" rows={3} placeholder="tachyon://ticket/..." value={inp} onInput={(e) => setInp((e.currentTarget as HTMLTextAreaElement).value)} />
      <ModalActions>
        <button type="button" class="btn btn-primary" disabled={!inp.trim()} onClick={() => void doImport()}>{tr('Импорт', 'Import')}</button>
        <button type="button" class="btn" onClick={() => closeModal(id)}>{tr('Закрыть', 'Close')}</button>
      </ModalActions>
    </div>
  );
}

export function openTransferTicketModal(): void {
  const id = 'transfer-ticket-modal';
  openModal({
    id,
    title: tr('Билет переноса (QR / tachyon://)', 'Transfer Ticket (QR / tachyon://)'),
    size: 'md',
    content: <TicketModal id={id} />,
  });
}

export function StudioRouteActions({
  wizardAttr,
  ticketAttr,
}: {
  wizardAttr?: string;
  ticketAttr?: string;
}) {
  return (
    <>
      <button type="button" class="tachyon-studio-btn tachyon-studio-btn--ghost" data-sections-wizard-btn={wizardAttr} onClick={() => openSetupWizard('outbound')}>
        <IconSparkles size={14} />
        <span>{tr('Быстрый мастер настройки', 'Setup Wizard')}</span>
      </button>
      <button type="button" class="tachyon-studio-btn tachyon-studio-btn--ghost" data-transfer-ticket-btn={ticketAttr} onClick={openTransferTicketModal}>
        <IconQrCode size={14} />
        <span>{tr('Билет переноса (QR / tachyon://)', 'Transfer Ticket (QR / tachyon://)')}</span>
      </button>
    </>
  );
}
