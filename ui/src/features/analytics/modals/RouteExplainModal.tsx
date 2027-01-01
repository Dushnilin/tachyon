import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconRefresh } from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { Select } from '../../../components/Select';
import { tr } from '../../../i18n';
import { appStore, useAppSelector } from '../../../store/appStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';

export interface RouteExplainModalOptions {
  initialTab?: 'route' | 'device';
  initialTarget?: string;
  initialClientIp?: string;
}

interface RoutePreset {
  label: string;
  target: string;
  port: number;
  proto: 'tcp' | 'udp';
}

const ROUTE_PRESETS: RoutePreset[] = [
  { label: 'Instagram', target: 'instagram.com', port: 443, proto: 'tcp' },
  { label: 'YouTube', target: 'youtube.com', port: 443, proto: 'tcp' },
  { label: 'Discord Voice', target: 'discord.gg', port: 443, proto: 'udp' },
  { label: 'Telegram', target: 't.me', port: 443, proto: 'tcp' },
  { label: 'Cloudflare IP', target: '1.1.1.1', port: 443, proto: 'tcp' },
];

function verdictMeta(verdict: string): { label: string; cls: string; badge: string } {
  switch (verdict) {
    case 'proxied':
    case 'proxy':
      return { label: 'PROXIED', cls: 'tachyon-health-card is-ok', badge: 'badge badge-ok' };
    case 'desync':
      return { label: 'PACKET DESYNC (CORE)', cls: 'tachyon-health-card is-ok', badge: 'badge badge-proto' };
    case 'dns':
    case 'custom_dns':
      return { label: 'CUSTOM DNS → DIRECT', cls: 'tachyon-health-card', badge: 'badge badge-proto' };
    case 'hosts':
      return { label: 'STATIC HOSTS → DIRECT', cls: 'tachyon-health-card', badge: 'badge badge-proto' };
    case 'blocked':
    case 'block':
    case 'drop':
      return { label: 'BLOCKED', cls: 'tachyon-health-card is-warn', badge: 'badge badge-danger' };
    case 'local':
      return { label: 'LOCAL LAN', cls: 'tachyon-health-card', badge: 'badge badge-off' };
    case 'unknown':
      return { label: tr('Не определено', 'UNKNOWN'), cls: 'tachyon-health-card is-warn', badge: 'badge badge-off' };
    default:
      return { label: 'DIRECT (WAN)', cls: 'tachyon-health-card', badge: 'badge badge-proto' };
  }
}

function pickExplanation(raw: unknown): string {
  if (!raw) return '';
  if (typeof raw === 'string') return raw;
  const rec = asRecord(raw);
  const lang = typeof document !== 'undefined' ? (document.documentElement?.lang || '').toLowerCase() : 'ru';
  if (lang.startsWith('en')) return asString(rec.en || rec.ru);
  return asString(rec.ru || rec.en);
}

interface StageRow {
  num: number;
  title: string;
  summary: string;
  details: string;
  badge: string;
  badgeCls: string;
}

