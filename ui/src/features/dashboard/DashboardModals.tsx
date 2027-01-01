import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import {
  IconCopy,
  IconGlobe,
  IconRefresh,
  IconShield,
  IconTrash,
  IconUsers,
  IconWarning,
  IconZap,
} from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { appStore } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import {
  asString,
  buildDashboardSections,
  DEFAULT_SECTION_TYPE_FILTER,
  formatCompactCount,
  nodeLatencyTone,
  parseConnectionsSnapshot,
  prettyBytes,
  saveSectionTypeFilter,
  type AdblockPeriod,
  type AdblockStats,
  type AutoGroupInfo,
  type DashboardSectionItem,
  type DashboardSectionTypeFilter,
  type ServerInboundItem,
} from './helpers';
import {
  parseFailureReason,
  PRIORITY_PROBE_CONCURRENCY,
  probeWithConcurrency,
  resolvePriorityLevelBadge,
} from './priorityUtils';

interface SectionTypeDef {
  id: keyof DashboardSectionTypeFilter;
  titleRu: string;
  titleEn: string;
  descRu: string;
  descEn: string;
}

const SECTION_TYPE_DEFS: SectionTypeDef[] = [
  { id: 'proxy', titleRu: 'Прокси и туннели', titleEn: 'Proxy & Tunnels', descRu: 'Внешние серверы (VLESS, Trojan, SS, WG, Hysteria2).', descEn: 'External outbound proxies.' },
  { id: 'dpi', titleRu: 'Десинхронизация (Desync)', titleEn: 'Desync', descRu: 'Локальная фрагментация пакетов в Tachyon Core.', descEn: 'Native packet desync.' },
  { id: 'dns', titleRu: 'DNS-маршрутизация', titleEn: 'DNS Routing', descRu: 'Отдельные DoH/DoT/UDP резолверы.', descEn: 'Targeted DNS resolvers.' },
  { id: 'direct', titleRu: 'Прямой выход (WAN)', titleEn: 'Direct WAN', descRu: 'Трафик напрямую мимо прокси.', descEn: 'Direct traffic bypassing proxy.' },
  { id: 'block', titleRu: 'Блокировка (Reject)', titleEn: 'Block (Reject)', descRu: 'Отклонение совпадающего трафика.', descEn: 'Reject matching traffic.' },
];

function SectionTypesModal({
  initialFilter,
  onChange,
}: {
  initialFilter: DashboardSectionTypeFilter;
  onChange: (next: DashboardSectionTypeFilter) => void;
}) {
  const [filter, setFilter] = useState<DashboardSectionTypeFilter>(initialFilter);

  const toggle = (id: keyof DashboardSectionTypeFilter) => {
    const next = { ...filter, [id]: !filter[id] };
    setFilter(next);
    saveSectionTypeFilter(next);
    onChange(next);
  };

  return (
    <div class="ty-stack">
      <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
        {tr('Категории секций для отображения на дашборде.', 'Visible section categories.')}
      </p>

      <div class="tachyon-modal-list">
        {SECTION_TYPE_DEFS.map((def) => {
          const active = Boolean(filter[def.id]);
          return (
            <div key={def.id} class={`tachyon-section-type-card${active ? ' is-active' : ''}`}>
              <div class="tachyon-section-type-card__info">
                <span class="tachyon-section-icon is-proxy">
                  {def.id === 'dpi' ? (
                    <IconZap size={14} />
                  ) : def.id === 'dns' || def.id === 'direct' ? (
                    <IconGlobe size={14} />
                  ) : (
                    <IconShield size={14} />
                  )}
                </span>
                <div class="tachyon-section-type-card__text">
                  <div class="ty-row">
                    <strong>{tr(def.titleRu, def.titleEn)}</strong>
                    <span class={`badge ${active ? 'badge-ok' : 'badge-off'}`}>
                      {active ? tr('Включено', 'Enabled') : tr('Скрыто', 'Hidden')}
                    </span>
                  </div>
                  <div class="ty-muted ty-f12">
                    {tr(def.descRu, def.descEn)}
                  </div>
                </div>
              </div>
              <Switch checked={active} onChange={() => toggle(def.id)} />
            </div>
          );
        })}
      </div>

      <ModalActions>
        <button
          type="button"
          class="btn"
          onClick={() => {
            const def = { ...DEFAULT_SECTION_TYPE_FILTER };
            setFilter(def);
            saveSectionTypeFilter(def);
            onChange(def);
          }}
        >
          {tr('По умолчанию', 'Reset to Default')}
        </button>
        <button
          type="button"
          class="btn btn-primary"
          onClick={() => closeModal('section-types')}
        >
          {tr('Готово', 'Done')}
        </button>
      </ModalActions>
    </div>
  );
}

function parseIntervalSec(raw?: string, fallbackSec = 180): number {
  const s = (raw || '').trim().toLowerCase();
  if (!s) return fallbackSec;
  let total = 0;
  let matched = false;
  for (const m of s.matchAll(/(\d+)\s*(h|m|s)?/g)) {
    const val = Number(m[1]);
    if (!Number.isFinite(val) || val <= 0) continue;
    matched = true;
    const unit = m[2] || 's';
    total += unit === 'h' ? val * 3600 : unit === 'm' ? val * 60 : val;
  }
  return matched && total > 0 ? total : fallbackSec;
}

type ExtendedNodeTelemetry = NonNullable<AutoGroupInfo['telemetry']>[string] & {
  active_conns?: number;
  throughput_kib_s?: number;
  transferred_kib?: number;
};

const FULL_PROTOCOL_LABELS: Record<string, string> = {
  vless: 'VLESS',
  vmess: 'VMess',
  trojan: 'Trojan',
  shadowsocks: 'Shadowsocks',
  socks: 'SOCKS5',
  http: 'HTTP',
  mixed: 'Mixed (HTTP+SOCKS5)',
  hysteria2: 'Hysteria 2',
  tuic: 'TUIC v5',
  anytls: 'AnyTLS',
  naive: 'NaiveProxy',
  awg: 'AmneziaWG',
  tailscale: 'Tailscale',
  tewfai: 'TewFai',
  wdtt: 'CSQTT / WDTT',
  mieru: 'Mieru',
  trusttunnel: 'TrustTunnel',
  masque: 'MASQUE',
  openconnect: 'OpenConnect',
  fptn: 'FPTN',
  mtproto: 'MTProto',
  shadowtls: 'ShadowTLS',
};

const PREFIX_COLORS_STORAGE_KEY = 'tachyon_prefix_colors_v1';

const BASE_PREFIX_PALETTES: ReadonlyArray<{ nameRu: string; nameEn: string; bg: string; color: string; border: string }> = [
  { nameRu: 'Синий', nameEn: 'Blue', bg: '#2563eb', color: '#ffffff', border: '#3b82f6' },
  { nameRu: 'Зелёный', nameEn: 'Green', bg: '#16a34a', color: '#ffffff', border: '#22c55e' },
  { nameRu: 'Фиолетовый', nameEn: 'Purple', bg: '#9333ea', color: '#ffffff', border: '#a855f7' },
  { nameRu: 'Оранжевый', nameEn: 'Orange', bg: '#ea580c', color: '#ffffff', border: '#f97316' },
  { nameRu: 'Бирюзовый', nameEn: 'Cyan', bg: '#0891b2', color: '#ffffff', border: '#06b6d4' },
  { nameRu: 'Розовый', nameEn: 'Rose', bg: '#e11d48', color: '#ffffff', border: '#f43f5e' },
  { nameRu: 'Янтарный', nameEn: 'Amber', bg: '#d97706', color: '#ffffff', border: '#f59e0b' },
  { nameRu: 'Индиго', nameEn: 'Indigo', bg: '#4f46e5', color: '#ffffff', border: '#6366f1' },
  { nameRu: 'Тёмный', nameEn: 'Dark', bg: '#1e293b', color: '#f8fafc', border: '#475569' },
];

