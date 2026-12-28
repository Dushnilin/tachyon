/* @tachyon-full-only:start */
import { useState } from 'preact/hooks';
import { IconChevronDown, IconQrCode, IconSettings, IconWarning } from '../../components/Icons';
import { tr } from '../../i18n';
import {
  countryCodeToFlag,
  formatActiveServersCount,
  INBOUNDS_COLLAPSE_STORAGE_KEY,
  prettyBytes,
  type InboundSummary,
  type ServerInboundItem,
} from './helpers';

export interface InboundServersStripProps {
  summary: InboundSummary;
  isRunning: boolean;
  viewMode?: string;
  onOpenSubscription: () => void;
  onOpenServers: () => void;
  onShowServerQr: (server: ServerInboundItem) => void;
  onOpenServerSettings: (server: ServerInboundItem) => void;
  onOpenServerClients?: (server: ServerInboundItem) => void;
}

function readCollapsed(): boolean {
  try {
    if (typeof localStorage !== 'undefined') {
      return localStorage.getItem(INBOUNDS_COLLAPSE_STORAGE_KEY) === '1';
    }
  } catch {
    // ignore storage errors
  }
  return false;
}

function writeCollapsed(value: boolean): void {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(INBOUNDS_COLLAPSE_STORAGE_KEY, value ? '1' : '0');
    }
  } catch {
    // ignore storage errors
  }
}

