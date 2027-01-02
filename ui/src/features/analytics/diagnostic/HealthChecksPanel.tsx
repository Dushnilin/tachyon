import { useCallback, useMemo, useRef, useState } from 'preact/hooks';
import { ApiError } from '../../../api/client';
import { endpoints } from '../../../api/endpoints';
import { confirmDialog } from '../../../components/ConfirmDialog';
import {
  IconActivity,
  IconCheck,
  IconRefresh,
  IconSearch,
  IconWarning,
  IconWrench,
} from '../../../components/Icons';
import { tr } from '../../../i18n';
import { appStore, useAppSelector } from '../../../store/appStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';
import { DiagnosticCheckCard } from './DiagnosticCheckCard';
import { updateDiagnosticsModalSnapshot, type DiagnosticCheckCardModel } from './diagnosticsModalState';
import { openDiagnosticsModal } from './RoutingModals';

interface DoctorFindingItem {
  id: string;
  severity: string;
  title: string;
  detail: string;
  quickFixId: string;
  quickFixLabel: string;
  riskTier: string;
}

function buildIdleChecks(fwLabel: string): DiagnosticCheckCardModel[] {
  const notRunning = tr('Не запущено', 'Not running');
  const suffix = tr('проверки', 'checks');
  return [
    { id: 'dns', label: `DNS ${suffix}`, status: 'idle', detail: notRunning, items: [] },
    { id: 'core', label: `Tachyon Core ${suffix}`, status: 'idle', detail: notRunning, items: [] },
    { id: 'inbounds', label: `Inbounds ${suffix}`, status: 'idle', detail: notRunning, items: [] },
    { id: 'nft', label: `${fwLabel} ${suffix}`, status: 'idle', detail: notRunning, items: [] },
    { id: 'outbounds', label: `Outbounds ${suffix}`, status: 'idle', detail: notRunning, items: [] },
    { id: 'fakeip', label: `FakeIP ${suffix}`, status: 'idle', detail: notRunning, items: [] },
  ];
}

