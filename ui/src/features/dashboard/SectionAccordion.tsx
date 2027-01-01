import { Fragment } from 'preact';
import { useMemo, useState } from 'preact/hooks';
import {
  IconArrowUpRight,
  IconCheck,
  IconChevronDown,
  IconClock,
  IconCopy,
  IconExternalLink,
  IconGlobe,
  IconInfo,
  IconLayout,
  IconList,
  IconRefresh,
  IconSettings,
  IconShield,
  IconWarning,
  IconZap,
} from '../../components/Icons';
import { tr } from '../../i18n';
import { appStore } from '../../store/appStore';
import {
  countryCodeToFlag,
  countryDisplayName,
  extractCountryFromLabel,
  formatRemainingTtl,
  maskIp,
  nodeLatencyTone,
  prettyBytes,
  readPrivacyMode,
  regionFromCountryCode,
  type AutoGroupInfo,
  type DashboardSectionItem,
  type SectionMemberItem,
  type SubscriptionMetaItem,
  type TempOverrideEntry,
} from './helpers';

export const NODES_VIEW_STORAGE_KEY = 'tachyon_dashboard_nodes_view_mode';
const LEGACY_NODES_VIEW_STORAGE_KEY = 'tachyon_dashboard_nodes_view_v1';
export type NodesViewMode = 'tiles' | 'table';
type TableSortCol = 'name' | 'source' | 'protocol' | 'exit' | 'latency';

function readNodesViewMode(): NodesViewMode {
  try {
    if (typeof localStorage !== 'undefined') {
      const saved = localStorage.getItem(NODES_VIEW_STORAGE_KEY);
      if (saved === 'tiles' || saved === 'table') return saved;
      const legacy = localStorage.getItem(LEGACY_NODES_VIEW_STORAGE_KEY);
      if (legacy === 'tiles' || legacy === 'table') return legacy;
    }
  } catch {
    // ignore storage errors
  }
  return 'table';
}

function writeNodesViewMode(mode: NodesViewMode): void {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(NODES_VIEW_STORAGE_KEY, mode);
    }
  } catch {
    // ignore storage errors
  }
}

function formatUnixShort(ts?: number): string {
  if (!ts || ts <= 0) return '—';
  const d = new Date(ts * 1000);
  if (Number.isNaN(d.getTime())) return '—';
  return d.toLocaleDateString(undefined, { day: '2-digit', month: '2-digit', year: 'numeric' });
}

function formatRelativeAgo(ts?: number): string {
  if (!ts || ts <= 0) return '—';
  const diffSec = Math.max(0, Math.round(Date.now() / 1000 - ts));
  if (diffSec < 60) return tr('только что', 'just now');
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)} ${tr('м назад', 'm ago')}`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)} ${tr('ч назад', 'h ago')}`;
  return formatUnixShort(ts);
}

function safeExternalUrl(raw?: string): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (/^https?:\/\//i.test(trimmed)) return trimmed;
  return null;
}

const REGION_LABELS: Record<string, [string, string]> = {
  ALL: ['Все', 'All'],
  EU: ['Европа', 'Europe'],
  CIS: ['СНГ', 'CIS'],
  NA: ['Сев. Америка', 'N. America'],
  SA: ['Юж. Америка', 'S. America'],
  AS: ['Азия', 'Asia'],
  ME: ['Ближ. Восток', 'Middle East'],
  OC: ['Океания', 'Oceania'],
  AF: ['Африка', 'Africa'],
  OTHER: ['Другие', 'Other'],
};

export interface SectionAccordionProps {
  section: DashboardSectionItem;
  inModal?: boolean;
  showHidden?: boolean;
  selectorSwitchingTag?: string | null;
  tempOverride?: TempOverrideEntry | null;
  exitProbes?: Map<string, { loading?: boolean; country?: string; ip?: string; error?: string }>;
  latencyFetching?: boolean;
  subRefreshingId?: string | null;
  onSelectNode: (sectionId: string, tag: string) => void;
  onTestSectionLatency: (section: DashboardSectionItem) => void;
  onTestNodeLatency: (sectionId: string, tag: string) => void;
  onRefreshSubs: (sectionId: string, sourceId?: string) => void;
  onCopyNodeLink: (sectionId: string, tag: string) => void;
  onPinSites: (section: DashboardSectionItem, member: SectionMemberItem) => void;
  onTempOverride?: (section: DashboardSectionItem, member: SectionMemberItem) => void;
  onClearTempOverride?: (sectionId: string) => void;
  onProbeExitCountry: (tag: string) => void;
  onOpenAutoGroupDetails: (section: DashboardSectionItem, group: AutoGroupInfo) => void;
  onOpenInModal?: (section: DashboardSectionItem) => void;
  onEditSection?: (section: DashboardSectionItem) => void;
  onOpenRoutes: () => void;
  onOpenCondition?: (condId: string) => void;
}

function SnakeBorderSvg() {
  return (
    <svg
      class="tachyon_dashboard-page__outbound-grid__item__snake"
      width="100%"
      height="100%"
      viewBox="0 0 100 100"
      preserveAspectRatio="none"
      aria-hidden="true"
    >
      <rect x="1" y="1" width="98" height="98" rx="4" ry="4" fill="none" pathLength={100} />
    </svg>
  );
}

function latencyPillClass(ms: number): string {
  const tone = nodeLatencyTone(ms);
  return `tachyon-outbound-latency tachyon-outbound-latency--${tone}`;
}

