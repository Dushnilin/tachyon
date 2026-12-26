// @ts-nocheck
/* eslint-disable */
import { preserveScrollForPage } from '../../../helpers';
import { renderBanIcon, renderRefreshCwIcon } from '../../../icons';
import {
  DnsBlockPeriod,
  DnsBlockStatsResponse,
  createEmptyDnsBlockStats,
  fetchDnsBlockStats,
  formatListSourceLabel,
} from '../../helpers/dnsBlockStats';
import { tr } from '../../helpers/i18n';
import { activateAppShellNavKey } from '../../services/tab.service';
import { getWidgetViewMode } from './dashboardLayout';

const ADBLOCK_SLOT_ID = 'dashboard-widget-adblock';
const CACHE_TTL_MS = 20_000;
const WIDGET_PERIODS: DnsBlockPeriod[] = ['1h', '24h', '7d'];

let currentPeriod: DnsBlockPeriod = '24h';
let cachedStats: DnsBlockStatsResponse | null = null;
let cachedAt = 0;
let cachedPeriod: DnsBlockPeriod = '24h';
let inflightPromise: Promise<DnsBlockStatsResponse> | null = null;
let loadError = false;

function formatCompactCount(value: number): string {
  const n = Math.max(0, Math.round(Number(value) || 0));
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 10_000) return `${Math.round(n / 1000)}k`;
  if (n >= 1_000) return `${(n / 1000).toFixed(1)}k`;
  return String(n);
}

function periodShortLabel(period: DnsBlockPeriod): string {
  switch (period) {
    case '1h':
      return tr('1ч', '1h');
    case '24h':
      return tr('24ч', '24h');
    case '7d':
      return tr('7д', '7d');
    case 'all':
      return tr('Всё', 'All');
  }
}

async function loadStats(force = false): Promise<DnsBlockStatsResponse> {
  const now = Date.now();
  if (
    !force &&
    cachedStats &&
    cachedPeriod === currentPeriod &&
    now - cachedAt < CACHE_TTL_MS
  ) {
    return cachedStats;
  }
  if (inflightPromise && !force) {
    return inflightPromise;
  }
  const reqPeriod = currentPeriod;
  const req = fetchDnsBlockStats(reqPeriod)
    .then((res) => {
      cachedStats = res;
      cachedPeriod = reqPeriod;
      cachedAt = Date.now();
      loadError = false;
      return res;
    })
    .catch(() => {
      loadError = true;
      return cachedStats || createEmptyDnsBlockStats(reqPeriod);
    })
    .finally(() => {
      if (inflightPromise === req) {
        inflightPromise = null;
      }
    });
  inflightPromise = req;
  return req;
}

function buildPeriodSwitcher(
  active: DnsBlockPeriod,
  onSelect: (p: DnsBlockPeriod) => void,
): HTMLElement {
  return E(
    'div',
    { class: 'tachyon-adblock-periods', role: 'group' },
    WIDGET_PERIODS.map((p) =>
      E(
        'button',
        {
          type: 'button',
          class: `tachyon-adblock-period-btn${p === active ? ' is-active' : ''}`,
          click: (e: MouseEvent) => {
            e.preventDefault();
            e.stopPropagation();
            onSelect(p);
          },
        },
        periodShortLabel(p),
      ),
    ),
  );
}

function renderHeader(
  data: DnsBlockStatsResponse,
  view: string,
  onSelectPeriod: (p: DnsBlockPeriod) => void,
  onRefresh: () => void,
): HTMLElement {
  const hasBlocks = data.total_blocked > 0;
  return E('div', { class: 'tachyon-adblock-header' }, [
    E('div', { class: 'tachyon-adblock-title-wrap' }, [
      E(
        'span',
        {
          class: `tachyon-adblock-icon${hasBlocks ? ' is-active' : ''}`,
        },
        [renderBanIcon(14)],
      ),
      E(
        'span',
        { class: 'tachyon-adblock-title' },
        tr('Блокировка рекламы', 'Adblock'),
      ),
      view === 'minimal_pill'
        ? E(
            'strong',
            { class: 'tachyon-adblock-pill-total' },
            formatCompactCount(data.total_blocked),
          )
        : E(
            'span',
            {
              class: `tachyon-adblock-badge${hasBlocks ? ' is-active' : ''}`,
            },
            hasBlocks
              ? tr('Активна', 'Active')
              : loadError
                ? tr('Ожидание', 'Waiting')
                : tr('Нет событий', 'Idle'),
          ),
    ]),
    E('div', { class: 'tachyon-adblock-actions' }, [
      buildPeriodSwitcher(currentPeriod, onSelectPeriod),
      E(
        'button',
        {
          type: 'button',
          class: 'tachyon-adblock-icon-btn',
          title: tr('Обновить статистику', 'Refresh stats'),
          click: (e: MouseEvent) => {
            e.preventDefault();
            e.stopPropagation();
            onRefresh();
          },
        },
        [renderRefreshCwIcon(13)],
      ),
      E(
        'button',
        {
          type: 'button',
          class: 'tachyon-adblock-link-btn',
          title: tr(
            'Открыть подробную статистику блокировок в Мониторинге',
            'Open detailed block statistics in Monitoring',
          ),
          click: (e: MouseEvent) => {
            e.preventDefault();
            e.stopPropagation();
            activateAppShellNavKey('monitoring');
          },
        },
        tr('Журнал →', 'Logs →'),
      ),
    ]),
  ]);
}