function buildStageRows(data: JsonRecord): StageRow[] {
  const stages = asRecord(data.stages);
  const rows: StageRow[] = [];
  const s1 = asRecord(stages['1_client_classification']);
  if (Object.keys(s1).length > 0) {
    rows.push({
      num: 1,
      title: tr('Классификация клиента', 'Client Classification'),
      summary: `${asString(s1.client, '—')}${asString(s1.mac) ? ` (${asString(s1.mac)})` : ''}`,
      details: asString(s1.details),
      badge: asBool(s1.is_excluded, false) ? tr('ИСКЛЮЧЁН', 'EXCLUDED') : tr('АКТИВЕН', 'ACTIVE'),
      badgeCls: asBool(s1.is_excluded, false) ? 'badge badge-warn' : 'badge badge-ok',
    });
  }
  const s2 = asRecord(stages['2_target_classification']);
  if (Object.keys(s2).length > 0) {
    rows.push({
      num: 2,
      title: tr('Классификация цели', 'Target Classification'),
      summary: `${asString(s2.target)}:${asNumber(s2.port, 443)} (${asString(s2.proto, 'tcp').toUpperCase()})`,
      details: asString(s2.details),
      badge: asString(s2.target_type, 'host').toUpperCase(),
      badgeCls: asBool(s2.is_private_ip, false) ? 'badge badge-off' : 'badge badge-proto',
    });
  }
  const s3 = asRecord(stages['3_section_matching']);
  if (Object.keys(s3).length > 0) {
    const action = asString(s3.action, 'direct');
    rows.push({
      num: 3,
      title: tr('Совпадение секции', 'Section Matching'),
      summary: `${asString(s3.section_label || s3.matched_section, tr('Правило по умолчанию', 'Default rule'))} — ${asString(s3.rule_type)}: ${asString(s3.rule_value)}`,
      details: asString(s3.details),
      badge: action.toUpperCase(),
      badgeCls: s3.matched_section ? (action === 'unknown' ? 'badge badge-off' : action === 'dns' || action === 'hosts' ? 'badge badge-proto' : 'badge badge-ok') : 'badge badge-off',
    });
  }
  const s4 = asRecord(stages['4_dns_decision']);
  if (Object.keys(s4).length > 0) {
    const mode = asString(s4.mode, 'direct');
    const resMode = asString(s4.dns_resolution ?? data.dns_resolution);
    const resLabel = resMode === 'remote_proxy' ? tr('На удалённом прокси', 'Remote proxy') : resMode === 'local' ? tr('Локально', 'Local') : resMode === 'direct_ip' ? 'Direct IP' : '';
    const parts = [
      asString(s4.dns_upstream || s4.resolver || mode),
      resLabel ? `(${resLabel})` : '',
      asString(s4.fake_ip) ? `FakeIP: ${asString(s4.fake_ip)}` : '',
      asString(s4.resolved_ip) ? `IP: ${asString(s4.resolved_ip)}` : '',
    ].filter(Boolean);
    rows.push({
      num: 4,
      title: tr('Решение DNS', 'DNS Resolution'),
      summary: parts.join(' · '),
      details: asString(s4.details),
      badge: mode.toUpperCase(),
      badgeCls: mode === 'fakeip' || mode === 'tachyon_dns' ? 'badge badge-ok' : mode === 'custom_dns' || mode === 'dns' || mode === 'hosts' ? 'badge badge-proto' : 'badge badge-off',
    });
  }
  const s5 = asRecord(stages['5_nftables_interception']);
  if (Object.keys(s5).length > 0) {
    const tbl = asString(s5.table);
    const s5Name = asString(s5.name);
    const fwTitle =
      s5Name && s5Name !== 'nftables_interception' && s5Name !== 'iptables_interception'
        ? s5Name
        : tbl.toLowerCase().includes('iptables')
          ? 'Firewall (iptables)'
          : 'Firewall (nftables)';
    rows.push({
      num: 5,
      title: fwTitle,
      summary: `${tbl} / ${asString(s5.chain)} → ${asString(s5.action)}`,
      details: asString(s5.details),
      badge: asBool(s5.intercepted, false) ? tr('ПЕРЕХВАТ', 'INTERCEPTED') : tr('МИМО', 'BYPASS'),
      badgeCls: asBool(s5.intercepted, false) ? 'badge badge-ok' : 'badge badge-off',
    });
  }
  const s6 = asRecord(stages['6_policy_routing']);
  if (Object.keys(s6).length > 0) {
    const tbl = asString(s6.table);
    const isTun = tbl.includes('tun');
    const isTproxy = tbl.includes('100') || tbl.includes('tachyon');
    rows.push({
      num: 6,
      title: 'Policy Routing',
      summary: `${tr('Таблица', 'Table')}: ${tbl} (${asString(s6.route)})`,
      details: asString(s6.details),
      badge: isTun ? 'TUN' : isTproxy ? 'TPROXY LO' : 'MAIN WAN',
      badgeCls: isTun || isTproxy ? 'badge badge-proto' : 'badge badge-off',
    });
  }
  const s7 = asRecord(stages['7_engine_outbound']);
  if (Object.keys(s7).length > 0) {
    const groupTag = asString(s7.group_tag);
    const summary = groupTag
      ? `${asString(s7.engine)} → ${groupTag} → ${asString(s7.selected_node)}${asString(s7.node_type) ? ` (${asString(s7.node_type)})` : ''}`
      : `${asString(s7.engine)} → ${asString(s7.selected_node)}`;
    rows.push({
      num: 7,
      title: tr('Выход ядра', 'Engine Outbound'),
      summary,
      details: asString(s7.details),
      badge: asString(s7.node_type || s7.outbound_tag || s7.engine).toUpperCase(),
      badgeCls: s7.engaged === false ? 'badge badge-off' : 'badge badge-ok',
    });
  }
  return rows;
}

interface PreflightWarningItem {
  text?: string;
  target?: string;
  undetermined?: boolean;
  reason?: string;
}

function formatBoostCountdown(remainingSecs: number): string {
  const s = Math.max(0, Math.floor(remainingSecs));
  const mm = Math.floor(s / 60);
  const ss = s % 60;
  return `${String(mm).padStart(2, '0')}:${String(ss).padStart(2, '0')}`;
}

function isQosPresetActive(
  activeProfile: string,
  boostDurationMins: number,
  remainingSecs: number,
  presetProfile: string,
  presetMins: number,
): boolean {
  const normActive = (activeProfile || 'normal').trim().toLowerCase();
  const normPreset = (presetProfile || '').trim().toLowerCase();
  if (normActive !== normPreset) return false;
  if (normActive !== 'boost') return true;
  if (boostDurationMins === presetMins) {
    return boostDurationMins > 0 || remainingSecs === 0;
  }
  return false;
}

