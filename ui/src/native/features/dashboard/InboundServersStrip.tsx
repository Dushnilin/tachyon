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
}: InboundServersStripProps) {
  const [collapsed, setCollapsed] = useState<boolean>(readCollapsed);
  const effectiveCollapsed = viewMode === 'expanded' ? false : collapsed;
  const errored = summary.servers.filter((s) => Boolean(s.error));

  const toggle = () => {
    const next = !collapsed;
    setCollapsed(next);
    writeCollapsed(next);
  };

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
          <span class="tachyon-stat-pill tabnum">
            {summary.totalActiveClients} {tr('устр.', 'dev')} • {summary.totalActiveConns}{' '}
            {tr('соед.', 'conns')}
          </span>
          <span class="tachyon-stat-pill tachyon-stat-pill--down tabnum">
            ↓ {prettyBytes(summary.totalDownload)}
          </span>
          <span class="tachyon-stat-pill tachyon-stat-pill--up tabnum">
            ↑ {prettyBytes(summary.totalUpload)}
          </span>
          <button type="button" class="btn btn-sm" onClick={onOpenSubscription}>
            {tr('Подписка (URL / QR)', 'Configure subscription')}
          </button>
          <button type="button" class="btn btn-sm btn-primary" onClick={onOpenServers}>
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
        <div class="tachyon-inbounds-grid">
          {summary.servers.length === 0 ? (
            <div class="ty-muted" style={{ fontSize: '12.5px' }}>
              {tr('Входящие серверы не настроены', 'No inbound servers configured')}
            </div>
          ) : (
            summary.servers.map((server) => {
              const online = server.enabled && isRunning && !server.error;
              const flag = server.country ? countryCodeToFlag(server.country) : '';
              const portLabel =
                server.port === 'Mesh'
                  ? 'Mesh'
                  : server.publicPort && server.publicPort !== server.port
                    ? `:${server.port} → :${server.publicPort}`
                    : server.behindReverseProxy
                      ? `:${server.port} (RP)`
                      : `:${server.port}`;

              return (
                <div key={server.id} class="tachyon-inbound-card">
                  <div class="tachyon-inbound-card__top">
                    <div class="tachyon-inbound-card__title">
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
                    <div class="ty-row" style={{ gap: '4px' }}>
                      <button
                        type="button"
                        class="btn btn-icon"
                        title={tr('Поделиться / QR', 'Share / QR')}
                        aria-label={`${tr('QR-код', 'QR code')} ${server.label}`}
                        onClick={() => onShowServerQr(server)}
                      >
                        <IconQrCode size={13} />
                      </button>
                      <button
                        type="button"
                        class="btn btn-icon"
                        title={tr('Открыть настройки инбаунда', 'Open inbound settings')}
                        aria-label={`${tr('Настройки', 'Settings')} ${server.label}`}
                        onClick={() => onOpenServerSettings(server)}
                      >
                        <IconSettings size={13} />
                      </button>
                    </div>
                  </div>
                  <div class="tachyon-inbound-card__meta">
                    <span class="badge badge-proto">{server.protocolShort}</span>
                    {server.security && <span class="badge badge-off">{server.security}</span>}
                    <span class={`badge tabnum ${online ? 'badge-ok' : 'badge-off'}`}>
                      {portLabel}
                    </span>
                  </div>
                  <div class="tachyon-inbound-card__stats tabnum">
                    <span>
                      {server.stats.activeConns} {tr('соед.', 'conns')}
                    </span>
                    <span>↓ {prettyBytes(server.stats.download)}</span>
                    <span>↑ {prettyBytes(server.stats.upload)}</span>
                  </div>
                </div>
              );
            })
          )}
        </div>
      )}
    </div>
  );
}
