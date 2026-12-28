import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import { IconChevronDown, IconCopy, IconEdit, IconGlobe, IconShield, IconTrash, IconZap } from '../../components/Icons';
import { tr } from '../../i18n';
import { appStore } from '../../store/appStore';
import { showToast } from '../../store/toastStore';
import { asNumber, asString, prettyBytes } from '../dashboard/helpers';
import { entityId, entityLabel, makeId, parseStringList, refreshStoreSnapshot } from './types';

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

export async function execRouteSave(
  req: Promise<JsonRecord>,
  okMsg?: string,
  failMsg?: string,
): Promise<boolean> {
  try {
    const resp = await req;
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
  }
}

export const cloneRouteEntity = (
  rec: JsonRecord,
  prefix: string,
  save: (p: JsonRecord) => Promise<JsonRecord>,
  okMsg: string,
) => {
  const name = `${entityLabel(rec)} (${tr('копия', 'copy')})`;
  const copy: JsonRecord = { ...rec, id: makeId(prefix), label: name, name };
  delete copy['.name'];
  return execRouteSave(save(copy), okMsg);
};

export async function deleteRouteEntity(
  title: string,
  message: string,
  del: () => Promise<JsonRecord>,
  okMsg: string,
): Promise<boolean> {
  return (await confirmDialog({ title, message, danger: true, confirmLabel: tr('Удалить', 'Delete') }))
    ? execRouteSave(del(), okMsg)
    : false;
}

export function decodeSubHeaderValue(raw?: string | null): string {
  const s = typeof raw === 'string' ? raw.trim() : '';
  if (!s || !s.toLowerCase().startsWith('base64:')) return s;
  const enc = s.slice(7).trim();
  if (!enc) return s;
  try {
    let b64 = enc.replace(/-/g, '+').replace(/_/g, '/');
    const pad = b64.length % 4;
    if (pad === 1) return s;
    if (pad) b64 += '='.repeat(4 - pad);
    const bin = atob(b64);
    const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0));
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes).trim() || s;
  } catch {
    return s;
  }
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
  return { tag, protocol: m ? m[1].toUpperCase() : 'NODE', transport: '', country: '', link: raw };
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
    out.push({
      tag: asString(r.tag || r.name || r.label || r.server, `#${i + 1}`),
      protocol: asString(r.type || r.protocol, 'NODE').toUpperCase(),
      transport: asString(trRec?.type || r.network || r.transport).toUpperCase(),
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

export function matchGroupNodes(grp: JsonRecord, sources: JsonRecord[]): ParsedSourceNode[] {
  const refs = new Set([
    ...parseStringList(grp.source_refs),
    ...parseStringList(grp.primary_refs),
    ...parseStringList(grp.backup_refs),
  ]);
  const pool = refs.size > 0 ? sources.filter((s) => refs.has(entityId(s))) : sources;
  const inc = parseStringList(grp.include_country_flags).map((x) => x.toUpperCase());
  const exc = parseStringList(grp.exclude_country_flags).map((x) => x.toUpperCase());
  const protos = parseStringList(grp.include_protocols).map((x) => x.toUpperCase());
  const prefs = parseStringList(grp.include_prefixes).map((x) => x.toLowerCase());
  const rxRaw = asString(grp.include_name_regex).trim();
  let rx: RegExp | null = null;
  if (rxRaw) {
    try {
      rx = new RegExp(rxRaw, 'i');
    } catch {
      rx = null;
    }
  }
  const out: ParsedSourceNode[] = [];
  for (const s of pool) {
    for (const n of extractSourceNodes(s)) {
      const hay = `${n.tag} ${n.country}`.toUpperCase();
      if (inc.length && !inc.some((f) => n.country === f || hay.includes(f))) continue;
      if (exc.length && exc.some((f) => n.country === f || hay.includes(f))) continue;
      if (protos.length && !protos.includes(n.protocol)) continue;
      if (prefs.length && !prefs.some((p) => n.tag.toLowerCase().includes(p))) continue;
      if (rx && !rx.test(n.tag)) continue;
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
  const pairs: Array<[string, string]> = [
    [tr('Страны', 'Countries'), parseStringList(grp.include_country_flags).join(',')],
    [tr('Исключены', 'Excluded'), parseStringList(grp.exclude_country_flags).join(',')],
    [tr('Протоколы', 'Protocols'), parseStringList(grp.include_protocols).join(',')],
    [tr('Префиксы', 'Prefixes'), parseStringList(grp.include_prefixes).join(',')],
    ['Regex', asString(grp.include_name_regex).trim()],
  ];
  for (const [k, v] of pairs) if (v) parts.push(`${k}: ${v}`);
  return parts;
}

export function renderServiceGlyph(hint: string, size = 16): ComponentChildren {
  const k = hint.toLowerCase();
  if (k.includes('youtube') || k === 'yt') return <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor"><rect x="2" y="5" width="20" height="14" rx="4" /><polygon points="10,9 16,12 10,15" fill="var(--surface)" /></svg>;
  if (k.includes('discord')) return <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor"><path d="M5 6q7-2 14 0l2 10-4 2-1-2H8l-1 2-4-2zm4 5a1.5 1.5 0 100 3 1.5 1.5 0 000-3zm6 0a1.5 1.5 0 100 3 1.5 1.5 0 000-3z" /></svg>;
  if (k.includes('telegram') || k === 'tg' || k.includes('tele')) return <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor"><path d="M21 4 3 11l5 2 9-6-7 8 7 5z" /></svg>;
  return null;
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
    return <div class="ty-muted" style={{ fontSize: '13px', padding: '12px 0' }}>{emptyText}</div>;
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