export function SectionAccordion({
  section,
  inModal = false,
  showHidden = false,
  selectorSwitchingTag = null,
  tempOverride = null,
  exitProbes,
  latencyFetching = false,
  subRefreshingId = null,
  onSelectNode,
  onTestSectionLatency,
  onTestNodeLatency,
  onRefreshSubs,
  onCopyNodeLink,
  onPinSites,
  onTempOverride,
  onClearTempOverride,
  onProbeExitCountry,
  onOpenAutoGroupDetails,
  onOpenInModal,
  onEditSection,
  onOpenRoutes,
  onOpenCondition,
}: SectionAccordionProps) {
  const isServiceSection = section.category !== 'proxy';
  const [activeTab, setActiveTab] = useState<'nodes' | 'conditions'>(
    isServiceSection ? 'conditions' : 'nodes',
  );
  const [nodesView, setNodesView] = useState<NodesViewMode>(readNodesViewMode);
  const [autoGroupsCollapsed, setAutoGroupsCollapsed] = useState(false);
  const uiPrefsSnap = appStore.getState().uiPrefs ?? {};
  const settingsSnap = appStore.getState().store?.settings ?? {};
  const countryGrouping = String(
    uiPrefsSnap.dashboard_country_grouping ?? settingsSnap.dashboard_country_grouping ?? 'chips',
  ).toLowerCase();
  const initialChipsGrouping = String(
    uiPrefsSnap.dashboard_chips_grouping ?? settingsSnap.dashboard_chips_grouping ?? 'regions',
  ).toLowerCase();
  const [chipsExpanded, setChipsExpanded] = useState(countryGrouping === 'accordion');
  const [chipsMode, setChipsMode] = useState<'regions' | 'smart_top' | 'latency' | 'alphabetical'>(() =>
    initialChipsGrouping === 'smart_top' ||
    initialChipsGrouping === 'latency' ||
    initialChipsGrouping === 'alphabetical'
      ? initialChipsGrouping
      : 'regions',
  );
  const [activeRegion, setActiveRegion] = useState('ALL');
  const [activeCountry, setActiveCountry] = useState('ALL');
  const [collapsedGroups, setCollapsedGroups] = useState<Set<string>>(() => {
    try {
      const raw = localStorage.getItem(`tachyon_dash_sub_collapsed_${section.id}`);
      if (raw) return new Set(JSON.parse(raw) as string[]);
    } catch {
      // ignore storage errors
    }
    return new Set();
  });
  const [sortCol, setSortCol] = useState<TableSortCol | null>(null);
  const [sortDir, setSortDir] = useState<'asc' | 'desc'>('asc');
  const [hoverFrozen, setHoverFrozen] = useState(false);

  const isAutoGroupActive = (ag: AutoGroupInfo) =>
    ag.groupTag === section.activeSelectorTag || ag.groupTag === section.activeTag;

  const isMemberActive = (member: SectionMemberItem) =>
    member.active ||
    (section.activeSelectorTag !== undefined
      ? member.tag === section.activeSelectorTag
      : member.tag === section.activeTag);

  const hasActiveCountryOrRegionFilter = activeCountry !== 'ALL' || activeRegion !== 'ALL';

  const visibleMembers = useMemo(
    () => section.members.filter((m) => showHidden || !m.hidden),
    [section.members, showHidden],
  );

  const memberCountryCode = (m: SectionMemberItem) =>
    (exitProbes?.get(m.tag)?.country || m.exitCountry || extractCountryFromLabel(m.label) || '')
      .trim()
      .toUpperCase();

  const countryStats = useMemo(() => {
    const map = new Map<
      string,
      { code: string; region: string; count: number; bestLatency: number }
    >();
    const regionCounts = new Map<string, number>();
    for (const m of visibleMembers) {
      const code = memberCountryCode(m);
      if (!code) continue;
      const region = regionFromCountryCode(code) || 'OTHER';
      regionCounts.set(region, (regionCounts.get(region) ?? 0) + 1);
      const prev = map.get(code) ?? { code, region, count: 0, bestLatency: 0 };
      prev.count += 1;
      if (m.latencyMs > 0 && (prev.bestLatency === 0 || m.latencyMs < prev.bestLatency)) {
        prev.bestLatency = m.latencyMs;
      }
      map.set(code, prev);
    }
    const groups = Array.from(map.values()).sort((a, b) => {
      if (chipsMode === 'smart_top' || chipsMode === 'latency') {
        if (a.bestLatency > 0 && b.bestLatency > 0) return a.bestLatency - b.bestLatency;
        if (a.bestLatency > 0) return -1;
        if (b.bestLatency > 0) return 1;
      }
      if (chipsMode === 'alphabetical') {
        return a.code.localeCompare(b.code);
      }
      return b.count - a.count || a.code.localeCompare(b.code);
    });
    const regions = Array.from(regionCounts.entries())
      .map(([id, count]) => ({ id, count }))
      .sort((a, b) => b.count - a.count);
    return { groups, regions };
  }, [visibleMembers, chipsMode, exitProbes]);

  const filteredMembers = useMemo(() => {
    return visibleMembers.filter((m) => {
      const cc = memberCountryCode(m);
      if (activeRegion !== 'ALL' && regionFromCountryCode(cc) !== activeRegion) return false;
      if (activeCountry !== 'ALL' && cc !== activeCountry) return false;
      return true;
    });
  }, [visibleMembers, activeRegion, activeCountry, exitProbes]);

  const groupedMembers = useMemo(() => {
    const groups = new Map<string, { key: string; meta?: SubscriptionMetaItem; items: SectionMemberItem[] }>();
    for (const sm of section.subscriptionMeta) {
      groups.set(sm.sourceKey, { key: sm.sourceKey, meta: sm, items: [] });
    }
    for (const m of filteredMembers) {
      const k = m.sourceKey && m.sourceKey !== 'manual' ? m.sourceKey : 'manual';
      let bucket = groups.get(k);
      if (!bucket) {
        const matchedMeta = section.subscriptionMeta.find((sm) => sm.sourceKey === k);
        bucket = { key: k, meta: matchedMeta, items: [] };
        groups.set(k, bucket);
      }
      bucket.items.push(m);
    }
    const orderNum = (k: string) => (k.startsWith('sub:') ? Number(k.slice(4)) || 0 : 9999);
    return Array.from(groups.values())
      .filter((g) =>
        hasActiveCountryOrRegionFilter
          ? g.items.length > 0
          : g.items.length > 0 || Boolean(g.meta && !g.meta.hidden),
      )
      .sort((a, b) => {
        const na = orderNum(a.key);
        const nb = orderNum(b.key);
        return na !== nb ? na - nb : a.key.localeCompare(b.key);
      });
  }, [filteredMembers, section.subscriptionMeta, hasActiveCountryOrRegionFilter]);

  const sortMembersForTable = (items: SectionMemberItem[]): SectionMemberItem[] => {
    if (!sortCol) return items;
    const copy = [...items];
    const dir = sortDir === 'asc' ? 1 : -1;
    copy.sort((a, b) => {
      switch (sortCol) {
        case 'name':
          return a.label.localeCompare(b.label) * dir;
        case 'source':
          return (a.prefix || a.sourceName || a.sourceKey || '').localeCompare(b.prefix || b.sourceName || b.sourceKey || '') * dir;
        case 'protocol':
          return a.protocol.localeCompare(b.protocol) * dir;
        case 'exit': {
          const ea = exitProbes?.get(a.tag)?.country || a.exitCountry || '';
          const eb = exitProbes?.get(b.tag)?.country || b.exitCountry || '';
          return ea.localeCompare(eb) * dir;
        }
        case 'latency':
        default: {
          const la = a.latencyMs > 0 ? a.latencyMs : Number.MAX_SAFE_INTEGER;
          const lb = b.latencyMs > 0 ? b.latencyMs : Number.MAX_SAFE_INTEGER;
          return (la - lb) * dir;
        }
      }
    });
    return copy;
  };

  const toggleGroupCollapse = (key: string) => {
    setCollapsedGroups((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      try {
        const sk = `tachyon_dash_sub_collapsed_${section.id}`;
        if (next.size > 0) localStorage.setItem(sk, JSON.stringify(Array.from(next)));
        else localStorage.removeItem(sk);
      } catch {
        // ignore storage errors
      }
      return next;
    });
  };

  const toggleSort = (col: TableSortCol) => {
    if (sortCol === col) {
      if (sortDir === 'asc') {
        setSortDir('desc');
      } else {
        setSortCol(null);
        setSortDir('asc');
      }
    } else {
      setSortCol(col);
      setSortDir('asc');
    }
  };

  const switchNodesView = (mode: NodesViewMode) => {
    setNodesView(mode);
    writeNodesViewMode(mode);
  };

  const renderMemberActionButtons = (member: SectionMemberItem, includeGroupDetails = false) => {
    const matchedGroup = includeGroupDetails
      ? section.autoGroups.find((ag) => ag.groupTag === member.groupTag)
      : undefined;
    return (
      <div class="tachyon-outbound-actions" onClick={(ev) => ev.stopPropagation()}>
        <button
          type="button"
          class="tachyon-outbound-action-btn"
          title={tr('Закрепить сайты за этим сервером', 'Pin sites to this server')}
          aria-label={tr('Закрепить сайты', 'Pin sites')}
          data-pin-sites-btn={member.tag}
          onClick={() => onPinSites(section, member)}
        >
          <IconGlobe size={12} />
        </button>
        {/* @tachyon-full-only:start */}
        {onTempOverride && (
          <button
            type="button"
            class="tachyon-outbound-action-btn"
            title={tr('Временное закрепление', 'Temporary override')}
            aria-label={tr('Временное закрепление', 'Temporary override')}
            data-temp-override-open={member.tag}
            onClick={() => onTempOverride(section, member)}
          >
            <IconClock size={12} />
          </button>
        )}
        {/* @tachyon-full-only:end */}
        <button
          type="button"
          class="tachyon-outbound-action-btn"
          title={tr('Копировать ссылку', 'Copy link')}
          aria-label={tr('Копировать ссылку', 'Copy link')}
          data-copy-link-btn={member.tag}
          onClick={() => onCopyNodeLink(section.id, member.tag)}
        >
          <IconCopy size={12} />
        </button>
        {matchedGroup && (
          <button
            type="button"
            class="tachyon-outbound-action-btn"
            title={
              matchedGroup.kind === 'priority'
                ? tr('Детали Priority', 'Priority details')
                : tr('Детали URLTest', 'URLTest details')
            }
            onClick={() => onOpenAutoGroupDetails(section, matchedGroup)}
          >
            <IconInfo size={12} />
          </button>
        )}
      </div>
    );
  };

  const renderOutboundTile = (member: SectionMemberItem) => {
    const isActive = isMemberActive(member);
    const isSwitching = selectorSwitchingTag === member.tag;
    const pinnedCount = member.pinnedDomains?.length ?? 0;
    const protoBadge = [member.protocol, member.transport].filter(Boolean).join(' ');

    return (
      <div
        key={member.tag}
        role="button"
        tabIndex={0}
        class={`tachyon_dashboard-page__outbound-grid__item${
          isActive ? ' tachyon_dashboard-page__outbound-grid__item--selected' : ''
        }${member.hidden ? ' is-dashboard-hidden' : ''}`}
        data-outbound-tag={member.tag}
        onClick={() => onSelectNode(section.id, member.tag)}
        onKeyDown={(ev) => {
          if ((ev.target as Element | null)?.closest('button, a')) return;
          if (ev.key === 'Enter' || ev.key === ' ') {
            ev.preventDefault();
            onSelectNode(section.id, member.tag);
          }
        }}
      >
        {isSwitching && <SnakeBorderSvg />}
        <div class="tachyon-outbound-tile__head">
          <div class="tachyon-outbound-tile__title-wrap">
            {member.prefix && (
              <span
                class="tachyon-outbound-prefix-badge"
                style={{
                  background: member.prefixBg || undefined,
                  color: member.prefixColor || undefined,
                }}
              >
                {member.prefix}
              </span>
            )}
            <span class="tachyon-outbound-tile__name" title={member.label}>
              {member.label}
            </span>
            {isActive && (
              <span class="badge badge-ok tachyon-outbound-mini-badge">
                {tr('Активен', 'Active')}
              </span>
            )}
            {member.hidden && (
              <span class="badge badge-off tachyon-outbound-mini-badge">
                {tr('Скрыт', 'Hidden')}
              </span>
            )}
            {pinnedCount > 0 && (
              <span
                class="badge badge-proto tachyon-outbound-mini-badge"
                title={member.pinnedDomains?.join(', ')}
              >
                {pinnedCount} {tr('сайт.', 'pin')}
              </span>
            )}
          </div>
          {renderMemberActionButtons(member, true)}
        </div>

        <div class="tachyon-outbound-tile__foot">
          <span class="badge badge-proto">{protoBadge}</span>
          <button
            type="button"
            class={latencyPillClass(member.latencyMs)}
            title={tr('Нажмите для проверки задержки узла', 'Click to probe node latency')}
            onClick={(ev) => {
              ev.stopPropagation();
              onTestNodeLatency(section.id, member.tag);
            }}
          >
            {member.latencyMs > 0 ? `${member.latencyMs} ms` : member.latencyMs < 0 ? 'ERR' : '—'}
          </button>
        </div>
      </div>
    );
  };

  const renderSubscriptionHeader = (
    groupKey: string,
    meta: SubscriptionMetaItem | undefined,
    items: SectionMemberItem[],
  ) => {
    const isManual = groupKey === 'manual';
    const isCollapsed = !hasActiveCountryOrRegionFilter && collapsedGroups.has(groupKey);
    const activeInGroup = items.find(isMemberActive);

    if (isManual) {
      return (
        <button
          type="button"
          class={`tachyon_dashboard-page__subscription-meta tachyon_dashboard-page__source-group--manual tachyon_dashboard-page__subscription-meta--collapsible${
            isCollapsed ? ' tachyon_dashboard-page__subscription-meta--collapsed' : ''
          }`}
          onClick={() => toggleGroupCollapse(groupKey)}
        >
          <div class="tachyon_dashboard-page__subscription-meta__title-group">
            <span
              class="tachyon-collapse-chevron"
              style={{ transform: isCollapsed ? 'rotate(-90deg)' : 'rotate(0deg)' }}
            >
              <IconChevronDown size={14} />
            </span>
            <span class="tachyon_dashboard-page__subscription-meta__title">
              {tr('Отдельные серверы', 'Individual Servers')}
            </span>
            <span class="tachyon_dashboard-page__source-group__count tabnum">{items.length}</span>
            {isCollapsed && activeInGroup && (
              <span class="tachyon_dashboard-page__source-group__active-badge">
                ● {activeInGroup.label}
              </span>
            )}
          </div>
        </button>
      );
    }

    if (!meta) return null;
    const isUnlimited = meta.traffic.isUnlimited || meta.traffic.total <= 0;
    const pct = isUnlimited
      ? 0
      : Math.max(0, Math.min(100, (meta.traffic.used / Math.max(1, meta.traffic.total)) * 100));
    const webUrl = safeExternalUrl(meta.webPageUrl);
    const supportUrl = safeExternalUrl(meta.supportUrl);
    const infoUrl = safeExternalUrl(meta.infoUrl);
    const isRefreshing = subRefreshingId === meta.sourceId;

    return (
      <div
        class={`tachyon_dashboard-page__subscription-meta tachyon_dashboard-page__subscription-meta--collapsible${
          isCollapsed ? ' tachyon_dashboard-page__subscription-meta--collapsed' : ''
        }`}
        onClick={(ev) => {
          if ((ev.target as Element | null)?.closest('a, button')) return;
          toggleGroupCollapse(groupKey);
        }}
      >
        <div class="tachyon_dashboard-page__subscription-meta__main">
          <div class="tachyon_dashboard-page__subscription-meta__header-row">
            <div class="tachyon_dashboard-page__subscription-meta__title-group">
              <span
                class="tachyon-collapse-chevron"
                style={{ transform: isCollapsed ? 'rotate(-90deg)' : 'rotate(0deg)' }}
              >
                <IconChevronDown size={14} />
              </span>
              <span class="tachyon_dashboard-page__subscription-meta__title">{meta.title}</span>
              {meta.hidden && <span class="badge badge-off">{tr('Скрыт', 'Hidden')}</span>}
              <span class="tachyon_dashboard-page__source-group__count tabnum">
                {hasActiveCountryOrRegionFilter ? items.length : meta.nodeCount || items.length}
              </span>
              {meta.hiddenCount > 0 && (
                <span class="tachyon_dashboard-page__source-group__count tabnum">
                  +{meta.hiddenCount} {tr('скрыто', 'hidden')}
                </span>
              )}
              {isCollapsed && activeInGroup && (
                <span class="tachyon_dashboard-page__source-group__active-badge">
                  ● {activeInGroup.label}
                </span>
              )}
            </div>

            <div class="tachyon_dashboard-page__subscription-meta__facts">
              <div class="tachyon_dashboard-page__subscription-meta__fact tachyon_dashboard-page__subscription-meta__fact--traffic">
                <div class="tachyon_dashboard-page__subscription-meta__fact-top">
                  <span class="tachyon_dashboard-page__subscription-meta__fact-key">
                    {tr('Трафик', 'Traffic')}
                  </span>
                  <span class="tachyon_dashboard-page__subscription-meta__fact-value tabnum">
                    {isUnlimited
                      ? `${prettyBytes(meta.traffic.used)} / ∞`
                      : `${prettyBytes(meta.traffic.used)} / ${prettyBytes(meta.traffic.total)}`}
                  </span>
                </div>
                {!isUnlimited && (
                  <div class="tachyon_dashboard-page__subscription-meta__progress">
                    <div
                      class="tachyon_dashboard-page__subscription-meta__progress-bar"
                      style={{ width: `${pct.toFixed(1)}%` }}
                    />
                  </div>
                )}
              </div>

              {meta.expire && (
                <div class="tachyon_dashboard-page__subscription-meta__fact">
                  <span class="tachyon_dashboard-page__subscription-meta__fact-key">
                    {tr('Истекает', 'Expires')}
                  </span>
                  <span class="tachyon_dashboard-page__subscription-meta__fact-value tabnum">
                    {formatUnixShort(meta.expire)}
                  </span>
                </div>
              )}

              {meta.refillAt && (
                <div class="tachyon_dashboard-page__subscription-meta__fact">
                  <span class="tachyon_dashboard-page__subscription-meta__fact-key">
                    {tr('Пополнение', 'Refill')}
                  </span>
                  <span class="tachyon_dashboard-page__subscription-meta__fact-value tabnum">
                    {formatUnixShort(meta.refillAt)}
                  </span>
                </div>
              )}

              {meta.updatedAt && (
                <div class="tachyon_dashboard-page__subscription-meta__fact">
                  <span class="tachyon_dashboard-page__subscription-meta__fact-key">
                    {tr('Обновлено', 'Updated')}
                  </span>
                  <span class="tachyon_dashboard-page__subscription-meta__fact-value">
                    {formatRelativeAgo(meta.updatedAt)}
                  </span>
                </div>
              )}
            </div>

            <div class="tachyon_dashboard-page__subscription-meta__actions">
              <button
                type="button"
                class="btn btn-sm tachyon_dashboard-page__subscription-meta__action"
                disabled={isRefreshing}
                onClick={() => onRefreshSubs(section.id, meta.sourceId)}
              >
                <IconRefresh size={12} className={isRefreshing ? 'ty-spin' : undefined} />
                <span class="tachyon_dashboard-page__subscription-meta__action-label">
                  {tr('Обновить', 'Refresh')}
                </span>
              </button>
              {webUrl && (
                <a
                  href={webUrl}
                  target="_blank"
                  rel="noopener noreferrer"
                  class="btn btn-sm tachyon_dashboard-page__subscription-meta__action"
                >
                  <IconExternalLink size={11} />
                  <span>{tr('Профиль', 'Profile')}</span>
                </a>
              )}
              {supportUrl && (
                <a
                  href={supportUrl}
                  target="_blank"
                  rel="noopener noreferrer"
                  class="btn btn-sm tachyon_dashboard-page__subscription-meta__action"
                >
                  <IconExternalLink size={11} />
                  <span>{tr('Поддержка', 'Support')}</span>
                </a>
              )}
              {infoUrl && (
                <a
                  href={infoUrl}
                  target="_blank"
                  rel="noopener noreferrer"
                  class="btn btn-sm tachyon_dashboard-page__subscription-meta__action"
                >
                  <IconExternalLink size={11} />
                  <span>{tr('Инфо', 'Info')}</span>
                </a>
              )}
            </div>
          </div>

          {!isCollapsed && meta.guardStatus && meta.guardStatus !== 'ok' && (
            <div class="tachyon_dashboard-page__subscription-meta__guard-alert" role="status">
              <IconWarning size={13} />
              <div>
                <strong>
                  {meta.guardStatus === 'kept_lkg_empty'
                    ? tr(
                        'Обновление подписки не вернуло узлы; предыдущий список сохранён',
                        'Subscription update returned no valid nodes; previous list preserved',
                      )
                    : tr(
                        'Обновление подписки выглядело неполным; предыдущий список сохранён',
                        'Subscription update looked incomplete; previous list preserved',
                      )}
                </strong>
                {(meta.guardReason || (meta.impactedSections && meta.impactedSections.length > 0)) && (
                  <div class="ty-muted" style={{ fontSize: '11.5px' }}>
                    {[
                      meta.guardReason || '',
                      meta.impactedSections?.length
                        ? `${tr('Затронуты секции', 'Affected sections')}: ${meta.impactedSections.join(', ')}`
                        : '',
                    ]
                      .filter(Boolean)
                      .join(' · ')}
                  </div>
                )}
              </div>
            </div>
          )}

          {!isCollapsed && meta.announce && (
            <div class="tachyon_dashboard-page__subscription-meta__announce">
              {meta.announce}
            </div>
          )}
        </div>
      </div>
    );
  };

  const renderNodesTable = (items: SectionMemberItem[]) => {
    const privacyEnabled = readPrivacyMode();
    const sortedItems = sortMembersForTable(items);
    const renderSortIndicator = (col: TableSortCol) => (
      <span style={{ opacity: sortCol === col ? 1 : 0.4 }}>
        {sortCol === col ? (sortDir === 'asc' ? ' ↑' : ' ↓') : ' ↕'}
      </span>
    );
    return (
      <div class="tachyon-dashboard-nodes-table-wrap">
        <table class="tachyon-dashboard-nodes-table">
          <thead>
            <tr>
              <th
                class="tachyon-dashboard-nodes-table__th tachyon-dashboard-nodes-table__th--sortable"
                onClick={() => toggleSort('name')}
              >
                {tr('Сервер', 'Server')}
                {renderSortIndicator('name')}
              </th>
              <th
                class="tachyon-dashboard-nodes-table__th tachyon-dashboard-nodes-table__th--sortable"
                onClick={() => toggleSort('source')}
              >
                {tr('Источник', 'Source')}
                {renderSortIndicator('source')}
              </th>
              <th
                class="tachyon-dashboard-nodes-table__th tachyon-dashboard-nodes-table__th--sortable"
                onClick={() => toggleSort('protocol')}
              >
                {tr('Протокол', 'Protocol')}
                {renderSortIndicator('protocol')}
              </th>
              <th
                class="tachyon-dashboard-nodes-table__th tachyon-dashboard-nodes-table__th--sortable"
                onClick={() => toggleSort('exit')}
              >
                {tr('Страна выхода', 'Exit country')}
                {renderSortIndicator('exit')}
              </th>
              <th
                class="tachyon-dashboard-nodes-table__th tachyon-dashboard-nodes-table__th--sortable tachyon-dashboard-nodes-table__th--latency"
                onClick={() => toggleSort('latency')}
              >
                {tr('Задержка', 'Latency')}
                {renderSortIndicator('latency')}
              </th>
              <th class="tachyon-dashboard-nodes-table__th tachyon-dashboard-nodes-table__th--actions">
                {tr('Действия', 'Actions')}
              </th>
            </tr>
          </thead>
          <tbody>
            {sortedItems.map((member) => {
              const isActive = isMemberActive(member);
              const probe = exitProbes?.get(member.tag);
              const exitCode = (probe?.country || member.exitCountry || '').trim().toUpperCase();
              const exitFlag = exitCode ? countryCodeToFlag(exitCode) : '';
              const isExitLoading = Boolean(probe?.loading && !exitCode);
              const isExitErr = Boolean(!isExitLoading && !exitCode && probe?.error);
              const exitState = isExitLoading
                ? 'loading'
                : exitCode
                  ? 'ok'
                  : isExitErr
                    ? 'error'
                    : 'idle';
              const exitTitle = isExitLoading
                ? tr('Определение страны выхода...', 'Checking exit country...')
                : exitCode
                  ? [
                      `${countryDisplayName(exitCode)} (${exitCode})`,
                      probe?.ip
                        ? `IP: ${maskIp(probe.ip, privacyEnabled)}${
                            privacyEnabled ? ` (${tr('скрыт Alt+P', 'masked Alt+P')})` : ''
                          }`
                        : '',
                      tr('Нажмите для обновления', 'Click to refresh'),
                    ]
                      .filter(Boolean)
                      .join('\n')
                  : isExitErr
                    ? [
                        tr('Не удалось определить страну выхода', 'Failed to detect exit country'),
                        probe?.error ? `${tr('Ошибка', 'Error')}: ${probe.error}` : '',
                        tr('Нажмите для повторной проверки', 'Click to retry'),
                      ]
                        .filter(Boolean)
                        .join('\n')
                    : tr('Нажмите для проверки', 'Click to check');
              const pinnedCount = member.pinnedDomains?.length ?? 0;

              return (
                <tr
                  key={member.tag}
                  data-outbound-tag={member.tag}
                  class={`tachyon-dashboard-nodes-table__row${isActive ? ' is-active' : ''}${
                    member.hidden ? ' is-dashboard-hidden' : ''
                  }`}
                  onClick={() => onSelectNode(section.id, member.tag)}
                >
                  <td class="tachyon-dashboard-nodes-table__cell--name">
                    <div class="tachyon-dashboard-nodes-table__name-wrap">
                      <span
                        class={`tachyon-dashboard-nodes-table__radio${isActive ? ' is-active' : ''}`}
                      />
                      <span class="tachyon-dashboard-nodes-table__name-text" title={member.label}>
                        {member.label}
                      </span>
                      {isActive && (
                        <span class="badge badge-ok tachyon-outbound-mini-badge">
                          <IconCheck size={10} />
                          <span>{tr('Активен', 'Active')}</span>
                        </span>
                      )}
                      {member.hidden && (
                        <span class="badge badge-off tachyon-outbound-mini-badge">
                          {tr('Скрыт', 'Hidden')}
                        </span>
                      )}
                      {pinnedCount > 0 && (
                        <button
                          type="button"
                          class="badge badge-proto tachyon-outbound-mini-badge tachyon-outbound-pinned-btn"
                          title={member.pinnedDomains?.join(', ')}
                          onClick={(ev) => {
                            ev.stopPropagation();
                            onPinSites(section, member);
                          }}
                        >
                          {pinnedCount} {tr('сайт.', 'pin')}
                        </button>
                      )}
                    </div>
                  </td>
                  <td class="tachyon-dashboard-nodes-table__cell--source">
                    {member.prefix ? (
                      <span
                        class="tachyon-outbound-prefix-badge"
                        style={{
                          background: member.prefixBg || undefined,
                          color: member.prefixColor || undefined,
                        }}
                      >
                        {member.prefix}
                      </span>
                    ) : member.sourceName ? (
                      <span class="ty-muted" style={{ fontSize: '11.5px' }}>
                        {member.sourceName}
                      </span>
                    ) : (
                      <span style={{ opacity: 0.45 }}>—</span>
                    )}
                  </td>
                  <td>
                    <span class="badge badge-proto">
                      {[member.protocol, member.transport].filter(Boolean).join(' ')}
                    </span>
                  </td>
                  <td
                    class="tachyon-dashboard-nodes-table__cell--exit-country tachyon-dashboard-nodes-table__cell--exit-country-clickable"
                    title={exitTitle}
                    onClick={(ev) => {
                      ev.stopPropagation();
                      onProbeExitCountry(member.tag);
                    }}
                  >
                    <span
                      class={`tachyon-dashboard-nodes-table__exit-country-value ${
                        isExitLoading
                          ? 'is-loading'
                          : exitCode
                            ? 'is-ready'
                            : isExitErr
                              ? 'is-error'
                              : 'is-idle'
                      }`}
                      data-exit-country-state={exitState}
                    >
                      {isExitLoading
                        ? '...'
                        : exitCode
                          ? `${exitFlag ? `${exitFlag} ` : ''}${exitCode}`
                          : '—'}
                    </span>
                  </td>
                  <td class="tachyon-dashboard-nodes-table__cell--latency">
                    <button
                      type="button"
                      class={latencyPillClass(member.latencyMs)}
                      onClick={(ev) => {
                        ev.stopPropagation();
                        onTestNodeLatency(section.id, member.tag);
                      }}
                    >
                      {member.latencyMs > 0 ? `${member.latencyMs} ms` : member.latencyMs < 0 ? 'ERR' : '—'}
                    </button>
                  </td>
                  <td class="tachyon-dashboard-nodes-table__cell--actions">
                    <div class="tachyon-dashboard-nodes-table__actions-wrap">
                      {renderMemberActionButtons(member, false)}
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    );
  };

  const renderNodesPane = () => {
    if (isServiceSection) {
      const st = section.serviceStatus;
      const statusText =
        st?.status === 'conflict'
          ? tr('Конфликт', 'Conflict')
          : st?.status === 'stopped'
            ? tr('Остановлена', 'Stopped')
            : st?.status === 'unconfigured'
              ? tr('Не настроено', 'Not configured')
              : tr('Работает', 'Running');
      const statusBadge =
        st?.status === 'conflict' || st?.status === 'stopped'
          ? 'badge-danger'
          : st?.status === 'unconfigured'
            ? 'badge-off'
            : 'badge-ok';
      return (
        <div class="tachyon-sec-service-pane">
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <span class={`badge ${statusBadge}`}>{statusText}</span>
            <span class="tachyon-stat-pill tabnum">
              {tr('Перезапуски', 'Restarts')}: {st?.restarts ?? 0}
            </span>
            {st?.unstable && (
              <span class="badge badge-warn">{tr('Нестабильно', 'Unstable')}</span>
            )}
            {section.desyncPresetLabel && (
              <span class="badge badge-proto">{section.desyncPresetLabel}</span>
            )}
          </div>
          <div class="ty-muted" style={{ fontSize: '12.5px' }}>
            {st?.message || section.subtitle}
          </div>
        </div>
      );
    }

    const displayAg = section.autoGroups.find(isAutoGroupActive) ?? section.autoGroups[0];
    const displayAgActive = displayAg
      ? section.members.find((m) => m.tag === displayAg.activeTag)
      : undefined;
    const displayAgLatency =
      displayAg && displayAg.latencyMs && displayAg.latencyMs > 0
        ? displayAg.latencyMs
        : displayAgActive?.latencyMs ?? 0;

    return (
      <div class="tachyon-sec-modal__nodes-pane">
        {section.autoGroups.length > 0 && (
          <div
            class={`tachyon_dashboard-page__auto-groups${
              autoGroupsCollapsed ? ' tachyon_dashboard-page__auto-groups--collapsed' : ''
            }`}
          >
            <button
              type="button"
              class="tachyon_dashboard-page__auto-groups__header"
              onClick={() => setAutoGroupsCollapsed((v) => !v)}
            >
              <span class="ty-row" style={{ gap: '6px' }}>
                <span
                  class="tachyon-collapse-chevron"
                  style={{ transform: autoGroupsCollapsed ? 'rotate(-90deg)' : 'rotate(0deg)' }}
                >
                  <IconChevronDown size={13} />
                </span>
                <strong>{tr('Режимы автовыбора', 'Auto-selection modes')}</strong>
                <span class="tachyon_dashboard-page__auto-groups__count tabnum">
                  {section.autoGroups.length}
                </span>
              </span>
              {autoGroupsCollapsed && displayAg && (
                <span class="tachyon_dashboard-page__source-group__active-badge">
                  ● {displayAg.displayName} → {displayAgActive?.label || displayAg.activeTag || '—'}
                  {displayAgLatency > 0 ? ` • ${displayAgLatency}ms` : ''}
                </span>
              )}
            </button>

            {!autoGroupsCollapsed && (
              <div class="tachyon_dashboard-page__auto-groups-grid">
                {section.autoGroups.map((ag) => {
                  const isActiveGroup = isAutoGroupActive(ag);
                  const isSwitching = selectorSwitchingTag === ag.groupTag;
                  const activeMember = section.members.find((m) => m.tag === ag.activeTag);
                  const agLatency =
                    ag.latencyMs && ag.latencyMs > 0 ? ag.latencyMs : activeMember?.latencyMs ?? 0;
                  return (
                    <div
                      key={ag.groupTag}
                      role="button"
                      tabIndex={0}
                      data-auto-group-tag={ag.groupTag}
                      class={`tachyon_dashboard-page__auto-group-card${isActiveGroup ? ' is-active' : ''}`}
                      onClick={() => onSelectNode(section.id, ag.groupTag)}
                      onKeyDown={(ev) => {
                        if ((ev.target as Element | null)?.closest('button, a')) return;
                        if (ev.key === 'Enter' || ev.key === ' ') {
                          ev.preventDefault();
                          onSelectNode(section.id, ag.groupTag);
                        }
                      }}
                    >
                      {isSwitching && <SnakeBorderSvg />}
                      <div class="tachyon-sec-modal__card-head">
                        <div class="tachyon-sec-modal__card-title-row">
                          <span class="tachyon-sec-modal__badge-type">
                            {ag.kind === 'urltest' ? <IconZap size={11} /> : <IconShield size={11} />}
                            <span>{ag.kind === 'urltest' ? 'URLTest' : 'Priority'}</span>
                          </span>
                          <strong class="tachyon-sec-modal__card-title" title={ag.displayName}>
                            {ag.displayName}
                          </strong>
                          {isActiveGroup && (
                            <span class="badge badge-ok tachyon-outbound-mini-badge">
                              <IconCheck size={10} />
                              <span>{tr('Активен', 'Active')}</span>
                            </span>
                          )}
                        </div>
                        <button
                          type="button"
                          class="btn btn-sm"
                          onClick={(ev) => {
                            ev.stopPropagation();
                            onOpenAutoGroupDetails(section, ag);
                          }}
                        >
                          <IconInfo size={12} />
                          <span>{tr('Детали', 'Details')}</span>
                        </button>
                      </div>
                      <div class="tachyon-sec-modal__facts">
                        <span class="tachyon-sec-modal__fact">
                          <span class="tachyon-sec-modal__fact-k">{tr('Выбран', 'Selected')}: </span>
                          <strong>{activeMember?.label || ag.activeTag || '—'}</strong>
                        </span>
                        <span class="tachyon-sec-modal__fact tabnum">
                          <span class="tachyon-sec-modal__fact-k">{tr('Узлов', 'Nodes')}: </span>
                          <strong>{ag.outbounds.length}</strong>
                        </span>
                        {agLatency > 0 && (
                          <span class={latencyPillClass(agLatency)}>
                            {agLatency} ms
                          </span>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {countryGrouping !== 'none' && countryStats.groups.length > 1 && (
          <div
            class={`tachyon_dashboard-page__country-chips-container${
              !chipsExpanded ? ' tachyon_dashboard-page__country-chips-container--collapsed' : ''
            }`}
          >
            <div
              class="tachyon_dashboard-page__country-chips__header"
              role="button"
              tabIndex={0}
              onClick={() => setChipsExpanded((v) => !v)}
              onKeyDown={(ev) => {
                if (ev.key === 'Enter' || ev.key === ' ') {
                  ev.preventDefault();
                  setChipsExpanded((v) => !v);
                }
              }}
            >
              <span class="ty-row" style={{ gap: '6px' }}>
                <span
                  class="tachyon-collapse-chevron"
                  style={{ transform: chipsExpanded ? 'rotate(0deg)' : 'rotate(-90deg)' }}
                >
                  <IconChevronDown size={13} />
                </span>
                <span>{tr('Фильтр по странам и регионам', 'Country & region filter')}</span>
                <span class="tachyon_dashboard-page__auto-groups__count tabnum">
                  {countryStats.groups.length}
                </span>
              </span>
              <div class="ty-row" style={{ gap: '4px' }} onClick={(ev) => ev.stopPropagation()}>
                <button
                  type="button"
                  class={`btn btn-sm${chipsMode === 'regions' ? ' btn-primary' : ''}`}
                  onClick={() => setChipsMode('regions')}
                >
                  {tr('Регионы', 'Regions')}
                </button>
                <button
                  type="button"
                  class={`btn btn-sm${chipsMode === 'smart_top' ? ' btn-primary' : ''}`}
                  onClick={() => setChipsMode('smart_top')}
                >
                  {tr('Умный топ', 'Smart Top')}
                </button>
              </div>
            </div>

            {chipsExpanded && (
              <div class="tachyon_dashboard-page__country-chips-body">
                {chipsMode === 'regions' && countryStats.regions.length > 1 && (
                  <div class="tachyon_dashboard-page__region-bar">
                    <button
                      type="button"
                      class={`tachyon_dashboard-page__country-chip${
                        activeRegion === 'ALL' ? ' tachyon_dashboard-page__country-chip--active' : ''
                      }`}
                      onClick={() => {
                        setActiveRegion('ALL');
                        setActiveCountry('ALL');
                      }}
                    >
                      <span class="tachyon_dashboard-page__country-chip__name">{tr('Все', 'All')}</span>
                      <span class="tachyon_dashboard-page__country-chip__count tabnum">
                        {visibleMembers.length}
                      </span>
                    </button>
                    {countryStats.regions.map((r) => {
                      const lbl = REGION_LABELS[r.id] ?? [r.id, r.id];
                      return (
                        <button
                          key={r.id}
                          type="button"
                          class={`tachyon_dashboard-page__country-chip${
                            activeRegion === r.id ? ' tachyon_dashboard-page__country-chip--active' : ''
                          }`}
                          onClick={() => {
                            setActiveRegion(r.id);
                            setActiveCountry('ALL');
                          }}
                        >
                          <span class="tachyon_dashboard-page__country-chip__name">
                            {tr(lbl[0], lbl[1])}
                          </span>
                          <span class="tachyon_dashboard-page__country-chip__count tabnum">
                            {r.count}
                          </span>
                        </button>
                      );
                    })}
                  </div>
                )}

                <div class="tachyon_dashboard-page__country-chips">
                  <button
                    type="button"
                    class={`tachyon_dashboard-page__country-chip${
                      activeCountry === 'ALL' ? ' tachyon_dashboard-page__country-chip--active' : ''
                    }`}
                    onClick={() => setActiveCountry('ALL')}
                  >
                    <IconGlobe size={11} />
                    <span class="tachyon_dashboard-page__country-chip__name">{tr('Все', 'All')}</span>
                    <span class="tachyon_dashboard-page__country-chip__count tabnum">
                      {visibleMembers.length}
                    </span>
                  </button>
                  {countryStats.groups
                    .filter((g) => activeRegion === 'ALL' || g.region === activeRegion)
                    .map((g, idx, arr) => {
                      const latClass =
                        g.bestLatency > 0
                          ? g.bestLatency < 800
                            ? 'tachyon_dashboard-page__country-chip__latency--fast'
                            : g.bestLatency < 1500
                              ? 'tachyon_dashboard-page__country-chip__latency--medium'
                              : 'tachyon_dashboard-page__country-chip__latency--slow'
                          : '';
                      const showDivider = chipsMode === 'smart_top' && idx === 3 && arr.length > 4;
                      return (
                        <Fragment key={g.code}>
                          {showDivider && (
                            <span
                              class="tachyon_dashboard-page__country-chip-divider"
                              title={tr('Остальные страны', 'Other countries')}
                            />
                          )}
                          <button
                            type="button"
                            class={`tachyon_dashboard-page__country-chip${
                              activeCountry === g.code
                                ? ' tachyon_dashboard-page__country-chip--active'
                                : ''
                            }`}
                            onClick={() =>
                              setActiveCountry((cur) => (cur === g.code ? 'ALL' : g.code))
                            }
                          >
                            <span class="tachyon_dashboard-page__country-chip__flag">
                              {countryCodeToFlag(g.code)}
                            </span>
                            <span class="tachyon_dashboard-page__country-chip__name">
                              {countryDisplayName(g.code)}
                            </span>
                            <span class="tachyon_dashboard-page__country-chip__count tabnum">
                              {g.count}
                            </span>
                            {g.bestLatency > 0 && (
                              <span class={`tachyon_dashboard-page__country-chip__latency ${latClass} tabnum`}>
                                {g.bestLatency}ms
                              </span>
                            )}
                          </button>
                        </Fragment>
                      );
                    })}
                </div>
              </div>
            )}
          </div>
        )}

        {filteredMembers.length === 0 ? (
          <div class="ty-muted" style={{ fontSize: '12.5px', padding: '8px 0' }}>
            {tr('Нет доступных серверов в этой секции', 'No servers available in this section')}
          </div>
        ) : (
          <div class="ty-stack" style={{ gap: '8px' }}>
            {groupedMembers.map((grp) => {
              const isCollapsed = !hasActiveCountryOrRegionFilter && collapsedGroups.has(grp.key);
              const showHeader = groupedMembers.length > 1 || Boolean(grp.meta);
              return (
                <div key={grp.key} class="tachyon_dashboard-page__source-group">
                  {showHeader && renderSubscriptionHeader(grp.key, grp.meta, grp.items)}
                  {!isCollapsed &&
                    grp.items.length > 0 &&
                    (nodesView === 'table' ? (
                      renderNodesTable(grp.items)
                    ) : (
                      <div
                        class={`tachyon_dashboard-page__outbound-grid${
                          hoverFrozen ? ' is-hover-frozen' : ''
                        }`}
                        onMouseEnter={() => setHoverFrozen(true)}
                        onMouseLeave={() => setHoverFrozen(false)}
                      >
                        {grp.items.map(renderOutboundTile)}
                      </div>
                    ))}
                </div>
              );
            })}
          </div>
        )}
      </div>
    );
  };

  const renderConditionsPane = () => (
    <div class="tachyon-sec-modal__conditions-pane">
      <div class="tachyon-sec-modal__group">
        <h4 class="tachyon-sec-modal__group-title">
          {tr('Условия маршрутизации и правила трафика', 'Routing Conditions & Traffic Rules')}
        </h4>
        {section.conditionSummaries.length === 0 && section.directRuleGroups.length === 0 ? (
          <div class="tachyon-sec-modal__card">
            <span class="tachyon-sec-modal__empty-hint">
              {tr(
                'Фильтры доменов не заданы — секция срабатывает по приоритету.',
                'No domain filters — matches by section priority.',
              )}
            </span>
          </div>
        ) : (
          <div class="ty-stack" style={{ gap: '8px' }}>
            {section.conditionSummaries.map((cond) => (
              <div key={cond.id} class="tachyon-sec-modal__card">
                <div class="tachyon-sec-modal__card-head">
                  <div class="tachyon-sec-modal__card-title-row">
                    {cond.negated && (
                      <span class="tachyon-sec-modal__badge-type tachyon-sec-modal__badge-type--neg">
                        NOT (!)
                      </span>
                    )}
                    <span class="tachyon-sec-modal__badge-type">{cond.op}</span>
                    <strong class="tachyon-sec-modal__card-title">{cond.name}</strong>
                    <span class="tachyon-sec-modal__fact-k">({cond.type})</span>
                  </div>
                  <div class="tachyon-sec-modal__card-actions">
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() => (onOpenCondition ? onOpenCondition(cond.id) : onOpenRoutes())}
                    >
                      {tr('Открыть условие →', 'Open condition →')}
                    </button>
                  </div>
                </div>
                {cond.chips.length > 0 ? (
                  <div class="tachyon-sec-modal__chips">
                    {cond.chips.slice(0, 40).map((chip, idx) => (
                      <span key={`${cond.id}-${idx}`} class="tachyon-sec-modal__chip mono">
                        {chip}
                      </span>
                    ))}
                    {cond.chips.length > 40 && (
                      <span class="tachyon-sec-modal__chip">+{cond.chips.length - 40}</span>
                    )}
                  </div>
                ) : (
                  <div class="tachyon-sec-modal__empty-hint">
                    {tr('Условие активно', 'Condition active')}
                  </div>
                )}
              </div>
            ))}

            {section.directRuleGroups.map((grp) => (
              <div key={grp.label} class="tachyon-sec-modal__card">
                <div class="tachyon-sec-modal__card-head">
                  <div class="tachyon-sec-modal__card-title-row">
                    <span class="tachyon-sec-modal__badge-type">
                      {tr('Прямое правило', 'Direct Rule')}
                    </span>
                    <strong class="tachyon-sec-modal__card-title">{grp.label}</strong>
                    <span class="tachyon-sec-modal__fact-k tabnum">({grp.items.length})</span>
                  </div>
                </div>
                <div class="tachyon-sec-modal__chips">
                  {grp.items.slice(0, 40).map((v, idx) => (
                    <span key={`${grp.label}-${idx}`} class="tachyon-sec-modal__chip mono">
                      {v}
                    </span>
                  ))}
                  {grp.items.length > 40 && (
                    <span class="tachyon-sec-modal__chip">+{grp.items.length - 40}</span>
                  )}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      <div class="tachyon-sec-modal__group">
        <h4 class="tachyon-sec-modal__group-title">
          {tr('Балансировщики и политики отказа', 'Balancers & Failover Policies')}
        </h4>
        {section.autoGroups.length === 0 && section.balancerSummaries.length === 0 ? (
          <div class="tachyon-sec-modal__card">
            <span class="tachyon-sec-modal__empty-hint">
              {tr(
                'Используется прямой или ручной выбор узла (без групп URLTest / Priority).',
                'This section uses direct or manual node selection (no URLTest / Priority balancers attached).',
              )}
            </span>
          </div>
        ) : (
          <div class="ty-stack" style={{ gap: '8px' }}>
            {section.autoGroups.length > 0
              ? section.autoGroups.map((ag) => {
                  const activeMember = section.members.find((m) => m.tag === ag.activeTag);
                  const isSelected = isAutoGroupActive(ag);
                  return (
                    <div
                      key={ag.groupTag}
                      class={`tachyon-sec-modal__card${isSelected ? ' is-active' : ''}`}
                    >
                      <div class="tachyon-sec-modal__card-head">
                        <div class="tachyon-sec-modal__card-title-row">
                          <span class="tachyon-sec-modal__badge-type">
                            {ag.kind === 'urltest' ? <IconZap size={11} /> : <IconShield size={11} />}
                            <span>{ag.kind === 'urltest' ? 'URLTest' : 'Priority'}</span>
                          </span>
                          <strong class="tachyon-sec-modal__card-title" title={ag.displayName}>
                            {ag.displayName}
                          </strong>
                          {isSelected && (
                            <span class="tachyon-sec-modal__badge-active">
                              {tr('Активен', 'Active')}
                            </span>
                          )}
                        </div>
                        <div class="tachyon-sec-modal__card-actions">
                          {!isSelected && (
                            <button
                              type="button"
                              class="btn btn-sm"
                              onClick={() => onSelectNode(section.id, ag.groupTag)}
                            >
                              {tr('Выбрать', 'Select')}
                            </button>
                          )}
                          <button
                            type="button"
                            class="btn btn-sm"
                            onClick={() => onOpenAutoGroupDetails(section, ag)}
                          >
                            {tr('Детали и узлы →', 'Details & nodes →')}
                          </button>
                        </div>
                      </div>
                      <div class="tachyon-sec-modal__facts">
                        <span class="tachyon-sec-modal__fact">
                          <span class="tachyon-sec-modal__fact-k">{tr('Выбранный узел', 'Selected node')}: </span>
                          <strong>{activeMember?.label || ag.activeTag || '—'}</strong>
                        </span>
                        <span class="tachyon-sec-modal__fact tabnum">
                          <span class="tachyon-sec-modal__fact-k">{tr('Узлов в группе', 'Group nodes')}: </span>
                          <strong>{ag.outbounds.length}</strong>
                        </span>
                        {ag.interval && (
                          <span class="tachyon-sec-modal__fact">
                            <span class="tachyon-sec-modal__fact-k">{tr('Интервал', 'Interval')}: </span>
                            <strong>{ag.interval}</strong>
                          </span>
                        )}
                        {ag.tolerance !== undefined && (
                          <span class="tachyon-sec-modal__fact tabnum">
                            <span class="tachyon-sec-modal__fact-k">{tr('Допуск', 'Tolerance')}: </span>
                            <strong>{ag.tolerance} ms</strong>
                          </span>
                        )}
                      </div>
                    </div>
                  );
                })
              : section.balancerSummaries.map((bal) => (
                  <div key={bal.id} class="tachyon-sec-modal__card" data-balancer-summary={bal.id}>
                    <div class="tachyon-sec-modal__card-head">
                      <div class="tachyon-sec-modal__card-title-row">
                        <span class="tachyon-sec-modal__badge-type">
                          <IconShield size={11} />
                          <span>{bal.type}</span>
                        </span>
                        <strong class="tachyon-sec-modal__card-title">{bal.name}</strong>
                      </div>
                      <div class="tachyon-sec-modal__card-actions">
                        <button
                          type="button"
                          class="btn btn-sm"
                          onClick={onOpenRoutes}
                        >
                          {tr('Настроить →', 'Configure →')}
                        </button>
                      </div>
                    </div>
                    <div class="tachyon-sec-modal__facts">
                      {bal.activeTag && (
                        <span class="tachyon-sec-modal__fact">
                          <span class="tachyon-sec-modal__fact-k">{tr('Выбранный узел', 'Selected node')}: </span>
                          <strong>{bal.activeTag}</strong>
                        </span>
                      )}
                      <span class="tachyon-sec-modal__fact tabnum">
                        <span class="tachyon-sec-modal__fact-k">{tr('Узлов в группе', 'Group nodes')}: </span>
                        <strong>{bal.nodesCount}</strong>
                      </span>
                      {bal.interval && (
                        <span class="tachyon-sec-modal__fact">
                          <span class="tachyon-sec-modal__fact-k">{tr('Интервал', 'Interval')}: </span>
                          <strong>{bal.interval}</strong>
                        </span>
                      )}
                      {bal.tolerance !== undefined && (
                        <span class="tachyon-sec-modal__fact tabnum">
                          <span class="tachyon-sec-modal__fact-k">{tr('Допуск', 'Tolerance')}: </span>
                          <strong>{bal.tolerance} ms</strong>
                        </span>
                      )}
                    </div>
                  </div>
                ))}
          </div>
        )}
      </div>
    </div>
  );

  return (
    <div class="tachyon-sec-accordion__inner" data-section-accordion-inner={section.id}>
      <div class="tachyon-sec-accordion__header">
        <div class="tachyon-sec-accordion__tabs" role="tablist">
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === 'nodes'}
            class={`tachyon-sec-accordion__tab-btn${activeTab === 'nodes' ? ' is-active' : ''}`}
            data-accordion-tab="nodes"
            onClick={() => setActiveTab('nodes')}
          >
            {isServiceSection
              ? tr('Статус секции', 'Section status')
              : tr('Узлы и балансировщики', 'Nodes & Balancers')}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === 'conditions'}
            class={`tachyon-sec-accordion__tab-btn${activeTab === 'conditions' ? ' is-active' : ''}`}
            data-accordion-tab="conditions"
            onClick={() => setActiveTab('conditions')}
          >
            {tr('Условия и правила', 'Conditions & Rules')}
          </button>
        </div>

        <div class="tachyon-sec-accordion__actions">
          {activeTab === 'nodes' && !isServiceSection && section.members.length > 0 && (
            <div class="tachyon-nodes-view-switch" role="group">
              <button
                type="button"
                class={`tachyon-nodes-view-switch__btn${nodesView === 'table' ? ' is-active' : ''}`}
                aria-pressed={nodesView === 'table'}
                data-nodes-view-btn="table"
                onClick={() => switchNodesView('table')}
              >
                <IconList size={12} />
                <span>{tr('Таблица', 'Table')}</span>
              </button>
              <button
                type="button"
                class={`tachyon-nodes-view-switch__btn${nodesView === 'tiles' ? ' is-active' : ''}`}
                aria-pressed={nodesView === 'tiles'}
                data-nodes-view-btn="tiles"
                onClick={() => switchNodesView('tiles')}
              >
                <IconLayout size={12} />
                <span>{tr('Плитки', 'Tiles')}</span>
              </button>
            </div>
          )}

          {activeTab === 'nodes' && section.subscriptionSourceCount > 0 && (
            <button
              type="button"
              class="btn btn-sm tachyon-sec-accordion__action-btn"
              disabled={subRefreshingId !== null}
              onClick={() => onRefreshSubs(section.id)}
            >
              <IconRefresh size={12} className={subRefreshingId !== null ? 'ty-spin' : undefined} />
              <span>{tr('Обновить подписки', 'Refresh subs')}</span>
            </button>
          )}

          {activeTab === 'nodes' && !isServiceSection && (
            <button
              type="button"
              class="btn btn-sm tachyon-sec-accordion__action-btn dashboard-sections-grid-item-test-latency"
              disabled={latencyFetching}
              onClick={() => onTestSectionLatency(section)}
            >
              <IconZap size={12} className={latencyFetching ? 'ty-spin' : undefined} />
              <span>{tr('Проверить задержку', 'Test latency')}</span>
            </button>
          )}

          {!inModal && onOpenInModal && (
            <button
              type="button"
              class="btn btn-sm tachyon-sec-accordion__action-btn tachyon-sec-accordion__action-btn--sm"
              title={tr('Открыть в окне', 'Open in modal')}
              aria-label={tr('Открыть в окне', 'Open in modal')}
              data-open-section-inspector={section.id}
              onClick={() => onOpenInModal(section)}
            >
              <IconArrowUpRight size={12} />
            </button>
          )}

          {!inModal && (
            <button
              type="button"
              class="btn btn-sm tachyon-sec-accordion__action-btn tachyon-sec-accordion__action-btn--sm"
              title={tr('Настроить', 'Configure')}
              aria-label={tr('Настроить', 'Configure')}
              data-configure-section={section.id}
              onClick={() => (onEditSection ? onEditSection(section) : onOpenRoutes())}
            >
              <IconSettings size={12} />
            </button>
          )}
        </div>
      </div>

      {/* @tachyon-full-only:start */}
      {tempOverride && (
        <div class="tachyon-temp-override-banner" data-temp-override-banner={section.id}>
          <span class="ty-row" style={{ gap: '6px' }}>
            <IconClock size={13} />
            <span>
              {tr('Временное закрепление:', 'Temporary override:')}{' '}
              <strong>{tempOverride.target_tag}</strong> ·{' '}
              <span class="tabnum">{formatRemainingTtl(tempOverride.remaining_secs)}</span>
              {tempOverride.revert_tag ? ` → ${tempOverride.revert_tag}` : ''}
            </span>
          </span>
          {onClearTempOverride && (
            <button
              type="button"
              class="btn btn-sm"
              data-clear-temp-override={section.id}
              onClick={() => onClearTempOverride(section.id)}
            >
              {tr('Отменить', 'Cancel')}
            </button>
          )}
        </div>
      )}
      {/* @tachyon-full-only:end */}

      {activeTab === 'nodes' ? renderNodesPane() : renderConditionsPane()}
    </div>
  );
}
