import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import {
  asArray,
  asRecord,
  asString,
  downloadBlobFile,
  downloadBugReportYaml,
  extractErrorMessage,
} from '../helpers';

function SupportBundleModalContent({ modalId }: { modalId: string }) {
  const [loading, setLoading] = useState(false);
  const [bundle, setBundle] = useState<JsonRecord | null>(null);
  const [blackboxes, setBlackboxes] = useState<JsonRecord[]>([]);
  const [error, setError] = useState<string | null>(null);

  const loadSupportBundle = async () => {
    setLoading(true);
    setError(null);
    try {
      const [bundleRes, bbRes] = await Promise.all([
        endpoints.diagnostics.supportBundle(),
        endpoints.diagnostics.blackbox(),
      ]);
      setBundle(asRecord(bundleRes));
      setBlackboxes(asArray(asRecord(bbRes).items).map(asRecord));
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка загрузки пакета поддержки', 'Failed to load support bundle')));
    } finally {
      setLoading(false);
    }
  };

  const handleCapture = async () => {
    setLoading(true);
    try {
      await endpoints.diagnostics.blackboxCapture({ reason: 'manual' });
      const bbRes = asRecord(await endpoints.diagnostics.blackbox());
      setBlackboxes(asArray(bbRes.items).map(asRecord));
      showToast(tr('Снимок Blackbox сохранён', 'Blackbox captured'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось снять Blackbox', 'Capture failed')), 'error');
    } finally {
      setLoading(false);
    }
  };

  const handleBugreportDownload = async () => {
    try {
      await downloadBugReportYaml();
      showToast(tr('YAML баг-репорт скачан', 'YAML bug report downloaded'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка генерации баг-репорта', 'Failed')), 'error');
    }
  };

  const handleBundleDownload = () => {
    if (!bundle) return;
    downloadBlobFile(JSON.stringify(bundle, null, 2), 'tachyon-support-bundle.json', 'application/json;charset=utf-8');
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
        <button type="button" class="btn btn-primary btn-sm" disabled={loading} onClick={() => void loadSupportBundle()}>
          {loading ? tr('Сбор...', 'Collecting...') : tr('Собрать Support Bundle', 'Collect Support Bundle')}
        </button>
        <button type="button" class="btn btn-sm" disabled={loading} onClick={() => void handleCapture()}>
          {tr('Снять Blackbox', 'Capture Blackbox')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => void handleBugreportDownload()}>
          {tr('Скачать YAML баг-репорт', 'Download YAML Bugreport')}
        </button>
        {bundle && (
          <button type="button" class="btn btn-sm" onClick={handleBundleDownload}>
            {tr('Скачать JSON', 'Download JSON')}
          </button>
        )}
      </div>

      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}

      {blackboxes.length > 0 && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <b style={{ fontSize: '12.5px' }}>Blackbox ({blackboxes.length})</b>
          {blackboxes.slice(0, 6).map((item, idx) => (
            <div key={asString(item.id, String(idx))} class="tachyon-health-card">
              <span style={{ fontFamily: 'var(--mono)', fontSize: '12px' }}>{asString(item.id, `bb-${idx}`)}</span>
              <span class="ty-muted" style={{ fontSize: '12px' }}>{asString(item.reason, 'manual')}</span>
            </div>
          ))}
        </div>
      )}

      {bundle && (
        <pre class="config-pre" style={{ maxHeight: '240px', fontSize: '11.5px', margin: 0 }}>
          {JSON.stringify(bundle, null, 2)}
        </pre>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openSupportBundleModal(): void {
  const modalId = 'diag-support-bundle';
  openModal({
    id: modalId,
    title: tr('Пакет поддержки и Blackbox', 'Support Bundle & Blackbox'),
    size: 'lg',
    content: <SupportBundleModalContent modalId={modalId} />,
  });
}