function RouteExplainModalContent({ modalId, options }: { modalId: string; options?: RouteExplainModalOptions }) {
  const storeDevices = useAppSelector((s) => s.store?.devices);
  const storeRegistry = useAppSelector((s) => s.store?.device_registry);
  const liveLanDevices = useAppSelector((s) => asRecord(s.bootstrap?.live).lan_devices);

  const [mode, setMode] = useState<'route' | 'device'>(options?.initialTab ?? 'route');
  const [clientIp, setClientIp] = useState(options?.initialClientIp ?? '192.168.1.100');
  const [target, setTarget] = useState(options?.initialTarget ?? 'instagram.com');
  const [port, setPort] = useState('443');
  const [protocol, setProtocol] = useState<'tcp' | 'udp'>('tcp');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [routeResult, setRouteResult] = useState<JsonRecord | null>(null);
  const [deviceResult, setDeviceResult] = useState<JsonRecord | null>(null);
  const [preflightWarnings, setPreflightWarnings] = useState<PreflightWarningItem[]>([]);
  const [netDevices, setNetDevices] = useState<Array<{ ip: string; name: string }>>([]);
  const [qosSaving, setQosSaving] = useState(false);
  const [boostRemaining, setBoostRemaining] = useState(0);
  const boostTimerRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const runTraceRef = useRef<(opts?: { tab?: 'route' | 'device'; clientIp?: string }) => Promise<void>>(async () => {});

  useEffect(() => {
    let active = true;
    void endpoints.diagnostics
      .configPlan()
      .then((raw) => {
        if (!active) return;
        const plan = asRecord(raw);
        const list: PreflightWarningItem[] = [];
        for (const w of asArray(plan.warnings).slice(0, 6)) {
          const text = asString(w);
          if (text) list.push({ text });
        }
        for (const rw of asArray(plan.route_warnings).slice(0, 6)) {
          const r = asRecord(rw);
          const text = `[${asString(r.code)}] ${asString(r.section_id)} ← ${asString(r.shadowed_by)}${asString(r.sample) ? ` (${asString(r.sample)})` : ''}`;
          list.push({ text });
        }
        for (const d of asArray(plan.route_regressions).slice(0, 6)) {
          const dr = asRecord(d);
          const targetStr = asString(dr.target);
          const reason = asString(dr.reason);
          if (targetStr || reason) {
            list.push({ target: targetStr, undetermined: asBool(dr.undetermined, false), reason });
          }
        }
        setPreflightWarnings(list);
      })
      .catch(() => {
        // Optional preflight banner must never interrupt tracing.
      });
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    void endpoints.devices
      .networkInterfaces()
      .then((raw) => {
        if (!active) return;
        const data = asRecord(raw);
        const found: Array<{ ip: string; name: string }> = [];
        for (const c of asArray(data.clients)) {
          const rec = asRecord(c);
          const ip = asString(rec.ip).trim();
          const name = asString(rec.hostname || rec.name).trim();
          if (ip) found.push({ ip, name });
        }
        for (const l of asArray(data.raw_leases)) {
          const rec = asRecord(l);
          const ip = asString(rec.ipaddr || rec.ip).trim();
          const name = asString(rec.hostname).trim();
          if (ip) found.push({ ip, name });
        }
        const hints = asRecord(data.host_hints);
        for (const [k, v] of Object.entries(hints)) {
          const hint = asRecord(v);
          const ipAddrs = asArray(hint.ipaddrs).map((x) => asString(x).trim()).filter(Boolean);
          const ip = ipAddrs[0] ?? (k.includes('.') ? k : '');
          const name = asString(hint.name).trim();
          if (ip) found.push({ ip, name });
        }
        setNetDevices(found);
      })
      .catch(() => {
        // Optional known-device discovery must not block manual trace input.
      });
    return () => {
      active = false;
    };
  }, []);

  const knownDeviceOptions = useMemo(() => {
    const byIp = new Map<string, string>();
    const addDevice = (ipRaw: unknown, nameRaw: unknown) => {
      const ip = asString(ipRaw).trim();
      if (!ip) return;
      const name = asString(nameRaw).trim();
      if (!byIp.has(ip) || (name && !byIp.get(ip))) {
        byIp.set(ip, name);
      }
    };
    for (const d of asArray(storeDevices)) {
      const rec = asRecord(d);
      addDevice(rec.ip, rec.custom_name || rec.name || rec.hostname);
    }
    for (const [regIp, rawMeta] of Object.entries(asRecord(storeRegistry))) {
      const meta = asRecord(rawMeta);
      addDevice(regIp, meta.custom_name || meta.name || meta.hostname);
    }
    for (const d of asArray(liveLanDevices)) {
      const rec = asRecord(d);
      addDevice(rec.ip, rec.custom_name || rec.name || rec.hostname);
    }
    for (const d of netDevices) {
      addDevice(d.ip, d.name);
    }
    const devResultIp = asString(deviceResult?.ip).trim();
    if (devResultIp) {
      const devRec = asRecord(deviceResult?.device);
      addDevice(devResultIp, devRec.custom_name || devRec.hostname);
    }
    return Array.from(byIp.entries())
      .map(([ip, name]) => ({
        value: ip,
        label: name && name !== ip ? `${name} (${ip})` : ip,
      }))
      .sort((a, b) => a.label.localeCompare(b.label));
  }, [storeDevices, storeRegistry, liveLanDevices, netDevices, deviceResult]);

  const runTrace = useCallback(async (override?: { target?: string; port?: number; proto?: 'tcp' | 'udp'; tab?: 'route' | 'device'; clientIp?: string }) => {
    const activeMode = override?.tab ?? mode;
    const tgt = (override?.target ?? target).trim();
    const prt = override?.port ?? Math.max(1, Math.min(65535, Number(port) || 443));
    const pr = override?.proto ?? protocol;
    const rawClient = (override?.clientIp ?? clientIp).trim();
    if (activeMode === 'route' && !tgt) return;

    setLoading(true);
    setError(null);
    try {
      if (activeMode === 'route') {
        const res = asRecord(await endpoints.diagnostics.routeExplain({ client_ip: rawClient || '192.168.1.100', target: tgt, port: prt, protocol: pr }));
        setRouteResult(res);
      } else {
        const input = rawClient;
        const isMacInput = /^([0-9a-f]{2}:){5}[0-9a-f]{2}$/i.test(input);
        const storeSnap = appStore.getState().store;
        const devices = asArray(storeSnap?.devices).map(asRecord);
        const registryEntries = Object.entries(asRecord(storeSnap?.device_registry));
        const matchedDev = devices.find(
          (d) =>
            (isMacInput && asString(d.mac).toLowerCase() === input.toLowerCase()) ||
            (!isMacInput && input && asString(d.ip) === input),
        );
        const matchedReg = registryEntries.find(([regIp, rawMeta]) => {
          const meta = asRecord(rawMeta);
          return (
            (isMacInput && asString(meta.mac).toLowerCase() === input.toLowerCase()) ||
            (!isMacInput && input && regIp === input)
          );
        });
        const resolvedIp = isMacInput
          ? asString(matchedDev?.ip) || matchedReg?.[0] || ''
          : input;
        const resolvedMac = isMacInput
          ? input
          : asString(matchedDev?.mac) || asString(asRecord(matchedReg?.[1]).mac);
        const payload: Record<string, string> = {};
        if (resolvedIp) payload.ip = resolvedIp;
        if (resolvedMac) payload.mac = resolvedMac;
        if (!payload.ip && !payload.mac) {
          setError(tr('Укажите IP или MAC адрес устройства', 'Enter a device IP or MAC address'));
          return;
        }
        const res = asRecord(await endpoints.diagnostics.deviceTrace(payload));
        setDeviceResult(res);
      }
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка', 'Error')));
    } finally {
      setLoading(false);
    }
  }, [mode, clientIp, target, port, protocol]);
  runTraceRef.current = runTrace;

  useEffect(() => {
    if (boostTimerRef.current !== null) {
      clearInterval(boostTimerRef.current);
      boostTimerRef.current = null;
    }
    const qos = asRecord(deviceResult?.qos);
    const activeQos = asString(qos.profile || qos.tier || qos.status).toLowerCase();
    const initialRem = asNumber(qos.remaining_secs, 0);
    setBoostRemaining(initialRem);
    if (mode !== 'device' || activeQos !== 'boost' || initialRem <= 0) return;

    const targetIp = asString(deviceResult?.ip, clientIp.trim());
    boostTimerRef.current = setInterval(() => {
      setBoostRemaining((prev) => {
        if (prev <= 1) {
          if (boostTimerRef.current !== null) {
            clearInterval(boostTimerRef.current);
            boostTimerRef.current = null;
          }
          if (targetIp) void runTraceRef.current({ tab: 'device', clientIp: targetIp });
          return 0;
        }
        return prev - 1;
      });
    }, 1000);
    return () => {
      if (boostTimerRef.current !== null) {
        clearInterval(boostTimerRef.current);
        boostTimerRef.current = null;
      }
    };
  }, [deviceResult, mode]);

  const applyQos = async (ip: string, profile: string, durationMinutes = 0) => {
    if (!ip) return;
    setQosSaving(true);
    try {
      const res = asRecord(await endpoints.devices.saveQos({ ip, profile, duration_minutes: durationMinutes }));
      if (res.ok === false || res.success === false) {
        showToast(asString(res.error, tr('Не удалось применить QoS', 'Failed to apply QoS')), 'error');
        return;
      }
      showToast(
        tr(`QoS обновлён (${ip}: ${asString(res.qos_profile, profile)})`, `QoS updated (${ip}: ${asString(res.qos_profile, profile)})`),
        'success',
      );
      await runTrace({ tab: 'device', clientIp: ip });
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка применения QoS', 'QoS update failed')), 'error');
    } finally {
      setQosSaving(false);
    }
  };

  useEffect(() => {
    void runTrace({ tab: options?.initialTab ?? 'route' });
    // Auto-run trace on modal open.
  }, []);

  const stageRows = routeResult ? buildStageRows(routeResult) : [];
  const legacySteps = asArray(routeResult?.trace_steps ?? routeResult?.steps).map((s) => asString(s)).filter(Boolean);
  const verdict = verdictMeta(asString(routeResult?.verdict ?? routeResult?.action, 'direct'));
  const eng = asRecord(routeResult?.engine_route_check);
  const matchedRule = asRecord(routeResult?.matched_rule);

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="modal-tabs" role="tablist">
        <button type="button" role="tab" aria-selected={mode === 'route'} class={`modal-tab${mode === 'route' ? ' active' : ''}`} onClick={() => setMode('route')}>
          {tr('Маршрут пакета', 'Route Explain')}
        </button>
        <button type="button" role="tab" aria-selected={mode === 'device'} class={`modal-tab${mode === 'device' ? ' active' : ''}`} onClick={() => setMode('device')}>
          {tr('Трассировка устройства', 'Device Trace')}
        </button>
      </div>

      <div class="card ty-stack" style={{ gap: '10px', padding: '12px' }}>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px', alignItems: 'flex-end' }}>
          {mode === 'route' && (
            <label class="ty-fuzzer-field" style={{ flex: '2 1 180px' }}>
              <span class="ty-fuzzer-label">{tr('Цель (Домен / IP / URL)', 'Target (Domain / IP / URL)')}</span>
              <input
                type="text"
                class="ty-input"
                value={target}
                onInput={(e) => setTarget((e.currentTarget as HTMLInputElement).value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault();
                    void runTrace();
                  }
                }}
              />
            </label>
          )}
          {(mode === 'device' || mode === 'route') && (
            <label class="ty-fuzzer-field" style={{ flex: '1 1 190px' }}>
              <span class="ty-fuzzer-label">{tr('Устройство', 'Known device')}</span>
              <Select
                value={knownDeviceOptions.some((o) => o.value === clientIp.trim()) ? clientIp.trim() : ''}
                options={[
                  { value: '', label: tr('— Выберите устройство —', '— Select device —') },
                  ...knownDeviceOptions,
                ]}
                onChange={(val) => {
                  if (!val) return;
                  setClientIp(val);
                  if (mode === 'device') void runTrace({ tab: 'device', clientIp: val });
                }}
              />
            </label>
          )}
          <label class="ty-fuzzer-field" style={{ flex: '1 1 140px' }}>
            <span class="ty-fuzzer-label">{tr('IP / MAC клиента', 'Client IP / MAC')}</span>
            <input type="text" class="ty-input" value={clientIp} onInput={(e) => setClientIp((e.currentTarget as HTMLInputElement).value)} />
          </label>
          {mode === 'route' && (
            <>
              <label class="ty-fuzzer-field" style={{ flex: '0 0 80px' }}>
                <span class="ty-fuzzer-label">{tr('Порт', 'Port')}</span>
                <input type="number" class="ty-input" value={port} min={1} max={65535} onInput={(e) => setPort((e.currentTarget as HTMLInputElement).value)} />
              </label>
              <label class="ty-fuzzer-field" style={{ flex: '0 0 86px' }}>
                <span class="ty-fuzzer-label">{tr('Протокол', 'Protocol')}</span>
                <select class="ty-select" value={protocol} onChange={(e) => setProtocol((e.currentTarget as HTMLSelectElement).value as 'tcp' | 'udp')}>
                  <option value="tcp">TCP</option>
                  <option value="udp">UDP</option>
                </select>
              </label>
            </>
          )}
          <button type="button" class="btn btn-primary btn-sm" disabled={loading} onClick={() => void runTrace()}>
            {loading ? tr('Трассировка...', 'Tracing...') : tr('Проверить', 'Trace Route')}
          </button>
        </div>

        {mode === 'route' && (
          <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px', alignItems: 'center' }}>
            <span class="ty-muted" style={{ fontSize: '11.5px' }}>{tr('Пресеты:', 'Quick presets:')}</span>
            {ROUTE_PRESETS.map((p) => (
              <button
                key={p.label}
                type="button"
                class="btn btn-sm"
                onClick={() => {
                  setTarget(p.target);
                  setPort(String(p.port));
                  setProtocol(p.proto);
                  void runTrace({ target: p.target, port: p.port, proto: p.proto, tab: 'route' });
                }}
              >
                {p.label} ({p.port}/{p.proto.toUpperCase()})
              </button>
            ))}
          </div>
        )}
      </div>

      {preflightWarnings.length > 0 && (
        <div class="tachyon-health-card is-warn" style={{ flexDirection: 'column', alignItems: 'flex-start', fontSize: '12px' }}>
          <strong>{tr('Конфликты маршрутизации (preflight)', 'Preflight route conflicts')}</strong>
          <ul style={{ margin: '4px 0 0 18px', padding: 0 }}>
            {preflightWarnings.map((w, idx) => (
              <li key={idx}>
                {w.target ? (
                  <>
                    <strong>{w.target}: </strong>
                    {w.undetermined && (
                      <span class="badge badge-off" style={{ marginRight: '4px' }}>
                        {tr('Не определено', 'Undetermined')}
                      </span>
                    )}
                    <span>{w.reason}</span>
                  </>
                ) : (
                  w.text
                )}
              </li>
            ))}
          </ul>
        </div>
      )}

      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}

      {mode === 'route' && routeResult && (
        <div class="ty-stack" style={{ gap: '10px' }}>
          <div class={verdict.cls} style={{ flexDirection: 'column', alignItems: 'stretch', gap: '6px' }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
              <div style={{ display: 'flex', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
                <span class={verdict.badge}>{verdict.label}</span>
                <strong>{clientIp || '192.168.1.100'} → {asString(asRecord(routeResult.query).target, target)}:{asNumber(asRecord(routeResult.query).port, Number(port) || 443)} ({asString(asRecord(routeResult.query).proto, protocol).toUpperCase()})</strong>
              </div>
              {asString(matchedRule.value) && (
                <span class="ty-muted" style={{ fontSize: '12px' }}>
                  {tr('Правило:', 'Matched rule:')} {asString(matchedRule.type)} ({asString(matchedRule.value)})
                </span>
              )}
            </div>
            {(pickExplanation(routeResult.explanation) || asString(routeResult.matched_reason)) && (
              <div style={{ fontSize: '12px' }}>{pickExplanation(routeResult.explanation) || asString(routeResult.matched_reason)}</div>
            )}
          </div>

          {stageRows.length > 0 ? (
            <div class="ty-table-scroll">
              <table class="ty-table" style={{ fontSize: '12px' }}>
                <thead>
                  <tr>
                    <th>#</th>
                    <th>{tr('Этап', 'Stage')}</th>
                    <th>{tr('Решение и детали', 'Decision & Details')}</th>
                    <th style={{ textAlign: 'center' }}>{tr('Статус', 'State')}</th>
                  </tr>
                </thead>
                <tbody>
                  {stageRows.map((row) => (
                    <tr key={row.num}>
                      <td style={{ fontWeight: 600 }}>{row.num}</td>
                      <td style={{ fontWeight: 600 }}>{row.title}</td>
                      <td>
                        <div><code>{row.summary}</code></div>
                        {row.details && <div class="ty-muted" style={{ fontSize: '11px', marginTop: '2px' }}>{row.details}</div>}
                      </td>
                      <td style={{ textAlign: 'center' }}><span class={row.badgeCls}>{row.badge}</span></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : legacySteps.length > 0 && (
            <ol style={{ margin: '0 0 0 18px', padding: 0, fontSize: '12.5px', display: 'flex', flexDirection: 'column', gap: '4px' }}>
              {legacySteps.map((st, idx) => <li key={idx}>{st}</li>)}
            </ol>
          )}

          {(asString(eng.outbound) || asString(eng.action)) && (() => {
            const stage7 = asRecord(asRecord(routeResult.stages)['7_engine_outbound']);
            const staticOut = asString(routeResult.selected_outbound ?? routeResult.outbound ?? stage7.selected_node);
            const engRuleOut = asString(eng.outbound || eng.action);
            const engOut = asString(eng.effective_outbound || engRuleOut);
            const secId = asString(routeResult.matched_section_id ?? routeResult.matched_section).trim().toLowerCase();
            const expectedTags = new Set(
              [staticOut, asString(routeResult.resolved_outbound), asString(stage7.outbound_tag), asString(routeResult.runtime_outbound_tag)]
                .map((s) => s.trim().toLowerCase())
                .filter(Boolean),
            );
            const engCandidates = [engOut, engRuleOut, ...asArray(eng.outbound_chain).map((x) => asString(x))]
              .map((s) => s.trim().toLowerCase())
              .filter(Boolean);
            const engLower = engOut.trim().toLowerCase();
            const matchesExpected = engCandidates.some(
              (cand) =>
                expectedTags.has(cand) ||
                (Boolean(secId) &&
                  (cand === `sel-${secId}` ||
                    cand === `desync-sec-${secId}` ||
                    cand.startsWith(`bal-${secId}-`))),
            );
            const mismatch = Boolean(staticOut && engOut) && !matchesExpected && engLower !== 'direct';
            const probe = asRecord(eng.probe);
            const fmtProbe = (label: string, raw: unknown) => {
              if (!raw || typeof raw !== 'object') return '';
              const p = asRecord(raw);
              return asBool(p.ok, false)
                ? `${label}: OK (${asNumber(p.delay, 0)} ms)`
                : `${label}: FAIL (${asString(p.error, 'error')})`;
            };
            const probeParts = (
              [
                [tr('Маршрут', 'Routed'), probe.routed],
                [tr('Прямой', 'Direct'), probe.direct],
                [tr('Прокси', 'Proxy'), probe.proxy],
              ] as Array<[string, unknown]>
            )
              .map(([lbl, v]) => fmtProbe(lbl, v))
              .filter(Boolean);
            const dstIps = asArray(eng.destination_addresses).map((x) => asString(x)).filter(Boolean);
            const engDnsRes = asString(eng.dns_resolution);
            const engMeta = [
              asString(eng.dns_upstream) && `DNS: ${asString(eng.dns_upstream)}`,
              asString(eng.fake_ip) && `FakeIP: ${asString(eng.fake_ip)}`,
              dstIps.length > 0 && `IPs: ${dstIps.join(', ')}`,
              engDnsRes === 'remote_proxy'
                ? tr('Домен разрешается на стороне удалённого прокси', 'Domain resolution occurs on the remote proxy side')
                : engDnsRes === 'local'
                  ? tr('Домен разрешён локально', 'Domain resolved locally')
                  : '',
            ].filter(Boolean);
            return (
              <div class={`tachyon-health-card ${mismatch ? 'is-warn' : ''}`} style={{ flexDirection: 'column', alignItems: 'flex-start', gap: '4px', fontSize: '12px' }}>
                <strong>
                  {tr('Живая проверка ядра (tachyon-core)', 'Live core check (tachyon-core)')}
                  {asString(eng.matched_rule) ? ` — ${asString(eng.matched_rule)}${asString(eng.rule_evidence) ? ` (${asString(eng.rule_evidence)})` : ''}` : ''}
                </strong>
                <div>
                  {tr('Фактический выход:', 'Actual outbound:')} <code>{engOut}</code>
                  {asString(eng.outbound_type) ? ` (${asString(eng.outbound_type)})` : ''}
                </div>
                {engMeta.length > 0 && <div class="ty-muted">{engMeta.join(' · ')}</div>}
                {probeParts.length > 0 && <div class="mono ty-muted" style={{ fontSize: '11px' }}>{probeParts.join(' · ')}</div>}
                {mismatch && (
                  <div style={{ fontWeight: 600, color: 'var(--warn)' }}>
                    {tr(
                      'Статическая модель и выход ядра различаются — проверьте правила и DNS-кэш.',
                      'Static simulation differs from live outbound — check rules and DNS cache.',
                    )}
                  </div>
                )}
              </div>
            );
          })()}

          {(asString(routeResult.trace_kind ?? eng.trace_kind) === 'simulation' || Array.isArray(routeResult.live_only_fields)) && (
            <div class="ty-muted" style={{ fontSize: '11px', padding: '6px 8px', border: '1px dashed var(--border)', borderRadius: '6px' }}>
              {tr(
                `Симуляция без реального трафика. Живые поля (${asArray(routeResult.live_only_fields).map(String).join(', ') || 'fake_ip, resolved_ip'}) доступны в Мониторинге.`,
                `Simulation without live traffic. Live-only fields (${asArray(routeResult.live_only_fields).map(String).join(', ') || 'fake_ip, resolved_ip'}) appear in Monitoring.`,
              )}
            </div>
          )}
        </div>
      )}

      {mode === 'device' && deviceResult && (() => {
        const dev = asRecord(deviceResult.device);
        const qos = asRecord(deviceResult.qos);
        const conns = asRecord(deviceResult.connections);
        const matchedSections = asArray(deviceResult.matched_sections).map(asRecord);
        const byOutbound = Object.entries(asRecord(conns.by_outbound));
        const byOutboundLabels = asRecord(conns.by_outbound_labels);
        const sample = asArray(conns.sample).map(asRecord);
        const events = asArray(deviceResult.events).map(asRecord);
        const deviceIp = asString(deviceResult.ip, clientIp.trim());
        const activeQos = asString(qos.profile || qos.tier || qos.status, asBool(qos.active ?? qos.enabled, false) ? 'on' : 'normal').toLowerCase();
        const baseQos = asString(qos.base_profile).toLowerCase();
        const boostDurationMins = asNumber(qos.boost_duration_mins, 0);
        const qosSuffix = activeQos === 'boost'
          ? `${boostRemaining > 0 ? ` (${formatBoostCountdown(boostRemaining)})` : ` (${tr('постоянно', 'permanent')})`}${baseQos && baseQos !== 'boost' ? ` → ${baseQos}` : ''}`
          : '';
        const qosRuntime = asRecord(qos.runtime);
        const hasQosRuntime = Object.keys(qosRuntime).length > 0;
        const qosPresets = [
          { label: tr('Обычный', 'Normal'), profile: 'normal', mins: 0 },
          { label: tr('Игры', 'Gaming'), profile: 'gaming', mins: 0 },
          { label: tr('Фон', 'Bulk'), profile: 'bulk', mins: 0 },
          { label: 'Boost', profile: 'boost', mins: 0 },
          { label: tr('Boost 15м', 'Boost 15m'), profile: 'boost', mins: 15 },
          { label: tr('Boost 30м', 'Boost 30m'), profile: 'boost', mins: 30 },
          { label: tr('Boost 60м', 'Boost 60m'), profile: 'boost', mins: 60 },
        ];
        return (
          <div class="ty-stack" style={{ gap: '10px', fontSize: '12.5px' }}>
            <div class="ty-kpi-strip">
              <div class="ty-kpi-tile"><small>{tr('Устройство', 'Device')}</small><strong style={{ fontSize: '13px' }}>{asString(dev.custom_name || dev.hostname || deviceResult.ip, '—')}</strong></div>
              <div class="ty-kpi-tile"><small>IP</small><strong style={{ fontSize: '13px' }}>{deviceIp || '—'}</strong></div>
              <div class="ty-kpi-tile"><small>MAC</small><strong style={{ fontSize: '13px' }}><code>{asString(dev.mac, '—')}</code></strong></div>
              <div class="ty-kpi-tile"><small>QoS</small><strong style={{ fontSize: '13px' }}>{`${activeQos}${qosSuffix}`}</strong></div>
              <div class="ty-kpi-tile"><small>{tr('Соединения', 'Connections')}</small><strong style={{ fontSize: '13px' }}>{asNumber(conns.total, 0)} (T:{asNumber(conns.tcp_count, 0)} U:{asNumber(conns.udp_count, 0)})</strong></div>
            </div>

            <div class="card ty-stack" style={{ gap: '8px', padding: '10px 12px' }}>
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
                {qosPresets.map((preset) => {
                  const isCurrent = isQosPresetActive(activeQos, boostDurationMins, boostRemaining, preset.profile, preset.mins);
                  return (
                    <button
                      key={`${preset.profile}-${preset.mins}`}
                      type="button"
                      class={`btn btn-sm${isCurrent ? ' btn-primary' : ''}`}
                      disabled={qosSaving || !deviceIp}
                      onClick={() => void applyQos(deviceIp, preset.profile, preset.mins)}
                    >
                      {preset.label}
                    </button>
                  );
                })}
              </div>
              {hasQosRuntime && (
                <div class={asBool(qosRuntime.dscp_only, false) ? 'ty-muted' : ''} style={{ fontSize: '12px', color: asBool(qosRuntime.dscp_only, false) ? undefined : 'var(--ok)' }}>
                  {asBool(qosRuntime.dscp_only, false)
                    ? tr(
                        'Режим DSCP-маркировки: пакеты размечаются правилами nftables (для шейпинга/CAKE включите SQM в настройках при наличии tc).',
                        'DSCP marking mode: packets are marked via nftables (enable SQM in settings with tc installed for CAKE/fq_codel shaping).',
                      )
                    : tr(
                        `SQM активен (${asString(qosRuntime.mode) === 'sqm_cake' ? 'CAKE diffserv' : 'fq_codel'})`,
                        `SQM active (${asString(qosRuntime.mode) === 'sqm_cake' ? 'CAKE diffserv' : 'fq_codel'})`,
                      )}
                </div>
              )}
            </div>

            {(() => {
              const interfaces = asArray(deviceResult.interfaces ?? dev.interfaces).map((x) => asString(x)).filter(Boolean);
              const schedule = asString(deviceResult.schedule ?? dev.schedule);
              const schedules = asArray(deviceResult.schedules).map((x) => {
                const sr = asRecord(x);
                return asString(sr.name || sr.label || x);
              }).filter(Boolean);
              const bypass = asBool(deviceResult.bypass ?? dev.bypass ?? asRecord(deviceResult.client).is_excluded, false);
              if (interfaces.length === 0 && !schedule && schedules.length === 0 && !bypass) return null;
              return (
                <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }} data-device-trace-tags>
                  {bypass && (
                    <span class="badge badge-warn">{tr('Прямой маршрут (bypass)', 'Direct bypass')}</span>
                  )}
                  {interfaces.map((iface) => (
                    <span key={`if-${iface}`} class="badge badge-off">{tr('Интерфейс:', 'Interface:')} {iface}</span>
                  ))}
                  {schedule && (
                    <span class="badge badge-proto">{tr('Расписание:', 'Schedule:')} {schedule}</span>
                  )}
                  {schedules.map((sch) => (
                    <span key={`sch-${sch}`} class="badge badge-proto">{tr('Расписание:', 'Schedule:')} {sch}</span>
                  ))}
                </div>
              );
            })()}

            <div class="ty-stack" style={{ gap: '4px' }}>
              <strong style={{ fontSize: '12.5px' }}>{tr('Совпавшие секции маршрутизации', 'Matched routing sections')}</strong>
              {matchedSections.length > 0 ? (
                <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
                  {matchedSections.map((sec, idx) => (
                    <span key={asString(sec.id, String(idx))} class="badge badge-proto">
                      {`${asString(sec.label || sec.name || sec.id, '—')} (${asString(sec.action, '—')} · ${asString(sec.scope, 'global')})`}
                    </span>
                  ))}
                </div>
              ) : (
                <span class="ty-muted" style={{ fontSize: '12px' }}>
                  {tr('Нет совпадающих секций', 'No matching sections')}
                </span>
              )}
            </div>

            {byOutbound.length > 0 && (
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
                {byOutbound.map(([tag, cnt]) => <span key={tag} class="badge badge-ok">{asString(byOutboundLabels[tag], tag)}: {asNumber(cnt, 0)}</span>)}
              </div>
            )}
            {sample.length > 0 && (
              <div class="ty-table-scroll">
                <table class="ty-table" style={{ fontSize: '12px' }}>
                  <thead><tr><th>{tr('Хост', 'Host')}</th><th>{tr('Протокол', 'Proto')}</th><th>{tr('Маршрут', 'Outbound')}</th><th>{tr('Правило', 'Rule')}</th></tr></thead>
                  <tbody>
                    {sample.map((r, idx) => {
                      const hostVal = asString(r.host || r.dst_ip, '—');
                      const portStr = asString(r.port);
                      const dnsInfoParts: string[] = [];
                      if (asString(r.fake_ip)) dnsInfoParts.push(`FakeIP: ${asString(r.fake_ip)}`);
                      else if (asString(r.dst_ip) && asString(r.dst_ip) !== asString(r.host)) dnsInfoParts.push(`IP: ${asString(r.dst_ip)}`);
                      if (asString(r.dns_upstream)) dnsInfoParts.push(`DNS: ${asString(r.dns_upstream)}`);
                      if (asString(r.resolved_ip) && asString(r.resolved_ip) !== asString(r.dst_ip)) dnsInfoParts.push(`Resolved: ${asString(r.resolved_ip)}`);
                      else if (asString(r.dns_resolution) === 'remote_proxy') dnsInfoParts.push(tr('DNS: на стороне прокси', 'DNS: remote proxy'));
                      const rawTag = asString(r.outbound, '—');
                      const outLabel = asString(r.outbound_label) || (rawTag !== '—' ? asString(byOutboundLabels[rawTag], rawTag) : '—');
                      const finalNode = asString(r.final_node).trim();
                      const outPrimary = finalNode && finalNode !== outLabel ? `${outLabel} → ${finalNode}` : outLabel;
                      const chains = asArray(r.chains).map((c) => asString(c)).filter(Boolean);
                      const outTitle = chains.length > 0 ? chains.join(' → ') : rawTag;
                      return (
                        <tr key={asString(r.id, String(idx))}>
                          <td>
                            <div>{`${hostVal}${portStr ? `:${portStr}` : ''}`}</div>
                            {dnsInfoParts.length > 0 && (
                              <div class="ty-muted" style={{ fontSize: '11px' }}>{dnsInfoParts.join(' · ')}</div>
                            )}
                          </td>
                          <td>{asString(r.network, 'tcp').toUpperCase()}</td>
                          <td title={outTitle}>{outPrimary}</td>
                          <td class="ty-muted">{asString(r.rule, '—')}</td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
            {events.length > 0 && (
              <pre class="logs-box" style={{ maxHeight: '130px', fontSize: '11.5px', margin: 0 }}>
                {events.slice(0, 10).map((ev) => `[${asString(ev.component, 'core')}] ${asString(ev.message, '—')}`).join('\n')}
              </pre>
            )}
          </div>
        );
      })()}

      <ModalActions>
        <button type="button" class="btn btn-sm" disabled={loading} onClick={() => void runTrace()}>
          <IconRefresh size={12} />
          {tr('Повторить трассировку', 'Re-run Trace')}
        </button>
        <button type="button" class="btn btn-primary btn-sm" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openRouteExplainModal(options?: RouteExplainModalOptions): void {
  const modalId = 'diag-route-explain';
  openModal({
    id: modalId,
    title: tr('Анализатор решений маршрутизации', 'Route Decision Explainer'),
    size: 'xl',
    content: <RouteExplainModalContent modalId={modalId} options={options} />,
  });
}
