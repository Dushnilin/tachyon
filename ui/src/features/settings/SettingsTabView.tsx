import type { ComponentChildren } from 'preact';
import { useCallback, useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { confirmDialog } from '../../components/ConfirmDialog';
import { SchemaForm, type SchemaField } from '../../components/SchemaForm';
import { tr, useLang } from '../../i18n';
import { appStore, isFullFeatureAvailable, useAppSelector } from '../../store/appStore';
import { draftStore, useDraft } from '../../store/draftStore';
import type { ScreenProps } from '../../shell/screenRegistry';
import '../../styles/settings.css';
import {
  buildLanDeviceChoicesRecord,
  buildLanDeviceMultiSelectChoices,
  extractLanDevices,
  fetchNetworkInterfacesCached,
} from '../clients/lanDeviceChoices';
import {
  ALL_SETTINGS_SCHEMAS,
  SETTINGS_TAB_META,
  buildSettingsFields,
  type SettingsSchemaContext,
  type SettingsSubTab,
} from './schemas';
import { nextDnsServersForProtocol } from './schemas/dns';
import {
  DnsBenchmarkButton,
  DnsSpeedTestToolbar,
  isDnsSpeedProtocolSupported,
  useDnsSpeedTestController,
} from './widgets/DnsSpeedTestWidget';
import {
  ComponentsVisibilityWidget,
  DashboardLayoutWidget,
  PanelAuthWidget,
  TabsOrderWidget,
  UiQuickControlsWidget,
  UiThemeWidget,
} from './widgets/InterfaceWidgets';
import {
  Ipv6SummaryWidget,
  KeeneticPolicySelectWidget,
  KeeneticRciWidget,
  RoutingProfilesWidget,
} from './widgets/NetworkWidgets';
/* @tachyon-full-only:start */
import {
  SmartDetectDomainsWidget,
  SmartDetectSectionsWidget,
  StreamPanelWidget,
  TvSkipPanelWidget,
} from './widgets/ServiceWidgets';
/* @tachyon-full-only:end */
import { BrowserExtensionWidget } from './widgets/BrowserExtensionWidget';
import {
  AdaptiveCheckpointWidget,
  RecoveryBundleWidget,
  ResetSettingsWidget,
  SnapshotsWidget,
  UpdateListsNowWidget,
  WatchdogWidget,
  WebRtcStunWidget,
} from './widgets/SystemWidgets';

function parseSubTab(navKey: string): SettingsSubTab {
  const part = navKey.startsWith('settings:') ? navKey.slice('settings:'.length) : navKey;
  if (
    part === 'navigation' ||
    part === 'dns' ||
    part === 'network' ||
    part === 'services' ||
    part === 'updates' ||
    part === 'ai' ||
    part === 'advanced'
  ) {
    return part;
  }
  return 'navigation';
}

function asStringArray(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value.map((item) => String(item ?? '').trim()).filter(Boolean);
}

function resolveClashUiUrl(clashApiAddr?: string): string {
  const host =
    typeof window !== 'undefined' && window.location?.hostname
      ? window.location.hostname
      : '192.168.1.1';
  const addr = String(clashApiAddr ?? '').trim();
  const portMatch = addr.match(/:(\d+)$/);
  const port = portMatch ? portMatch[1] : '9090';
  return `http://${host}:${port}/ui/`;
}

function normalizeSettingsValues(raw: Record<string, unknown>): Record<string, unknown> {
  const next: Record<string, unknown> = { ...raw };
  // Normalize disable_quic enum display from bool + disable_quic_mode
  const quicRaw = raw.disable_quic;
  const quicMode = String(raw.disable_quic_mode ?? '').trim().toLowerCase();
  if (quicRaw === 'off' || quicRaw === 'tunneled' || quicRaw === 'all') {
    next.disable_quic = quicRaw;
  } else if (quicMode === 'tunneled' || quicMode === 'all' || quicMode === 'off') {
    next.disable_quic = quicMode;
  } else {
    next.disable_quic = quicRaw === true || quicRaw === '1' ? 'tunneled' : 'off';
  }
  if (next.dns_intercept_all_mode === undefined) {
    next.dns_intercept_all_mode = raw.dns_intercept_all === true ? '1' : 'auto';
  }
  if (next.webrtc_leak_protect_mode === undefined) {
    next.webrtc_leak_protect_mode = raw.webrtc_leak_protect === true ? '1' : 'auto';
  }
  const cfgPath = String(next.core_config_path ?? '').trim();
  if (!cfgPath || cfgPath === '/etc/tachyon-core/config.json') {
    next.core_config_path = '/etc/tachyon/tachyon.yaml';
  }
  if (String(next.log_level ?? '').trim().toLowerCase() === 'panic') {
    next.log_level = 'fatal';
  }
  return next;
}

const FAIL_CLOSED_GUARD_KEYS = new Set([
  'fakeip_enabled',
  'dns_intercept_all',
  'dns_intercept_all_mode',
  'webrtc_leak_protect',
  'webrtc_leak_protect_mode',
  'emergency_direct_bypass',
  'proxy_mode',
  'dont_touch_dhcp',
]);

function extractLanClientChoices(resp: Record<string, unknown>): Record<string, string> {
  const out: Record<string, string> = {};
  const add = (ip: string, mac: string, name: string) => {
    const key = ip || mac;
    if (!key) return;
    const parts = [key];
    if (name && name !== key) parts.push(name);
    if (mac && mac !== key && !name.includes(mac)) parts.push(mac);
    out[key] = parts.join(' — ');
  };
  const clients = Array.isArray(resp.clients) ? resp.clients : [];
  for (const c of clients) {
    if (!c || typeof c !== 'object') continue;
    const r = c as Record<string, unknown>;
    add(String(r.ip ?? '').trim(), String(r.mac ?? '').trim(), String(r.hostname ?? r.name ?? '').trim());
  }
  const hints = resp.host_hints && typeof resp.host_hints === 'object' ? (resp.host_hints as Record<string, unknown>) : {};
  const leases = Array.isArray(resp.raw_leases) ? resp.raw_leases : [];
  for (const l of leases) {
    if (!l || typeof l !== 'object') continue;
    const r = l as Record<string, unknown>;
    const ip = String(r.ipaddr ?? r.ip ?? '').trim();
    const mac = String(r.macaddr ?? r.mac ?? '').trim();
    const hint = (hints[mac.toUpperCase()] ?? hints[ip]) as Record<string, unknown> | undefined;
    add(ip, mac, String(hint?.name ?? r.hostname ?? '').trim());
  }
  return out;
}

function isKeeneticRuntime(
  meta: { platform?: { is_keenetic?: boolean; kind?: string } } | null | undefined,
  bootstrap: { platform?: { is_keenetic?: boolean; kind?: string } } | null | undefined,
): boolean {
  if (meta?.platform?.is_keenetic === true || bootstrap?.platform?.is_keenetic === true) {
    return true;
  }
  const kind = String(meta?.platform?.kind ?? bootstrap?.platform?.kind ?? '').toLowerCase();
  return kind.includes('keenetic');
}

function isEntwareRuntime(
  meta: { platform?: { is_entware?: boolean; kind?: string } } | null | undefined,
  bootstrap: { platform?: { is_entware?: boolean; kind?: string } } | null | undefined,
): boolean {
  if (meta?.platform?.is_entware === true || bootstrap?.platform?.is_entware === true) {
    return true;
  }
  const kind = String(meta?.platform?.kind ?? bootstrap?.platform?.kind ?? '').toLowerCase();
  return kind.includes('entware') || kind.includes('keenetic');
}

function DnsSpeedBindings({
  subTab,
  values,
  sections,
  interfaces,
  clashUiUrl,
  isFullAvailable,
  isKeenetic,
  isEntware,
  capabilities,
  failClosedSections,
  uiMode,
  renderCustomWidget,
  onChange,
}: {
  subTab: SettingsSubTab;
  values: Record<string, unknown>;
  sections: Array<{ id: string; label: string; action?: string; enabled?: boolean }>;
  interfaces: string[];
  clashUiUrl: string;
  isFullAvailable: boolean;
  isKeenetic: boolean;
  isEntware: boolean;
  capabilities: Record<string, unknown>;
  failClosedSections: string[];
  uiMode: string;
  renderCustomWidget: (
    field: SchemaField,
    vals: Record<string, unknown>,
    dnsControls?: {
      running: boolean;
      canRun: boolean;
      statusText: string;
      onRun: () => void;
      onConfigureDomains: () => void;
    },
  ) => ComponentChildren;
  onChange: (key: string, val: unknown) => void;
}) {
  const lang = useLang();
  const getSelection = useCallback(() => {
    const cur = draftStore.getScopeValues('settings');
    return {
      protocol: String(cur.dns_type ?? 'udp').toLowerCase(),
      servers: asStringArray(cur.dns_servers),
      bootstrap_servers: asStringArray(cur.bootstrap_dns_servers),
      udp_servers: asStringArray(cur.dns_fallback_servers),
    };
  }, []);

  const dnsSpeed = useDnsSpeedTestController(getSelection);
  const protocol = String(values.dns_type ?? 'udp').toLowerCase();
  const canRun =
    isDnsSpeedProtocolSupported(protocol) ||
    asStringArray(values.dns_fallback_servers).length > 0;

  const dnsCacheSize = Number(values.dns_cache_size ?? 10000);
  const ctx: SettingsSchemaContext = useMemo(
    () => ({
      sections,
      interfaces,
      clashUiUrl,
      isFullAvailable,
      isKeenetic,
      isEntware,
      uiMode,
      keeneticPolicyMode: String(values.keenetic_policy_mode ?? 'all'),
      smartDetectMode: String(values.smart_detect_mode ?? 'default'),
      dnsCacheSize: Number.isFinite(dnsCacheSize) ? dnsCacheSize : 10000,
      capabilities,
      failClosedSections,
      dnsType: protocol,
      dnsSpeedEnabled: isDnsSpeedProtocolSupported(protocol),
      dnsSpeedPill: dnsSpeed.renderPingPill,
    }),
    [
      sections,
      interfaces,
      clashUiUrl,
      isFullAvailable,
      isKeenetic,
      isEntware,
      capabilities,
      failClosedSections,
      protocol,
      uiMode,
      values.keenetic_policy_mode,
      values.smart_detect_mode,
      dnsCacheSize,
      dnsSpeed.renderPingPill,
    ],
  );

  const fields = useMemo(
    () => buildSettingsFields(ALL_SETTINGS_SCHEMAS[subTab], ctx),
    [subTab, ctx, lang],
  );

  return (
    <SchemaForm
      fields={fields}
      values={values}
      onChange={onChange}
      renderCustomWidget={(field, vals) =>
        renderCustomWidget(field, vals, {
          running: dnsSpeed.running,
          canRun,
          statusText: dnsSpeed.statusText,
          onRun: () => {
            void dnsSpeed.startTest();
          },
          onConfigureDomains: dnsSpeed.openDomainsModal,
        })
      }
    />
  );
}

export default function SettingsTabView({ navKey }: ScreenProps) {
  const lang = useLang();
  useDraft();
  const subTab = parseSubTab(navKey);
  const meta = SETTINGS_TAB_META[subTab];
  const rawSections = useAppSelector((s) => s.store?.sections);
  const clashApiAddr = useAppSelector((s) => s.store?.settings?.clash_api_addr);
  const edition = useAppSelector((s) => s.edition);
  const appMeta = useAppSelector((s) => s.meta);
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const [interfaces, setInterfaces] = useState<string[]>([]);
  const [netPayload, setNetPayload] = useState<Record<string, unknown> | null>(null);
  const store = useAppSelector((s) => s.store);
  const liveLanDevices = useMemo(
    () => (bootstrap?.live as Record<string, unknown> | undefined)?.lan_devices,
    [bootstrap?.live],
  );

  const refreshLanNet = useCallback((force = false) => {
    void fetchNetworkInterfacesCached(force).then((resp) => {
      if (!resp) return;
      const list = Array.isArray(resp.interfaces)
        ? (resp.interfaces as Array<string | { name?: string; interface?: string }>)
        : [];
      const names = list
        .map((item) =>
          typeof item === 'string'
            ? item
            : String(item?.name ?? item?.interface ?? ''),
        )
        .filter(
          (n) => Boolean(n) && n !== 'lo' && n !== 'loopback' && !n.startsWith('@'),
        );
      if (names.length > 0) setInterfaces(Array.from(new Set(names)));
      setNetPayload(resp);
    });
  }, []);

  useEffect(() => {
    if (subTab !== 'network' && subTab !== 'advanced' && subTab !== 'services') return;
    let active = true;
    endpoints.devices
      .networkInterfaces()
      .then((resp) => {
        if (!active) return;
        const list = Array.isArray(resp.interfaces)
          ? (resp.interfaces as Array<string | { name?: string; interface?: string }>)
          : [];
        const names = list
          .map((item) =>
            typeof item === 'string'
              ? item
              : String(item?.name ?? item?.interface ?? ''),
          )
          .filter(
            (n) => Boolean(n) && n !== 'lo' && n !== 'loopback' && !n.startsWith('@'),
          );
        if (names.length > 0) setInterfaces(Array.from(new Set(names)));
        setNetPayload(resp);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [subTab]);

  const lanDevices = useMemo(
    () => extractLanDevices(store, liveLanDevices, netPayload),
    [store, liveLanDevices, netPayload],
  );
  const lanClients = useMemo(
    () => ({
      ...extractLanClientChoices(netPayload ?? {}),
      ...buildLanDeviceChoicesRecord(lanDevices, 'ip_or_mac'),
    }),
    [netPayload, lanDevices],
  );

  const sections = useMemo(() => {
    const arr = Array.isArray(rawSections)
      ? (rawSections as Array<{
          id?: string;
          label?: string;
          action?: string;
          enabled?: boolean | string;
          fail_policy?: string;
        }>)
      : [];
    return arr
      .filter((s) => s && typeof s.id === 'string')
      .map((s) => ({
        id: String(s.id),
        label: String(s.label ?? s.id),
        action: s.action ? String(s.action) : undefined,
        failPolicy: s.fail_policy ? String(s.fail_policy).trim().toLowerCase() : '',
        enabled: s.enabled !== false && s.enabled !== '0',
      }));
  }, [rawSections]);

  const enabledSections = useMemo(
    () => sections.filter((s) => s.enabled),
    [sections],
  );

  const failClosedSections = useMemo(
    () =>
      sections
        .filter((s) => {
          if (!s.enabled) return false;
          const act = (s.action ?? '').trim().toLowerCase();
          if (
            act === 'bypass' ||
            act === 'direct' ||
            act === 'block' ||
            act === 'dns' ||
            act === 'hosts'
          ) {
            return false;
          }
          return s.failPolicy === 'block' || s.failPolicy === 'fail_closed';
        })
        .map((s) => s.label || s.id),
    [sections],
  );

  const isKeenetic = isKeeneticRuntime(appMeta, bootstrap);
  const isEntware = isEntwareRuntime(appMeta, bootstrap);
  const capabilities = useAppSelector((s) => s.capabilities);
  const uiMode = useAppSelector((s) => s.uiMode);

  const values = normalizeSettingsValues(draftStore.getScopeValues('settings'));
  const lanDeviceChoicesIp = useMemo(
    () => buildLanDeviceMultiSelectChoices(lanDevices, 'ip', asStringArray(values.game_console_ips)),
    [lanDevices, values.game_console_ips],
  );
  const lanDeviceChoicesIpOrMac = useMemo(
    () =>
      buildLanDeviceMultiSelectChoices(lanDevices, 'ip_or_mac', [
        ...asStringArray(values.excluded_ips),
        ...asStringArray(values.selective_full_intercept_clients),
      ]),
    [lanDevices, values.excluded_ips, values.selective_full_intercept_clients],
  );
  const displayValues = useMemo(
    () =>
      failClosedSections.length > 0
        ? { ...values, emergency_direct_bypass: false }
        : values,
    [values, failClosedSections],
  );
  const clashUiUrl = resolveClashUiUrl(
    typeof clashApiAddr === 'string' ? clashApiAddr : undefined,
  );
  const isFullAvailable = edition !== 'light' && isFullFeatureAvailable();

  const applyFieldChange = useCallback((key: string, val: unknown) => {
    if (key === 'dns_type') {
      const nextProto = String(val ?? '').trim().toLowerCase();
      draftStore.setField('settings', key, val);
      const nextServers = nextDnsServersForProtocol(
        asStringArray(draftStore.getField('settings', 'dns_servers')),
        nextProto,
      );
      if (nextServers) draftStore.setField('settings', 'dns_servers', nextServers);
      return;
    }
    if (key === 'disable_quic') {
      const baseSettings = appStore.getState().store?.settings;
      const baseQuic = baseSettings?.disable_quic;
      const baseMode = String(baseSettings?.disable_quic_mode ?? '')
        .trim()
        .toLowerCase();
      if (
        val === 'off' &&
        baseQuic === false &&
        (baseMode === '' || baseMode === 'off')
      ) {
        draftStore.setField('settings', key, false);
        return;
      }
      if (
        val === 'tunneled' &&
        baseQuic === true &&
        (baseMode === '' || baseMode === 'tunneled')
      ) {
        draftStore.setField('settings', key, true);
        return;
      }
    }
    draftStore.setField('settings', key, val);
  }, []);

  const onChange = useCallback(
    (key: string, val: unknown) => {
      const isRiskyDisable =
        failClosedSections.length > 0 &&
        FAIL_CLOSED_GUARD_KEYS.has(key) &&
        (key === 'emergency_direct_bypass' || key === 'dont_touch_dhcp'
          ? val === true || val === '1'
          : key === 'proxy_mode'
            ? val === 'socks'
            : val === false || val === '0' || val === 'off');
      if (isRiskyDisable) {
        void confirmDialog({
          title: tr('Активна политика Fail-Closed', 'Fail-Closed policy is active'),
          message: tr(
            'Секции с политикой fail-closed ({sections}) требуют строгой защиты от утечек. Изменить параметр «{key}»?',
            'Fail-closed sections ({sections}) rely on strict leak protection. Change "{key}" anyway?',
          )
            .replace('{sections}', failClosedSections.join(', '))
            .replace('{key}', key),
          confirmLabel: tr('Подтвердить изменение', 'Proceed'),
          danger: true,
        }).then((ok) => {
          if (ok) applyFieldChange(key, val);
        });
        return;
      }
      applyFieldChange(key, val);
    },
    [failClosedSections, applyFieldChange],
  );

  const renderCustomWidget = useCallback(
    (
      field: SchemaField,
      _vals: Record<string, unknown>,
      dnsControls?: {
        running: boolean;
        canRun: boolean;
        statusText: string;
        onRun: () => void;
        onConfigureDomains: () => void;
      },
    ): ComponentChildren => {
      switch (field.key) {
        case '_ui_quick_controls_widget':
          return <UiQuickControlsWidget />;
        case '_ui_theme_widget':
          return <UiThemeWidget />;
        case '_panel_auth_widget':
          return <PanelAuthWidget />;
        case '_dashboard_layout_widget':
          return <DashboardLayoutWidget />;
        case '_tabs_order_widget':
          return <TabsOrderWidget />;
        case '_components_visibility_widget':
          return <ComponentsVisibilityWidget />;
        case '_dns_benchmark_btn':
          return <DnsBenchmarkButton />;
        case '_dns_speed_test':
          return dnsControls ? (
            <DnsSpeedTestToolbar
              running={dnsControls.running}
              canRun={dnsControls.canRun}
              statusText={dnsControls.statusText}
              onRun={dnsControls.onRun}
              onConfigureDomains={dnsControls.onConfigureDomains}
            />
          ) : null;
        case '_keenetic_rci_token':
          return <KeeneticRciWidget />;
        case '_dns_strategy_ipv4_locked':
          return (
            <span class="ty-ipv6-badge">
              {tr(
                'Только DNS IPv4 (A) — фиксировано в режиме «Только IPv4»',
                'IPv4 only (A) — locked in IPv4 Only mode',
              )}
            </span>
          );
        case 'keenetic_policy_mode':
          return <KeeneticPolicySelectWidget />;
        case '_ipv6_simple_summary':
          return <Ipv6SummaryWidget />;
        case '_routing_profiles_panel':
          return <RoutingProfilesWidget />;
        /* @tachyon-full-only:start */
        case '_tachyon_stream_panel':
          return <StreamPanelWidget />;
        case '_tachyon_tv_skip_panel':
          return <TvSkipPanelWidget />;
        case 'smart_detect_sections':
          return <SmartDetectSectionsWidget />;
        case '_smart_detect_domains':
          return <SmartDetectDomainsWidget />;
        /* @tachyon-full-only:end */
        case '_update_lists_now':
          return <UpdateListsNowWidget />;
        case '_browser_extension':
          return <BrowserExtensionWidget />;
        case '_watchdog_status':
          return <WatchdogWidget />;
        case '_adaptive_checkpoint_panel':
          return <AdaptiveCheckpointWidget />;
        case '_webrtc_stun_exceptions_panel':
          return <WebRtcStunWidget />;
        case '_reset_settings':
          return <ResetSettingsWidget />;
        case '_snapshots':
          return <SnapshotsWidget />;
        case '_recovery_bundle':
          return <RecoveryBundleWidget />;
        default:
          return null;
      }
    },
    [],
  );

  const nonDnsFields = useMemo(() => {
    if (subTab === 'dns') return [];
    const ctx: SettingsSchemaContext = {
      sections: enabledSections,
      interfaces,
      clashUiUrl,
      isFullAvailable,
      isKeenetic,
      isEntware,
      uiMode,
      keeneticPolicyMode: String(values.keenetic_policy_mode ?? 'all'),
      smartDetectMode: String(values.smart_detect_mode ?? 'default'),
      lanClients,
      lanDeviceChoicesIp,
      lanDeviceChoicesIpOrMac,
      onRefreshLanDevices: () => refreshLanNet(false),
      capabilities,
      failClosedSections,
    };
    const built = buildSettingsFields(ALL_SETTINGS_SCHEMAS[subTab], ctx);
    if (subTab !== 'network') return built;
    const savedMonitored = asStringArray(values.badwan_monitored_interfaces);
    const savedPrimary = String(values.wan_failover_primary ?? '').trim();
    const savedBackup = String(values.wan_failover_backup ?? '').trim();
    return built.map((field) => {
      if (field.key === 'badwan_monitored_interfaces' && field.choices && savedMonitored.length > 0) {
        const existing = new Set(field.choices.map((c) => c.value));
        const extra = savedMonitored
          .filter((v) => !existing.has(v))
          .map((v) => ({ value: v, label: v }));
        return extra.length > 0 ? { ...field, choices: [...field.choices, ...extra] } : field;
      }
      if (field.key === 'wan_failover_primary' && field.options && savedPrimary) {
        if (!field.options.some((o) => o.value === savedPrimary)) {
          return { ...field, options: [...field.options, { value: savedPrimary, label: savedPrimary }] };
        }
      }
      if (field.key === 'wan_failover_backup' && field.options && savedBackup) {
        if (!field.options.some((o) => o.value === savedBackup)) {
          return { ...field, options: [...field.options, { value: savedBackup, label: savedBackup }] };
        }
      }
      return field;
    });
  }, [
    subTab,
    enabledSections,
    interfaces,
    clashUiUrl,
    isFullAvailable,
    isKeenetic,
    isEntware,
    uiMode,
    values.keenetic_policy_mode,
    values.smart_detect_mode,
    values.badwan_monitored_interfaces,
    values.wan_failover_primary,
    values.wan_failover_backup,
    lanClients,
    lanDeviceChoicesIp,
    lanDeviceChoicesIpOrMac,
    refreshLanNet,
    capabilities,
    failClosedSections,
    lang,
  ]);

  const showFailClosedBanner =
    failClosedSections.length > 0 &&
    (subTab === 'dns' ||
      subTab === 'network' ||
      subTab === 'services' ||
      subTab === 'advanced' ||
      subTab === 'ai');
  const showSimpleModeBanner =
    uiMode === 'simple' &&
    (subTab === 'dns' ||
      subTab === 'network' ||
      subTab === 'services' ||
      subTab === 'advanced' ||
      subTab === 'ai');
  const dontTouchDhcp =
    values.dont_touch_dhcp === true ||
    values.dont_touch_dhcp === 1 ||
    values.dont_touch_dhcp === '1' ||
    values.dont_touch_dhcp === 'true';
  const switchToAdvancedMode = () => {
    appStore.setState({ uiMode: 'advanced' });
    try {
      localStorage.setItem('tachyon_ui_mode_v1', 'advanced');
    } catch {
      /* ignore */
    }
    void endpoints.prefs.save({ ui_mode: 'advanced' }).catch(() => {});
  };

  return (
    <section class="card ty-stack" data-settings-tab={subTab}>
      <div>
        <div class="card-title" style={{ marginBottom: '4px' }}>
          {subTab === 'advanced' && uiMode === 'simple'
            ? tr('Система и бэкап', 'System & Backup')
            : tr(meta.titleRu, meta.titleEn)}
        </div>
        <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
          {tr(meta.subtitleRu, meta.subtitleEn)}
        </p>
      </div>

      {showFailClosedBanner && (
        <div class="tachyon-ipv6-warning-banner" role="status" data-fail-closed-note>
          {tr(
            'Fail-Closed активен для секций: {sections}. Отключение защиты от утечек потребует подтверждения.',
            'Fail-Closed is active on sections: {sections}. Disabling leak protection requires confirmation.',
          ).replace('{sections}', failClosedSections.join(', '))}
        </div>
      )}

      {showSimpleModeBanner && (
        <div
          class="ty-row ty-g8 ty-fw"
          role="status"
          data-simple-mode-banner
          style={{
            justifyContent: 'space-between',
            padding: '8px 10px',
            border: '1px solid var(--border)',
            borderRadius: '8px',
            background: 'var(--bg-soft, var(--surface-2, transparent))',
            fontSize: '12.5px',
          }}
        >
          <span class="ty-muted">
            {tr(
              'Включён обычный режим: часть параметров скрыта.',
              'Simple mode is active: some settings are hidden.',
            )}
          </span>
          <button
            type="button"
            class="btn btn-sm"
            data-switch-advanced-btn
            onClick={switchToAdvancedMode}
          >
            {tr('Расширенный режим', 'Advanced mode')}
          </button>
        </div>
      )}

      {subTab === 'dns' && !isEntware && !dontTouchDhcp && (
        <p class="ty-muted" data-dns-dnsmasq-note style={{ fontSize: '12px', margin: 0 }}>
          {tr(
            'Tachyon управляет dnsmasq (127.0.0.42) автоматически. Не редактируйте переадресацию DNS в OpenWrt вручную, иначе маршрутизация доменов нарушится.',
            'Tachyon manages dnsmasq (127.0.0.42) automatically. Do not edit OpenWrt DNS forwarding manually.',
          )}
        </p>
      )}

      {subTab === 'dns' && values.dns_strategy === 'ipv6_only' && (
        <div class="tachyon-ipv6-warning-banner" role="status" data-dns-ipv6-only-warning>
          {tr(
            'Внимание: «Только DNS IPv6 (AAAA)» отключает IPv4 (A). Ресурсы без AAAA перестанут открываться.',
            'Warning: "IPv6 only (AAAA)" disables IPv4 (A) queries. Hosts without AAAA will fail to resolve.',
          )}
        </div>
      )}

      {subTab === 'dns' ? (
        <DnsSpeedBindings
          subTab={subTab}
          values={displayValues}
          sections={enabledSections}
          interfaces={interfaces}
          clashUiUrl={clashUiUrl}
          isFullAvailable={isFullAvailable}
          isKeenetic={isKeenetic}
          isEntware={isEntware}
          capabilities={capabilities}
          failClosedSections={failClosedSections}
          uiMode={uiMode}
          renderCustomWidget={renderCustomWidget}
          onChange={onChange}
        />
      ) : (
        <SchemaForm
          fields={nonDnsFields}
          values={displayValues}
          onChange={onChange}
          renderCustomWidget={(field, vals) => renderCustomWidget(field, vals)}
        />
      )}
    </section>
  );
}
