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

function verdictLbl(v: string): string {
  switch (v.toLowerCase()) {
    case 'ok': case 'healthy': return tr('Доступен', 'Reachable');
    case 'filter_sni': return tr('Фильтр SNI', 'SNI filter');
    case 'partial_block': return tr('TLS не отвечает', 'TLS unreachable');
    case 'port_block': return tr('Порт недоступен', 'Port unreachable');
    case 'shape': return tr('Ограничение скорости', 'Rate shaped');
    default: return v || tr('Неизвестно', 'Unknown');
  }
}

function causeLbl(c: string): string {
  switch (c.toLowerCase()) {
    case 'address': return tr('Ограничение IP', 'IP limit');
    case 'filter': return tr('Фильтр SNI', 'SNI filter');
    case 'strategy': return tr('Стратегия', 'Strategy');
    case 'ip_throttle_16k': return tr('Лимит 16 КБ (IP)', '16 KB IP cap');
    case 'sni_cap_16k': return tr('Лимит 16 КБ (SNI)', '16 KB SNI cap');
    case 'unattributed': return tr('Не определена', 'Unattributed');
    case 'none': case '': return '—';
    default: return c;
  }
}

function stateLbl(s: string): string {
  switch (s.toLowerCase()) {
    case 'quarantined': return tr('Карантин', 'Quarantined');
    case 'flaky': return tr('Нестабилен', 'Flaky');
    case 'healthy': return tr('Штатно', 'Healthy');
    case 'observe_only': return tr('Наблюдение', 'Observe');
    default: return s || '—';
  }
}

function AddressesModalContent({ modalId }: { modalId: string }) {
  const [addresses, setAddresses] = useState<JsonRecord[]>([]);
  const [counters, setCounters] = useState<JsonRecord>({});
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [host, setHost] = useState('');
  const [ipsInput, setIpsInput] = useState('');
  const [checking, setChecking] = useState(false);
  const [checkEmpty, setCheckEmpty] = useState(false);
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
      setError(extractErrorMessage(err, tr('Ошибка', 'Error')));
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
    setCheckEmpty(false);
    setCheckResults([]);
    try {
      const payload: JsonRecord = {};
      if (cleanHost) payload.host = cleanHost;
      if (probeIps.length > 0) payload.ips = probeIps;
      const res = asRecord(await endpoints.diagnostics.addressCheck(payload));
      if (res.ok === false) {
        showToast(asString(res.error, tr('Проверка адреса не удалась', 'Address check failed')), 'error');
      } else {
        const rows = asArray(res.results).map(asRecord);
        setCheckResults(rows);
        setCheckEmpty(rows.length === 0);
      }
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setChecking(false);
    }
  };

  const handleRelease = async (ip: string) => {
    try {
      await apiClient.delete(`/api/diagnostics/addresses?ip=${encodeURIComponent(ip)}`);
      await loadAddresses();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    }
  };

  const handleClearAll = async () => {
    try {
      await apiClient.delete('/api/diagnostics/addresses');
      await loadAddresses();
      showToast(tr('Список адресов очищен', 'Address table cleared'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    }
  };

  const handleExport = async (fmt: 'hosts' | 'ipset') => {
    try {
      const text = await apiClient.getText(`/api/diagnostics/addresses?format=${fmt}`);
      downloadBlobFile(text || `# empty ${fmt}\n`, `tachyon-addresses-${fmt}.txt`, 'text/plain;charset=utf-8');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    }
  };

  return (
    <div class="ty-stack ty-g12">
      <div class="ty-kpi-strip">
        <div class="ty-kpi-tile"><small>{tr('На карантине', 'Quarantined')}</small><strong>{asNumber(counters.quarantined, 0)}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Нестабильные', 'Flaky')}</small><strong>{asNumber(counters.flaky, 0)}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Наблюдение', 'Observe Only')}</small><strong>{asNumber(counters.observe_only, 0)}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Ложный карантин', 'False Quarantine')}</small><strong>{asNumber(counters.false_quarantine_total, 0)}</strong></div>
        <div class="ty-kpi-tile"><small>{tr('Аварийный обход', 'Fail-Open')}</small><strong>{asBool(counters.fail_open, false) ? tr('Активен', 'Active') : tr('Выкл', 'Off')}</strong></div>
      </div>

      <div class="ty-fxc ty-fw ty-g8">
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

      {checking && (
        <div class="ty-muted ty-f12">
          {tr('Выполняется TCP/TLS-проверка...', 'Running TCP/TLS check...')}
        </div>
      )}

      {!checking && checkEmpty && checkResults.length === 0 && (
        <div class="ty-muted ty-f12">
          {tr('Адреса не возвращены', 'No addresses returned')}
        </div>
      )}

      {checkResults.length > 0 && (
        <div class="tbl-wrap">
          <table class="ty-table ty-stab__tbl">
            <thead><tr><th>IP</th><th>TCP / TLS</th><th>{tr('Отклик / Скорость', 'TTFB / Rate')}</th><th>{tr('Вердикт', 'Verdict')}</th></tr></thead>
            <tbody>
              {checkResults.map((r, idx) => (
                <tr key={asString(r.ip, String(idx))}>
                  <td><code>{asString(r.ip, '—')}</code></td>
                  <td>{asBool(r.tcp, false) ? tr('TCP ОК', 'TCP OK') : tr('TCP сбой', 'TCP FAIL')} · {asBool(r.tls, false) ? tr('TLS ОК', 'TLS OK') : tr('TLS сбой', 'TLS FAIL')}</td>
                  <td>{asNumber(r.ttfb_ms, 0)} {tr('мс', 'ms')} · {asNumber(r.rate_kbps, 0)} {tr('КБ/с', 'KB/s')}</td>
                  <td>{verdictLbl(asString(r.verdict, 'unknown'))}{asString(r.cause) ? ` (${causeLbl(asString(r.cause))})` : ''}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {error && <div class="badge badge-danger ty-stab__err">{error}</div>}

      <div class="ty-muted ty-stab__tbl">
        {loading ? tr('Загрузка списка адресов...', 'Loading addresses...') : `${tr('Отслеживаемых адресов:', 'Tracked addresses:')} ${addresses.length}`}
      </div>

      <div class="ty-table-scroll">
        <table class="ty-table ty-stab__tbl">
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
              <tr><td colSpan={6} class="ty-muted ty-stab__empty">{tr('Список отслеживаемых адресов пуст.', 'Address health table is currently empty.')}</td></tr>
            ) : (
              addresses.map((entry, idx) => {
                const ip = asString(entry.ip);
                const h = asString(entry.host);
                return (
                  <tr key={`${ip}-${idx}`}>
                    <td>{h || '—'}</td>
                    <td><code>{ip}</code></td>
                    <td><span class="badge badge-proto">{stateLbl(asString(entry.state))}</span></td>
                    <td title={asString(entry.attribution)}>{causeLbl(asString(entry.cause))}</td>
                    <td>{asNumber(entry.fail_count, 0)} / {formatRemaining(asNumber(entry.quarantine_until_ms, 0))}</td>
                    <td class="ty-row">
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
