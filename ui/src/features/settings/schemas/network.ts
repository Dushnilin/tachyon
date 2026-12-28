import {
  asText,
  interfaceSelectOptions,
  isTruthy,
  sectionSelectOptions,
  validateCidrNoOverlap,
  validateDuration,
  validateIpOrHost,
  validateMin,
  validateRange,
  type SettingsFieldSpec,
} from './types';

export const NETWORK_SCHEMA: readonly SettingsFieldSpec[] = [
  {
    uciKey: 'keenetic_policy_mode',
    type: 'custom',
    keeneticOnly: true,
    labelRu: 'Политики доступа Keenetic',
    labelEn: 'Keenetic connection policies',
    descRu:
      'Назначайте устройства политикам в Keenetic. Выбор действует для новых соединений и DNS на выбранных интерфейсах. Глобальные исключения сохраняют приоритет.',
    descEn:
      'Assign devices in Keenetic. Selection applies to new connections and DNS on the chosen interfaces. Global exclusions still take priority.',
  },
  {
    uciKey: 'routing_strategy',
    type: 'select',
    labelRu: 'Глобальная стратегия маршрутизации',
    labelEn: 'Global Routing Strategy',
    descRu:
      'Выберите общую модель маршрутизации: выборочное направление (по спискам секций) или «Всё в туннель» (весь трафик через прокси, кроме исключений).',
    descEn:
      'Choose overall routing model: Selective split routing (only domains/subnets from sections go to proxy) or Full tunnel (all traffic routes through proxy, sections define exceptions).',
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
    descRu:
      'Секция (прокси, VPN или группа), через которую направляется остальной трафик в режиме «Всё в туннель».',
    descEn:
      'Section (proxy, VPN, or group) through which all remaining traffic is routed in Full Tunnel mode.',
    dynamicOptions: (ctx) =>
      sectionSelectOptions(ctx, { labelRu: '— По умолчанию —', labelEn: '— Default —' }),
    depends: (values) => asText(values.routing_strategy, 'split') === 'full_tunnel',
  },
  {
    uciKey: 'ipv6_mode',
    type: 'select',
    labelRu: 'Режим работы IPv6',
    labelEn: 'IPv6 Mode',
    descRu:
      'Только IPv4: отключает выдачу IPv6 (RA/DHCPv6/ULA) в LAN. Авто: включает IPv4 + IPv6 при наличии WAN6 и защищает от утечек без него. Двойной стек: нативный IPv4 + IPv6. Через IPv4-туннель: инкапсулирует IPv6 поверх IPv4-прокси.',
    descEn:
      'IPv4 Only: disables IPv6 addressing (RA/DHCPv6/ULA) on LAN. Auto: enables IPv4 + IPv6 when WAN6 is available and enforces leak guard otherwise. Dual-Stack: native IPv4 + IPv6. Over IPv4 Tunnel: encapsulates IPv6 over IPv4 proxies.',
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
        labelEn: 'IPv4 + IPv6: Auto (recommended)',
      },
      {
        value: 'dual_stack',
        labelRu: 'IPv4 + IPv6: Двойной стек (Dual-Stack)',
        labelEn: 'IPv4 + IPv6: Dual-Stack',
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
    descRu:
      'Ограничивает прямой IPv6-трафик на границе WAN/LAN, когда IPv6-туннелирование отключено или недоступно.',
    descEn:
      'Drops or rejects unproxied IPv6 traffic across WAN/LAN boundaries when IPv6 proxying is disabled or unavailable.',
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
    descRu:
      'TProxy: перехват через nftables (по умолчанию). TUN: ядро управляет маршрутами через tun-интерфейс. eBPF TC: перехват в TC ingress через bpf_sk_assign (Linux 5.7+, с авто-откатом на TProxy).',
    descEn:
      'TProxy: interception through nftables (default). TUN: core owns routes through a tun interface. eBPF TC: TC ingress via bpf_sk_assign (Linux 5.7+, auto-fallback to TProxy).',
    defaultValue: 'tproxy',
    options: [
      {
        value: 'tproxy',
        labelRu: 'TProxy + nftables (по умолчанию)',
        labelEn: 'TProxy + nftables (default)',
      },
      {
        value: 'tun',
        labelRu: 'TUN (ядро владеет маршрутами)',
        labelEn: 'TUN (core owns routes)',
      },
      {
        value: 'ebpf',
        labelRu: 'eBPF TC (bpf_sk_assign, без nftables)',
        labelEn: 'eBPF TC (bpf_sk_assign, no nftables)',
      },
      {
        value: 'socks',
        labelRu: 'SOCKS/HTTP только (без перехвата)',
        labelEn: 'SOCKS/HTTP only (no interception)',
      },
    ],
  },
  {
    uciKey: 'selective_tproxy',
    type: 'switch',
    labelRu: 'Селективный перехват (сохранять Flow Offloading для прямого трафика)',
    labelEn: 'Selective Interception (keep Flow Offloading for direct traffic)',
    descRu:
      'Перехватывать только адреса FakeIP, Tailscale CGNAT и явно указанные подсети. Прямой WAN-трафик сохраняет нативный NAT и Flow Offloading.',
    descEn:
      'Intercept only FakeIP addresses, Tailscale CGNAT, and explicit subnets. Direct WAN traffic preserves native NAT and Flow Offloading.',
    defaultValue: true,
    depends: (values) => {
      const m = asText(values.proxy_mode, 'tproxy');
      return m === 'tproxy' || m === 'ebpf';
    },
  },
  {
    uciKey: 'ebpf_auto_fallback_tproxy',
    type: 'switch',
    labelRu: 'Авто-откат eBPF TC на TProxy при отсутствии поддержки ядра',
    labelEn: 'Auto-fallback eBPF TC to TProxy on unsupported kernels',
    descRu:
      'Если ядро старше Linux 5.7 или без CONFIG_BPF_SYSCALL / clsact, выполняется переход на TProxy + nftables.',
    descEn:
      'If the router kernel is older than Linux 5.7 or lacks CONFIG_BPF_SYSCALL / clsact, falls back to TProxy + nftables.',
    defaultValue: true,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'ebpf',
  },
  {
    uciKey: 'ebpf_stats_enabled',
    type: 'switch',
    labelRu: 'Счётчики трафика по клиентам и доменам в eBPF',
    labelEn: 'Per-client and per-domain eBPF traffic counters',
    descRu:
      'Собирает per-CPU счётчики пакетов и байт прямо в TC ingress (только в RAM, без записи на флеш).',
    descEn:
      'Collects lock-free per-CPU packet and byte counters in TC ingress (RAM only, zero flash wear).',
    defaultValue: true,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'ebpf',
  },
  {
    uciKey: 'ebpf_dscp_enabled',
    type: 'switch',
    labelRu: 'Динамическая маркировка QoS / DSCP в eBPF TC',
    labelEn: 'Dynamic QoS / DSCP marking in eBPF TC',
    descRu:
      'Проставляет DSCP-метки (EF, AF21, CS0 и др.) прямо на IPv4/IPv6 пакетах в TC ingress.',
    descEn:
      'Stamps DSCP markings (EF, AF21, CS0, etc.) directly on IPv4/IPv6 packets in TC ingress.',
    defaultValue: false,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'ebpf',
  },
  {
    uciKey: 'ebpf_default_dscp',
    type: 'text',
    labelRu: 'DSCP по умолчанию (опционально)',
    labelEn: 'Default DSCP class (optional)',
    descRu:
      'Класс DiffServ (CS0, AF21, EF или 0..63), применяемый к трафику без отдельного правила.',
    descEn:
      'DiffServ class (CS0, AF21, EF, or 0..63) applied when no specific rule matches.',
    placeholder: 'CS0 / AF21 / EF',
    depends: (values) =>
      asText(values.proxy_mode, 'tproxy') === 'ebpf' &&
      isTruthy(values.ebpf_dscp_enabled),
  },
  {
    uciKey: 'ebpf_interfaces',
    type: 'dynlist',
    labelRu: 'LAN-интерфейсы для eBPF TC (опционально)',
    labelEn: 'LAN interfaces for eBPF TC (optional)',
    descRu:
      'Интерфейсы, на TC ingress которых подключается программа eBPF (например br-lan).',
    descEn: 'Interfaces where the eBPF TC ingress program attaches (e.g. br-lan).',
    placeholder: 'br-lan',
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'ebpf',
  },
  {
    uciKey: 'game_console_optimizer',
    type: 'switch',
    labelRu: 'Оптимизатор игровых консолей (NAT Type 1)',
    labelEn: 'Game Console Optimizer (NAT Type 1)',
    descRu:
      'Направляет UDP-трафик выбранных консолей (PS5/Xbox) напрямую для Full Cone NAT, оставляя TCP через прокси.',
    descEn:
      'Routes UDP traffic for selected game consoles (PS5/Xbox) directly for NAT Type 1/2 while keeping TCP proxied.',
    defaultValue: false,
  },
  {
    uciKey: 'game_console_ips',
    type: 'dynlist',
    labelRu: 'IP игровых консолей',
    labelEn: 'Game Console IPs',
    descRu: 'Укажите IP-адреса игровых консолей в локальной сети.',
    descEn: 'Enter the LAN IP addresses of your game consoles.',
    placeholder: '192.168.1.50',
    depends: (values) => isTruthy(values.game_console_optimizer),
    validate: validateIpOrHost(true),
  },
  {
    uciKey: 'tun_kill_switch',
    type: 'switch',
    labelRu: 'Kill-switch TUN при падении ядра',
    labelEn: 'TUN kill-switch if the core fails',
    descRu:
      'При наличии секций Fail-Closed закрывает прямой выход LAN в интернет при исчезновении tun-интерфейса.',
    descEn:
      'While a section is Fail-Closed, prevents LAN clients from routing directly if the tun interface disappears.',
    defaultValue: true,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_interface',
    type: 'text',
    labelRu: 'Имя TUN-интерфейса',
    labelEn: 'TUN Interface Name',
    descRu: 'Имя tun-интерфейса, создаваемого ядром в режиме TUN.',
    descEn: 'Name of the tun interface the core creates in TUN mode.',
    defaultValue: 'tun0',
    placeholder: 'tun0',
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_stack',
    type: 'select',
    labelRu: 'Сетевой стек TUN',
    labelEn: 'TUN Network Stack',
    descRu:
      'Стек пользовательского пространства: mixed (быстрее), system (ядро), gvisor.',
    descEn:
      'User-space stack for the tun interface: mixed (faster), system (kernel stack), gvisor.',
    defaultValue: 'mixed',
    options: [
      { value: 'mixed', labelRu: 'Mixed (по умолчанию)', labelEn: 'Mixed (default)' },
      { value: 'system', labelRu: 'System', labelEn: 'System' },
      { value: 'gvisor', labelRu: 'gVisor', labelEn: 'gVisor' },
    ],
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_auto_route',
    type: 'switch',
    labelRu: 'Ядро само ставит маршрут по умолчанию',
    labelEn: 'The core installs the default route itself',
    descRu:
      'Ядро переносит маршрут по умолчанию в таблицу 2022 и не трогает main.',
    descEn: 'The core installs the default route into table 2022 and leaves main alone.',
    defaultValue: true,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_mtu',
    type: 'number',
    labelRu: 'MTU TUN-интерфейса',
    labelEn: 'TUN Interface MTU',
    descRu:
      'MTU tun-интерфейса. Слишком большое значение вызывает фрагментацию, слишком маленькое снижает пропускную способность.',
    descEn: 'MTU of the tun interface.',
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
    descRu: 'Включает разгрузку сегментации (GSO) для снижения нагрузки на CPU.',
    descEn: 'Enables GSO on the tun interface to lower CPU usage at high throughput.',
    defaultValue: false,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_endpoint_independent_nat',
    type: 'switch',
    labelRu: 'Endpoint-Independent NAT в TUN',
    labelEn: 'TUN Endpoint-Independent NAT',
    descRu:
      'Улучшает прохождение STUN/WebRTC и голосового UDP-трафика в стеке gVisor/Mixed.',
    descEn: 'Improves STUN/WebRTC and UDP voice traversal in the gVisor/Mixed stack.',
    defaultValue: true,
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
  },
  {
    uciKey: 'tun_udp_timeout',
    type: 'text',
    labelRu: 'Таймаут UDP-сессий в TUN',
    labelEn: 'TUN UDP Session Timeout',
    descRu: 'Время жизни неактивных UDP-сессий в TUN (например: 5m, 300s).',
    descEn: 'Idle timeout for UDP sessions in TUN mode (e.g. 5m, 300s).',
    placeholder: '5m',
    depends: (values) => asText(values.proxy_mode, 'tproxy') === 'tun',
    validate: validateDuration(true),
  },
  {
    uciKey: 'tun_inet4',
    type: 'text',
    labelRu: 'Адрес TUN IPv4 (CIDR)',
    labelEn: 'TUN IPv4 Address (CIDR)',
    descRu:
      'Адрес и маска TUN-интерфейса IPv4 (по умолчанию: 172.19.0.1/30). Не должен пересекаться с FakeIP IPv4.',
    descEn:
      'IPv4 CIDR address for the TUN interface (default: 172.19.0.1/30). Must not overlap with FakeIP IPv4.',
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
    descRu:
      'Адрес и маска TUN-интерфейса IPv6 (например: fdfe:dcba:9876::1/126). Не должен пересекаться с FakeIPv6.',
    descEn:
      'IPv6 CIDR address for the TUN interface (e.g. fdfe:dcba:9876::1/126). Must not overlap with FakeIPv6.',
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
    descRu:
      'Встроенный планировщик очередей tachyon-core (CAKE-lite): приоритет DNS, рукопожатиям, голосу и играм.',
    descEn:
      'Built-in queue scheduler (CAKE-lite): prioritizes DNS, handshakes, voice, and gaming ahead of bulk downloads.',
    defaultValue: false,
  },
  {
    uciKey: 'qos_cake_diffserv',
    type: 'switch',
    labelRu: 'Приоритизация DSCP в CAKE (diffserv4)',
    labelEn: 'CAKE DSCP Prioritization (diffserv4)',
    descRu:
      'Использовать классы diffserv4 вместо besteffort для разделения интерактивного и фонового трафика.',
    descEn:
      'Use CAKE diffserv4 classes instead of besteffort to prioritize interactive, gaming, and bulk traffic.',
    defaultValue: false,
    depends: (values) => isTruthy(values.smart_queue),
  },
  {
    uciKey: 'qos_inbound_limit_kbps',
    type: 'number',
    labelRu: 'Лимит входящего канала для QoS (Кбит/с)',
    labelEn: 'QoS Inbound Limit (kbps)',
    descRu:
      'Ограничение входящей полосы (Кбит/с). 0 — использовать sqm_download_kbps.',
    descEn: 'Inbound bandwidth limit for QoS shaping (kbps). 0 uses sqm_download_kbps.',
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
    descRu:
      'Параметры TCP-сокетов (TTL, MSS, окно приёма) для исходящих подключений tachyon-core.',
    descEn:
      'TCP socket parameters (TTL, MSS, receive window) for outbound connections in tachyon-core.',
    defaultValue: 'default',
    options: [
      { value: 'default', labelRu: 'По умолчанию (системный стек)', labelEn: 'Default (system stack)' },
      { value: 'auto', labelRu: 'Авто (под профиль TLS uTLS)', labelEn: 'Auto (match TLS profile)' },
      { value: 'windows', labelRu: 'Windows (TTL 128, MSS 1460, RCVBUF 64K)', labelEn: 'Windows (TTL 128, MSS 1460, RCVBUF 64K)' },
      { value: 'macos', labelRu: 'macOS (TTL 64, MSS 1460, RCVBUF 128K)', labelEn: 'macOS (TTL 64, MSS 1460, RCVBUF 128K)' },
      { value: 'ios', labelRu: 'iOS (TTL 64, MSS 1460, RCVBUF 64K)', labelEn: 'iOS (TTL 64, MSS 1460, RCVBUF 64K)' },
      { value: 'android', labelRu: 'Android (TTL 64, MSS 1460, RCVBUF 64K)', labelEn: 'Android (TTL 64, MSS 1460, RCVBUF 64K)' },
      { value: 'linux', labelRu: 'Linux (TTL 64, MSS 1460, RCVBUF 85K)', labelEn: 'Linux (TTL 64, MSS 1460, RCVBUF 85K)' },
    ],
  },
  {
    uciKey: 'selector_auto_failover',
    type: 'switch',
    labelRu: 'Автопереключение при сбое (в ручном выборе)',
    labelEn: 'Auto-switch on failure (manual selector)',
    descRu:
      'Автоматически переключать селектор секции на рабочий узел при сбое выбранного вручную узла.',
    descEn:
      'Automatically switch a section selector to a working node if the manually selected node fails latency checks.',
    defaultValue: true,
  },
  {
    uciKey: 'source_network_interfaces',
    type: 'multiselect',
    labelRu: 'Исходный сетевой интерфейс',
    labelEn: 'Source Network Interface',
    descRu: 'Выберите LAN-интерфейсы, с которых перехватывается трафик.',
    descEn: 'Select the network interfaces from which traffic originates.',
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
    type: 'dynlist',
    labelRu: 'Глобальные исключения (прямой маршрут)',
    labelEn: 'Global Excluded Devices / IPs',
    descRu:
      'Локальные IP-адреса, подсети (CIDR) или MAC-адреса устройств, чей трафик идёт напрямую мимо TPROXY/TUN и DNS-перехвата.',
    descEn:
      'Local client IPs, CIDRs, or MAC addresses whose traffic completely bypasses TPROXY/TUN and DNS interception.',
    placeholder: '192.168.1.50, 192.168.10.0/24',
    dynamicDynlistChoices: (ctx) => ctx.lanClients ?? {},
  },
  {
    uciKey: 'enable_output_network_interface',
    type: 'switch',
    labelRu: 'Включить выходной сетевой интерфейс',
    labelEn: 'Enable Output Network Interface',
    descRu: 'По умолчанию исходящий интерфейс определяется автоматически.',
    descEn: 'Manually select the outgoing network interface (auto-detected by default).',
    defaultValue: false,
  },
  {
    uciKey: 'output_network_interface',
    type: 'select',
    labelRu: 'Выходной сетевой интерфейс',
    labelEn: 'Output Network Interface',
    descRu: 'Интерфейс, через который направляется исходящий трафик.',
    descEn: 'Select the outgoing network interface.',
    dynamicOptions: (ctx) => interfaceSelectOptions(ctx, ['wan', 'eth0']),
    depends: (values) => isTruthy(values.enable_output_network_interface),
  },
  {
    uciKey: 'mwan3_compat',
    type: 'switch',
    labelRu: 'Совместимость с mwan3 (Multi-WAN)',
    labelEn: 'mwan3 Compatibility (Multi-WAN)',
    descRu:
      'Отключает автовыбор исходящего интерфейса в tachyon-core, чтобы трафик подчинялся политикам mwan3.',
    descEn:
      'Disables auto_detect_interface in tachyon-core so outgoing traffic follows mwan3 multi-WAN policies.',
    defaultValue: false,
  },
  {
    uciKey: 'enable_badwan_interface_monitoring',
    type: 'switch',
    labelRu: 'Мониторинг интерфейсов',
    labelEn: 'Interface Monitoring',
    descRu:
      'Отслеживание состояния WAN-интерфейсов, переключение Multi-WAN и автоперезагрузка при изменении линка.',
    descEn:
      'Monitor WAN interfaces for state changes, Multi-WAN switching, and automatic reload.',
    defaultValue: false,
  },
  {
    uciKey: 'show_router_connections',
    type: 'switch',
    labelRu: 'Показывать соединения самого роутера',
    labelEn: 'Show Router Connections',
    descRu:
      'Показывать в мониторинге исходящие соединения самого роутера, а не только клиентов LAN.',
    descEn:
      'Show outgoing router connections in monitoring alongside LAN clients.',
    defaultValue: false,
  },
  {
    uciKey: 'badwan_monitored_interfaces',
    type: 'multiselect',
    labelRu: 'Отслеживаемые интерфейсы',
    labelEn: 'Monitored Interfaces',
    descRu: 'Выберите WAN-интерфейсы для отслеживания.',
    descEn: 'Select the WAN interfaces to be monitored.',
    allowCustom: true,
    showChips: true,
    dynamicChoices: (ctx) =>
      interfaceSelectOptions(ctx, ['wan', 'wan2']).map((o) => ({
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
    descRu: 'Задержка в миллисекундах перед перезагрузкой после события UP.',
    descEn: 'Delay in milliseconds before reloading Tachyon after interface UP.',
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
    descRu:
      'Автоматически проверяет основной WAN и переключает маршрут по умолчанию на резервный при потере связи.',
    descEn:
      'Automatically probes the primary WAN and switches the default route to backup WAN when connectivity is lost.',
    defaultValue: false,
  },
  {
    uciKey: 'wan_failover_primary',
    type: 'select',
    labelRu: 'Основной интерфейс WAN',
    labelEn: 'Primary WAN Interface',
    descRu: 'Основной интерфейс доступа в интернет (например wan).',
    descEn: 'Main internet interface (e.g. wan).',
    dynamicOptions: (ctx) => interfaceSelectOptions(ctx, ['wan', 'wan2']),
    depends: (values) => isTruthy(values.wan_failover_enabled),
  },
  {
    uciKey: 'wan_failover_backup',
    type: 'select',
    labelRu: 'Резервный интерфейс WAN',
    labelEn: 'Backup WAN Interface',
    descRu: 'Резервный интерфейс (например wan2, wwan, usb).',
    descEn: 'Fallback internet interface (e.g. wan2, wwan, usb).',
    dynamicOptions: (ctx) => interfaceSelectOptions(ctx, ['wan2', 'wwan', 'usb']),
    depends: (values) => isTruthy(values.wan_failover_enabled),
  },
  {
    uciKey: 'wan_failover_probe_hosts',
    type: 'dynlist',
    labelRu: 'Проверочные хосты WAN Failover',
    labelEn: 'WAN Failover Probe Hosts',
    descRu:
      'IP-адреса, проверяемые через основной WAN (по умолчанию: 77.88.8.8, 1.1.1.1, 8.8.8.8).',
    descEn:
      'IP addresses probed through the primary WAN (default: 77.88.8.8, 1.1.1.1, 8.8.8.8).',
    placeholder: '77.88.8.8',
    depends: (values) => isTruthy(values.wan_failover_enabled),
  },
  {
    uciKey: 'wan_failover_failure_threshold',
    type: 'number',
    labelRu: 'Порог переключения на резерв (неудачных проверок)',
    labelEn: 'Failover Threshold (failed checks)',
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
    descRu:
      'Направляет локальные запросы самого роутера (curl, wget, opkg) через Tachyon.',
    descEn:
      'Routes local traffic originating from the router itself (curl, wget, opkg) through Tachyon.',
    defaultValue: false,
  },
  {
    uciKey: 'route_router_traffic_section',
    type: 'select',
    labelRu: 'Секция для трафика роутера',
    labelEn: 'Router Traffic Target Section',
    descRu: 'Выберите секцию для исходящего трафика самого роутера.',
    descEn: 'Select the section for outgoing router traffic.',
    dynamicOptions: (ctx) =>
      sectionSelectOptions(ctx, { labelRu: '— Выберите секцию —', labelEn: '— Select section —' }),
    depends: (values) => isTruthy(values.route_router_traffic),
  },
  {
    uciKey: 'tcp_bbr',
    type: 'switch',
    labelRu: 'TCP BBR (контроль перегрузки ядра)',
    labelEn: 'TCP BBR Congestion Control',
    descRu:
      'Включает алгоритм управления перегрузкой TCP BBR на уровне ядра Linux при наличии поддержки bbr и fq/fq_codel.',
    descEn:
      'Enables Linux kernel TCP BBR congestion control when supported by the kernel.',
    defaultValue: true,
  },
];
