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
  onOpenSectionTypes: () => void;
  onToggleShowHidden: () => void;
  onTestAll: () => void;
  onOpenStrategyModal: (section: DashboardSectionItem) => void;
  onOpenRoutes: () => void;
}

function SectionCategoryIcon({ category }: { category: keyof DashboardSectionTypeFilter }) {
  if (category === 'dpi') return <IconZap size={15} />;
  if (category === 'direct') return <IconGlobe size={15} />;
  if (category === 'block') {
    return (
      <svg
        width={15}
        height={15}
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <circle cx="12" cy="12" r="10" />
        <line x1="4.93" y1="4.93" x2="19.07" y2="19.07" />
      </svg>
    );
  }
  if (category === 'dns') return <IconGlobe size={15} />;
  return <IconShield size={15} />;
}

export function RoutingSectionsCard({
  sections,
  typeFilter,
  showHidden,
  testingAll,
  onOpenSectionTypes,
  onToggleShowHidden,
  onTestAll,
  onOpenStrategyModal,
  onOpenRoutes,
}: RoutingSectionsCardProps) {
  const hiddenCount = sections.filter((s) => s.hidden).length;
  const visibleSections = sections.filter(
    (s) => Boolean(typeFilter[s.category]) && (showHidden || !s.hidden),
  );
  const hasTestableSections = sections.some((s) => s.category === 'proxy' || s.members.length > 0);

  return (
    <div class="tachyon-routing-sections-block">
      <div class="tachyon-routing-sections-block__header">
        <h3 class="tachyon-routing-sections-block__title">
          {tr('Секции маршрутизации', 'Routing sections')}
        </h3>
        <div class="tachyon-routing-sections-block__actions">
          <button
            type="button"
            id="dashboard-section-types-filter-button"
            class="btn btn-sm"
            onClick={onOpenSectionTypes}
          >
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
          {tr(
            'Нет секций, соответствующих выбранным типам',
            'No routing sections match the selected filters',
          )}
        </div>
      ) : (
        <div class="tachyon-section-list">
          {visibleSections.map((section) => {
            const isInteractive =
              section.strategyType === 'urltest' || section.strategyType === 'priority';
            const latTone = latencyTone(section.latencyMs);

            return (
              <div
                key={section.id}
                class={`tachyon-section-row${section.hidden ? ' is-hidden' : ''}`}
                data-section-id={section.id}
              >
                <div class="tachyon-section-row__main">
                  <span class={`tachyon-section-icon is-${section.category}`}>
                    <SectionCategoryIcon category={section.category} />
                  </span>
                  <div class="tachyon-section-row__info">
                    <div class="tachyon-section-row__title-line">
                      <strong class="tachyon-section-row__name">{section.label}</strong>
                      {section.engineBadges.map((badge) => (
                        <span key={badge} class="badge badge-proto">
                          {badge}
                        </span>
                      ))}
                    </div>
                    <div class="tachyon-section-row__sub ty-muted">{section.engineLabel}</div>
                  </div>
                </div>

                <div class="tachyon-section-row__metrics">
                  {isInteractive ? (
                    <button
                      type="button"
                      class="tachyon-strategy-btn"
                      onClick={() => onOpenStrategyModal(section)}
                    >
                      <span>{section.strategyLabel}</span>
                      {section.activeNodeLabel && (
                        <span class="tachyon-strategy-btn__node">{section.activeNodeLabel}</span>
                      )}
                    </button>
                  ) : (
                    <span class="badge badge-off">{section.strategyLabel}</span>
                  )}

                  <span class="tachyon-section-row__traffic tabnum">
                    ↓ {prettyBytes(section.download)} / ↑ {prettyBytes(section.upload)}
                  </span>

                  <span class="tachyon-stat-pill tabnum">
                    {section.connections} {tr('соед.', 'conns')}
                  </span>

                  <span
                    class={`badge tabnum ${
                      latTone === 'ok'
                        ? 'badge-ok'
                        : latTone === 'warn'
                          ? 'badge-warn'
                          : latTone === 'danger'
                            ? 'badge-danger'
                            : 'badge-off'
                    }`}
                  >
                    {section.latencyMs > 0 ? `${section.latencyMs} ms` : '—'}
                  </span>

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
            );
          })}
        </div>
      )}
    </div>
  );
}
