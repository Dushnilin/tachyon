import { IconActivity, IconClock, IconRoute, IconUsers } from '../../components/Icons';
import { tr } from '../../i18n';
import { prettyBytes, type KpiMetrics } from './helpers';

export interface KpiStripProps {
  metrics: KpiMetrics;
  viewMode?: string;
}

function MiniSparkline({
  samples,
  color,
  id,
}: {
  samples: number[];
  color: string;
  id: string;
}) {
  const pts = samples.length >= 2 ? samples.slice(-16) : [0, ...samples, 0];
  const max = Math.max(...pts, 1);
  const w = 52;
  const h = 20;
  const coords = pts.map((v, idx) => {
    const x = (idx / Math.max(pts.length - 1, 1)) * w;
    const y = h - 2 - (Math.max(0, v) / max) * (h - 4);
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });
  const linePath = `M ${coords.join(' L ')}`;
  const areaPath = `${linePath} L ${w},${h} L 0,${h} Z`;
  const gradId = `ty-spark-${id}`;

  return (
    <svg viewBox={`0 0 ${w} ${h}`} width={w} height={h} aria-hidden="true">
      <defs>
        <linearGradient id={gradId} x1="0%" y1="0%" x2="0%" y2="100%">
          <stop offset="0%" stop-color={color} stop-opacity="0.28" />
          <stop offset="100%" stop-color={color} stop-opacity="0.02" />
        </linearGradient>
      </defs>
      <path d={areaPath} fill={`url(#${gradId})`} />
      <path
        d={linePath}
        fill="none"
        stroke={color}
        stroke-width="1.6"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
  );
}

function formatProxyModeShort(mode: string): string {
  const norm = mode.trim().toLowerCase();
  if (norm === 'tun') return 'TUN';
  if (norm === 'socks') return 'SOCKS';
  if (norm === 'ebpf') return 'eBPF';
  if (norm === 'redirect') return 'Redirect';
  return 'TProxy';
}

export function KpiStrip({ metrics, viewMode = 'cards' }: KpiStripProps) {
  const totalTraffic = metrics.downloadTotal + metrics.uploadTotal;
  const totalSpeed = metrics.downSpeed + metrics.upSpeed;

  const latencyColor = metrics.avgLatencyMs > 250 ? '#ff9f0a' : '#30d158';
  const latencySub =
    metrics.avgLatencyMs > 0
      ? metrics.avgLatencyMs <= 120
        ? tr('● Отличный отклик', '● Excellent response')
        : metrics.avgLatencyMs <= 250
          ? tr('● Нормальный отклик', '● Good response')
          : tr('● Высокий пинг', '● High latency')
      : tr('Ожидание замера', 'Awaiting measurement');

  const cards = [
    {
      id: 'clients',
      title: tr('Клиенты', 'Clients'),
      value: String(metrics.activeClients),
      sub: `${metrics.activeConnections} ${tr('соединений', 'connections')}`,
      color: '#0a84ff',
      history: metrics.clientsHistory,
      icon: <IconUsers size={14} />,
    },
    {
      id: 'routes',
      title: tr('Маршруты', 'Routes'),
      value: String(metrics.activeSections),
      sub: metrics.isLiteMode
        ? tr('Эко-режим Lite', 'Lite Eco Mode')
        : tr(
            `— стабильно (${formatProxyModeShort(metrics.proxyMode)})`,
            `— stable (${formatProxyModeShort(metrics.proxyMode)})`,
          ),
      color: '#0a84ff',
      history: metrics.sectionsHistory,
      icon: <IconRoute size={14} />,
    },
    {
      id: 'traffic',
      title: tr('Трафик сессии', 'Session Traffic'),
      value: prettyBytes(totalTraffic),
      sub:
        totalSpeed > 0
          ? `↓ ${prettyBytes(metrics.downSpeed)}/s • ↑ ${prettyBytes(metrics.upSpeed)}/s`
          : `↓ ${prettyBytes(metrics.downloadTotal)} • ↑ ${prettyBytes(metrics.uploadTotal)}`,
      color: '#64d2ff',
      history: metrics.trafficHistory,
      icon: <IconActivity size={14} />,
    },
    {
      id: 'latency',
      title: tr('Задержка', 'Latency'),
      value: metrics.avgLatencyMs > 0 ? `${metrics.avgLatencyMs} ms` : '—',
      sub: latencySub,
      color: latencyColor,
      history: metrics.latencyHistory,
      icon: <IconClock size={14} />,
    },
  ];

  if (viewMode === 'compact_strip') {
    return (
      <div class="tachyon-kpi-strip" data-kpi-view="compact_strip">
        {cards.map((c) => (
          <div key={c.id} class="tachyon-kpi-strip__item" data-kpi={c.id}>
            <span class="tachyon-kpi-card__icon-ring" style={{ color: c.color }}>
              {c.icon}
            </span>
            <div class="tachyon-kpi-card__info">
              <div class="ty-row" style={{ justifyContent: 'space-between' }}>
                <span class="tachyon-kpi-card__label">{c.title}</span>
                <strong class="tachyon-kpi-card__value" style={{ fontSize: '15px' }}>
                  {c.value}
                </strong>
              </div>
              <div class="tachyon-kpi-card__sub" title={c.sub}>
                {c.sub}
              </div>
            </div>
          </div>
        ))}
      </div>
    );
  }

  return (
    <div class="tachyon-kpi-grid" data-kpi-view={viewMode}>
      {cards.map((c) => (
        <div key={c.id} class="tachyon-kpi-card" data-kpi={c.id}>
          <div class="tachyon-kpi-card__top">
            <span class="tachyon-kpi-card__icon-ring" style={{ color: c.color }}>
              {c.icon}
            </span>
            <span class="tachyon-kpi-card__label">{c.title}</span>
          </div>
          <div class="tachyon-kpi-card__mid">
            <div class="tachyon-kpi-card__info">
              <div class="tachyon-kpi-card__value" data-kpi-val={c.id}>
                {c.value}
              </div>
              <div class="tachyon-kpi-card__sub" data-kpi-sub={c.id} title={c.sub}>
                {c.sub}
              </div>
            </div>
            <div class="tachyon-kpi-card__spark">
              <MiniSparkline samples={c.history} color={c.color} id={c.id} />
            </div>
          </div>
        </div>
      ))}
    </div>
  );
}
