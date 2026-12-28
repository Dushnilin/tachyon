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
  progressTone?: 'accent' | 'success' | 'warning' | 'danger';
  tag?: { label: string; kind: 'neutral' | 'warning' | 'success' };
}

function asSettingFlag(val: unknown, fallback: boolean): boolean {
  if (val === undefined || val === null || val === '') return fallback;
  return asBool(val, fallback);
}

function getIpv6ModeLabel(mode: string): string {
  switch (mode) {
    case 'off':
      return tr('Только IPv4', 'IPv4 Only');
    case 'dual_stack':
      return tr('IPv4 + IPv6: Dual-Stack', 'IPv4 + IPv6: Dual-Stack');
    case 'tunnel_over_v4':
      return tr('IPv4 + IPv6: через IPv4-туннель', 'IPv4 + IPv6: Over IPv4 Tunnel');
    case 'auto':
    default:
      return tr('IPv4 + IPv6: Авто', 'IPv4 + IPv6: Auto');
  }
}

export default function DiagnosticView(_props: ScreenProps) {
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const store = useAppSelector((s) => s.store);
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
  const live = asRecord(bootstrap?.live);
  const platform = asRecord(bootstrap?.platform);
  const settings = asRecord(store?.settings ?? bootstrap?.store?.settings);
  const storeSections = asArray(store?.sections ?? bootstrap?.store?.sections).map(asRecord);
  const dnsmasqObj = asRecord(status?.dnsmasq);

  const model = asString(system.router_model ?? platform.model, 'Router');
  const osRelease = asString(system.openwrt_release ?? platform.os, 'OpenWrt');
  const arch = asString(system.arch ?? platform.arch, '—');
  const fw = asString(system.firewall_backend ?? platform.firewall_backend, 'nftables');
  const coreRunning = Boolean(status?.running ?? status?.core_running);
  const coreVersion =
    [
      status?.engine_version,
      live.core_version,
      system.core_version,
      system.tachyon_core_version,
    ]
      .map((v) => asString(v).trim())
      .find(Boolean) || '—';
  const coreEdition =
    [status?.core_edition, live.core_edition]
      .map((v) => asString(v).trim())
      .find(Boolean) || edition;
  const tachyonVersion = asString(system.tachyon_version ?? bootstrap?.version, '—');
  const tachyonShaRaw = asString(system.tachyon_commit_sha, '');
  const tachyonShortSha = tachyonShaRaw.length >= 7 ? tachyonShaRaw.slice(0, 7) : tachyonShaRaw;
  const tachyonVersionDisplay = tachyonShortSha
    ? `${tachyonVersion} (${tachyonShortSha})`
    : tachyonVersion;
  const uptime = asNumber(status?.uptime_seconds ?? status?.uptime, 0);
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
  const sysMemAvail = Math.max(0, sysMemTotal - sysMemUsed);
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
  const cpuLoadPct = typeof status?.cpu_load_percent === 'number' && Number.isFinite(status.cpu_load_percent)
    ? status.cpu_load_percent
    : undefined;
  const cpuTempC = typeof status?.cpu_temp_c === 'number' && Number.isFinite(status.cpu_temp_c) && status.cpu_temp_c > 0
    ? status.cpu_temp_c
    : undefined;
  const dnsmasqCacheSize = asNumber(dnsmasqObj.cache_size, 0);

  // DNS & Intercept card (v2.0.5-beta.8 parity)
  const rawDnsType = asString(settings.dns_type || system.dns_type, 'udp').trim();
  const dnsMode = rawDnsType.toUpperCase();
  const rawInbound = asString(
    settings.inbound_mode || system.inbound_mode || settings.proxy_mode || system.proxy_mode,
    'tproxy',
  ).trim().toLowerCase();
  const tunStack = asString(settings.tun_stack || system.tun_stack).trim();
  const tunIface = asString(settings.tun_interface || system.tun_interface, 'tun0').trim() || 'tun0';
  const inboundMode =
    rawInbound === 'tun' && tunStack
      ? `TUN (${tunStack.toUpperCase()})`
      : rawInbound === 'ebpf'
        ? 'eBPF TC'
        : rawInbound.toUpperCase();
  const interceptEndpoint =
    rawInbound === 'tun' ? tunIface : rawInbound === 'socks' ? ':1080' : ':1602';
  const fakeIpEnabled = asSettingFlag(settings.fakeip_enabled ?? system.fakeip_enabled, true);
  const fakeIp6Range = asString(settings.fakeip_inet6_range || system.fakeip_inet6_range, '2001:2::/48').trim();
  const dnsStrategy = asString(settings.dns_strategy || system.dns_strategy, 'prefer_ipv4').trim().toLowerCase();
  const runtimeDnsStrategy = asString(system.runtime_dns_strategy, dnsStrategy).trim().toLowerCase();
  const dnsSubParts: string[] = [
    dnsmasqCacheSize > 0
      ? `dnsmasq: ${dnsmasqCacheSize} ${tr('записей', 'entries')}`
      : `127.0.0.42:53 · ${interceptEndpoint}`,
  ];
  if (fakeIpEnabled) dnsSubParts.push(`FakeIPv6: ${fakeIp6Range}`);

  // IPv6 & Leak Guard card (v2.0.5-beta.8 getIPv6RuntimeSnapshot parity)
  const rawIpv6Mode = asString(settings.ipv6_mode || system.ipv6_mode, 'auto').trim().toLowerCase();
  const ipv6Mode = rawIpv6Mode === 'off' || rawIpv6Mode === 'dual_stack' || rawIpv6Mode === 'tunnel_over_v4' ? rawIpv6Mode : 'auto';
  const leakGuardActive = asSettingFlag(settings.ipv6_leak_guard ?? system.ipv6_leak_guard, true);
  const hasFailClosedSection = storeSections.some(
    (s) => asBool(s.enabled, true) && asString(s.fail_mode).trim().toLowerCase() === 'fail_closed',
  );
  const webrtcRaw = asString(settings.webrtc_leak_protect, '').trim().toLowerCase();
  const webrtcGuardActive =
    webrtcRaw === '' || webrtcRaw === 'auto'
      ? hasFailClosedSection
      : asSettingFlag(settings.webrtc_leak_protect ?? system.webrtc_leak_protect, true);
  const pdFirst = asArray(system.wan6_pd).length > 0 ? asString(asArray(system.wan6_pd)[0]) : '';
  const wan6Label = asString(system.wan6_prefix || pdFirst || system.wan_ipv6, '').trim();
  const lanIpv6 = asString(system.lan_ipv6, '').trim();
  const hasWan6 = Boolean(wan6Label) || asBool(system.wan6_available, false);
  const rawEff = asString(system.ipv6_effective_state, '').trim();
  const ipv6EffectiveState =
    rawEff === 'disabled' || rawEff === 'leak_guard' || rawEff === 'tunnel_over_v4' || rawEff === 'full'
      ? rawEff
      : ipv6Mode === 'off'
        ? leakGuardActive ? 'leak_guard' : 'disabled'
        : ipv6Mode === 'tunnel_over_v4'
          ? 'tunnel_over_v4'
          : ipv6Mode === 'dual_stack'
            ? 'full'
            : hasWan6 ? 'full' : leakGuardActive ? 'leak_guard' : 'disabled';
  const ipv6ModeLabel =
    ipv6EffectiveState === 'full'
      ? ipv6Mode === 'auto'
        ? tr('IPv4 + IPv6: Авто (Dual-Stack)', 'IPv4 + IPv6: Auto (Dual-Stack)')
        : getIpv6ModeLabel('dual_stack')
      : ipv6EffectiveState === 'tunnel_over_v4'
        ? getIpv6ModeLabel('tunnel_over_v4')
        : ipv6EffectiveState === 'leak_guard'
          ? ipv6Mode === 'auto'
            ? tr('IPv4 + IPv6: Авто (Leak Guard)', 'IPv4 + IPv6: Auto (Leak Guard)')
            : getIpv6ModeLabel('off')
          : getIpv6ModeLabel('off');
  const ipv6IsWarning = dnsStrategy === 'ipv6_only' || (ipv6EffectiveState === 'disabled' && !leakGuardActive);
  const ipv6SubParts = [
    `WAN6: ${wan6Label || tr('нет префикса', 'no prefix')}`,
    `FakeIPv6: ${fakeIpEnabled ? fakeIp6Range : tr('выкл', 'off')}`,
    `WebRTC: ${webrtcGuardActive ? tr('защита вкл', 'guard on') : tr('обычный', 'default')}`,
  ];
  if (lanIpv6) ipv6SubParts.push(`LAN6: ${lanIpv6}`);
  if (dnsStrategy === 'ipv6_only' && runtimeDnsStrategy === 'ipv4_only') {
    ipv6SubParts.push(tr('откат DNS на ipv4_only', 'DNS fallback to ipv4_only'));
  }

  // Sections & Sessions card (v2.0.5-beta.8 parity)
  const totalSections =
    typeof system.total_sections_count === 'number'
      ? system.total_sections_count
      : storeSections.length;
  const activeSections =
    typeof system.active_sections_count === 'number'
      ? system.active_sections_count
      : storeSections.filter((s) => s.enabled !== false && s.enabled !== '0').length;
  const quarantinedSections = asNumber(system.quarantined_sections_count, 0);
  const deferredSections = asNumber(system.deferred_sections_count, 0);
  const conntrackCount = typeof system.conntrack_count === 'number' ? system.conntrack_count : undefined;
  const conntrackMax = typeof system.conntrack_max === 'number' && system.conntrack_max > 0 ? system.conntrack_max : undefined;
  const liveActiveConns = asNumber(live.active_connections, 0);
  const sectionsSub =
    conntrackCount !== undefined && conntrackMax !== undefined
      ? `Conntrack: ${conntrackCount} / ${conntrackMax}`
      : liveActiveConns > 0
        ? `${tr('Активных сессий', 'Active sessions')}: ${liveActiveConns}`
        : undefined;

  const tachyonRunning = asBool(tachyonDaemon.running, coreRunning);
  const ramSubParts = [
    sysMemTotal > 0 ? `${tr('Доступно', 'Avail')}: ${prettyBytes(sysMemAvail)}` : '',
    swapTotal > 0 ? `Swap/zram: ${prettyBytes(swapUsed)} / ${prettyBytes(swapTotal)}` : '',
  ].filter(Boolean);
  const loadSubParts = [
    cpuLoadPct != null && loadAvg !== '—' ? `CPU ${cpuLoadPct}%` : '',
    cpuTempC != null ? `${cpuTempC.toFixed(1)}°C` : '',
    hostUptime > 0 ? `${tr('Аптайм', 'Uptime')}: ${formatUptime(hostUptime)}` : '',
  ].filter(Boolean);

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
      key: 'Tachyon Core',
      value: coreVersion === '—' ? '—' : `${coreVersion} (${coreEdition})`,
      subvalue: [
        liveRss > 0 ? `RSS ${prettyBytes(liveRss)}` : asNumber(memRssKb['tachyon-core'], 0) > 0 ? `RSS ${prettyBytes(asNumber(memRssKb['tachyon-core'], 0) * 1024)}` : '',
        asNumber(coreDaemon.pid, 0) > 0 ? `PID ${asNumber(coreDaemon.pid, 0)}` : '',
        coreFeatures.length > 0 ? coreFeatures.join(', ') : '',
      ].filter(Boolean).join(' · ') || undefined,
      tag: { label: coreRunning ? tr('Работает', 'Running') : tr('Остановлено', 'Stopped'), kind: coreRunning ? 'success' : 'warning' },
    },
    {
      key: 'Watchdog',
      value: asBool(watchdogDaemon.running, false) ? tr('Активен', 'Active') : tr('Остановлен', 'Inactive'),
      subvalue: asNumber(watchdogDaemon.pid, 0) > 0
        ? `PID ${asNumber(watchdogDaemon.pid, 0)} · ${asString(watchdogDaemon.pretty, '0s')}`
        : tr('Автоконтроль сервисов', 'Service health monitor'),
      tag: { label: asBool(watchdogDaemon.running, false) ? 'OK' : 'OFF', kind: asBool(watchdogDaemon.running, false) ? 'success' : 'neutral' },
    },
    {
      key: tr('Узел / ОС / Арх.', 'Router / OS / Arch'),
      value: model,
      subvalue: `${osRelease} · ${arch} · ${fw}`,
    },
    {
      key: 'RAM',
      value: sysMemTotal > 0 ? `${prettyBytes(sysMemUsed)} / ${prettyBytes(sysMemTotal)}` : '—',
      progressPct: sysMemTotal > 0 ? ramPct : undefined,
      progressTone: ramPct >= 85 ? 'danger' : ramPct >= 70 ? 'warning' : 'success',
      tag: sysMemTotal > 0 ? { label: `${ramPct}%`, kind: ramPct >= 85 ? 'warning' : 'success' } : undefined,
      subvalue: ramSubParts.join(' · ') || undefined,
    },
    {
      key: 'Flash',
      value: flashTotal > 0 ? `${prettyBytes(flashUsed)} / ${prettyBytes(flashTotal)}` : '—',
      progressPct: flashTotal > 0 ? flashPct : undefined,
      progressTone: flashPct >= 85 ? 'danger' : flashPct >= 70 ? 'warning' : 'success',
      tag: flashTotal > 0 ? { label: `${flashPct}%`, kind: flashPct >= 85 ? 'warning' : 'success' } : undefined,
    },
    {
      key: tr('Нагрузка и аптайм', 'Load & Uptime'),
      value: loadAvg !== '—' ? `LA ${loadAvg}` : cpuLoadPct != null ? `CPU ${cpuLoadPct}%` : '—',
      progressPct: cpuLoadPct,
      progressTone: cpuLoadPct != null ? (cpuLoadPct >= 85 ? 'danger' : cpuLoadPct >= 65 ? 'warning' : 'accent') : undefined,
      tag: hostUptime > 0 ? { label: formatUptime(hostUptime), kind: 'neutral' } : undefined,
      subvalue: loadSubParts.join(' · ') || undefined,
    },
    {
      key: tr('DNS и перехват', 'DNS & Intercept'),
      value: `${dnsMode}${dnsStrategy === 'ipv6_only' ? ' (ipv6_only)' : ''} · ${inboundMode}`,
      tag: {
        label: fakeIpEnabled ? 'FakeIP' : tr('Без FakeIP', 'No FakeIP'),
        kind: fakeIpEnabled ? 'success' : 'neutral',
      },
      subvalue: dnsSubParts.join(' · '),
    },
    {
      key: tr('IPv6 и защита от утечек', 'IPv6 & Leak Guard'),
      value: wan6Label ? `${ipv6ModeLabel} · ${wan6Label}` : ipv6ModeLabel,
      tag: ipv6IsWarning
        ? {
            label: dnsStrategy === 'ipv6_only' ? tr('Риск ipv6_only', 'ipv6_only warning') : tr('Leak Guard выкл', 'Leak Guard off'),
            kind: 'warning',
          }
        : leakGuardActive
          ? { label: 'Leak Guard', kind: 'success' }
          : { label: ipv6EffectiveState, kind: 'neutral' },
      subvalue: ipv6SubParts.join(' · '),
    },
    {
      key: tr('Секции и сессии', 'Sections & Sessions'),
      value: `${activeSections} / ${totalSections}`,
      tag: quarantinedSections > 0
        ? { label: `${tr('карантин', 'quarantine')}: ${quarantinedSections}`, kind: 'warning' }
        : deferredSections > 0
          ? { label: `${tr('отложено', 'deferred')}: ${deferredSections}`, kind: 'warning' }
          : { label: tr('активны', 'active'), kind: 'success' },
      subvalue: sectionsSub,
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
                    class={`progress-fill${item.progressTone === 'danger' ? ' danger' : item.progressTone === 'warning' ? ' warn' : item.progressTone === 'success' ? ' is-success' : ''}`}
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
