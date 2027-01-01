import { tr } from '../../../i18n';
import {
  asText,
  interfaceSelectOptions,
  isTruthy,
  tunnelSectionSelectOptions,
  validateCidrNoOverlap,
  validateDuration,
  validateIpOrHost,
  validateMin,
  validateRange,
  type SettingsFieldSpec,
} from './types';

function wanInterfaceSelectOptions(
  ctx: Parameters<typeof interfaceSelectOptions>[0],
  fallback: string[],
  includeEmpty = false,
) {
  const filtered = ctx.interfaces.filter(
    (name) =>
      name &&
      name !== 'lo' &&
      name !== 'loopback' &&
      name !== 'lan' &&
      name !== 'br-lan' &&
      !name.startsWith('@'),
  );
  const merged = Array.from(new Set([...fallback, ...filtered]));
  const opts = merged.map((n) => ({ value: n, label: n }));
  return includeEmpty
    ? [{ value: '', label: tr('— Не выбрано / Авто —', '— None / Auto —') }, ...opts]
    : opts;
}

export const NETWORK_SCHEMA: readonly SettingsFieldSpec[] = [
  {
    uciKey: 'keenetic_policy_mode',
    type: 'custom',
    keeneticOnly: true,
    labelRu: 'Политики доступа Keenetic',
    labelEn: 'Keenetic connection policies',
    dynamicDesc: () => tr('Выбор действует для новых соединений и DNS; глобальные исключения в приоритете.', 'Applies to new connections and DNS; global exclusions keep priority.'),
  },
  {
    uciKey: 'routing_strategy',
    type: 'select',
    labelRu: 'Глобальная стратегия маршрутизации',
    labelEn: 'Global Routing Strategy',
    dynamicDesc: () => tr('Выборочно (по секциям) или весь трафик в туннель.', 'Selective split routing or full tunnel except exclusions.'),
    defaultValue: 'split',
    options: [
      {
        value: 'split',
        labelRu: 'Выборочная маршрутизация (по умолчанию)',
        labelEn: 'Selective split routing (default)',
      },
      {
        value: 'full_tunnel',
        labelRu: 'Всё в туннель, кроме исключений',
        labelEn: 'Full tunnel, except exclusions',
      },
    ],
  },
  {
    uciKey: 'default_tunnel_section',
    type: 'select',
    labelRu: 'Основная секция для туннеля',
    labelEn: 'Default Tunnel Section',
    dynamicDesc: () => tr('Секция по умолчанию в режиме «Всё в туннель».', 'Default section for Full Tunnel mode.'),
    dynamicOptions: (ctx) =>
      tunnelSectionSelectOptions(ctx, { labelRu: '— По умолчанию —', labelEn: '— Default —' }),
    depends: (values) => asText(values.routing_strategy, 'split') === 'full_tunnel',
  },
  {
    uciKey: 'ipv6_mode',
    type: 'select',
    labelRu: 'Режим IPv6',
    labelEn: 'IPv6 Mode',
    dynamicDesc: () => tr('Off — без IPv6; Auto — с Leak Guard; Dual-Stack — нативный; Over IPv4 — через туннель.', 'Off: no IPv6; Auto: leak guard; Dual-Stack: native; Tunnel: over IPv4.'),
    defaultValue: 'auto',
    options: [
      {
        value: 'off',
        labelRu: 'Только IPv4 (без IPv6 на устройствах)',
        labelEn: 'IPv4 Only (no IPv6 on LAN devices)',
      },
      {
        value: 'auto',
        labelRu: 'IPv4 + IPv6: Авто (рекомендуется)',
        labelEn: 'IPv4 + IPv6: Auto (Recommended)',
      },
      {
        value: 'dual_stack',
        labelRu: 'IPv4 + IPv6: Двойной стек (Dual-Stack)',
        labelEn: 'IPv4 + IPv6: Full Dual-Stack',
      },
      {
        value: 'tunnel_over_v4',
        labelRu: 'IPv4 + IPv6: Через IPv4-туннель',
        labelEn: 'IPv4 + IPv6: Over IPv4 Tunnel',
      },
    ],
  },
  {
    uciKey: 'ipv6_leak_guard',
    type: 'switch',
    labelRu: 'Защита от утечек IPv6 (Leak Guard)',
    labelEn: 'IPv6 Leak Protection (Leak Guard)',
    dynamicDesc: () => tr('Ограничивать прямой IPv6 без туннеля.', 'Drop unproxied IPv6 when tunneling is off.'),
    defaultValue: true,
  },
  {
    uciKey: '_ipv6_simple_summary',
    type: 'custom',
    labelRu: 'Статус IPv6 и FakeIP',
    labelEn: 'IPv6 & FakeIP Status',
  },
  {
    uciKey: 'proxy_mode',
    type: 'select',
    labelRu: 'Режим перехвата трафика',
    labelEn: 'Traffic Interception Mode',
    dynamicDesc: (ctx) => {
      const keeneticPolicies = Boolean(ctx.capabilities?.keeneticPolicies || ctx.isKeenetic);
      if (keeneticPolicies) {
        const ebpfHint =
          ctx.capabilities?.keeneticEbpfSupported === false
            ? tr(
                ' eBPF TC недоступен на текущем ядре Keenetic.',
                ' eBPF TC is unavailable on this Keenetic kernel.',
              )
            : '';
        return (
          tr(
            'На Keenetic TProxy работает через iptables. С политиками Keenetic доступны только TProxy и redirect DNS.',
            'On Keenetic, TProxy uses iptables. Selected policies allow only TProxy and DNS redirect.',
          ) + ebpfHint
        );
      }
      return tr(
        'TProxy: nftables (по умолчанию). TUN: tun-интерфейс ядра. eBPF TC: TC ingress (Linux 5.7+, откат на TProxy).',
        'TProxy: nftables (default). TUN: core tun interface. eBPF TC: TC ingress (Linux 5.7+, fallback to TProxy).',
      );
    },
    defaultValue: 'tproxy',
    dynamicOptions: (ctx) => {
      const keeneticPolicies = Boolean(ctx.capabilities?.keeneticPolicies || ctx.isKeenetic);
      const selectedPolicies = keeneticPolicies && ctx.keeneticPolicyMode === 'selected';
      const ebpfUnsupported = keeneticPolicies && ctx.capabilities?.keeneticEbpfSupported === false;
      return [
        {
          value: 'tproxy',
          label: keeneticPolicies
            ? tr('TProxy + iptables', 'TProxy + iptables')
            : tr('TProxy + nftables (по умолчанию)', 'TProxy + nftables (Default)'),
        },
        {
          value: 'tun',
          label: tr('TUN (ядро владеет маршрутами)', 'TUN (the core owns the routes)'),
          disabled: selectedPolicies,
        },
        {
          value: 'ebpf',
          label: tr('eBPF TC (bpf_sk_assign, без nftables)', 'eBPF TC (bpf_sk_assign, no nftables)'),
          disabled: selectedPolicies || ebpfUnsupported,
        },
        {
          value: 'socks',
          label: tr('SOCKS/HTTP только (без перехвата)', 'SOCKS/HTTP only (no interception)'),
          disabled: selectedPolicies,
        },
      ];
    },
  },
  {
    uciKey: 'selective_tproxy',
    type: 'switch',
    labelRu: 'Селективный перехват (сохранять Flow Offloading для прямого трафика)',
    labelEn: 'Selective Interception (keep Flow Offloading for direct traffic)',
    dynamicDesc: () => tr('Перехватывать только FakeIP, CGNAT и указанные подсети (сохраняя Flow Offloading).', 'Intercept only FakeIP, CGNAT, and explicit subnets.'),
    defaultValue: true,
    depends: (values) => {
      const m = asText(values.proxy_mode, 'tproxy');
      return m === 'tproxy' || m === 'ebpf';
    },
  },
  {
    uciKey: 'selective_full_intercept_clients',
    type: 'multiselect',
    labelRu: 'Клиенты полного перехвата',
    labelEn: 'Full-interception clients',
    dynamicDesc: () => tr('IP/CIDR/MAC клиентов с полным перехватом в селективном режиме.', 'Client IPs/CIDRs/MACs fully intercepted in selective mode.'),
    placeholder: '192.168.1.50 / AA:BB:CC:DD:EE:FF',
    allowCustom: true,
    showChips: true,
    dynamicChoices: (ctx) =>
      ctx.lanDeviceChoicesIpOrMac ??
      Object.entries(ctx.lanClients ?? {}).map(([value, label]) => ({ value, label })),
    dynamicOnBeforeOpen: (ctx) => ctx.onRefreshLanDevices,
    depends: (values) => {
      const m = asText(values.proxy_mode, 'tproxy');
      return (m === 'tproxy' || m === 'ebpf') && isTruthy(values.selective_tproxy);
    },
  },
  {
    uciKey: 'ebpf_auto_fallback_tproxy',
    type: 'switch',
    labelRu: 'Авто-откат eBPF TC на TProxy при отсутствии поддержки ядра',
    labelEn: 'Auto-fallback eBPF TC to TProxy on unsupported kernels',
    dynamicDesc: () => tr('Откат на TProxy при отсутствии поддержки eBPF TC в ядре.', 'Fall back to TProxy when kernel lacks eBPF TC.'),
    defaultValue: true,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'ebpf',
  },
  {
    uciKey: 'ebpf_stats_enabled',
    type: 'switch',
    labelRu: 'Счётчики трафика по клиентам и доменам в eBPF',
    labelEn: 'Per-client and per-domain eBPF traffic counters',
    dynamicDesc: () => tr('Per-CPU счётчики пакетов/байт в RAM.', 'Per-CPU packet/byte counters in RAM.'),
    defaultValue: true,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'ebpf',
  },
  {
    uciKey: 'ebpf_dscp_enabled',
    type: 'switch',
    labelRu: 'Динамическая маркировка QoS / DSCP в eBPF TC',
    labelEn: 'Dynamic QoS / DSCP marking in eBPF TC',
    dynamicDesc: () => tr('DSCP-метки на пакетах в TC ingress.', 'Stamp DSCP markings in TC ingress.'),
    defaultValue: false,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'ebpf',
  },
  {
    uciKey: 'ebpf_default_dscp',
    type: 'text',
    labelRu: 'DSCP по умолчанию (опционально)',
    labelEn: 'Default DSCP class (optional)',
    dynamicDesc: () => tr('Класс DiffServ (CS0, AF21, EF или 0..63).', 'DiffServ class (CS0, AF21, EF, or 0..63).'),
    placeholder: 'CS0 / AF21 / EF',
    depends: (values) =>
      asText(values.proxy_mode, 'tproxy') === 'ebpf' &&
      isTruthy(values.ebpf_dscp_enabled),
  },
  {
    uciKey: 'ebpf_interfaces',
    type: 'multiselect',
    labelRu: 'LAN-интерфейсы для eBPF TC (опционально)',
    labelEn: 'LAN interfaces for eBPF TC (optional)',
    dynamicDesc: () => tr('Интерфейсы, на TC ingress которых подключается программа eBPF (например br-lan).', 'Interfaces where the eBPF TC ingress program attaches (e.g. br-lan).'),
    placeholder: 'br-lan',
    allowCustom: true,
    showChips: true,
    dynamicChoices: (ctx) =>
      interfaceSelectOptions(ctx, ['br-lan']).map((o) => ({ value: o.value, label: o.label })),
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'ebpf',
  },
  {
    uciKey: 'game_console_optimizer',
    type: 'switch',
    labelRu: 'Оптимизатор игровых консолей (NAT Type 1)',
    labelEn: 'Game Console Optimizer (NAT Type 1)',
    dynamicDesc: () => tr('UDP-трафик консолей напрямую для NAT Type 1.', 'Direct UDP for consoles (NAT Type 1/2).'),
    defaultValue: false,
  },
  {
    uciKey: 'game_console_ips',
    type: 'multiselect',
    labelRu: 'IP игровых консолей',
    labelEn: 'Game Console IPs',
    dynamicDesc: () => tr('Выберите или укажите IP-адреса игровых консолей в локальной сети.', 'Select or enter the LAN IP addresses of your game consoles.'),
    placeholder: '192.168.1.50',
    allowCustom: true,
    showChips: true,
    dynamicChoices: (ctx) =>
      ctx.lanDeviceChoicesIp ??
      Object.entries(ctx.lanClients ?? {}).map(([value, label]) => ({ value, label })),
    dynamicDynlistChoices: (ctx) => ctx.lanClients ?? {},
    dynamicOnBeforeOpen: (ctx) => ctx.onRefreshLanDevices,
    depends: (values) => isTruthy(values.game_console_optimizer),
    validate: validateIpOrHost(true),
  },
  {
    uciKey: 'tun_kill_switch',
    type: 'switch',
    labelRu: 'Kill-switch TUN при падении ядра',
    labelEn: 'TUN kill-switch if the core fails',
    dynamicDesc: () => tr('Блокировать LAN при падении tun (для Fail-Closed).', 'Block direct LAN routing if tun drops (Fail-Closed).'),
    defaultValue: true,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_interface',
    type: 'combobox',
    labelRu: 'Имя TUN-интерфейса',
    labelEn: 'TUN Interface Name',
    dynamicDesc: () => tr('Имя tun-интерфейса, создаваемого ядром в режиме TUN.', 'Name of the tun interface the core creates in TUN mode.'),
    defaultValue: 'tun0',
    placeholder: 'tun0',
    options: [
      { value: 'tun0', labelRu: 'tun0 (Default)' },
      { value: 'tachyon0', labelRu: 'tachyon0' },
      { value: 'singtun0', labelRu: 'singtun0' },
      { value: 'utun0', labelRu: 'utun0' },
    ],
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_stack',
    type: 'select',
    labelRu: 'Сетевой стек TUN',
    labelEn: 'TUN Network Stack',
    dynamicDesc: () => tr('Стек TUN: mixed (быстрее), system (ядро), gvisor.', 'TUN stack: mixed (faster), system, gvisor.'),
    defaultValue: 'mixed',
    options: [
      { value: 'mixed', labelRu: 'Mixed (по умолчанию)', labelEn: 'Mixed (Default)' },
      { value: 'system', labelRu: 'System' },
      { value: 'gvisor', labelRu: 'gVisor' },
    ],
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_auto_route',
    type: 'switch',
    labelRu: 'Ядро само ставит маршрут по умолчанию',
    labelEn: 'The core installs the default route itself',
    dynamicDesc: () => tr('Ядро переносит маршрут по умолчанию в таблицу 2022 и не трогает main.', 'The core installs the default route into table 2022 and leaves main alone.'),
    defaultValue: true,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_mtu',
    type: 'number',
    labelRu: 'MTU TUN-интерфейса',
    labelEn: 'TUN Interface MTU',
    dynamicDesc: () => tr('MTU TUN-интерфейса (по умолчанию 1400).', 'TUN interface MTU (default 1400).'),
    defaultValue: 1400,
    min: 576,
    max: 9000,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
    validate: validateRange(576, 9000, true),
  },
  {
    uciKey: 'tun_gso',
    type: 'switch',
    labelRu: 'GSO для TUN-интерфейса',
    labelEn: 'TUN Generic Segmentation Offload (GSO)',
    dynamicDesc: () => tr('Разгрузка сегментации GSO для снижения нагрузки CPU.', 'Enable TUN GSO to reduce CPU load.'),
    defaultValue: false,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_endpoint_independent_nat',
    type: 'switch',
    labelRu: 'Endpoint-Independent NAT (Full-Cone NAT)',
    labelEn: 'Endpoint-independent NAT (Full Cone)',
    dynamicDesc: () => tr('Full-Cone NAT для TUN (игры, STUN/WebRTC, UDP).', 'Full-Cone NAT for TUN mode (games, STUN/WebRTC, UDP).'),
    defaultValue: false,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_udp_timeout',
    type: 'text',
    labelRu: 'Таймаут UDP-сессий в TUN',
    labelEn: 'TUN UDP Session Timeout',
    dynamicDesc: () => tr('Время жизни неактивных UDP-сессий в TUN (например: 5m, 300s).', 'Idle timeout for UDP sessions in TUN mode (e.g. 5m, 300s).'),
    placeholder: '5m',
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
    validate: validateDuration(true),
  },
  {
    uciKey: 'tun_inet4',
    type: 'text',
    labelRu: 'Адрес TUN IPv4 (CIDR)',
    labelEn: 'TUN IPv4 Address (CIDR)',
    dynamicDesc: () => tr('IPv4 CIDR для TUN (172.19.0.1/30), без пересечения с FakeIP.', 'TUN IPv4 CIDR (172.19.0.1/30), must not overlap FakeIP.'),
    placeholder: '172.19.0.1/30',
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
    validate: validateCidrNoOverlap(
      4,
      'fakeip_inet4_range',
      '198.18.0.0/15',
      'Адрес TUN IPv4 пересекается с диапазоном FakeIP IPv4',
      'TUN IPv4 address overlaps with FakeIP IPv4 range',
    ),
  },
  {
    uciKey: 'tun_inet6',
    type: 'text',
    labelRu: 'Адрес TUN IPv6 (CIDR)',
    labelEn: 'TUN IPv6 Address (CIDR)',
    dynamicDesc: () => tr('IPv6 CIDR для TUN (fdfe:dcba:9876::1/126), без пересечения с FakeIP.', 'TUN IPv6 CIDR (fdfe:dcba:9876::1/126), must not overlap FakeIP.'),
    placeholder: 'fdfe:dcba:9876::1/126',
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
    validate: validateCidrNoOverlap(
      6,
      'fakeip_inet6_range',
      '2001:2::/48',
      'Адрес TUN IPv6 пересекается с диапазоном FakeIP IPv6',
      'TUN IPv6 address overlaps with FakeIP IPv6 range',
    ),
  },
  {
    uciKey: 'smart_queue',
    type: 'switch',
    labelRu: 'Приоритизация интерактивного трафика (Smart Queue)',
    labelEn: 'Interactive Traffic Prioritization (Smart Queue)',
    dynamicDesc: () => tr('Планировщик CAKE-lite: приоритет DNS, голосу и играм.', 'CAKE-lite scheduler: prioritizes DNS, voice and gaming.'),
    defaultValue: false,
  },
  {
    uciKey: 'qos_cake_diffserv',
    type: 'switch',
    labelRu: 'Приоритизация DSCP в CAKE (diffserv4)',
    labelEn: 'CAKE DSCP Prioritization (diffserv4)',
    dynamicDesc: () => tr('Классы diffserv4 вместо besteffort для разделения трафика.', 'Use diffserv4 instead of besteffort for traffic classes.'),
    defaultValue: false,
    depends: (values) => isTruthy(values.smart_queue),
  },
  {
    uciKey: 'qos_inbound_limit_kbps',
    type: 'number',
    labelRu: 'Лимит входящего канала для QoS (Кбит/с)',
    labelEn: 'QoS Inbound Limit (kbps)',
    dynamicDesc: () => tr('Входящий лимит QoS (Кбит/с; 0 — из sqm_download_kbps).', 'QoS inbound limit (kbps; 0 = sqm_download_kbps).'),
    defaultValue: 0,
    placeholder: '0',
    min: 0,
    depends: (values) => isTruthy(values.smart_queue),
    validate: validateMin(0, true),
  },
  {
    uciKey: 'tcp_profile',
    type: 'select',
    labelRu: 'Профиль TCP-стека исходящих подключений',
    labelEn: 'Outbound TCP Stack Profile',
    dynamicDesc: () => tr('Параметры TCP-сокетов исходящих соединений.', 'TCP socket profile for outbound connections.'),
    defaultValue: 'default',
    options: [
      { value: 'default', labelRu: 'По умолчанию (системный стек)', labelEn: 'Default (System Stack)' },
      { value: 'auto', labelRu: 'Авто (под отпечаток TLS uTLS)', labelEn: 'Auto (Match TLS uTLS Fingerprint)' },
      { value: 'windows', labelRu: 'Windows (TTL 128, MSS 1460, RCVBUF 64K)' },
      { value: 'macos', labelRu: 'macOS (TTL 64, MSS 1460, RCVBUF 128K)' },
      { value: 'ios', labelRu: 'iOS (TTL 64, MSS 1460, RCVBUF 64K)' },
      { value: 'android', labelRu: 'Android (TTL 64, MSS 1460, RCVBUF 64K)' },
      { value: 'linux', labelRu: 'Linux (TTL 64, MSS 1460, RCVBUF 85K)' },
    ],
  },
  {
    uciKey: 'selector_auto_failover',
    type: 'switch',
    labelRu: 'Автопереключение при сбое (в ручном выборе)',
    labelEn: 'Auto-switch on failure (manual selector)',
    dynamicDesc: () => tr('Переключать ручной селектор при сбое выбранного узла.', 'Switch manual selector if active node fails.'),
    defaultValue: false,
  },
  {
    uciKey: 'source_network_interfaces',
    type: 'multiselect',
    labelRu: 'Исходный сетевой интерфейс',
    labelEn: 'Source Network Interface',
    dynamicDesc: () => tr('Выберите LAN-интерфейсы, с которых перехватывается трафик.', 'Select the network interfaces from which traffic originates.'),
    allowCustom: true,
    showChips: true,
    dynamicChoices: (ctx) =>
      interfaceSelectOptions(ctx, ['br-lan']).map((o) => ({
        value: o.value,
        label: o.label,
      })),
  },
  {
    uciKey: 'excluded_ips',
    type: 'multiselect',
    labelRu: 'Глобальные исключения (полный обход)',
    labelEn: 'Global Excluded Devices / IPs',
    dynamicDesc: () => tr('IP/CIDR/MAC, идущие напрямую мимо перехвата и DNS.', 'Client IPs/CIDRs/MACs bypassing interception and DNS.'),
    placeholder: '192.168.1.50, 192.168.10.0/24',
    allowCustom: true,
    showChips: true,
    dynamicChoices: (ctx) =>
      ctx.lanDeviceChoicesIpOrMac ??
      Object.entries(ctx.lanClients ?? {}).map(([value, label]) => ({ value, label })),
    dynamicDynlistChoices: (ctx) => ctx.lanClients ?? {},
    dynamicOnBeforeOpen: (ctx) => ctx.onRefreshLanDevices,
  },
  {
    uciKey: 'enable_output_network_interface',
    type: 'switch',
    labelRu: 'Включить выходной сетевой интерфейс',
    labelEn: 'Enable Output Network Interface',
    dynamicDesc: () => tr('По умолчанию — автовыбор исходящего интерфейса.', 'Auto-detected when disabled.'),
    defaultValue: false,
  },
  {
    uciKey: 'output_network_interface',
    type: 'select',
    labelRu: 'Выходной сетевой интерфейс',
    labelEn: 'Output Network Interface',
    dynamicDesc: () => tr('Интерфейс, через который направляется исходящий трафик.', 'Select the outgoing network interface.'),
    dynamicOptions: (ctx) => [
      { value: '', label: tr('— Автовыбор —', '— Auto —') },
      ...interfaceSelectOptions(ctx, ['wan', 'eth0']),
    ],
    depends: (values) => isTruthy(values.enable_output_network_interface),
  },
  {
    uciKey: 'mwan3_compat',
    type: 'switch',
    labelRu: 'Совместимость с mwan3 (Multi-WAN)',
    labelEn: 'mwan3 Compatibility (Multi-WAN)',
    dynamicDesc: () => tr('Отключить auto_detect_interface для работы с mwan3.', 'Disable auto_detect_interface for mwan3 policies.'),
    defaultValue: false,
  },
  {
    uciKey: 'enable_badwan_interface_monitoring',
    type: 'switch',
    labelRu: 'Мониторинг интерфейсов',
    labelEn: 'Interface Monitoring',
    dynamicDesc: () => tr('Автоперезагрузка при изменении WAN-линка.', 'Monitor WAN state and reload on change.'),
    defaultValue: false,
  },
  {
    uciKey: 'show_router_connections',
    type: 'switch',
    labelRu: 'Показывать соединения самого роутера',
    labelEn: 'Show Router Connections',
    dynamicDesc: () => tr('Включить исходящие соединения роутера в мониторинг.', 'Include router-originated connections in monitoring.'),
    defaultValue: false,
  },
  {
    uciKey: 'badwan_monitored_interfaces',
    type: 'multiselect',
    labelRu: 'Отслеживаемые интерфейсы',
    labelEn: 'Monitored Interfaces',
    dynamicDesc: () => tr('Выберите WAN-интерфейсы для отслеживания.', 'Select the WAN interfaces to be monitored.'),
    allowCustom: true,
    showChips: true,
    dynamicChoices: (ctx) =>
      wanInterfaceSelectOptions(ctx, ['wan', 'wan2']).map((o) => ({
        value: o.value,
        label: o.label,
      })),
    depends: (values) => isTruthy(values.enable_badwan_interface_monitoring),
  },
  {
    uciKey: 'badwan_reload_delay',
    type: 'number',
    labelRu: 'Задержка мониторинга интерфейсов',
    labelEn: 'Interface Monitoring Delay',
    dynamicDesc: () => tr('Задержка перезагрузки после UP (мс).', 'Reload delay after UP (ms).'),
    defaultValue: 2000,
    min: 0,
    depends: (values) => isTruthy(values.enable_badwan_interface_monitoring),
    validate: validateMin(0, true),
  },
  {
    uciKey: 'wan_failover_enabled',
    type: 'switch',
    labelRu: 'Автопереключение на резервный WAN (Failover)',
    labelEn: 'Automatic WAN Failover',
    dynamicDesc: () => tr('Переключение маршрута на резервный WAN при потере связи.', 'Switch default route to backup WAN on loss.'),
    defaultValue: false,
  },
  {
    uciKey: 'wan_failover_primary',
    type: 'select',
    labelRu: 'Основной интерфейс WAN',
    labelEn: 'Primary WAN Interface',
    dynamicDesc: () => tr('Основной интерфейс доступа в интернет (например wan).', 'Main internet interface (e.g. wan).'),
    defaultValue: 'wan',
    dynamicOptions: (ctx) => wanInterfaceSelectOptions(ctx, ['wan', 'wan2', 'wwan']),
    depends: (values) => isTruthy(values.wan_failover_enabled),
  },
  {
    uciKey: 'wan_failover_backup',
    type: 'select',
    labelRu: 'Резервный интерфейс WAN',
    labelEn: 'Backup WAN Interface',
    dynamicDesc: () => tr('Резервный интерфейс (например wan2, wwan, usb).', 'Fallback internet interface (e.g. wan2, wwan, usb).'),
    defaultValue: 'wan2',
    dynamicOptions: (ctx) => wanInterfaceSelectOptions(ctx, ['wan', 'wan2', 'wwan'], true),
    depends: (values) => isTruthy(values.wan_failover_enabled),
  },
  {
    uciKey: 'wan_failover_probe_hosts',
    type: 'dynlist',
    labelRu: 'Проверочные хосты WAN Failover',
    labelEn: 'WAN Failover Probe Hosts',
    dynamicDesc: () => tr('IP-адреса, проверяемые через основной WAN (по умолчанию: 77.88.8.8, 1.1.1.1, 8.8.8.8).', 'IP addresses probed through the primary WAN (default: 77.88.8.8, 1.1.1.1, 8.8.8.8).'),
    placeholder: '77.88.8.8',
    depends: (values) => isTruthy(values.wan_failover_enabled),
  },
  {
    uciKey: 'wan_failover_failure_threshold',
    type: 'number',
    labelRu: 'Порог переключения на резерв (неудачных проверок)',
    labelEn: 'Failover Threshold (failed checks)',
    dynamicDesc: () => tr('Неудачных проверок до перехода на резерв.', 'Failed probes before backup switch.'),
    defaultValue: 3,
    min: 1,
    max: 30,
    depends: (values) => isTruthy(values.wan_failover_enabled),
    validate: validateRange(1, 30, true),
  },
  {
    uciKey: 'wan_failover_recovery_threshold',
    type: 'number',
    labelRu: 'Порог возврата на основной WAN (успешных проверок)',
    labelEn: 'Recovery Threshold (successful checks)',
    dynamicDesc: () => tr('Успешных проверок до возврата на основной.', 'Successful probes before returning.'),
    defaultValue: 3,
    min: 1,
    max: 30,
    depends: (values) => isTruthy(values.wan_failover_enabled),
    validate: validateRange(1, 30, true),
  },
  {
    uciKey: '_routing_profiles_panel',
    type: 'custom',
    labelRu: 'Сценарии маршрутизации (Резерв / mwan3 / Белые списки)',
    labelEn: 'Routing Profiles (Backup WAN / mwan3 / Whitelist)',
  },
  {
    uciKey: 'route_router_traffic',
    type: 'switch',
    labelRu: 'Маршрутизировать собственный трафик роутера',
    labelEn: "Route Router's Own Traffic",
    dynamicDesc: () => tr('Запросы самого роутера (curl, wget, opkg) через Tachyon.', 'Route router traffic (curl, wget, opkg) via Tachyon.'),
    defaultValue: false,
  },
  {
    uciKey: 'route_router_traffic_section',
    type: 'select',
    labelRu: 'Секция для трафика роутера',
    labelEn: 'Router Traffic Target Section',
    dynamicDesc: () => tr('Выберите секцию для исходящего трафика самого роутера.', 'Select the section for outgoing router traffic.'),
    dynamicOptions: (ctx) =>
      tunnelSectionSelectOptions(ctx, { labelRu: '— Выберите секцию —', labelEn: '— Select section —' }),
    depends: (values) => isTruthy(values.route_router_traffic),
  },
  {
    uciKey: 'tcp_bbr',
    type: 'switch',
    labelRu: 'TCP BBR (контроль перегрузки ядра)',
    labelEn: 'TCP BBR Congestion Control',
    dynamicDesc: () => tr('Включить TCP BBR при поддержке ядра.', 'Enable kernel TCP BBR if supported.'),
    defaultValue: true,
  },
];