const BASE_TEXT_COLORS: ReadonlyArray<{ nameRu: string; nameEn: string; color: string }> = [
  { nameRu: 'Белый', nameEn: 'White', color: '#ffffff' },
  { nameRu: 'Светло-синий', nameEn: 'Light Blue', color: '#bfdbfe' },
  { nameRu: 'Светло-зелёный', nameEn: 'Light Green', color: '#bbf7d0' },
  { nameRu: 'Светло-жёлтый', nameEn: 'Light Yellow', color: '#fef08a' },
  { nameRu: 'Светло-розовый', nameEn: 'Light Pink', color: '#fbcfe8' },
  { nameRu: 'Тёмный', nameEn: 'Dark', color: '#0f172a' },
];

function getPrefixCustomColors(): Record<string, { bg?: string; color?: string; border?: string }> {
  try {
    if (typeof localStorage === 'undefined') return {};
    return JSON.parse(localStorage.getItem(PREFIX_COLORS_STORAGE_KEY) || '{}') as Record<
      string,
      { bg?: string; color?: string; border?: string }
    >;
  } catch {
    return {};
  }
}

function setPrefixCustomColor(prefix: string, style: { bg: string; color: string; border?: string } | null): void {
  try {
    if (typeof localStorage === 'undefined') return;
    const map = getPrefixCustomColors();
    if (!style) delete map[prefix];
    else map[prefix] = style;
    localStorage.setItem(PREFIX_COLORS_STORAGE_KEY, JSON.stringify(map));
  } catch {
    // ignore storage errors
  }
}

function resolvePrefixBadgeStyle(
  prefix: string,
  fallbackBg?: string,
  fallbackColor?: string,
): { bg: string; color: string; border: string } {
  const key = prefix.trim();
  const custom = getPrefixCustomColors()[key];
  let hash = 0;
  for (let i = 0; i < key.length; i++) hash = (hash * 31 + key.charCodeAt(i)) >>> 0;
  const base = BASE_PREFIX_PALETTES[hash % BASE_PREFIX_PALETTES.length];
  if (custom && (custom.bg || custom.color)) {
    return {
      bg: custom.bg || fallbackBg || base.bg,
      color: custom.color || fallbackColor || base.color,
      border: custom.border || custom.bg || fallbackBg || base.border,
    };
  }
  return {
    bg: fallbackBg || base.bg,
    color: fallbackColor || base.color,
    border: fallbackBg || base.border,
  };
}

