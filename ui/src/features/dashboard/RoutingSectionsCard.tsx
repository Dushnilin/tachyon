import { useEffect, useState } from 'preact/hooks';
import {
  IconEye,
  IconRefresh,
  IconSliders,
  IconWarning,
  IconZap,
} from '../../components/Icons';
import { FaviconImg, buildFaviconUrls, renderServiceGlyph } from '../../helpers/brandGlyphs';
import { tr } from '../../i18n';
import {
  formatRemainingTtl,
  latencyTone,
  prettyBytes,
  type AutoGroupInfo,
  type DashboardSectionItem,
  type DashboardSectionTypeFilter,
  type PolicyOrderWarning,
  type SectionMemberItem,
  type TempOverrideEntry,
} from './helpers';
import type { SectionAccordionProps } from './SectionAccordion';

let cachedSectionAccordion: ((props: SectionAccordionProps) => preact.JSX.Element) | null = null;

function LazySectionAccordion(props: SectionAccordionProps) {
  const [Comp, setComp] = useState<((p: SectionAccordionProps) => preact.JSX.Element) | null>(
    () => cachedSectionAccordion,
  );

  useEffect(() => {
    if (Comp) return;
    let active = true;
    void import('./SectionAccordion').then((mod) => {
      cachedSectionAccordion = mod.SectionAccordion;
      if (active) setComp(() => mod.SectionAccordion);
    });
    return () => {
      active = false;
    };
  }, [Comp]);

  if (!Comp) {
    return <div class="ty-skeleton" style={{ height: '96px', margin: '10px' }} />;
  }
  return <Comp {...props} />;
}

export interface RoutingSectionsCardProps {
  sections: DashboardSectionItem[];
  typeFilter: DashboardSectionTypeFilter;
  showHidden: boolean;
  testingAll: boolean;
  viewMode?: string;
  expandedIds?: Set<string>;
  policyWarning?: PolicyOrderWarning | null;
  movingPolicy?: boolean;
  tempOverrides?: TempOverrideEntry[];
  selectorSwitchingTag?: string | null;
  exitProbes?: Map<string, { loading?: boolean; country?: string; ip?: string; error?: string }>;
  latencyFetchingId?: string | null;
  subRefreshingId?: string | null;
  onToggleExpand?: (sectionId: string) => void;
  onMovePolicySectionsAbove?: (warning: PolicyOrderWarning) => void;
  onOpenSectionTypes: () => void;
  onToggleShowHidden: () => void;
  onTestAll: () => void;
  onOpenStrategyModal: (section: DashboardSectionItem, group?: AutoGroupInfo) => void;
  onTestSectionLatency: (section: DashboardSectionItem) => void;
  onTestNodeLatency?: (sectionId: string, tag: string) => void;
  onSelectNode?: (sectionId: string, tag: string) => void;
  onRefreshSubs?: (sectionId: string, sourceId?: string) => void;
  onCopyNodeLink?: (sectionId: string, tag: string) => void;
  onPinSites?: (section: DashboardSectionItem, member: SectionMemberItem) => void;
  onTempOverride?: (section: DashboardSectionItem, member: SectionMemberItem) => void;
  onClearTempOverride?: (sectionId: string) => void;
  onProbeExitCountry?: (tag: string) => void;
  onOpenInModal?: (section: DashboardSectionItem) => void;
  onEditSection?: (section: DashboardSectionItem) => void;
  onOpenCondition?: (condId: string) => void;
  onOpenRoutes: () => void;
  onEditSectionIcon?: (section: DashboardSectionItem) => void;
}

