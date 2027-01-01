import { useState } from 'preact/hooks';
import { IconChevronDown, IconGlobe } from '../../components/Icons';
import { tr } from '../../i18n';
import { isHolidayActive, openHolidayFeature } from '../../theme/holiday';
import { prettyBytes, type ConnectionClient, type TopDomainItem } from './helpers';

export interface ActiveClientsDrawerProps {
  clients: ConnectionClient[];
  topDomains: TopDomainItem[];
  viewMode?: string;
  onOpenClients: () => void;
}

const MAC_RE = /^([0-9a-fA-F]{2}[:-]){5}([0-9a-fA-F]{2})$/;

export function ActiveClientsDrawer({
  clients,
  topDomains,
  viewMode = 'collapsible',
  onOpenClients,
}: ActiveClientsDrawerProps) {
  const [collapsed, setCollapsed] = useState(true);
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

  const renderClientName = (client: ConnectionClient) => {
    if (!client.name) return <span class="tachyon-client-row__ip mono">{client.ip}</span>;
    if (!MAC_RE.test(client.name)) {
      return (
        <>
          <span class="tachyon-client-row__name" title={client.name}>
            {client.name}
          </span>
          <span class="tachyon-client-row__ip mono">{client.ip}</span>
        </>
      );
    }
    return (
      <>
        <span class="tachyon-client-row__name tachyon_proto-popover-trigger">
          <span class="mono">{client.name}</span>
          <span class="tachyon_proto-popover tachyon_proto-popover--mac">
            <span class="tachyon_proto-popover__header">{client.name}</span>
            <span class="tachyon_proto-popover__row">
              <span class="tachyon_proto-popover__label">{tr('Тип адреса', 'Address type')}:</span>
              <span class="tachyon_proto-popover__val">
                {tr('Частный MAC (Wi-Fi)', 'Private MAC (Wi-Fi)')}
              </span>
            </span>
          </span>
        </span>
        <span class="tachyon-client-row__ip mono">{client.ip}</span>
      </>
    );
  };

  return (
    <div
      class={`tachyon-traffic-chart-card tachyon-clients-drawer${
        viewMode === 'domains_focus'
          ? ' tachyon-clients-section--domains-focus'
          : viewMode === 'client_cards'
            ? ' tachyon-clients-section--client-cards'
            : ''
      }`}
      data-clients-view={viewMode}
    >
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
          <span
            class="tachyon-dual-card__title-text"
            onDblClick={(ev) => {
              if (!isHolidayActive()) return;
              ev.stopPropagation();
              openHolidayFeature('matrix');
            }}
          >
            {tr('Активные клиенты', 'Active Clients')}
          </span>
        </div>
      </div>

      {!effectiveCollapsed && (
        <div
          class={`tachyon-clients-body${
            viewMode === 'domains_focus' ? ' tachyon-clients-container--domains-focus' : ''
          }`}
        >
          {clients.length === 0 && topDomains.length === 0 ? (
            <div class="ty-muted" style={{ fontSize: '12.5px' }}>
              {tr('Нет активных клиентов', 'No active clients')}
            </div>
          ) : viewMode === 'domains_focus' ? (
            <>
              {renderDomains(tr('Топ активных доменов:', 'Top active domains:'))}
              {clients.length > 0 && (
                <div class="tachyon-clients-list">
                  {clients.map((client) => (
                    <div key={client.ip} class="tachyon-client-row" data-client-ip={client.ip}>
                      <div class="tachyon-client-row__info">{renderClientName(client)}</div>
                      <span class="tachyon-stat-pill tabnum">
                        {client.count} {tr('соед.', 'conns')}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </>
          ) : viewMode === 'client_cards' ? (
            <>
              <div class="tachyon-client-cards-grid">
                {clients.map((client) => (
                  <div key={client.ip} class="tachyon-client-row" data-client-ip={client.ip}>
                    <div class="tachyon-client-row__info">{renderClientName(client)}</div>
                    <div class="tachyon-client-row__traffic tabnum">
                      <span class="badge badge-proto">
                        {client.count} {tr('соед.', 'conns')}
                      </span>
                      <span class="tachyon-stat-pill tachyon-stat-pill--down">
                        ↓ {prettyBytes(client.download)}
                      </span>
                      <span class="tachyon-stat-pill tachyon-stat-pill--up">
                        ↑ {prettyBytes(client.upload)}
                      </span>
                    </div>
                  </div>
                ))}
              </div>
              {renderDomains(tr('Популярные домены:', 'Popular domains:'))}
            </>
          ) : (
            <>
              {clients.length > 0 && (
                <div class="tachyon-clients-list">
                  {clients.map((client) => (
                    <div key={client.ip} class="tachyon-client-row" data-client-ip={client.ip}>
                      <div class="tachyon-client-row__info">
                        {renderClientName(client)}
                        <span class="tachyon-stat-pill tabnum">
                          {client.count} {tr('соед.', 'conns')}
                        </span>
                      </div>
                      <div class="tachyon-client-row__traffic tabnum">
                        <span class="tachyon-stat-pill tachyon-stat-pill--down">
                          ↓ {prettyBytes(client.download)}
                        </span>
                        <span class="tachyon-stat-pill tachyon-stat-pill--up">
                          ↑ {prettyBytes(client.upload)}
                        </span>
                      </div>
                    </div>
                  ))}
                </div>
              )}
              {renderDomains(tr('Популярные домены:', 'Popular domains:'))}
            </>
          )}
          <div style={{ display: 'flex', justifyContent: 'flex-end', marginTop: '6px' }}>
            <button
              type="button"
              class="btn btn-sm"
              data-open-clients-btn
              onClick={() => onOpenClients()}
            >
              {tr('Все устройства', 'All devices')}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
