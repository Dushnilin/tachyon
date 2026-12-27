import { tr } from '../../i18n';
import type { DashboardServicesInfo, ServiceEntryInfo } from './helpers';

export interface ServicesBarProps {
  info: DashboardServicesInfo;
  viewMode?: string;
}

function ServicePill({
  name,
  entry,
}: {
  name: string;
  entry: ServiceEntryInfo;
}) {
  const tipParts: string[] = [];
  if (entry.pid) tipParts.push(`PID ${entry.pid}`);
  if (entry.uptimePretty) tipParts.push(`${tr('Аптайм', 'Uptime')}: ${entry.uptimePretty}`);
  return (
    <div
      class={`tachyon-router-services-bar__item tachyon-service-pill ${entry.running ? 'is-running' : 'is-stopped'}`}
      title={tipParts.join(' • ') || undefined}
    >
      <span class="tachyon-router-services-bar__item-key">
        <span class={`tachyon-status-dot ${entry.running ? 'is-ok' : 'is-danger'}`} />
        <span class="tachyon-service-name">{name}</span>
      </span>
      <span class="tachyon-router-services-bar__item-val">
        {entry.running ? (
          <>
            <span class="tachyon-service-pill--ram tabnum">
              {entry.memoryMb ? `${entry.memoryMb} MB` : '—'}
            </span>
            {entry.uptimePretty && (
              <span class="tachyon-service-pill--uptime tabnum">
                {entry.uptimePretty}
              </span>
            )}
          </>
        ) : (
          <span class="tachyon-service-meta">{tr('Остановлен', 'Stopped')}</span>
        )}
      </span>
    </div>
  );
}

