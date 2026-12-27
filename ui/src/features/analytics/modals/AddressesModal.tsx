import { useCallback, useEffect, useState } from 'preact/hooks';
import { apiClient } from '../../../api/client';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconDownload, IconRefresh, IconTrash } from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, downloadBlobFile, extractErrorMessage } from '../helpers';

function formatRemaining(untilMs: number): string {
  if (!untilMs || untilMs <= Date.now()) return '—';
  const remSec = Math.max(0, Math.round((untilMs - Date.now()) / 1000));
  if (remSec < 60) return `${remSec}s`;
  return `${Math.floor(remSec / 60)}m ${remSec % 60}s`;
}

function AddressesModalContent({ modalId }: { modalId: string }) {
  const [addresses, setAddresses] = useState<JsonRecord[]>([]);
  const [counters, setCounters] = useState<JsonRecord>({});
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [host, setHost] = useState('');
  const [ipsInput, setIpsInput] = useState('');
  const [checking, setChecking] = useState(false);
  const [checkResults, setCheckResults] = useState<JsonRecord[]>([]);

  const loadAddresses = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const res = asRecord(await endpoints.diagnostics.addresses());
      setCounters(asRecord(res.counters));
      setAddresses(asArray(res.addresses).map(asRecord));
      if (res.ok === false && asString(res.error)) setError(asString(res.error));
    } catch (err) {
      setError(extractErrorMessage(err, tr('Не удалось загрузить список адресов', 'Failed to load addresses')));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadAddresses();
  }, [loadAddresses]);

  const runProbe = async (probeHost: string, probeIps: string[]) => {
    const cleanHost = probeHost.trim();
    if (!cleanHost && probeIps.length === 0) {
      showToast(tr('Укажите домен или IP для проверки', 'Enter a host or IP to check'), 'error');
      return;
    }
    setChecking(true);
    setCheckResults([]);
    try {
      const payload: JsonRecord = {};
      if (cleanHost) payload.host = cleanHost;
      if (probeIps.length > 0) payload.ips = probeIps;
      const res = asRecord(await endpoints.diagnostics.addressCheck(payload));
      if (res.ok === false) {
        showToast(asString(res.error, tr('Проверка адреса не удалась', 'Address check failed')), 'error');
      } else {
        setCheckResults(asArray(res.results).map(asRecord));
      }
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка проверки адресов', 'Address check failed')), 'error');
    } finally {
      setChecking(false);
    }
  };

  const handleRelease = async (ip: string) => {
    try {
      await apiClient.delete(`/api/diagnostics/addresses?ip=${encodeURIComponent(ip)}`);
      await loadAddresses();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось снять адрес', 'Failed to release IP')), 'error');
    }
  };

  const handleClearAll = async () => {
    try {
      await apiClient.delete('/api/diagnostics/addresses');
      await loadAddresses();
      showToast(tr('Список адресов очищен', 'Address table cleared'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка очистки списка', 'Failed to clear addresses')), 'error');
    }
  };

  const handleExport = async (fmt: 'hosts' | 'ipset') => {
    try {
      const text = await apiClient.getText(`/api/diagnostics/addresses?format=${fmt}`);
      downloadBlobFile(text || `# empty ${fmt}\n`, `tachyon-addresses-${fmt}.txt`, 'text/plain;charset=utf-8');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка выгрузки списка', 'Export failed')), 'error');
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="ty-kpi-strip">
        <div class="ty-kpi-tile"><small>{tr('На карантине', 'Quarantined')}</small><strong>{asNumber(counters.quarantined, 0)}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Нестабильные', 'Flaky')}</small><strong>{asNumber(counters.flaky, 0)}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Наблюдение', 'Observe Only')}</small><strong>{asNumber(counters.observe_only, 0)}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Ложный карантин', 'False Quarantine')}</small><strong>{asNumber(counters.false_quarantine_total, 0)}</strong></div>
        <div class="ty-kpi-tile"><small>Fail-Open</small><strong>{asBool(counters.fail_open, false) ? tr('Активен', 'Active') : tr('Выкл', 'Off')}</strong></div>
      </div>

      <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px', alignItems: 'center' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 200px' }}
          value={host}
          placeholder="rr1---sn.googlevideo.com"
          onInput={(e) => setHost((e.currentTarget as HTMLInputElement).value)}
        />
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 180px' }}
          value={ipsInput}
          placeholder={tr('IP через запятую (необяз.)', 'Comma-separated IPs (optional)')}
          onInput={(e) => setIpsInput((e.currentTarget as HTMLInputElement).value)}
        />
        <button
          type="button"
          class="btn btn-primary btn-sm"
          disabled={checking}
          onClick={() => {
            const ips = ipsInput.split(/[,\s]+/).map((s) => s.trim()).filter(Boolean);
            void runProbe(host, ips);
          }}
        >
          {checking ? tr('Проверка...', 'Probing...') : tr('Проверить', 'Check')}
        </button>
      </div>

      {checkResults.length > 0 && (
        <div class="tbl-wrap">
          <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
            <thead><tr><th>IP</th><th>TCP / TLS</th><th>TTFB / Rate</th><th>{tr('Вердикт', 'Verdict')}</th></tr></thead>
            <tbody>
              {checkResults.map((r, idx) => (
                <tr key={asString(r.ip, String(idx))}>
                  <td><code>{asString(r.ip, '—')}</code></td>
                  <td>{asBool(r.tcp, false) ? 'TCP OK' : 'TCP FAIL'} · {asBool(r.tls, false) ? 'TLS OK' : 'TLS FAIL'}</td>
                  <td>{asNumber(r.ttfb_ms, 0)} ms · {asNumber(r.rate_kbps, 0)} KB/s</td>
                  <td>{asString(r.verdict, 'unknown')}{asString(r.cause) ? ` (${asString(r.cause)})` : ''}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}

      <div class="ty-muted" style={{ fontSize: '12px' }}>
        {loading ? tr('Загрузка списка адресов...', 'Loading addresses...') : `${tr('Отслеживаемых адресов:', 'Tracked addresses:')} ${addresses.length}`}
      </div>

      <div class="ty-table-scroll">
        <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
          <thead>
            <tr>
              <th>{tr('Хост', 'Host')}</th>
              <th>IP</th>
              <th>{tr('Состояние', 'State')}</th>
              <th>{tr('Причина', 'Cause')}</th>
              <th>{tr('Отказы / Осталось', 'Fails / Remaining')}</th>
              <th>{tr('Действия', 'Actions')}</th>
            </tr>
          </thead>
          <tbody>
            {addresses.length === 0 ? (
              <tr><td colSpan={6} style={{ textAlign: 'center', padding: '16px' }} class="ty-muted">{tr('Список отслеживаемых адресов пуст.', 'Address health table is currently empty.')}</td></tr>
            ) : (
              addresses.map((entry, idx) => {
                const ip = asString(entry.ip);
                const h = asString(entry.host);
                return (
                  <tr key={`${ip}-${idx}`}>
                    <td>{h || '—'}</td>
                    <td><code>{ip}</code></td>
                    <td><span class="badge badge-proto">{asString(entry.state, '—')}</span></td>
                    <td title={asString(entry.attribution)}>{asString(entry.cause, '—')}</td>
                    <td>{asNumber(entry.fail_count, 0)} / {formatRemaining(asNumber(entry.quarantine_until_ms, 0))}</td>
                    <td style={{ display: 'flex', gap: '4px' }}>
                      <button type="button" class="btn btn-sm" onClick={() => void runProbe(h, [ip])}>{tr('Проверить', 'Check')}</button>
                      <button type="button" class="btn btn-danger btn-sm" onClick={() => void handleRelease(ip)}>{tr('Снять', 'Release')}</button>
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>

      <ModalActions>
        <button type="button" class="btn btn-sm" onClick={() => void loadAddresses()}>
          <IconRefresh size={12} />
          {tr('Обновить', 'Refresh')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => void handleExport('hosts')}>
          <IconDownload size={12} />
          {tr('Выгрузить hosts', 'Export hosts')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => void handleExport('ipset')}>
          <IconDownload size={12} />
          {tr('Выгрузить ipset', 'Export ipset')}
        </button>
        <button type="button" class="btn btn-danger btn-sm" onClick={() => void handleClearAll()}>
          <IconTrash size={12} />
          {tr('Очистить всё', 'Clear all')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openAddressesModal(): void {
  const modalId = 'diag-addresses';
  openModal({
    id: modalId,
    title: tr('Диагностика — Адреса (Address Health)', 'Diagnostics — Address Health'),
    size: 'xl',
    content: <AddressesModalContent modalId={modalId} />,
  });
}