function renderMetricsRow(data: DnsBlockStatsResponse): HTMLElement {
  return E('div', { class: 'tachyon-adblock-metrics' }, [
    E('div', { class: 'tachyon-adblock-metric' }, [
      E(
        'span',
        { class: 'tachyon-adblock-metric__val is-accent' },
        formatCompactCount(data.total_blocked),
      ),
      E(
        'span',
        { class: 'tachyon-adblock-metric__lbl' },
        tr('Заблокировано', 'Blocked'),
      ),
    ]),
    E('div', { class: 'tachyon-adblock-metric' }, [
      E(
        'span',
        { class: 'tachyon-adblock-metric__val' },
        formatCompactCount(data.unique_domains),
      ),
      E(
        'span',
        { class: 'tachyon-adblock-metric__lbl' },
        tr('Домены', 'Domains'),
      ),
    ]),
    E('div', { class: 'tachyon-adblock-metric' }, [
      E(
        'span',
        { class: 'tachyon-adblock-metric__val' },
        formatCompactCount(data.unique_clients),
      ),
      E(
        'span',
        { class: 'tachyon-adblock-metric__lbl' },
        tr('Устройства', 'Devices'),
      ),
    ]),
  ]);
}

function renderTopDomainsList(
  data: DnsBlockStatsResponse,
  limit: number,
): HTMLElement {
  const items = (data.top_domains || []).slice(0, limit);
  if (!items.length) {
    return E(
      'div',
      { class: 'tachyon-adblock-empty' },
      tr(
        'За выбранный период блокировок DNS не зафиксировано',
        'No blocked DNS requests in this period',
      ),
    );
  }
  const maxCount = Math.max(1, items[0].count || 1);
  return E(
    'div',
    { class: 'tachyon-adblock-list' },
    items.map((item) => {
      const pct = Math.max(8, Math.round((item.count / maxCount) * 100));
      const srcLabel = item.list_source
        ? formatListSourceLabel(item.list_source)
        : '';
      return E('div', { class: 'tachyon-adblock-row' }, [
        E('div', { class: 'tachyon-adblock-row__top' }, [
          E(
            'span',
            { class: 'tachyon-adblock-row__name', title: item.domain },
            item.domain,
          ),
          E('span', { class: 'tachyon-adblock-row__meta' }, [
            ...(srcLabel
              ? [E('span', { class: 'tachyon-adblock-row__src' }, srcLabel)]
              : []),
            E(
              'strong',
              { class: 'tachyon-adblock-row__cnt' },
              formatCompactCount(item.count),
            ),
          ]),
        ]),
        E('div', { class: 'tachyon-adblock-bar' }, [
          E('div', {
            class: 'tachyon-adblock-bar__fill',
            style: `width: ${pct}%;`,
          }),
        ]),
      ]);
    }),
  );
}

function renderTopClientsList(
  data: DnsBlockStatsResponse,
  limit: number,
): HTMLElement {
  const items = (data.clients || []).slice(0, limit);
  if (!items.length) {
    return E(
      'div',
      { class: 'tachyon-adblock-empty' },
      tr(
        'За выбранный период блокировок по устройствам нет',
        'No blocked devices in this period',
      ),
    );
  }
  const maxCount = Math.max(1, items[0].blocked_count || 1);
  return E(
    'div',
    { class: 'tachyon-adblock-list' },
    items.map((client) => {
      const pct = Math.max(
        8,
        Math.round((client.blocked_count / maxCount) * 100),
      );
      const label = client.client_name
        ? `${client.client_name} (${client.client_ip})`
        : client.client_ip;
      const topDom = client.top_domains?.[0]?.domain || '';
      return E('div', { class: 'tachyon-adblock-row' }, [
        E('div', { class: 'tachyon-adblock-row__top' }, [
          E(
            'span',
            { class: 'tachyon-adblock-row__name', title: label },
            label,
          ),
          E('span', { class: 'tachyon-adblock-row__meta' }, [
            ...(topDom
              ? [E('span', { class: 'tachyon-adblock-row__src' }, topDom)]
              : []),
            E(
              'strong',
              { class: 'tachyon-adblock-row__cnt' },
              formatCompactCount(client.blocked_count),
            ),
          ]),
        ]),
        E('div', { class: 'tachyon-adblock-bar' }, [
          E('div', {
            class: 'tachyon-adblock-bar__fill',
            style: `width: ${pct}%;`,
          }),
        ]),
      ]);
    }),
  );
}

