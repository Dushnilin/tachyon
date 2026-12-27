import { IconRefresh } from '../../components/Icons';
import { tr } from '../../i18n';
import { formatCompactCount, type AdblockPeriod, type AdblockStats } from './helpers';

export interface AdguardCardProps {
  stats: AdblockStats;
  period: AdblockPeriod;
  loading: boolean;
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
  onSelectPeriod,
  onRefresh,
  onOpenJournal,
}: AdguardCardProps) {
  const hasBlocks = stats.total_blocked > 0;
  const topDomain = stats.top_domains[0];

  const badgeClass = stats.disabled
    ? 'badge-off'
    : hasBlocks
      ? 'badge-ok'
      : 'badge-off';
  const badgeText = stats.disabled
    ? tr('Выкл', 'Off')
    : hasBlocks
      ? tr('Активна', 'Active')
      : tr('Нет событий', 'Idle');

  return (
    <div class="tachyon-adguard-card" data-adblock-period={period}>
      <div class="tachyon-adblock-header">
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
          <span class={`badge ${badgeClass}`}>{badgeText}</span>
        </div>

        <div class="tachyon-adblock-actions">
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
        </div>
      </div>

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

      {topDomain ? (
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
        <div class="tachyon-adblock-foot is-empty">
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
    </div>
  );
}
