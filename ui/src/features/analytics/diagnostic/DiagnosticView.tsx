import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconCheck, IconCopy, IconServer } from '../../../components/Icons';
import { tr } from '../../../i18n';
import type { ScreenProps } from '../../../shell/screenRegistry';
import { useAppSelector } from '../../../store/appStore';
import { showToast } from '../../../store/toastStore';
import '../../../styles/analytics.css';
import { asArray, asBool, asNumber, asRecord, asString, copyText, formatUptime, prettyBytes } from '../helpers';
import { CoreTelemetryWorkbench } from './CoreTelemetryWorkbench';
import { HealthChecksPanel } from './HealthChecksPanel';
import {
  openDnsBenchmarkModal,
  openLeakCheckModal,
  openMtuScanModal,
  openSpeedtestModal,
  openStabilityModal,
  openTlsProbeModal,
} from './NetworkModals';
import { OperationsDock } from './OperationsDock';
import {
  openAddressesModal,
  openCoreConfigModal,
  openDoctorReportModal,
  openGlobalCheckModal,
  openPrometheusMetricsModal,
  openRouteExplainModal,
  openServiceCheckModal,
  openSupportBundleModal,
  openSupportModal,
  openViewLogsModal,
} from './RoutingModals';
/* @tachyon-full-only:start */
import { openAiChatModal, openAiDoctorModal } from './AiDoctorModal';
import { openStrategyFuzzerModal } from './StrategyFuzzerModal';
/* @tachyon-full-only:end */

interface SysInfoRow {
  key: string;
  value: string;
  subvalue?: string;
  progressPct?: number;
  progressTone?: 'accent' | 'warn' | 'danger';
  tag?: { label: string; kind: 'neutral' | 'warning' | 'success' };
}

