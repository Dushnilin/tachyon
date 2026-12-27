import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconActivity, IconCpu, IconRefresh, IconShield, IconZap } from '../../../components/Icons';
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import {
  asArray,
  asBool,
  asNumber,
  asRecord,
  asString,
  extractErrorMessage,
  humanizeRouteTag,
  prettyBytes,
} from '../helpers';

function formatRate(bps: number): string {
  return `${prettyBytes(bps)}/s`;
}

function TrafficSparkline({ history }: { history: Array<[number, number]> }) {
  const width = 420;
  const height = 92;
  const pad = 6;
  const plotH = height - pad * 2;
  const samples = history.length > 0 ? history.slice(-60) : [];
  const padded: Array<[number, number]> = [];
  for (let i = 0; i < Math.max(0, 60 - samples.length); i++) padded.push([0, 0]);
  for (const s of samples) padded.push([asNumber(s[0], 0), asNumber(s[1], 0)]);

  let maxVal = 1024;
  for (const [up, down] of padded) {
    if (up > maxVal) maxVal = up;
    if (down > maxVal) maxVal = down;
  }

  const pts = (idx: 0 | 1) =>
    padded
      .map((pair, i) => {
        const x = (i / Math.max(1, padded.length - 1)) * width;
        const y = pad + plotH - (Math.max(0, pair[idx]) / maxVal) * plotH;
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(' ');

  const downPts = pts(1);
  const upPts = pts(0);

  return (
    <div>
      <svg class="tachyon_diag-telemetry__spark" viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" aria-label="60s traffic chart">
        <defs>
          <linearGradient id="tyDownGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#0a84ff" stop-opacity="0.32" />
            <stop offset="100%" stop-color="#0a84ff" stop-opacity="0" />
          </linearGradient>
          <linearGradient id="tyUpGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#30d158" stop-opacity="0.24" />
            <stop offset="100%" stop-color="#30d158" stop-opacity="0" />
          </linearGradient>
        </defs>
        <line x1="0" y1={pad} x2={width} y2={pad} stroke="rgba(148,163,184,0.16)" stroke-dasharray="3 3" stroke-width="1" />
        <line x1="0" y1={height / 2} x2={width} y2={height / 2} stroke="rgba(148,163,184,0.12)" stroke-dasharray="3 3" stroke-width="1" />
        <line x1="0" y1={height - pad} x2={width} y2={height - pad} stroke="rgba(148,163,184,0.2)" stroke-width="1" />
        <polygon points={`0,${height - pad} ${downPts} ${width},${height - pad}`} fill="url(#tyDownGrad)" />
        <polygon points={`0,${height - pad} ${upPts} ${width},${height - pad}`} fill="url(#tyUpGrad)" />
        <polyline points={downPts} fill="none" stroke="#0a84ff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" />
        <polyline points={upPts} fill="none" stroke="#30d158" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
      <div class="tachyon_diag-telemetry__spark-meta">
        <span>{tr('-60с', '-60s')}</span>
        <span>{tr('Пик', 'Peak')}: {formatRate(maxVal)}</span>
        <span>{tr('Сейчас', 'Now')}</span>
      </div>
    </div>
  );
}

export function CoreTelemetryWorkbench({
  onMemoryUpdated,
}: {
  onMemoryUpdated?: (rssBytes: number) => void;
}) {
  const [snap, setSnap] = useState<JsonRecord | null>(null);
  const [loading, setLoading] = useState(false);
  const [trimming, setTrimming] = useState(false);
  const [rechecking, setRechecking] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadSnapshot = useCallback(async () => {
    setLoading(true);
    try {
      const res = asRecord(await endpoints.core.telemetrySnapshot());
      setSnap(res);
      setError(null);
      const mem = asRecord(res.memory);
      const rss = asNumber(mem.rss_bytes ?? mem.vm_bytes, 0);
      if (rss > 0 && onMemoryUpdated) onMemoryUpdated(rss);
    } catch (err) {
      setError(extractErrorMessage(err, tr('Телеметрия ядра недоступна', 'Core telemetry unavailable')));
    } finally {
      setLoading(false);
    }
  }, [onMemoryUpdated]);

  useEffect(() => {
    void loadSnapshot();
    const timer = setInterval(() => {
      if (typeof document !== 'undefined' && document.hidden) return;
      void loadSnapshot();
    }, 3000);
    return () => clearInterval(timer);
  }, [loadSnapshot]);

  const handleTrim = async () => {
    setTrimming(true);
    try {
      await endpoints.core.memoryTrim();
      showToast(tr('Кэши RAM очищены', 'RAM caches trimmed'), 'success');
      await loadSnapshot();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось очистить память', 'Trim failed')), 'error');
    } finally {
      setTrimming(false);
    }
  };

  const handleRecheckRoutes = async () => {
    setRechecking(true);
    try {
      await endpoints.core.routeRecheck();
      showToast(tr('Маршруты перепроверены', 'Routes re-evaluated'), 'success');
      await loadSnapshot();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка перепроверки маршрутов', 'Route recheck failed')), 'error');
    } finally {
      setRechecking(false);
    }
  };

  const handleRestoreFailover = async () => {
    setRestoring(true);
    try {
      await endpoints.diagnostics.failoverRestore();
      showToast(tr('Запрос возврата на основной узел отправлен', 'Primary node restore requested'), 'success');
      await loadSnapshot();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка восстановления', 'Restore failed')), 'error');
    } finally {
      setRestoring(false);
    }
  };

  const handleClearFlight = async () => {
    try {
      await endpoints.diagnostics.clearFlight();
      showToast(tr('Журнал Flight очищен', 'Flight log cleared'), 'success');
      await loadSnapshot();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка очистки Flight', 'Failed to clear Flight')), 'error');
    }
  };

  const traffic = asRecord(snap?.traffic);
  const memory = asRecord(snap?.memory);
  const memConns = asRecord(memory.connections);
  const memDns = asRecord(memory.dns);
  const protocols = asRecord(snap?.protocols);
  const outbounds = asArray(snap?.outbounds).map(asRecord);
  const failoverObj = asRecord(snap?.failover);
  const failoverGroups = asArray(failoverObj.groups).map(asRecord);
  const leak = asRecord(snap?.leak);
  const flightObj = asRecord(snap?.flight);
  const flightEntries = asArray(flightObj.entries ?? flightObj.records).map(asRecord);
  const flightCount = asNumber(flightObj.count ?? flightObj.total, flightEntries.length);

  const history = asArray(traffic.history).map((item) => {
    const arr = asArray(item);
    return [asNumber(arr[0], 0), asNumber(arr[1], 0)] as [number, number];
  });
  const downBps = asNumber(traffic.download_bps, 0);
  const upBps = asNumber(traffic.upload_bps, 0);
  const downTotal = asNumber(traffic.download_total, 0);
  const upTotal = asNumber(traffic.upload_total, 0);
  const proxiedBytes = asNumber(traffic.proxied_download, 0) + asNumber(traffic.proxied_upload, 0);
  const directBytes = asNumber(traffic.direct_download, 0) + asNumber(traffic.direct_upload, 0);
  const splitSum = proxiedBytes + directBytes;
  const proxiedPct = splitSum > 0 ? Math.round((proxiedBytes / splitSum) * 100) : 50;
  const directPct = splitSum > 0 ? Math.max(0, 100 - proxiedPct) : 50;

  const rssBytes = asNumber(memory.rss_bytes, 0);
  const vmBytes = asNumber(memory.vm_bytes, 0);
  const sysAvailBytes = asNumber(memory.system_available_bytes, 0);
  const totalRamBytes = asNumber(memory.total_ram_mb, 0) * 1024 * 1024;
  const usedSysPct = totalRamBytes > 0 && sysAvailBytes > 0
    ? Math.min(100, Math.max(0, Math.round(((totalRamBytes - sysAvailBytes) / totalRamBytes) * 100)))
    : 0;
  const pressureRaw = asString(memory.pressure_level, 'normal').toLowerCase();
  const underPressure = asBool(memory.under_pressure, false) || pressureRaw !== 'normal';

  const maxObScore = outbounds.reduce((acc, ob) => {
    const s = asNumber(ob.download, 0) + asNumber(ob.upload, 0) + asNumber(ob.recent_hits, 0) * 4096;
    return s > acc ? s : acc;
  }, 1);

  const ipv4 = asRecord(leak.ipv4);
  const ipv6 = asRecord(leak.ipv6);
  const stun = asRecord(leak.webrtc_stun);
  const dnsLeak = asRecord(leak.dns);
  const ipv6LeakRisk = asBool(ipv6.leak_risk, false);
  const stunLeakRisk = asBool(stun.leak_risk, false);
  const dnsEnabled = dnsLeak.engine_enabled !== false;

  const isExplicitFailover = (g: JsonRecord) => {
    const m = asString(g.mode).toLowerCase();
    const t = asString(g.type).toLowerCase();
    return ['priority', 'failover', 'fallback'].includes(m) || ['priority', 'failover', 'fallback'].includes(t);
  };
  const isBackupWarn = (g: JsonRecord) =>
    asString(g.mode).toLowerCase() !== 'selector' &&
    asString(g.type).toLowerCase() !== 'selector' &&
    asBool(g.on_backup, false) &&
    isExplicitFailover(g);
  const anyBackup = failoverGroups.some(isBackupWarn);

  return (
    <section class="tachyon_diag-telemetry" aria-label={tr('Телеметрия ядра', 'Core telemetry')}>
      {/* Card 1: Throughput & Traffic Split */}
      <article class="tachyon_diag-telemetry__card">
        <header class="tachyon_diag-telemetry__head">
          <div>
            <h4 class="tachyon_diag-telemetry__title">
              <IconActivity size={14} />
              {tr('Поток и баланс трафика', 'Throughput & Traffic Split')}
            </h4>
            <p class="tachyon_diag-telemetry__sub">
              {error || tr('Телеметрия за 60 секунд и распределение маршрутов', 'Live 60s telemetry and route distribution')}
            </p>
          </div>
          <div class="tachyon_diag-telemetry__rates">
            <span class="tachyon_diag-telemetry__rate-pill is-down">↓ {formatRate(downBps)}</span>
            <span class="tachyon_diag-telemetry__rate-pill is-up">↑ {formatRate(upBps)}</span>
            <button type="button" class="btn btn-icon btn-sm" disabled={loading} onClick={() => void loadSnapshot()} aria-label={tr('Обновить телеметрию', 'Refresh telemetry')}>
              <IconRefresh size={12} />
            </button>
          </div>
        </header>

        <TrafficSparkline history={history} />

        <div class="tachyon_diag-telemetry__kpis">
          <div class="tachyon_diag-telemetry__kpi"><span>{tr('Принято всего', 'Total Received')}</span><strong>{prettyBytes(downTotal)}</strong></div>
          <div class="tachyon_diag-telemetry__kpi"><span>{tr('Отправлено всего', 'Total Sent')}</span><strong>{prettyBytes(upTotal)}</strong></div>
          <div class="tachyon_diag-telemetry__kpi"><span>{tr('Клиенты в пуле', 'Clients in Pool')}</span><strong>{asNumber(traffic.total_devices, 0)}</strong></div>
          <div class="tachyon_diag-telemetry__kpi"><span>{tr('Активные сессии', 'Active Sessions')}</span><strong>{asNumber(traffic.active_connections, 0)}</strong></div>
        </div>

        <div class="tachyon_diag-telemetry__split">
          <div style={{ display: 'flex', justifyContent: 'space-between', gap: '8px', flexWrap: 'wrap' }}>
            <span style={{ color: 'var(--accent-text)' }}>{tr('Через туннели', 'Via Tunnels')}: {prettyBytes(proxiedBytes)} ({splitSum > 0 ? proxiedPct : 0}%)</span>
            <span style={{ color: 'var(--success)' }}>{tr('Напрямую', 'Direct')}: {prettyBytes(directBytes)} ({splitSum > 0 ? directPct : 0}%)</span>
          </div>
          <div class="tachyon_diag-telemetry__split-bar">
            <span class="tachyon_diag-telemetry__split-proxied" style={{ width: `${proxiedPct}%` }} />
            <span class="tachyon_diag-telemetry__split-direct" style={{ width: `${directPct}%` }} />
          </div>
          <div class="tachyon_diag-telemetry__chips">
            <span class="tachyon_diag-telemetry__chip">TCP: {asNumber(protocols.tcp, 0)}</span>
            <span class="tachyon_diag-telemetry__chip">UDP: {asNumber(protocols.udp, 0)}</span>
            <span class="tachyon_diag-telemetry__chip">QUIC/443: {asNumber(protocols.quic, 0)}</span>
          </div>
        </div>
      </article>

      {/* Card 2: Core Resources, DNS Caches & Outbounds */}
      <article class="tachyon_diag-telemetry__card">
        <header class="tachyon_diag-telemetry__head">
          <div>
            <h4 class="tachyon_diag-telemetry__title">
              <IconCpu size={14} />
              {tr('Ресурсы, DNS-кэши и узлы', 'Core Resources, DNS & Outbounds')}
            </h4>
            <p class="tachyon_diag-telemetry__sub">
              Core RSS: {prettyBytes(rssBytes)} · VM: {prettyBytes(vmBytes)}
            </p>
          </div>
          <span class={`badge ${underPressure ? 'badge-warn' : 'badge-ok'}`}>
            {underPressure ? pressureRaw : tr('Норма', 'Normal')}
          </span>
        </header>

        {totalRamBytes > 0 && sysAvailBytes > 0 && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: '4px', fontSize: '11px' }}>
            <div class="progress">
              <div class={`progress-fill${usedSysPct > 85 ? ' danger' : usedSysPct > 70 ? ' warn' : ''}`} style={{ width: `${Math.max(2, usedSysPct)}%` }} />
            </div>
            <div style={{ display: 'flex', justifyContent: 'space-between' }} class="ty-muted">
              <span>{tr('Свободно ОЗУ', 'Free RAM')}: {prettyBytes(sysAvailBytes)}</span>
              <span>{usedSysPct}%</span>
            </div>
          </div>
        )}

        <div class="tachyon_diag-telemetry__kpis">
          <div class="tachyon_diag-telemetry__kpi"><span>{tr('Кэш DNS', 'DNS Cache')}</span><strong>{asNumber(memDns.cache_entries, 0)}</strong></div>
          <div class="tachyon_diag-telemetry__kpi"><span>Reverse DNS</span><strong>{asNumber(memDns.reverse_entries, 0)}</strong></div>
          <div class="tachyon_diag-telemetry__kpi"><span>{tr('Таблица FakeIP', 'FakeIP Table')}</span><strong>{asNumber(memDns.fakeip_entries, 0)}</strong></div>
          <div class="tachyon_diag-telemetry__kpi"><span>{tr('Пул устройств', 'Device Pool')}</span><strong>{asNumber(memConns.device_buckets, 0)}</strong></div>
        </div>

        <div class="tachyon_diag-telemetry__list">
          <div class="tachyon_diag-caption">{tr('Активные направления (Outbounds)', 'Active Routing Outbounds')}</div>
          {outbounds.length === 0 ? (
            <div class="ty-muted" style={{ fontSize: '11.5px' }}>{tr('Нет данных по направлениям', 'No outbound stats yet')}</div>
          ) : (
            outbounds.slice(0, 5).map((ob) => {
              const bytes = asNumber(ob.download, 0) + asNumber(ob.upload, 0);
              const hits = asNumber(ob.recent_hits, 0);
              const act = asNumber(ob.active_connections, 0);
              const widthPct = Math.max(6, Math.min(100, Math.round(((bytes + hits * 4096) / maxObScore) * 100)));
              const tag = asString(ob.tag);
              return (
                <div key={tag} class="tachyon_diag-telemetry__ob-row">
                  <div class="tachyon_diag-telemetry__ob-top">
                    <span title={tag} style={{ fontWeight: 500 }}>{humanizeRouteTag(tag, asString(ob.display_name))}</span>
                    <span class="ty-muted">{act > 0 ? `${act} sess · ` : ''}{prettyBytes(bytes)}</span>
                  </div>
                  <div class="tachyon_diag-telemetry__ob-bar">
                    <div class="tachyon_diag-telemetry__ob-fill" style={{ width: `${widthPct}%` }} />
                  </div>
                </div>
              );
            })
          )}
        </div>

        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px', marginTop: 'auto' }}>
          <button type="button" class="btn btn-sm" disabled={trimming} onClick={() => void handleTrim()}>
            <IconZap size={12} />
            {trimming ? tr('Очистка...', 'Trimming...') : tr('Очистить кэши RAM', 'Trim RAM Caches')}
          </button>
          <button type="button" class="btn btn-sm" disabled={rechecking} onClick={() => void handleRecheckRoutes()}>
            <IconRefresh size={12} />
            {rechecking ? tr('Проверка...', 'Checking...') : tr('Перепроверить маршруты', 'Re-evaluate Routes')}
          </button>
        </div>
      </article>

      {/* Card 3: Leak Guard, Failover & Flight Recorder */}
      <article class="tachyon_diag-telemetry__card">
        <header class="tachyon_diag-telemetry__head">
          <div>
            <h4 class="tachyon_diag-telemetry__title">
              <IconShield size={14} />
              {tr('Защита контура и Flight', 'Leak Guard & Flight Recorder')}
            </h4>
            <p class="tachyon_diag-telemetry__sub">
              {tr('Контроль утечек, резерв и завершённые сессии', 'Leak guard, failover and session log')}
            </p>
          </div>
          <span class={`badge ${anyBackup || ipv6LeakRisk || stunLeakRisk ? 'badge-warn' : 'badge-ok'}`}>
            {anyBackup ? tr('На резерве', 'On Backup') : tr('Защищено', 'Protected')}
          </span>
        </header>

        <div class="tachyon_diag-telemetry__leak-grid">
          <div class="tachyon_diag-telemetry__leak-chip is-ok">
            <span class="ty-muted">{tr('IPv4 контур', 'IPv4 Route')}</span>
            <strong>{humanizeRouteTag(asString(ipv4.outbound, 'direct-out'), asString(ipv4.outbound_display_name || ipv4.display_name))}</strong>
          </div>
          <div class={`tachyon_diag-telemetry__leak-chip ${ipv6LeakRisk ? 'is-warn' : 'is-ok'}`}>
            <span class="ty-muted">{tr('IPv6 контур', 'IPv6 Route')}</span>
            <strong>{ipv6LeakRisk ? tr('Риск утечки', 'Leak Risk') : asString(ipv6.outbound) ? humanizeRouteTag(asString(ipv6.outbound), asString(ipv6.outbound_display_name || ipv6.display_name)) : tr('Защищено', 'Protected')}</strong>
          </div>
          <div class={`tachyon_diag-telemetry__leak-chip ${stunLeakRisk ? 'is-warn' : 'is-ok'}`}>
            <span class="ty-muted">WebRTC STUN</span>
            <strong>{stunLeakRisk ? tr('Открыт', 'Exposed') : !asBool(stun.is_direct, true) && asString(stun.outbound) ? tr('Через прокси', 'Via proxy') : tr('Под контролем', 'Protected')}</strong>
          </div>
          <div class={`tachyon_diag-telemetry__leak-chip ${dnsEnabled ? 'is-ok' : 'is-warn'}`}>
            <span class="ty-muted">{tr('Перехват DNS', 'DNS Intercept')}</span>
            <strong>{dnsEnabled ? tr('Активен (Core)', 'Active (Core)') : tr('Отключён', 'Disabled')}</strong>
          </div>
        </div>

        <div class="tachyon_diag-telemetry__list">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '6px' }}>
            <span class="tachyon_diag-caption">{tr('Балансировка и резерв', 'Failover & Balancer Groups')} ({failoverGroups.length})</span>
            {anyBackup && (
              <button type="button" class="btn btn-sm" disabled={restoring} onClick={() => void handleRestoreFailover()}>
                {tr('Восстановить основные', 'Restore Primary')}
              </button>
            )}
          </div>
          {failoverGroups.length === 0 ? (
            <div class="ty-muted" style={{ fontSize: '11.5px' }}>{tr('Группы не настроены', 'No balancer groups configured')}</div>
          ) : (
            failoverGroups.slice(0, 4).map((g) => {
              const rtt = asNumber(g.current_rtt_ms ?? g.primary_rtt_ms, 0);
              const qRem = isExplicitFailover(g) ? asNumber(g.primary_quarantine_rem_s, 0) : 0;
              const fails = isExplicitFailover(g) ? asNumber(g.primary_failures, 0) : 0;
              const warn = isBackupWarn(g);
              return (
                <div key={asString(g.tag)} class="tachyon_diag-telemetry__failover-item">
                  <span>
                    <strong>{humanizeRouteTag(asString(g.tag), asString(g.display_name))}</strong>{' '}
                    <span class="ty-muted">→ {humanizeRouteTag(asString(g.current || g.primary), asString(g.current ? g.current_display_name : g.primary_display_name))}</span>
                  </span>
                  <span style={{ display: 'inline-flex', gap: '4px', flexWrap: 'wrap' }}>
                    <span class="badge badge-off">{rtt > 0 ? `${rtt} ms` : '—'}</span>
                    {qRem > 0 && <span class="badge badge-warn">{qRem}s</span>}
                    {fails > 0 && <span class="badge badge-off">F:{fails}</span>}
                    <span class={`badge ${warn ? 'badge-warn' : 'badge-ok'}`}>{warn ? tr('Резерв', 'Backup') : tr('OK', 'OK')}</span>
                  </span>
                </div>
              );
            })
          )}
        </div>

        <div class="tachyon_diag-telemetry__list">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '6px' }}>
            <span class="tachyon_diag-caption">Flight Recorder · {flightCount}</span>
            <button type="button" class="btn btn-sm" disabled={flightCount === 0} onClick={() => void handleClearFlight()}>
              {tr('Очистить', 'Clear')}
            </button>
          </div>
          {flightEntries.length === 0 ? (
            <div class="ty-muted" style={{ fontSize: '11.5px' }}>{tr('Журнал бортового самописца пуст', 'Flight recorder log is empty')}</div>
          ) : (
            flightEntries.slice(0, 8).map((fl, idx) => {
              const st = asString(fl.status, 'ok').toLowerCase();
              const isZero = st === 'zero_transfer';
              const isOk = ['ok', 'completed', 'closed', 'done', 'success', 'finished'].includes(st);
              const pill = isZero ? '0 B' : isOk ? 'OK' : 'ERR';
              const pillCls = isZero ? 'badge badge-warn' : isOk ? 'badge badge-ok' : 'badge badge-danger';
              const bytes = asNumber(fl.download, 0) + asNumber(fl.upload, 0);
              return (
                <div key={asString(fl.id, String(idx))} class="tachyon_diag-telemetry__flight-row">
                  <span class={pillCls} style={{ fontSize: '9.5px', padding: '1px 4px', justifyContent: 'center' }}>{pill}</span>
                  <span class="ty-muted">{asString(fl.network, 'tcp').toUpperCase()}</span>
                  <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={asString(fl.host || fl.destination)}>{asString(fl.host || fl.destination, '—')}</span>
                  <span class="ty-muted" style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{humanizeRouteTag(asString(fl.outbound, 'direct'), asString(fl.outbound_display_name))}</span>
                  <span class="ty-muted" style={{ whiteSpace: 'nowrap' }}>{asNumber(fl.duration_ms, 0)}ms · {prettyBytes(bytes)}</span>
                </div>
              );
            })
          )}
        </div>
      </article>
    </section>
  );
}
