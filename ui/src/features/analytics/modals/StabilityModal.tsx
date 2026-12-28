import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconCheck, IconRefresh } from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { appStore } from '../../../store/appStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import {
  asArray,
  asBool,
  asNumber,
  asRecord,
  asString,
  extractErrorMessage,
  isEntwarePlatform,
  prettyBytes,
} from '../helpers';

type StabilityTab = 'overview' | 'fleet' | 'incidents';

const DAEMON_LABELS: Record<string, [string, string]> = {
  'tachyon-core': ['Tachyon Core', 'tachyon-core'],
  tachyon: ['Tachyon', 'tachyon daemon'],
  watchdog: ['Watchdog', 'tachyon_watchdog'],
  telegram: ['Telegram Bot', 'tg_bot'],
  fptn: ['FPTN', 'fptn'],
  tailscale: ['Tailscale', 'tailscaled'],
  dnsmasq: ['Dnsmasq', 'dnsmasq'],
};

function gradeBadgeClass(grade: string): string {
  if (grade === 'optimal' || grade === 'healthy') return 'badge badge-ok';
  if (grade === 'degraded') return 'badge badge-warn';
  if (grade === 'critical') return 'badge badge-danger';
  return 'badge badge-off';
}

function latencyColor(ms: number): string {
  if (ms <= 0) return 'var(--text3)';
  if (ms < 180) return 'var(--success)';
  if (ms < 350) return 'var(--warn)';
  return 'var(--danger)';
}

