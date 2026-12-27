import { useCallback, useEffect, useState } from 'preact/hooks';
import { apiClient } from '../../../api/client';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconActivity, IconCpu, IconRefresh, IconShield, IconTrash } from '../../../components/Icons';
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import {
  asArray,
  asBool,
  asNumber,
  asRecord,
  asString,
  extractErrorMessage,
  parseConnectionsPayload,
  parsePrometheusMetrics,
  prettyBytes,
  type PrometheusMetricRow,
} from '../helpers';

interface TelemetryState {
  memory: JsonRecord | null;
  memoryError: string | null;
  stats: JsonRecord | null;
  activeConns: number;
  downloadTotal: number;
  uploadTotal: number;
  metricsRaw: string;
  metricsRows: PrometheusMetricRow[];
  metricsError: string | null;
  ebpf: JsonRecord | null;
  ebpfError: string | null;
  flightCount: number;
  flightEntries: JsonRecord[];
  blackboxCount: number;
}

export function CoreTelemetryWorkbench({
  onMemoryUpdated,
}: {
  onMemoryUpdated?: (rssBytes: number) => void;
}) {
  const [data, setData] = useState<TelemetryState>({
    memory: null,
    memoryError: null,
    stats: null,
    activeConns: 0,
    downloadTotal: 0,
    uploadTotal: 0,
    metricsRaw: '',
    metricsRows: [],
    metricsError: null,
    ebpf: null,
    ebpfError: null,
    flightCount: 0,
    flightEntries: [],
    blackboxCount: 0,
  });
  const [loading, setLoading] = useState(false);
  const [trimming, setTrimming] = useState(false);
  const [capturing, setCapturing] = useState(false);
  const [showRawMetrics, setShowRawMetrics] = useState(false);

  const loadTelemetry = useCallback(async () => {
    setLoading(true);
    const [memRes, statsRes, connsRes, metricsRes, ebpfRes, flightRes, bbRes] =
      await Promise.allSettled([
        endpoints.core.memory(),
        endpoints.core.stats(),
        endpoints.core.connections(),
        apiClient.getText('/api/core/metrics'),
        endpoints.core.ebpfStats(),
        endpoints.diagnostics.flight(),
        endpoints.diagnostics.blackbox(),
      ]);

    const memory = memRes.status === 'fulfilled' ? asRecord(memRes.value) : null;
    if (memory && onMemoryUpdated) {
      const rss = asNumber(memory.rss_bytes ?? memory.vm_bytes, 0);
      onMemoryUpdated(rss);
    }

    let activeConns = 0;
    let downloadTotal = 0;
    let uploadTotal = 0;
    if (connsRes.status === 'fulfilled') {
      const parsed = parseConnectionsPayload(connsRes.value);
      const clash = asRecord(asRecord(connsRes.value).clash);
      const clashArr = asArray(clash.connections);
      activeConns = clashArr.length > 0 ? clashArr.length : parsed.items.length;
      downloadTotal = parsed.downloadTotal;
      uploadTotal = parsed.uploadTotal;
    }

    const metricsRaw = metricsRes.status === 'fulfilled' ? metricsRes.value : '';
    const metricsRows = metricsRaw ? parsePrometheusMetrics(metricsRaw) : [];

    const flightObj = flightRes.status === 'fulfilled' ? asRecord(flightRes.value) : {};
    const flightEntries = asArray(flightObj.entries ?? flightObj.records).map(asRecord);
    const flightCount = asNumber(flightObj.count ?? flightObj.total, flightEntries.length);
    const bbObj = bbRes.status === 'fulfilled' ? asRecord(bbRes.value) : {};

    setData({
      memory,
      memoryError:
        memRes.status === 'rejected'
          ? extractErrorMessage(memRes.reason, tr('Нет данных памяти', 'Memory unavailable'))
          : null,
      stats: statsRes.status === 'fulfilled' ? asRecord(statsRes.value) : null,
      activeConns,
      downloadTotal,
      uploadTotal,
      metricsRaw,
      metricsRows,
      metricsError:
        metricsRes.status === 'rejected'
          ? extractErrorMessage(metricsRes.reason, tr('Метрики недоступны', 'Metrics unavailable'))
          : null,
      ebpf: ebpfRes.status === 'fulfilled' ? asRecord(ebpfRes.value) : null,
      ebpfError:
        ebpfRes.status === 'rejected'
          ? extractErrorMessage(ebpfRes.reason, tr('eBPF недоступен', 'eBPF unavailable'))
          : null,
      flightCount,
      flightEntries,
      blackboxCount: asArray(bbObj.items).length,
    });
    setLoading(false);
  }, [onMemoryUpdated]);

  useEffect(() => {
    void loadTelemetry();
  }, [loadTelemetry]);

  const handleTrimMemory = async () => {
    setTrimming(true);
    try {
      await endpoints.core.memoryTrim();
      showToast(tr('Запрос очистки памяти отправлен', 'Memory trim completed'), 'success');
      await loadTelemetry();
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось очистить память', 'Failed to trim memory')),
        'error',
      );
    } finally {
      setTrimming(false);
    }
  };

  const handleClearEbpf = async () => {
    try {
      await endpoints.core.clearEbpfStats();
      showToast(tr('Счётчики eBPF сброшены', 'eBPF counters cleared'), 'success');
      await loadTelemetry();
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось сбросить eBPF', 'Failed to clear eBPF')),
        'error',
      );
    }
  };

  const handleClearFlight = async () => {
    try {
      await endpoints.diagnostics.clearFlight();
      showToast(tr('Журнал Flight очищен', 'Flight log cleared'), 'success');
      await loadTelemetry();
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось очистить Flight', 'Failed to clear Flight')),
        'error',
      );
    }
  };

  const handleCaptureBlackbox = async () => {
    setCapturing(true);
    try {
      await endpoints.diagnostics.blackboxCapture({ reason: 'manual' });
      showToast(tr('Снимок Blackbox сохранён', 'Blackbox snapshot captured'), 'success');
      await loadTelemetry();
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось сохранить Blackbox', 'Blackbox capture failed')),
        'error',
      );
    } finally {
      setCapturing(false);
    }
  };

  const rssBytes = asNumber(data.memory?.rss_bytes, 0);
  const vmBytes = asNumber(data.memory?.vm_bytes, 0);
  const sysAvailBytes = asNumber(data.memory?.system_available_bytes, 0);
  const totalRamBytes = asNumber(data.memory?.total_ram_mb, 0) * 1024 * 1024;
  const hasSysRam = totalRamBytes > 0 && sysAvailBytes > 0;
  const sysUsedBytes = hasSysRam ? Math.max(0, totalRamBytes - sysAvailBytes) : 0;
  const sysRamPct = hasSysRam ? Math.min(100, Math.round((sysUsedBytes / totalRamBytes) * 100)) : 0;
  const pressureLevel = asString(data.memory?.pressure_level, 'normal');
  const underPressure =
    asBool(data.memory?.under_pressure, false) ||
    (pressureLevel !== '' && pressureLevel !== 'normal');

  const inboundsCount = Object.keys(asRecord(data.stats?.inbounds)).length;
  const outboundsCount = Object.keys(asRecord(data.stats?.outbounds)).length;
  const usersCount = Object.keys(asRecord(data.stats?.users)).length;
  const inboundUsersCount = Object.keys(asRecord(data.stats?.inbound_users)).length;

  const firstFlight = data.flightEntries[0];
  const firstFlightDetail = firstFlight
    ? asString(firstFlight.error || firstFlight.status, '—')
    : '';

  return (
    <div class="tachyon_diagnostic-workbench" aria-label={tr('Телеметрия ядра', 'Core telemetry')}>
      <section class="card ty-stack" style={{ gap: '10px' }}>
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: '8px',
          }}
        >
          <span
            style={{
              display: 'inline-flex',
              alignItems: 'center',
              gap: '6px',
              fontSize: '12.5px',
              fontWeight: 600,
            }}
          >
            <IconCpu size={14} />
            {tr('Память и GC', 'Memory & GC')}
          </span>
          <button
            type="button"
            class="btn btn-sm"
            disabled={loading}
            onClick={() => void loadTelemetry()}
            aria-label={tr('Обновить телеметрию', 'Refresh telemetry')}
          >
            <IconRefresh size={12} />
          </button>
        </div>

        {data.memoryError ? (
          <p class="ty-muted" style={{ margin: 0, fontSize: '12px' }}>
            {data.memoryError}
          </p>
        ) : (
          <div style={{ display: 'flex', flexDirection: 'column', gap: '8px', fontSize: '12.5px' }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', fontVariantNumeric: 'tabular-nums' }}>
              <span class="ty-muted">{tr('RSS ядра', 'Core RSS')}</span>
              <strong>{prettyBytes(rssBytes)}</strong>
            </div>
            {vmBytes > 0 && (
              <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: '11.5px', fontVariantNumeric: 'tabular-nums' }}>
                <span class="ty-muted">{tr('Виртуальная (VM)', 'Virtual (VM)')}</span>
                <span>{prettyBytes(vmBytes)}</span>
              </div>
            )}
            {hasSysRam && (
              <>
                <div class="progress">
                  <div
                    class={`progress-fill${sysRamPct > 85 ? ' danger' : sysRamPct > 65 ? ' warn' : ''}`}
                    style={{ width: `${Math.max(2, sysRamPct)}%` }}
                  />
                </div>
                <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: '11.5px', fontVariantNumeric: 'tabular-nums' }}>
                  <span class="ty-muted">{tr('ОЗУ системы (свободно)', 'System RAM (free)')}</span>
                  <span>
                    {prettyBytes(sysAvailBytes)} / {prettyBytes(totalRamBytes)} ({sysRamPct}%)
                  </span>
                </div>
              </>
            )}
            <div style={{ display: 'flex', justifyContent: 'space-between', fontVariantNumeric: 'tabular-nums' }}>
              <span class="ty-muted">{tr('Давление', 'Pressure')}</span>
              <span class={`badge ${underPressure ? 'badge-danger' : 'badge-ok'}`}>
                {pressureLevel}
              </span>
            </div>
            <div style={{ display: 'flex', justifyContent: 'space-between', fontVariantNumeric: 'tabular-nums' }}>
              <span class="ty-muted">{tr('Соединения', 'Connections')}</span>
              <span>{data.activeConns}</span>
            </div>
            <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: '11.5px', fontVariantNumeric: 'tabular-nums' }}>
              <span class="ty-muted">RX / TX</span>
              <span>
                {prettyBytes(data.downloadTotal)} / {prettyBytes(data.uploadTotal)}
              </span>
            </div>
            {(inboundsCount > 0 || outboundsCount > 0 || usersCount > 0 || inboundUsersCount > 0) && (
              <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: '11.5px', fontVariantNumeric: 'tabular-nums', borderTop: '1px solid var(--border)', paddingTop: '6px' }}>
                <span class="ty-muted">{tr('Статистика', 'Stats')}</span>
                <span>
                  in:{inboundsCount} · out:{outboundsCount} · u:{usersCount} · iu:{inboundUsersCount}
                </span>
              </div>
            )}
          </div>
        )}

        <button
          type="button"
          class="btn btn-sm"
          disabled={trimming}
          onClick={() => void handleTrimMemory()}
        >
          {trimming
            ? tr('Очистка...', 'Trimming...')
            : tr('Очистить память', 'Trim memory')}
        </button>
      </section>

      <section class="card ty-stack" style={{ gap: '10px' }}>
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: '8px',
          }}
        >
          <span
            style={{
              display: 'inline-flex',
              alignItems: 'center',
              gap: '6px',
              fontSize: '12.5px',
              fontWeight: 600,
            }}
          >
            <IconActivity size={14} />
            {tr('Метрики Prometheus', 'Prometheus Metrics')}
          </span>
          <button
            type="button"
            class="btn btn-sm"
            disabled={!data.metricsRaw}
            onClick={() => setShowRawMetrics((v) => !v)}
          >
            {showRawMetrics ? tr('Таблица', 'Table') : tr('Raw', 'Raw')}
          </button>
        </div>

        {data.metricsError ? (
          <p class="ty-muted" style={{ margin: 0, fontSize: '12px' }}>
            {data.metricsError}
          </p>
        ) : showRawMetrics ? (
          <pre class="config-pre" style={{ maxHeight: '220px', fontSize: '11.5px', margin: 0 }}>
            {data.metricsRaw}
          </pre>
        ) : data.metricsRows.length === 0 ? (
          <p class="ty-muted" style={{ margin: 0, fontSize: '12px' }}>
            {loading
              ? tr('Загрузка метрик...', 'Loading metrics...')
              : tr('Метрики пока отсутствуют', 'No metrics reported yet')}
          </p>
        ) : (
          <div class="tbl-wrap" style={{ maxHeight: '220px', overflowY: 'auto' }}>
            <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
              <thead>
                <tr>
                  <th>{tr('Метрика', 'Metric')}</th>
                  <th style={{ textAlign: 'right' }}>{tr('Значение', 'Value')}</th>
                </tr>
              </thead>
              <tbody>
                {data.metricsRows.slice(0, 12).map((row) => (
                  <tr key={row.name} title={row.help}>
                    <td style={{ fontFamily: 'var(--mono)', fontSize: '11.5px' }}>{row.name}</td>
                    <td style={{ textAlign: 'right', fontWeight: 600 }}>{row.value}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <section class="card ty-stack" style={{ gap: '10px' }}>
        <span
          style={{
            display: 'inline-flex',
            alignItems: 'center',
            gap: '6px',
            fontSize: '12.5px',
            fontWeight: 600,
          }}
        >
          <IconShield size={14} />
          {tr('eBPF · Flight · Blackbox', 'eBPF · Flight · Blackbox')}
        </span>

        <div style={{ display: 'flex', flexDirection: 'column', gap: '8px', fontSize: '12.5px' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
            <span class="ty-muted">eBPF</span>
            {data.ebpfError ? (
              <span class="badge badge-off">{tr('Недоступно', 'Unavailable')}</span>
            ) : (
              <span class={`badge ${data.ebpf?.active ? 'badge-ok' : 'badge-off'}`}>
                {data.ebpf?.active ? tr('Активен', 'Active') : tr('Выключен', 'Off')}
              </span>
            )}
          </div>

          {!data.ebpfError && data.ebpf && (
            <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: '11.5px', fontVariantNumeric: 'tabular-nums' }}>
              <span class="ty-muted">{tr('Пакеты / сбросы', 'Packets / drops')}</span>
              <span>
                {asNumber(data.ebpf.packets_total, 0)} / {asNumber(data.ebpf.dropped_packets, 0)}
              </span>
            </div>
          )}

          <div style={{ display: 'flex', justifyContent: 'space-between', fontVariantNumeric: 'tabular-nums' }}>
            <span class="ty-muted">Flight Recorder</span>
            <span>{data.flightCount}</span>
          </div>

          {firstFlight && (
            <div style={{ fontSize: '11.5px', color: 'var(--text2)', fontFamily: 'var(--mono)' }}>
              {asString(firstFlight.host, '—')} ({firstFlightDetail})
            </div>
          )}

          <div style={{ display: 'flex', justifyContent: 'space-between', fontVariantNumeric: 'tabular-nums' }}>
            <span class="ty-muted">Blackbox</span>
            <span>{data.blackboxCount}</span>
          </div>
        </div>

        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
          <button
            type="button"
            class="btn btn-sm"
            disabled={capturing}
            onClick={() => void handleCaptureBlackbox()}
          >
            {capturing ? tr('Снимок...', 'Capturing...') : tr('Снять Blackbox', 'Capture Blackbox')}
          </button>
          <button
            type="button"
            class="btn btn-sm"
            disabled={data.flightCount === 0}
            onClick={() => void handleClearFlight()}
          >
            <IconTrash size={12} />
            Flight
          </button>
          <button
            type="button"
            class="btn btn-sm"
            disabled={Boolean(data.ebpfError)}
            onClick={() => void handleClearEbpf()}
          >
            <IconTrash size={12} />
            eBPF
          </button>
        </div>
      </section>
    </div>
  );
}
