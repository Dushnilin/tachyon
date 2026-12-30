import { useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import { IconCopy, IconDownload, IconExternalLink, IconRefresh, IconTrash, IconUpload } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { qrSvgDataUri } from '../../helpers/qr';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { copyToClipboard, downloadTextFile } from './types';

export interface DeviceEnrollModalProps {
  onClose: () => void;
}

type EnrollTab = 'online' | 'offline';

export function DeviceEnrollModal({ onClose }: DeviceEnrollModalProps) {
  const [tab, setTab] = useState<EnrollTab>('online');
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [status, setStatus] = useState<JsonRecord | null>(null);
  const [inviteUri, setInviteUri] = useState('');
  const [deviceName, setDeviceName] = useState('');
  const [startResult, setStartResult] = useState<JsonRecord | null>(null);
  const [offlineResult, setOfflineResult] = useState<JsonRecord | null>(null);
  const [bundleText, setBundleText] = useState('');
  const [expectedPanelFp, setExpectedPanelFp] = useState('');
  const [trustedPanelPubKey, setTrustedPanelPubKey] = useState('');
  const [importAck, setImportAck] = useState<{ ackUri: string; ackJson: string } | null>(null);
  const [autoPolling, setAutoPolling] = useState(false);
  const pollTimerRef = useRef<number | null>(null);

  const stopPolling = () => {
    if (pollTimerRef.current !== null) {
      window.clearInterval(pollTimerRef.current);
      pollTimerRef.current = null;
    }
    setAutoPolling(false);
  };

  const loadStatus = async () => {
    setLoading(true);
    setError('');
    try {
      const res = await endpoints.devices.enrollStatus();
      setStatus(res);
      if (asBool(res.enrolled, false)) {
        stopPolling();
      }
      if (asString(res.device_name)) {
        setDeviceName((prev) => prev || asString(res.device_name));
      }
      if (asString(res.panel_fp)) {
        setExpectedPanelFp((prev) => prev || asString(res.panel_fp));
      }
      if (asString(res.panel_pub_key)) {
        setTrustedPanelPubKey((prev) => prev || asString(res.panel_pub_key));
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Не удалось получить статус', 'Failed to load status'));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadStatus();
    return () => {
      if (pollTimerRef.current !== null) {
        window.clearInterval(pollTimerRef.current);
        pollTimerRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!autoPolling) return;
    if (pollTimerRef.current !== null) {
      window.clearInterval(pollTimerRef.current);
    }
    pollTimerRef.current = window.setInterval(() => {
      void endpoints.devices
        .enrollPoll({})
        .then((res) => {
          if (asBool(res.enrolled, false)) {
            stopPolling();
            setStartResult(null);
            showToast(tr('Устройство успешно привязано', 'Device enrolled successfully'), 'success');
            void loadStatus();
          }
        })
        .catch(() => null);
    }, 2500);
    return () => {
      if (pollTimerRef.current !== null) {
        window.clearInterval(pollTimerRef.current);
        pollTimerRef.current = null;
      }
    };
  }, [autoPolling]);

  const enrolled = asBool(status?.enrolled, false);
  const pending = asBool(status?.pending, false) || Boolean(startResult);
  const userCode =
    asString(startResult?.user_code) || asString(status?.pending_user_code);
  const deepLinkTg =
    asString(startResult?.deep_link_tg) || asString(status?.pending_deep_link_tg);
  const pendingPanelFp =
    asString(startResult?.panel_fp) || asString(status?.panel_fp);
  const qrPayload = deepLinkTg || userCode;
  const qrSrc = qrPayload ? qrSvgDataUri(qrPayload) : '';

  const offlineReqUri = asString(offlineResult?.request_uri).trim();
  const offlineReqJson =
    typeof offlineResult?.request_json === 'string'
      ? offlineResult.request_json
      : offlineResult
        ? JSON.stringify(offlineResult.request_json ?? offlineResult, null, 2)
        : '';
  const offlineQrSrc = offlineReqUri ? qrSvgDataUri(offlineReqUri) : '';

  const lastSyncTs = asNumber(status?.last_sync_at, 0);
  const lastSyncText = lastSyncTs
    ? new Date(lastSyncTs * 1000).toLocaleString()
    : tr('ещё не выполнялась', 'never');

  const handleStart = async () => {
    const trimmed = inviteUri.trim();
    if (!trimmed) {
      setError(tr('Укажите ссылку приглашения или URL панели', 'Enter invite URI or panel URL'));
      return;
    }
    setBusy(true);
    setError('');
    try {
      const payload: JsonRecord = { device_name: deviceName.trim() };
      if (trimmed.startsWith('http://') || trimmed.startsWith('https://')) {
        payload.panel_url = trimmed;
      } else {
        payload.invite_uri = trimmed;
      }
      const res = await endpoints.devices.enrollStart(payload);
      setStartResult(res);
      setAutoPolling(true);
      showToast(tr('Запрос на привязку создан', 'Enrollment request created'), 'success');
      await loadStatus();
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка запуска привязки', 'Failed to start enrollment'));
    } finally {
      setBusy(false);
    }
  };

  const handlePoll = async () => {
    setBusy(true);
    setError('');
    try {
      const res = await endpoints.devices.enrollPoll({});
      if (asBool(res.enrolled, false)) {
        stopPolling();
        setStartResult(null);
        showToast(tr('Устройство успешно привязано', 'Device enrolled successfully'), 'success');
      } else {
        showToast(
          tr('Ожидание подтверждения...', 'Waiting for confirmation...'),
          'info',
        );
      }
      await loadStatus();
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка проверки статуса', 'Poll failed'));
    } finally {
      setBusy(false);
    }
  };

  const handleSync = async () => {
    setBusy(true);
    setError('');
    try {
      const res = await endpoints.devices.enrollSync();
      showToast(
        asBool(res.up_to_date, false)
          ? tr('Профиль уже актуален', 'Profile is already up to date')
          : tr('Профиль синхронизирован', 'Profile synchronized'),
        'success',
      );
      await loadStatus();
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка синхронизации', 'Sync failed'));
    } finally {
      setBusy(false);
    }
  };

  const handleUnlink = async () => {
    const ok = await confirmDialog({
      title: tr('Отвязать устройство', 'Unlink device'),
      message: tr(
        'Текущая сессия привязки будет удалена с роутера. Продолжить?',
        'Current enrollment session will be removed from the router. Continue?',
      ),
      confirmLabel: tr('Отвязать', 'Unlink'),
      danger: true,
    });
    if (!ok) return;
    setBusy(true);
    setError('');
    try {
      await endpoints.devices.enrollDelete();
      stopPolling();
      setStartResult(null);
      showToast(tr('Устройство отвязано', 'Device unlinked'), 'success');
      await loadStatus();
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка отвязки', 'Unlink failed'));
    } finally {
      setBusy(false);
    }
  };

  const handleOfflineRequest = async () => {
    setBusy(true);
    setError('');
    try {
      const res = await endpoints.devices.enrollOfflineRequest({
        device_name: deviceName.trim(),
        invite_uri: inviteUri.trim(),
      });
      setOfflineResult(res);
      showToast(tr('Офлайн-запрос сформирован', 'Offline request generated'), 'success');
    } catch (err) {
      setError(
        err instanceof Error ? err.message : tr('Ошибка генерации запроса', 'Failed to create request'),
      );
    } finally {
      setBusy(false);
    }
  };

  const handleImportBundle = async () => {
    const rawBundle = bundleText.trim();
    const fp = expectedPanelFp.trim() || asString(status?.panel_fp).trim();
    if (!rawBundle) {
      setError(tr('Вставьте JSON пакета конфигурации', 'Paste encrypted bundle JSON'));
      return;
    }
    if (!fp) {
      setError(
        tr(
          'Укажите ожидаемый отпечаток панели (expected_panel_fp)',
          'Enter expected panel fingerprint (expected_panel_fp)',
        ),
      );
      return;
    }
    setBusy(true);
    setError('');
    try {
      const payload: JsonRecord = {
        bundle: rawBundle,
        expected_panel_fp: fp,
      };
      const pubKey = trustedPanelPubKey.trim();
      if (pubKey) {
        payload.trusted_panel_pub_key = pubKey;
      }
      const res = await endpoints.devices.enrollImportBundle(payload);
      setBundleText('');
      const ackUri = asString(res.ack_uri).trim();
      const ackJson =
        typeof res.ack_json === 'string'
          ? res.ack_json
          : res.ack_json
            ? JSON.stringify(res.ack_json, null, 2)
            : '';
      if (ackUri || ackJson) {
        setImportAck({ ackUri, ackJson });
      }
      showToast(tr('Пакет импортирован', 'Bundle imported'), 'success');
      await loadStatus();
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка импорта пакета', 'Import failed'));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="ty-stack">
      <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
        <button
          type="button"
          class={`btn btn-sm ${tab === 'online' ? 'btn-primary' : ''}`}
          onClick={() => setTab('online')}
        >
          {tr('Онлайн / QR', 'Online / QR')}
        </button>
        <button
          type="button"
          class={`btn btn-sm ${tab === 'offline' ? 'btn-primary' : ''}`}
          onClick={() => setTab('offline')}
        >
          {tr('Офлайн-пакет', 'Offline bundle')}
        </button>
        <button
          type="button"
          class="btn btn-sm"
          disabled={loading || busy}
          onClick={() => void loadStatus()}
        >
          <IconRefresh size={13} />
          <span>{tr('Обновить', 'Refresh')}</span>
        </button>
      </div>

      {error && (
        <div class="ty-form-row__error" role="alert">
          {error}
        </div>
      )}

      {enrolled && (
        <div class="ty-device-card">
          <div class="ty-device-card__head">
            <strong>{tr('Устройство привязано', 'Device enrolled')}</strong>
            <span class="badge badge-ok">{asString(status?.delivery_mode, 'https')}</span>
          </div>
          <div class="ty-device-card__meta">
            <span>{tr('ID устройства', 'Device ID')}: {asString(status?.device_id, '-')}</span>
            <span>{tr('ID подписки', 'Subscription ID')}: {asString(status?.sub_id, '-')}</span>
            <span>{tr('Панель', 'Panel')}: {asString(status?.panel_url, '-')}</span>
            <span>{tr('Версия профиля', 'Profile version')}: {asString(status?.installed_version, '-')}</span>
            <span>
              {tr('Последняя синхронизация', 'Last sync')}: {lastSyncText} ({asString(status?.last_sync_channel, '-')})
            </span>
            {asString(status?.panel_fp) && (
              <span class="mono" data-enroll-panel-fp="true">
                {tr('Отпечаток панели', 'Panel fingerprint')}: {asString(status?.panel_fp)}
              </span>
            )}
          </div>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void handleSync()}>
              <IconRefresh size={13} />
              <span>{tr('Синхронизировать', 'Sync now')}</span>
            </button>
            <button type="button" class="btn btn-sm btn-danger" disabled={busy} onClick={() => void handleUnlink()}>
              <IconTrash size={13} />
              <span>{tr('Отвязать', 'Unlink')}</span>
            </button>
          </div>
        </div>
      )}

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-enroll-name">
          {tr('Имя устройства', 'Device name')}
        </label>
        <div class="ty-form-row__control">
          <input
            id="ty-enroll-name"
            type="text"
            class="ty-input"
            value={deviceName}
            placeholder="Home Router"
            onInput={(ev) => setDeviceName((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      <div class="ty-form-row">
        <label class="ty-form-row__label" for="ty-enroll-invite">
          {tr('Invite URI или URL панели', 'Invite URI or panel URL')}
        </label>
        <div class="ty-form-row__control">
          <input
            id="ty-enroll-invite"
            data-enroll-invite="true"
            type="text"
            class="ty-input mono"
            value={inviteUri}
            placeholder="tachyon://invite/... или https://panel.example.com"
            onInput={(ev) => setInviteUri((ev.currentTarget as HTMLInputElement).value)}
          />
        </div>
      </div>

      {tab === 'online' && (
        <div class="ty-stack">
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <button type="button" class="btn btn-primary" disabled={busy} onClick={() => void handleStart()}>
              {tr('Начать привязку', 'Start enrollment')}
            </button>
            {pending && (
              <button type="button" class="btn" disabled={busy} onClick={() => void handlePoll()}>
                {tr('Проверить статус', 'Check status')}
              </button>
            )}
          </div>

          {userCode && (
            <div class="ty-device-card" style={{ alignItems: 'center', textAlign: 'center' }}>
              <div class="ty-muted" style={{ fontSize: '12px' }}>
                {tr('Код подтверждения', 'Confirmation code')}
              </div>
              <div class="mono" style={{ fontSize: '20px', fontWeight: 700, letterSpacing: '0.08em' }}>
                {userCode}
              </div>
              {pendingPanelFp && (
                <div class="mono" style={{ fontSize: '11.5px', opacity: 0.85 }} data-enroll-pending-fp="true">
                  {tr('Отпечаток панели', 'Panel fingerprint')}: {pendingPanelFp}
                </div>
              )}
              {qrSrc && (
                <div class="ty-qr-frame">
                  <img src={qrSrc} alt="QR" width={180} height={180} />
                </div>
              )}
              {deepLinkTg && (
                <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap', justifyContent: 'center' }}>
                  <a
                    href={deepLinkTg}
                    target="_blank"
                    rel="noopener noreferrer"
                    class="btn btn-sm btn-primary"
                    data-enroll-open-tg="true"
                  >
                    <IconExternalLink size={13} />
                    <span>{tr('Открыть Telegram', 'Open Telegram')}</span>
                  </a>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => {
                      void copyToClipboard(deepLinkTg).then((ok) =>
                        showToast(
                          ok ? tr('Ссылка скопирована', 'Link copied') : tr('Не удалось скопировать', 'Copy failed'),
                          ok ? 'success' : 'error',
                        ),
                      );
                    }}
                  >
                    <IconCopy size={13} />
                    <span>{tr('Копировать ссылку', 'Copy link')}</span>
                  </button>
                </div>
              )}
            </div>
          )}
        </div>
      )}

      {tab === 'offline' && (
        <div class="ty-stack">
          <button
            type="button"
            class="btn btn-sm btn-primary"
            disabled={busy}
            onClick={() => void handleOfflineRequest()}
          >
            {tr('Сформировать офлайн-запрос', 'Generate offline request')}
          </button>

          {offlineResult && (
            <div class="ty-device-card" style={{ alignItems: 'center' }}>
              <div class="mono" style={{ fontWeight: 700 }}>
                {asString(offlineResult.user_code)}
              </div>
              {offlineQrSrc && (
                <div class="ty-qr-frame">
                  <img src={offlineQrSrc} alt="QR" width={180} height={180} />
                </div>
              )}
              {offlineReqUri && (
                <textarea
                  class="ty-textarea mono"
                  rows={3}
                  readOnly
                  data-enroll-req-uri="true"
                  value={offlineReqUri}
                />
              )}
              {offlineReqJson && (
                <textarea
                  class="ty-textarea mono"
                  rows={4}
                  readOnly
                  value={offlineReqJson}
                />
              )}
              <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                {offlineReqUri && (
                  <button
                    type="button"
                    class="btn btn-sm"
                    data-copy-enroll-req-uri="true"
                    onClick={() =>
                      void copyToClipboard(offlineReqUri).then((ok) =>
                        showToast(
                          ok ? tr('URI запроса скопирован', 'Request URI copied') : tr('Не удалось скопировать', 'Copy failed'),
                          ok ? 'success' : 'error',
                        ),
                      )
                    }
                  >
                    <IconCopy size={13} />
                    <span>{tr('Копировать URI', 'Copy URI')}</span>
                  </button>
                )}
                <button
                  type="button"
                  class="btn btn-sm btn-primary"
                  data-download-enroll-req="true"
                  onClick={() => {
                    downloadTextFile('router-enroll.tachyon-req', offlineReqJson || offlineReqUri);
                  }}
                >
                  <IconDownload size={13} />
                  <span>{tr('Скачать .tachyon-req', 'Download .tachyon-req')}</span>
                </button>
              </div>
            </div>
          )}

          <div class="ty-form-row">
            <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '6px' }}>
              <label class="ty-form-row__label" for="ty-enroll-bundle">
                {tr('Импорт зашифрованного пакета (JSON)', 'Import encrypted bundle (JSON)')}
              </label>
              <label class="btn btn-sm" style={{ cursor: 'pointer' }} data-upload-bundle-label="true">
                <IconUpload size={13} />
                <span>{tr('Загрузить .tachyon-bundle', 'Load .tachyon-bundle')}</span>
                <input
                  type="file"
                  accept=".tachyon-bundle,.json,application/json"
                  data-enroll-bundle-file="true"
                  style={{ display: 'none' }}
                  onChange={(ev) => {
                    const input = ev.currentTarget as HTMLInputElement;
                    const file = input.files?.[0];
                    if (!file) return;
                    void file
                      .text()
                      .then((text) => {
                        setBundleText(text);
                        showToast(
                          tr(`Файл ${file.name} загружен`, `Loaded ${file.name}`),
                          'success',
                        );
                      })
                      .catch(() => {
                        showToast(
                          tr('Не удалось прочитать файл', 'Failed to read file'),
                          'error',
                        );
                      })
                      .finally(() => {
                        input.value = '';
                      });
                  }}
                />
              </label>
            </div>
            <div class="ty-form-row__control">
              <textarea
                id="ty-enroll-bundle"
                data-enroll-bundle="true"
                class="ty-textarea mono"
                rows={4}
                value={bundleText}
                placeholder='{"header": ...}'
                onInput={(ev) => setBundleText((ev.currentTarget as HTMLTextAreaElement).value)}
              />
            </div>
          </div>

          <div class="ty-form-row">
            <label class="ty-form-row__label" for="ty-enroll-fp">
              {tr('Ожидаемый отпечаток панели (expected_panel_fp)', 'Expected panel fingerprint (expected_panel_fp)')}
            </label>
            <div class="ty-form-row__control">
              <input
                id="ty-enroll-fp"
                data-enroll-fp="true"
                type="text"
                class="ty-input mono"
                value={expectedPanelFp}
                placeholder="sha256:..."
                onInput={(ev) => setExpectedPanelFp((ev.currentTarget as HTMLInputElement).value)}
              />
            </div>
          </div>

          <div class="ty-form-row">
            <label class="ty-form-row__label" for="ty-enroll-pubkey">
              {tr('Публичный ключ панели (если не закреплён заранее)', 'Trusted panel public key (optional)')}
            </label>
            <div class="ty-form-row__control">
              <input
                id="ty-enroll-pubkey"
                data-enroll-pubkey="true"
                type="text"
                class="ty-input mono"
                value={trustedPanelPubKey}
                placeholder="base64 SPKI..."
                onInput={(ev) =>
                  setTrustedPanelPubKey((ev.currentTarget as HTMLInputElement).value)
                }
              />
            </div>
          </div>

          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void handleImportBundle()}>
            {tr('Импортировать пакет', 'Import bundle')}
          </button>

          {importAck && (
            <div class="ty-device-card" data-enroll-ack="true">
              <strong style={{ fontSize: '13px' }}>
                {tr('Подтверждение применения (ACK)', 'Apply confirmation (ACK)')}
              </strong>
              {importAck.ackUri && (
                <div class="ty-stack" style={{ gap: '6px' }}>
                  <div class="ty-row" style={{ justifyContent: 'center' }}>
                    <div class="ty-qr-frame">
                      <img src={qrSvgDataUri(importAck.ackUri)} alt="QR" width={160} height={160} />
                    </div>
                  </div>
                  <label class="ty-form-row__label">{tr('ACK URI', 'ACK URI')}</label>
                  <textarea class="ty-textarea mono" rows={2} readOnly value={importAck.ackUri} />
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() =>
                      void copyToClipboard(importAck.ackUri).then((ok) =>
                        showToast(
                          ok ? tr('ACK URI скопирован', 'ACK URI copied') : tr('Не удалось скопировать', 'Copy failed'),
                          ok ? 'success' : 'error',
                        ),
                      )
                    }
                  >
                    <IconCopy size={13} />
                    <span>{tr('Копировать ACK URI', 'Copy ACK URI')}</span>
                  </button>
                </div>
              )}
              {importAck.ackJson && (
                <div class="ty-stack" style={{ gap: '4px' }}>
                  <label class="ty-form-row__label">{tr('ACK JSON', 'ACK JSON')}</label>
                  <textarea class="ty-textarea mono" rows={4} readOnly value={importAck.ackJson} />
                </div>
              )}
              {(importAck.ackJson || importAck.ackUri) && (
                <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                  <button
                    type="button"
                    class="btn btn-sm btn-primary"
                    data-download-enroll-ack="true"
                    onClick={() =>
                      downloadTextFile('router-ack.tachyon-ack', importAck.ackJson || importAck.ackUri)
                    }
                  >
                    <IconDownload size={13} />
                    <span>{tr('Скачать .tachyon-ack', 'Download .tachyon-ack')}</span>
                  </button>
                </div>
              )}
            </div>
          )}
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
