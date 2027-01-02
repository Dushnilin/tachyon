/* @tachyon-full-only:start */
import { useState } from 'preact/hooks';
import { IconChevronDown, IconRefresh } from '../../components/Icons';
import { tr } from '../../i18n';
import {
  formatCompactCount,
  formatListSourceLabel,
  type AdblockPeriod,
  type AdblockStats,
} from './helpers';

const ADBLOCK_COLLAPSE_KEY = 'tachyon_adblock_collapsed_dashboard';

function readAdblockCollapsed(): boolean {
  try {
    return typeof localStorage !== 'undefined' && localStorage.getItem(ADBLOCK_COLLAPSE_KEY) === '1';
  } catch {
    return false;
  }
}

export interface AdguardCardProps {
  stats: AdblockStats;
  period: AdblockPeriod;
  loading: boolean;
  viewMode?: string;
  onSelectPeriod: (period: AdblockPeriod) => void;
  onRefresh: () => void;
  onOpenJournal: () => void;
}

const PERIODS: Array<{ id: AdblockPeriod; ru: string; en: string }> = [
  { id: '1h', ru: '1ч', en: '1h' },
  { id: '24h', ru: '24ч', en: '24h' },
  { id: '7d', ru: '7д', en: '7d' },
];

export function AdguardCard({
  stats,
  period,
  loading,
  viewMode = 'compact_bar',
  onSelectPeriod,
  onRefresh,
  onOpenJournal,
}: AdguardCardProps) {
  const [collapsed, setCollapsed] = useState<boolean>(readAdblockCollapsed);
  const canCollapse = viewMode !== 'minimal_pill';
  const isCollapsed = canCollapse && collapsed;
  const toggleCollapsed = () => {
    const next = !collapsed;
    setCollapsed(next);
    try {
      if (typeof localStorage !== 'undefined') localStorage.setItem(ADBLOCK_COLLAPSE_KEY, next ? '1' : '0');
    } catch {
      // ignore storage errors
    }
  };
  const hasBlocks = stats.total_blocked > 0;
  const topDomain = stats.top_domains[0];

  const badgeClass = stats.disabled
    ? 'badge-off'
    : hasBlocks
      ? 'badge-ok'
      : stats.error
        ? 'badge-warn'
        : 'badge-off';
  const badgeText = stats.disabled
    ? tr('Выкл', 'Off')
    : hasBlocks
      ? tr('Активна', 'Active')
      : stats.error
        ? tr('Ожидание', 'Waiting')
        : tr('Нет событий', 'Idle');

  const renderHeader = () => (
    <div
      class="tachyon-adblock-header"
      role={canCollapse ? 'button' : undefined}
      tabIndex={canCollapse ? 0 : undefined}
      aria-expanded={canCollapse ? !isCollapsed : undefined}
      style={canCollapse ? { cursor: 'pointer' } : undefined}
      onClick={canCollapse ? toggleCollapsed : undefined}
      onKeyDown={
        canCollapse
          ? (ev) => {
              if (ev.key === 'Enter' || ev.key === ' ') {
                ev.preventDefault();
                toggleCollapsed();
              }
            }
          : undefined
      }
    >
      <div class="tachyon-adblock-title-wrap">
        <span class={`tachyon-adblock-icon${hasBlocks ? ' is-active' : ''}`}>
          <svg
            width={14}
            height={14}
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
        </span>
        <span class="tachyon-dual-card__title-text">
          {tr('Блокировка рекламы', 'Adblock')}
        </span>
        {viewMode === 'minimal_pill' || isCollapsed ? (
          <strong class="tachyon-adblock-pill-total tabnum">
            {formatCompactCount(stats.total_blocked)}
          </strong>
        ) : (
          <span class={`tachyon-adblock-badge badge ${badgeClass}${hasBlocks && !stats.disabled ? ' is-active' : ''}`}>{badgeText}</span>
        )}
      </div>

      <div class="tachyon-adblock-actions" onClick={(ev) => ev.stopPropagation()}>
        <div class="tachyon-adblock-periods" role="group">
          {PERIODS.map((p) => (
            <button
              key={p.id}
              type="button"
              class={`tachyon-adblock-period-btn${period === p.id ? ' is-active' : ''}`}
              aria-pressed={period === p.id}
              onClick={() => onSelectPeriod(p.id)}
            >
              {tr(p.ru, p.en)}
            </button>
          ))}
        </div>

        <button
          type="button"
          class="btn btn-icon"
          title={tr('Обновить статистику', 'Refresh stats')}
          aria-label={tr('Обновить статистику', 'Refresh stats')}
          disabled={loading}
          onClick={onRefresh}
        >
          <IconRefresh size={13} className={loading ? 'ty-spin' : undefined} />
        </button>

        <button
          type="button"
          class="btn btn-sm tachyon-adblock-link-btn"
          onClick={onOpenJournal}
        >
          {tr('Журнал →', 'Logs →')}
        </button>

        {canCollapse && (
          <span
            class={`tachyon-inbounds-chevron${isCollapsed ? '' : ' is-open'}`}
            aria-hidden="true"
            onClick={toggleCollapsed}
          >
            <IconChevronDown size={13} />
          </span>
        )}
      </div>
    </div>
  );

  if (viewMode === 'minimal_pill') {
    const footText = topDomain
      ? `${tr('Топ', 'Top')}: ${topDomain.domain} (${formatCompactCount(topDomain.count)})`
      : tr('Нет блокировок за период', 'No blocks in period');
    return (
      <div
        class="tachyon-adblock-card is-minimal tachyon-adblock-minimal"
        data-adblock-period={period}
        data-adblock-view="minimal_pill"
      >
        {renderHeader()}
        <div class="tachyon-adblock-minimal-sub">
          <span class="tachyon-adblock-minimal-meta tabnum">
            {formatCompactCount(stats.unique_domains)} {tr('дом.', 'dom.')} ·{' '}
            {formatCompactCount(stats.unique_clients)} {tr('устр.', 'dev.')}
          </span>
          <span class="tachyon-adblock-minimal-top" title={footText}>
            {footText}
          </span>
        </div>
      </div>
    );
  }

  const maxDomainCount = Math.max(1, stats.top_domains[0]?.count ?? 1);
  const maxClientCount = Math.max(1, stats.clients[0]?.blocked_count ?? 1);

  return (
    <div
      class={`tachyon-adblock-card${isCollapsed ? ' is-collapsed' : ''}`}
      data-adblock-period={period}
      data-adblock-view={viewMode}
    >
      {renderHeader()}
      {!isCollapsed && (
      <>
      <div class="tachyon-adblock-metrics">
        <div class="tachyon-adblock-metric">
          <span class="tachyon-adblock-metric__val is-accent tabnum">
            {formatCompactCount(stats.total_blocked)}
          </span>
          <span class="tachyon-adblock-metric__lbl">
            {tr('Заблокировано', 'Blocked')}
          </span>
        </div>
        <div class="tachyon-adblock-metric">
          <span class="tachyon-adblock-metric__val tabnum">
            {formatCompactCount(stats.unique_domains)}
          </span>
          <span class="tachyon-adblock-metric__lbl">
            {tr('Домены', 'Domains')}
          </span>
        </div>
        <div class="tachyon-adblock-metric">
          <span class="tachyon-adblock-metric__val tabnum">
            {formatCompactCount(stats.unique_clients)}
          </span>
          <span class="tachyon-adblock-metric__lbl">
            {tr('Устройства', 'Devices')}
          </span>
        </div>
      </div>

      {viewMode === 'top_domains' ? (
        stats.top_domains.length > 0 ? (
          <div class="tachyon-adblock-list">
            {stats.top_domains.slice(0, 4).map((d) => {
              const pct = Math.max(8, Math.round((d.count / maxDomainCount) * 100));
              const srcLabel = d.list_source ? formatListSourceLabel(d.list_source) : '';
              return (
                <div key={d.domain} class="tachyon-adblock-row">
                  <div class="tachyon-adblock-row__top">
                    <span class="tachyon-adblock-row__name mono" title={d.domain}>
                      {d.domain}
                    </span>
                    <span class="tachyon-adblock-row__meta">
                      {srcLabel && <span class="tachyon-adblock-row__src">{srcLabel}</span>}
                      <strong class="tachyon-adblock-row__cnt tabnum">
                        {formatCompactCount(d.count)}
                      </strong>
                    </span>
                  </div>
                  <div class="tachyon-adblock-bar">
                    <div class="tachyon-adblock-bar__fill" style={{ width: `${pct}%` }} />
                  </div>
                </div>
              );
            })}
          </div>
        ) : (
          <div class="tachyon-adblock-foot is-empty tachyon-adblock-empty">
            {tr(
              'За выбранный период блокировок DNS не зафиксировано',
              'No blocked DNS requests in this period',
            )}
          </div>
        )
      ) : viewMode === 'clients_focus' ? (
        stats.clients.length > 0 ? (
          <div class="tachyon-adblock-list">
            {stats.clients.slice(0, 3).map((c) => {
              const pct = Math.max(8, Math.round((c.blocked_count / maxClientCount) * 100));
              const label = c.client_name
                ? `${c.client_name} (${c.client_ip})`
                : c.client_ip;
              const topDom = c.top_domains?.[0]?.domain ?? '';
              return (
                <div key={c.client_ip || c.client_name} class="tachyon-adblock-row">
                  <div class="tachyon-adblock-row__top">
                    <span class="tachyon-adblock-row__name" title={label}>
                      {label}
                    </span>
                    <span class="tachyon-adblock-row__meta">
                      {topDom && <span class="tachyon-adblock-row__src mono">{topDom}</span>}
                      <strong class="tachyon-adblock-row__cnt tabnum">
                        {formatCompactCount(c.blocked_count)}
                      </strong>
                    </span>
                  </div>
                  <div class="tachyon-adblock-bar">
                    <div class="tachyon-adblock-bar__fill" style={{ width: `${pct}%` }} />
                  </div>
                </div>
              );
            })}
          </div>
        ) : (
          <div class="tachyon-adblock-foot is-empty tachyon-adblock-empty">
            {tr(
              'За выбранный период блокировок по устройствам нет',
              'No blocked devices in this period',
            )}
          </div>
        )
      ) : topDomain ? (
        <div class="tachyon-adblock-foot">
          <span class="tachyon-adblock-foot__lbl">{tr('Чаще всего:', 'Top blocked:')}</span>
          <span class="tachyon-adblock-foot__dom mono" title={topDomain.domain}>
            {topDomain.domain}
          </span>
          <strong class="tachyon-adblock-foot__cnt tabnum">
            {formatCompactCount(topDomain.count)}
          </strong>
        </div>
      ) : (
        <div class="tachyon-adblock-foot is-empty tachyon-adblock-empty">
          {stats.disabled
            ? tr(
                'Фильтрация DNS недоступна в текущей сборке',
                'DNS filtering is unavailable in this build',
              )
            : tr(
                'Чисто — блокировок за выбранный период нет',
                'Clean — no blocked requests in this period',
              )}
        </div>
      )}
      </>
      )}
    </div>
  );
}
/* @tachyon-full-only:end */