function SvgBox({
  color,
  size = 18,
  children,
}: {
  color: string;
  size?: number;
  children: preact.ComponentChildren;
}) {
  return (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill="none"
      stroke={color}
      stroke-width="1.85"
      stroke-linecap="round"
      stroke-linejoin="round"
      style={{ flexShrink: 0, display: 'block' }}
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

function sectionFallbackGlyph(section: DashboardSectionItem) {
  for (const c of [section.icon ?? '', section.name, section.label]) {
    const svg = renderServiceGlyph(c, 18);
    if (svg) return svg;
  }
  if (section.icon?.toLowerCase() === 'zap' || section.category === 'dpi') {
    return (
      <SvgBox color="var(--warn, #ff9f0a)" size={16}>
        <polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2" />
      </SvgBox>
    );
  }
  if (section.category === 'block') {
    return (
      <SvgBox color="var(--danger, #ff453a)" size={16}>
        <circle cx="12" cy="12" r="10" />
        <line x1="4.93" y1="4.93" x2="19.07" y2="19.07" />
      </SvgBox>
    );
  }
  if (section.category === 'direct') {
    return (
      <SvgBox color="var(--success, #30d158)" size={16}>
        <line x1="5" y1="12" x2="19" y2="12" />
        <polyline points="12 5 19 12 12 19" />
      </SvgBox>
    );
  }
  return (
    <SvgBox color={section.category === 'dns' ? 'var(--accent-text, #409cff)' : '#0a84ff'} size={16}>
      <circle cx="12" cy="12" r="10" />
      <line x1="2" y1="12" x2="22" y2="12" />
      <path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z" />
    </SvgBox>
  );
}

function SectionGlyph({ section }: { section: DashboardSectionItem }) {
  const dom = section.iconDomain?.trim();
  if (dom) {
    const brand = renderServiceGlyph(dom, 18);
    if (brand) return brand;
    if (buildFaviconUrls(dom).length > 0) {
      return <FaviconImg domain={dom} size={18} fallback={sectionFallbackGlyph(section)} />;
    }
  }
  return sectionFallbackGlyph(section);
}

function InfoCircleSvg() {
  return (
    <svg
      viewBox="0 0 24 24"
      width={12}
      height={12}
      fill="none"
      stroke="currentColor"
      stroke-width="2"
      stroke-linecap="round"
      stroke-linejoin="round"
      aria-hidden="true"
    >
      <circle cx="12" cy="12" r="10" />
      <line x1="12" y1="16" x2="12" y2="12" />
      <line x1="12" y1="8" x2="12.01" y2="8" />
    </svg>
  );
}

export function RoutingSectionsCard({
  sections,
  typeFilter,
  showHidden,
  testingAll,
  viewMode = 'rows',
  expandedIds,
  policyWarning,
  movingPolicy = false,
  tempOverrides,
  selectorSwitchingTag = null,
  exitProbes,
  latencyFetchingId = null,
  subRefreshingId = null,
  onToggleExpand,
  onMovePolicySectionsAbove,
  onOpenSectionTypes,
  onToggleShowHidden,
  onTestAll,
  onOpenStrategyModal,
  onTestSectionLatency,
  onTestNodeLatency,
  onSelectNode,
  onRefreshSubs,
  onCopyNodeLink,
  onPinSites,
  onTempOverride,
  onClearTempOverride,
  onProbeExitCountry,
  onOpenInModal,
  onEditSection,
  onOpenCondition,
  onOpenRoutes,
  onEditSectionIcon,
}: RoutingSectionsCardProps) {
  const hiddenCount = sections.filter((s) => s.hidden).length;
  const typeFilteredCount = sections.filter(
    (s) => !typeFilter[s.category] && (showHidden || !s.hidden),
  ).length;
  const visibleSections = sections.filter(
    (s) => Boolean(typeFilter[s.category]) && (showHidden || !s.hidden),
  );
  const hasTestableSections = sections.some((s) => s.category === 'proxy' && s.members.length > 0);

  const findTempOverride = (sec: DashboardSectionItem): TempOverrideEntry | null =>
    tempOverrides?.find(
      (item) =>
        item.section_id === sec.id ||
        item.section_id === sec.name ||
        `sel-${item.section_id}` === sec.id,
    ) ?? null;

  const handleRowActivate = (sec: DashboardSectionItem) => {
    if (onToggleExpand) {
      onToggleExpand(sec.id);
    } else if (onOpenInModal) {
      onOpenInModal(sec);
    } else if (sec.strategyType === 'urltest' || sec.strategyType === 'priority') {
      onOpenStrategyModal(sec);
    } else {
      onOpenRoutes();
    }
  };

  const renderTempOverridePill = (sec: DashboardSectionItem) => {
    const ov = findTempOverride(sec);
    if (!ov) return null;
    return (
      <span
        class="tachyon-temp-override-pill"
        data-temp-override-row-pill={ov.section_id}
        title={tr(
          `Временный маршрут до авто-возврата (${ov.revert_tag || 'авто'})`,
          `Temporary route before auto-revert (${ov.revert_tag || 'auto'})`,
        )}
        onClick={(ev) => ev.stopPropagation()}
      >
        <span>
          ⏱ {ov.target_tag} · {formatRemainingTtl(ov.remaining_secs)}
        </span>
        {onClearTempOverride && (
          <button
            type="button"
            class="tachyon-temp-override-pill__revert"
            data-action="revert-temp-override"
            onClick={(ev) => {
              ev.stopPropagation();
              onClearTempOverride(ov.section_id);
            }}
          >
            {tr('Вернуть', 'Revert')}
          </button>
        )}
      </span>
    );
  };

  const renderAccordion = (section: DashboardSectionItem) => {
    if (!expandedIds?.has(section.id)) return null;
    return (
      <div
        class="tachyon-routing-row__accordion"
        data-section-accordion={section.id}
        onClick={(ev) => ev.stopPropagation()}
      >
        <LazySectionAccordion
          section={section}
          showHidden={showHidden}
          selectorSwitchingTag={selectorSwitchingTag}
          tempOverride={findTempOverride(section)}
          exitProbes={exitProbes}
          latencyFetching={latencyFetchingId === section.id}
          subRefreshingId={subRefreshingId}
          onSelectNode={(secId, tag) => onSelectNode?.(secId, tag)}
          onTestSectionLatency={(sec) => onTestSectionLatency(sec)}
          onTestNodeLatency={(secId, tag) => onTestNodeLatency?.(secId, tag)}
          onRefreshSubs={(secId, srcId) => onRefreshSubs?.(secId, srcId)}
          onCopyNodeLink={(secId, tag) => onCopyNodeLink?.(secId, tag)}
          onPinSites={(sec, m) => onPinSites?.(sec, m)}
          onTempOverride={onTempOverride}
          onClearTempOverride={onClearTempOverride}
          onProbeExitCountry={(tag) => onProbeExitCountry?.(tag)}
          onOpenAutoGroupDetails={(sec, ag) => onOpenStrategyModal(sec, ag)}
          onOpenInModal={onOpenInModal}
          onEditSection={onEditSection}
          onOpenRoutes={onOpenRoutes}
          onOpenCondition={onOpenCondition}
        />
      </div>
    );
  };

  const renderIconButton = (section: DashboardSectionItem) => {
    const isMain = `${section.name} ${section.label}`.toLowerCase().includes('main') || `${section.name} ${section.label}`.toLowerCase().includes('основн');
    const bg = isMain ? 'rgba(10, 132, 255, 0.12)' : 'var(--hover)';
    return (
      <button
        type="button"
        class="tachyon-routing-row__icon is-clickable"
        data-section-icon={section.icon || undefined}
        data-section-icon-domain={section.iconDomain || undefined}
        style={{ background: bg, border: '1px solid var(--border)' }}
        title={section.iconDomain || (onEditSectionIcon ? tr('Изменить иконку секции', 'Change section icon') : undefined)}
        aria-label={onEditSectionIcon ? `${tr('Иконка', 'Icon')} ${section.label}` : undefined}
        onClick={(ev) => {
          ev.stopPropagation();
          onEditSectionIcon?.(section);
        }}
      >
        <span class="tachyon-routing-row__icon-inner">
          <SectionGlyph section={section} />
        </span>
      </button>
    );
  };

  const renderEngineBadges = (section: DashboardSectionItem) => {
    if (section.category === 'dpi') {
      return (
        <span class="tachyon-routing-row__engine-badge tachyon-routing-row__engine-badge--dpi">
          <IconZap size={10} />
          <span>Core Desync</span>
        </span>
      );
    }
    if (section.category === 'direct') {
      return (
        <span class="tachyon-routing-row__engine-badge tachyon-routing-row__engine-badge--transport">
          WAN
        </span>
      );
    }
    if (section.category === 'dns') {
      return (
        <span class="tachyon-routing-row__engine-badge tachyon-routing-row__engine-badge--transport">
          DNS
        </span>
      );
    }
    if (section.category === 'block') {
      return (
        <span class="tachyon-routing-row__engine-badge tachyon-routing-row__engine-badge--dpi">
          Reject
        </span>
      );
    }
    return (
      <>
        {section.protocolBadge && (
          <span class="tachyon-routing-row__engine-badge tachyon-routing-row__engine-badge--proxy">
            {section.protocolBadge}
          </span>
        )}
        {section.extraCount > 0 && (
          <span class="tachyon-routing-row__engine-badge tachyon-routing-row__engine-badge--transport tabnum">
            +{section.extraCount}
          </span>
        )}
        {section.transportBadges.map((trBadge) => (
          <span
            key={trBadge}
            class="tachyon-routing-row__engine-badge tachyon-routing-row__engine-badge--transport"
          >
            {trBadge}
          </span>
        ))}
      </>
    );
  };

  const renderLatencyBtn = (section: DashboardSectionItem) => {
    const isServiceNode = section.category !== 'proxy';
    const tone = latencyTone(section.latencyMs);
    const cls = isServiceNode
      ? 'tachyon-routing-row__ping--led'
      : tone === 'ok'
        ? 'tachyon-routing-row__ping tachyon-routing-row__ping--fast'
        : tone === 'warn'
          ? 'tachyon-routing-row__ping tachyon-routing-row__ping--medium'
          : tone === 'danger'
            ? 'tachyon-routing-row__ping tachyon-routing-row__ping--slow'
            : 'tachyon-routing-row__ping tachyon-routing-row__ping--neutral';
    return (
      <button
        type="button"
        class={cls}
        data-row-metric="latency"
        title={
          isServiceNode
            ? tr('Работает', 'Running')
            : tr('Нажмите для проверки задержки секции', 'Click to test section latency')
        }
        onClick={(ev) => {
          ev.stopPropagation();
          if (!isServiceNode && onTestSectionLatency) {
            onTestSectionLatency(section);
          } else if (onToggleExpand) {
            onToggleExpand(section.id);
          } else if (onOpenInModal) {
            onOpenInModal(section);
          } else {
            onOpenRoutes();
          }
        }}
      >
        <span class="tachyon-routing-row__status-dot is-online" />
        {!isServiceNode && <span>{section.latencyMs > 0 ? `${section.latencyMs} ms` : '—'}</span>}
      </button>
    );
  };

  const renderStrategy = (section: DashboardSectionItem) => {
    const isInteractive = section.strategyType === 'urltest' || section.strategyType === 'priority';
    if (!isInteractive) {
      return <span class="tachyon-routing-row__selector-pill">{section.strategyLabel}</span>;
    }
    return (
      <button
        type="button"
        class="tachyon-routing-row__selector-pill is-interactive tachyon-strategy-btn"
        title={tr('Нажмите для просмотра деталей автовыбора', 'Click to inspect auto-selection details')}
        onClick={(ev) => {
          ev.stopPropagation();
          onOpenStrategyModal(section);
        }}
      >
        <span>{section.strategyLabel}</span>
        <InfoCircleSvg />
      </button>
    );
  };

  return (
    <div class="tachyon-routing-sections-block" data-sections-view={viewMode}>
      <div class="tachyon-routing-sections-block__header">
        <h3 class="tachyon-routing-sections-block__title">{tr('Секции маршрутизации', 'Routing sections')}</h3>
        <div class="tachyon-routing-sections-block__actions">
          <button
            type="button"
            id="dashboard-section-types-filter-button"
            class="btn btn-sm"
            title={
              typeFilteredCount > 0
                ? tr(
                    `Скрыто фильтром типов: ${typeFilteredCount} (Bypass/DNS/Block). Нажмите, чтобы включить отображение.`,
                    `Hidden by type filter: ${typeFilteredCount} (Bypass/DNS/Block). Click to toggle visibility.`,
                  )
                : tr('Типы секций', 'Section Types')
            }
            onClick={onOpenSectionTypes}
          >
            <IconSliders size={13} />
            <span>
              {typeFilteredCount > 0
                ? `${tr('Типы секций', 'Section Types')} (${typeFilteredCount})`
                : tr('Типы секций', 'Section Types')}
            </span>
          </button>

          {(hiddenCount > 0 || showHidden) && (
            <button
              type="button"
              id="dashboard-toggle-hidden-button"
              class={`btn btn-sm${showHidden ? ' btn-primary' : ''}`}
              title={showHidden ? tr('Спрятать скрытые', 'Hide hidden') : tr('Показать скрытые', 'Show hidden')}
              aria-pressed={showHidden}
              onClick={onToggleShowHidden}
            >
              <IconEye size={13} />
              <span>
                {showHidden
                  ? tr('Спрятать скрытые', 'Hide hidden')
                  : `${tr('Показать скрытые', 'Show hidden')} (${hiddenCount})`}
              </span>
            </button>
          )}

          {hasTestableSections && (
            <button
              type="button"
              id="dashboard-test-all-sections-button"
              class="btn btn-sm"
              disabled={testingAll}
              onClick={onTestAll}
            >
              <IconRefresh size={13} className={testingAll ? 'ty-spin' : undefined} />
              <span>
                {testingAll
                  ? tr('Проверка всех секций...', 'Testing all sections...')
                  : tr('Проверить все секции', 'Test all sections')}
              </span>
            </button>
          )}
        </div>
      </div>

      {policyWarning && (
        <div class="tachyon-section-order-warning" data-section-order-warning="1" role="status">
          <div class="tachyon-section-order-warning__icon">
            <IconWarning size={15} />
          </div>
          <div class="tachyon-section-order-warning__body">
            <div class="tachyon-section-order-warning__title">
              {tr(
                'Нарушен приоритет секций Block / Bypass',
                'Block / Bypass section priority violated',
              )}
            </div>
            <div class="tachyon-section-order-warning__desc">
              {tr(
                `Секции ${policyWarning.misplacedLabels.join(', ')} находятся ниже «${policyWarning.firstRoutingLabel}» и могут не срабатывать.`,
                `Sections ${policyWarning.misplacedLabels.join(', ')} sit below "${policyWarning.firstRoutingLabel}" and may be shadowed.`,
              )}
            </div>
          </div>
          <div class="tachyon-section-order-warning__actions">
            {onMovePolicySectionsAbove && (
              <button
                type="button"
                class="tachyon-section-order-warning__btn tachyon-section-order-warning__btn--primary"
                data-section-order-move-above="1"
                disabled={movingPolicy}
                onClick={() => onMovePolicySectionsAbove(policyWarning)}
              >
                {movingPolicy
                  ? tr('Перемещение...', 'Moving...')
                  : tr('Поднять выше', 'Move above')}
              </button>
            )}
            <button
              type="button"
              class="tachyon-section-order-warning__btn"
              data-section-order-to-sections="1"
              onClick={onOpenRoutes}
            >
              {tr('К секциям', 'To sections')}
            </button>
          </div>
        </div>
      )}

      {visibleSections.length === 0 ? (
        <div class="ty-muted" style={{ fontSize: '12.5px', padding: '8px 0' }}>
          {tr('Нет секций, соответствующих выбранным типам', 'No routing sections match the selected filters')}
        </div>
      ) : viewMode === 'cards_grid' ? (
        <div class="tachyon-section-grid">
          {visibleSections.map((section) => {
            const expanded = Boolean(expandedIds?.has(section.id));
            return (
              <div key={section.id} class="tachyon-section-accordion-wrap" style={{ gridColumn: expanded ? '1 / -1' : undefined }}>
                <div
                  class={`tachyon-routing-bento-card${section.hidden ? ' is-hidden' : ''}${expanded ? ' is-expanded' : ''}`}
                  data-section-id={section.id}
                  onClick={() => handleRowActivate(section)}
                >
                  <div class="ty-row" style={{ justifyContent: 'space-between', gap: '8px' }}>
                    <div class="ty-row" style={{ gap: '8px', minWidth: 0 }}>
                      {renderIconButton(section)}
                      <strong class="tachyon-routing-row__name">{section.label}</strong>
                    </div>
                    {renderLatencyBtn(section)}
                  </div>
                  <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px' }}>
                    {renderTempOverridePill(section)}
                    {renderEngineBadges(section)}
                    {renderStrategy(section)}
                  </div>
                  {!section.hideTrafficAndConns && (
                    <div class="tachyon-section-card__foot tabnum">
                      <span>↓ {prettyBytes(section.download)} / ↑ {prettyBytes(section.upload)}</span>
                      <span>{section.connections} {tr('соед.', 'conns')}</span>
                    </div>
                  )}
                </div>
                {renderAccordion(section)}
              </div>
            );
          })}
        </div>
      ) : viewMode === 'compact_tiles' ? (
        <div class="tachyon-section-tiles">
          {visibleSections.map((section) => {
            const expanded = Boolean(expandedIds?.has(section.id));
            return (
              <div key={section.id} class="tachyon-section-accordion-wrap" style={{ gridColumn: expanded ? '1 / -1' : undefined }}>
                <button
                  type="button"
                  class={`tachyon-routing-compact-tile${section.hidden ? ' is-hidden' : ''}${expanded ? ' is-expanded' : ''}`}
                  style={{ width: '100%' }}
                  data-section-id={section.id}
                  onClick={() => handleRowActivate(section)}
                >
                  <span class="ty-row" style={{ gap: '6px', minWidth: 0, flex: '1 1 auto', overflow: 'hidden' }}>
                    <span class="tachyon-routing-row__icon">
                      <SectionGlyph section={section} />
                    </span>
                    <strong class="tachyon-routing-row__name">{section.label}</strong>
                  </span>
                  {renderLatencyBtn(section)}
                </button>
                {renderAccordion(section)}
              </div>
            );
          })}
        </div>
      ) : viewMode === 'protocol_matrix' ? (
        <div class="tachyon-routing-sections-list--matrix">
          {visibleSections.map((section) => {
            const expanded = Boolean(expandedIds?.has(section.id));
            return (
              <div
                key={section.id}
                class="tachyon-section-accordion-wrap"
                style={{ gridColumn: expanded ? '1 / -1' : undefined }}
              >
                <div
                  class={`tachyon-routing-matrix-card${section.hidden ? ' is-dashboard-hidden' : ''}${expanded ? ' is-expanded' : ''}`}
                  data-section-id={section.id}
                  onClick={() => handleRowActivate(section)}
                >
                  <div class="tachyon-routing-matrix-card__left">
                    {renderIconButton(section)}
                    <div class="tachyon-routing-matrix-card__info">
                      <div class="tachyon-routing-row__title-line">
                        <span class="tachyon-routing-row__name">{section.label}</span>
                        <span class="tachyon-routing-row__status-dot is-online" />
                        {renderTempOverridePill(section)}
                        {renderEngineBadges(section)}
                      </div>
                      <div class="tachyon-routing-matrix-card__node">
                        <span>{section.col2Value}</span>
                        <span class="tachyon-routing-matrix-card__sep">•</span>
                        <span class="tachyon-routing-matrix-card__sel">{renderStrategy(section)}</span>
                      </div>
                    </div>
                  </div>
                  <div class="tachyon-routing-matrix-card__right">
                    {!section.hideTrafficAndConns && (
                      <div class="tachyon-routing-matrix-card__stats tabnum">
                        <strong class="tachyon-routing-matrix-card__traffic">
                          {prettyBytes(section.download + section.upload)}
                        </strong>
                        <span class="tachyon-routing-matrix-card__conns">
                          {section.connections} {tr('соед.', 'conns')}
                        </span>
                      </div>
                    )}
                    {renderLatencyBtn(section)}
                  </div>
                </div>
                {renderAccordion(section)}
              </div>
            );
          })}
        </div>
      ) : (
        <div class="tachyon-section-list">
          {visibleSections.map((section) => {
            const totalTraffic = section.download + section.upload;
            const hasMobileNode = !section.hideTrafficAndConns && section.category !== 'dpi';
            const expanded = Boolean(expandedIds?.has(section.id));
            return (
              <div key={section.id} class="tachyon-section-accordion-wrap">
                <div
                  class={`tachyon-routing-row${hasMobileNode ? ' tachyon-routing-row--has-mobile-node' : ''}${section.hidden ? ' is-hidden' : ''}${expanded ? ' is-expanded' : ''}`}
                  data-section-id={section.id}
                  aria-expanded={expanded}
                  onClick={() => handleRowActivate(section)}
                >
                  {/* Col 1: Icon + Title + Status Dot + Badges + Subtitle */}
                  <div class="tachyon-routing-row__identity">
                    {renderIconButton(section)}
                    <div class="tachyon-routing-row__titles">
                      <div class="tachyon-routing-row__title-line">
                        <span class="tachyon-routing-row__name">{section.label}</span>
                        <span class="tachyon-routing-row__status-dot is-online" />
                        {section.hidden && (
                          <span class="badge badge-off tachyon-outbound-mini-badge">
                            {tr('Скрыто', 'Hidden')}
                          </span>
                        )}
                        {renderTempOverridePill(section)}
                        {renderEngineBadges(section)}
                      </div>
                      {hasMobileNode && (
                        <div class="tachyon-routing-row__mobile-node">
                          <span class="tachyon-routing-row__mobile-server">{section.col2Value}</span>
                          <span class="tachyon-routing-row__mobile-sep">•</span>
                          <span class="tachyon-routing-row__mobile-sel">{section.strategyLabel}</span>
                        </div>
                      )}
                      <div class="tachyon-routing-row__subtitle">{section.subtitle}</div>
                    </div>
                  </div>

                  {/* Col 2: Engine / Server */}
                  <div class="tachyon-routing-row__col">
                    <span class="tachyon-routing-row__col-label">{section.col2Label}</span>
                    <span class="tachyon-routing-row__col-value" title={section.col2Value}>
                      {section.col2Value}
                    </span>
                  </div>

                  {/* Col 3: Strategy / Selector */}
                  <div class="tachyon-routing-row__col">
                    <span class="tachyon-routing-row__col-label">{section.col3Label}</span>
                    {renderStrategy(section)}
                  </div>

                  {/* Col 4: Traffic */}
                  {section.hideTrafficAndConns ? (
                    <div class="tachyon-routing-row__col tachyon-routing-row__col--empty" />
                  ) : (
                    <div
                      class="tachyon-routing-row__col tachyon-routing-row__col--num"
                      title={`↓ ${prettyBytes(section.download)} • ↑ ${prettyBytes(section.upload)}`}
                    >
                      <span class="tachyon-routing-row__col-label">{tr('Трафик', 'Traffic')}</span>
                      <span class="tachyon-routing-row__col-value tabnum">
                        {prettyBytes(totalTraffic)}
                      </span>
                    </div>
                  )}

                  {/* Col 5: Conns */}
                  {section.hideTrafficAndConns ? (
                    <div class="tachyon-routing-row__col tachyon-routing-row__col--empty" />
                  ) : (
                    <div class="tachyon-routing-row__col tachyon-routing-row__col--num">
                      <span class="tachyon-routing-row__col-label">{tr('Соед.', 'Conns')}</span>
                      <span class="tachyon-routing-row__col-value tabnum">
                        {section.connections}
                      </span>
                    </div>
                  )}

                  {/* Col 6: Latency pill + Chevron */}
                  <div class="tachyon-routing-row__right">
                    {renderLatencyBtn(section)}
                    <span
                      class={`tachyon-routing-row__chevron${expanded ? ' is-selected' : ''}`}
                      aria-hidden="true"
                    >
                      ›
                    </span>
                  </div>
                </div>
                {renderAccordion(section)}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
