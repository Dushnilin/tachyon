import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import { IconCopy, IconDownload, IconEdit, IconPlus, IconQrCode, IconRefresh, IconTrash } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { qrSvgDataUri } from '../../helpers/qr';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString, prettyBytes } from '../dashboard/helpers';
import { copyToClipboard, downloadTextFile, formatClientExpiry } from './types';

export interface ServerClientsModalProps {
  serverId: string;
  serverLabel: string;
  protocol: string;
  onClose: () => void;
  onChanged?: () => void;
}

function generateUuidV4(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0;
    const v = c === 'x' ? r : (r & 0x3) | 0x8;
    return v.toString(16);
  });
}

const UUID_CLIENT_PROTOS = new Set(['vless', 'vmess', 'tuic', 'tewfai']);

export function ServerClientsModal({
  serverId,
  serverLabel,
  protocol,
  onClose,
  onChanged,
}: ServerClientsModalProps) {
  const isWgProto = protocol === 'awg' || protocol === 'wireguard';
  const isUuidProto = !isWgProto && UUID_CLIENT_PROTOS.has(protocol);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [data, setData] = useState<JsonRecord | null>(null);
  const [qrOpenId, setQrOpenId] = useState<string | null>(null);
  const [qrModeById, setQrModeById] = useState<Record<string, 'conf' | 'vpn'>>({});
  const [zoomedQrSrc, setZoomedQrSrc] = useState<string | null>(null);

  const [newName, setNewName] = useState('');
  const [newSecret, setNewSecret] = useState(() => (isUuidProto ? generateUuidV4() : ''));
  const [newLimitMb, setNewLimitMb] = useState('0');
  const [newIpLimit, setNewIpLimit] = useState('0');
  const [newExpiry, setNewExpiry] = useState('');
  const [newWgIp, setNewWgIp] = useState('');
  const [batchCount, setBatchCount] = useState('');
  const [batchPrefix, setBatchPrefix] = useState('client');
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState<{ name: string; limitMb: string; ipLimit: string; expiry: string; wgIp: string }>({
    name: '',
    limitMb: '0',
    ipLimit: '0',
    expiry: '',
    wgIp: '',
  });

  const toExpiryUnix = (localDt: string): number => {
    const trimmed = localDt.trim();
    if (!trimmed) return 0;
    const ms = Date.parse(trimmed);
    return Number.isFinite(ms) && ms > 0 ? Math.floor(ms / 1000) : 0;
  };

  const toExpiryInput = (raw: unknown): string => {
    const n = asNumber(raw, 0);
    if (n <= 0) return '';
    const d = new Date(n > 100_000_000_000 ? n : n * 1000);
    const pad = (v: number) => String(v).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
  };

  const loadClients = async () => {
    setLoading(true);
    setError('');
    try {
      const res = await endpoints.servers.clients(serverId);
      setData(res);
    } catch (err) {
      setError(
        err instanceof Error
          ? err.message
          : tr('Не удалось загрузить клиентов', 'Failed to load clients'),
      );
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadClients();
  }, [serverId]);

  useEffect(() => {
    if (!zoomedQrSrc) return;
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') {
        ev.preventDefault();
        ev.stopPropagation();
        setZoomedQrSrc(null);
      }
    };
    document.addEventListener('keydown', onKeyDown, true);
    return () => document.removeEventListener('keydown', onKeyDown, true);
  }, [zoomedQrSrc]);

  const clients = Array.isArray(data?.clients)
    ? (data.clients as JsonRecord[])
    : [];
  const activeCount = asNumber(data?.active_count, 0);
  const clientsManaged = asBool(data?.clients_managed, false);
  const awgLocalAddress = asString(data?.awg_local_address, '');

  const handleAddClient = async () => {
    const trimmed = newName.trim();
    if (!trimmed) {
      setError(tr('Укажите имя клиента или пира', 'Enter client or peer name'));
      return;
    }
    setBusy(true);
    setError('');
    try {
      const limitBytes = Math.max(0, Math.floor(Number(newLimitMb) || 0)) * 1024 * 1024;
      const client: JsonRecord = {
        name: trimmed,
        enabled: true,
        total_limit_bytes: limitBytes,
        ip_limit: Math.max(0, Math.floor(Number(newIpLimit) || 0)),
        expiry_time: toExpiryUnix(newExpiry),
      };
      if (isWgProto && newWgIp.trim()) {
        client.wg_client_ip = newWgIp.trim();
      }
      if (newSecret.trim()) {
        if (isWgProto) client.wg_public_key = newSecret.trim();
        else if (isUuidProto) {
          client.uuid = newSecret.trim();
        } else {
          client.password = newSecret.trim();
        }
      }
      await endpoints.servers.saveClient({ server_id: serverId, client });
      setNewName('');
      setNewSecret(isUuidProto ? generateUuidV4() : '');
      setNewWgIp('');
      setNewExpiry('');
      showToast(
        isWgProto ? tr('Пир добавлен', 'Peer added') : tr('Клиент добавлен', 'Client added'),
        'success',
      );
      onChanged?.();
      await loadClients();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : tr('Ошибка добавления клиента', 'Failed to add client'),
      );
    } finally {
      setBusy(false);
    }
  };

  const handleBatchAdd = async () => {
    const count = Math.floor(Number(batchCount) || 0);
    if (count < 1 || count > 50) {
      setError(tr('Укажите количество от 1 до 50', 'Enter count from 1 to 50'));
      return;
    }
    setBusy(true);
    setError('');
    try {
      const prefix = batchPrefix.trim() || 'client';
      const operations: JsonRecord[] = [];
      for (let i = 1; i <= count; i++) {
        operations.push({
          op: 'upsert',
          server_id: serverId,
          client: {
            name: `${prefix}-${i}`,
            enabled: true,
          },
        });
      }
      await endpoints.servers.batchClients({ operations });
      setBatchCount('');
      showToast(
        tr(`Создано записей: ${count}`, `Created entries: ${count}`),
        'success',
      );
      onChanged?.();
      await loadClients();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : tr('Ошибка пакетного создания', 'Batch add failed'),
      );
    } finally {
      setBusy(false);
    }
  };

  const startEdit = (cli: JsonRecord) => {
    setEditingId(asString(cli.id));
    setEditDraft({
      name: asString(cli.name),
      limitMb: String(Math.round(asNumber(cli.total_limit_bytes, 0) / (1024 * 1024))),
      ipLimit: String(asNumber(cli.ip_limit, 0)),
      expiry: toExpiryInput(cli.expiry_time),
      wgIp: asString(cli.wg_client_ip),
    });
  };

  const handleSaveEdit = async (cli: JsonRecord) => {
    const cleanName = editDraft.name.trim();
    if (!cleanName) return;
    setBusy(true);
    setError('');
    try {
      const client: JsonRecord = {
        ...cli,
        id: asString(cli.id),
        name: cleanName,
        total_limit_bytes: Math.max(0, Math.floor(Number(editDraft.limitMb) || 0)) * 1024 * 1024,
        ip_limit: Math.max(0, Math.floor(Number(editDraft.ipLimit) || 0)),
        expiry_time: toExpiryUnix(editDraft.expiry),
      };
      if (isWgProto && editDraft.wgIp.trim()) {
        client.wg_client_ip = editDraft.wgIp.trim();
      }
      await endpoints.servers.saveClient({ server_id: serverId, client });
      setEditingId(null);
      showToast(tr('Клиент обновлён', 'Client updated'), 'success');
      onChanged?.();
      await loadClients();
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка обновления клиента', 'Failed to update client'));
    } finally {
      setBusy(false);
    }
  };

  const handleToggle = async (cli: JsonRecord) => {
    const cliId = asString(cli.id);
    const enabled = asBool(cli.enabled, true);
    setBusy(true);
    try {
      await endpoints.servers.toggleClient({
        server_id: serverId,
        client_id: cliId,
        enabled: !enabled,
      });
      onChanged?.();
      await loadClients();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка переключения', 'Toggle failed'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const handleResetTraffic = async (cliId: string) => {
    setBusy(true);
    try {
      await endpoints.servers.resetClientTraffic({
        server_id: serverId,
        client_id: cliId,
      });
      showToast(tr('Счётчик трафика сброшен', 'Traffic counter reset'), 'success');
      await loadClients();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка сброса трафика', 'Reset failed'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async (cli: JsonRecord) => {
    const cliId = asString(cli.id);
    const cliName = asString(cli.name, cliId);
    const ok = await confirmDialog({
      title: isWgProto ? tr('Удалить пир', 'Delete peer') : tr('Удалить клиента', 'Delete client'),
      message: tr(`Удалить «${cliName}»?`, `Delete "${cliName}"?`),
      confirmLabel: tr('Удалить', 'Delete'),
      danger: true,
    });
    if (!ok) return;
    setBusy(true);
    try {
      await endpoints.servers.deleteClient({
        server_id: serverId,
        client_id: cliId,
      });
      onChanged?.();
      showToast(tr('Удалено', 'Deleted'), 'success');
      await loadClients();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка удаления', 'Delete failed'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const copyWithToast = (text: string, msg: string) => {
    void copyToClipboard(text).then((ok) =>
      showToast(ok ? msg : tr('Не удалось скопировать', 'Copy failed'), ok ? 'success' : 'error'),
    );
  };

  return (
    <div class="ty-stack">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <div class="ty-muted" style={{ fontSize: '12.5px' }}>
          {serverLabel} · {protocol.toUpperCase()}
          {isWgProto && awgLocalAddress ? ` · ${awgLocalAddress}` : ''}
        </div>
        <button
          type="button"
          class="btn btn-sm"
          disabled={loading || busy}
          onClick={() => void loadClients()}
        >
          <IconRefresh size={13} />
          <span>{tr('Обновить', 'Refresh')}</span>
        </button>
      </div>

      {clientsManaged && activeCount === 0 && !loading && (
        <div class="badge badge-warn" style={{ padding: '8px 10px', whiteSpace: 'normal' }}>
          {isWgProto
            ? tr(
                'Режим нескольких пиров активен, но активных пиров нет. Добавьте хотя бы одного пира.',
                'Multi-peer mode is active, but there are 0 active peers.',
              )
            : tr(
                'Многопользовательский режим активен, но активных клиентов нет. Добавьте хотя бы одного клиента.',
                'Multi-user mode is active, but there are 0 active clients.',
              )}
        </div>
      )}

      {error && (
        <div class="ty-form-row__error" role="alert">
          {error}
        </div>
      )}

      {loading ? (
        <div class="ty-muted">{tr('Загрузка списка...', 'Loading list...')}</div>
      ) : clients.length === 0 ? (
        <div class="ty-muted" style={{ padding: '8px 0' }}>
          {isWgProto
            ? tr('Пиры ещё не добавлены.', 'No peers configured yet.')
            : tr('Клиенты ещё не добавлены.', 'No clients configured yet.')}
        </div>
      ) : (
        <div class="ty-stack" style={{ gap: '8px' }}>
          {clients.map((cli) => {
            const cliId = asString(cli.id);
            const cliName = asString(cli.name, cliId);
            const enabled = asBool(cli.enabled, true);
            const status = asString(cli.status, enabled ? 'active' : 'disabled');
            const used = asNumber(cli.up, 0) + asNumber(cli.down, 0);
            const limitBytes = asNumber(cli.total_limit_bytes, 0);
            const accounting = cli.traffic_accounting_supported !== false;
            const trafficText = !accounting
              ? 'N/A'
              : limitBytes > 0
                ? `${prettyBytes(used)} / ${prettyBytes(limitBytes)}`
                : prettyBytes(used);
            const uri = asString(cli.uri).trim();
            const wgConf = asString(cli.wg_conf).trim();
            const vpnUri = asString(cli.vpn_uri || cli.amnezia_vpn_uri).trim();
            const wgIp = asString(cli.wg_client_ip).trim();
            const wgPub = asString(cli.wg_public_key).trim();
            const subUrl = asString(cli.sub_url).trim();
            const rawFullSubUrl =
              subUrl && typeof window !== 'undefined' && window.location?.origin
                ? `${window.location.origin}${subUrl}`
                : subUrl;
            const fullSubUrl =
              rawFullSubUrl && isWgProto && !rawFullSubUrl.includes('format=')
                ? `${rawFullSubUrl}${rawFullSubUrl.includes('?') ? '&' : '?'}format=conf`
                : rawFullSubUrl;
            const qrMode = qrModeById[cliId] ?? 'conf';
            const qrPayload = isWgProto
              ? qrMode === 'vpn' && (vpnUri || uri)
                ? vpnUri || uri
                : wgConf || vpnUri || uri
              : uri;
            const isQrOpen = qrOpenId === cliId;

            return (
              <div key={cliId} class="ty-device-card" data-client-id={cliId}>
                <div class="ty-device-card__head">
                  <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                    <strong>{cliName}</strong>
                    <span class={`badge ${status === 'active' ? 'badge-ok' : 'badge-warn'}`}>
                      {status === 'active'
                        ? tr('Активен', 'Active')
                        : status === 'expired'
                          ? tr('Истёк', 'Expired')
                          : status === 'quota_exceeded'
                            ? tr('Квота', 'Quota exceeded')
                            : tr('Отключён', 'Disabled')}
                    </span>
                    {wgIp && <span class="badge mono">{wgIp}</span>}
                  </div>
                  <div class="ty-device-card__meta ty-tabnum">
                    {isWgProto ? (
                      <span>
                        {wgPub ? `${wgPub.slice(0, 10)}...` : '-'} ·{' '}
                        {formatClientExpiry(cli.expiry_time)}
                      </span>
                    ) : (
                      <span>
                        {trafficText} · {formatClientExpiry(cli.expiry_time)}
                      </span>
                    )}
                  </div>
                </div>

                {isWgProto && !wgConf && (
                  <div class="ty-muted" style={{ fontSize: '11.5px' }} data-wg-pubkey-only="true">
                    {tr(
                      'Приватный ключ хранится на устройстве клиента (пир только с публичным ключом).',
                      'Private key is stored on client device (public-key-only peer).',
                    )}
                  </div>
                )}

                <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                  {isWgProto && wgConf && (
                    <button
                      type="button"
                      class="btn btn-sm btn-primary"
                      onClick={() => downloadTextFile(`tachyon-${serverId}-${cliId}.conf`, wgConf)}
                    >
                      <IconDownload size={13} />
                      <span>.conf</span>
                    </button>
                  )}
                  {isWgProto && wgConf && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() => copyWithToast(wgConf, tr('Конфиг скопирован', 'Config copied'))}
                    >
                      <IconCopy size={13} />
                      <span>{tr('Копировать .conf', 'Copy .conf')}</span>
                    </button>
                  )}
                  {isWgProto && vpnUri && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-copy-client-vpn={cliId}
                      onClick={() => copyWithToast(vpnUri, tr('vpn:// скопирована', 'vpn:// copied'))}
                    >
                      <IconCopy size={13} />
                      <span>{tr('Копировать vpn://', 'Copy vpn://')}</span>
                    </button>
                  )}
                  {isWgProto && wgPub && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-copy-client-pubkey={cliId}
                      onClick={() => copyWithToast(wgPub, tr('Публичный ключ скопирован', 'Public key copied'))}
                    >
                      <IconCopy size={13} />
                      <span>{tr('Копировать публичный ключ', 'Copy Public Key')}</span>
                    </button>
                  )}
                  {!isWgProto && uri && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() => copyWithToast(uri, tr('Ссылка скопирована', 'URI copied'))}
                    >
                      <IconCopy size={13} />
                      <span>{tr('Копировать URI', 'Copy URI')}</span>
                    </button>
                  )}
                  {fullSubUrl && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() =>
                        copyWithToast(fullSubUrl, tr('URL подписки скопирован', 'Sub URL copied'))
                      }
                    >
                      <IconCopy size={13} />
                      <span>{tr('Подписка', 'Sub URL')}</span>
                    </button>
                  )}
                  {qrPayload && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() => setQrOpenId(isQrOpen ? null : cliId)}
                    >
                      <IconQrCode size={13} />
                      <span>QR</span>
                    </button>
                  )}
                  <button
                    type="button"
                    class="btn btn-sm"
                    disabled={busy}
                    data-edit-client={cliId}
                    onClick={() => (editingId === cliId ? setEditingId(null) : startEdit(cli))}
                  >
                    <IconEdit size={13} />
                    <span>{editingId === cliId ? tr('Отмена', 'Cancel') : tr('Изменить', 'Edit')}</span>
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm"
                    disabled={busy}
                    onClick={() => void handleToggle(cli)}
                  >
                    {enabled ? tr('Отключить', 'Disable') : tr('Включить', 'Enable')}
                  </button>
                  {!isWgProto && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      disabled={busy}
                      onClick={() => void handleResetTraffic(cliId)}
                    >
                      {tr('Сбросить трафик', 'Reset traffic')}
                    </button>
                  )}
                  <button
                    type="button"
                    class="btn btn-sm btn-danger"
                    disabled={busy}
                    onClick={() => void handleDelete(cli)}
                  >
                    <IconTrash size={13} />
                    <span>{tr('Удалить', 'Delete')}</span>
                  </button>
                </div>

                {editingId === cliId && (
                  <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap', marginTop: '6px' }} data-client-edit-form={cliId}>
                    <input
                      type="text"
                      class="ty-input"
                      style={{ flex: '1 1 130px' }}
                      value={editDraft.name}
                      onInput={(ev) => setEditDraft((prev) => ({ ...prev, name: (ev.currentTarget as HTMLInputElement).value }))}
                    />
                    {isWgProto ? (
                      <input
                        type="text"
                        class="ty-input mono"
                        style={{ flex: '1 1 110px' }}
                        value={editDraft.wgIp}
                        onInput={(ev) => setEditDraft((prev) => ({ ...prev, wgIp: (ev.currentTarget as HTMLInputElement).value }))}
                      />
                    ) : (
                      <>
                        <input
                          type="number"
                          min={0}
                          class="ty-input ty-tabnum"
                          style={{ width: '86px' }}
                          aria-label={tr('Лимит трафика (МБ)', 'Traffic limit (MB)')}
                          title={tr('Лимит трафика (МБ, 0 = без лимита)', 'Traffic limit (MB, 0 = unlimited)')}
                          placeholder={tr('МБ', 'MB')}
                          value={editDraft.limitMb}
                          onInput={(ev) => setEditDraft((prev) => ({ ...prev, limitMb: (ev.currentTarget as HTMLInputElement).value }))}
                        />
                        <input
                          type="number"
                          min={0}
                          class="ty-input ty-tabnum"
                          style={{ width: '70px' }}
                          aria-label={tr('Лимит IP-адресов', 'IP limit')}
                          title={tr('Макс. одновременных IP (0 = без лимита)', 'Max concurrent IPs (0 = unlimited)')}
                          placeholder="IP"
                          value={editDraft.ipLimit}
                          onInput={(ev) => setEditDraft((prev) => ({ ...prev, ipLimit: (ev.currentTarget as HTMLInputElement).value }))}
                        />
                      </>
                    )}
                    <input
                      type="datetime-local"
                      class="ty-input"
                      style={{ width: 'auto' }}
                      aria-label={tr('Срок действия', 'Expiry')}
                      value={editDraft.expiry}
                      onInput={(ev) => setEditDraft((prev) => ({ ...prev, expiry: (ev.currentTarget as HTMLInputElement).value }))}
                    />
                    <button
                      type="button"
                      class="btn btn-sm btn-primary"
                      disabled={busy}
                      data-save-client-edit={cliId}
                      onClick={() => void handleSaveEdit(cli)}
                    >
                      {tr('Сохранить', 'Save')}
                    </button>
                  </div>
                )}

                {isQrOpen && qrPayload && (
                  <div class="ty-stack" style={{ alignItems: 'center', marginTop: '6px', gap: '6px' }}>
                    {isWgProto && wgConf && (vpnUri || uri) && (
                      <div class="ty-row" style={{ gap: '6px' }}>
                        <button
                          type="button"
                          class={`btn btn-sm ${qrMode === 'conf' ? 'btn-primary' : ''}`}
                          onClick={() => setQrModeById((prev) => ({ ...prev, [cliId]: 'conf' }))}
                        >
                          .conf
                        </button>
                        <button
                          type="button"
                          class={`btn btn-sm ${qrMode === 'vpn' ? 'btn-primary' : ''}`}
                          data-client-qr-vpn={cliId}
                          onClick={() => setQrModeById((prev) => ({ ...prev, [cliId]: 'vpn' }))}
                        >
                          vpn://
                        </button>
                      </div>
                    )}
                    <div class="ty-qr-frame">
                      <img
                        src={qrSvgDataUri(qrPayload)}
                        alt="QR"
                        width={180}
                        height={180}
                        style={{ cursor: 'zoom-in' }}
                        title={tr('Нажмите для увеличения', 'Click to enlarge')}
                        onClick={() => setZoomedQrSrc(qrSvgDataUri(qrPayload))}
                      />
                    </div>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}

      <div class="ty-device-card">
        <strong style={{ fontSize: '13px' }}>
          {isWgProto ? tr('Добавить пир', 'Add peer') : tr('Добавить клиента', 'Add client')}
        </strong>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          <input
            type="text"
            class="ty-input"
            style={{ flex: 2, minWidth: '140px' }}
            placeholder={tr('Имя (например, Телефон)', 'Name (e.g. Phone)')}
            value={newName}
            onInput={(ev) => setNewName((ev.currentTarget as HTMLInputElement).value)}
          />
          {isWgProto ? (
            <input
              type="text"
              class="ty-input mono"
              style={{ flex: 1, minWidth: '120px' }}
              placeholder={tr('IP (авто)', 'IP (auto)')}
              value={newWgIp}
              onInput={(ev) => setNewWgIp((ev.currentTarget as HTMLInputElement).value)}
            />
          ) : (
            <>
              <input
                type="number"
                min={0}
                class="ty-input ty-tabnum"
                style={{ width: '96px' }}
                title={tr('Лимит трафика (МБ), 0 — без лимита', 'Traffic limit (MB), 0 = unlimited')}
                placeholder="МБ"
                value={newLimitMb}
                onInput={(ev) => setNewLimitMb((ev.currentTarget as HTMLInputElement).value)}
              />
              <input
                type="number"
                min={0}
                class="ty-input ty-tabnum"
                style={{ width: '80px' }}
                title={tr('Лимит IP, 0 — без лимита', 'IP limit, 0 = unlimited')}
                placeholder="IP"
                value={newIpLimit}
                onInput={(ev) => setNewIpLimit((ev.currentTarget as HTMLInputElement).value)}
              />
            </>
          )}
          <input
            type="text"
            class="ty-input mono"
            style={{ flex: 1, minWidth: '140px' }}
            data-new-client-secret="true"
            placeholder={
              isWgProto
                ? tr('Публичный ключ клиента (автогенерация, если пусто)', 'Client public key (auto-generate keypair if empty)')
                : isUuidProto
                  ? tr('UUID (авто)', 'UUID (auto)')
                  : tr('Пароль (авто)', 'Password (auto)')
            }
            value={newSecret}
            onInput={(ev) => setNewSecret((ev.currentTarget as HTMLInputElement).value)}
          />
          <input
            type="datetime-local"
            class="ty-input"
            style={{ width: 'auto' }}
            data-new-client-expiry
            title={tr('Срок действия (пусто — бессрочно)', 'Expiry date (empty = unlimited)')}
            aria-label={tr('Срок действия', 'Expiry')}
            value={newExpiry}
            onInput={(ev) => setNewExpiry((ev.currentTarget as HTMLInputElement).value)}
          />
          <button
            type="button"
            class="btn btn-primary btn-sm"
            disabled={busy}
            onClick={() => void handleAddClient()}
          >
            <IconPlus size={13} />
            <span>{tr('Добавить', 'Add')}</span>
          </button>
        </div>

        <div class="ty-row" style={{ gap: '4px', flexWrap: 'wrap' }}>
          <span class="ty-subtle" style={{ fontSize: '11.5px' }}>
            {tr('Срок:', 'Expiry:')}
          </span>
          {([
            [0, tr('Бессрочно', 'No expiry')],
            [7, tr('7 д', '7d')],
            [30, tr('30 д', '30d')],
            [90, tr('90 д', '90d')],
            [365, tr('365 д', '365d')],
          ] as const).map(([days, label]) => (
            <button
              key={days}
              type="button"
              class="btn btn-sm"
              data-expiry-preset={days}
              onClick={() => {
                if (days === 0) {
                  setNewExpiry('');
                  return;
                }
                const targetUnix = Math.floor(Date.now() / 1000) + days * 86400;
                setNewExpiry(toExpiryInput(targetUnix));
              }}
            >
              {label}
            </button>
          ))}
        </div>

        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          <input
            type="text"
            class="ty-input"
            style={{ maxWidth: '130px' }}
            placeholder={tr('Префикс', 'Prefix')}
            value={batchPrefix}
            onInput={(ev) => setBatchPrefix((ev.currentTarget as HTMLInputElement).value)}
          />
          <input
            type="number"
            min={1}
            max={50}
            class="ty-input ty-tabnum"
            style={{ maxWidth: '90px' }}
            placeholder={tr('Кол-во', 'Count')}
            value={batchCount}
            onInput={(ev) => setBatchCount((ev.currentTarget as HTMLInputElement).value)}
          />
          <button
            type="button"
            class="btn btn-sm"
            disabled={busy || !batchCount}
            onClick={() => void handleBatchAdd()}
          >
            {tr('Создать пакетно', 'Batch add')}
          </button>
        </div>
      </div>

      {zoomedQrSrc && (
        <div
          class="fkp-server-qr-zoom-overlay"
          role="dialog"
          aria-modal="true"
          onClick={() => setZoomedQrSrc(null)}
        >
          <div class="fkp-server-qr-zoom-card" onClick={(ev) => ev.stopPropagation()}>
            <img class="fkp-server-qr-zoom-img" src={zoomedQrSrc} alt="QR" />
            <span class="fkp-server-info-modal__qr-hint">
              {tr('Нажмите в любом месте или Esc для закрытия', 'Click anywhere or press Esc to close')}
            </span>
          </div>
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}
