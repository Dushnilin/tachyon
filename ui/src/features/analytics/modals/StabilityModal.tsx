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
  watchdog: ['Watchdog', 'tachyon'],
  telegram: ['Telegram-бот', 'tg_bot'],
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

function gradeLabel(grade: string): string {
  switch (grade.toLowerCase()) {
    case 'optimal': return tr('Оптимально', 'Optimal');
    case 'healthy': return tr('Штатно', 'Healthy');
    case 'degraded': return tr('Снижена', 'Degraded');
    case 'critical': return tr('Критично', 'Critical');
    default: return tr('Неизвестно', 'Unknown');
  }
}

function penaltyLabel(code: string): string {
  if (code === 'core_stopped') return tr('Ядро остановлено', 'Core stopped');
  if (code === 'nft_inactive') return tr('nftables не активны', 'nftables inactive');
  if (code === 'high_memory_pressure') return tr('Высокая нагрузка ОЗУ', 'High RAM load');
  return code;
}

function healthStatusLabel(status: string): string {
  const s = status.toLowerCase();
  if (s === 'healthy' || s === 'ok') return tr('Штатно', 'Healthy');
  if (s === 'degraded' || s === 'warn') return tr('Снижена', 'Degraded');
  if (s === 'unhealthy' || s === 'fail' || s === 'error') return tr('Сбой', 'Failed');
  if (s === 'suppressed_wan_down') return tr('Нет WAN', 'WAN down');
  return tr('Выключен', 'Disabled');
}

function healthModeLabel(mode: string): string {
  const m = mode.toLowerCase();
  if (m === 'off') return tr('Выкл', 'Off');
  if (m === 'diagnostic') return tr('Диагностика', 'Diagnostics');
  if (m === 'assist') return tr('Автопомощь', 'Assist');
  return mode;
}

function healthCauseLabel(cause: string): string {
  const c = cause.toLowerCase();
  if (!c || c === 'none') return tr('Нет', 'None');
  if (c === 'disabled') return tr('Выключен в настройках', 'Disabled');
  if (c === 'core_stopped') return tr('Ядро остановлено', 'Core stopped');
  if (c === 'wan_down') return tr('Нет WAN', 'WAN down');
  if (c === 'dns_failure') return tr('Сбой DNS', 'DNS fail');
  return cause;
}

