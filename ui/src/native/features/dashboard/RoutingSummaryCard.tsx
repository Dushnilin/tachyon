import { IconRefresh } from '../../components/Icons';
import { tr } from '../../i18n';
import {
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

  return (
    <div class="tachyon-traffic-chart-card tachyon-dual-card" data-system-view={viewMode}>
      <div class="tachyon-dual-card__header">
        <span class="tachyon-dual-card__title-text">
          {tr('Маршрутизация и правила', 'Routing & Rules')}
        </span>
        <span class={`badge ${isRunning ? 'badge-ok' : 'badge-off'}`}>
          {isRunning ? tr('Активна', 'Active') : tr('Остановлена', 'Stopped')}
        </span>
      </div>

      <div class="tachyon-summary-rows">
        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">{tr('Страна выхода', 'Exit Country')}</span>
          <button
            type="button"
            class={`tachyon-stat-pill tachyon-exit-country-pill${exitCountryLoading ? ' is-loading' : ''}`}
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
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">{tr('Режим работы', 'Mode')}</span>
          <span class="badge badge-on tabnum">{trafficMode}</span>
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">{tr('Режим ядра', 'Core Mode')}</span>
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
                {m}
              </option>
            ))}
            {hasProfiles &&
              customProfiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
          </select>
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">{tr('Эко-режим (Lite)', 'Lite Mode')}</span>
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
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">
            {tr('Всего соединений', 'Active Connections')}
          </span>
          <span class="tachyon-summary-row__val tabnum">{isRunning ? connectionsCount : 0}</span>
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">
            {tr('Секции правил', 'Routing Sections')}
          </span>
          <span class="tachyon-summary-row__val tabnum">
            {isRunning ? activeSectionsCount : 0}
          </span>
        </div>

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">
            {tr('Активные клиенты', 'Active Clients')}
          </span>
          <span class="tachyon-summary-row__val tabnum">
            {isRunning ? activeClientsCount : 0}
          </span>
        </div>

        {(cpuLoadPercent !== null || cpuTempC !== null) && (
          <div class="tachyon-summary-row">
            <span class="tachyon-summary-row__key">
              {tr('Процессор (CPU)', 'CPU Load & Temp')}
            </span>
            <span
              class={`badge tabnum ${cpuHot ? 'badge-danger' : cpuWarm ? 'badge-warn' : 'badge-proto'}`}
              data-cpu-telemetry="1"
            >
              {[
                cpuLoadPercent !== null ? `${cpuLoadPercent}%` : '',
                cpuTempC !== null ? `${cpuTempC} °C` : '',
              ]
                .filter(Boolean)
                .join(' • ')}
            </span>
          </div>
        )}

        <div class="tachyon-summary-row">
          <span class="tachyon-summary-row__key">IPv6</span>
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
