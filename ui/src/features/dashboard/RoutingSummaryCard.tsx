import { IconRefresh } from '../../components/Icons';
import { tr } from '../../i18n';
import {
  asString,
  countryCodeToFlag,
  formatIpv6Badge,
  formatTrafficModeLabel,
  maskIp,
  type ExitCountryData,
  type RoutingProfilesOverview,
} from './helpers';
import type { JsonRecord } from '../../api/types';

export interface RoutingSummaryCardProps {
  isRunning: boolean;
  isLiteMode: boolean;
  liteBusy?: boolean;
  mode: string;
  modeList: string[];
  modeSwitching?: boolean;
  profilesOverview: RoutingProfilesOverview | null;
  connectionsCount: number;
  activeSectionsCount: number;
  activeClientsCount: number;
  cpuLoadPercent: number | null;
  cpuTempC: number | null;
  settings?: JsonRecord;
  system?: JsonRecord;
  exitCountry: ExitCountryData | null;
  exitCountryLoading: boolean;
  privacyMode: boolean;
  viewMode?: string;
  onRefreshExitCountry: () => void;
  onChangeMode: (nextMode: string) => void;
  onActivateProfile: (profile: string) => void;
  onToggleLiteMode: () => void;
}

const CORE_MODE_LABELS: Record<string, [string, string]> = {
  rule: ['По правилам (Rule)', 'Rule-based (Rule)'],
  global: ['Глобальный (Global)', 'Global'],
  direct: ['Прямой (Direct)', 'Direct'],
};

function formatCoreModeOption(m: string): string {
  const entry = CORE_MODE_LABELS[m.trim().toLowerCase()];
  return entry ? tr(entry[0], entry[1]) : m;
}

