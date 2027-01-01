import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconCheck, IconCopy, IconServer } from '../../../components/Icons';
import { tr } from '../../../i18n';
import type { ScreenProps } from '../../../shell/screenRegistry';
import { useAppSelector } from '../../../store/appStore';
import { showToast } from '../../../store/toastStore';
import '../../../styles/analytics.css';
import { asArray, asBool, asNumber, asRecord, asString, copyText, prettyBytes } from '../helpers';
import { CoreTelemetryWorkbench } from './CoreTelemetryWorkbench';
import { HealthChecksPanel } from './HealthChecksPanel';
import {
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

function normalizeCompiledVersion(version: string, commitSha?: string): string {
  if (!version || version === '—' || version.includes('COMPILED')) {
    return 'dev';
  }
  if (commitSha && commitSha !== 'unknown' && !commitSha.includes('COMPILED')) {
    const shortSha = commitSha.substring(0, 8);
    if (shortSha && !version.includes(shortSha)) {
      return `${version} (${shortSha})`;
    }
  }
  return version;
}

function formatCoreVersion(version?: string): string {
  const raw = String(version || '').trim();
  const normalized = raw.toLowerCase();
  if (!normalized || normalized === 'not installed' || normalized === tr('Не установлен', 'Not installed').toLowerCase()) {
    return tr('Не установлен', 'Not installed');
  }
  return raw;
}

function formatBetaUptime(seconds: number | undefined): string {
  if (typeof seconds !== 'number' || !Number.isFinite(seconds) || seconds < 0) {
    return '';
  }
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (days > 0) return `${days}${tr('д', 'd')} ${hours}${tr('ч', 'h')}`;
  if (hours > 0) return `${hours}${tr('ч', 'h')} ${minutes}${tr('м', 'm')}`;
  return `${minutes}${tr('м', 'm')}`;
}

function getIpv6ModeLabel(mode: string): string {
  switch (mode) {
    case 'off':
      return tr('Только IPv4', 'IPv4 Only');
    case 'dual_stack':
      return tr('IPv4 + IPv6: Dual-Stack', 'IPv4 + IPv6: Dual-Stack');
    case 'tunnel_over_v4':
      return tr('IPv4 + IPv6: Через IPv4-туннель', 'IPv4 + IPv6: Over IPv4 Tunnel');
    case 'auto':
    default:
      return tr('IPv4 + IPv6: Авто', 'IPv4 + IPv6: Auto');
  }
}

export default function DiagnosticView(_props: ScreenProps) {
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const store = useAppSelector((s) => s.store);
  const status = useAppSelector((s) => s.status);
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
  const kernelVersion = asString(system.kernel_version ?? system.kernel ?? platform.kernel, '').trim();
  const cpuArch = asString(system.cpu_arch, '').trim();
  const coreRunning = Boolean(status?.running ?? status?.core_running);
  const rawCoreVersion =
    [
      status?.engine_version,
      live.core_version,
      system.core_version,
      system.tachyon_core_version,
    ]
      .map((v) => asString(v).trim())
      .find(Boolean) || '';
  const updatesComponents = asArray(asRecord(bootstrap?.updates).components).map(asRecord);
  const tachyonComponent = updatesComponents.find((c) => asString(c.id).trim() === 'tachyon');
  const tachyonVersion =
    [
      system.tachyon_version,
      bootstrap?.version,
      status?.version,
      tachyonComponent?.version,
    ]
      .map((v) => asString(v).trim())
      .find((v) => v && v !== '—' && v.toLowerCase() !== 'dev' && !v.includes('COMPILED')) || '';
  const tachyonShaRaw = asString(system.tachyon_commit_sha, '');
  const tachyonVersionDisplay = normalizeCompiledVersion(tachyonVersion, tachyonShaRaw);
  const uptime = asNumber(status?.uptime_seconds ?? status?.uptime, 0);

  const daemons = asRecord(asRecord(stability?.uptimes).daemons);
  const memObj = asRecord(asRecord(stability?.resources).memory);
  const memRssKb = asRecord(memObj.daemons_rss_kb);
  const tachyonDaemon = asRecord(daemons.tachyon);
  const watchdogDaemon = asRecord(daemons.watchdog);
  const coreDaemon = asRecord(daemons['tachyon-core']);

  const sysMemTotal = asNumber(system.mem_total_bytes, 0) || asNumber(memObj.total_kb, 0) * 1024;
  const sysMemUsed = asNumber(system.mem_used_bytes, 0) || asNumber(memObj.used_kb, 0) * 1024;
  const sysMemAvail = Math.max(0, sysMemTotal - sysMemUsed);
  const ramPct = sysMemTotal > 0 ? Math.min(100, Math.round((sysMemUsed / sysMemTotal) * 100)) : 0;

  const swapTotal =
    asNumber(system.zram_total_bytes ?? system.swap_total_bytes, 0) ||
    asNumber(memObj.swap_total_kb, 0) * 1024;
  const swapUsed =
    asNumber(system.zram_used_bytes ?? system.swap_used_bytes, 0) ||
    asNumber(memObj.swap_used_kb, 0) * 1024;
  const hostUptime = asNumber(system.host_uptime_secs, 0) || uptime;
  const loadAvg = asString(system.load_avg, '').trim();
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
    (s) => asBool(s.enabled, true) && asString(s.fail_policy).trim().toLowerCase() === 'block',
  );
  const webrtcMode = asString(settings.webrtc_leak_protect_mode || system.webrtc_leak_protect_mode, '')
    .trim()
    .toLowerCase();
  const webrtcFlag = settings.webrtc_leak_protect ?? system.webrtc_leak_protect;
  const webrtcGuardActive =
    webrtcMode === 'on' || webrtcMode === 'always' || webrtcMode === 'enabled'
      ? true
      : webrtcMode === 'off' || webrtcMode === 'disabled'
        ? false
        : webrtcFlag !== undefined
          ? asSettingFlag(webrtcFlag, hasFailClosedSection) || hasFailClosedSection
          : hasFailClosedSection;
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

  // Sections & Sessions card (v2.0.5-beta.8 parity: only when backend provides total_sections_count)
  const hasTotalSections = typeof system.total_sections_count === 'number';
  const totalSections = hasTotalSections ? (system.total_sections_count as number) : 0;
  const activeSections =
    typeof system.active_sections_count === 'number' ? system.active_sections_count : 0;
  const quarantinedSections = asNumber(system.quarantined_sections_count, 0);
  const deferredSections = asNumber(system.deferred_sections_count, 0);
  const conntrackCount = typeof system.conntrack_count === 'number' ? system.conntrack_count : undefined;
  const conntrackMax = typeof system.conntrack_max === 'number' && system.conntrack_max > 0 ? system.conntrack_max : undefined;
  const sectionsSub =
    conntrackCount !== undefined && conntrackMax !== undefined
      ? `Conntrack: ${conntrackCount} / ${conntrackMax}`
      : undefined;

  const tachyonRunning = asBool(tachyonDaemon.running, coreRunning);
  const tachyonPid = asNumber(tachyonDaemon.pid ?? status?.pid, 0);
  const tachyonMemMb =
    asNumber(memRssKb.tachyon, 0) > 0
      ? asNumber(memRssKb.tachyon, 0) / 1024
      : asNumber(status?.memory_rss_mb, 0);
  const tachyonUptimeLabel =
    asString(tachyonDaemon.pretty) ||
    asString(status?.uptime_pretty) ||
    (uptime > 0 ? formatBetaUptime(uptime) : '');
  const tachyonSubParts = [
    tachyonPid > 0 ? `PID ${tachyonPid}` : '',
    tachyonMemMb > 0 ? `${tachyonMemMb.toFixed(1)} MB` : '',
    tachyonUptimeLabel,
  ].filter(Boolean);

  const wdSetting = settings.watchdog_enabled ?? settings.enable_watchdog;
  const wdLiveState = asString(live.watchdog_state).trim().toLowerCase();
  const watchdogRunning =
    watchdogDaemon.running !== undefined
      ? asBool(watchdogDaemon.running, false)
      : status?.watchdog_running !== undefined
        ? asBool(status.watchdog_running, false)
        : wdLiveState === 'disabled' || wdLiveState === 'stopped' || wdLiveState === 'off'
          ? false
          : asSettingFlag(wdSetting, true) && tachyonRunning;

  const corePid = asNumber(coreDaemon.pid ?? live.core_pid ?? status?.core_pid, 0);
  const coreMemMb =
    liveRss > 0
      ? liveRss / (1024 * 1024)
      : asNumber(live.core_rss_bytes, 0) > 0
        ? asNumber(live.core_rss_bytes, 0) / (1024 * 1024)
        : asNumber(memRssKb['tachyon-core'], 0) > 0
          ? asNumber(memRssKb['tachyon-core'], 0) / 1024
          : asNumber(status?.core_memory_rss_mb, 0);
  const coreUptimeSecs = asNumber(live.core_uptime_secs, 0);
  const coreUptimeLabel =
    asString(coreDaemon.pretty) || (coreUptimeSecs > 0 ? formatBetaUptime(coreUptimeSecs) : '');
  const coreSubParts = [
    corePid > 0 ? `PID ${corePid}` : '',
    coreMemMb > 0 ? `${coreMemMb.toFixed(1)} MB` : '',
    coreUptimeLabel,
  ].filter(Boolean);

  const rows: SysInfoRow[] = [
    {
      key: 'Tachyon',
      value: tachyonVersionDisplay,
      subvalue: tachyonSubParts.length ? tachyonSubParts.join(' · ') : undefined,
      tag: {
        label: tachyonRunning ? tr('активен', 'active') : tr('остановлен', 'stopped'),
        kind: tachyonRunning ? 'success' : 'warning',
      },
    },
    {
      key: 'Watchdog',
      value: watchdogRunning ? tr('Активен', 'Active') : tr('Выключен', 'Disabled'),
      tag: {
        label: watchdogRunning ? tr('активен', 'active') : tr('выкл', 'off'),
        kind: watchdogRunning ? 'success' : 'neutral',
      },
      subvalue: tr('Автоконтроль сервисов', 'Service health monitor'),
    },
    ...(() => {
      const platInfo = asRecord(system.platform_info ?? status?.platform_info ?? platform);
      const isEntware = asBool(platInfo.is_entware, false) || asBool(platform.is_entware, false);
      if (!isEntware) return [];
      const isKeenetic = asBool(platInfo.is_keenetic ?? platform.is_keenetic, false);
      const baseName = isKeenetic ? 'Keenetic Entware' : asString(platInfo.display_name).trim() || 'Entware';
      const fsType = asString(platInfo.storage_fs).trim();
      const storageKind = asString(platInfo.storage_kind).trim();
      const fw = asString(platInfo.firewall ?? system.firewall_backend ?? platform.firewall_backend, 'iptables').trim() || 'iptables';
      const parts = [
        baseName,
        storageKind === 'usb_external' ? (fsType ? `USB ${fsType}` : 'USB') : fsType,
        fw,
      ].filter(Boolean);
      const warnings: string[] = [];
      if (platInfo.storage_posix === false) {
        warnings.push(
          tr(
            'ФС хранилища не поддерживает POSIX-права (требуется ext2/ext3/ext4)',
            'Storage filesystem is not POSIX-compliant (ext2/ext3/ext4 required)',
          ),
        );
      }
      if (platInfo.runtime_tmpfs_ok === false) {
        warnings.push(
          tr(
            'Временные файлы размещены не в RAM tmpfs — возможен повышенный износ USB/флеш',
            'Runtime state is not on RAM tmpfs — increased USB/flash wear possible',
          ),
        );
      }
      const warnText = warnings.join('; ');
      const storageMount = asString(platInfo.storage_mount).trim();
      return [
        {
          key: tr('Среда', 'Environment'),
          value: parts.join(' · '),
          tag: warnText
            ? { label: tr('внимание', 'warning'), kind: 'warning' as const }
            : { label: fw, kind: 'neutral' as const },
          subvalue: warnText || storageMount || undefined,
        },
      ];
    })(),
    {
      key: 'Tachyon Core',
      value: formatCoreVersion(rawCoreVersion),
      subvalue: coreSubParts.length ? coreSubParts.join(' · ') : undefined,
      tag: {
        label: coreRunning ? tr('активен', 'active') : tr('остановлен', 'stopped'),
        kind: coreRunning ? 'success' : 'warning',
      },
    },
    {
      key: tr('ОС', 'OS'),
      value: osRelease,
      subvalue: kernelVersion ? `Linux ${kernelVersion}` : undefined,
    },
    {
      key: tr('Устройство', 'Device'),
      value: model,
      subvalue: cpuArch || undefined,
    },
  ];

  if (sysMemTotal > 0) {
    const usedMb = Math.round(sysMemUsed / (1024 * 1024));
    const totalMb = Math.round(sysMemTotal / (1024 * 1024));
    const freeMb = Math.round(sysMemAvail / (1024 * 1024));
    const ramSubParts = [
      `${tr('Доступно', 'Avail')}: ${freeMb} MB`,
      swapTotal > 0 ? `Swap/zram: ${prettyBytes(swapUsed)} / ${prettyBytes(swapTotal)}` : '',
    ].filter(Boolean);
    rows.push({
      key: tr('Память (RAM)', 'Memory (RAM)'),
      value: `${usedMb} / ${totalMb} MB`,
      progressPct: ramPct,
      progressTone: ramPct >= 85 ? 'danger' : ramPct >= 70 ? 'warning' : 'success',
      tag: { label: `${ramPct}%`, kind: ramPct >= 85 ? 'warning' : 'success' },
      subvalue: ramSubParts.join(' · '),
    });
  }

  if (loadAvg || hostUptime > 0 || cpuLoadPct != null) {
    const uptimeLabel = hostUptime > 0 ? formatBetaUptime(hostUptime) : '';
    const loadMain = loadAvg
      ? `LA ${loadAvg}`
      : cpuLoadPct != null
        ? `CPU ${cpuLoadPct}%`
        : uptimeLabel || '—';
    const loadSubParts = [
      cpuLoadPct != null && loadAvg ? `CPU ${cpuLoadPct}%` : '',
      cpuTempC != null ? `${cpuTempC.toFixed(1)}°C` : '',
      uptimeLabel ? `${tr('Аптайм', 'Uptime')}: ${uptimeLabel}` : '',
    ].filter(Boolean);
    rows.push({
      key: tr('Нагрузка и аптайм', 'Load & Uptime'),
      value: loadMain,
      progressPct: cpuLoadPct,
      progressTone: cpuLoadPct != null ? (cpuLoadPct >= 85 ? 'danger' : cpuLoadPct >= 65 ? 'warning' : 'accent') : undefined,
      tag: uptimeLabel ? { label: uptimeLabel, kind: 'neutral' } : undefined,
      subvalue: loadSubParts.join(' · ') || undefined,
    });
  }

  if (
    settings.dns_type ||
    system.dns_type ||
    settings.inbound_mode ||
    system.inbound_mode ||
    settings.proxy_mode ||
    system.proxy_mode
  ) {
    rows.push({
      key: tr('DNS и перехват', 'DNS & Intercept'),
      value: `${dnsMode}${dnsStrategy === 'ipv6_only' ? ' (ipv6_only)' : ''} · ${inboundMode}`,
      tag: {
        label: fakeIpEnabled ? 'FakeIP' : tr('Без FakeIP', 'No FakeIP'),
        kind: fakeIpEnabled ? 'success' : 'neutral',
      },
      subvalue: dnsSubParts.join(' · '),
    });
  }

  rows.push({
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
  });

  if (hasTotalSections) {
    rows.push({
      key: tr('Секции и сессии', 'Sections & Sessions'),
      value: `${activeSections} / ${totalSections}`,
      tag: quarantinedSections > 0
        ? { label: `${tr('карантин', 'quarantine')}: ${quarantinedSections}`, kind: 'warning' }
        : deferredSections > 0
          ? { label: `${tr('отложено', 'deferred')}: ${deferredSections}`, kind: 'warning' }
          : { label: tr('активны', 'active'), kind: 'success' },
      subvalue: sectionsSub,
    });
  }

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
      showToast(tr('Ошибка', 'Error'), 'warn');
    }
  };

  return (
    <div class="tachyon_diagnostic-root">
      <div class="tachyon_diagnostic-system-strip">
        <section class="tachyon_diagnostic-page__right-bar__system-info" aria-label={tr('Системная телеметрия', 'System telemetry')}>
          <header class="tachyon_diagnostic-page__right-bar__system-info__title">
            <span class="tachyon_diagnostic-sys-head-left">
              <IconServer size={13} />
              {tr('Системная информация', 'System information')}
            </span>
            <div class="tachyon_diagnostic-sys-head-right">
              <span class="tachyon_diagnostic-sys-head-code">{tr('УЗЕЛ · ЯДРО · РАНТАЙМ', 'NODE · KERNEL · RUNTIME')}</span>
              <button
                type="button"
                class="tachyon_diagnostic-sys-copy-btn"
                title={tr('Скопировать системную информацию для багрепорта', 'Copy system information for bug report')}
                aria-label={tr('Копировать системную информацию', 'Copy system info')}
                onClick={() => void handleCopySysInfo()}
              >
                {copied ? <IconCheck size={12} /> : <IconCopy size={12} />}
                <span>{copied ? tr('Скопировано', 'Copied') : tr('Копировать', 'Copy')}</span>
              </button>
            </div>
          </header>
          <div class="tachyon_diagnostic-sys-grid">
            {rows.map((item) => (
              <div key={item.key} class="tachyon_diagnostic-page__right-bar__system-info__row">
                <b>{item.key}</b>
                <div>
                  <span>{item.value}</span>
                  {item.tag && (
                    <span class={`tachyon_diagnostic-page__right-bar__system-info__row__tag tachyon_diagnostic-page__right-bar__system-info__row__tag--${item.tag.kind}`}>
                      {item.tag.label}
                    </span>
                  )}
                </div>
                {typeof item.progressPct === 'number' && (
                  <div class="tachyon_diagnostic-page__right-bar__system-info__row__progress">
                    <span
                      class={`tachyon_diagnostic-page__right-bar__system-info__row__progress-fill is-${item.progressTone || 'accent'}`}
                      style={{ width: `${Math.max(2, Math.min(100, Math.round(item.progressPct)))}%` }}
                    />
                  </div>
                )}
                {item.subvalue && (
                  <span class="tachyon_diagnostic-page__right-bar__system-info__row__sub">{item.subvalue}</span>
                )}
              </div>
            ))}
          </div>
        </section>
      </div>

      <div class="tachyon_diagnostic-core-telemetry-mount">
        <CoreTelemetryWorkbench onMemoryUpdated={handleMemoryUpdated} />
      </div>

      <div id="diagnostic-status" class="tachyon_diagnostic-page">
        <HealthChecksPanel
          onOpenDoctor={(runFixOnOpen) => openDoctorReportModal({ runFixOnOpen })}
          /* @tachyon-full-only:start */
          onOpenAiDoctor={() => openAiDoctorModal({ autoRun: true })}
          /* @tachyon-full-only:end */
        />
        <OperationsDock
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
          onOpenSupportBundle={openSupportBundleModal}
          onOpenPrometheusMetrics={openPrometheusMetricsModal}
          /* @tachyon-full-only:start */
          onOpenAiDoctor={() => openAiDoctorModal({ autoRun: true })}
          onOpenAiChat={openAiChatModal}
          onOpenFuzzer={openStrategyFuzzerModal}
          /* @tachyon-full-only:end */
        />
      </div>
    </div>
  );
}
