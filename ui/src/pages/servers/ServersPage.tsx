import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  autoConfigureServer,
  deleteServer,
  deleteServerClient,
  getServerClients,
  getServerShare,
  getStore,
  resetServerClientTraffic,
  saveServer,
  saveServerClient,
  toggleServerClient,
} from '../../api/client';
import type { InboundClient, InboundServer } from '../../api/types';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input, Select, Toggle } from '../../components/Controls';
import { Modal } from '../../components/Modal';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import { maskPrivateText } from '../../state/privacy';
import styles from '../sections/SectionsPage.module.css';

const SERVER_PROTOCOLS = [
  'vless',
  'hysteria2',
  'tuic',
  'shadowsocks',
  'trojan',
  'awg',
  'wireguard',
  'mixed',
  'socks',
];

function formatBytes(bytes?: number): string {
  const n = typeof bytes === 'number' && Number.isFinite(bytes) ? bytes : 0;
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function copyText(text: string): void {
  if (!text) return;
  if (navigator.clipboard?.writeText) {
    void navigator.clipboard.writeText(text).then(
      () => pushToast(t('servers.copied'), 'ok'),
      () => pushToast(t('common.error'), 'err'),
    );
  }
}

export function ServersPage() {
  const [servers, setServers] = useState<InboundServer[]>([]);
  const [loading, setLoading] = useState(true);

  const [editorOpen, setEditorOpen] = useState(false);
  const [editing, setEditing] = useState<InboundServer | null>(null);
  const [label, setLabel] = useState('');
  const [protocol, setProtocol] = useState('vless');
  const [listenPort, setListenPort] = useState('8443');
  const [publicHost, setPublicHost] = useState('');
  const [publicPort, setPublicPort] = useState('');
  const [security, setSecurity] = useState('reality');
  const [routingMode, setRoutingMode] = useState('rules');
  const [enabled, setEnabled] = useState(true);
  const [serverUuid, setServerUuid] = useState('');
  const [password, setPassword] = useState('');
  const [method, setMethod] = useState('');
  const [tlsSni, setTlsSni] = useState('');
  const [realitySni, setRealitySni] = useState('');
  const [realityPriv, setRealityPriv] = useState('');
  const [realityPub, setRealityPub] = useState('');
  const [realityShortId, setRealityShortId] = useState('');
  const [saving, setSaving] = useState(false);

  const [shareOpen, setShareOpen] = useState(false);
  const [shareData, setShareData] = useState<{
    label: string;
    uri: string;
    wgConf: string;
    subUrl: string;
  } | null>(null);

  const [clientsServer, setClientsServer] = useState<InboundServer | null>(
    null,
  );
  const [clients, setClients] = useState<InboundClient[]>([]);
  const [clientsLoading, setClientsLoading] = useState(false);
  const [newClientName, setNewClientName] = useState('');
  const [newClientLimitGb, setNewClientLimitGb] = useState('');
  const [newClientIpLimit, setNewClientIpLimit] = useState('');

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const store = await getStore();
      setServers(store.servers || []);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const openEditor = (srv: InboundServer | null) => {
    setEditing(srv);
    setLabel(srv?.label || '');
    setProtocol(srv?.protocol || 'vless');
    setListenPort(srv?.listen_port ? String(srv.listen_port) : '8443');
    setPublicHost(srv?.public_host || '');
    setPublicPort(srv?.public_port ? String(srv.public_port) : '');
    setSecurity(srv?.security || 'reality');
    setRoutingMode(srv?.routing_mode || 'rules');
    setEnabled(srv ? srv.enabled !== false : true);
    setServerUuid(srv?.server_uuid || '');
    setPassword(srv?.password || '');
    setMethod(srv?.method || '');
    setTlsSni(srv?.tls_server_name || '');
    setRealitySni(srv?.reality_handshake_server || '');
    setRealityPriv(srv?.reality_private_key || '');
    setRealityPub(srv?.reality_public_key || '');
    setRealityShortId(srv?.reality_short_id || '');
    setEditorOpen(true);
  };

  const handleAutoConfig = async () => {
    try {
      const res = await autoConfigureServer(protocol);
      if (typeof res.server_uuid === 'string') setServerUuid(res.server_uuid);
      if (typeof res.uuid === 'string') setServerUuid(res.uuid);
      if (typeof res.password === 'string') setPassword(res.password);
      if (typeof res.method === 'string') setMethod(res.method);
      if (typeof res.reality_private_key === 'string') {
        setRealityPriv(res.reality_private_key);
      }
      if (typeof res.private_key === 'string') setRealityPriv(res.private_key);
      if (typeof res.reality_public_key === 'string') {
        setRealityPub(res.reality_public_key);
      }
      if (typeof res.public_key === 'string') setRealityPub(res.public_key);
      if (typeof res.reality_short_id === 'string') {
        setRealityShortId(res.reality_short_id);
      }
      if (typeof res.short_id === 'string') setRealityShortId(res.short_id);
      if (typeof res.listen_port === 'number' && !listenPort) {
        setListenPort(String(res.listen_port));
      }
      pushToast(t('servers.keysGenerated'), 'ok');
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const handleSave = async () => {
    const portNum = Number.parseInt(listenPort, 10);
    if (!Number.isFinite(portNum) || portNum < 1 || portNum > 65535) {
      pushToast(t('settings.errBadPort'), 'err');
      return;
    }
    const pubPortNum = publicPort.trim()
      ? Number.parseInt(publicPort, 10)
      : 0;
    if (
      publicPort.trim() &&
      (!Number.isFinite(pubPortNum) || pubPortNum < 1 || pubPortNum > 65535)
    ) {
      pushToast(t('settings.errBadPort'), 'err');
      return;
    }
    setSaving(true);
    try {
      await saveServer({
        ...(editing || {}),
        id: editing?.id || `srv_${Date.now().toString(36)}`,
        label: label.trim() || `${protocol.toUpperCase()} ${portNum}`,
        protocol,
        listen: editing?.listen || '::',
        listen_port: portNum,
        public_host: publicHost.trim(),
        public_port: pubPortNum,
        security,
        routing_mode: routingMode,
        enabled,
        server_uuid: serverUuid.trim(),
        password: password,
        method: method.trim(),
        tls_server_name: tlsSni.trim(),
        reality_handshake_server: realitySni.trim(),
        reality_private_key: realityPriv.trim(),
        reality_public_key: realityPub.trim(),
        reality_short_id: realityShortId.trim(),
      });
      pushToast(t('servers.saved'), 'ok');
      setEditorOpen(false);
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async (srv: InboundServer) => {
    const name = srv.label || srv.id;
    if (!window.confirm(t('servers.confirmDelete', { name }))) return;
    try {
      await deleteServer(srv.id);
      pushToast(t('servers.deleted'), 'ok');
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const openShare = async (srv: InboundServer) => {
    try {
      const res = await getServerShare(srv.id);
      setShareData({
        label: res.label || srv.label || srv.id,
        uri: res.uri || '',
        wgConf: res.wg_conf || '',
        subUrl: res.sub_url || '',
      });
      setShareOpen(true);
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  const loadClients = useCallback(async (serverId: string) => {
    setClientsLoading(true);
    try {
      const res = await getServerClients(serverId);
      setClients(
        Array.isArray(res.clients) ? (res.clients as InboundClient[]) : [],
      );
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    } finally {
      setClientsLoading(false);
    }
  }, []);

  const openClients = (srv: InboundServer) => {
    setClientsServer(srv);
    setNewClientName('');
    setNewClientLimitGb('');
    setNewClientIpLimit('');
    void loadClients(srv.id);
  };

  const handleAddClient = async () => {
    if (!clientsServer) return;
    const trimmed = newClientName.trim();
    if (!trimmed) {
      pushToast(t('servers.errClientName'), 'err');
      return;
    }
    const gb = Number.parseFloat(newClientLimitGb);
    const totalLimitBytes =
      Number.isFinite(gb) && gb > 0 ? Math.round(gb * 1024 * 1024 * 1024) : 0;
    const ipLimitNum = Number.parseInt(newClientIpLimit, 10);
    const ipLimit =
      Number.isFinite(ipLimitNum) && ipLimitNum > 0 ? ipLimitNum : 0;
    try {
      await saveServerClient(clientsServer.id, {
        name: trimmed,
        enabled: true,
        total_limit_bytes: totalLimitBytes,
        ip_limit: ipLimit,
      });
      setNewClientName('');
      setNewClientLimitGb('');
      setNewClientIpLimit('');
      await loadClients(clientsServer.id);
      await load();
      pushToast(t('servers.clientSaved'), 'ok');
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    }
  };

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.servers')}</h1>
        <Button variant="primary" onClick={() => openEditor(null)}>
          + {t('servers.add')}
        </Button>
      </div>

      <Card>
        {loading && servers.length === 0 ? (
          <p class={styles.muted}>{t('app.loading')}</p>
        ) : servers.length === 0 ? (
          <p class={styles.muted}>{t('servers.empty')}</p>
        ) : (
          <div class={styles.tableWrap}>
            <table class={styles.table}>
              <thead>
                <tr>
                  <th>{t('common.status')}</th>
                  <th>{t('sections.name')}</th>
                  <th>{t('outbounds.type')}</th>
                  <th>{t('servers.listenPort')}</th>
                  <th>{t('servers.endpoint')}</th>
                  <th>{t('servers.security')}</th>
                  <th>{t('servers.clients')}</th>
                  <th>{t('common.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {servers.map((srv) => {
                  const host = srv.public_host || '-';
                  const port = srv.public_port || srv.listen_port || 0;
                  const endpoint =
                    host !== '-' && port > 0
                      ? maskPrivateText(`${host}:${port}`)
                      : '-';
                  return (
                    <tr key={srv.id}>
                      <td>
                        <Badge tone={srv.enabled ? 'ok' : 'neutral'}>
                          {srv.enabled ? t('common.on') : t('common.off')}
                        </Badge>
                      </td>
                      <td>{srv.label || srv.id}</td>
                      <td>
                        <Badge tone="accent">{srv.protocol}</Badge>
                      </td>
                      <td style={{ fontVariantNumeric: 'tabular-nums' }}>
                        {srv.listen_port || '-'}
                      </td>
                      <td style={{ fontVariantNumeric: 'tabular-nums' }}>
                        {endpoint}
                      </td>
                      <td>{srv.security || '-'}</td>
                      <td style={{ fontVariantNumeric: 'tabular-nums' }}>
                        {srv.clients?.length ?? 0}
                      </td>
                      <td>
                        <div class={styles.rowActions}>
                          <Button size="sm" onClick={() => openClients(srv)}>
                            {t('servers.clients')}
                          </Button>
                          <Button size="sm" onClick={() => void openShare(srv)}>
                            {t('servers.share')}
                          </Button>
                          <Button size="sm" onClick={() => openEditor(srv)}>
                            {t('common.edit')}
                          </Button>
                          <Button
                            size="sm"
                            variant="danger"
                            onClick={() => void handleDelete(srv)}
                          >
                            {t('common.delete')}
                          </Button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </Card>

      <Modal
        open={editorOpen}
        title={editing ? t('common.edit') : t('servers.add')}
        onClose={() => setEditorOpen(false)}
        footer={
          <>
            <Button onClick={() => void handleAutoConfig()}>
              {t('servers.autoKeys')}
            </Button>
            <Button onClick={() => setEditorOpen(false)}>
              {t('app.cancel')}
            </Button>
            <Button
              variant="primary"
              disabled={saving}
              onClick={() => void handleSave()}
            >
              {t('app.save')}
            </Button>
          </>
        }
      >
        <div class={styles.formGrid}>
          <label class={styles.field}>
            <span>{t('sections.name')}</span>
            <Input
              value={label}
              onInput={(ev) => setLabel((ev.target as HTMLInputElement).value)}
            />
          </label>
          <label class={styles.field}>
            <span>{t('outbounds.type')}</span>
            <Select
              value={protocol}
              onChange={(ev) =>
                setProtocol((ev.target as HTMLSelectElement).value)
              }
            >
              {SERVER_PROTOCOLS.map((p) => (
                <option key={p} value={p}>
                  {p}
                </option>
              ))}
            </Select>
          </label>
          <label class={styles.field}>
            <span>{t('servers.listenPort')}</span>
            <Input
              type="number"
              value={listenPort}
              onInput={(ev) =>
                setListenPort((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('servers.publicHost')}</span>
            <Input
              value={publicHost}
              placeholder="vpn.example.com"
              onInput={(ev) =>
                setPublicHost((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('servers.publicPort')}</span>
            <Input
              type="number"
              value={publicPort}
              onInput={(ev) =>
                setPublicPort((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('servers.security')}</span>
            <Select
              value={security}
              onChange={(ev) =>
                setSecurity((ev.target as HTMLSelectElement).value)
              }
            >
              <option value="none">none</option>
              <option value="tls">tls</option>
              <option value="reality">reality</option>
            </Select>
          </label>
          <label class={styles.field}>
            <span>{t('servers.routingMode')}</span>
            <Select
              value={routingMode}
              onChange={(ev) =>
                setRoutingMode((ev.target as HTMLSelectElement).value)
              }
            >
              <option value="rules">rules</option>
              <option value="direct">direct</option>
              <option value="section">section</option>
            </Select>
          </label>
          {security === 'reality' && (
            <>
              <label class={styles.field}>
                <span>Reality SNI</span>
                <Input
                  value={realitySni}
                  onInput={(ev) =>
                    setRealitySni((ev.target as HTMLInputElement).value)
                  }
                />
              </label>
              <label class={styles.field}>
                <span>Reality Public Key</span>
                <Input
                  value={realityPub}
                  onInput={(ev) =>
                    setRealityPub((ev.target as HTMLInputElement).value)
                  }
                />
              </label>
              <label class={styles.field}>
                <span>Reality Short ID</span>
                <Input
                  value={realityShortId}
                  onInput={(ev) =>
                    setRealityShortId((ev.target as HTMLInputElement).value)
                  }
                />
              </label>
            </>
          )}
          {security === 'tls' && (
            <label class={styles.field}>
              <span>TLS SNI</span>
              <Input
                value={tlsSni}
                onInput={(ev) =>
                  setTlsSni((ev.target as HTMLInputElement).value)
                }
              />
            </label>
          )}
          <Toggle
            checked={enabled}
            onChange={setEnabled}
            label={t('sections.enabled')}
          />
        </div>
      </Modal>

      <Modal
        open={shareOpen}
        title={shareData ? `${t('servers.share')}: ${shareData.label}` : t('servers.share')}
        onClose={() => setShareOpen(false)}
        footer={
          <Button onClick={() => setShareOpen(false)}>{t('app.close')}</Button>
        }
      >
        <div class={styles.formGrid}>
          {shareData?.uri && (
            <div class={styles.field}>
              <span>URI</span>
              <textarea
                class={styles.textarea}
                rows={4}
                readOnly
                value={maskPrivateText(shareData.uri)}
              />
              <Button size="sm" onClick={() => copyText(shareData.uri)}>
                {t('servers.copy')}
              </Button>
            </div>
          )}
          {shareData?.wgConf && (
            <div class={styles.field}>
              <span>WireGuard / AWG</span>
              <textarea
                class={styles.textarea}
                rows={6}
                readOnly
                value={maskPrivateText(shareData.wgConf)}
              />
              <Button size="sm" onClick={() => copyText(shareData.wgConf)}>
                {t('servers.copy')}
              </Button>
            </div>
          )}
          {shareData?.subUrl && (
            <div class={styles.field}>
              <span>Subscription path</span>
              <Input readOnly value={maskPrivateText(shareData.subUrl)} />
              <Button size="sm" onClick={() => copyText(shareData.subUrl)}>
                {t('servers.copy')}
              </Button>
            </div>
          )}
          {!shareData?.uri && !shareData?.wgConf && !shareData?.subUrl && (
            <p class={styles.muted}>{t('servers.noShare')}</p>
          )}
        </div>
      </Modal>

      <Modal
        open={clientsServer !== null}
        title={
          clientsServer
            ? `${t('servers.clients')}: ${clientsServer.label || clientsServer.id}`
            : t('servers.clients')
        }
        onClose={() => setClientsServer(null)}
        footer={
          <Button onClick={() => setClientsServer(null)}>
            {t('app.close')}
          </Button>
        }
      >
        <div class={styles.modalBody}>
          <div class={styles.headerActions}>
            <Input
              placeholder={t('servers.clientName')}
              value={newClientName}
              onInput={(ev) =>
                setNewClientName((ev.target as HTMLInputElement).value)
              }
            />
            <Input
              type="number"
              placeholder={t('servers.limitGb')}
              value={newClientLimitGb}
              onInput={(ev) =>
                setNewClientLimitGb((ev.target as HTMLInputElement).value)
              }
            />
            <Input
              type="number"
              placeholder={t('servers.ipLimit')}
              value={newClientIpLimit}
              onInput={(ev) =>
                setNewClientIpLimit((ev.target as HTMLInputElement).value)
              }
            />
            <Button variant="primary" onClick={() => void handleAddClient()}>
              + {t('servers.addClient')}
            </Button>
          </div>

          {clientsLoading && clients.length === 0 ? (
            <p class={styles.muted}>{t('app.loading')}</p>
          ) : clients.length === 0 ? (
            <p class={styles.muted}>{t('servers.noClients')}</p>
          ) : (
            <div class={styles.tableWrap}>
              <table class={styles.table}>
                <thead>
                  <tr>
                    <th>{t('common.status')}</th>
                    <th>{t('sections.name')}</th>
                    <th>{t('servers.traffic')}</th>
                    <th>{t('common.actions')}</th>
                  </tr>
                </thead>
                <tbody>
                  {clients.map((cli) => (
                    <tr key={cli.id}>
                      <td>
                        <Badge
                          tone={
                            cli.status === 'active'
                              ? 'ok'
                              : cli.status === 'disabled'
                                ? 'neutral'
                                : 'warn'
                          }
                        >
                          {cli.status ||
                            (cli.enabled ? t('common.on') : t('common.off'))}
                        </Badge>
                      </td>
                      <td>{cli.name || cli.id}</td>
                      <td style={{ fontVariantNumeric: 'tabular-nums' }}>
                        {formatBytes((cli.up || 0) + (cli.down || 0))}
                        {cli.total_limit_bytes
                          ? ` / ${formatBytes(cli.total_limit_bytes)}`
                          : ''}
                      </td>
                      <td>
                        <div class={styles.rowActions}>
                          <Button
                            size="sm"
                            onClick={() => {
                              if (!clientsServer) return;
                              void toggleServerClient(
                                clientsServer.id,
                                cli.id,
                                !cli.enabled,
                              )
                                .then(() => loadClients(clientsServer.id))
                                .catch((err) =>
                                  pushToast(
                                    err instanceof Error
                                      ? err.message
                                      : t('common.error'),
                                    'err',
                                  ),
                                );
                            }}
                          >
                            {cli.enabled ? t('common.off') : t('common.on')}
                          </Button>
                          <Button
                            size="sm"
                            onClick={() => {
                              const payload = cli.uri || cli.wg_conf || '';
                              copyText(payload);
                            }}
                          >
                            {t('servers.copy')}
                          </Button>
                          <Button
                            size="sm"
                            onClick={() => {
                              if (!clientsServer) return;
                              void resetServerClientTraffic(
                                clientsServer.id,
                                cli.id,
                              )
                                .then(() => loadClients(clientsServer.id))
                                .catch((err) =>
                                  pushToast(
                                    err instanceof Error
                                      ? err.message
                                      : t('common.error'),
                                    'err',
                                  ),
                                );
                            }}
                          >
                            {t('servers.resetTraffic')}
                          </Button>
                          <Button
                            size="sm"
                            variant="danger"
                            onClick={() => {
                              if (!clientsServer) return;
                              void deleteServerClient(clientsServer.id, cli.id)
                                .then(() => loadClients(clientsServer.id))
                                .then(() => load())
                                .catch((err) =>
                                  pushToast(
                                    err instanceof Error
                                      ? err.message
                                      : t('common.error'),
                                    'err',
                                  ),
                                );
                            }}
                          >
                            {t('common.delete')}
                          </Button>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      </Modal>
    </div>
  );
}