export default function DiagnosticView(_props: ScreenProps) {
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const status = useAppSelector((s) => s.status);
  const edition = useAppSelector((s) => s.edition);
  const [liveRss, setLiveRss] = useState(0);
  const [copied, setCopied] = useState(false);
  const [stability, setStability] = useState<JsonRecord | null>(null);

  useEffect(() => {
    let active = true;
    void endpoints.diagnostics
      .stabilityReport()
      .then((res) => {
        if (active) setStability(asRecord(res));
      })
      .catch(() => {
        // Optional enrichment for daemon PID/RAM/autostart rows.
      });
    return () => {
      active = false;
    };
  }, []);

  const handleMemoryUpdated = useCallback((rssBytes: number) => {
    setLiveRss(rssBytes);
  }, []);

  const system = asRecord(bootstrap?.system);
  const platform = asRecord(bootstrap?.platform);
  const model = asString(system.router_model ?? platform.model, 'Router');
  const osRelease = asString(system.openwrt_release ?? platform.os, 'OpenWrt');
  const arch = asString(system.arch ?? platform.arch, '—');
  const fw = asString(system.firewall_backend ?? platform.firewall_backend, 'nftables');
  const coreRunning = Boolean(status?.running ?? status?.core_running);
  const coreVersion = asString(status?.version ?? bootstrap?.version, '—');
  const tachyonVersion = asString(system.tachyon_version ?? bootstrap?.version, '—');
  const tachyonShaRaw = asString(system.tachyon_commit_sha, '');
  const tachyonShortSha = tachyonShaRaw.length >= 7 ? tachyonShaRaw.slice(0, 7) : tachyonShaRaw;
  const tachyonVersionDisplay = tachyonShortSha
    ? `${tachyonVersion} (${tachyonShortSha})`
    : tachyonVersion;
  const uptime = asNumber(status?.uptime, 0);
  const autostart = asBool(system.autostart_enabled ?? status?.autostart_enabled, true);

  const daemons = asRecord(asRecord(stability?.uptimes).daemons);
  const memObj = asRecord(asRecord(stability?.resources).memory);
  const memRssKb = asRecord(memObj.daemons_rss_kb);
  const tachyonDaemon = asRecord(daemons.tachyon);
  const watchdogDaemon = asRecord(daemons.watchdog);
  const coreDaemon = asRecord(daemons['tachyon-core']);
  const coreFeatures = asArray(system.core_features).map((f) => asString(f)).filter(Boolean);

  const sysMemTotal = asNumber(system.mem_total_bytes, 0) || asNumber(memObj.total_kb, 0) * 1024;
  const sysMemUsed = asNumber(system.mem_used_bytes, 0) || asNumber(memObj.used_kb, 0) * 1024;
  const ramPct = sysMemTotal > 0 ? Math.min(100, Math.round((sysMemUsed / sysMemTotal) * 100)) : 0;

  const flashTotal = asNumber(system.flash_total_bytes, 0);
  const flashUsed = asNumber(system.flash_used_bytes, 0);
  const flashPct = flashTotal > 0 ? Math.min(100, Math.round((flashUsed / flashTotal) * 100)) : 0;

  const swapTotal =
    asNumber(system.zram_total_bytes ?? system.swap_total_bytes, 0) ||
    asNumber(memObj.swap_total_kb, 0) * 1024;
  const swapUsed =
    asNumber(system.zram_used_bytes ?? system.swap_used_bytes, 0) ||
    asNumber(memObj.swap_used_kb, 0) * 1024;
  const hostUptime = asNumber(system.host_uptime_secs, 0) || uptime;
  const loadAvg = asString(system.load_avg, '—');

  const tachyonRunning = asBool(tachyonDaemon.running, coreRunning);
  const rows: SysInfoRow[] = [
    {
      key: 'Tachyon',
      value: tachyonVersionDisplay,
      subvalue: [
        asNumber(tachyonDaemon.pid, 0) > 0 ? `PID ${asNumber(tachyonDaemon.pid, 0)}` : '',
        asNumber(memRssKb.tachyon, 0) > 0 ? prettyBytes(asNumber(memRssKb.tachyon, 0) * 1024) : '',
        asString(tachyonDaemon.pretty) || (uptime > 0 ? formatUptime(uptime) : ''),
        autostart ? tr('автозапуск', 'autostart') : tr('ручной', 'manual'),
      ].filter(Boolean).join(' · ') || undefined,
      tag: { label: tachyonRunning ? 'active' : 'stopped', kind: tachyonRunning ? 'success' : 'warning' },
    },
    {
      key: 'Watchdog',
      value: asBool(watchdogDaemon.running, false) ? tr('Активен', 'Active') : tr('Остановлен', 'Inactive'),
      subvalue: asNumber(watchdogDaemon.pid, 0) > 0
        ? `PID ${asNumber(watchdogDaemon.pid, 0)} · ${asString(watchdogDaemon.pretty, '0s')}`
        : undefined,
      tag: { label: asBool(watchdogDaemon.running, false) ? 'OK' : 'OFF', kind: asBool(watchdogDaemon.running, false) ? 'success' : 'neutral' },
    },
    {
      key: 'Tachyon Core',
      value: `${coreVersion} (${edition})`,
      subvalue: [
        liveRss > 0 ? `RSS ${prettyBytes(liveRss)}` : asNumber(memRssKb['tachyon-core'], 0) > 0 ? `RSS ${prettyBytes(asNumber(memRssKb['tachyon-core'], 0) * 1024)}` : '',
        asNumber(coreDaemon.pid, 0) > 0 ? `PID ${asNumber(coreDaemon.pid, 0)}` : '',
        coreFeatures.length > 0 ? coreFeatures.join(', ') : '',
      ].filter(Boolean).join(' · ') || undefined,
      tag: { label: coreRunning ? tr('Работает', 'Running') : tr('Остановлено', 'Stopped'), kind: coreRunning ? 'success' : 'warning' },
    },
    {
      key: tr('Узел / ОС / Арх.', 'Router / OS / Arch'),
      value: model,
      subvalue: `${osRelease} · ${arch} · ${fw}`,
    },
    {
      key: 'RAM',
      value: sysMemTotal > 0 ? `${prettyBytes(sysMemUsed)} / ${prettyBytes(sysMemTotal)} (${ramPct}%)` : '—',
      progressPct: sysMemTotal > 0 ? ramPct : undefined,
      progressTone: ramPct > 85 ? 'danger' : ramPct > 65 ? 'warn' : 'accent',
    },
    {
      key: 'Flash',
      value: flashTotal > 0 ? `${prettyBytes(flashUsed)} / ${prettyBytes(flashTotal)} (${flashPct}%)` : '—',
      progressPct: flashTotal > 0 ? flashPct : undefined,
      progressTone: flashPct > 85 ? 'danger' : flashPct > 70 ? 'warn' : 'accent',
    },
    {
      key: tr('Нагрузка и аптайм', 'Load & Uptime'),
      value: loadAvg,
      subvalue: hostUptime > 0 ? `${tr('Аптайм', 'Uptime')}: ${formatUptime(hostUptime)}` : undefined,
    },
    {
      key: 'Swap / zram',
      value: swapTotal > 0 ? `${prettyBytes(swapUsed)} / ${prettyBytes(swapTotal)}` : tr('Отключён', 'Disabled'),
    },
  ];

  const handleCopySysInfo = async () => {
    const report = rows
      .map((r) => `${r.key}: ${r.value}${r.tag ? ` [${r.tag.label}]` : ''}${r.subvalue ? ` (${r.subvalue})` : ''}`)
      .join('\n');
    const ok = await copyText(report);
    if (ok) {
      setCopied(true);
      showToast(tr('Системная информация скопирована', 'System info copied'), 'success');
      setTimeout(() => setCopied(false), 1500);
    } else {
      showToast(tr('Не удалось скопировать', 'Copy failed'), 'warn');
    }
  };

  return (
    <div id="diagnostic-status" class="tachyon_diagnostic-page">
      <section class="tachyon_diagnostic-page__right-bar__system-info" aria-label={tr('Системная телеметрия', 'System telemetry')}>
        <header class="tachyon_diagnostic-page__right-bar__system-info__title">
          <span class="tachyon_diagnostic-sys-head-left">
            <IconServer size={13} />
            {tr('Системная информация', 'System information')}
          </span>
          <div class="tachyon_diagnostic-sys-head-right">
            <span class="tachyon_diagnostic-sys-head-code">NODE · KERNEL · RUNTIME</span>
            <button
              type="button"
              class="btn btn-sm"
              onClick={() => void handleCopySysInfo()}
              aria-label={tr('Копировать системную информацию', 'Copy system info')}
            >
              {copied ? <IconCheck size={12} /> : <IconCopy size={12} />}
              {copied ? tr('Скопировано', 'Copied') : tr('Копировать', 'Copy')}
            </button>
          </div>
        </header>
        <div class="tachyon_diagnostic-sys-grid">
          {rows.map((item) => (
            <div key={item.key} class="tachyon_diagnostic-sys-row">
              <b>{item.key}</b>
              <div class="tachyon_diagnostic-sys-val">
                <span>{item.value}</span>
                {item.tag && (
                  <span class={`tachyon_diagnostic-sys-tag tachyon_diagnostic-sys-tag--${item.tag.kind}`}>
                    {item.tag.label}
                  </span>
                )}
              </div>
              {typeof item.progressPct === 'number' && (
                <div class="progress">
                  <div
                    class={`progress-fill${item.progressTone === 'danger' ? ' danger' : item.progressTone === 'warn' ? ' warn' : ''}`}
                    style={{ width: `${Math.max(2, Math.min(100, item.progressPct))}%` }}
                  />
                </div>
              )}
              {item.subvalue && <span class="tachyon_diagnostic-sys-sub">{item.subvalue}</span>}
            </div>
          ))}
        </div>
      </section>

      <CoreTelemetryWorkbench onMemoryUpdated={handleMemoryUpdated} />

      <div class="tachyon_diagnostic-page__body">
        <HealthChecksPanel onOpenDoctor={() => openDoctorReportModal()} />
        <OperationsDock
          onOpenDnsBenchmark={openDnsBenchmarkModal}
          onOpenLeakCheck={openLeakCheckModal}
          onOpenMtuScan={openMtuScanModal}
          onOpenSpeedtest={openSpeedtestModal}
          onOpenStability={openStabilityModal}
          onOpenTlsProbe={openTlsProbeModal}
          onOpenRouteExplain={() => openRouteExplainModal()}
          onOpenServiceCheck={openServiceCheckModal}
          onOpenAddresses={openAddressesModal}
          onOpenDoctorReport={() => openDoctorReportModal()}
          onOpenViewLogs={openViewLogsModal}
          onOpenCoreConfig={openCoreConfigModal}
          onOpenGlobalCheck={openGlobalCheckModal}
          onOpenPrometheusMetrics={openPrometheusMetricsModal}
          onOpenSupport={openSupportModal}
          onOpenSupportBundle={openSupportBundleModal}
          /* @tachyon-full-only:start */
          onOpenAiDoctor={openAiDoctorModal}
          onOpenAiChat={openAiChatModal}
          onOpenFuzzer={openStrategyFuzzerModal}
          /* @tachyon-full-only:end */
        />
      </div>
    </div>
  );
}