export function HealthChecksPanel({
  onOpenDoctor,
  onOpenAiDoctor,
}: {
  onOpenDoctor?: (runFixOnOpen?: boolean) => void;
  onOpenAiDoctor?: () => void;
}) {
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const storeSettings = useAppSelector((s) => s.store?.settings);

  const fwBackend = asString(asRecord(bootstrap?.system).firewall_backend, 'nftables').toLowerCase();
  const fwLabel = fwBackend.includes('iptables') ? 'iptables' : 'Nftables';
  const idleChecks = useMemo(() => buildIdleChecks(fwLabel), [fwLabel]);

  const [checks, setChecks] = useState<DiagnosticCheckCardModel[] | null>(null);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [findings, setFindings] = useState<DoctorFindingItem[]>([]);
  const [activeBackoffs, setActiveBackoffs] = useState(0);
  const [running, setRunning] = useState(false);
  const [hasRun, setHasRun] = useState(false);
  const [fixingId, setFixingId] = useState<string | null>(null);
  const [lastCheckedAt, setLastCheckedAt] = useState('');

  const displayedChecks = checks ?? idleChecks;
  const latestChecksRef = useRef(displayedChecks);
  latestChecksRef.current = displayedChecks;
  const runChecksRef = useRef<() => Promise<void>>(() => Promise.resolve());

  const handleQuickFix = useCallback(async (fixId: string, label?: string, riskTier = 'safe') => {
    if (!fixId) return;
    if (riskTier === 'config_change') {
      const ok = await confirmDialog({
        title: tr('Изменение конфигурации', 'Configuration change'),
        message: tr(`Применить исправление «${label || fixId}»?`, `Apply fix "${label || fixId}"?`),
        confirmLabel: tr('Применить', 'Apply'),
      });
      if (!ok) return;
    }
    setFixingId(fixId);
    try {
      const res = riskTier === 'config_change'
        ? asRecord(await endpoints.diagnostics.doctorFix({ fix_ids: [fixId], allow_config: true }))
        : asRecord(await endpoints.diagnostics.quickFix({ fix_id: fixId }));
      const failed = asArray(res.failed).map(asRecord);
      if (failed.length > 0) {
        showToast(asString(failed[0].error || failed[0].message, tr('Исправление не выполнено', 'Fix failed')), 'warn');
      } else {
        showToast(asString(res.message, tr('Исправление выполнено', 'Fix applied')), asBool(res.ok, true) ? 'success' : 'warn');
      }
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setFixingId(null);
    }
  }, []);

  const openDiagModal = useCallback(
    (opts?: { checks?: DiagnosticCheckCardModel[]; running?: boolean; completedCount?: number; activeCheckLabel?: string; preExpandId?: string }) => {
      openDiagnosticsModal({
        checks: opts?.checks ?? latestChecksRef.current,
        running: opts?.running ?? running,
        completedCount: opts?.completedCount,
        activeCheckLabel: opts?.activeCheckLabel,
        preExpandId: opts?.preExpandId,
        onRunChecks: () => runChecksRef.current(),
        onOpenDoctor,
        onOpenAiDoctor,
        onQuickFix: ((fixId: string, label?: string, riskTier = 'safe') => {
          void handleQuickFix(fixId, label, riskTier).then(() => runChecksRef.current());
        }) as (fixId: string, label?: string) => void,
      });
    },
    [running, onOpenDoctor, onOpenAiDoctor, handleQuickFix],
  );

  const runChecks = useCallback(async () => {
    const suffix = tr('проверки', 'checks');
    const pendingList = buildIdleChecks(fwLabel);
    setRunning(true);
    setHasRun(true);
    const liveResults: DiagnosticCheckCardModel[] = [...pendingList];
    let doneCount = 0;
    const activeNames = new Set(pendingList.map((c) => c.label));
    const push = (
      id: string,
      status: DiagnosticCheckCardModel['status'],
      detail: string,
      items: DiagnosticCheckCardModel['items'] = [],
      quickFix?: DiagnosticCheckCardModel['quickFix'],
      customLabel?: string,
    ) => {
      const idx = liveResults.findIndex((c) => c.id === id);
      const label = customLabel ?? liveResults[idx]?.label ?? `${id} ${suffix}`;
      if (idx >= 0) liveResults[idx] = { id, label, status, detail, items, quickFix };
      activeNames.delete(liveResults[idx]?.label ?? label);
      if (status !== 'skipped') doneCount += 1;
      setChecks([...liveResults]);
      updateDiagnosticsModalSnapshot([...liveResults], true, doneCount, activeNames.values().next().value);
    };
    const fail = (id: string, err: unknown, quickFix?: DiagnosticCheckCardModel['quickFix']) => {
      const rawMsg = extractErrorMessage(err, tUnavail);
      const low = rawMsg.trim().toLowerCase();
      const isNotFound =
        (err instanceof ApiError && err.status === 404) ||
        low === 'not found' ||
        low === 'http 404' ||
        low.includes('404 not found');
      const displayMsg = isNotFound
        ? tr(
            'Эндпоинт диагностики не найден (404) — версия интерфейса не совпадает с запущенным сервисом Tachyon. Обновите страницу (Ctrl+Shift+R) или перезапустите сервис.',
            'Diagnostics endpoint not found (404) — UI version does not match the running Tachyon service. Hard-reload (Ctrl+Shift+R) or restart the service.',
          )
        : rawMsg;
      push(id, 'error', displayMsg, [], quickFix);
    };

    openDiagModal({
      checks: [...liveResults],
      running: true,
      completedCount: 0,
      activeCheckLabel: pendingList[0]?.label,
    });

    const tPass = tr('Проверки пройдены', 'Checks passed');
    const tWarn = tr('Обнаружены проблемы', 'Issues detected');
    const tFail = tr('Проверки не пройдены', 'Checks failed');
    const tUnavail = tr('Недоступно', 'Unavailable');
    const tRestartCore = tr('Перезапустить ядро', 'Restart core');
    const tActive = tr('Активны', 'Active');
    const tMissing = tr('Отсутствуют', 'Missing');
    const row = (key: string, value: string, state: 'ok' | 'warn' | 'error' | 'info' = 'ok') => ({ key, value, state });
    const qf = (id: string, label: string, riskTier = 'safe') => ({ id, label, riskTier });
    const b = (o: Record<string, unknown>, k: string, d = false) => asBool(o[k], d);
    const n = (o: Record<string, unknown>, k: string, d = 0) => asNumber(o[k], d);
    const s = (o: Record<string, unknown>, k: string, d = '') => asString(o[k], d);
    const statusFromItems = (
      list: DiagnosticCheckCardModel['items'],
    ): [DiagnosticCheckCardModel['status'], string] =>
      list.some((i) => i.state === 'error')
        ? ['error', tFail]
        : list.some((i) => i.state === 'warn')
          ? ['warn', tWarn]
          : ['ok', tPass];

    const dnsP = endpoints.diagnostics.dnsAvailable().then(
      (val) => {
        const rec = asRecord(val);
        const dhcpManual = b(rec, 'dont_touch_dhcp');
        const dhcpOk = dhcpManual || b(rec, 'dhcp_config_status');
        const dnsOnRouter = b(rec, 'dns_on_router');
        const bootOk = b(rec, 'bootstrap_dns_status');
        const dnsOk = b(rec, 'dns_status');

        const dnsType = s(rec, 'dns_type', 'udp');
        const bootSrv = s(rec, 'bootstrap_dns_server', '1.1.1.1');
        const bootCnt = n(rec, 'bootstrap_dns_server_count', 1);
        const bootIdx = n(rec, 'bootstrap_dns_server_index');
        const dnsSrv = s(rec, 'dns_server', '1.1.1.1');
        const srvCnt = n(rec, 'dns_server_count', 1);
        const srvIdx = n(rec, 'dns_server_index');

        const items: DiagnosticCheckCardModel['items'] = [];
        if (dnsType === 'doh' || dnsType === 'dot' || bootCnt > 1 || !bootOk) {
          items.push(row(
            bootCnt > 1 ? tr('Активный Bootstrap DNS', 'Active Bootstrap DNS') : 'Bootstrap DNS',
            bootCnt > 1 ? `${bootSrv} (${bootIdx + 1}/${bootCnt})` : bootSrv,
            bootOk ? 'ok' : 'error',
          ));
        }
        items.push(
          row(
            srvCnt > 1 ? tr('Активный основной DNS', 'Active Main DNS') : tr('Основной DNS', 'Main DNS'),
            `${dnsSrv} [${dnsType}]${srvCnt > 1 ? ` (${srvIdx + 1}/${srvCnt})` : ''}`,
            dnsOk ? 'ok' : 'error',
          ),
          row(
            tr('DNS на роутере', 'DNS on router'),
            dnsOnRouter ? s(rec, 'dns_router_label', '127.0.0.1:53 → 127.0.0.42:53') : tr('Не отвечает', 'Not responding'),
            dnsOnRouter ? 'ok' : 'error',
          ),
          row(
            dhcpManual ? tr('DHCP управляется вручную', 'Manual DHCP') : tr('DHCP содержит DNS сервер', 'DHCP has DNS server'),
            dhcpManual ? s(rec, 'dhcp_config_label', 'dont_touch_dhcp=1') : dhcpOk ? s(rec, 'dhcp_config_label', 'dnsmasq → 127.0.0.42#53') : tr('Требует настройки', 'Misconfigured'),
            dhcpOk ? 'ok' : 'error',
          ),
        );

        let pathSuffix = '';
        /* @tachyon-full-only:start */
        const cls = s(rec, 'dns_path_classification');
        if (cls) {
          const clsLow = cls.toLowerCase();
          const fakeipCol = b(rec, 'fakeip_collision');
          const truncBad = clsLow === 'truncated' && rec.dns_path_tcp_fallback_ok === false;
          const pathWarn = fakeipCol || !['ok', 'fakeip_mapped', 'unknown'].includes(clsLow) || truncBad;
          if (pathWarn) pathSuffix = ` (${cls || 'fakeip_collision'})`;
          const fb = rec.dns_path_tcp_fallback_ok;
          items.push(row('DNS Path Doctor', `${cls}${fb === true ? ' (TCP OK)' : fb === false ? ' (TCP fail)' : ''}${fakeipCol ? ' (FakeIP collision)' : ''}`, pathWarn ? 'warn' : 'ok'));
        }
        /* @tachyon-full-only:end */

        const [status, initialDetail] = statusFromItems(items);
        let detail = initialDetail;
        if (dhcpManual && status === 'ok') detail = tr('Проверки пройдены (ручной DHCP)', 'OK (manual DHCP)');
        if (pathSuffix) detail = `${detail}${pathSuffix}`;

        const quickFix = status === 'ok'
          ? undefined
          : !dhcpManual && !dhcpOk
            ? qf('fix_dnsmasq', tr('Починить dnsmasq', 'Fix dnsmasq'), 'disruptive')
            : !dnsOnRouter
              ? qf('restart_core_dns', tr('Перезапустить DNS', 'Restart DNS'), 'disruptive')
              : qf('flush_core_dns', tr('Сбросить кэш DNS', 'Flush DNS cache'));

        push('dns', status, detail, items, quickFix);
      },
      (err) => fail('dns', err),
    );

    const coreP = endpoints.diagnostics.coreCheck().then(
      (val) => {
        const rec = asRecord(val);
        const flags = [
          b(rec, 'tachyon_core_installed'),
          b(rec, 'tachyon_core_version_ok'),
          b(rec, 'tachyon_core_service_exist'),
          b(rec, 'tachyon_core_autostart_disabled'),
          b(rec, 'tachyon_core_process_running'),
          b(rec, 'tachyon_core_ports_listening'),
        ] as const;
        const [installed, verOk, svcExist, autoDisabled, procRun, portsOk] = flags;

        const live = asRecord(appStore.getState().bootstrap?.live);
        const sys = asRecord(appStore.getState().bootstrap?.system);
        const pid = asNumber(live.core_pid ?? sys.core_pid, 0);
        const memMb = asNumber(live.core_memory_mb ?? sys.core_memory_mb, 0);
        const pidInfo = procRun
          ? pid > 0 ? `PID ${pid}${memMb > 0 ? ` · ${memMb.toFixed(1)} MB` : ''}` : tr('Активен', 'Running')
          : tr('Остановлен', 'Stopped');
        const rawVer = s(rec, 'tachyon_core_version');
        const verVal = rawVer && rawVer !== 'unknown' ? rawVer : s(sys, 'tachyon_core_version') || (verOk ? 'OK' : tr('Несовместима', 'Incompatible'));
        const initCands = asArray(rec.tachyon_core_init_candidates).map((v) => asString(v)).filter(Boolean);

        const coreItems: DiagnosticCheckCardModel['items'] = [
          row(tr('Tachyon Core установлен', 'Core installed'), s(rec, 'tachyon_core_bin_path') || (installed ? '/usr/bin/tachyon-core' : tr('Не найден', 'Not found')), installed ? 'ok' : 'error'),
          row(tr('Версия Tachyon Core совместима', 'Core version OK'), verVal, verOk ? 'ok' : 'error'),
          row(tr('Сервис Tachyon Core существует', 'Core service'), s(rec, 'tachyon_core_init_path') || (svcExist ? '/etc/init.d/tachyon-core' : tMissing), svcExist ? 'ok' : 'error'),
          row(tr('Управление запуском ядра', 'Core startup'), autoDisabled ? tr('Управляется Tachyon', 'Managed by Tachyon') : `${tr('Проверьте init.d', 'Check init.d')}${initCands.length ? `: ${initCands.join(', ')}` : ''}`, autoDisabled ? 'ok' : 'warn'),
          row(tr('Процесс Tachyon Core запущен', 'Core running'), pidInfo, procRun ? 'ok' : 'error'),
          row(tr('Порты Tachyon Core прослушиваются', 'Core ports'), s(rec, 'tachyon_core_listen_ports') || (portsOk ? '53, 1602, 9090' : tr('Не слушает', 'Not listening')), portsOk ? 'ok' : 'error'),
        ];
        const [status, detail] = statusFromItems(coreItems);

        const quickFix = status === 'ok'
          ? undefined
          : !procRun
            ? qf('start_core', tr('Запустить ядро', 'Start core'), 'disruptive')
            : !portsOk
              ? qf('restart_core', tRestartCore, 'disruptive')
              : !verOk
                ? qf('upgrade_core', tr('Обновить ядро', 'Upgrade core'), 'config_change')
                : !autoDisabled
                  ? qf('enable_autostart', tr('Настроить автозапуск', 'Configure autostart'))
                  : undefined;

        push('core', status, detail, coreItems, quickFix);
      },
      (err) => fail('core', err, qf('restart_core', tRestartCore, 'disruptive')),
    );

    const inboundsP =
      typeof __TACHYON_EDITION__ !== 'undefined' && __TACHYON_EDITION__ === 'light'
        ? Promise.resolve().then(() =>
            push('inbounds', 'skipped', tr('Не настроено активных входящих серверов', 'No active inbounds')),
          )
        : endpoints.diagnostics.inboundsCheck().then(
      (val) => {
        const rec = asRecord(val);
        const rawItems = asArray(rec.items).map(asRecord);
        if (n(rec, 'enabled_count') === 0 && rawItems.length === 0) {
          push('inbounds', 'skipped', tr('Не настроено активных входящих серверов', 'No active inbounds'));
          return;
        }
        const items: DiagnosticCheckCardModel['items'] = [];
        const tNotDet = tr('Не определён', 'Not detected');
        const wanIp = s(rec, 'wan_ip');
        const wanV6 = s(rec, 'wan_ipv6');
        const lanIp = s(rec, 'lan_ip');
        const extIp = s(rec, 'external_ip');
        const isLocalHost = (it: Record<string, unknown>) =>
          it.public_host_local === 1 || it.public_host_local === true
            ? true
            : it.public_host_local === 0 || it.public_host_local === false
              ? false
              : Boolean(s(it, 'public_host').trim() && (s(it, 'public_host').trim() === wanIp || s(it, 'public_host').trim() === lanIp));
        const reqPubWan = rec.requires_public_wan !== undefined
          ? b(rec, 'requires_public_wan', true)
          : rawItems.some((it) => !['tailscale', 'json_inbound'].includes(s(it, 'protocol')));
        const wanDisp = [wanIp, wanV6 && (!wanIp || !wanIp.includes(wanV6)) ? wanV6 : ''].filter(Boolean).join(' · ');
        let wanState: 'ok' | 'warn' | 'info' = 'warn';
        let wanVal = wanDisp || tNotDet;
        if (b(rec, 'wan_public') || b(rec, 'wan_ipv6_public')) {
          wanState = 'ok';
        } else if (!reqPubWan) {
          wanState = 'ok';
          const note = tr('Публичный IP не требуется', 'Public IP not required');
          wanVal = wanDisp ? `${wanDisp} (${note})` : note;
        } else {
          const pubBound = rawItems.filter((it) => !['tailscale', 'json_inbound'].includes(s(it, 'protocol')));
          if (pubBound.length > 0 && pubBound.every((it) => Boolean(s(it, 'public_host')) && n(it, 'public_host_resolved', 1) !== 0 && ((n(it, 'public_host_public') === 1 && n(it, 'public_host_matches_wan', 1) !== 0) || (n(it, 'public_host_public') === 0 && isLocalHost(it))))) {
            wanState = 'info';
            const nat = tr('за NAT', 'behind NAT');
            wanVal = extIp && extIp !== wanIp ? `${wanDisp || wanIp} -> ${extIp} (${nat})` : wanDisp ? `${wanDisp} (${nat})` : nat;
          }
        }
        items.push(row(tr('WAN публичный IP', 'WAN public IP'), wanVal, wanState));
        for (const it of rawItems) {
          const pfx = `${asString(it.label || it.tag || it.section, 'inbound')}:`;
          const proto = s(it, 'protocol');
          const listen = s(it, 'listen', '0.0.0.0');
          const port = n(it, 'listen_port');
          const reqProto = s(
            it,
            'required_proto',
            ['awg', 'wireguard', 'hysteria2', 'tuic', 'masque', 'wdtt', 'csqtt', 'qwdtt'].includes(proto.toLowerCase())
              ? 'udp'
              : 'tcp',
          );
          const routesOk = b(it, 'routes_configured', true);
          items.push(row(`${pfx} ${tr('Созданный inbound', 'Generated inbound')}`, `${s(it, 'tag')} [${proto}]`, b(it, 'runtime_ok', true) ? 'ok' : 'error'));
          if (proto === 'tailscale' || proto === 'json_inbound') {
            items.push(row(`${pfx} ${tr('Правила маршрутизации', 'Routing rules')}`, s(it, 'routing_mode'), routesOk ? 'ok' : 'warn'));
            continue;
          }
          const listening = n(it, 'listening') === 1;
          const conflict = n(it, 'port_conflict') === 1;
          const fwOpen = n(it, 'firewall_open', -1);
          const fwReq = n(it, 'firewall_required', 1);
          const pubHost = s(it, 'public_host');
          const effPort = asNumber(it.effective_public_port ?? it.public_port ?? port, port);
          const hostDisp = pubHost && (n(it, 'behind_reverse_proxy') === 1 || (n(it, 'public_port') > 0 && n(it, 'public_port') !== port)) && effPort > 0 ? `${pubHost}:${effPort}` : pubHost;
          items.push(
            row(`${pfx} ${tr('Слушающий порт', 'Listening port')}`, `${listen.includes(':') && !listen.startsWith('[') ? `[${listen}]` : listen}:${port} [${reqProto}]`, listening && !conflict ? 'ok' : 'error'),
            row(`${pfx} ${tr('Конфликт порта', 'Port conflict')}`, conflict ? s(it, 'port_conflict_owners', 'conflict') : tr('Конфликт не обнаружен', 'No conflict'), conflict ? 'error' : 'ok'),
            row(`${pfx} ${tr('Порт в firewall для WAN', 'Firewall WAN port')}`, fwOpen === 1 ? s(it, 'firewall_dnat') || `${reqProto}/${port}` : fwReq === 0 ? tr('Не требуется', 'Not required') : fwOpen === -1 ? tUnavail : `${reqProto}/${port}`, fwOpen === 1 ? 'ok' : fwReq === 0 ? 'info' : fwOpen === -1 ? 'warn' : 'error'),
            row(`${pfx} ${tr('Правила маршрутизации', 'Routing rules')}`, s(it, 'routing_mode'), routesOk ? 'ok' : 'warn'),
            row(
              `${pfx} ${tr('Публичный адрес', 'Public host')}`,
              !pubHost ? tr('Не указан', 'Not set') : n(it, 'public_host_resolved', 1) === 0 ? `${hostDisp} (DNS fail)` : n(it, 'public_host_public', 1) === 0 ? `${hostDisp} (${isLocalHost(it) ? 'NAT' : 'private'})` : n(it, 'public_host_matches_wan', 1) === 0 ? `${s(it, 'public_host_ips', hostDisp)} / WAN: ${wanIp || tNotDet}` : hostDisp,
              !pubHost || n(it, 'public_host_resolved', 1) === 0 || n(it, 'public_host_matches_wan', 1) === 0 ? 'warn' : n(it, 'public_host_public', 1) === 0 ? (isLocalHost(it) ? 'info' : 'warn') : 'ok',
            ),
          );
        }
        const [status, detail] = statusFromItems(items);
        push('inbounds', status, detail, items, status === 'ok' ? undefined : qf('restart_core', tRestartCore, 'disruptive'));
      },
      (err) => fail('inbounds', err),
    );

    const nftP = endpoints.diagnostics.nftCheck().then(
      (val) => {
        const rec = asRecord(val);
        const isIpt = fwBackend.includes('iptables') || s(rec, 'table_name').toLowerCase().includes('iptables');
        const label = `${isIpt ? 'iptables' : 'Nftables'} ${suffix}`;
        if (b(rec, 'not_applicable')) {
          push('nft', 'skipped', tr('Неприменимо для текущего движка', 'N/A for engine'), [], undefined, label);
          return;
        }
        const f = [
          asBool(rec.table_exist ?? rec.table_present, false),
          b(rec, 'rules_mangle_exist'),
          b(rec, 'rules_mangle_counters'),
          b(rec, 'rules_mangle_output_exist'),
          b(rec, 'rules_mangle_output_counters'),
          b(rec, 'rules_proxy_exist'),
          b(rec, 'rules_proxy_counters'),
          !b(rec, 'rules_other_mark_exist'),
        ] as const;
        const rCnt = (v: unknown, ok: boolean, on = tActive) => (typeof v === 'number' ? `${v} ${tr('правил', 'rules')}` : ok ? on : tMissing);
        const pCnt = (v: unknown, ok: boolean) => (typeof v === 'number' ? `${v.toLocaleString()} pkts` : ok ? '> 0 pkts' : '0 pkts');
        const nftItems: DiagnosticCheckCardModel['items'] = [
          row(isIpt ? 'iptables' : tr('Таблица существует', 'Table'), s(rec, 'table_name') || (f[0] ? 'inet TachyonTable' : tMissing), f[0] ? 'ok' : 'error'),
          row(tr('Правила mangle', 'Mangle rules'), rCnt(rec.mangle_rules_count, f[1]), f[1] ? 'ok' : 'error'),
          row(tr('Счётчики mangle', 'Mangle cnt'), pCnt(rec.mangle_packets, f[2]), f[2] ? 'ok' : 'warn'),
          row(tr('Правила mangle output', 'Mangle out'), rCnt(rec.mangle_output_rules_count, f[3]), f[3] ? 'ok' : 'error'),
          row(tr('Счётчики mangle output', 'Mangle out cnt'), pCnt(rec.mangle_output_packets, f[4]), f[4] ? 'ok' : 'error'),
          row(tr('Правила proxy', 'Proxy rules'), rCnt(rec.proxy_rules_count, f[5], 'TProxy :1602'), f[5] ? 'ok' : 'error'),
          row(tr('Счётчики proxy', 'Proxy cnt'), pCnt(rec.proxy_packets, f[6]), f[6] ? 'ok' : 'error'),
          row(tr('Сторонние правила маркировки', 'External fwmark'), f[7] ? tr('Чисто', 'Clean') : 'fwmark', f[7] ? 'ok' : 'warn'),
        ];
        const [status, detail] = statusFromItems(nftItems);
        push('nft', status, detail, nftItems, status === 'ok' ? undefined : qf(isIpt ? 'reconcile_firewall' : 'heal_network_stack', tr('Восстановить сетевой стек', 'Restore net'), 'disruptive'), label);
      },
      (err) => fail('nft', err),
    );

    const outboundsP = Promise.all([
      endpoints.runtime.sectionState().catch(() => ({})),
      endpoints.core.telemetrySnapshot().catch(() => ({})),
    ]).then(async ([rtRaw, snapRaw]) => {
      const storeSections = asArray(appStore.getState().store?.sections)
        .map(asRecord)
        .filter((x) => x.enabled !== false && x.enabled !== '0');
      const rtState = asRecord(rtRaw);
      const secCache = asRecord(rtState.section_cache);
      const prioMap = asRecord(rtState.priority);
      const errMap = asRecord(rtState.errors);
      const rawProxies = asRecord(asRecord(snapRaw).proxies);
      const liveProxies = asRecord(rawProxies.proxies && typeof rawProxies.proxies === 'object' ? rawProxies.proxies : rawProxies);
      const sectionOutboundTags = asRecord(asRecord(snapRaw).section_outbound_tags);
      const storeSources = asArray(appStore.getState().store?.outbound_sources).map(asRecord);
      const storeGroups = asArray(appStore.getState().store?.outbound_groups).map(asRecord);
      const collectSectionSourceRefs = (sec: Record<string, unknown>, visited = new Set<string>()): string[] => {
        const sid = asString(sec.id ?? sec['.name']).trim();
        if (sid && visited.has(sid)) return [];
        if (sid) visited.add(sid);
        const refs: string[] = asArray(sec.outbound_source_refs).map((r) => asString(r).trim()).filter(Boolean);
        const groupRefs = [
          ...asArray(sec.outbound_group_ref),
          ...asArray(sec.outbound_group_refs),
        ].map((r) => asString(r).trim()).filter(Boolean);
        for (const gid of groupRefs) {
          const grp = storeGroups.find((g) => asString(g.id ?? g['.name']).trim() === gid);
          if (!grp) continue;
          for (const key of ['source_refs', 'primary_refs', 'backup_refs'] as const) {
            for (const r of asArray(grp[key])) {
              const id = asString(r).trim();
              if (id && !refs.includes(id)) refs.push(id);
            }
          }
        }
        for (const childRef of asArray(sec.section_refs)) {
          const cid = asString(childRef).trim();
          const child = storeSections.find((cs) => asString(cs.id ?? cs['.name']).trim() === cid);
          if (child) {
            for (const r of collectSectionSourceRefs(child, visited)) {
              if (!refs.includes(r)) refs.push(r);
            }
          }
        }
        return refs;
      };

      const histDelay = (tag: string): number => {
        const hist = asArray(asRecord(liveProxies[tag]).history);
        for (let i = hist.length - 1; i >= 0; i -= 1) {
          const d = n(asRecord(hist[i]), 'delay');
          if (d > 0) return d;
        }
        return 0;
      };

      const resolveChain = (start: string) => {
        let cur = start;
        let selected = '';
        let cachedDelay = histDelay(cur);
        const seen = new Set<string>();
        for (let i = 0; i < 6 && cur && !seen.has(cur); i += 1) {
          seen.add(cur);
          const now = s(asRecord(liveProxies[cur]), 'now').trim();
          if (!now) break;
          if (!selected) selected = now;
          cur = now;
          const d = histDelay(cur);
          if (d > 0) cachedDelay = d;
        }
        return { selected: selected || cur, leaf: cur, cachedDelay };
      };

      const probeTag = async (primary: string, fallback?: string) => {
        let reason = '';
        for (const [tag, timeout] of [[primary, 0], [primary, 10000], ...(fallback && fallback !== primary ? [[fallback, 10000] as const] : [])] as const) {
          try {
            const res = asRecord(await endpoints.core.nodeDelay(timeout ? { tag, timeout } : { tag }));
            const ms = asNumber(res.delay_ms ?? res.delay ?? res.latency_ms, 0);
            if (ms > 0) return { ms, reason: '' };
            const r = asString(res.reason || res.error || res.message).trim();
            if (r) reason = r;
          } catch (e) {
            reason = extractErrorMessage(e, reason);
          }
        }
        return { ms: 0, reason };
      };

      const staticBlock = tr('Активно (Блокировка)', 'Active (Block)');
      const staticDirect = tr('Активно (Напрямую)', 'Active (Direct)');
      const staticKinds: Record<string, string> = {
        block: staticBlock,
        reject: staticBlock,
        bypass: staticDirect,
        direct: staticDirect,
        dns: tr('Активно (DNS)', 'Active (DNS)'),
        hosts: tr('Активно (Hosts)', 'Active (Hosts)'),
        desync: tr('Активно (Десинхронизация)', 'Active (Desync)'),
      };

      const outboundItems = await Promise.all(
        storeSections.map(async (sec): Promise<DiagnosticCheckCardModel['items'][number]> => {
          const id = asString(sec.id ?? sec['.name']).trim();
          const label = asString(sec.label ?? sec.name, id).trim() || id;
          const action = s(sec, 'action').trim().toLowerCase();
          const ctype = s(sec, 'connection_type').trim().toLowerCase();
          const staticHit = staticKinds[action] || staticKinds[ctype];
          if (staticHit) return row(label, staticHit);
          const compiledTag = s(sectionOutboundTags, id).trim();
          const compiledStatic = staticKinds[compiledTag.toLowerCase()];
          if (compiledStatic) return row(label, compiledStatic);

          const cacheRec = asRecord(secCache[id]);
          const prioRec = asRecord(prioMap[id]);
          const namesMap = asRecord(asRecord(cacheRec.outboundMetadata).names);
          const liveSelKey = compiledTag && liveProxies[compiledTag]
            ? compiledTag
            : liveProxies[`sel-${id}`]
              ? `sel-${id}`
              : liveProxies[id]
                ? id
                : '';
          const chain = liveSelKey
            ? resolveChain(liveSelKey)
            : { selected: '', leaf: '', cachedDelay: 0 };
          const explicit = asString(
            prioRec.selected_tag ||
              prioRec.active_tag ||
              prioRec.active_node ||
              prioRec.selected ||
              cacheRec.active_tag ||
              cacheRec.active_node ||
              cacheRec.selected ||
              sec.active_selected_tag ||
              sec.selected_node ||
              sec.outbound ||
              Object.keys(namesMap)[0] ||
              '',
          ).trim();
          const hasLiveProxies = Object.keys(liveProxies).length > 0;
          const explicitLive = Boolean(explicit) && (!hasLiveProxies || Boolean(liveProxies[explicit]));
          let fallbackSrcTag = '';
          if (!liveSelKey && !explicitLive) {
            for (const refId of collectSectionSourceRefs(sec)) {
              const srcObj = storeSources.find((x) => asString(x.id ?? x['.name']).trim() === refId);
              const srcName = asString(srcObj?.name).trim();
              const cachedTags = asArray(srcObj?.cached_nodes).map((n) => asString(asRecord(n).tag).trim());
              const cands = [...cachedTags, srcName, refId, `awgconf-${refId}`, `awg-${refId}`, `iface-${refId}`, `warp-${refId}`].filter(Boolean);
              const hit = cands.find((tag) => Boolean(liveProxies[tag]));
              if (hit) {
                fallbackSrcTag = hit;
                break;
              }
            }
          }
          const resolvedExplicit = explicitLive ? explicit : fallbackSrcTag || compiledTag || explicit;
          const primary =
            chain.leaf && chain.leaf !== liveSelKey
              ? chain.leaf
              : liveSelKey || resolvedExplicit || `sel-${id}`;
          const fallback = liveSelKey || undefined;
          const cachedDelay = liveSelKey ? chain.cachedDelay : histDelay(primary);
          const dispTag =
            chain.selected && chain.selected !== liveSelKey
              ? chain.selected
              : liveSelKey && !liveSelKey.startsWith('sel-')
                ? liveSelKey
                : resolvedExplicit || compiledTag || id;
          const pfx = `[${s(namesMap, dispTag, dispTag)}] `;
          const secErr = asString(errMap[id] ?? cacheRec.error).trim();
          if (secErr) return row(label, `${pfx}${tr('Ошибка', 'Error')}: ${secErr}`, 'error');
          const probed = await probeTag(primary, fallback);
          if (probed.ms > 0) return row(label, `${pfx}${probed.ms}ms`);
          if (cachedDelay > 0) return row(label, `${pfx}${cachedDelay}ms`);
          return row(label, `${pfx}${tr('Нет ответа', 'Not responding')}${probed.reason ? `: ${probed.reason}` : ''}`, action === 'vpn' ? 'warn' : 'error');
        }),
      );

      const resetFix = qf('reset_outbound_pool', tr('Сбросить пул узлов', 'Reset node pool'));
      if (outboundItems.length > 0) {
        const [status, detail] = statusFromItems(outboundItems);
        push('outbounds', status, detail, outboundItems, status === 'ok' ? undefined : resetFix);
      } else {
        const proxyFallback = await endpoints.diagnostics.proxyCheck().catch(() => null);
        const rec = asRecord(proxyFallback);
        const ok = proxyFallback ? b(rec, 'ok', true) : true;
        const lines = asString(rec.report ?? rec.output).split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
        push(
          'outbounds',
          ok ? 'ok' : 'warn',
          lines[0] || (ok ? tPass : tWarn),
          lines.slice(0, 8).map((line, idx) => row(`#${idx + 1}`, line, /error|fail/i.test(line) ? 'error' : /warn/i.test(line) ? 'warn' : 'ok')),
          ok ? undefined : resetFix,
        );
      }
    }).catch((err) => fail('outbounds', err));

    const fakeipP = endpoints.dns.fakeipCheck().then(
      async (val) => {
        const rec = asRecord(val);
        if (rec.fakeip_enabled === false || rec.fakeip_enabled === 0) {
          push('fakeip', 'skipped', tr('FakeIP отключён в настройках', 'FakeIP disabled'));
          return;
        }
        const ipRec = asRecord(await endpoints.diagnostics.ipCheck().catch(() => ({})));
        const routerOk = b(rec, 'fakeip') || b(rec, 'fakeip_v4');
        const fakeIp = asString(rec.IP ?? rec.IPv4);
        const ctrlIp = asString(ipRec.IP ?? ipRec.IPv4);
        const canCmp = Boolean(fakeIp && ctrlIp);
        const diffIp = canCmp && fakeIp !== ctrlIp;
        const sel = b(rec, 'selective_tproxy');
        const sections = asArray(appStore.getState().store?.sections).map(asRecord);
        const hasProxy = sections.length === 0 || sections.some((x) => (x.enabled !== false && x.enabled !== '0') && !['block', 'reject', 'bypass', 'direct', 'dns', 'hosts', 'desync'].includes(asString(x.connection_type || x.action).toLowerCase()));
        const directOnly = routerOk && !hasProxy && !diffIp;
        const selMatch = routerOk && sel && !diffIp;
        const v4 = s(rec, 'IPv4') || (fakeIp && !fakeIp.includes(':') ? fakeIp : '');
        const v6 = s(rec, 'IPv6') || (fakeIp && fakeIp.includes(':') ? fakeIp : '');
        const rVal = v4 && v6 ? `IPv4: ${v4} · IPv6: ${v6}` : v4 || v6 || fakeIp;

        const fakeipItems: DiagnosticCheckCardModel['items'] = [
          row(routerOk ? tr('FakeIP DNS работает', 'FakeIP DNS works') : tr('FakeIP DNS не работает', 'FakeIP DNS failed'), rVal, routerOk ? 'ok' : 'error'),
          row(routerOk ? tr('Браузер корректно использует FakeIP', 'Browser uses FakeIP') : tr('Браузер не использует FakeIP', 'Browser ignores FakeIP'), '', routerOk ? 'ok' : 'error'),
          ...(routerOk
            ? [row(
                !canCmp
                  ? tr('Не удалось сравнить публичные IP', 'IP check unavailable')
                  : diffIp
                    ? tr('Проверки FakeIP и контрольная используют разные публичные IP', 'Different public IPs')
                    : tr('Проверки FakeIP и контрольная используют один публичный IP', 'Same public IP'),
                directOnly ? 'Direct ISP' : selMatch ? 'Selective TProxy' : diffIp ? `${fakeIp} ≠ ${ctrlIp}` : '',
                diffIp || directOnly || selMatch ? 'ok' : 'warn',
              )]
            : []),
        ];
        const [status, detail] = statusFromItems(fakeipItems);
        push('fakeip', status, detail, fakeipItems, status === 'ok' ? undefined : !routerOk ? qf('flush_core_dns', tr('Сбросить кэш DNS', 'Flush DNS cache')) : qf('fix_fakeip_cidr', tr('Исправить подсеть FakeIP', 'Fix FakeIP CIDR'), 'config_change'));
      },
      (err) => fail('fakeip', err),
    );

    const healP = endpoints.diagnostics.selfHealStatus().catch(() => null);
    const doctorP = endpoints.diagnostics.doctor().catch(() => null);

    await Promise.all([dnsP, coreP, inboundsP, nftP, outboundsP, fakeipP]);
    const [healVal, doctorVal] = await Promise.all([healP, doctorP]);

    if (healVal) {
      setActiveBackoffs(asArray(asRecord(healVal).active_backoffs).length);
    }
    if (doctorVal) {
      const parsed = asArray(asRecord(doctorVal).findings).map((item) => {
        const f = asRecord(item);
        return {
          id: asString(f.id),
          severity: asString(f.severity, 'warn'),
          title: asString(f.title),
          detail: asString(f.detail),
          quickFixId: asString(f.quick_fix_id),
          quickFixLabel: asString(f.quick_fix_label),
          riskTier: asString(f.risk_tier, 'safe'),
        };
      });
      setFindings(parsed);
    }

    setChecks([...liveResults]);
    setLastCheckedAt(new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' }));
    setRunning(false);
    updateDiagnosticsModalSnapshot(
      [...liveResults],
      false,
      liveResults.filter((c) => c.status !== 'idle' && c.status !== 'skipped').length,
      '',
    );
  }, [fwBackend, fwLabel, openDiagModal]);

  runChecksRef.current = runChecks;

  const okCount = displayedChecks.filter((c) => c.status === 'ok').length;
  const warnCount = displayedChecks.filter((c) => c.status === 'warn').length;
  const errCount = displayedChecks.filter((c) => c.status === 'error').length;
  const summaryTone = running
    ? 'loading'
    : errCount > 0
      ? 'error'
      : warnCount > 0
        ? 'warning'
        : okCount > 0
          ? 'success'
          : 'loading';
  const summaryTitle = running
    ? tr('Проверка подсистем...', 'Checking subsystems...')
    : errCount > 0
      ? tr('Обнаружены ошибки', 'Errors detected')
      : warnCount > 0
        ? tr('Есть предупреждения', 'Warnings detected')
        : tr('Все подсистемы в норме', 'All subsystems healthy');

  const rawMode = asString(
    storeSettings?.inbound_mode ||
      asRecord(bootstrap?.system).inbound_mode ||
      storeSettings?.proxy_mode ||
      asRecord(bootstrap?.system).proxy_mode,
    'tproxy',
  ).trim().toLowerCase();
  const modeTag =
    rawMode === 'tun'
      ? 'TUN'
      : rawMode === 'socks'
        ? 'SOCKS'
        : rawMode === 'ebpf'
          ? 'eBPF'
          : rawMode === 'redirect'
            ? 'REDIRECT'
            : 'TPROXY';
  const headerSubtitle = tr(
    `DNS · ${modeTag} · ${fwLabel} · FakeIP · Маршруты`,
    `DNS · ${modeTag} · ${fwLabel} · FakeIP · Outbounds`,
  );

  return (
    <section class="tachyon_diagnostic-page__left-bar">
      <header class="tachyon_diagnostic-page__left-bar__header">
        <div class="tachyon_diagnostic-page__left-bar__header-titles">
          <b class="tachyon_diagnostic-page__left-bar__title">
            <IconActivity size={14} />
            {tr('Состояние системы и подсистем', 'System Health & Subsystems')}
          </b>
          <span class="tachyon_diagnostic-page__left-bar__subtitle">{headerSubtitle}</span>
        </div>
        <div class="tachyon_diagnostic-page__run_check_wrapper">
          {activeBackoffs > 0 && (
            <button
              type="button"
              class="btn tachyon-diag-btn--neutral"
              onClick={() => void endpoints.diagnostics.selfHealResetBackoff().then(() => runChecks())}
            >
              <IconRefresh size={12} />
              {tr('Сбросить backoff', 'Reset backoff')}
            </button>
          )}
          <button
            type="button"
            class="btn tachyon-diag-btn--action tachyon_diagnostic-run-btn"
            disabled={running}
            onClick={() => void runChecks()}
          >
            {running ? <IconRefresh size={13} className="ty-spin" /> : <IconSearch size={13} />}
            {tr('Запустить диагностику', 'Run Diagnostic')}
          </button>
        </div>
      </header>

      <div class="tachyon_diagnostic-page__checks">
        {(running || hasRun) && (
          <div class={`tachyon_diagnostic-summary-banner tachyon_diagnostic-summary-banner--${summaryTone}`}>
            <div class="tachyon_diagnostic-summary-banner__main">
              <div class="tachyon_diagnostic-summary-banner__title">
                {summaryTone === 'success' ? (
                  <IconCheck size={16} />
                ) : summaryTone === 'warning' || summaryTone === 'error' ? (
                  <IconWarning size={16} />
                ) : (
                  <IconActivity size={16} />
                )}
                <span>{summaryTitle}</span>
              </div>
              <div class="tachyon_diagnostic-summary-banner__subtitle">
                {`OK: ${okCount} · WARN: ${warnCount} · ERR: ${errCount}${lastCheckedAt ? ` · ${lastCheckedAt}` : ''}`}
              </div>
            </div>
          </div>
        )}

        {displayedChecks.some((c) => c.status !== 'idle' && c.items.length > 0) && (
          <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap', justifyContent: 'flex-end' }}>
            <button
              type="button"
              class="btn btn-sm"
              data-checks-expand-all
              onClick={() => {
                const next: Record<string, boolean> = {};
                for (const c of displayedChecks) {
                  if (c.status !== 'idle' && c.items.length > 0) next[c.id] = true;
                }
                setExpanded(next);
              }}
            >
              {tr('Развернуть все', 'Expand all')}
            </button>
            <button
              type="button"
              class="btn btn-sm"
              data-checks-collapse-healthy
              onClick={() => {
                setExpanded((prev) => {
                  const next = { ...prev };
                  for (const c of displayedChecks) {
                    if (c.status === 'ok') next[c.id] = false;
                  }
                  return next;
                });
              }}
            >
              {tr('Свернуть исправные', 'Collapse healthy')}
            </button>
          </div>
        )}

        <div class="tachyon_diagnostic-page__checks-grid">
          {displayedChecks.map((item) => (
            <DiagnosticCheckCard
              key={item.id}
              item={item}
              isOpen={item.status !== 'idle' && item.items.length > 0 && (expanded[item.id] ?? item.status === 'error')}
              running={running}
              fixing={Boolean(item.quickFix && fixingId === item.quickFix.id)}
              onToggle={(hasItems) => {
                if (hasItems) {
                  const curOpen = expanded[item.id] ?? item.status === 'error';
                  setExpanded((prev) => ({ ...prev, [item.id]: !curOpen }));
                }
                openDiagModal({ preExpandId: hasItems ? item.id : undefined });
              }}
              onQuickFix={(id, label, tier) => {
                void handleQuickFix(id, label, tier).then(() => runChecks());
              }}
            />
          ))}
        </div>

        {findings.length > 0 && (
          <div class="ty-stack" style={{ gap: '8px', borderTop: '1px solid var(--border)', paddingTop: '10px' }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
              <b style={{ fontSize: '12.5px' }}>{tr(`Проблемы Doctor (${findings.length})`, `Doctor findings (${findings.length})`)}</b>
              {onOpenDoctor && (
                <button type="button" class="btn btn-sm" onClick={() => onOpenDoctor()}>
                  {tr('Открыть отчёт Doctor', 'Open Doctor report')}
                </button>
              )}
            </div>
            {findings.map((finding) => (
              <div key={finding.id} class={`ty-doctor-row ${finding.severity === 'error' || finding.severity === 'critical' ? 'is-critical' : 'is-warning'}`}>
                <div style={{ flex: '1 1 180px', minWidth: 0 }}>
                  <div style={{ fontSize: '12.5px', fontWeight: 600 }}>{finding.title}</div>
                  <div class="ty-muted" style={{ fontSize: '12px' }}>{finding.detail}</div>
                </div>
                {finding.quickFixId && (
                  <button
                    type="button"
                    class="btn btn-sm"
                    disabled={fixingId === finding.quickFixId}
                    onClick={() => void handleQuickFix(finding.quickFixId, finding.quickFixLabel, finding.riskTier).then(() => runChecks())}
                  >
                    <IconWrench size={12} />
                    {fixingId === finding.quickFixId ? '...' : finding.quickFixLabel || finding.quickFixId}
                  </button>
                )}
              </div>
            ))}
          </div>
        )}
      </div>
    </section>
  );
}
