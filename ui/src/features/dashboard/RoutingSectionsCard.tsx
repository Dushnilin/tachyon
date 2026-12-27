import {
  IconChevronRight,
  IconEye,
  IconGlobe,
  IconRefresh,
  IconShield,
  IconSliders,
  IconZap,
} from '../../components/Icons';
import { tr } from '../../i18n';
import {
  latencyTone,
  prettyBytes,
  type DashboardSectionItem,
  type DashboardSectionTypeFilter,
} from './helpers';

export interface RoutingSectionsCardProps {
  sections: DashboardSectionItem[];
  typeFilter: DashboardSectionTypeFilter;
  showHidden: boolean;
  testingAll: boolean;
  viewMode?: string;
  onOpenSectionTypes: () => void;
  onToggleShowHidden: () => void;
  onTestAll: () => void;
  onOpenStrategyModal: (section: DashboardSectionItem) => void;
  onOpenRoutes: () => void;
  onEditSectionIcon?: (section: DashboardSectionItem) => void;
}

function SectionCategoryIcon({ category }: { category: keyof DashboardSectionTypeFilter }) {
  if (category === 'dpi') return <IconZap size={15} />;
  if (category === 'direct' || category === 'dns') return <IconGlobe size={15} />;
  if (category === 'block') {
    return (
      <svg width={15} height={15} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
        <circle cx="12" cy="12" r="10" />
        <line x1="4.93" y1="4.93" x2="19.07" y2="19.07" />
      </svg>
    );
  }
  return <IconShield size={15} />;
}