function PrefixColorPickerBody({
  prefix,
  onSaved,
}: {
  prefix: string;
  onSaved?: () => void;
}) {
  const initial = resolvePrefixBadgeStyle(prefix);
  const [bg, setBg] = useState(initial.bg);
  const [color, setColor] = useState(initial.color);

  return (
    <div class="ty-stack" data-prefix-color-picker={prefix}>
      <div class="ty-row" style={{ gap: '10px', alignItems: 'center' }}>
        <span style={{ fontWeight: 500, fontSize: '12.5px' }}>{tr('Предпросмотр:', 'Preview:')}</span>
        <span
          class="tachyon-outbound-prefix-badge"
          style={{
            background: bg,
            color,
            border: `1px solid ${bg}`,
            padding: '3px 10px',
            fontWeight: 600,
          }}
        >
          {prefix}
        </span>
      </div>

      <div class="ty-stack" style={{ gap: '6px' }}>
        <span style={{ fontWeight: 500, fontSize: '12px' }}>{tr('Цвет фона:', 'Background color presets:')}</span>
        <div class="ty-row" style={{ flexWrap: 'wrap', gap: '6px' }}>
          {BASE_PREFIX_PALETTES.map((p) => (
            <button
              key={p.bg}
              type="button"
              class="btn btn-sm"
              style={{ background: p.bg, color: p.color, borderColor: p.border }}
              onClick={() => { setBg(p.bg); setColor(p.color); }}
            >
              {tr(p.nameRu, p.nameEn)}
            </button>
          ))}
        </div>
      </div>

      <div class="ty-stack" style={{ gap: '6px' }}>
        <span style={{ fontWeight: 500, fontSize: '12px' }}>{tr('Цвет текста:', 'Text color presets:')}</span>
        <div class="ty-row" style={{ flexWrap: 'wrap', gap: '6px' }}>
          {BASE_TEXT_COLORS.map((t) => (
            <button
              key={t.color}
              type="button"
              class="btn btn-sm"
              style={{ background: '#334155', color: t.color, borderColor: 'rgba(255,255,255,0.2)' }}
              onClick={() => setColor(t.color)}
            >
              {tr(t.nameRu, t.nameEn)}
            </button>
          ))}
        </div>
      </div>

      <div class="ty-row" style={{ gap: '16px', flexWrap: 'wrap' }}>
        <label class="ty-row" style={{ gap: '6px', fontSize: '12px' }}>
          <span>{tr('Фон:', 'Background:')}</span>
          <input type="color" value={bg} onInput={(ev) => setBg((ev.currentTarget as HTMLInputElement).value)} />
        </label>
        <label class="ty-row" style={{ gap: '6px', fontSize: '12px' }}>
          <span>{tr('Текст:', 'Text:')}</span>
          <input type="color" value={color} onInput={(ev) => setColor((ev.currentTarget as HTMLInputElement).value)} />
        </label>
      </div>

      <ModalActions>
        <button
          type="button"
          class="btn"
          style={{ marginRight: 'auto' }}
          onClick={() => {
            setPrefixCustomColor(prefix, null);
            onSaved?.();
            closeModal('prefix-color-picker');
          }}
        >
          {tr('Сбросить', 'Reset to default')}
        </button>
        <button type="button" class="btn" onClick={() => closeModal('prefix-color-picker')}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button
          type="button"
          class="btn btn-primary"
          onClick={() => {
            setPrefixCustomColor(prefix, { bg, color, border: bg });
            onSaved?.();
            closeModal('prefix-color-picker');
          }}
        >
          {tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openPrefixColorPickerModal(prefix: string, onSaved?: () => void): void {
  const key = prefix.trim();
  if (!key) return;
  openModal({
    id: 'prefix-color-picker',
    title: `${tr('Цвет префикса', 'Customize prefix color')}: ${key}`,
    size: 'md',
    content: <PrefixColorPickerBody prefix={key} onSaved={onSaved} />,
  });
}

function NodeDetailsModal({
  modalId,
  section,
  isPriority,
  autoGroup,
  onSelectNode,
  onTestLatency,
  onReturnToInspector,
}: {
  modalId: string;
  section: DashboardSectionItem;
  isPriority: boolean;
  autoGroup?: AutoGroupInfo;
  onSelectNode: (sectionId: string, tag: string) => Promise<void>;
  onTestLatency: (tag: string) => Promise<number>;
  onReturnToInspector?: () => void;
}) {
  const group = autoGroup ?? section.autoGroups.find((g) => g.kind === (isPriority ? 'priority' : 'urltest')) ?? section.autoGroups[0];
  const scopeMembers = (list: DashboardSectionItem['members'], g?: AutoGroupInfo) => {
    if (g && g.outbounds.length > 0) {
      const allow = new Set(g.outbounds);
      const scoped = list.filter((m) => allow.has(m.tag));
      if (scoped.length > 0) return scoped;
    }
    return list;
  };
  const [members, setMembers] = useState(() => scopeMembers(section.members, group));
  const [selectedTag, setSelectedTag] = useState(group?.activeTag || section.activeTag);
  const [selectionMode, setSelectionMode] = useState<'auto' | 'manual'>(group?.selectionMode ?? 'auto');
  const [busyTag, setBusyTag] = useState<string | null>(null);
  const [probing, setProbing] = useState(false);
  const [probeReasons, setProbeReasons] = useState<Map<string, string>>(() => new Map());
  const [refreshingSubs, setRefreshingSubs] = useState(false);
  const [sortBy, setSortBy] = useState<'default' | 'name' | 'protocol' | 'latency'>('default');
  const [sortDir, setSortDir] = useState<'asc' | 'desc'>('asc');
  const [nowSec, setNowSec] = useState(() => Math.floor(Date.now() / 1000));
  const [pinDomain, setPinDomain] = useState('');
  const [pinTag, setPinTag] = useState(section.activeTag || section.members[0]?.tag || '');
  /* @tachyon-full-only:start */
  const [tempTtlMins, setTempTtlMins] = useState('30');
  /* @tachyon-full-only:end */
  const [prefixBg, setPrefixBg] = useState(section.prefixBg || '#2563eb');
  const [prefixColor, setPrefixColor] = useState(section.prefixColor || '#ffffff');
  const [, setPrefixVersion] = useState(0);

  const activeRaw = (group?.activeCheckInterval || '').trim();
  const fullRaw = (group?.interval || '').trim();
  const activeSec = activeRaw ? parseIntervalSec(activeRaw, 0) : 0;
  const fullSec = fullRaw ? parseIntervalSec(fullRaw, 0) : 0;
  const hasActiveTarget = Boolean(group?.activeTag || selectedTag);
  const isActiveOnlyScope = activeSec > 0 && hasActiveTarget && (!fullSec || activeSec !== fullSec);
  const intervalRaw = isActiveOnlyScope
    ? activeRaw
    : activeRaw || fullRaw || (isPriority ? '15s' : '3m');
  const intervalSec = isActiveOnlyScope
    ? activeSec
    : parseIntervalSec(intervalRaw, isPriority ? 15 : 180);
  const liveScopeLabel = isActiveOnlyScope
    ? fullSec > activeSec && fullRaw
      ? tr(`активный узел; полный пул каждые ${fullRaw}`, `active node; full pool every ${fullRaw}`)
      : tr('активный узел', 'active node')
    : tr('весь пул', 'full pool');

  useEffect(() => {
    const id = window.setInterval(() => setNowSec(Math.floor(Date.now() / 1000)), 1000);
    return () => window.clearInterval(id);
  }, []);

  const countdownSec = useMemo(() => {
    if (!group?.updatedAt || group.updatedAt <= 0) return null;
    const elapsed = Math.max(0, nowSec - group.updatedAt);
    return Math.max(0, intervalSec - (elapsed % intervalSec));
  }, [group?.updatedAt, nowSec, intervalSec]);

  const getRawSection = (): JsonRecord | null => {
    const rawList = appStore.getState().store?.sections;
    return (Array.isArray(rawList) ? (rawList as JsonRecord[]) : []).find((s) => asString(s.id) === section.id) ?? null;
  };

  const runAction = async (fn: () => Promise<void>, okMsg: string) => {
    try {
      await fn();
      showToast(okMsg, 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка', 'Error'), 'error');
    }
  };

  const handleRefreshSubs = async () => {
    setRefreshingSubs(true);
    await runAction(async () => {
      await endpoints.sources.refresh({});
      const freshStore = await endpoints.store.get();
      appStore.setState({ store: freshStore });
      const rebuilt = buildDashboardSections(freshStore, null, parseConnectionsSnapshot(null, freshStore, {}), new Map(), new Map(), {}).find((s) => s.id === section.id);
      if (rebuilt) {
        const rebuiltGroup = group
          ? rebuilt.autoGroups.find((g) => g.groupTag === group.groupTag)
          : undefined;
        setMembers(rebuiltGroup ? scopeMembers(rebuilt.members, rebuiltGroup) : rebuilt.members);
      }
    }, tr('Подписки обновлены', 'Subscriptions refreshed'));
    setRefreshingSubs(false);
  };

  const handlePinDomain = () => {
    const dom = pinDomain.trim().toLowerCase();
    const target = (pinTag || selectedTag || members[0]?.tag || '').trim();
    const raw = getRawSection();
    if (!dom || !target || !raw) return;
    const rules = (Array.isArray(raw.server_domain_rules) ? raw.server_domain_rules : [])
      .map((x) => asString(x).trim())
      .filter(Boolean);
    const out: string[] = [];
    let found = false;
    for (const r of rules) {
      const i = r.indexOf('=');
      if (i < 0) continue;
      const t = r.slice(0, i).trim();
      const ds = r.slice(i + 1).split(/[,\s]+/).map((d) => d.trim()).filter((d) => d && d.toLowerCase() !== dom);
      if (t === target) {
        ds.push(dom);
        found = true;
      }
      if (ds.length > 0) out.push(`${t}=${ds.join(', ')}`);
    }
    if (!found) out.push(`${target}=${dom}`);
    void runAction(async () => {
      await endpoints.sections.save({ ...raw, server_domain_rules: out });
      appStore.setState({ store: await endpoints.store.get() });
      setPinDomain('');
    }, `${target}=${dom}`);
  };

  /* @tachyon-full-only:start */
  const handleTempOverride = (tag: string) => {
    const mins = Math.max(1, Math.min(1440, Number(tempTtlMins) || 30));
    void runAction(
      () =>
        endpoints.sections.setTempOverride({
          section_id: section.id,
          target_tag: tag,
          ttl_secs: mins * 60,
          reason: 'dashboard_inspector',
        }).then(() => undefined),
      `Override: ${mins}m`,
    );
  };
  /* @tachyon-full-only:end */

  const handleSaveBadgeColors = () => {
    const raw = getRawSection();
    if (!raw) return;
    void runAction(async () => {
      await endpoints.sections.save({ ...raw, prefix_bg: prefixBg, prefix_color: prefixColor });
      appStore.setState({ store: await endpoints.store.get() });
    }, tr('Цвет обновлён', 'Color updated'));
  };

  const handleCopyLink = async (tag: string) => {
    try {
      const res = await endpoints.core.proxiesLink({ name: tag });
      const link = asString(res.link ?? res.url ?? res.uri).trim();
      if (!link) throw new Error(tr('Ссылка не найдена', 'Link not found'));
      await navigator.clipboard.writeText(link);
      showToast(tr('Ссылка скопирована', 'Link copied'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Не удалось скопировать', 'Failed to copy'), 'error');
    }
  };

  const handleProbeSingle = async (tag: string) => {
    setBusyTag(tag);
    try {
      const delay = await onTestLatency(tag);
      setMembers((prev) => prev.map((m) => (m.tag === tag ? { ...m, latencyMs: delay > 0 ? delay : -1 } : m)));
      if (delay <= 0) {
        const reason = parseFailureReason(null, '');
        setProbeReasons((prev) => {
          const next = new Map(prev);
          if (reason) next.set(tag, reason);
          return next;
        });
      }
    } finally {
      setBusyTag(null);
    }
  };

  const handleProbeAll = async () => {
    setProbing(true);
    try {
      const results = await probeWithConcurrency(
        members,
        PRIORITY_PROBE_CONCURRENCY,
        async (m) => {
          try {
            const delay = await onTestLatency(m.tag);
            return { tag: m.tag, delay, reason: '' };
          } catch (err) {
            return {
              tag: m.tag,
              delay: -1,
              reason: parseFailureReason(null, err instanceof Error ? err.message : String(err)),
            };
          }
        },
      );
      const delayMap = new Map<string, number>();
      const reasonMap = new Map<string, string>();
      for (const r of results) {
        delayMap.set(r.tag, r.delay);
        if (r.reason) reasonMap.set(r.tag, r.reason);
      }
      setMembers((prev) =>
        prev.map((m) => {
          const d = delayMap.get(m.tag);
          return d !== undefined && d > 0 ? { ...m, latencyMs: d } : m;
        }),
      );
      if (reasonMap.size > 0) setProbeReasons(reasonMap);
    } finally {
      setProbing(false);
    }
  };

  const handleSelect = async (tag: string, nextMode: 'auto' | 'manual' = 'manual') => {
    setBusyTag(tag);
    try {
      await onSelectNode(section.id, tag);
      const effectiveTag =
        nextMode === 'auto' && group && tag === group.groupTag
          ? (group.activeTag && group.activeTag !== group.groupTag
              ? group.activeTag
              : group.outbounds[0] || tag)
          : tag;
      setSelectedTag(effectiveTag);
      setSelectionMode(nextMode);
      setMembers((prev) => prev.map((m) => ({ ...m, active: m.tag === effectiveTag })));
    } finally {
      setBusyTag(null);
    }
  };

  const toggleSort = (col: 'name' | 'protocol' | 'latency') => {
    if (sortBy === col) setSortDir((d) => (d === 'asc' ? 'desc' : 'asc'));
    else {
      setSortBy(col);
      setSortDir('asc');
    }
  };

  const sorted = useMemo(() => {
    const list = [...members];
    const dir = sortDir === 'asc' ? 1 : -1;
    if (sortBy === 'name') {
      return list.sort((a, b) => a.label.localeCompare(b.label) * dir);
    }
    if (sortBy === 'protocol') {
      return list.sort((a, b) => a.protocol.localeCompare(b.protocol) * dir);
    }
    if (sortBy === 'latency') {
      return list.sort((a, b) => {
        const la = a.latencyMs > 0 ? a.latencyMs : Number.MAX_SAFE_INTEGER;
        const lb = b.latencyMs > 0 ? b.latencyMs : Number.MAX_SAFE_INTEGER;
        return (la - lb) * dir;
      });
    }
    return isPriority
      ? list.sort((a, b) => (a.levelIndex ?? a.level ?? 0) - (b.levelIndex ?? b.level ?? 0))
      : list.sort((a, b) => {
          if (a.latencyMs > 0 && b.latencyMs > 0) return a.latencyMs - b.latencyMs;
          if (a.latencyMs > 0) return -1;
          if (b.latencyMs > 0) return 1;
          return a.label.localeCompare(b.label);
        });
  }, [members, sortBy, sortDir, isPriority]);

  const effectiveSelectedTag =
    group && selectedTag === group.groupTag
      ? (group.activeTag && group.activeTag !== group.groupTag
          ? group.activeTag
          : group.outbounds[0] || selectedTag)
      : selectedTag;
  const activeMember = members.find((m) => m.tag === effectiveSelectedTag);
  const arrow = (col: 'name' | 'protocol' | 'latency') => (sortBy === col ? (sortDir === 'asc' ? ' ▲' : ' ▼') : '');
  const algoLabel = isPriority
    ? tr('Приоритет (EWMA + Jitter + штраф)', 'Priority (EWMA + Jitter + penalty)')
    : tr('Минимальная задержка (URLTest)', 'Lowest latency (URLTest)');

  return (
    <div class="tachyon_dashboard-page__urltest-details ty-stack">
      <dl class="tachyon_dashboard-page__urltest-details__params">
        <div class="tachyon_dashboard-page__urltest-details__param">
          <dt>{tr('Выбран', 'Selected')}</dt>
          <dd class="tachyon_dashboard-page__urltest-details__selected-value ty-row ty-g6 ty-fw">
            <strong class="tachyon_dashboard-page__urltest-details__selected-name">{activeMember?.label || selectedTag || '—'}</strong>
            <span class={`badge ${selectionMode === 'auto' ? 'badge-ok' : 'badge-warn'}`}>
              {selectionMode === 'auto' ? tr('Авто', 'Auto') : tr('Вручную', 'Manual')}
            </span>
            {group?.fallbackActive && (
              <span
                class="badge badge-warn"
                title={tr(
                  'Ни один сервер не прошёл все URL проверки; выбран лучший частичный результат.',
                  'No server reached all health check URLs; fallback mode is active.',
                )}
              >
                <IconWarning size={10} /> Fallback ({group.passedUrls ?? 1}/{group.totalUrls ?? Math.max(2, group.testingUrls.length)} URL)
              </span>
            )}
          </dd>
        </div>
        <div class="tachyon_dashboard-page__urltest-details__param">
          <dt>{tr('Алгоритм', 'Algorithm')}</dt>
          <dd>{algoLabel}</dd>
        </div>
        {group?.url && (
          <div class="tachyon_dashboard-page__urltest-details__param">
            <dt>{tr('URL проверки', 'Health URL')}</dt>
            <dd class="tachyon_dashboard-page__urltest-details__url mono" style={{ fontSize: '11.5px', wordBreak: 'break-all' }}>{group.url}</dd>
          </div>
        )}
        {group && group.testingUrls.length > 0 && (
          <div class="tachyon_dashboard-page__urltest-details__param">
            <dt>{tr('Мульти-URL', 'Multi-URL')}</dt>
            <dd>
              {group.testingUrls.length} URL
              {group.multiUrlStrategy ? ` (${group.multiUrlStrategy})` : ''}
            </dd>
          </div>
        )}
        <div class="tachyon_dashboard-page__urltest-details__param">
          <dt>{tr('Живая проверка', 'Live check')}</dt>
          <dd class="tachyon_dashboard-page__urltest-details__live-check tabnum">
            <span>{`${tr('Каждые', 'Every')} ${intervalRaw} (${liveScopeLabel})`}</span>
            {countdownSec !== null ? (
              <span class="tachyon_dashboard-page__urltest-details__live-timer">
                {`${tr('через', 'in')} ${countdownSec}${tr('с', 's')}`}
              </span>
            ) : (
              <span class="ty-muted">{tr('по запросу', 'on demand')}</span>
            )}
          </dd>
        </div>
        <div class="tachyon_dashboard-page__urltest-details__param">
          <dt>{tr('Интервал проверки', 'Check interval')}</dt>
          <dd class="tabnum">{intervalRaw}</dd>
        </div>
        {!isPriority && group?.tolerance !== undefined && (
          <div class="tachyon_dashboard-page__urltest-details__param">
            <dt>{tr('Допуск', 'Tolerance')}</dt>
            <dd class="tabnum">{group.tolerance} ms</dd>
          </div>
        )}
        {!isPriority && group?.idleTimeout && (
          <div class="tachyon_dashboard-page__urltest-details__param">
            <dt>{tr('Таймаут простоя', 'Idle timeout')}</dt>
            <dd class="tabnum">{group.idleTimeout}</dd>
          </div>
        )}
        {isPriority && group?.checkTimeout && (
          <div class="tachyon_dashboard-page__urltest-details__param">
            <dt>{tr('Таймаут недоступности', 'Unavailability timeout')}</dt>
            <dd class="tabnum">{group.checkTimeout}</dd>
          </div>
        )}
        {isPriority && group?.recoveryCheckInterval && (
          <div class="tachyon_dashboard-page__urltest-details__param">
            <dt>{tr('Интервал проверки высших уровней', 'Higher-level check interval')}</dt>
            <dd class="tabnum">{group.recoveryCheckInterval}</dd>
          </div>
        )}
        {isPriority && (
          <div class="tachyon_dashboard-page__urltest-details__param">
            <dt>{tr('Выбирать самый быстрый узел', 'Select the fastest node')}</dt>
            <dd>{group?.pickFastest ? tr('Да', 'Yes') : tr('Нет', 'No')}</dd>
          </div>
        )}
        {isPriority && (
          <div class="tachyon_dashboard-page__urltest-details__param">
            <dt>{tr('Автовыбор самого быстрого узла уровня', 'Automatically select the fastest node in the current level')}</dt>
            <dd>{group?.switchToFasterSamePriority ? tr('Да', 'Yes') : tr('Нет', 'No')}</dd>
          </div>
        )}
        {isPriority && group?.switchToFasterSamePriority && group?.fastestCheckInterval && (
          <div class="tachyon_dashboard-page__urltest-details__param">
            <dt>{tr('Интервал поиска более быстрого сервера', 'Faster server search interval')}</dt>
            <dd class="tabnum">{group.fastestCheckInterval}</dd>
          </div>
        )}
        <div class="tachyon_dashboard-page__urltest-details__param">
          <dt>{tr('Прерывать соединения', 'Interrupt connections')}</dt>
          <dd>{group?.interruptExistConnections ? tr('Да', 'Yes') : tr('Нет', 'No')}</dd>
        </div>
      </dl>

      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
        <span class="ty-muted ty-f12">
          {tr(`Лимит параллельных проб: ${PRIORITY_PROBE_CONCURRENCY}`, `Probe concurrency cap: ${PRIORITY_PROBE_CONCURRENCY}`)}
        </span>
        <div class="ty-row ty-g6 ty-fw">
          <button type="button" class="btn btn-sm" disabled={refreshingSubs} onClick={() => void handleRefreshSubs()}>
            <IconRefresh size={13} className={refreshingSubs ? 'ty-spin' : undefined} />
            <span>{tr('Обновить подписки', 'Refresh subs')}</span>
          </button>
          <button type="button" class="btn btn-sm" disabled={probing} onClick={() => void handleProbeAll()}>
            <IconRefresh size={13} className={probing ? 'ty-spin' : undefined} />
            <span>{probing ? tr('Проверка...', 'Testing...') : tr('Проверить задержку', 'Test latency')}</span>
          </button>
        </div>
      </div>

      {sorted.length === 0 ? (
        <div class="ty-muted ty-f125">
          {tr('Нет узлов в секции.', 'No nodes in section.')}
        </div>
      ) : (
        <div class="table-wrap">
          <table class="ty-table tachyon_node-details-table">
            <colgroup>
              {isPriority && <col style={{ width: '52px' }} />}
              <col />
              <col style={{ width: '104px' }} />
              <col style={{ width: '84px' }} />
              <col style={{ width: '136px' }} />
            </colgroup>
            <thead>
              <tr>
                {isPriority && <th>{tr('Уровень', 'Level')}</th>}
                <th class="ty-ptr" onClick={() => toggleSort('name')}>
                  {tr('Сервер', 'Server')}
                  {arrow('name')}
                </th>
                <th class="ty-ptr" onClick={() => toggleSort('protocol')}>
                  {tr('Протокол', 'Protocol')}
                  {arrow('protocol')}
                </th>
                <th class="ty-ptr" onClick={() => toggleSort('latency')}>
                  {tr('Задержка', 'Latency')}
                  {arrow('latency')}
                </th>
                <th />
              </tr>
            </thead>
            <tbody>
              {sorted.map((member, idx) => {
                const isActive = member.tag === effectiveSelectedTag;
                const tone = nodeLatencyTone(member.latencyMs);
                const matchedLevelIdx =
                  group?.levels && group.levels.length > 0
                    ? group.levels.findIndex((lvl) => lvl.outbounds.includes(member.tag))
                    : -1;
                const matchedLevel = matchedLevelIdx >= 0 ? group!.levels[matchedLevelIdx] : undefined;
                const resolvedLevelName = matchedLevel?.displayName || member.levelName || '';
                const resolvedLevelIndex =
                  matchedLevelIdx >= 0
                    ? matchedLevelIdx
                    : member.levelIndex !== undefined
                      ? member.levelIndex
                      : member.level !== undefined
                        ? Math.max(0, member.level - 1)
                        : idx;
                const levelBadge = isPriority
                  ? resolvePriorityLevelBadge(
                      {
                        levelName: resolvedLevelName,
                        levelIndex: resolvedLevelIndex,
                        displayName: member.label,
                      },
                      member.label,
                    )
                  : '';
                const tel = group?.telemetry?.[member.tag] as ExtendedNodeTelemetry | undefined;
                const prefixStyle = member.prefix
                  ? resolvePrefixBadgeStyle(member.prefix, member.prefixBg, member.prefixColor)
                  : null;
                const urlBreakdown = group?.urlDelays
                  ? Object.entries(group.urlDelays)
                      .map(([url, map]) => {
                        const ms = map[member.tag];
                        return ms !== undefined ? `${url.replace(/^https?:\/\//, '').split('/')[0]}: ${ms > 0 ? `${ms}ms` : 'ERR'}` : null;
                      })
                      .filter(Boolean)
                  : [];
                const reason = probeReasons.get(member.tag) || tel?.last_error || '';

                return (
                  <tr
                    key={member.tag}
                    class={isActive ? 'tachyon_dashboard-page__outbound-grid__item--selected' : undefined}
                  >
                    {isPriority && (
                      <td>
                        <span class="badge badge-proto tabnum">
                          {levelBadge || `[#${resolvedLevelIndex + 1}]`}
                        </span>
                      </td>
                    )}
                    <td>
                      <div class="ty-stack" style={{ gap: '2px' }}>
                        <div class="ty-row ty-g6 ty-fw">
                          <span style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', minWidth: 0, maxWidth: '100%' }}>
                            <span class={`tachyon-status-dot ${isActive ? 'is-ok' : ''}`} style={{ flexShrink: 0 }} />
                            <strong style={{ minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{member.label}</strong>
                          </span>
                          {member.prefix && prefixStyle && (
                            <button
                              type="button"
                              class="tachyon-outbound-prefix-badge tachyon_dashboard-page__outbound-grid__item__prefix-badge"
                              data-node-prefix-badge={member.prefix}
                              style={{
                                background: prefixStyle.bg,
                                color: prefixStyle.color,
                                border: `1px solid ${prefixStyle.border}`,
                                cursor: 'pointer',
                                fontWeight: 600,
                              }}
                              title={tr('Нажмите для настройки цветов префикса', 'Click to customize prefix colors')}
                              onClick={(ev) => {
                                ev.stopPropagation();
                                openPrefixColorPickerModal(member.prefix!, () =>
                                  setPrefixVersion((v) => v + 1),
                                );
                              }}
                            >
                              {member.prefix}
                            </button>
                          )}
                          {tel?.quarantined && (
                            <span class="badge badge-danger tabnum">
                              {tr('Карантин', 'Quarantine')} {tel.quarantine_rem_s ?? 0}{tr('с', 's')}
                            </span>
                          )}
                        </div>
                        {(tel?.ewma_rtt_ms || tel?.jitter_ms || tel?.loss_penalty || tel?.penalty_ms || tel?.active_conns || tel?.throughput_kib_s || tel?.transferred_kib || urlBreakdown.length > 0 || reason) && (
                          <div class="ty-row" style={{ gap: '4px', flexWrap: 'wrap', fontSize: '10.5px' }}>
                            {tel?.ewma_rtt_ms && <span class="badge badge-off tabnum">EWMA {tel.ewma_rtt_ms}ms</span>}
                            {tel?.jitter_ms && <span class="badge badge-off tabnum">{tr('Джиттер', 'Jitter')} ±{tel.jitter_ms}{tr('мс', 'ms')}</span>}
                            {(tel?.loss_penalty || tel?.penalty_ms) && (
                              <span class="badge badge-warn tabnum">
                                {tr('Штраф', 'Penalty')} {tel.loss_penalty ?? tel.penalty_ms}
                              </span>
                            )}
                            {Boolean(tel?.active_conns) && (
                              <span class="badge badge-off tabnum">
                                {tel!.active_conns} {tr('соед.', 'conn.')}
                              </span>
                            )}
                            {Boolean(tel?.throughput_kib_s) && (
                              <span class="badge badge-off tabnum">
                                {tel!.throughput_kib_s} KiB/s
                              </span>
                            )}
                            {Boolean(tel?.transferred_kib) && (
                              <span class="badge badge-off tabnum">
                                {(tel!.transferred_kib! / 1024).toFixed(1)} MiB
                              </span>
                            )}
                            {urlBreakdown.map((u) => (
                              <span key={u} class="badge badge-off mono tabnum">{u}</span>
                            ))}
                            {reason && <span class="badge badge-danger">{reason}</span>}
                          </div>
                        )}
                      </div>
                    </td>
                    <td>
                      <span class="badge badge-proto">
                        {[member.protocol, member.transport].filter(Boolean).join(' ')}
                      </span>
                    </td>
                    <td>
                      <button
                        type="button"
                        class={`tachyon-outbound-latency tachyon-outbound-latency--${tone}`}
                        onClick={() => void handleProbeSingle(member.tag)}
                      >
                        {member.latencyMs > 0 ? `${member.latencyMs} ms` : member.latencyMs < 0 ? 'ERR' : '—'}
                      </button>
                    </td>
                    <td class="ty-tr">
                      <div class="ty-row" style={{ justifyContent: 'flex-end', gap: '4px' }}>
                        <button
                          type="button"
                          class={`btn btn-sm${isActive ? ' btn-primary' : ''}`}
                          disabled={isActive || busyTag === member.tag}
                          onClick={() => void handleSelect(member.tag, 'manual')}
                        >
                          {isActive
                            ? tr('Активен', 'Active')
                            : busyTag === member.tag
                              ? '...'
                              : tr('Выбрать', 'Select')}
                        </button>
                        <button
                          type="button"
                          class="btn btn-sm btn-icon"
                          title={tr('Копировать ссылку', 'Copy link')}
                          onClick={() => void handleCopyLink(member.tag)}
                        >
                          <IconCopy size={12} />
                        </button>
                        {/* @tachyon-full-only:start */}
                        <button
                          type="button"
                          class="btn btn-sm"
                          data-temp-override-btn={member.tag}
                          title={tr('Временное переопределение', 'Temporary override')}
                          onClick={() => void handleTempOverride(member.tag)}
                        >
                          {tempTtlMins}m
                        </button>
                        {/* @tachyon-full-only:end */}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      <div class="tachyon-inspector-tools">
        <div class="ty-row ty-g6 ty-fw">
          <input
            class="ty-input mono"
            style={{ flex: '1 1 160px', minHeight: '30px' }}
            placeholder="example.com"
            value={pinDomain}
            onInput={(ev) => setPinDomain((ev.currentTarget as HTMLInputElement).value)}
          />
          <select class="ty-select" style={{ width: 'auto', minHeight: '30px' }} value={pinTag} onChange={(ev) => setPinTag((ev.currentTarget as HTMLSelectElement).value)}>
            {sorted.map((m) => <option key={m.tag} value={m.tag}>{m.label}</option>)}
          </select>
          <button type="button" class="btn btn-sm" disabled={!pinDomain.trim() || !pinTag} onClick={() => void handlePinDomain()}>
            {tr('Закрепить', 'Pin')}
          </button>
        </div>
        <div class="ty-row" style={{ justifyContent: 'space-between', gap: '8px', flexWrap: 'wrap' }}>
          {/* @tachyon-full-only:start */}
          <label class="ty-row ty-g6 ty-f12">
            <span class="ty-muted">TTL (m):</span>
            <input type="number" class="ty-input tabnum" style={{ width: '64px', minHeight: '28px' }} min={1} max={1440} value={tempTtlMins} onInput={(ev) => setTempTtlMins((ev.currentTarget as HTMLInputElement).value)} />
          </label>
          {/* @tachyon-full-only:end */}
          <div class="ty-row ty-g6 ty-f12">
            <input type="color" value={prefixBg} onInput={(ev) => setPrefixBg((ev.currentTarget as HTMLInputElement).value)} />
            <input type="color" value={prefixColor} onInput={(ev) => setPrefixColor((ev.currentTarget as HTMLInputElement).value)} />
            <button type="button" class="btn btn-sm" onClick={() => void handleSaveBadgeColors()}>{tr('Цвет', 'Color')}</button>
          </div>
        </div>
      </div>

      <ModalActions>
        {selectionMode === 'manual' && group?.groupTag && (
          <button
            type="button"
            class="btn btn-primary"
            onClick={() => void handleSelect(group.groupTag, 'auto')}
          >
            {tr('Перейти на автовыбор', 'Switch to auto')}
          </button>
        )}
        <button
          type="button"
          class="btn"
          onClick={() => {
            closeModal(modalId);
            onReturnToInspector?.();
          }}
        >
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

/* @tachyon-full-only:start */
function AdguardJournalModal({
  stats,
  period,
  onCleared,
}: {
  stats: AdblockStats;
  period: AdblockPeriod;
  onCleared: () => void;
}) {
  const [clearing, setClearing] = useState(false);
  const [excluding, setExcluding] = useState<string | null>(null);
  const [excluded, setExcluded] = useState<Record<string, true>>({});

  const handleClear = async () => {
    setClearing(true);
    try {
      await endpoints.dns.clearBlockStats();
      showToast(tr('Журнал блокировок очищен', 'Block log cleared'), 'success');
      onCleared();
      closeModal('adguard-journal');
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось очистить журнал', 'Failed to clear log'),
        'error',
      );
    } finally {
      setClearing(false);
    }
  };

  const handleExclude = async (rawDomain: string) => {
    const dom = rawDomain.trim().replace(/^\.+|\.+$/g, '').toLowerCase();
    if (!dom || excluding) return;
    setExcluding(dom);
    try {
      await endpoints.dns.excludeDomain(dom);
      setExcluded((prev) => ({ ...prev, [dom]: true }));
      showToast(tr(`Домен ${dom} добавлен в исключения`, `Excluded ${dom}`), 'success');
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось исключить домен', 'Failed to exclude domain'),
        'error',
      );
    } finally {
      setExcluding(null);
    }
  };

  const renderExcludeBtn = (rawDomain: string) => {
    const dom = rawDomain.trim().replace(/^\.+|\.+$/g, '').toLowerCase();
    if (!dom || !dom.includes('.')) return null;
    const isDone = Boolean(excluded[dom]);
    const isBusy = excluding === dom;
    return (
      <button
        type="button"
        class={`btn btn-sm${isDone ? ' btn-primary' : ''}`}
        disabled={isDone || Boolean(excluding)}
        onClick={() => void handleExclude(dom)}
      >
        {isDone ? tr('Исключён', 'Excluded') : isBusy ? '…' : tr('Исключить', 'Allow')}
      </button>
    );
  };

  return (
    <div class="ty-stack">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
        <span class="badge badge-proto tabnum">
          {tr('Период', 'Period')}: {period} • {formatCompactCount(stats.total_blocked)}{' '}
          {tr('событий', 'events')}
        </span>
        <button
          type="button"
          class="btn btn-sm btn-danger"
          disabled={clearing || stats.disabled}
          onClick={() => void handleClear()}
        >
          <IconTrash size={13} />
          <span>{clearing ? tr('Очистка...', 'Clearing...') : tr('Очистить журнал', 'Clear log')}</span>
        </button>
      </div>

      {stats.top_domains.length > 0 && (
        <div class="ty-stack ty-g6">
          <div class="card-title" style={{ marginBottom: 0 }}>
            {tr('Топ заблокированных доменов', 'Top blocked domains')}
          </div>
          <div class="table-wrap">
            <table class="ty-table">
              <thead>
                <tr>
                  <th>{tr('Домен', 'Domain')}</th>
                  <th>{tr('Источник', 'Source')}</th>
                  <th class="ty-tr">{tr('Кол-во', 'Count')}</th>
                  <th class="ty-tr">{tr('Действие', 'Action')}</th>
                </tr>
              </thead>
              <tbody>
                {stats.top_domains.slice(0, 10).map((d) => (
                  <tr key={d.domain}>
                    <td class="mono">{d.domain}</td>
                    <td>{d.list_source || '—'}</td>
                    <td class="tabnum ty-tr">
                      {formatCompactCount(d.count)}
                    </td>
                    <td style={{ textAlign: 'right', whiteSpace: 'nowrap' }}>
                      {renderExcludeBtn(d.domain)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}

      <div class="ty-stack ty-g6">
        <div class="card-title" style={{ marginBottom: 0 }}>
          {tr('Последние события', 'Recent events')}
        </div>
        {stats.recent_events.length === 0 ? (
          <div class="ty-muted ty-f125">
            {tr('Нет записей за выбранный период.', 'No log entries for this period.')}
          </div>
        ) : (
          <div class="table-wrap">
            <table class="ty-table">
              <thead>
                <tr>
                  <th>{tr('Клиент', 'Client')}</th>
                  <th>{tr('Домен', 'Domain')}</th>
                  <th>{tr('Правило', 'Rule')}</th>
                  <th class="ty-tr">{tr('Действие', 'Action')}</th>
                </tr>
              </thead>
              <tbody>
                {stats.recent_events.slice(0, 20).map((ev, idx) => (
                  <tr key={`${ev.domain}-${idx}`}>
                    <td>{ev.client_name || ev.client_ip}</td>
                    <td class="mono">{ev.domain}</td>
                    <td class="mono ty-muted">{ev.matched_rule || ev.list_source || '—'}</td>
                    <td style={{ textAlign: 'right', whiteSpace: 'nowrap' }}>
                      {renderExcludeBtn(ev.domain)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal('adguard-journal')}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}
/* @tachyon-full-only:end */

/* @tachyon-full-only:start */
export function openInboundClientsModal(server: ServerInboundItem, isRunning: boolean): void {
  const isListening = server.enabled && isRunning && !server.error;
  const clients = server.stats.clients ?? [];
  const protocolFull =
    (server as ServerInboundItem & { protocolFull?: string }).protocolFull ||
    FULL_PROTOCOL_LABELS[server.protocol] ||
    server.protocolShort;
  const portTitle = isListening
    ? tr(
        `Порт ${server.port} доступен (прослушивается)`,
        `Port ${server.port} is active and listening`,
      )
    : tr(`Порт ${server.port} недоступен`, `Port ${server.port} is unavailable`);

  openModal({
    id: 'dashboard-inbound-clients',
    title: `${tr('Клиенты сервера', 'Server Clients')}: ${server.label} (${protocolFull}${server.security ? ' • ' + server.security : ''})`,
    size: 'lg',
    content: (
      <div class="tachyon-inbound-clients-modal">
        <div class="tachyon-inbound-clients-modal__summary">
          <span class={`tachyon-status-dot ${isListening ? 'is-ok' : ''}`} />
          <strong>{server.protocolShort}</strong>
          <span
            class={`badge tabnum ${isListening ? 'tachyon-port-pill--online' : 'tachyon-port-pill--offline'}`}
            title={portTitle}
            data-inbound-port-badge={server.port}
          >
            :{server.port}
          </span>
          <span class="tachyon-stat-pill tachyon-stat-pill--conns tabnum">
            {server.stats.activeClientsCount} {tr('устр.', 'dev')} • {server.stats.activeConns}{' '}
            {tr('соед.', 'conns')}
          </span>
          <span class="tachyon-traffic-pill tachyon-traffic-pill--down tabnum">
            ↓ {prettyBytes(server.stats.download)}
          </span>
          <span class="tachyon-traffic-pill tachyon-traffic-pill--up tabnum">
            ↑ {prettyBytes(server.stats.upload)}
          </span>
        </div>

        {clients.length === 0 ? (
          <div class="tachyon-inbound-clients-modal__empty">
            <IconUsers size={32} />
            <div class="ty-fw6">
              {tr('Нет подключённых клиентов', 'No connected clients')}
            </div>
            <div class="ty-muted ty-f12">
              {tr(
                'Активные и недавние сессии появятся здесь автоматически.',
                'Active and recent sessions will appear here automatically.',
              )}
            </div>
          </div>
        ) : (
          <div class="tachyon-inbound-clients-modal__table-wrap">
            <table class="tachyon-inbound-clients-modal__table">
              <thead>
                <tr>
                  <th>{tr('Устройство / Хост', 'Device / Host')}</th>
                  <th>{tr('IP-адрес', 'IP Address')}</th>
                  <th class="ty-tc">{tr('Соединения', 'Connections')}</th>
                  <th>{tr('Трафик', 'Traffic')}</th>
                  <th>{tr('Маршрут / Цель', 'Route / Target')}</th>
                  <th class="ty-tc">{tr('Статус', 'Status')}</th>
                </tr>
              </thead>
              <tbody>
                {clients.map((cl) => (
                  <tr key={cl.ip}>
                    <td class="tachyon-inbound-clients-modal__client-cell">
                      <strong>{cl.name || cl.ip}</strong>
                    </td>
                    <td class="mono tabnum">{cl.ip}</td>
                    <td class="tabnum ty-tc">
                      {cl.activeConns}
                    </td>
                    <td class="tabnum">
                      ↓ {prettyBytes(cl.download)} / ↑ {prettyBytes(cl.upload)}
                    </td>
                    <td class="mono ty-f115" title={cl.targets.join(', ')}>
                      {[cl.chain, cl.targets.slice(0, 2).join(', ')].filter(Boolean).join(' → ') || '—'}
                    </td>
                    <td class="ty-tc">
                      <span class={`badge ${cl.isOnline ? 'badge-ok' : 'badge-off'}`}>
                        {cl.isOnline ? tr('Онлайн', 'Online') : tr('Недавно', 'Recent')}
                      </span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        <ModalActions>
          <button
            type="button"
            class="btn"
            onClick={() => closeModal('dashboard-inbound-clients')}
          >
            {tr('Закрыть', 'Close')}
          </button>
        </ModalActions>
      </div>
    ),
  });
}

function LazyServerShareModalWrapper({ server }: { server: ServerInboundItem }) {
  const [Mod, setMod] = useState<
    typeof import('../clients/ServerShareModal').ServerShareModal | null
  >(null);

  useEffect(() => {
    let active = true;
    void import('../clients/ServerShareModal').then((m) => {
      if (active) setMod(() => m.ServerShareModal);
    });
    return () => {
      active = false;
    };
  }, []);

  if (!Mod) {
    return <div class="ty-skeleton" style={{ height: '160px' }} />;
  }
  return (
    <Mod
      serverId={server.id}
      serverLabel={server.label}
      protocol={server.protocol}
      onClose={() => closeModal('server-share-qr')}
    />
  );
}

export function openServerShareQrModal(server: ServerInboundItem): void {
  openModal({
    id: 'server-share-qr',
    title: `${tr('Подключение / QR', 'Share / QR')}: ${server.label}`,
    size: 'md',
    content: <LazyServerShareModalWrapper server={server} />,
  });
}
/* @tachyon-full-only:end */

export function openSectionTypesModal(
  currentFilter: DashboardSectionTypeFilter,
  onChange: (next: DashboardSectionTypeFilter) => void,
): void {
  openModal({
    id: 'section-types',
    title: tr('Настройка типов секций на дашборде', 'Dashboard Section Types Filter'),
    size: 'md',
    content: <SectionTypesModal initialFilter={currentFilter} onChange={onChange} />,
  });
}

export function openUrlTestDetailsModal(
  section: DashboardSectionItem,
  onSelectNode: (sectionId: string, tag: string) => Promise<void>,
  onTestLatency: (tag: string) => Promise<number>,
  autoGroup?: AutoGroupInfo,
  onReturnToInspector?: () => void,
): void {
  openModal({
    id: 'urltest-details',
    title: `${tr('Детали URLTest', 'URLTest details')}: ${autoGroup?.displayName || section.label}`,
    size: 'md',
    content: (
      <NodeDetailsModal
        modalId="urltest-details"
        section={section}
        isPriority={false}
        autoGroup={autoGroup}
        onSelectNode={onSelectNode}
        onTestLatency={onTestLatency}
        onReturnToInspector={onReturnToInspector}
      />
    ),
  });
}

export function openPriorityDetailsModal(
  section: DashboardSectionItem,
  onSelectNode: (sectionId: string, tag: string) => Promise<void>,
  onTestLatency: (tag: string) => Promise<number>,
  autoGroup?: AutoGroupInfo,
  onReturnToInspector?: () => void,
): void {
  openModal({
    id: 'priority-details',
    title: `${tr('Детали Priority', 'Priority details')}: ${autoGroup?.displayName || section.label}`,
    size: 'md',
    content: (
      <NodeDetailsModal
        modalId="priority-details"
        section={section}
        isPriority={true}
        autoGroup={autoGroup}
        onSelectNode={onSelectNode}
        onTestLatency={onTestLatency}
        onReturnToInspector={onReturnToInspector}
      />
    ),
  });
}

/* @tachyon-full-only:start */
export function openAdguardJournalModal(
  stats: AdblockStats,
  period: AdblockPeriod,
  onCleared: () => void,
): void {
  openModal({
    id: 'adguard-journal',
    title: tr('Журнал блокировок рекламы', 'Adblock Log'),
    size: 'lg',
    content: <AdguardJournalModal stats={stats} period={period} onCleared={onCleared} />,
  });
}
/* @tachyon-full-only:end */

export type PolicyReorderWarningItem =
  | string
  | {
      code?: string;
      message?: string;
      section_id?: string;
      shadowed_by?: string;
      sample?: string;
    };

export type PolicyReorderRegressionItem =
  | string
  | {
      target?: string;
      before_section?: string;
      before_outbound?: string;
      after_section?: string;
      after_outbound?: string;
      undetermined?: boolean;
      reason?: string;
      message?: string;
    };

export function openPolicyReorderConflictModal(
  warnings: PolicyReorderWarningItem[],
  regressions: PolicyReorderRegressionItem[],
  onConfirm: () => void,
): void {
  openModal({
    id: 'policy-reorder-confirm',
    title: tr('Подтверждение изменения порядка секций', 'Confirm section reorder'),
    size: 'md',
    content: (
      <div class="ty-stack">
        <div class="ty-muted ty-f125">
          {tr(
            'Предварительная проверка выявила возможные изменения маршрутизации:',
            'Preflight check detected potential routing changes:',
          )}
        </div>
        {warnings.length > 0 && (
          <div class="ty-stack" style={{ gap: '4px' }}>
            <strong style={{ fontSize: '12px' }}>
              {tr('Предупреждения анализатора', 'Preflight warnings')}
            </strong>
            <ul style={{ margin: 0, paddingLeft: '18px', fontSize: '12px' }}>
              {warnings.map((w, i) => {
                if (typeof w === 'string') return <li key={`w-${i}`}>{w}</li>;
                const text =
                  w.message?.trim() ||
                  [w.section_id, w.shadowed_by, w.sample].filter(Boolean).join(' · ');
                return (
                  <li key={`w-${i}`}>
                    {w.code ? <strong>[{w.code}] </strong> : null}
                    {text}
                  </li>
                );
              })}
            </ul>
          </div>
        )}
        {regressions.length > 0 && (
          <div class="ty-stack" style={{ gap: '4px' }}>
            <strong style={{ fontSize: '12px' }}>
              {tr('Регрессии маршрутов', 'Route regressions')}
            </strong>
            <ul style={{ margin: 0, paddingLeft: '18px', fontSize: '12px', color: 'var(--danger)' }}>
              {regressions.map((r, i) => {
                if (typeof r === 'string') return <li key={`r-${i}`}>{r}</li>;
                const target = r.target?.trim() || '';
                const before = r.before_section?.trim() || '';
                const after = r.after_section?.trim() || '';
                const reason = r.reason?.trim() || '';
                const summary =
                  target || before || after
                    ? `${target || 'route'}: ${before || '—'} → ${after || '—'}${reason ? ` (${reason})` : ''}`
                    : r.message?.trim() || '';
                return (
                  <li key={`r-${i}`}>
                    <span>{summary}</span>
                    {r.undetermined && (
                      <span class="badge badge-warn" style={{ marginLeft: '6px' }}>
                        Undetermined
                      </span>
                    )}
                    {(r.before_outbound || r.after_outbound) && (
                      <div class="ty-muted" style={{ fontSize: '11px' }}>
                        {`${r.before_outbound || '—'} → ${r.after_outbound || '—'}`}
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          </div>
        )}
        <ModalActions>
          <button type="button" class="btn" onClick={() => closeModal('policy-reorder-confirm')}>
            {tr('Отмена', 'Cancel')}
          </button>
          <button
            type="button"
            class="btn btn-primary"
            onClick={() => {
              closeModal('policy-reorder-confirm');
              onConfirm();
            }}
          >
            {tr('Применить всё равно', 'Apply anyway')}
          </button>
        </ModalActions>
      </div>
    ),
  });
}
