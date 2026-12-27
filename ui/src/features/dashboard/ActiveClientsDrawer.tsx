import { useState } from 'preact/hooks';
import { IconChevronDown, IconGlobe } from '../../components/Icons';
import { tr } from '../../i18n';
import { prettyBytes, type ConnectionClient, type TopDomainItem } from './helpers';

export interface ActiveClientsDrawerProps {
  clients: ConnectionClient[];
  topDomains: TopDomainItem[];
  viewMode?: string;
  onOpenClients: () => void;
}

export function ActiveClientsDrawer({
  clients,
  topDomains,
  viewMode = 'collapsible',
  onOpenClients,
}: ActiveClientsDrawerProps) {
  const [collapsed, setCollapsed] = useState(false);
  const effectiveCollapsed =
    viewMode === 'expanded' || viewMode === 'domains_focus' || viewMode === 'client_cards'
      ? false
      : collapsed;

  const renderDomains = (title: string) =>
    topDomains.length > 0 && (
      <div class="tachyon-top-domains">
        <div class="tachyon-top-domains__title">{title}</div>
        <div class="tachyon-top-domains__list">
          {topDomains.map((dom) => (
            <span key={dom.domain} class="tachyon-domain-chip" data-domain={dom.domain}>
              <IconGlobe size={11} />
              <strong>{dom.domain}</strong>
              <span class="ty-muted tabnum">
                {dom.count} {tr('соед.', 'conns')}
                {dom.traffic > 0 ? ` • ${prettyBytes(dom.traffic)}` : ''}
              </span>
            </span>
          ))}
        </div>
      </div>
    );

  return (
    <div class="tachyon-traffic-chart-card tachyon-clients-drawer" data-clients-view={viewMode}>
      <div
        class="tachyon-inbounds-header"
        role="button"
        tabIndex={0}
        aria-expanded={!effectiveCollapsed}
        onClick={() => setCollapsed((v) => !v)}
        onKeyDown={(ev) => {
          if (ev.key === 'Enter' || ev.key === ' ') {
            ev.preventDefault();
            setCollapsed((v) => !v);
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
          <span class="tachyon-dual-card__title-text">{tr('Активные клиенты', 'Active Clients')}</span>
          <span class="badge badge-proto tabnum">{clients.length}</span>
        </div>
        <button
          type="button"
          class="btn btn-sm"
          onClick={(ev) => {
            ev.stopPropagation();
            onOpenClients();
          }}
        >
          {tr('Клиенты →', 'Clients →')}
        </button>
      </div>

      {!effectiveCollapsed && (
        <div class="tachyon-clients-body">
          {clients.length === 0 && topDomains.length === 0 ? (
            <div class="ty-muted" style={{ fontSize: '12.5px' }}>
              {tr('Нет активных клиентов', 'No active clients')}
            </div>
          ) : viewMode === 'domains_focus' ? (
            <>
              {renderDomains(tr('Топ активных доменов:', 'Top active domains:'))}
              {clients.length > 0 && (
                <div class="tachyon-clients-chips">
                  {clients.map((client) => (
                    <span key={client.ip} class="tachyon-stat-pill tabnum" data-client-ip={client.ip}>
                      <strong>{client.name || client.ip}</strong>
                      <span class="ty-muted">{client.count}</span>
                    </span>
                  ))}
                </div>
              )}
            </>
          ) : viewMode === 'client_cards' ? (
            <div class="tachyon-clients-card-grid">
              {clients.map((client) => (
                <div key={client.ip} class="tachyon-client-card" data-client-ip={client.ip}>
                  <div class="ty-row" style={{ justifyContent: 'space-between', gap: '6px' }}>
                    <strong class="tachyon-client-row__name" title={client.name || client.ip}>
                      {client.name || client.ip}
                    </strong>
                    <span class="badge badge-proto tabnum">
                      {client.count} {tr('соед.', 'conns')}
                    </span>
                  </div>
                  {client.name && <div class="tachyon-client-row__ip mono">{client.ip}</div>}
                  <div class="tachyon-client-row__traffic tabnum">
                    <span class="tachyon-stat-pill tachyon-stat-pill--down">↓ {prettyBytes(client.download)}</span>
                    <span class="tachyon-stat-pill tachyon-stat-pill--up">↑ {prettyBytes(client.upload)}</span>
                  </div>
                </div>
              ))}
            </div>
          ) : (
            <>
              {clients.length > 0 && (
                <div class="tachyon-clients-list">
                  {clients.map((client) => {
                    const isMac = /^([0-9a-fA-F]{2}[:-]){5}([0-9a-fA-F]{2})$/.test(client.name);
                    return (
                      <div key={client.ip} class="tachyon-client-row" data-client-ip={client.ip}>
                        <div class="tachyon-client-row__info">
                          {client.name ? (
                            <>
                              <span class={`tachyon-client-row__name${isMac ? ' is-mac' : ''}`} title={client.name}>
                                {client.name}
                              </span>
                              <span class="tachyon-client-row__ip mono">{client.ip}</span>
                            </>
                          ) : (
                            <span class="tachyon-client-row__ip mono">{client.ip}</span>
                          )}
                          <span class="tachyon-stat-pill tabnum">
                            {client.count} {tr('соед.', 'conns')}
                          </span>
                        </div>
                        <div class="tachyon-client-row__traffic tabnum">
                          <span class="tachyon-stat-pill tachyon-stat-pill--down">↓ {prettyBytes(client.download)}</span>
                          <span class="tachyon-stat-pill tachyon-stat-pill--up">↑ {prettyBytes(client.upload)}</span>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
              {renderDomains(tr('Популярные домены:', 'Popular domains:'))}
            </>
          )}
        </div>
      )}
    </div>
  );
}
