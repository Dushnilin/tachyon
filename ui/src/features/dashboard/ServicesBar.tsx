import { tr } from '../../i18n';
import type { DashboardServicesInfo, ServiceEntryInfo } from './helpers';

export interface ServicesBarProps {
  info: DashboardServicesInfo;
  viewMode?: string;
}

function entryTitle(entry: ServiceEntryInfo): string | undefined {
  const parts: string[] = [];
  if (entry.pid) parts.push(`PID ${entry.pid}`);
  if (entry.memoryMb) parts.push(`${entry.memoryMb} MB`);
  if (entry.uptimePretty) parts.push(`${tr('Аптайм', 'Uptime')}: ${entry.uptimePretty}`);
  return parts.join(' • ') || undefined;
}

function entryVal(entry: ServiceEntryInfo) {
  return entry.running ? (
    <>
      <span class="tachyon-service-pill--ram tabnum">
        {entry.memoryMb ? `${entry.memoryMb} MB` : '—'}
      </span>
      {entry.uptimePretty && (
        <span class="tachyon-service-pill--uptime tabnum">{entry.uptimePretty}</span>
      )}
    </>
  ) : (
    <span class="tachyon-service-meta">{tr('Остановлен', 'Stopped')}</span>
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

  const cpuText = [
    info.cpuLoadPercent !== null ? `${info.cpuLoadPercent}%` : '',
    info.cpuTempC !== null ? `${info.cpuTempC} °C` : '',
  ]
    .filter(Boolean)
    .join(' · ');

  const rows: Array<{
    key: string;
    tone: string;
    cls: string;
    title?: string;
    mem: number;
    value: preact.ComponentChildren;
  }> = [
    { name: 'Tachyon', entry: info.tachyon },
    { name: 'Tachyon Core', entry: info.tachyonCore },
    ...(info.dnsmasq ? [{ name: 'Dnsmasq (DNS)', entry: info.dnsmasq }] : []),
  ].map(({ name, entry }) => ({
    key: name,
    tone: entry.running ? 'is-ok' : 'is-danger',
    cls: entry.running ? 'is-running' : 'is-stopped',
    title: entryTitle(entry),
    mem: entry.running ? Number(entry.memoryMb ?? 0) : 0,
    value: entryVal(entry),
  }));

  if (hasCpu) {
    rows.push({
      key: 'CPU',
      tone: cpuTone,
      cls: '',
      title: tr('Нагрузка CPU и температура', 'CPU load and temperature'),
      mem: info.cpuLoadPercent ?? 0,
      value: <span class="tachyon-service-pill--ram tabnum">{cpuText}</span>,
    });
  }

  const maxMem = Math.max(...rows.map((r) => (r.key === 'CPU' ? 0 : r.mem)), 128);
  const keyNode = (r: (typeof rows)[number]) => (
    <>
      <span class={`tachyon-status-dot ${r.tone}`} />
      <span class="tachyon-service-name">{r.key}</span>
    </>
  );

  if (viewMode === 'minimal') {
    return (
      <div
        class="tachyon-router-services-bar tachyon-router-services-bar--minimal"
        data-services-view="minimal"
      >
        <span class="tachyon-router-services-bar__title">{tr('Службы', 'Services')}</span>
        <div class="tachyon-router-services-bar__list">
          {rows.map((r) => (
            <div
              key={r.key}
              class={`tachyon-router-services-bar__item tachyon-router-services-bar__item--minimal ${r.cls}`.trim()}
              title={r.title}
            >
              <span class="tachyon-router-services-bar__item-key">{keyNode(r)}</span>
            </div>
          ))}
        </div>
      </div>
    );
  }

  if (viewMode === 'cards') {
    return (
      <div class="tachyon-router-services-cards-wrap" data-services-view="cards">
        <div class="tachyon-router-services-cards-head">
          <span class="tachyon-router-services-bar__title">
            {tr('Службы роутера', 'Router Services')}
          </span>
        </div>
        <div class="tachyon-router-services-cards-grid">
          {rows.map((r) => (
            <div
              key={r.key}
              class={`tachyon-router-service-card ${r.cls}`.trim()}
              title={r.title}
            >
              <div class="tachyon-router-service-card__top">{keyNode(r)}</div>
              <div class="tachyon-router-service-card__bottom">{r.value}</div>
            </div>
          ))}
        </div>
      </div>
    );
  }

  if (viewMode === 'resource_bars') {
    return (
      <div
        class="tachyon-router-services-cards-wrap tachyon-router-services-resource-wrap"
        data-services-view="resource_bars"
      >
        <div class="tachyon-router-services-cards-head">
          <span class="tachyon-router-services-bar__title">
            {tr('Ресурсы служб роутера (RAM)', 'Router Services Resources (RAM)')}
          </span>
        </div>
        <div class="tachyon-router-services-resource-grid">
          {rows.map((r) => {
            const pct =
              r.key === 'CPU'
                ? Math.min(100, Math.max(2, Math.round(r.mem)))
                : r.cls === 'is-stopped'
                  ? 0
                  : Math.min(100, Math.max(8, Math.round((r.mem / maxMem) * 100)));
            return (
              <div
                key={r.key}
                class={`tachyon-router-service-res-card ${r.cls}`.trim()}
                title={r.title}
              >
                <div class="tachyon-router-service-res-card__top">
                  <div class="tachyon-router-service-card__top">{keyNode(r)}</div>
                  <div class="tachyon-router-service-card__bottom">{r.value}</div>
                </div>
                <div class="tachyon-router-service-res-card__bar">
                  <div
                    class="tachyon-router-service-res-card__bar-fill"
                    style={{ width: `${pct}%` }}
                  />
                </div>
              </div>
            );
          })}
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
        {rows.map((r) => (
          <div
            key={r.key}
            class={`tachyon-router-services-bar__item ${r.cls}`.trim()}
            title={r.title}
          >
            <span class="tachyon-router-services-bar__item-key">{keyNode(r)}</span>
            <span class="tachyon-router-services-bar__item-val">{r.value}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