export function InboundServersStrip({
  summary,
  isRunning,
  viewMode = 'collapsible',
  onOpenSubscription,
  onOpenServers,
  onShowServerQr,
  onOpenServerSettings,
  onOpenServerClients,
}: InboundServersStripProps) {
  const [collapsed, setCollapsed] = useState<boolean>(readCollapsed);
  const effectiveCollapsed =
    viewMode === 'expanded_cards' ||
    viewMode === 'expanded' ||
    viewMode === 'compact_chips' ||
    viewMode === 'port_matrix'
      ? false
      : collapsed;
  const errored = summary.servers.filter((s) => Boolean(s.error));

  const toggle = () => {
    const next = !collapsed;
    setCollapsed(next);
    writeCollapsed(next);
  };

  const renderPortLabel = (server: ServerInboundItem) =>
    server.port === 'Mesh'
      ? 'Mesh'
      : server.publicPort && server.publicPort !== server.port
        ? `:${server.port} → :${server.publicPort}`
        : server.behindReverseProxy
          ? `:${server.port} (RP)`
          : `:${server.port}`;

  return (
    <div
      class={`tachyon-inbounds-strip${effectiveCollapsed ? ' is-collapsed' : ''}`}
      data-inbounds-view={viewMode}
    >
      <div
        class="tachyon-inbounds-header"
        role="button"
        tabIndex={0}
        aria-expanded={!effectiveCollapsed}
        onClick={toggle}
        onKeyDown={(ev) => {
          if (ev.key === 'Enter' || ev.key === ' ') {
            ev.preventDefault();
            toggle();
          }
        }}
      >
        <div class="tachyon-inbounds-header__left">
          <span
            class="tachyon-collapse-chevron"
            style={{ transform: effectiveCollapsed ? 'rotate(-90deg)' : 'rotate(0deg)' }}
          >
            <IconChevronDown size={15} />
          </span>
          <span class="tachyon-dual-card__title-text">
            {tr('Входящие серверы', 'Inbound Servers')}
          </span>
          <span class="badge badge-proto tabnum">
            {formatActiveServersCount(summary.enabledCount, summary.totalCount)}
          </span>
        </div>

        <div class="tachyon-inbounds-header__actions" onClick={(ev) => ev.stopPropagation()}>
          <span class="tachyon-stat-pill tachyon-stat-pill--conns tabnum">
            {summary.totalActiveClients} {tr('устр.', 'dev')} • {summary.totalActiveConns}{' '}
            {tr('соед.', 'conns')}
          </span>
          <span class="tachyon-traffic-pill tachyon-traffic-pill--down tabnum">
            ↓ {prettyBytes(summary.totalDownSpeed)}/s
          </span>
          <span class="tachyon-traffic-pill tachyon-traffic-pill--up tabnum">
            ↑ {prettyBytes(summary.totalUpSpeed)}/s
          </span>
          <span class="tachyon-traffic-pill tachyon-traffic-pill--down tabnum">
            ↓ {prettyBytes(summary.totalDownload)}
          </span>
          <span class="tachyon-traffic-pill tachyon-traffic-pill--up tabnum">
            ↑ {prettyBytes(summary.totalUpload)}
          </span>
          <button
            type="button"
            class="btn btn-sm tachyon-inbounds-sub-btn"
            onClick={onOpenSubscription}
          >
            {tr('Подписка (URL / QR)', 'Configure subscription')}
          </button>
          <button
            type="button"
            class="btn btn-sm tachyon-inbounds-sub-btn"
            onClick={onOpenServers}
          >
            {tr('Серверы →', 'Servers →')}
          </button>
        </div>
      </div>

      {errored.length > 0 && (
        <div class="tachyon-inbound-error-banner">
          {errored.map((s) => (
            <div key={s.id} class="ty-row">
              <IconWarning size={13} />
              <strong>
                {s.label} ({s.protocolShort} :{s.port}):
              </strong>
              <span>{s.error}</span>
            </div>
          ))}
        </div>
      )}

      {!effectiveCollapsed && (
        summary.servers.length === 0 ? (
          <div class="ty-muted" style={{ fontSize: '12.5px' }}>
            {tr('Входящие серверы не настроены', 'No inbound servers configured')}
          </div>
        ) : viewMode === 'compact_chips' ? (
          <div class="tachyon-inbound-chips">
            {summary.servers.map((server) => {
              const online = server.enabled && isRunning && !server.error;
              return (
                    <button
                      key={server.id}
                      type="button"
                      class="tachyon-inbound-chip"
                      title={`${server.label} • ${server.protocolShort} ${renderPortLabel(server)}${server.error ? ` — ${server.error}` : ''}`}
                      onClick={() => (onOpenServerClients ?? onOpenServerSettings)(server)}
                    >
                      <span
                        class={`tachyon-status-dot ${
                          server.error ? 'is-danger' : online ? 'is-ok' : ''
                        }`}
                      />
                      <span>{server.label}</span>
                      <span class="badge badge-proto tabnum">{renderPortLabel(server)}</span>
                      {server.error && (
                        <span class="tachyon-inbound-chip__error-pill" title={server.error}>
                          <IconWarning size={10} />
                          <span>{tr('Ошибка', 'Error')}</span>
                        </span>
                      )}
                    </button>
              );
            })}
          </div>
        ) : viewMode === 'port_matrix' ? (
          <div class="table-wrap">
            <table class="ty-table tachyon-port-matrix">
              <thead>
                <tr>
                  <th>{tr('Сервер', 'Server')}</th>
                  <th>{tr('Протокол', 'Protocol')}</th>
                  <th>{tr('Порт', 'Port')}</th>
                  <th style={{ textAlign: 'right' }}>{tr('Соед.', 'Conns')}</th>
                  <th style={{ textAlign: 'right' }}>{tr('Трафик', 'Traffic')}</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {summary.servers.map((server) => {
                  const online = server.enabled && isRunning && !server.error;
                  return (
                    <tr
                      key={server.id}
                      style={{ cursor: 'pointer' }}
                      onClick={() => (onOpenServerClients ?? onOpenServerSettings)(server)}
                    >
                      <td>
                        <div class="ty-row" style={{ gap: '6px' }}>
                          <span
                            class={`tachyon-status-dot ${
                              server.error ? 'is-danger' : online ? 'is-ok' : ''
                            }`}
                          />
                          <strong>{server.label}</strong>
                        </div>
                      </td>
                      <td>
                        <span class="badge badge-proto">{server.protocolShort}</span>
                      </td>
                      <td class="mono tabnum">{renderPortLabel(server)}</td>
                      <td class="tabnum" style={{ textAlign: 'right' }}>
                        {server.stats.activeConns}
                      </td>
                      <td class="tabnum" style={{ textAlign: 'right' }}>
                        ↓ {prettyBytes(server.stats.download)} / ↑ {prettyBytes(server.stats.upload)}
                      </td>
                      <td style={{ textAlign: 'right' }} onClick={(ev) => ev.stopPropagation()}>
                        <button
                          type="button"
                          class="btn btn-icon"
                          title={tr('Поделиться / QR', 'Share / QR')}
                          onClick={() => onShowServerQr(server)}
                        >
                          <IconQrCode size={13} />
                        </button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ) : (
          <div class="tachyon-inbounds-grid">
            {summary.servers.map((server) => {
              const online = server.enabled && isRunning && !server.error;
              const flag = server.country ? countryCodeToFlag(server.country) : '';
              const portLabel = renderPortLabel(server);

              return (
                <div
                  key={server.id}
                  class="tachyon-inbound-card"
                  style={{ cursor: onOpenServerClients ? 'pointer' : undefined }}
                  onClick={() => onOpenServerClients?.(server)}
                >
                  <div class="tachyon-inbound-card__top">
                    <div class="tachyon-inbound-card__title-group">
                      <span
                        class={`tachyon-status-dot ${
                          server.error ? 'is-danger' : online ? 'is-ok' : ''
                        }`}
                      />
                      <span class="tachyon-inbound-card__name" title={server.label}>
                        {flag ? `${flag} ` : ''}
                        {server.label}
                      </span>
                    </div>
                    <div class="tachyon-inbound-card__badges">
                      <span class="badge badge-proto">{server.protocolShort}</span>
                      {server.security && server.security.toLowerCase() !== 'none' && (
                        <span class="badge badge-off">{server.security}</span>
                      )}
                      <span
                        class={`badge tabnum ${
                          online ? 'tachyon-port-pill--online' : 'tachyon-port-pill--offline'
                        }`}
                      >
                        {portLabel}
                      </span>
                    </div>
                  </div>
                  <div class="tachyon-inbound-card__bottom">
                    <div class="tachyon-inbound-card__metrics tabnum">
                      {server.error && (
                        <span class="tachyon-inbound-chip__error-pill" title={server.error}>
                          <IconWarning size={10} />
                          <span>{tr('Ошибка', 'Error')}</span>
                        </span>
                      )}
                      {!server.enabled || !isRunning ? (
                        <span class="tachyon-stat-pill tachyon-stat-pill--idle">
                          {!server.enabled
                            ? tr('Отключен', 'Disabled')
                            : tr('Остановлен', 'Stopped')}
                        </span>
                      ) : server.stats.activeConns > 0 ? (
                        <span class="tachyon-stat-pill tachyon-stat-pill--conns">
                          {server.stats.activeConns} {tr('соед.', 'conns')}
                        </span>
                      ) : server.protocol === 'tailscale' ? (
                        <span
                          class="tachyon-stat-pill tachyon-stat-pill--idle"
                          title={tr('Встроенный Tailscale работает', 'Embedded Tailscale is running')}
                        >
                          {tr('Работает', 'Running')}
                        </span>
                      ) : (
                        <span class="tachyon-stat-pill tachyon-stat-pill--idle">
                          {tr('Ожидание', 'Idle')}
                        </span>
                      )}
                      {server.stats.download > 0 && (
                        <span class="tachyon-traffic-pill">
                          ↓ {prettyBytes(server.stats.download)}
                        </span>
                      )}
                      {server.stats.upload > 0 && (
                        <span class="tachyon-traffic-pill">
                          ↑ {prettyBytes(server.stats.upload)}
                        </span>
                      )}
                    </div>
                    <div
                      class="tachyon-inbound-card__actions"
                      onClick={(ev) => ev.stopPropagation()}
                    >
                      <button
                        type="button"
                        class="tachyon-inbound-mini-btn"
                        title={tr('Параметры подключения и QR', 'Connection info & QR')}
                        aria-label={`${tr('Подключение', 'Share')} ${server.label}`}
                        onClick={() => onShowServerQr(server)}
                      >
                        <span aria-hidden="true" style={{ fontSize: '12px', fontWeight: 700 }}>
                          ⓘ
                        </span>
                      </button>
                      <button
                        type="button"
                        class="tachyon-inbound-mini-btn"
                        title={tr('Открыть настройки инбаунда', 'Open inbound settings')}
                        aria-label={`${tr('Настройки', 'Settings')} ${server.label}`}
                        onClick={() => onOpenServerSettings(server)}
                      >
                        <IconSettings size={13} />
                      </button>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )
      )}
    </div>
  );
}
/* @tachyon-full-only:end */