export function RoutingSummaryCard(props: RoutingSummaryCardProps) {
  const {
    isRunning,
    isLiteMode,
    liteBusy,
    mode,
    modeList,
    modeSwitching,
    profilesOverview,
    connectionsCount,
    activeSectionsCount,
    activeClientsCount,
    cpuLoadPercent,
    cpuTempC,
    settings,
    system,
    exitCountry,
    exitCountryLoading,
    privacyMode,
    viewMode = 'card',
    onRefreshExitCountry,
    onChangeMode,
    onActivateProfile,
    onToggleLiteMode,
  } = props;

  const trafficMode = formatTrafficModeLabel(settings, system);
  const ipv6 = formatIpv6Badge(settings, system);

  const code = exitCountry?.ok
    ? String(exitCountry.country_code ?? '').trim().toUpperCase()
    : '';
  const flag = code ? countryCodeToFlag(code) : '';
  const exitTooltipParts: string[] = [];
  if (code) exitTooltipParts.push(`${tr('Фактический выход', 'Actual exit')}: ${code}`);
  if (exitCountry?.ip) {
    exitTooltipParts.push(
      `${tr('Публичный IP', 'Public IP')}: ${maskIp(exitCountry.ip, privacyMode)}`,
    );
  }
  if (exitCountry?.source) {
    exitTooltipParts.push(`${tr('Источник', 'Source')}: ${exitCountry.source}`);
  }
  if (exitCountry?.active_node) {
    exitTooltipParts.push(`${tr('Активный узел', 'Active node')}: ${exitCountry.active_node}`);
  }
  exitTooltipParts.push(tr('Нажмите для обновления', 'Click to refresh'));

  const customProfiles = (profilesOverview?.profiles ?? []).filter((p) => p.enabled);
  const hasProfiles = customProfiles.length > 0 && profilesOverview !== null;
  const knownModes = modeList.length > 0 ? modeList : ['rule', 'global', 'direct'];
  const isManualCustomProfile =
    hasProfiles &&
    profilesOverview.mode === 'manual' &&
    Boolean(profilesOverview.active_profile) &&
    customProfiles.some((p) => p.id === profilesOverview.active_profile);
  const currentSelectValue = isManualCustomProfile
    ? profilesOverview.active_profile
    : hasProfiles && profilesOverview.mode === 'auto' && mode === 'rule'
      ? 'auto'
      : mode || knownModes[0] || 'rule';

  const autoBaseName =
    profilesOverview?.active_profile && profilesOverview.active_profile !== 'rule'
      ? customProfiles.find((p) => p.id === profilesOverview.active_profile)?.name ??
        profilesOverview.active_profile
      : tr('Основной', 'Primary');
  const autoOptionLabel = `${tr('Авто', 'Auto')} (${autoBaseName}${
    profilesOverview?.reason ? ` · ${profilesOverview.reason}` : ''
  })`;

  const customProfileIds = new Set(customProfiles.map((p) => p.id));

  const cpuHot =
    (cpuTempC !== null && cpuTempC >= 80) || (cpuLoadPercent !== null && cpuLoadPercent >= 90);
  const cpuWarm =
    !cpuHot &&
    ((cpuTempC !== null && cpuTempC >= 70) || (cpuLoadPercent !== null && cpuLoadPercent >= 75));

  const modeSelect = (
    <select
      class="ty-select tachyon-clash-mode-select"
      aria-label={tr('Режим ядра', 'Core Mode')}
      disabled={!isRunning || modeSwitching}
      value={currentSelectValue}
      onChange={(ev) => {
        const next = (ev.currentTarget as HTMLSelectElement).value.trim();
        if (!next) return;
        if (next === 'auto' || customProfileIds.has(next)) {
          onActivateProfile(next);
        } else {
          onChangeMode(next);
        }
      }}
    >
      {hasProfiles && <option value="auto">{autoOptionLabel}</option>}
      {knownModes.map((m) => (
        <option key={m} value={m}>
          {formatCoreModeOption(m)}
        </option>
      ))}
      {hasProfiles &&
        customProfiles.map((p) => (
          <option key={p.id} value={p.id}>
            {p.name}
          </option>
        ))}
    </select>
  );

  const exitPill = (
    <button
      type="button"
      class={`tachyon-mode-pill tachyon-mode-pill--active tachyon-exit-country-pill${exitCountryLoading ? ' is-loading' : ''}`}
      data-exit-country-indicator="1"
      data-country-code={code}
      data-privacy-masked={privacyMode ? 'true' : 'false'}
      title={exitTooltipParts.join('\n')}
      aria-label={tr('Обновить страну выхода', 'Refresh exit country')}
      onClick={onRefreshExitCountry}
    >
      <span>
        {exitCountryLoading && !code
          ? tr('Проверка...', 'Checking...')
          : code
            ? `${flag ? `${flag} ` : ''}${code}`
            : '—'}
      </span>
      <IconRefresh size={12} className={exitCountryLoading ? 'ty-spin' : undefined} />
    </button>
  );

  const litePill = (
    <button
      type="button"
      class={`tachyon-stat-pill tachyon-lite-pill${isLiteMode ? ' is-active' : ''}`}
      disabled={liteBusy}
      onClick={onToggleLiteMode}
    >
      {liteBusy
        ? tr('Применение...', 'Applying...')
        : isLiteMode
          ? tr('Включён (MIPS Eco)', 'Enabled (MIPS Eco)')
          : tr('Выключен', 'Off')}
    </button>
  );

  const platformBadge = asString(system?.platform || system?.arch || system?.board).trim();
  const cpuText = [
    cpuLoadPercent !== null ? `${cpuLoadPercent}%` : '',
    cpuTempC !== null ? `${cpuTempC} °C` : '',
  ]
    .filter(Boolean)
    .join(' • ');
  const statusBadge = (
    <span class={`tachyon-mode-pill ${isRunning ? 'tachyon-mode-pill--active' : 'badge-off'}`}>
      {isRunning ? tr('Активна', 'Active') : tr('Остановлена', 'Stopped')}
    </span>
  );
  const ipv6Badge = (
    <span
      class={`badge tabnum ${
        ipv6.tone === 'ok' ? 'badge-ok' : ipv6.tone === 'warn' ? 'badge-warn' : 'badge-off'
      }`}
      title={ipv6.tooltip}
      data-ipv6-telemetry="1"
    >
      IPv6 {ipv6.label}
    </span>
  );

  if (viewMode === 'tiles') {
    return (
      <div class="tachyon-traffic-chart-card tachyon-dual-card" data-system-view="tiles">
        <div class="tachyon-dual-card__header">
          <span class="tachyon-dual-card__title-text">
            {tr('Маршрутизация и правила', 'Routing & Rules')}
          </span>
          {statusBadge}
        </div>
        <div class="tachyon-summary-tiles">
          <div class="tachyon-summary-tile">
            <span class="tachyon-summary-row__key">{tr('Страна выхода', 'Exit Country')}</span>
            {exitPill}
          </div>
          <div class="tachyon-summary-tile">
            <span class="tachyon-summary-row__key">{tr('Режим работы', 'Mode')}:</span>
            <span class="tachyon-mode-pill tachyon-mode-pill--active tabnum">{trafficMode}</span>
          </div>
          <div class="tachyon-summary-tile">
            <span class="tachyon-summary-row__key">{tr('Режим ядра', 'Core Mode')}</span>
            {modeSelect}
          </div>
          <div class="tachyon-summary-tile">
            <span class="tachyon-summary-row__key">{tr('Эко-режим (Lite)', 'Lite Mode')}</span>
            {litePill}
          </div>
        </div>
        <div class="ty-row" style={{ flexWrap: 'wrap', gap: '6px', marginTop: '6px' }}>
          <span class="tachyon-stat-pill tabnum">
            {isRunning ? connectionsCount : 0} {tr('соед.', 'conns')}
          </span>
          <span class="tachyon-stat-pill tabnum">
            {isRunning ? activeSectionsCount : 0} {tr('секций', 'sections')}
          </span>
          {ipv6Badge}
          {platformBadge && <span class="badge badge-proto">{platformBadge}</span>}
        </div>
      </div>
    );
  }

  if (viewMode === 'banner') {
    return (
      <div class="tachyon-traffic-chart-card tachyon-summary-banner" data-system-view="banner">
        <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
          {statusBadge}
          <span class="tachyon-mode-pill tachyon-mode-pill--active tabnum">{trafficMode}</span>
          {exitPill}
          {platformBadge && <span class="badge badge-proto">{platformBadge}</span>}
          {ipv6Badge}
        </div>
        <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
          {modeSelect}
          {litePill}
        </div>
      </div>
    );
  }

  if (viewMode === 'cockpit_hud') {
    return (
      <div class="tachyon-traffic-chart-card tachyon-dual-card tachyon-summary-hud" data-system-view="cockpit_hud">
        <div class="tachyon-dual-card__header">
          <div class="ty-row" style={{ gap: '6px' }}>
            <span class="tachyon-dual-card__title-text">
              {tr('Телеметрия системы (HUD)', 'System Telemetry (HUD)')}
            </span>
            {platformBadge && <span class="badge badge-proto">{platformBadge}</span>}
          </div>
          {statusBadge}
        </div>
        <div class="tachyon-hud-grid">
          <div class="tachyon-hud-cell">
            <span class="tachyon-summary-row__key">{tr('Выход', 'Exit')}</span>
            {exitPill}
          </div>
          <div class="tachyon-hud-cell">
            <span class="tachyon-summary-row__key">{tr('Сессии', 'Conns')}</span>
            <strong class="tabnum">{isRunning ? connectionsCount : 0}</strong>
          </div>
          <div class="tachyon-hud-cell">
            <span class="tachyon-summary-row__key">{tr('Секции', 'Sections')}</span>
            <strong class="tabnum">{isRunning ? activeSectionsCount : 0}</strong>
          </div>
          <div class="tachyon-hud-cell">
            <span class="tachyon-summary-row__key">{tr('Клиенты', 'Clients')}</span>
            <strong class="tabnum">{isRunning ? activeClientsCount : 0}</strong>
          </div>
          <div class="tachyon-hud-cell">
            <span class="tachyon-summary-row__key">{tr('Режим', 'Mode')}</span>
            <span class="tachyon-mode-pill tachyon-mode-pill--active tabnum">{trafficMode}</span>
          </div>
          <div class="tachyon-hud-cell">
            <span class="tachyon-summary-row__key">CPU</span>
            <span
              class={`badge tabnum ${cpuHot ? 'badge-danger' : cpuWarm ? 'badge-warn' : 'badge-proto'}`}
              data-cpu-telemetry="1"
            >
              {cpuText || '—'}
            </span>
          </div>
        </div>
        <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px', marginTop: '6px' }}>
          {modeSelect}
          <div class="ty-row" style={{ gap: '6px' }}>
            {litePill}
            {ipv6Badge}
          </div>
        </div>
      </div>
    );
  }

  return (
    <div class="tachyon-traffic-chart-card tachyon-dual-card" data-system-view={viewMode}>
      <div class="tachyon-dual-card__header">
        <span class="tachyon-dual-card__title-text">
          {tr('Маршрутизация и правила', 'Routing & Rules')}
        </span>
        {statusBadge}
      </div>

      <div class="tachyon-summary-rows">
        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">{tr('Страна выхода', 'Exit Country')}:</span>
          {exitPill}
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">{tr('Режим работы', 'Mode')}:</span>
          <span class="tachyon-mode-pill tachyon-mode-pill--active tabnum">{trafficMode}</span>
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">{tr('Режим ядра', 'Core Mode')}:</span>
          {modeSelect}
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">{tr('Эко-режим (Lite)', 'Lite Mode')}:</span>
          {litePill}
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">
            {tr('Всего соединений', 'Active Connections')}:
          </span>
          <span class="tachyon-summary-row__val tabnum">{isRunning ? connectionsCount : 0}</span>
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">
            {tr('Секции правил', 'Routing Sections')}:
          </span>
          <span class="tachyon-summary-row__val tabnum">
            {isRunning ? activeSectionsCount : 0}
          </span>
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">
            {tr('Активные клиенты', 'Active Clients')}:
          </span>
          <span class="tachyon-summary-row__val tabnum">
            {isRunning ? activeClientsCount : 0}
          </span>
        </div>

        {cpuText && (
          <div class="tachyon-summary-row">
            <span class="tachyon-summary-row__key">
              {tr('Процессор (CPU)', 'CPU Load & Temp')}:
            </span>
            <span
              class={
                cpuHot
                  ? 'badge badge-danger tabnum'
                  : cpuWarm
                    ? 'badge badge-warn tabnum'
                    : 'tachyon-summary-row__val tabnum'
              }
              data-cpu-telemetry="1"
            >
              {cpuText}
            </span>
          </div>
        )}

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">IPv6:</span>
          <span
            class={`badge tabnum ${
              ipv6.tone === 'ok'
                ? 'badge-ok'
                : ipv6.tone === 'warn'
                  ? 'badge-warn'
                  : 'badge-off'
            }`}
            title={ipv6.tooltip}
            data-ipv6-telemetry="1"
          >
            {ipv6.label}
          </span>
        </div>
      </div>
    </div>
  );
}