function StabilityModalContent({ modalId }: { modalId: string }) {
  const [tab, setTab] = useState<StabilityTab>('overview');
  const [report, setReport] = useState<JsonRecord | null>(null);
  const [stats, setStats] = useState<JsonRecord | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [probingAll, setProbingAll] = useState(false);
  const [probingTag, setProbingTag] = useState<string | null>(null);

  const loadAll = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const [repRes, statsRes] = await Promise.allSettled([
        endpoints.diagnostics.stabilityReport(),
        endpoints.diagnostics.serverStats(),
      ]);
      if (repRes.status === 'fulfilled') setReport(asRecord(repRes.value));
      else throw repRes.reason;
      if (statsRes.status === 'fulfilled') setStats(asRecord(statsRes.value));
    } catch (err) {
      const msg = extractErrorMessage(err, tr('Не удалось загрузить отчёт стабильности', 'Failed to load stability report'));
      setError(msg);
      showToast(msg, 'error');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  const handleProbeAll = async () => {
    setProbingAll(true);
    try {
      const res = asRecord(await endpoints.diagnostics.serverProbeAll());
      showToast(
        tr(
          `Проверено ${asNumber(res.total_probed, 0)}: онлайн ${asNumber(res.successful, 0)}, сбои ${asNumber(res.failed, 0)}`,
          `Probed ${asNumber(res.total_probed, 0)}: ${asNumber(res.successful, 0)} online, ${asNumber(res.failed, 0)} failed`,
        ),
        'success',
      );
      await loadAll();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка опроса серверов', 'Server probe failed')), 'error');
    } finally {
      setProbingAll(false);
    }
  };

  const handleProbeOne = async (tag: string, name: string) => {
    setProbingTag(tag);
    try {
      const res = asRecord(await endpoints.diagnostics.serverProbe({ target: tag }));
      if (asString(res.status) === 'ok') {
        showToast(`${name}: ${asNumber(res.latency_ms, 0)} ms`, 'success');
      } else {
        showToast(`${name}: ${asString(res.error, 'timeout')}`, 'error');
      }
      await loadAll();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка проверки узла', 'Node probe failed')), 'error');
    } finally {
      setProbingTag(null);
    }
  };

  const handleResetStats = async () => {
    try {
      await endpoints.diagnostics.resetServerStats();
      showToast(tr('Статистика серверов сброшена', 'Server stats reset'), 'success');
      await loadAll();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка сброса статистики', 'Failed to reset stats')), 'error');
    }
  };

  const health = asRecord(report?.health);
  const score = asNumber(health.score, 100);
  const grade = asString(health.grade, 'optimal');
  const penalties = asArray(health.penalties).map((p) => asString(p)).filter(Boolean);
  const uptimes = asRecord(report?.uptimes);
  const systemUptime = asString(asRecord(uptimes.system).pretty, '—');
  const daemons = asRecord(uptimes.daemons);
  const flaps = asRecord(report?.restarts_and_flaps);
  const resources = asRecord(report?.resources);
  const mem = asRecord(resources.memory);
  const memRssMap = asRecord(mem.daemons_rss_kb);
  const fds = asRecord(resources.file_descriptors);
  const daemonFds = asRecord(fds.daemons);
  const fleet = asRecord(report?.server_fleet);
  const sh = asRecord(report?.service_health);
  const ap = asRecord(report?.adaptive_probes);
  const isEntware = isEntwarePlatform(appStore.getState().bootstrap?.platform);
  const shSections = asArray(sh.sections).map(asRecord).slice(0, 6);
  const apLayers = asRecord(ap.layers);
  const servers = asArray(stats?.servers).map(asRecord);
  const totalServers = asNumber(stats?.total_servers ?? fleet.total_servers, servers.length);
  const healthyServers = asNumber(stats?.healthy_count ?? fleet.healthy_count, 0);
  const untestedServers = asNumber(stats?.untested_count, Math.max(0, totalServers - healthyServers));
  const degradedServers = asNumber(stats?.unhealthy_count, 0);
  const avgLatency = asNumber(stats?.avg_latency_ms ?? fleet.avg_latency_ms, 0);
  const incidents = asArray(report?.recent_incidents).map(asRecord);
  const memUsedPct = Math.min(100, Math.max(0, asNumber(mem.used_pct, 0)));
  const memTotalKb = asNumber(mem.total_kb, 0);
  const memAvailKb = asNumber(mem.available_kb, 0);

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {loading && !report ? (
        <div class="ty-muted" style={{ padding: '28px', textAlign: 'center', fontSize: '13px' }}>
          {tr('Загрузка метрик стабильности...', 'Loading stability metrics...')}
        </div>
      ) : (
        <>
          <div class="tachyon-health-card" style={{ flexWrap: 'wrap', fontVariantNumeric: 'tabular-nums' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: '10px' }}>
              <span class={gradeBadgeClass(grade)} style={{ fontSize: '13px', padding: '5px 10px' }}>
                {score}% {grade.toUpperCase()}
              </span>
              <div>
                <div style={{ fontWeight: 600, fontSize: '13.5px' }}>
                  {tr('Индекс стабильности системы', 'System Stability Index')}
                </div>
                <div class="ty-muted" style={{ fontSize: '12px' }}>
                  {tr('Аптайм системы', 'System uptime')}: {systemUptime}
                </div>
              </div>
            </div>
            <div style={{ textAlign: 'right' }}>
              <div style={{ fontWeight: 600, fontSize: '13px' }}>
                {healthyServers} / {totalServers} {tr('узлов OK', 'Nodes OK')}
              </div>
              <div class="ty-muted" style={{ fontSize: '11.5px' }}>
                {avgLatency > 0
                  ? `${tr('Средняя задержка', 'Fleet latency')}: ~${Math.round(avgLatency)} ms`
                  : tr('Парк не тестировался', 'Untested fleet')}
              </div>
            </div>
          </div>

          <div class="modal-tabs" role="tablist">
            <button type="button" role="tab" aria-selected={tab === 'overview'} class={`modal-tab${tab === 'overview' ? ' active' : ''}`} onClick={() => setTab('overview')}>
              {tr('Системное здоровье и демоны', 'System Health & Daemons')}
            </button>
            <button type="button" role="tab" aria-selected={tab === 'fleet'} class={`modal-tab${tab === 'fleet' ? ' active' : ''}`} onClick={() => setTab('fleet')}>
              {tr('Парк серверов и рейтинг', 'Server Fleet & Ranking')} ({totalServers})
            </button>
            <button type="button" role="tab" aria-selected={tab === 'incidents'} class={`modal-tab${tab === 'incidents' ? ' active' : ''}`} onClick={() => setTab('incidents')}>
              {tr('Инциденты и таймлайн', 'Incidents & Timeline')} ({incidents.length})
            </button>
          </div>

          {tab === 'overview' && (
            <div class="ty-stack" style={{ gap: '12px' }}>
              {penalties.length > 0 ? (
                <div class="tachyon-health-card is-warn" style={{ flexDirection: 'column', alignItems: 'flex-start' }}>
                  <b style={{ fontSize: '12px' }}>{tr('Обнаружены штрафы стабильности:', 'Stability penalties detected:')}</b>
                  <ul style={{ margin: '4px 0 0 18px', padding: 0, fontSize: '12px' }}>
                    {penalties.map((p) => <li key={p}>{p}</li>)}
                  </ul>
                </div>
              ) : (
                <div class="tachyon-health-card is-ok" style={{ justifyContent: 'flex-start', gap: '8px', fontSize: '12px' }}>
                  <IconCheck size={14} />
                  <span>{tr('Все системные инварианты соблюдены. Сбои и утечки памяти не зафиксированы.', 'All system invariants satisfied. No flaps or crashes detected.')}</span>
                </div>
              )}

              <div>
                <div class="tachyon_diag-caption" style={{ marginBottom: '6px' }}>
                  {tr('Статус управляемых демонов', 'Managed Daemons Status')}
                </div>
                <div class="tbl-wrap">
                  <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
                    <thead>
                      <tr>
                        <th>{tr('Служба', 'Service')}</th>
                        <th>{tr('Состояние', 'State')}</th>
                        <th>PID</th>
                        <th style={{ textAlign: 'right' }}>{tr('Аптайм', 'Uptime')}</th>
                        <th style={{ textAlign: 'right' }}>RAM</th>
                        <th style={{ textAlign: 'right' }}>FDs</th>
                      </tr>
                    </thead>
                    <tbody>
                      {Object.keys(daemons)
                        .filter((name) => !(isEntware && name === 'dnsmasq'))
                        .map((name) => {
                        const info = asRecord(daemons[name]);
                        const isRunning = asBool(info.running, false);
                        const [title, subtitle] = DAEMON_LABELS[name] ?? [name, ''];
                        const pids = asArray(info.pids).map((v) => asString(v)).filter(Boolean);
                        const pidStr = pids.length > 0
                          ? pids.length <= 2 ? pids.join(', ') : `${pids.slice(0, 2).join(', ')} (+${pids.length - 2})`
                          : asString(info.pid, '—');
                        const rssKb = asNumber(memRssMap[name], 0);
                        const fdVal = daemonFds[name];
                        return (
                          <tr key={name}>
                            <td>
                              <strong>{title}</strong>
                              {subtitle && subtitle !== title && (
                                <span class="ty-muted" style={{ marginLeft: '6px', fontSize: '11px', fontFamily: 'var(--mono)' }}>{subtitle}</span>
                              )}
                            </td>
                            <td>
                              <span class={`badge ${isRunning ? 'badge-ok' : 'badge-off'}`}>
                                {isRunning ? tr('Работает', 'Running') : tr('Остановлена', 'Stopped')}
                              </span>
                            </td>
                            <td style={{ fontFamily: 'var(--mono)' }}>{pidStr}</td>
                            <td style={{ textAlign: 'right' }}>{isRunning ? asString(info.pretty, '0s') : '—'}</td>
                            <td style={{ textAlign: 'right', fontWeight: 600 }}>{rssKb > 0 ? prettyBytes(rssKb * 1024) : '—'}</td>
                            <td style={{ textAlign: 'right' }} class="ty-muted">{fdVal !== undefined ? String(fdVal) : '—'}</td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
              </div>

              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(230px, 1fr))', gap: '10px', fontVariantNumeric: 'tabular-nums' }}>
                <div class="card ty-stack" style={{ gap: '5px', fontSize: '12px' }}>
                  <div class="tachyon_diag-caption">{tr('Отказы и перезапуски', 'Failovers & Restarts')}</div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}><span>{tr('Восстановлений Watchdog:', 'Watchdog recoveries:')}</span><strong>{asNumber(flaps.watchdog_restarts, 0)}</strong></div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}><span>{tr('Сбоев ядра:', 'Engine crashes:')}</span><strong>{asNumber(flaps.engine_crashes, 0)}</strong></div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}><span>{tr('Переключений DNS:', 'DNS failovers:')}</span><strong>{asNumber(flaps.dns_failovers, 0)}</strong></div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}><span>{tr('Переподключений WAN:', 'WAN flaps:')}</span><strong>{asNumber(flaps.wan_flaps, 0)}</strong></div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}><span>{tr('Откатов конфигурации:', 'Config rollbacks:')}</span><strong>{asNumber(flaps.config_rollbacks, 0)}</strong></div>
                </div>

                <div class="card ty-stack" style={{ gap: '6px', fontSize: '12px' }}>
                  <div class="tachyon_diag-caption">{tr('RAM и дескрипторы', 'RAM & Resource Pressure')}</div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                    <span>{tr('Использование RAM:', 'RAM usage:')}</span>
                    <strong>{memUsedPct}% ({memTotalKb > 0 ? prettyBytes(memTotalKb * 1024) : '—'})</strong>
                  </div>
                  <div class="progress">
                    <div class={`progress-fill${memUsedPct > 85 ? ' danger' : memUsedPct > 65 ? ' warn' : ''}`} style={{ width: `${Math.max(2, memUsedPct)}%` }} />
                  </div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                    <span>{tr('Свободно памяти:', 'Available memory:')}</span>
                    <strong>{memAvailKb > 0 ? prettyBytes(memAvailKb * 1024) : '—'}</strong>
                  </div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                    <span>{tr('Файловые дескрипторы:', 'System FDs:')}</span>
                    <strong style={{ fontFamily: 'var(--mono)' }}>{asString(fds.system_allocated, '—')} / {asString(fds.system_max, '—')}</strong>
                  </div>
                </div>
              </div>

              {/* @tachyon-full-only:start */}
              {(Object.keys(sh).length > 0 || Object.keys(ap).length > 0) && (
                <div class="card ty-stack" style={{ gap: '5px', fontSize: '12px' }}>
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
                    <span class="tachyon_diag-caption">{tr('Здоровье сервисов и адаптивные пробы', 'Service Health & Adaptive Probes')}</span>
                    <span class={`badge ${asString(sh.overall_status) === 'healthy' ? 'badge-ok' : asString(sh.overall_status) === 'unhealthy' ? 'badge-danger' : 'badge-warn'}`}>
                      {asString(sh.overall_status, 'unknown').toUpperCase()} ({asString(sh.mode, 'off')})
                    </span>
                  </div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                    <span class="ty-muted">{tr('Причина:', 'Root cause:')}</span>
                    <strong>{asString(sh.root_cause, '—')}</strong>
                  </div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                    <span class="ty-muted">{tr('Интервалы слоёв:', 'Probe layers:')}</span>
                    <strong class="mono" style={{ fontSize: '11px' }}>
                      {Object.keys(apLayers).length > 0
                        ? `Critical ${asNumber(apLayers.critical_failover_interval_secs, 0)}s / WAN+DNS ${asNumber(apLayers.wan_dns_interval_secs, 0)}s / Diag ${asNumber(apLayers.diagnostic_interval_secs, 0)}s`
                        : asBool(ap.enabled, false)
                          ? `${asNumber(ap.current_interval_secs, 0)}s (${asString(ap.last_plan_reason, 'active')})`
                          : tr('Выкл (фикс. 15с)', 'Off (15s fixed)')}
                    </strong>
                  </div>
                  <div style={{ display: 'flex', justifyContent: 'space-between' }}>
                    <span class="ty-muted">{tr('Выполнено / Пропущено / Восстановлений:', 'Executed / Skipped / Restores:')}</span>
                    <strong>{asNumber(ap.probes_executed, 0)} / {asNumber(ap.probes_skipped, 0)} / {asNumber(ap.priority_restores, 0)}</strong>
                  </div>
                  {shSections.map((sec, idx) => (
                    <div key={asString(sec.section_id, String(idx))} style={{ display: 'flex', justifyContent: 'space-between', gap: '8px', borderTop: '1px solid var(--border)', paddingTop: '3px' }}>
                      <span class="ty-muted">
                        {asString(sec.section_label || sec.section_id)} ({asString(sec.selected_leaf || sec.selector_tag, '—')})
                      </span>
                      <strong>
                        {asString(sec.status, 'unknown').toUpperCase()} • {asString(sec.cause, '—')}
                      </strong>
                    </div>
                  ))}
                </div>
              )}
              {/* @tachyon-full-only:end */}
            </div>
          )}

          {tab === 'fleet' && (
            <div class="ty-stack" style={{ gap: '10px' }}>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
                <span class="ty-muted" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
                  {tr('Всего', 'Total')}: {totalServers} · {tr('Здоровых', 'Healthy')}: {healthyServers} · {tr('Не проверялось', 'Untested')}: {untestedServers} · {tr('Деградация', 'Degraded')}: {degradedServers}
                </span>
                <div style={{ display: 'flex', gap: '6px' }}>
                  <button type="button" class="btn btn-primary btn-sm" disabled={probingAll} onClick={() => void handleProbeAll()}>
                    {probingAll ? tr('Опрос...', 'Probing...') : tr('Опросить все', 'Probe All')}
                  </button>
                  <button type="button" class="btn btn-sm" onClick={() => void handleResetStats()}>
                    {tr('Сбросить статистику', 'Reset Stats')}
                  </button>
                </div>
              </div>

              <div class="ty-table-scroll">
                <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
                  <thead>
                    <tr>
                      <th>#</th>
                      <th>{tr('Сервер', 'Server Name')}</th>
                      <th>{tr('Секция', 'Section')}</th>
                      <th>{tr('Тип', 'Type')}</th>
                      <th style={{ textAlign: 'right' }}>{tr('Задержка', 'Latency')}</th>
                      <th style={{ textAlign: 'right' }}>{tr('Джиттер', 'Jitter')}</th>
                      <th style={{ textAlign: 'right' }}>{tr('Успех', 'Success')}</th>
                      <th>{tr('Действие', 'Action')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {servers.length === 0 ? (
                      <tr>
                        <td colSpan={8} style={{ textAlign: 'center', padding: '18px' }} class="ty-muted">
                          {tr('Данные о серверах отсутствуют. Нажмите «Опросить все».', 'No tested servers yet. Click "Probe All".')}
                        </td>
                      </tr>
                    ) : (
                      servers.map((srv, idx) => {
                        const tag = asString(srv.tag);
                        const name = asString(srv.name, tag);
                        const ms = asNumber(srv.last_latency ?? srv.avg_latency, 0);
                        const jitter = asNumber(srv.jitter, 0);
                        return (
                          <tr key={tag || String(idx)}>
                            <td><strong>#{idx + 1}</strong></td>
                            <td style={{ fontFamily: 'var(--mono)' }}>{name}</td>
                            <td class="ty-muted">{asString(srv.section, '—')}</td>
                            <td><span class="badge badge-proto">{asString(srv.type, '—')}</span></td>
                            <td style={{ textAlign: 'right', fontWeight: 600, color: latencyColor(ms) }}>
                              {ms > 0 ? `${ms} ms` : '—'}
                            </td>
                            <td style={{ textAlign: 'right' }}>{jitter > 0 ? `±${jitter} ms` : '0 ms'}</td>
                            <td style={{ textAlign: 'right' }}>{asNumber(srv.success_rate, 0)}%</td>
                            <td>
                              <button
                                type="button"
                                class="btn btn-sm"
                                disabled={probingAll || probingTag === tag}
                                onClick={() => void handleProbeOne(tag, name)}
                              >
                                {probingTag === tag ? '...' : tr('Проба', 'Probe')}
                              </button>
                            </td>
                          </tr>
                        );
                      })
                    )}
                  </tbody>
                </table>
              </div>
            </div>
          )}

          {tab === 'incidents' && (
            incidents.length === 0 ? (
              <div class="tachyon-health-card is-ok" style={{ justifyContent: 'center', gap: '8px', padding: '18px' }}>
                <IconCheck size={16} />
                <div>
                  <strong style={{ fontSize: '13px' }}>{tr('Критических инцидентов и сбоев в журнале не зафиксировано.', 'No critical incidents recorded in the journal.')}</strong>
                </div>
              </div>
            ) : (
              <div class="ty-table-scroll">
                <table class="ty-table" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
                  <thead>
                    <tr>
                      <th>{tr('Время', 'Time')}</th>
                      <th>{tr('Важность', 'Severity')}</th>
                      <th>{tr('Источник', 'Source')}</th>
                      <th>{tr('Сообщение', 'Message')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {incidents.map((inc, idx) => {
                      const rawTs = asNumber(inc.ts ?? inc.time, 0);
                      const tsLabel = rawTs > 0 ? new Date(rawTs > 1e12 ? rawTs : rawTs * 1000).toLocaleTimeString() : '—';
                      const sev = asString(inc.severity, 'info').toLowerCase();
                      const badgeCls = sev === 'error' ? 'badge badge-danger' : sev === 'warn' ? 'badge badge-warn' : 'badge badge-proto';
                      return (
                        <tr key={`${rawTs}-${idx}`}>
                          <td style={{ fontFamily: 'var(--mono)', whiteSpace: 'nowrap' }}>{tsLabel}</td>
                          <td><span class={badgeCls}>{sev.toUpperCase()}</span></td>
                          <td style={{ fontWeight: 500 }}>{asString(inc.subsystem ?? inc.source, '—')}</td>
                          <td>{asString(inc.message || inc.title, '—')}</td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )
          )}
        </>
      )}

      <ModalActions>
        <button type="button" class="btn" disabled={loading} onClick={() => void loadAll()}>
          <IconRefresh size={13} />
          {tr('Обновить отчёт', 'Refresh Report')}
        </button>
        <button type="button" class="btn btn-primary" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openStabilityModal(): void {
  const modalId = 'diag-stability';
  openModal({
    id: modalId,
    title: tr('Отчёт стабильности и парк серверов', 'Stability & Fleet Report'),
    size: 'xl',
    content: <StabilityModalContent modalId={modalId} />,
  });
}