export function buildAdblockDashboardCard(
  data: DnsBlockStatsResponse,
  view: string,
  onSelectPeriod: (p: DnsBlockPeriod) => void,
  onRefresh: () => void,
): HTMLElement {
  const header = renderHeader(data, view, onSelectPeriod, onRefresh);

  if (view === 'minimal_pill') {
    const topDomain = data.top_domains?.[0];
    const footText = topDomain
      ? `${tr('Топ', 'Top')}: ${topDomain.domain} (${formatCompactCount(topDomain.count)})`
      : tr('Нет блокировок за период', 'No blocks in period');
    return E('div', { class: 'tachyon-adblock-card is-minimal' }, [
      header,
      E('div', { class: 'tachyon-adblock-minimal-sub' }, [
        E(
          'span',
          { class: 'tachyon-adblock-minimal-meta' },
          `${formatCompactCount(data.unique_domains)} ${tr('дом.', 'dom.')} · ${formatCompactCount(data.unique_clients)} ${tr('устр.', 'dev.')}`,
        ),
        E(
          'span',
          { class: 'tachyon-adblock-minimal-top', title: footText },
          footText,
        ),
      ]),
    ]);
  }

  if (view === 'top_domains') {
    return E('div', { class: 'tachyon-adblock-card' }, [
      header,
      renderMetricsRow(data),
      renderTopDomainsList(data, 4),
    ]);
  }

  if (view === 'clients_focus') {
    return E('div', { class: 'tachyon-adblock-card' }, [
      header,
      renderMetricsRow(data),
      renderTopClientsList(data, 3),
    ]);
  }

  // Default: compact_bar — clean summary metrics + single top domain footer pill
  const topDomain = data.top_domains?.[0];
  return E('div', { class: 'tachyon-adblock-card is-compact' }, [
    header,
    renderMetricsRow(data),
    topDomain
      ? E('div', { class: 'tachyon-adblock-foot' }, [
          E(
            'span',
            { class: 'tachyon-adblock-foot__lbl' },
            tr('Чаще всего:', 'Top blocked:'),
          ),
          E(
            'span',
            {
              class: 'tachyon-adblock-foot__dom',
              title: topDomain.domain,
            },
            topDomain.domain,
          ),
          E(
            'strong',
            { class: 'tachyon-adblock-foot__cnt' },
            formatCompactCount(topDomain.count),
          ),
        ])
      : E(
          'div',
          { class: 'tachyon-adblock-foot is-empty' },
          tr(
            'Чисто — блокировок за выбранный период нет',
            'Clean — no blocked requests in this period',
          ),
        ),
  ]);
}

function paintSlot(container: HTMLElement, data: DnsBlockStatsResponse): void {
  const view = getWidgetViewMode('adblock');
  const card = buildAdblockDashboardCard(
    data,
    view,
    (period) => {
      if (period === currentPeriod) return;
      currentPeriod = period;
      void renderAdblockDashboardWidget({ force: true });
    },
    () => {
      void renderAdblockDashboardWidget({ force: true });
    },
  );
  preserveScrollForPage(() => {
    container.replaceChildren(card);
  }, container);
}

export async function renderAdblockDashboardWidget(
  options: { force?: boolean } = {},
): Promise<void> {
  const container = document.getElementById(ADBLOCK_SLOT_ID);
  if (!container) return;
  if (container.classList.contains('tachyon-dashboard-widget-slot--hidden')) {
    return;
  }

  if (cachedStats && cachedPeriod === currentPeriod && !options.force) {
    paintSlot(container, cachedStats);
  } else if (!container.childElementCount) {
    paintSlot(
      container,
      cachedStats || createEmptyDnsBlockStats(currentPeriod),
    );
  }

  const fresh = await loadStats(Boolean(options.force));
  const latestContainer = document.getElementById(ADBLOCK_SLOT_ID);
  if (!latestContainer) return;
  paintSlot(latestContainer, fresh);
}

export function resetAdblockDashboardWidgetCache(): void {
  cachedStats = null;
  cachedAt = 0;
  inflightPromise = null;
  loadError = false;
  currentPeriod = '24h';
  cachedPeriod = '24h';
}
