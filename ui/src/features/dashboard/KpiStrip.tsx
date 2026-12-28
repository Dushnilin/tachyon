import { IconActivity, IconClock, IconRoute, IconUsers } from '../../components/Icons';
import { tr } from '../../i18n';
import { prettyBytes, type KpiMetrics } from './helpers';

export interface KpiStripProps {
  metrics: KpiMetrics;
  viewMode?: string;
}

function MiniSparkline({ samples, color, id }: { samples: number[]; color: string; id: string }) {
  const pts = samples.length >= 2 ? samples.slice(-20) : [0, samples[0] || 1, samples[0] || 1];
  const max = Math.max(...pts, 1);
  const min = Math.min(...pts, 0);
  const span = Math.max(max - min, 1);
  const w = 54;
  const h = 22;
  const coords = pts.map(
    (v, idx) =>
      `${((idx / Math.max(pts.length - 1, 1)) * w).toFixed(1)},${(h - 3 - ((v - min) / span) * (h - 6)).toFixed(1)}`,
  );
  const linePath = `M ${coords.join(' L ')}`;
  const gradId = `ty-spark-${id}`;

  return (
    <svg viewBox={`0 0 ${w} ${h}`} width={w} height={h} aria-hidden="true">
      <defs>
        <linearGradient id={gradId} x1="0%" y1="0%" x2="0%" y2="100%">
          <stop offset="0%" stop-color={color} stop-opacity="0.32" />
          <stop offset="100%" stop-color={color} stop-opacity="0.0" />
        </linearGradient>
      </defs>
      <path d={`${linePath} L ${w},${h} L 0,${h} Z`} fill={`url(#${gradId})`} />
      <path d={linePath} fill="none" stroke={color} stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  );
}

const MODE_LABELS: Record<string, string> = {
  tun: 'TUN',
  socks: 'SOCKS',
  ebpf: 'eBPF',
  redirect: 'Redirect',
};

export function KpiStrip({ metrics, viewMode = 'cards' }: KpiStripProps) {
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
  const modeShort = MODE_LABELS[metrics.proxyMode.trim().toLowerCase()] ?? 'TProxy';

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
        : tr(`— стабильно (${modeShort})`, `— stable (${modeShort})`),
      color: '#30d158',
      history: metrics.sectionsHistory,
      icon: <IconRoute size={14} />,
    },
    {
      id: 'traffic',
      title: tr('Трафик сессии', 'Session Traffic'),
      value: prettyBytes(metrics.downloadTotal + metrics.uploadTotal),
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

  const clsMap: Record<string, [string, string]> = {
    compact_strip: ['tachyon-kpi-strip', 'tachyon-kpi-strip__item'],
    stat_pills: ['tachyon-kpi-pills', 'tachyon-kpi-pill'],
    glass_telemetry: ['tachyon-kpi-telemetry', 'tachyon-kpi-capsule'],
    minimal_counters: ['tachyon-kpi-minimal', 'tachyon-kpi-minimal__item'],
  };
  const [wrapCls, itemCls] = clsMap[viewMode] ?? ['tachyon-kpi-grid', 'tachyon-kpi-card'];

  return (
    <div class={wrapCls} data-kpi-view={viewMode}>
      {cards.map((c) => {
        const val = (
          <div class="tachyon-kpi-card__value tabnum" data-kpi-val={c.id}>
            {c.value}
          </div>
        );
        const sub = (
          <div class="tachyon-kpi-card__sub" data-kpi-sub={c.id} title={c.sub}>
            {c.sub}
          </div>
        );
        const iconRing = (
          <span class="tachyon-kpi-card__icon-ring" style={{ color: c.color }}>
            {c.icon}
          </span>
        );
        if (viewMode === 'minimal_counters') {
          return (
            <div key={c.id} class={itemCls} data-kpi={c.id}>
              <span class="tachyon-kpi-card__label">{c.title}</span>
              <strong class="tachyon-kpi-minimal__val tabnum" data-kpi-val={c.id}>
                {c.value}
              </strong>
            </div>
          );
        }
        if (viewMode === 'compact_strip') {
          return (
            <div key={c.id} class={itemCls} data-kpi={c.id}>
              {iconRing}
              <div class="tachyon-kpi-card__info">
                <div class="ty-row" style={{ justifyContent: 'space-between' }}>
                  <span class="tachyon-kpi-card__label">{c.title}</span>
                  <strong class="tachyon-kpi-card__value" style={{ fontSize: '15px' }}>
                    {c.value}
                  </strong>
                </div>
                {sub}
              </div>
            </div>
          );
        }
        if (viewMode === 'stat_pills') {
          return (
            <div key={c.id} class={itemCls} data-kpi={c.id}>
              <div class="tachyon-kpi-pill__head">
                {iconRing}
                <span class="tachyon-kpi-card__label">{c.title}</span>
              </div>
              {val}
              {sub}
            </div>
          );
        }
        if (viewMode === 'glass_telemetry') {
          return (
            <div key={c.id} class={itemCls} data-kpi={c.id}>
              <span class="tachyon-kpi-capsule__bar" style={{ background: c.color }} aria-hidden="true" />
              <div class="tachyon-kpi-capsule__body">
                <div class="ty-row" style={{ justifyContent: 'space-between' }}>
                  <span class="tachyon-kpi-card__label">{c.title}</span>
                  <span style={{ color: c.color }}>{c.icon}</span>
                </div>
                <div class="ty-row" style={{ justifyContent: 'space-between', alignItems: 'flex-end' }}>
                  {val}
                  <MiniSparkline samples={c.history} color={c.color} id={`${c.id}-t`} />
                </div>
                {sub}
              </div>
            </div>
          );
        }
        return (
          <div key={c.id} class={itemCls} data-kpi={c.id}>
            <div class="tachyon-kpi-card__top">
              {iconRing}
              <span class="tachyon-kpi-card__label" title={c.title}>
                {c.title}
              </span>
            </div>
            <div class="tachyon-kpi-card__mid">
              {val}
              <div class="tachyon-kpi-card__spark">
                <MiniSparkline samples={c.history} color={c.color} id={c.id} />
              </div>
            </div>
            {sub}
          </div>
        );
      })}
    </div>
  );
}