export function RoutingSectionsCard({
  sections,
  typeFilter,
  showHidden,
  testingAll,
  viewMode = 'rows',
  onOpenSectionTypes,
  onToggleShowHidden,
  onTestAll,
  onOpenStrategyModal,
  onOpenRoutes,
  onEditSectionIcon,
}: RoutingSectionsCardProps) {
  const hiddenCount = sections.filter((s) => s.hidden).length;
  const visibleSections = sections.filter(
    (s) => Boolean(typeFilter[s.category]) && (showHidden || !s.hidden),
  );
  const hasTestableSections = sections.some((s) => s.category === 'proxy' || s.members.length > 0);

  const renderIconGlyph = (s: DashboardSectionItem) => {
    const ic = (s.icon ?? '').toLowerCase();
    if (ic === 'zap') return <IconZap size={15} />;
    if (ic === 'globe') return <IconGlobe size={15} />;
    if (ic === 'shield') return <IconShield size={15} />;
    if (s.iconDomain || ic) {
      return <strong style={{ fontSize: '11px' }} aria-hidden="true">{(s.iconDomain || ic).slice(0, s.iconDomain ? 1 : 2).toUpperCase()}</strong>;
    }
    return <SectionCategoryIcon category={s.category} />;
  };

  const renderIconButton = (section: DashboardSectionItem) => (
    <button
      type="button"
      class={`tachyon-section-icon is-${section.category}`}
      data-section-icon={section.icon || undefined}
      data-section-icon-domain={section.iconDomain || undefined}
      style={{ border: 0, cursor: onEditSectionIcon ? 'pointer' : 'default' }}
      title={section.iconDomain || (onEditSectionIcon ? tr('Изменить иконку секции', 'Change section icon') : undefined)}
      aria-label={onEditSectionIcon ? `${tr('Иконка', 'Icon')} ${section.label}` : undefined}
      onClick={() => onEditSectionIcon?.(section)}
    >
      {renderIconGlyph(section)}
    </button>
  );

  const renderLatBadge = (latencyMs: number) => {
    const tone = latencyTone(latencyMs);
    const cls = tone === 'ok' ? 'badge-ok' : tone === 'warn' ? 'badge-warn' : tone === 'danger' ? 'badge-danger' : 'badge-off';
    return <span class={`badge tabnum ${cls}`}>{latencyMs > 0 ? `${latencyMs} ms` : '—'}</span>;
  };

  const renderStrategy = (section: DashboardSectionItem) => {
    if (section.strategyType !== 'urltest' && section.strategyType !== 'priority') {
      return <span class="badge badge-off">{section.strategyLabel}</span>;
    }
    return (
      <button type="button" class="tachyon-strategy-btn" onClick={() => onOpenStrategyModal(section)}>
        <span>{section.strategyLabel}</span>
        {section.activeNodeLabel && <span class="tachyon-strategy-btn__node">{section.activeNodeLabel}</span>}
      </button>
    );
  };

  return (
    <div class="tachyon-routing-sections-block" data-sections-view={viewMode}>
      <div class="tachyon-routing-sections-block__header">
        <h3 class="tachyon-routing-sections-block__title">{tr('Секции маршрутизации', 'Routing sections')}</h3>
        <div class="tachyon-routing-sections-block__actions">
          <button type="button" id="dashboard-section-types-filter-button" class="btn btn-sm" onClick={onOpenSectionTypes}>
            <IconSliders size={13} />
            <span>{tr('Типы секций', 'Section Types')}</span>
          </button>

          {(hiddenCount > 0 || showHidden) && (
            <button
              type="button"
              id="dashboard-toggle-hidden-button"
              class={`btn btn-sm${showHidden ? ' btn-primary' : ''}`}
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
              class="btn btn-sm btn-primary"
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

      {visibleSections.length === 0 ? (
        <div class="ty-muted" style={{ fontSize: '12.5px', padding: '8px 0' }}>
          {tr('Нет секций, соответствующих выбранным типам', 'No routing sections match the selected filters')}
        </div>
      ) : viewMode === 'cards_grid' ? (
        <div class="tachyon-section-grid">
          {visibleSections.map((section) => (
            <div key={section.id} class={`tachyon-section-card${section.hidden ? ' is-hidden' : ''}`} data-section-id={section.id}>
              <div class="ty-row" style={{ justifyContent: 'space-between', gap: '8px' }}>
                <div class="ty-row" style={{ gap: '8px', minWidth: 0 }}>
                  {renderIconButton(section)}
                  <strong class="tachyon-section-row__name">{section.label}</strong>
                </div>
                {renderLatBadge(section.latencyMs)}
              </div>
              <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px' }}>
                {section.engineBadges.map((badge) => (
                  <span key={badge} class="badge badge-proto">{badge}</span>
                ))}
                {renderStrategy(section)}
              </div>
              <div class="tachyon-section-card__foot tabnum">
                <span>↓ {prettyBytes(section.download)} / ↑ {prettyBytes(section.upload)}</span>
                <span>{section.connections} {tr('соед.', 'conns')}</span>
              </div>
            </div>
          ))}
        </div>
      ) : viewMode === 'compact_tiles' ? (
        <div class="tachyon-section-tiles">
          {visibleSections.map((section) => (
            <button
              key={section.id}
              type="button"
              class={`tachyon-section-tile${section.hidden ? ' is-hidden' : ''}`}
              data-section-id={section.id}
              onClick={() =>
                section.strategyType === 'urltest' || section.strategyType === 'priority'
                  ? onOpenStrategyModal(section)
                  : onOpenRoutes()
              }
            >
              <span class="ty-row" style={{ gap: '6px', minWidth: 0 }}>
                <span class={`tachyon-section-icon is-${section.category}`}>
                  <SectionCategoryIcon category={section.category} />
                </span>
                <strong class="tachyon-section-row__name">{section.label}</strong>
              </span>
              {renderLatBadge(section.latencyMs)}
            </button>
          ))}
        </div>
      ) : viewMode === 'protocol_matrix' ? (
        <div class="table-wrap">
          <table class="ty-table">
            <thead>
              <tr>
                <th>{tr('Секция', 'Section')}</th>
                <th>{tr('Протокол / Движок', 'Protocol / Engine')}</th>
                <th>{tr('Стратегия', 'Strategy')}</th>
                <th style={{ textAlign: 'right' }}>{tr('Трафик', 'Traffic')}</th>
                <th style={{ textAlign: 'right' }}>{tr('Соед.', 'Conns')}</th>
                <th style={{ textAlign: 'right' }}>{tr('Пинг', 'Latency')}</th>
              </tr>
            </thead>
            <tbody>
              {visibleSections.map((section) => (
                <tr key={section.id} class={section.hidden ? 'is-hidden' : undefined} data-section-id={section.id}>
                  <td>
                    <div class="ty-row" style={{ gap: '6px' }}>
                      {renderIconButton(section)}
                      <strong>{section.label}</strong>
                    </div>
                  </td>
                  <td>
                    <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px' }}>
                      {section.engineBadges.length > 0
                        ? section.engineBadges.map((b) => <span key={b} class="badge badge-proto">{b}</span>)
                        : section.engineLabel}
                    </div>
                  </td>
                  <td>{renderStrategy(section)}</td>
                  <td class="tabnum" style={{ textAlign: 'right' }}>
                    ↓ {prettyBytes(section.download)} / ↑ {prettyBytes(section.upload)}
                  </td>
                  <td class="tabnum" style={{ textAlign: 'right' }}>{section.connections}</td>
                  <td style={{ textAlign: 'right' }}>{renderLatBadge(section.latencyMs)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <div class="tachyon-section-list">
          {visibleSections.map((section) => (
            <div key={section.id} class={`tachyon-section-row${section.hidden ? ' is-hidden' : ''}`} data-section-id={section.id}>
              <div class="tachyon-section-row__main">
                {renderIconButton(section)}
                <div class="tachyon-section-row__info">
                  <div class="tachyon-section-row__title-line">
                    <strong class="tachyon-section-row__name">{section.label}</strong>
                    {section.engineBadges.map((badge) => (
                      <span key={badge} class="badge badge-proto">{badge}</span>
                    ))}
                  </div>
                  <div class="tachyon-section-row__sub ty-muted">{section.engineLabel}</div>
                </div>
              </div>
              <div class="tachyon-section-row__metrics">
                {renderStrategy(section)}
                <span class="tachyon-section-row__traffic tabnum">
                  ↓ {prettyBytes(section.download)} / ↑ {prettyBytes(section.upload)}
                </span>
                <span class="tachyon-stat-pill tabnum">
                  {section.connections} {tr('соед.', 'conns')}
                </span>
                {renderLatBadge(section.latencyMs)}
                <button
                  type="button"
                  class="btn btn-icon"
                  title={tr('Открыть в Маршрутах', 'Open in Routes')}
                  aria-label={`${tr('Открыть', 'Open')} ${section.label}`}
                  onClick={onOpenRoutes}
                >
                  <IconChevronRight size={15} />
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