function severityLabel(sev: string): string {
  if (sev === 'error') return tr('Ошибка', 'Error');
  if (sev === 'warn') return tr('Предупр.', 'Warn');
  return tr('Инфо', 'Info');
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
      const msg = extractErrorMessage(err, tr('Ошибка загрузки отчёта', 'Failed to load report'));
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
      const skipped = asNumber(res.skipped, 0);
      showToast(
        skipped > 0
          ? tr(
              `Проверено ${asNumber(res.total_probed, 0)}: онлайн ${asNumber(res.successful, 0)}, сбои ${asNumber(res.failed, 0)}, пропущено ${skipped}`,
              `Probed ${asNumber(res.total_probed, 0)}: ${asNumber(res.successful, 0)} online, ${asNumber(res.failed, 0)} failed, ${skipped} skipped`,
            )
          : tr(
              `Проверено ${asNumber(res.total_probed, 0)}: онлайн ${asNumber(res.successful, 0)}, сбои ${asNumber(res.failed, 0)}`,
              `Probed ${asNumber(res.total_probed, 0)}: ${asNumber(res.successful, 0)} online, ${asNumber(res.failed, 0)} failed`,
            ),
        'success',
      );
      await loadAll();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setProbingAll(false);
    }
  };

  const handleProbeOne = async (tag: string, name: string) => {
    setProbingTag(tag);
    try {
      const res = asRecord(await endpoints.diagnostics.serverProbe({ target: tag }));
      if (asString(res.status) === 'ok') {
        showToast(`${name}: ${asNumber(res.latency_ms, 0)} ${tr('мс', 'ms')}`, 'success');
      } else {
        showToast(`${name}: ${asString(res.error, tr('таймаут', 'timeout'))}`, 'error');
      }
      await loadAll();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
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
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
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
  const shMode = asString(sh.mode, 'off').toLowerCase();
  const shActive = shMode !== 'off';
  const apEnabled = asBool(ap.enabled, false);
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
  const unitMs = tr('мс', 'ms');

  return (
    <div class="ty-stab">
      {error && <div class="badge badge-danger ty-stab__err">{error}</div>}

      {loading && !report ? (
        <div class="ty-muted ty-stab__empty">
          {tr('Загрузка метрик стабильности…', 'Loading stability metrics…')}
        </div>
      ) : (
        <>
          <div class="ty-stab__hero">
            <div class="ty-stab__hero-main">
              <span class={`${gradeBadgeClass(grade)} ty-stab__grade`}>
                {score}% · {gradeLabel(grade)}
              </span>
              <div>
                <div class="ty-stab__hero-title">{tr('Индекс стабильности системы', 'System Stability Index')}</div>
                <div class="ty-muted ty-stab__sub">{tr('Аптайм роутера', 'Router uptime')}: {systemUptime}</div>
              </div>
            </div>
            <div class="ty-stab__kpis">
              <div class="ty-stab__kpi">
                <span class="ty-muted">{tr('Активный парк', 'Active fleet')}</span>
                <strong>{healthyServers} / {totalServers}</strong>
              </div>
              <div class="ty-stab__kpi">
                <span class="ty-muted">{tr('Средний отклик', 'Avg latency')}</span>
                <strong>{avgLatency > 0 ? `~${Math.round(avgLatency)} ${unitMs}` : '—'}</strong>
              </div>
              <div class="ty-stab__kpi">
                <span class="ty-muted">{tr('ОЗУ', 'RAM')}</span>
                <strong>{memUsedPct}%</strong>
              </div>
            </div>
          </div>

          <div class="modal-tabs" role="tablist">
            <button type="button" role="tab" aria-selected={tab === 'overview'} class={`modal-tab${tab === 'overview' ? ' active' : ''}`} onClick={() => setTab('overview')}>
              {tr('Службы и ресурсы', 'Services & Resources')}
            </button>
            <button type="button" role="tab" aria-selected={tab === 'fleet'} class={`modal-tab${tab === 'fleet' ? ' active' : ''}`} onClick={() => setTab('fleet')}>
              {tr('Парк серверов', 'Server Fleet')} ({totalServers})
            </button>
            <button type="button" role="tab" aria-selected={tab === 'incidents'} class={`modal-tab${tab === 'incidents' ? ' active' : ''}`} onClick={() => setTab('incidents')}>
              {tr('Инциденты', 'Incidents')} ({incidents.length})
            </button>
          </div>

          {tab === 'overview' && (
            <div class="ty-stab__body">
              {penalties.length > 0 ? (
                <div class="tachyon-health-card is-warn ty-stab__notice">
                  <b>{tr('Причины снижения индекса:', 'Stability penalties:')}</b>
                  <ul class="ty-stab__list">
                    {penalties.map((p) => <li key={p}>{penaltyLabel(p)}</li>)}
                  </ul>
                </div>
              ) : (
                <div class="tachyon-health-card is-ok ty-stab__ok">
                  <IconCheck size={14} />
                  <span>{tr('Все службы работают штатно. Критических сбоев и утечек памяти не зафиксировано.', 'All services healthy. No crashes or memory pressure detected.')}</span>
                </div>
              )}

              <div>
                <div class="tachyon_diag-caption ty-stab__cap">{tr('Управляемые службы', 'Managed Services')}</div>
                <div class="tbl-wrap">
                  <table class="ty-table ty-stab__tbl">
                    <thead>
                      <tr>
                        <th>{tr('Служба', 'Service')}</th>
                        <th>{tr('Состояние', 'State')}</th>
                        <th>PID</th>
                        <th class="ty-num-r">{tr('Аптайм', 'Uptime')}</th>
                        <th class="ty-num-r">{tr('ОЗУ', 'RAM')}</th>
                        <th class="ty-num-r">{tr('Дескрипторы', 'FDs')}</th>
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
                          const rawPid = asNumber(info.pid, 0);
                          const pidStr = pids.length > 0
                            ? pids.length <= 2 ? pids.join(', ') : `${pids.slice(0, 2).join(', ')} (+${pids.length - 2})`
                            : rawPid > 0 ? String(rawPid) : '—';
                          const rssKb = asNumber(memRssMap[name], 0);
                          const fdNum = asNumber(daemonFds[name], 0);
                          return (
                            <tr key={name}>
                              <td>
                                <strong>{title}</strong>
                                {subtitle && subtitle !== title && (
                                  <span class="ty-muted ty-stab__sub-id">{subtitle}</span>
                                )}
                              </td>
                              <td>
                                <span class={`badge ${isRunning ? 'badge-ok' : 'badge-off'}`}>
                                  {isRunning ? tr('Работает', 'Running') : tr('Остановлена', 'Stopped')}
                                </span>
                              </td>
                              <td class="mono">{pidStr}</td>
                              <td class="ty-num-r">{isRunning ? asString(info.pretty, '—') : '—'}</td>
                              <td class="ty-num-r ty-fw-600">{isRunning && rssKb > 0 ? prettyBytes(rssKb * 1024) : '—'}</td>
                              <td class="ty-num-r ty-muted">{isRunning && fdNum > 0 ? String(fdNum) : '—'}</td>
                            </tr>
                          );
                        })}
                    </tbody>
                  </table>
                </div>
              </div>

              <div class="ty-stab__grid">
                <div class="card ty-stab__card">
                  <div class="tachyon_diag-caption">{tr('Отказы и перезапуски', 'Failovers & Restarts')}</div>
                  <div class="ty-stab__kv"><span>{tr('Восстановлений Watchdog', 'Watchdog recoveries')}</span><strong>{asNumber(flaps.watchdog_restarts, 0)}</strong></div>
                  <div class="ty-stab__kv"><span>{tr('Сбоев ядра', 'Engine crashes')}</span><strong>{asNumber(flaps.engine_crashes, 0)}</strong></div>
                  <div class="ty-stab__kv"><span>{tr('Переключений DNS', 'DNS failovers')}</span><strong>{asNumber(flaps.dns_failovers, 0)}</strong></div>
                  <div class="ty-stab__kv"><span>{tr('Переподключений WAN', 'WAN flaps')}</span><strong>{asNumber(flaps.wan_flaps, 0)}</strong></div>
                  <div class="ty-stab__kv"><span>{tr('Откатов конфигурации', 'Config rollbacks')}</span><strong>{asNumber(flaps.config_rollbacks, 0)}</strong></div>
                </div>

                <div class="card ty-stab__card">
                  <div class="tachyon_diag-caption">{tr('Память и дескрипторы', 'Memory & Descriptors')}</div>
                  <div class="ty-stab__kv">
                    <span>{tr('Занято ОЗУ', 'RAM used')}</span>
                    <strong>{memUsedPct}% ({memTotalKb > 0 ? prettyBytes(memTotalKb * 1024) : '—'})</strong>
                  </div>
                  <div class="progress">
                    <div class={`progress-fill${memUsedPct > 85 ? ' danger' : memUsedPct > 65 ? ' warn' : ''}`} style={{ width: `${Math.max(2, memUsedPct)}%` }} />
                  </div>
                  <div class="ty-stab__kv">
                    <span>{tr('Доступно памяти', 'Available RAM')}</span>
                    <strong>{memAvailKb > 0 ? prettyBytes(memAvailKb * 1024) : '—'}</strong>
                  </div>
                  <div class="ty-stab__kv">
                    <span>{tr('Системные дескрипторы', 'System FDs')}</span>
                    <strong class="mono">{asString(fds.system_allocated, '—')} / {asString(fds.system_max, '—')}</strong>
                  </div>
                </div>
              </div>

              {/* @tachyon-full-only:start */}
              {(Object.keys(sh).length > 0 || Object.keys(ap).length > 0) && (
                <div class="card ty-stab__card">
                  <div class="ty-stab__kv">
                    <span class="tachyon_diag-caption">{tr('Мониторинг сервисов и адаптивные пробы', 'Service Health & Adaptive Probes')}</span>
                    <span class={`badge ${!shActive ? 'badge-off' : asString(sh.overall_status) === 'healthy' ? 'badge-ok' : asString(sh.overall_status) === 'unhealthy' ? 'badge-danger' : 'badge-warn'}`}>
                      {shActive ? `${healthStatusLabel(asString(sh.overall_status))} (${healthModeLabel(shMode)})` : tr('Выключен', 'Off')}
                    </span>
                  </div>
                  {!shActive && !apEnabled ? (
                    <div class="ty-muted ty-stab__sub">
                      {tr('Мониторинг сервисов и адаптивные пробы отключены (интервал 15 с).', 'Service health and adaptive probes are disabled (15s cadence).')}
                    </div>
                  ) : (
                    <>
                      <div class="ty-stab__kv">
                        <span class="ty-muted">{tr('Состояние', 'Status')}</span>
                        <strong>{healthCauseLabel(asString(sh.root_cause))}</strong>
                      </div>
                      <div class="ty-stab__kv">
                        <span class="ty-muted">{tr('Интервалы слоёв', 'Probe cadence')}</span>
                        <strong class="mono ty-stab__sub">
                          {apEnabled && Object.keys(apLayers).length > 0
                            ? `${tr('Крит.', 'Crit.')} ${asNumber(apLayers.critical_failover_interval_secs, 0)}${tr('с', 's')} · WAN+DNS ${asNumber(apLayers.wan_dns_interval_secs, 0)}${tr('с', 's')} · ${tr('Диагн.', 'Diag.')} ${asNumber(apLayers.diagnostic_interval_secs, 0)}${tr('с', 's')}`
                            : tr('Фиксированный (15 с)', 'Fixed (15s)')}
                        </strong>
                      </div>
                      <div class="ty-stab__kv">
                        <span class="ty-muted">{tr('Выполнено / Пропущено / Восстановлений', 'Executed / Skipped / Restores')}</span>
                        <strong>{asNumber(ap.probes_executed, 0)} / {asNumber(ap.probes_skipped, 0)} / {asNumber(ap.priority_restores, 0)}</strong>
                      </div>
                      {shSections.map((sec, idx) => (
                        <div key={asString(sec.section_id, String(idx))} class="ty-stab__kv ty-stab__sep">
                          <span class="ty-muted">
                            {asString(sec.section_label || sec.section_id)} ({asString(sec.selected_leaf || sec.selector_tag, '—')})
                          </span>
                          <strong>
                            {healthStatusLabel(asString(sec.status))} · {healthCauseLabel(asString(sec.cause))}
                          </strong>
                        </div>
                      ))}
                    </>
                  )}
                </div>
              )}
              {/* @tachyon-full-only:end */}
            </div>
          )}

          {tab === 'fleet' && (
            <div class="ty-stab__body">
              <div class="ty-stab__bar">
                <span class="ty-muted ty-stab__sub">
                  {tr('Активных', 'Active')}: {totalServers} · {tr('Онлайн', 'Online')}: {healthyServers} · {tr('Без замера', 'Untested')}: {untestedServers} · {tr('Сбои', 'Failed')}: {degradedServers}
                </span>
                <div class="ty-row">
                  <button type="button" class="btn btn-primary btn-sm" disabled={probingAll} onClick={() => void handleProbeAll()}>
                    {probingAll ? tr('Опрос…', 'Probing…') : tr('Опросить все', 'Probe All')}
                  </button>
                  <button type="button" class="btn btn-sm" onClick={() => void handleResetStats()}>
                    {tr('Сбросить статистику', 'Reset Stats')}
                  </button>
                </div>
              </div>

              <div class="ty-table-scroll">
                <table class="ty-table ty-stab__tbl">
                  <thead>
                    <tr>
                      <th>#</th>
                      <th>{tr('Сервер', 'Server')}</th>
                      <th>{tr('Секция', 'Section')}</th>
                      <th>{tr('Тип', 'Type')}</th>
                      <th class="ty-num-r">{tr('Задержка', 'Latency')}</th>
                      <th class="ty-num-r">{tr('Джиттер', 'Jitter')}</th>
                      <th class="ty-num-r">{tr('Успех', 'Success')}</th>
                      <th>{tr('Действие', 'Action')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {servers.length === 0 ? (
                      <tr>
                        <td colSpan={8} class="ty-muted ty-stab__empty">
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
                            <td class="mono">{name}</td>
                            <td class="ty-muted">{asString(srv.section, '—')}</td>
                            <td><span class="badge badge-proto">{asString(srv.type, '—')}</span></td>
                            <td class="ty-num-r ty-fw-600" style={{ color: latencyColor(ms) }}>
                              {ms > 0 ? `${ms} ${unitMs}` : '—'}
                            </td>
                            <td class="ty-num-r">{jitter > 0 ? `±${jitter} ${unitMs}` : `0 ${unitMs}`}</td>
                            <td class="ty-num-r">{asNumber(srv.success_rate, 0)}%</td>
                            <td>
                              <button
                                type="button"
                                class="btn btn-sm"
                                disabled={probingAll || probingTag === tag}
                                onClick={() => void handleProbeOne(tag, name)}
                              >
                                {probingTag === tag ? '…' : tr('Проба', 'Probe')}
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
              <div class="tachyon-health-card is-ok ty-stab__ok">
                <IconCheck size={15} />
                <strong>{tr('Критических инцидентов и сбоев в журнале не зафиксировано.', 'No critical incidents recorded in the journal.')}</strong>
              </div>
            ) : (
              <div class="ty-table-scroll">
                <table class="ty-table ty-stab__tbl">
                  <thead>
                    <tr>
                      <th>{tr('Время', 'Time')}</th>
                      <th>{tr('Важность', 'Severity')}</th>
                      <th>{tr('Подсистема', 'Subsystem')}</th>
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
                          <td class="mono ty-nowrap">{tsLabel}</td>
                          <td><span class={badgeCls}>{severityLabel(sev)}</span></td>
                          <td class="ty-fw-600">{asString(inc.subsystem ?? inc.source, '—')}</td>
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
          <span>{tr('Обновить отчёт', 'Refresh Report')}</span>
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
