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
      class={`tachyon-service-pill ${entry.running ? 'is-running' : 'is-stopped'}`}
      title={tipParts.join(' • ') || undefined}
    >
      <span class={`tachyon-status-dot ${entry.running ? 'is-ok' : 'is-danger'}`} />
      <span class="tachyon-service-name">{name}</span>
      {entry.running ? (
        <>
          <span class="tachyon-service-meta tabnum">
            {entry.memoryMb ? `${entry.memoryMb} MB` : '—'}
          </span>
          {entry.uptimePretty && (
            <span class="tachyon-service-meta tabnum">{entry.uptimePretty}</span>
          )}
        </>
      ) : (
        <span class="tachyon-service-meta">{tr('Остановлен', 'Stopped')}</span>
      )}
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

  return (
    <div class="tachyon-router-services-bar" data-services-view={viewMode}>
      <div class="tachyon-router-services-bar__head">
        <span class="tachyon-dual-card__title-text">
          {tr('Службы роутера', 'Router Services')}
        </span>
      </div>
      <div class="tachyon-services-bar-grid">
        <ServicePill name="Tachyon" entry={info.tachyon} />
        <ServicePill name="Tachyon Core" entry={info.tachyonCore} />
        {info.dnsmasq && <ServicePill name="Dnsmasq (DNS)" entry={info.dnsmasq} />}
        {hasCpu && (
          <div
            class="tachyon-service-pill"
            title={tr('Нагрузка CPU и температура', 'CPU load and temperature')}
          >
            <span class={`tachyon-status-dot ${cpuTone}`} />
            <span class="tachyon-service-name">CPU</span>
            <span class="tachyon-service-meta tabnum">
              {[
                info.cpuLoadPercent !== null ? `${info.cpuLoadPercent}%` : '',
                info.cpuTempC !== null ? `${info.cpuTempC} °C` : '',
              ]
                .filter(Boolean)
                .join(' · ')}
            </span>
          </div>
        )}
      </div>
    </div>
  );
}
