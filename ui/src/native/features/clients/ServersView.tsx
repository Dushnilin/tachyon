import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import {
  IconEdit,
  IconPlus,
  IconQrCode,
  IconSearch,
  IconShield,
  IconTrash,
  IconUsers,
} from '../../components/Icons';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import type { ScreenProps } from '../../shell/screenRegistry';
import { useAppSelector } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import '../../styles/clients.css';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asRecord, asString } from '../dashboard/helpers';
import { entityId, entityLabel, refreshStoreSnapshot } from '../routes/types';
import { ServerClientsModal } from './ServerClientsModal';
import { ServerModal } from './ServerModal';
import { ServerShareModal } from './ServerShareModal';
import { ServerSubscriptionModal } from './ServerSubscriptionModal';
import { getProtocolLabel, readClientsEntities } from './types';

export default function ServersView(_props: ScreenProps) {
  const store = useAppSelector((s) => s.store);
  const [search, setSearch] = useState('');
  const [subWanOpen, setSubWanOpen] = useState(false);
  const [subWanEnabled, setSubWanEnabled] = useState(false);
  const [subWanDomain, setSubWanDomain] = useState('');
  const [subWanPort, setSubWanPort] = useState('8449');
  const [subWanCert, setSubWanCert] = useState('');
  const [subWanKey, setSubWanKey] = useState('');
  const [subWanStatusText, setSubWanStatusText] = useState('');
  const [subWanBusy, setSubWanBusy] = useState(false);

  const entities = useMemo(() => readClientsEntities(store), [store]);

  useEffect(() => {
    let active = true;
    endpoints.servers
      .subWanStatus()
      .then((res) => {
        if (!active) return;
        const sw = asRecord(res.sub_wan);
        setSubWanEnabled(asBool(sw.enabled, false));
        if (asString(sw.domain)) setSubWanDomain(asString(sw.domain));
        if (asNumber(sw.port, 0)) setSubWanPort(String(asNumber(sw.port, 8449)));
        if (asString(sw.cert_path)) setSubWanCert(asString(sw.cert_path));
        if (asString(sw.key_path)) setSubWanKey(asString(sw.key_path));
        const issues = Array.isArray(sw.issues) ? sw.issues.map(String) : [];
        if (issues.length > 0) {
          setSubWanStatusText(`${tr('Проверка', 'Preflight')}: ${issues.join('; ')}`);
        } else if (asBool(sw.enabled, false)) {
          setSubWanStatusText(`${tr('Активно', 'Active')}: ${asString(sw.wan_url)}`);
        } else {
          setSubWanStatusText(tr('Готово (сейчас отключено)', 'Preflight OK (disabled)'));
        }
      })
      .catch(() => null);
    return () => {
      active = false;
    };
  }, []);

  const filteredServers = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return entities.servers;
    return entities.servers.filter((srv) => {
      const label = entityLabel(srv).toLowerCase();
      const proto = asString(srv.protocol).toLowerCase();
      const host = asString(srv.public_host).toLowerCase();
      return label.includes(q) || proto.includes(q) || host.includes(q);
    });
  }, [entities.servers, search]);

  const handleApplySubWan = async () => {
    setSubWanBusy(true);
    try {
      const res = await endpoints.servers.subWanApply({
        enabled: subWanEnabled,
        domain: subWanDomain.trim(),
        port: Number(subWanPort) || 8449,
        cert_path: subWanCert.trim(),
        key_path: subWanKey.trim(),
      });
      const sw = asRecord(res.sub_wan);
      setSubWanStatusText(
        subWanEnabled
          ? `${tr('Публикация применена', 'WAN listener applied')}: ${asString(sw.wan_url)}`
          : tr('Публикация подписок отключена', 'WAN listener disabled'),
      );
      showToast(tr('Настройки Sub-WAN сохранены', 'Sub-WAN settings applied'), 'success');
    } catch (err) {
      const msg = err instanceof Error ? err.message : tr('Ошибка Sub-WAN', 'Sub-WAN error');
      setSubWanStatusText(msg);
      showToast(msg, 'error');
    } finally {
      setSubWanBusy(false);
    }
  };

  const handleToggle = async (srv: JsonRecord, next: boolean) => {
    try {
      await endpoints.servers.save({ ...srv, id: entityId(srv), enabled: next });
      await refreshStoreSnapshot().catch(() => null);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка переключения сервера', 'Toggle failed'),
        'error',
      );
    }
  };

  const handleDelete = async (srv: JsonRecord) => {
    const srvId = entityId(srv);
    const ok = await confirmDialog({
      title: tr('Удалить сервер', 'Delete server'),
      message: tr(
        `Удалить входящий сервер «${entityLabel(srv)}»?`,
        `Delete inbound server "${entityLabel(srv)}"?`,
      ),
      confirmLabel: tr('Удалить', 'Delete'),
      danger: true,
    });
    if (!ok) return;
    try {
      await endpoints.servers.delete(srvId);
      await refreshStoreSnapshot().catch(() => null);
      showToast(tr('Сервер удалён', 'Server deleted'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка удаления', 'Delete failed'),
        'error',
      );
    }
  };

  const openServerModal = (initial?: JsonRecord | null) => {
    const id = openModal({
      title: initial
        ? tr('Редактирование сервера', 'Edit Server')
        : tr('Новый входящий сервер', 'New Inbound Server'),
      size: 'lg',
      content: (
        <ServerModal
          initial={initial}
          sections={entities.sections}
          onClose={() => closeModal(id)}
          onSaved={() => void refreshStoreSnapshot().catch(() => null)}
        />
      ),
    });
  };

  const openShareModal = (srv: JsonRecord) => {
    const srvId = entityId(srv);
    const id = openModal({
      title: `${tr('Подписка / QR', 'Share / QR')} — ${entityLabel(srv)}`,
      size: 'md',
      content: (
        <ServerShareModal
          serverId={srvId}
          serverLabel={entityLabel(srv)}
          protocol={asString(srv.protocol)}
          onClose={() => closeModal(id)}
        />
      ),
    });
  };

  const openSubscriptionModal = () => {
    const id = openModal({
      title: tr('Настроить подписку', 'Configure subscription'),
      size: 'lg',
      content: (
        <ServerSubscriptionModal
          settings={asRecord(store?.settings)}
          servers={entities.servers}
          onClose={() => closeModal(id)}
          onSaved={() => void refreshStoreSnapshot().catch(() => null)}
        />
      ),
    });
  };

  const openClientsModal = (srv: JsonRecord) => {
    const srvId = entityId(srv);
    const proto = asString(srv.protocol).toLowerCase();
    const isWg = proto === 'awg' || proto === 'wireguard';
    const id = openModal({
      title: `${isWg ? tr('Пиры', 'Peers') : tr('Клиенты', 'Clients')} — ${entityLabel(srv)}`,
      size: 'lg',
      content: (
        <ServerClientsModal
          serverId={srvId}
          serverLabel={entityLabel(srv)}
          protocol={proto}
          onClose={() => closeModal(id)}
          onChanged={() => void refreshStoreSnapshot().catch(() => null)}
        />
      ),
    });
  };

  return (
    <section class="ty-stack" data-screen="servers">
      <div class="card ty-stack">
        <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
          <div class="ty-stack" style={{ gap: '2px' }}>
            <div class="card-title" style={{ marginBottom: 0 }}>
              {tr('Серверы (Inbound)', 'Inbound Servers')} ({entities.servers.length})
            </div>
            <div class="ty-muted" style={{ fontSize: '12.5px' }}>
              {tr(
                'Входящие VPN и прокси-серверы на роутере для внешних устройств',
                'Inbound VPN and proxy servers hosted on the router',
              )}
            </div>
          </div>

          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <button
              type="button"
              class="btn btn-sm"
              onClick={openSubscriptionModal}
            >
              <IconQrCode size={14} />
              <span>{tr('Настроить подписку', 'Configure subscription')}</span>
            </button>
            <button
              type="button"
              class="btn btn-sm"
              onClick={() => setSubWanOpen((prev) => !prev)}
            >
              <IconShield size={14} />
              <span>{tr('Sub-WAN HTTPS', 'Sub-WAN HTTPS')}</span>
            </button>
            <button
              type="button"
              class="btn btn-primary btn-sm"
              onClick={() => openServerModal(null)}
            >
              <IconPlus size={14} />
              <span>{tr('Добавить сервер', 'Add server')}</span>
            </button>
          </div>
        </div>

        <div class="ty-row" style={{ gap: '8px' }}>
          <IconSearch size={14} />
          <input
            type="search"
            class="ty-input"
            value={search}
            placeholder={tr('Поиск по названию, протоколу или хосту...', 'Search by label, protocol or host...')}
            onInput={(ev) => setSearch((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      {subWanOpen && (
        <div class="card ty-stack" data-sub-wan-panel="true">
          <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
            <strong>{tr('Изолированная публикация подписок по HTTPS (Sub-WAN)', 'Isolated WAN HTTPS Subscription Listener')}</strong>
            <Switch checked={subWanEnabled} onChange={setSubWanEnabled} />
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <input
              type="text"
              class="ty-input mono"
              style={{ flex: 2, minWidth: '160px' }}
              placeholder="sub.example.com"
              value={subWanDomain}
              onInput={(ev) => setSubWanDomain((ev.currentTarget as HTMLInputElement).value)}
            />
            <input
              type="number"
              min={443}
              max={65535}
              class="ty-input ty-tabnum"
              style={{ maxWidth: '100px' }}
              value={subWanPort}
              onInput={(ev) => setSubWanPort((ev.currentTarget as HTMLInputElement).value)}
            />
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <input
              type="text"
              class="ty-input mono"
              style={{ flex: 1, minWidth: '180px' }}
              placeholder="/etc/acme/example.com/fullchain.cer"
              value={subWanCert}
              onInput={(ev) => setSubWanCert((ev.currentTarget as HTMLInputElement).value)}
            />
            <input
              type="text"
              class="ty-input mono"
              style={{ flex: 1, minWidth: '180px' }}
              placeholder="/etc/acme/example.com/example.com.key"
              value={subWanKey}
              onInput={(ev) => setSubWanKey((ev.currentTarget as HTMLInputElement).value)}
            />
          </div>
          <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
            <span class="ty-muted" style={{ fontSize: '12px' }}>
              {subWanStatusText}
            </span>
            <button
              type="button"
              class="btn btn-sm btn-primary"
              disabled={subWanBusy}
              onClick={() => void handleApplySubWan()}
            >
              {tr('Применить Sub-WAN', 'Apply Sub-WAN')}
            </button>
          </div>
        </div>
      )}

      {filteredServers.length === 0 ? (
        <div class="card ty-muted" style={{ textAlign: 'center', padding: '24px' }}>
          {tr('Входящие серверы ещё не созданы', 'No inbound servers configured yet')}
        </div>
      ) : (
        <div class="ty-clients-grid">
          {filteredServers.map((srv) => {
            const srvId = entityId(srv);
            const enabled = asBool(srv.enabled, true);
            const proto = asString(srv.protocol, 'vless').toLowerCase();
            const isWg = proto === 'awg' || proto === 'wireguard';
            const clientsCount = Array.isArray(srv.clients) ? srv.clients.length : 0;
            const country = asString(srv.country).toUpperCase();
            const port = asNumber(srv.listen_port, 0);
            const pubHost = asString(srv.public_host);
            const pubPort = asNumber(srv.public_port, 0) || port;

            return (
              <article key={srvId} class="ty-server-card" data-server-id={srvId}>
                <div class="ty-server-card__head">
                  <div style={{ minWidth: 0 }}>
                    <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                      <strong style={{ fontSize: '14px' }}>{entityLabel(srv)}</strong>
                      {country && <span class="badge mono">{country}</span>}
                    </div>
                    <div class="ty-server-card__meta">
                      <span>{getProtocolLabel(proto)}</span>
                      {port > 0 && <span class="mono">:{port}</span>}
                      {pubHost && (
                        <span class="mono">
                          {pubHost}:{pubPort}
                        </span>
                      )}
                    </div>
                  </div>
                  <Switch
                    checked={enabled}
                    onChange={(next) => void handleToggle(srv, next)}
                  />
                </div>

                <div class="ty-row" style={{ flexWrap: 'wrap', gap: '4px' }}>
                  <span class={`badge ${enabled ? 'badge-ok' : ''}`}>
                    {enabled ? tr('Включён', 'Enabled') : tr('Отключён', 'Disabled')}
                  </span>
                  {asString(srv.security) && (
                    <span class="badge">{asString(srv.security).toUpperCase()}</span>
                  )}
                  {asString(srv.transport) && (
                    <span class="badge">{asString(srv.transport).toUpperCase()}</span>
                  )}
                  <span class="badge ty-tabnum">
                    {clientsCount} {isWg ? tr('пиров', 'peers') : tr('клиентов', 'clients')}
                  </span>
                </div>

                <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap', marginTop: 'auto' }}>
                  <button
                    type="button"
                    class="btn btn-sm btn-primary"
                    onClick={() => openShareModal(srv)}
                  >
                    <IconQrCode size={13} />
                    <span>{tr('Подписка / QR', 'Share / QR')}</span>
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => openClientsModal(srv)}
                  >
                    <IconUsers size={13} />
                    <span>{isWg ? tr('Пиры', 'Peers') : tr('Клиенты', 'Clients')}</span>
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => openServerModal(srv)}
                  >
                    <IconEdit size={13} />
                    <span>{tr('Изменить', 'Edit')}</span>
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm btn-danger"
                    onClick={() => void handleDelete(srv)}
                  >
                    <IconTrash size={13} />
                    <span>{tr('Удалить', 'Delete')}</span>
                  </button>
                </div>
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}