export function ServicesBar({ info, viewMode = 'strip' }: ServicesBarProps) {
  const hasCpu = info.cpuLoadPercent !== null || info.cpuTempC !== null;
  const cpuTone =
    (info.cpuTempC !== null && info.cpuTempC >= 80) ||
    (info.cpuLoadPercent !== null && info.cpuLoadPercent >= 90)
      ? 'is-danger'
      : (info.cpuTempC !== null && info.cpuTempC >= 70) ||
          (info.cpuLoadPercent !== null && info.cpuLoadPercent >= 75)
        ? 'is-warn'
        : 'is-ok';

  const items: Array<{ name: string; entry: ServiceEntryInfo }> = [
    { name: 'Tachyon', entry: info.tachyon },
    { name: 'Tachyon Core', entry: info.tachyonCore },
    ...(info.dnsmasq ? [{ name: 'Dnsmasq (DNS)', entry: info.dnsmasq }] : []),
  ];
  const cpuText = [
    info.cpuLoadPercent !== null ? `${info.cpuLoadPercent}%` : '',
    info.cpuTempC !== null ? `${info.cpuTempC} °C` : '',
  ]
    .filter(Boolean)
    .join(' · ');
  const maxMem = Math.max(
    ...items.map((it) => Number(it.entry.memoryMb ?? 0)),
    32,
  );

  const dot = (entry: ServiceEntryInfo) => (
    <span class={`tachyon-status-dot ${entry.running ? 'is-ok' : 'is-danger'}`} />
  );
  const memText = (entry: ServiceEntryInfo) => (entry.memoryMb ? `${entry.memoryMb} MB` : '—');

  if (viewMode === 'minimal') {
    return (
      <div class="tachyon-router-services-bar tachyon-services-minimal" data-services-view="minimal">
        {items.map((it) => (
          <span key={it.name} class={`tachyon-service-led ${it.entry.running ? 'is-running' : 'is-stopped'}`} title={it.entry.pid ? `PID ${it.entry.pid}` : undefined}>
            {dot(it.entry)}
            <span>{it.name}</span>
          </span>
        ))}
        {hasCpu && (
          <span class="tachyon-service-led tabnum">
            <span class={`tachyon-status-dot ${cpuTone}`} />
            <span>CPU {cpuText}</span>
          </span>
        )}
      </div>
    );
  }

  if (viewMode === 'cards') {
    return (
      <div class="tachyon-services-cards" data-services-view="cards">
        {items.map((it) => (
          <div key={it.name} class={`tachyon-service-card ${it.entry.running ? 'is-running' : 'is-stopped'}`}>
            <div class="ty-row" style={{ justifyContent: 'space-between' }}>
              <span class="ty-row" style={{ gap: '6px' }}>{dot(it.entry)}<strong class="tachyon-service-name">{it.name}</strong></span>
              <span class={`badge ${it.entry.running ? 'badge-ok' : 'badge-off'}`}>{it.entry.running ? tr('Работает', 'On') : tr('Стоп', 'Off')}</span>
            </div>
            <div class="tachyon-service-card__meta tabnum">
              <span>{memText(it.entry)}</span>
              {it.entry.pid && <span>PID {it.entry.pid}</span>}
              {it.entry.uptimePretty && <span>{it.entry.uptimePretty}</span>}
            </div>
          </div>
        ))}
      </div>
    );
  }

  if (viewMode === 'resource_bars') {
    return (
      <div class="tachyon-traffic-chart-card tachyon-services-bars" data-services-view="resource_bars">
        <span class="tachyon-router-services-bar__title">{tr('Ресурсы служб (RAM)', 'Service RAM')}</span>
        <div class="ty-stack" style={{ gap: '8px', marginTop: '6px' }}>
          {items.map((it) => {
            const mem = Number(it.entry.memoryMb ?? 0);
            const pct = it.entry.running ? Math.max(mem > 0 ? 6 : 0, Math.min(100, Math.round((mem / maxMem) * 100))) : 0;
            return (
              <div key={it.name} class="tachyon-service-bar-row">
                <div class="ty-row" style={{ justifyContent: 'space-between', fontSize: '12px' }}>
                  <span class="ty-row" style={{ gap: '6px' }}>{dot(it.entry)}<span>{it.name}</span></span>
                  <span class="tabnum ty-muted">{it.entry.running ? `${memText(it.entry)}${it.entry.uptimePretty ? ` · ${it.entry.uptimePretty}` : ''}` : tr('Стоп', 'Off')}</span>
                </div>
                <div class="progress"><div class="progress-fill" style={{ width: `${pct}%` }} /></div>
              </div>
            );
          })}
          {hasCpu && (
            <div class="tachyon-service-bar-row">
              <div class="ty-row" style={{ justifyContent: 'space-between', fontSize: '12px' }}>
                <span class="ty-row" style={{ gap: '6px' }}><span class={`tachyon-status-dot ${cpuTone}`} /><span>CPU</span></span>
                <span class="tabnum ty-muted">{cpuText}</span>
              </div>
              {info.cpuLoadPercent !== null && (
                <div class="progress"><div class="progress-fill" style={{ width: `${Math.max(2, Math.min(100, info.cpuLoadPercent))}%` }} /></div>
              )}
            </div>
          )}
        </div>
      </div>
    );
  }

  return (
    <div class="tachyon-router-services-bar" data-services-view={viewMode}>
      <span class="tachyon-router-services-bar__title">
        {tr('Службы роутера', 'Router Services')}
      </span>
      <div class="tachyon-router-services-bar__list">
        {items.map((it) => (
          <ServicePill key={it.name} name={it.name} entry={it.entry} />
        ))}
        {hasCpu && (
          <div
            class="tachyon-router-services-bar__item tachyon-service-pill"
            title={tr('Нагрузка CPU и температура', 'CPU load and temperature')}
          >
            <span class="tachyon-router-services-bar__item-key">
              <span class={`tachyon-status-dot ${cpuTone}`} />
              <span class="tachyon-service-name">CPU</span>
            </span>
            <span class="tachyon-router-services-bar__item-val">
              <span class="tachyon-service-pill--ram tabnum">{cpuText}</span>
            </span>
          </div>
        )}
      </div>
    </div>
  );
}
