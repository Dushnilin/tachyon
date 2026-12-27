import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconCopy, IconDownload } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { qrSvgDataUri } from '../../helpers/qr';
import { tr } from '../../i18n';
import { openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asString } from '../dashboard/helpers';
import { copyToClipboard, downloadTextFile } from './types';

export interface ServerShareModalProps {
  serverId: string;
  serverLabel: string;
  protocol: string;
  onClose: () => void;
}

export function ServerShareModal({
  serverId,
  serverLabel,
  protocol,
  onClose,
}: ServerShareModalProps) {
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [data, setData] = useState<JsonRecord | null>(null);
  const [qrMode, setQrMode] = useState<'uri' | 'conf'>(
    protocol === 'awg' || protocol === 'wireguard' ? 'conf' : 'uri',
  );

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError('');
    endpoints.servers
      .share({ id: serverId })
      .then((res) => {
        if (!active) return;
        setData(res);
        const hasConf = Boolean(asString(res.wg_conf).trim());
        const hasUri = Boolean(asString(res.uri).trim());
        if (hasConf && !hasUri) setQrMode('conf');
        else if (hasUri && !hasConf) setQrMode('uri');
      })
      .catch((err) => {
        if (!active) return;
        setError(
          err instanceof Error
            ? err.message
            : tr('Не удалось получить ссылку подписки', 'Failed to load share link'),
        );
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [serverId]);

  const uri = asString(data?.uri).trim();
  const wgConf = asString(data?.wg_conf).trim();
  const rawSubUrl = asString(data?.sub_url).trim();
  const fullSubUrl =
    rawSubUrl && typeof window !== 'undefined' && window.location?.origin
      ? `${window.location.origin}${rawSubUrl}`
      : rawSubUrl;

  const activeQrText = qrMode === 'conf' && wgConf ? wgConf : uri || wgConf;
  const qrSrc = activeQrText ? qrSvgDataUri(activeQrText) : '';

  const openZoom = () => {
    if (!qrSrc) return;
    openModal({
      title: serverLabel,
      size: 'sm',
      content: (
        <div class="ty-row" style={{ justifyContent: 'center', padding: '8px' }}>
          <div class="ty-qr-frame">
            <img src={qrSrc} alt="QR" style={{ width: '280px', maxWidth: '75vw' }} />
          </div>
        </div>
      ),
    });
  };

  const handleCopy = (value: string, msg: string) => {
    void copyToClipboard(value).then((ok) =>
      showToast(ok ? msg : tr('Не удалось скопировать', 'Copy failed'), ok ? 'success' : 'error'),
    );
  };

  return (
    <div class="ty-stack">
      {loading && (
        <div class="ty-muted">{tr('Формирование ссылки и QR-кода...', 'Generating link and QR...')}</div>
      )}

      {error && (
        <div class="ty-form-row__error" role="alert">
          {error}
        </div>
      )}

      {!loading && !error && (
        <>
          {uri && wgConf && (
            <div class="ty-row" style={{ gap: '6px', justifyContent: 'center' }}>
              <button
                type="button"
                class={`btn btn-sm ${qrMode === 'conf' ? 'btn-primary' : ''}`}
                onClick={() => setQrMode('conf')}
              >
                .conf
              </button>
              <button
                type="button"
                class={`btn btn-sm ${qrMode === 'uri' ? 'btn-primary' : ''}`}
                onClick={() => setQrMode('uri')}
              >
                URI
              </button>
            </div>
          )}

          {qrSrc && (
            <div class="ty-row" style={{ justifyContent: 'center' }}>
              <div
                class="ty-qr-frame"
                style={{ cursor: 'zoom-in' }}
                title={tr('Нажмите для увеличения', 'Click to enlarge')}
                onClick={openZoom}
              >
                <img src={qrSrc} alt="QR" width={200} height={200} />
              </div>
            </div>
          )}

          {uri && (
            <div class="ty-form-row">
              <label class="ty-form-row__label">{tr('Ссылка подключения', 'Client URI')}</label>
              <div class="ty-row" style={{ gap: '6px' }}>
                <input type="text" class="ty-input mono" readOnly value={uri} />
                <button
                  type="button"
                  class="btn btn-sm"
                  onClick={() => handleCopy(uri, tr('Ссылка скопирована', 'URI copied'))}
                >
                  <IconCopy size={13} />
                  <span>{tr('Копировать', 'Copy')}</span>
                </button>
              </div>
            </div>
          )}

          {fullSubUrl && (
            <div class="ty-form-row">
              <label class="ty-form-row__label">{tr('URL общей подписки', 'Subscription URL')}</label>
              <div class="ty-row" style={{ gap: '6px' }}>
                <input type="text" class="ty-input mono" readOnly value={fullSubUrl} />
                <button
                  type="button"
                  class="btn btn-sm"
                  onClick={() =>
                    handleCopy(fullSubUrl, tr('URL подписки скопирован', 'Subscription URL copied'))
                  }
                >
                  <IconCopy size={13} />
                  <span>{tr('Копировать', 'Copy')}</span>
                </button>
              </div>
            </div>
          )}

          {wgConf && (
            <div class="ty-form-row">
              <label class="ty-form-row__label">{tr('Конфигурация (.conf)', 'Config (.conf)')}</label>
              <textarea class="ty-textarea mono" rows={6} readOnly value={wgConf} />
              <div class="ty-row" style={{ gap: '6px', marginTop: '6px' }}>
                <button
                  type="button"
                  class="btn btn-sm btn-primary"
                  onClick={() => downloadTextFile(`tachyon-${serverId}.conf`, wgConf)}
                >
                  <IconDownload size={13} />
                  <span>{tr('Скачать .conf', 'Download .conf')}</span>
                </button>
                <button
                  type="button"
                  class="btn btn-sm"
                  onClick={() => handleCopy(wgConf, tr('Конфиг скопирован', 'Config copied'))}
                >
                  <IconCopy size={13} />
                  <span>{tr('Копировать .conf', 'Copy .conf')}</span>
                </button>
              </div>
            </div>
          )}
        </>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}
