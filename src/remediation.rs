//! Single source of truth for Doctor quick-fix actions, risk tiers, platform/edition
//! scoping, causal ordering, and verified batch remediation plans.

use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::core_mgr::CoreManager;
use crate::diagnostics::{self, DoctorReport, VerifiedFixResult};
pub use crate::remediation_patch::*;
use crate::store::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskTier {
    Safe,
    Disruptive,
    ConfigChange,
    Advisory,
}

impl RiskTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Disruptive => "disruptive",
            Self::ConfigChange => "config_change",
            Self::Advisory => "advisory",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformScope {
    All,
    OpenWrtOnly,
    EntwareOnly,
    KeeneticOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditionScope {
    All,
    FullOnly,
    WarpAuto,
    Stream,
    ServerInbounds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoHealLevel {
    Never,
    SafeAuto,
    FullAuto,
}

#[derive(Debug, Clone, Copy)]
pub struct FixSpec {
    pub id: &'static str,
    pub accepts_arg: bool,
    pub risk_tier: RiskTier,
    pub platform: PlatformScope,
    pub edition: EditionScope,
    pub writes_flash: bool,
    pub auto_heal: AutoHealLevel,
    pub batch_safe: bool,
    pub cooldown_secs: i64,
    pub settle_ms: u64,
    pub causal_priority: u8,
    pub label_ru: &'static str,
    pub label_en: &'static str,
    pub description_ru: &'static str,
    pub description_en: &'static str,
    pub resolves_prefixes: &'static [&'static str],
    #[cfg_attr(not(any(feature = "ai-doctor", test)), allow(dead_code))]
    pub ai_exposed: bool,
}

pub const FIX_CATALOG: &[FixSpec] = &[
    // 10 — WAN & Network interface
    FixSpec {
        id: "fix_wan_interface",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 2000,
        causal_priority: 10,
        label_ru: "Проверить и переподключить WAN",
        label_en: "Check and reconnect WAN",
        description_ru: "Перезапускает интерфейс WAN (OpenWrt) и проверяет доступность внешнего канала.",
        description_en: "Reloads WAN interface (OpenWrt) and re-probes upstream reachability.",
        resolves_prefixes: &["wan_down"],
        ai_exposed: true,
    },
    FixSpec {
        id: "fix_gateway",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 30,
        settle_ms: 2000,
        causal_priority: 10,
        label_ru: "Проверить шлюз WAN",
        label_en: "Resolve WAN gateway",
        description_ru: "Переподключает WAN и проверяет сетевую таблицу.",
        description_en: "Reconnects WAN and verifies routing table.",
        resolves_prefixes: &["wan_down"],
        ai_exposed: false,
    },
    FixSpec {
        id: "restart_network",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::OpenWrtOnly,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 2500,
        causal_priority: 10,
        label_ru: "Перезагрузить сетевую подсистему",
        label_en: "Reload network subsystem",
        description_ru: "Выполняет /etc/init.d/network reload и пересобирает перехват.",
        description_en: "Runs /etc/init.d/network reload and reconciles interception.",
        resolves_prefixes: &["wan_down"],
        ai_exposed: false,
    },
    // 20 — System clock
    FixSpec {
        id: "fix_system_time",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 500,
        causal_priority: 20,
        label_ru: "Синхронизировать системное время (NTP)",
        label_en: "Sync system time (NTP)",
        description_ru: "Синхронизирует часы роутера через NTP (IP/домен), chronyc или HTTP Date.",
        description_en: "Syncs router clock via NTP (IP/domain), chronyc, or HTTP Date header.",
        resolves_prefixes: &["clock_skew"],
        ai_exposed: true,
    },
    // 25 — RAM tmpfs cleanup
    FixSpec {
        id: "cleanup_tmpfs_artifacts",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 60,
        settle_ms: 300,
        causal_priority: 25,
        label_ru: "Очистить временные файлы tmpfs",
        label_en: "Clean up tmpfs artifacts",
        description_ru: "Удаляет старые .prev логи, лишние дампы Blackbox и временные кэши сканеров из RAM tmpfs.",
        description_en: "Removes rotated .prev logs, older Blackbox dumps, and scanner temp files from RAM tmpfs.",
        resolves_prefixes: &["tmpfs_low_space"],
        ai_exposed: true,
    },
    // 30 — Binary & daemon lifecycle
    FixSpec {
        id: "rollback_core_binary",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 2500,
        causal_priority: 30,
        label_ru: "Откатить бинарник tachyon-core",
        label_en: "Rollback tachyon-core binary",
        description_ru: "Восстанавливает предыдущую резервную копию бинарника ядра и запускает его.",
        description_en: "Restores the backed-up core binary and restarts it.",
        resolves_prefixes: &["core_binary_corrupt"],
        ai_exposed: true,
    },
    FixSpec {
        id: "switch_core_full",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::ServerInbounds,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 120,
        settle_ms: 2500,
        causal_priority: 30,
        label_ru: "Переключить tachyon-core на Full",
        label_en: "Switch tachyon-core to Full",
        description_ru: "Загружает и устанавливает сборку tachyon-core Full для поддержки входящих серверов.",
        description_en: "Downloads and installs tachyon-core Full to enable inbound servers.",
        resolves_prefixes: &["core_edition_mismatch"],
        ai_exposed: true,
    },
    FixSpec {
        id: "upgrade_core",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 120,
        settle_ms: 2500,
        causal_priority: 30,
        label_ru: "Обновить tachyon-core",
        label_en: "Upgrade tachyon-core",
        description_ru: "Запускает задачу обновления бинарника tachyon-core до актуальной версии.",
        description_en: "Starts the tachyon-core binary update job.",
        resolves_prefixes: &[],
        ai_exposed: false,
    },
    FixSpec {
        id: "restart_tachyon_daemon",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 0,
        causal_priority: 32,
        label_ru: "Перезапустить службу Tachyon",
        label_en: "Restart Tachyon daemon",
        description_ru: "Отложенно перезапускает управляющий демон Tachyon для перехода на обновлённый бинарник.",
        description_en: "Schedules a detached Tachyon daemon restart to switch to the updated binary.",
        resolves_prefixes: &["stale_deleted_binary"],
        ai_exposed: true,
    },
    // 40 — Core process
    FixSpec {
        id: "restart_core",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 20,
        settle_ms: 2500,
        causal_priority: 40,
        label_ru: "Запустить / перезапустить tachyon-core",
        label_en: "Start / restart tachyon-core",
        description_ru: "Завершает зависшие/дублирующие процессы ядра и запускает чистый экземпляр.",
        description_en: "Stops stalled/duplicate core processes and starts a clean instance.",
        resolves_prefixes: &[
            "core_stopped",
            "core_unresponsive",
            "core_duplicate_process",
        ],
        ai_exposed: true,
    },
    FixSpec {
        id: "start_core",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 20,
        settle_ms: 2500,
        causal_priority: 40,
        label_ru: "Запустить ядро",
        label_en: "Start core",
        description_ru: "Запускает процесс tachyon-core.",
        description_en: "Starts the tachyon-core process.",
        resolves_prefixes: &["core_stopped"],
        ai_exposed: false,
    },
    FixSpec {
        id: "start_tachyon_core",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 20,
        settle_ms: 2500,
        causal_priority: 40,
        label_ru: "Запустить tachyon-core",
        label_en: "Start tachyon-core",
        description_ru: "Запускает процесс tachyon-core.",
        description_en: "Starts the tachyon-core process.",
        resolves_prefixes: &["core_stopped"],
        ai_exposed: false,
    },
    // 50 — Config sync & LKG
    FixSpec {
        id: "hot_reload_core",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 15,
        settle_ms: 1500,
        causal_priority: 50,
        label_ru: "Выполнить Hot-Reload ядра",
        label_en: "Hot-reload core",
        description_ru: "Пересобирает и применяет текущую конфигурацию ядра без полного простоя.",
        description_en: "Recompiles and hot-reloads the current core configuration.",
        resolves_prefixes: &["config_drift", "fakeip6_config_drift", "config_quarantine"],
        ai_exposed: true,
    },
    FixSpec {
        id: "doctor_fix",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: true,
        cooldown_secs: 20,
        settle_ms: 1500,
        causal_priority: 52,
        label_ru: "Переприменить конфиг и списки",
        label_en: "Reapply config and rule-sets",
        description_ru: "Выполняет Hot-Reload конфигурации ядра; при ошибке обновляет списки и повторяет.",
        description_en: "Hot-reloads core config; updates rule-sets and retries on failure.",
        resolves_prefixes: &["fakeip6_config_drift", "config_drift"],
        ai_exposed: false,
    },
    FixSpec {
        id: "rollback_known_good",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 2000,
        causal_priority: 55,
        label_ru: "Откатиться к Last Known Good (LKG)",
        label_en: "Rollback to Last Known Good",
        description_ru: "Восстанавливает последний подтверждённый рабочий снимок конфигурации и перезагружает ядро.",
        description_en: "Restores the last verified working config snapshot and reloads the core.",
        resolves_prefixes: &["config_quarantine"],
        ai_exposed: true,
    },
    FixSpec {
        id: "restore_lkg",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 2000,
        causal_priority: 55,
        label_ru: "Восстановить LKG снимок",
        label_en: "Restore LKG snapshot",
        description_ru: "Восстанавливает конфигурацию из снимка Last Known Good.",
        description_en: "Restores configuration from the Last Known Good snapshot.",
        resolves_prefixes: &["config_quarantine"],
        ai_exposed: false,
    },
    FixSpec {
        id: "ack_store_recovery",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 5,
        settle_ms: 100,
        causal_priority: 58,
        label_ru: "Подтвердить восстановление хранилища",
        label_en: "Acknowledge store recovery",
        description_ru: "Сбрасывает предупреждение о недавнем откате хранилища к known_good.",
        description_en: "Clears the warning about recent store fallback to known_good.",
        resolves_prefixes: &["store_recovered_from_lkg"],
        ai_exposed: false,
    },
    // 60 — Firewall, net stack & kernel utilities
    FixSpec {
        id: "install_entware_netfilter_pkgs",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::EntwareOnly,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 120,
        settle_ms: 1000,
        causal_priority: 59,
        label_ru: "Установить iptables/ipset через opkg",
        label_en: "Install iptables/ipset via opkg",
        description_ru: "Выполняет opkg update и доустанавливает отсутствующие пакеты iptables и ipset.",
        description_en: "Runs opkg update and installs missing iptables/ipset packages.",
        resolves_prefixes: &["entware_iptables_missing", "entware_ipset_missing"],
        ai_exposed: true,
    },
    FixSpec {
        id: "repair_tun_or_switch_tproxy",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::FullAuto,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 2000,
        causal_priority: 59,
        label_ru: "Загрузить модуль TUN или перейти на TProxy",
        label_en: "Load TUN module or switch to TProxy",
        description_ru: "Пробует загрузить модуль tun и создать /dev/net/tun; при отсутствии поддержки переключает режим на TProxy.",
        description_en: "Attempts to load tun module and create /dev/net/tun; switches to TProxy if unavailable.",
        resolves_prefixes: &["entware_tun_missing"],
        ai_exposed: true,
    },
    FixSpec {
        id: "fix_ip_symlink",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::OpenWrtOnly,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 60,
        settle_ms: 300,
        causal_priority: 60,
        label_ru: "Восстановить ссылку /sbin/ip на ip-full",
        label_en: "Restore /sbin/ip symlink to ip-full",
        description_ru: "Атомарно восстанавливает симлинк /sbin/ip, перезаписанный BusyBox.",
        description_en: "Atomically restores /sbin/ip symlink overwritten by BusyBox.",
        resolves_prefixes: &["ip_symlink_busybox"],
        ai_exposed: true,
    },
    FixSpec {
        id: "heal_network_stack",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 15,
        settle_ms: 1000,
        causal_priority: 60,
        label_ru: "Пересобрать сетевой стек",
        label_en: "Rebuild network stack",
        description_ru: "Перестраивает правила nftables/iptables, ip rule, маршруты и удаляет устаревшие notrack-таблицы.",
        description_en: "Rebuilds nftables/iptables rules, ip rules, routes, and removes legacy notrack tables.",
        resolves_prefixes: &[
            "nft_missing",
            "legacy_bypass_notrack_active",
            "routing_table_drift",
        ],
        ai_exposed: true,
    },
    FixSpec {
        id: "reconcile_nftables",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::OpenWrtOnly,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 15,
        settle_ms: 1000,
        causal_priority: 60,
        label_ru: "Восстановить таблицу nftables",
        label_en: "Reconcile nftables rules",
        description_ru: "Пересоздаёт inet TachyonTable и правила маршрутизации TProxy.",
        description_en: "Rebuilds inet TachyonTable and TProxy routing rules.",
        resolves_prefixes: &["nft_missing", "routing_table_drift"],
        ai_exposed: true,
    },
    FixSpec {
        id: "reconcile_firewall",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 15,
        settle_ms: 1000,
        causal_priority: 60,
        label_ru: "Восстановить правила фаервола",
        label_en: "Reconcile firewall rules",
        description_ru: "Восстанавливает цепочки iptables/ipset или nftables и политику маршрутизации.",
        description_en: "Restores iptables/ipset or nftables chains and routing policies.",
        resolves_prefixes: &["nft_missing", "routing_table_drift"],
        ai_exposed: true,
    },
    FixSpec {
        id: "rebuild_rules",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 15,
        settle_ms: 1000,
        causal_priority: 60,
        label_ru: "Перестроить правила фаервола",
        label_en: "Rebuild firewall rules",
        description_ru: "Полностью пересобирает правила перехвата трафика.",
        description_en: "Rebuilds traffic interception rules.",
        resolves_prefixes: &["nft_missing", "routing_table_drift"],
        ai_exposed: false,
    },
    FixSpec {
        id: "reset_firewall",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 30,
        settle_ms: 1000,
        causal_priority: 60,
        label_ru: "Перезапустить правила фаервола",
        label_en: "Restart firewall rules",
        description_ru: "Пересоздаёт правила фаервола Tachyon.",
        description_en: "Recreates Tachyon firewall rules.",
        resolves_prefixes: &["nft_missing"],
        ai_exposed: false,
    },
    FixSpec {
        id: "sync_flow_offload_guard",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::OpenWrtOnly,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 500,
        causal_priority: 62,
        label_ru: "Установить защиту Flow Offloading",
        label_en: "Install Flow Offloading guard",
        description_ru: "Создаёт и применяет правило fw4 10-tachyon-offload.nft.",
        description_en: "Creates and applies fw4 guard 10-tachyon-offload.nft.",
        resolves_prefixes: &["flow_offloading_guard_missing"],
        ai_exposed: true,
    },
    FixSpec {
        id: "disable_flow_offloading",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::OpenWrtOnly,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 62,
        label_ru: "Отключить Flow Offloading в fw4",
        label_en: "Disable Flow Offloading in fw4",
        description_ru: "Отключает программный и аппаратный Flow Offloading в UCI firewall и перезагружает fw4.",
        description_en: "Disables software/hardware Flow Offloading in UCI firewall and reloads fw4.",
        resolves_prefixes: &["flow_offloading_conflict", "flow_offloading_guard_missing"],
        ai_exposed: true,
    },
    // 70 — DNS cascade, resolv.conf, odhcpd
    FixSpec {
        id: "fix_resolv_symlink",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::OpenWrtOnly,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 300,
        causal_priority: 70,
        label_ru: "Восстановить /etc/resolv.conf",
        label_en: "Repair /etc/resolv.conf symlink",
        description_ru: "Проверяет и восстанавливает симлинк /etc/resolv.conf на локальный резолвер 127.0.0.1.",
        description_en: "Verifies and repairs /etc/resolv.conf symlink to local 127.0.0.1 resolver.",
        resolves_prefixes: &["resolv_conf_invalid"],
        ai_exposed: true,
    },
    FixSpec {
        id: "fix_odhcpd_ipv6_dns",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::OpenWrtOnly,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 60,
        settle_ms: 800,
        causal_priority: 71,
        label_ru: "Настроить IPv6 DNS в odhcpd",
        label_en: "Configure IPv6 DNS in odhcpd",
        description_ru: "Синхронизирует ra_dns и list dns в dhcp.lan и перезагружает odhcpd.",
        description_en: "Synchronizes ra_dns and dns list in dhcp.lan and reloads odhcpd.",
        resolves_prefixes: &["odhcpd_ipv6_dns_missing"],
        ai_exposed: true,
    },
    FixSpec {
        id: "fix_dnsmasq",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::OpenWrtOnly,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 1500,
        causal_priority: 72,
        label_ru: "Восстановить каскад и перезапустить dnsmasq",
        label_en: "Repair cascade and restart dnsmasq",
        description_ru: "Обновляет tachyon.conf, перезапускает dnsmasq и проверяет живой DNS-ответ на 127.0.0.1:53.",
        description_en: "Updates tachyon.conf, restarts dnsmasq, and verifies live DNS on 127.0.0.1:53.",
        resolves_prefixes: &["dnsmasq_cascade_broken"],
        ai_exposed: true,
    },
    FixSpec {
        id: "flush_core_dns",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 15,
        settle_ms: 800,
        causal_priority: 74,
        label_ru: "Сбросить кэш и апстримы DNS ядра",
        label_en: "Flush core DNS cache & upstreams",
        description_ru: "Очищает кэш и переподключает DNS-апстримы внутри tachyon-core.",
        description_en: "Flushes DNS cache and resets DNS upstreams inside tachyon-core.",
        resolves_prefixes: &["dns_unhealthy", "dns_path_", "outbound_err_dns_fail_"],
        ai_exposed: true,
    },
    FixSpec {
        id: "clear_dns_cache",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 15,
        settle_ms: 800,
        causal_priority: 74,
        label_ru: "Очистить кэш DNS",
        label_en: "Clear DNS cache",
        description_ru: "Очищает кэш DNS ядра и (на OpenWrt) перезапускает dnsmasq.",
        description_en: "Clears core DNS cache and restarts dnsmasq on OpenWrt.",
        resolves_prefixes: &["dns_unhealthy", "dns_path_"],
        ai_exposed: true,
    },
    FixSpec {
        id: "restart_core_dns",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 20,
        settle_ms: 1000,
        causal_priority: 74,
        label_ru: "Перезапустить DNS ядра",
        label_en: "Restart core DNS",
        description_ru: "Сбрасывает DNS ядра и перезапускает dnsmasq на OpenWrt.",
        description_en: "Flushes core DNS and restarts dnsmasq on OpenWrt.",
        resolves_prefixes: &["dns_unhealthy"],
        ai_exposed: false,
    },
    FixSpec {
        id: "restart_tachyon_core_dns",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 20,
        settle_ms: 1000,
        causal_priority: 74,
        label_ru: "Перезапустить DNS tachyon-core",
        label_en: "Restart tachyon-core DNS",
        description_ru: "Сбрасывает DNS ядра и перезапускает dnsmasq на OpenWrt.",
        description_en: "Flushes core DNS and restarts dnsmasq on OpenWrt.",
        resolves_prefixes: &["dns_unhealthy"],
        ai_exposed: false,
    },
    // 80 — Bootstrap DNS, DoH, FakeIP
    FixSpec {
        id: "fix_bootstrap_dns",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::FullAuto,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 80,
        label_ru: "Подобрать рабочий Bootstrap DNS",
        label_en: "Auto-select healthy Bootstrap DNS",
        description_ru: "Проверяет пул Bootstrap DNS прямыми запросами и записывает два рабочих сервера без FakeIP-петли.",
        description_en: "Probes candidate Bootstrap DNS servers directly and saves two healthy servers without FakeIP loops.",
        resolves_prefixes: &[
            "bootstrap_dns_empty",
            "dns_bootstrap_fakeip_loop",
            "dns_bootstrap_unreachable",
        ],
        ai_exposed: true,
    },
    FixSpec {
        id: "switch_to_doh",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::FullAuto,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 82,
        label_ru: "Переключить DNS на защищённый DoH",
        label_en: "Switch DNS to DoH",
        description_ru: "Переключает основной резолвер на DoH (Cloudflare + Google) и перезагружает ядро.",
        description_en: "Switches primary DNS resolver to DoH (Cloudflare + Google) and reloads core.",
        resolves_prefixes: &["dns_upstream_errors"],
        ai_exposed: true,
    },
    FixSpec {
        id: "fix_fakeip_cidr",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::FullAuto,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 84,
        label_ru: "Подобрать неконфликтный диапазон FakeIP",
        label_en: "Select non-overlapping FakeIP CIDR",
        description_ru: "Выбирает свободный диапазон RFC 2544 без пересечения с LAN/частными подсетями.",
        description_en: "Selects a conflict-free RFC 2544 CIDR without overlapping LAN/private subnets.",
        resolves_prefixes: &["dns_fakeip_subnet_collision"],
        ai_exposed: true,
    },
    FixSpec {
        id: "enable_fakeip_for_domain_sections",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 85,
        label_ru: "Включить FakeIP для доменных секций",
        label_en: "Enable FakeIP for domain sections",
        description_ru: "Снимает флаг disable_fakeip на активных секциях с доменными правилами.",
        description_en: "Clears disable_fakeip on active sections that use domain rules.",
        resolves_prefixes: &["disable_fakeip_with_domain_rules"],
        ai_exposed: true,
    },
    // 90 — Outbounds, WG, WARP, Subscriptions, Rulesets, QUIC
    FixSpec {
        id: "reset_outbound_pool",
        accepts_arg: true,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 1000,
        causal_priority: 90,
        label_ru: "Сбросить пул узла",
        label_en: "Reset outbound pool",
        description_ru: "Выполняет rebind/probe выбранного узла и закрывает зависшие сессии.",
        description_en: "Rebinds/probes the selected outbound and closes stalled sessions.",
        resolves_prefixes: &["outbound_err_", "outbound_wg_stale_"],
        ai_exposed: true,
    },
    FixSpec {
        id: "reselect_outbound_group",
        accepts_arg: true,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 20,
        settle_ms: 1000,
        causal_priority: 90,
        label_ru: "Выбрать живой узел в группе",
        label_en: "Reselect alive node in group",
        description_ru: "Замеряет задержку участников группы через Clash API и переключает на самый быстрый живой узел.",
        description_en: "Probes group members via Clash API and switches to the fastest alive node.",
        resolves_prefixes: &["outbound_pool_unselected_"],
        ai_exposed: true,
    },
    FixSpec {
        id: "reset_desync_cache",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 20,
        settle_ms: 500,
        causal_priority: 90,
        label_ru: "Сбросить кэш стратегий desync",
        label_en: "Reset desync strategy cache",
        description_ru: "Очищает обученный кэш адаптивных стратегий десинхронизации в ядре.",
        description_en: "Clears learned adaptive desync strategy cache inside the core.",
        resolves_prefixes: &[],
        ai_exposed: true,
    },
    FixSpec {
        id: "reset_desync_host",
        accepts_arg: true,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 15,
        settle_ms: 500,
        causal_priority: 90,
        label_ru: "Сбросить стратегию desync для хоста",
        label_en: "Reset desync state for host",
        description_ru: "Удаляет обученную стратегию и сбрасывает состояние QUIC для указанного хоста (action=relearn).",
        description_en: "Removes learned strategy and resets QUIC state for the specified host (action=relearn).",
        resolves_prefixes: &[],
        ai_exposed: true,
    },
    FixSpec {
        id: "stabilize_flapping_group",
        accepts_arg: true,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 91,
        label_ru: "Стабилизировать группу узлов",
        label_en: "Stabilize flapping group",
        description_ru: "Сбрасывает зависшие сессии группы и расширяет интервал/допуск urltest для подавления частых переключений.",
        description_en: "Closes stalled sessions and relaxes urltest interval/tolerance to stop flapping.",
        resolves_prefixes: &["outbound_group_flapping_"],
        ai_exposed: true,
    },
    FixSpec {
        id: "restore_primary_failover",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 1000,
        causal_priority: 92,
        label_ru: "Проверить и вернуть основной узел",
        label_en: "Probe and restore primary node",
        description_ru: "Проверяет основной узел в группах failover и возвращает трафик при успешной пробе.",
        description_en: "Probes primary nodes in failover groups and restores traffic when healthy.",
        resolves_prefixes: &["failover_on_backup"],
        ai_exposed: true,
    },
    FixSpec {
        id: "repair_warp_auto",
        accepts_arg: true,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::WarpAuto,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 60,
        settle_ms: 500,
        causal_priority: 93,
        label_ru: "Пересканировать пул WARP Auto",
        label_en: "Rescan WARP Auto pool",
        description_ru: "Сбрасывает паузу ошибок и запускает нативный WARP Scout для восстановления слотов.",
        description_en: "Clears error backoff and triggers native WARP Scout to repair pool slots.",
        resolves_prefixes: &["warp_auto_backoff_", "warp_auto_pool_"],
        ai_exposed: true,
    },
    FixSpec {
        id: "update_subscriptions",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1000,
        causal_priority: 94,
        label_ru: "Обновить подписки",
        label_en: "Update subscriptions",
        description_ru: "Загружает свежие списки узлов из настроенных подписок.",
        description_en: "Fetches fresh node lists from configured subscriptions.",
        resolves_prefixes: &["sub_empty_"],
        ai_exposed: true,
    },
    FixSpec {
        id: "restart_providers",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1000,
        causal_priority: 94,
        label_ru: "Перезапустить провайдеры узлов",
        label_en: "Restart outbound providers",
        description_ru: "Обновляет подписки провайдеров.",
        description_en: "Refreshes provider subscriptions.",
        resolves_prefixes: &["sub_empty_"],
        ai_exposed: false,
    },
    FixSpec {
        id: "update_rulesets",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 120,
        settle_ms: 1000,
        causal_priority: 95,
        label_ru: "Обновить списки маршрутизации (.trs)",
        label_en: "Update routing rule-sets (.trs)",
        description_ru: "Скачивает недостающие или повреждённые локальные файлы списков .trs.",
        description_en: "Downloads missing or corrupted local .trs rule-set files.",
        resolves_prefixes: &["ruleset_missing_or_corrupt"],
        ai_exposed: true,
    },
    FixSpec {
        id: "fix_quic_brutal_rate",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 96,
        label_ru: "Ограничить лимиты Hysteria2 Brutal",
        label_en: "Clamp Hysteria2 Brutal bandwidth",
        description_ru: "Снижает завышенные up_mbps/down_mbps (> 1000 Мбит/с) до безопасных значений канала.",
        description_en: "Clamps excessive up_mbps/down_mbps (> 1000 Mbps) to safe link defaults.",
        resolves_prefixes: &["quic_hysteria2_brutal_rate"],
        ai_exposed: true,
    },
    FixSpec {
        id: "fix_masque_mtu",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 96,
        label_ru: "Выровнять MTU для MASQUE",
        label_en: "Normalize MASQUE MTU",
        description_ru: "Устанавливает MTU узлов MASQUE в безопасный диапазон 1280..1360 байт.",
        description_en: "Sets MASQUE node MTU into the safe 1280..1360 byte range.",
        resolves_prefixes: &["quic_masque_mtu"],
        ai_exposed: true,
    },
    FixSpec {
        id: "fix_quic_urltest",
        accepts_arg: true,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 96,
        label_ru: "Смягчить параметры QUIC urltest",
        label_en: "Relax QUIC urltest thresholds",
        description_ru: "Увеличивает check_interval до >= 60 с и tolerance до >= 150 мс.",
        description_en: "Raises check_interval to >= 60s and tolerance to >= 150ms.",
        resolves_prefixes: &["quic_urltest_aggressive_"],
        ai_exposed: true,
    },
    FixSpec {
        id: "optimize_mtu",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 96,
        label_ru: "Оптимизировать MTU интерфейса (1400)",
        label_en: "Optimize interface MTU (1400)",
        description_ru: "Устанавливает tun_mtu = 1400 для снижения фрагментации пакетов.",
        description_en: "Sets tun_mtu = 1400 to reduce packet fragmentation.",
        resolves_prefixes: &[],
        ai_exposed: true,
    },
    FixSpec {
        id: "fix_route_guard_order",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 97,
        label_ru: "Исправить порядок секций маршрутизации",
        label_en: "Fix routing section order",
        description_ru: "Перемещает специфичные секции выше затеняющего общего правила (match_all).",
        description_en: "Moves specific sections above shadowing catch-all rules.",
        resolves_prefixes: &["route_guard_conflict"],
        ai_exposed: true,
    },
    FixSpec {
        id: "enable_default_desync",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 60,
        settle_ms: 1500,
        causal_priority: 98,
        label_ru: "Включить секции маршрутизации",
        label_en: "Enable routing sections",
        description_ru: "Включает настроенные секции маршрутизации и создаёт профиль десинхронизации при пустом списке источников.",
        description_en: "Enables configured sections and creates a default desync profile if no sources exist.",
        resolves_prefixes: &["no_active_sections"],
        ai_exposed: false,
    },
    // 100 — Resources, companions, watchdog, autostart, diagnostics
    FixSpec {
        id: "trim_core_memory",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 500,
        causal_priority: 100,
        label_ru: "Сжать буферы памяти ядра",
        label_en: "Trim core memory buffers",
        description_ru: "Освобождает кэши и неактивные буферы внутри tachyon-core.",
        description_en: "Frees caches and idle buffers inside tachyon-core.",
        resolves_prefixes: &[
            "low_memory",
            "core_memory_pressure",
            "fakeip_saturation",
            "nat_or_cap_pressure",
        ],
        ai_exposed: true,
    },
    FixSpec {
        id: "optimize_memory",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 500,
        causal_priority: 100,
        label_ru: "Оптимизировать RAM",
        label_en: "Optimize RAM memory",
        description_ru: "Сжимает память ядра и сбрасывает pagecache Linux.",
        description_en: "Trims core memory and drops Linux pagecache.",
        resolves_prefixes: &["low_memory", "core_memory_pressure"],
        ai_exposed: false,
    },
    FixSpec {
        id: "flush_conntrack",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 800,
        causal_priority: 101,
        label_ru: "Сбросить зависшие сессии и conntrack",
        label_en: "Flush stalled sessions & conntrack",
        description_ru: "Закрывает активные соединения ядра и очищает таблицу conntrack (если утилита установлена).",
        description_en: "Closes active core connections and flushes conntrack table (when available).",
        resolves_prefixes: &["fd_exhaustion"],
        ai_exposed: true,
    },
    FixSpec {
        id: "restart_stream_service",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::Stream,
        writes_flash: false,
        auto_heal: AutoHealLevel::SafeAuto,
        batch_safe: true,
        cooldown_secs: 30,
        settle_ms: 1000,
        causal_priority: 102,
        label_ru: "Перезапустить tachyon-stream",
        label_en: "Restart tachyon-stream",
        description_ru: "Перезапускает встроенный стример и проверяет локальную пробу /echo.",
        description_en: "Restarts built-in streamer and checks local /echo probe.",
        resolves_prefixes: &["stream_service_down"],
        ai_exposed: true,
    },
    FixSpec {
        id: "start_watchdog",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 30,
        settle_ms: 300,
        causal_priority: 105,
        label_ru: "Включить Watchdog",
        label_en: "Enable Watchdog",
        description_ru: "Включает автономное наблюдение и самовосстановление.",
        description_en: "Enables autonomous monitoring and self-healing.",
        resolves_prefixes: &["watchdog_disabled"],
        ai_exposed: true,
    },
    FixSpec {
        id: "enable_autostart",
        accepts_arg: false,
        risk_tier: RiskTier::ConfigChange,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: true,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 30,
        settle_ms: 300,
        causal_priority: 105,
        label_ru: "Включить автозапуск службы Tachyon",
        label_en: "Enable Tachyon autostart",
        description_ru: "Включает автозапуск init-скрипта Tachyon при загрузке роутера.",
        description_en: "Enables Tachyon init script autostart on router boot.",
        resolves_prefixes: &["autostart_disabled"],
        ai_exposed: true,
    },
    FixSpec {
        id: "capture_blackbox",
        accepts_arg: false,
        risk_tier: RiskTier::Safe,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 15,
        settle_ms: 100,
        causal_priority: 110,
        label_ru: "Снять дамп Blackbox",
        label_en: "Capture Blackbox snapshot",
        description_ru: "Сохраняет диагностический снимок состояния в RAM tmpfs.",
        description_en: "Saves a diagnostic snapshot into RAM tmpfs.",
        resolves_prefixes: &[],
        ai_exposed: true,
    },
    // Emergency actions (never run inside batch repair)
    FixSpec {
        id: "restore_native_internet",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 10,
        settle_ms: 1000,
        causal_priority: 120,
        label_ru: "Восстановить прямой интернет (остановить Tachyon)",
        label_en: "Restore Native Internet (Stop Tachyon)",
        description_ru: "Останавливает ядро, снимает правила перехвата и восстанавливает прямой доступ через провайдера.",
        description_en: "Stops core, removes interception rules, and restores direct ISP access.",
        resolves_prefixes: &[],
        ai_exposed: false,
    },
    FixSpec {
        id: "enable_safe_bypass",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 10,
        settle_ms: 1000,
        causal_priority: 120,
        label_ru: "Включить прямой обход (Safe Bypass)",
        label_en: "Enable Direct WAN Bypass",
        description_ru: "Отключает перехват трафика и восстанавливает прямой доступ в интернет.",
        description_en: "Disables traffic interception and restores direct internet access.",
        resolves_prefixes: &[],
        ai_exposed: false,
    },
    FixSpec {
        id: "flush_nftables",
        accepts_arg: false,
        risk_tier: RiskTier::Disruptive,
        platform: PlatformScope::All,
        edition: EditionScope::All,
        writes_flash: false,
        auto_heal: AutoHealLevel::Never,
        batch_safe: false,
        cooldown_secs: 10,
        settle_ms: 1000,
        causal_priority: 120,
        label_ru: "Сбросить правила перехвата",
        label_en: "Flush interception rules",
        description_ru: "Останавливает ядро и восстанавливает штатный сетевой стек.",
        description_en: "Stops the core and restores native network stack.",
        resolves_prefixes: &[],
        ai_exposed: false,
    },
];

pub fn lookup_fix(fix_id: &str) -> Option<(&'static FixSpec, Option<&str>)> {
    let trimmed = fix_id.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (base, arg) = match trimmed.split_once(':') {
        Some((head, tail)) => (head.trim(), Some(tail.trim())),
        None => (trimmed, None),
    };
    let spec = FIX_CATALOG.iter().find(|s| s.id == base)?;
    if let Some(a) = arg
        && (!spec.accepts_arg || a.is_empty())
    {
        return None;
    }
    Some((spec, arg))
}

pub fn is_known_fix(fix_id: &str) -> bool {
    let trimmed = fix_id.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.contains(',') {
        let mut any = false;
        for part in trimmed.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            any = true;
            if lookup_fix(part).is_none() {
                return false;
            }
        }
        return any;
    }
    lookup_fix(trimmed).is_some()
}

pub fn risk_tier_single(fix_id: &str) -> RiskTier {
    lookup_fix(fix_id)
        .map(|(s, _)| s.risk_tier)
        .unwrap_or(RiskTier::Advisory)
}

pub fn risk_tier_str(fix_id: &str) -> &'static str {
    let trimmed = fix_id.trim();
    if trimmed.is_empty() {
        return RiskTier::Advisory.as_str();
    }
    if !trimmed.contains(',') {
        return risk_tier_single(trimmed).as_str();
    }
    let mut tier = RiskTier::Safe;
    for part in trimmed.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        match risk_tier_single(part) {
            RiskTier::ConfigChange => return RiskTier::ConfigChange.as_str(),
            RiskTier::Advisory => return RiskTier::Advisory.as_str(),
            RiskTier::Disruptive => tier = RiskTier::Disruptive,
            RiskTier::Safe => {}
        }
    }
    tier.as_str()
}

pub fn settle_ms_of(fix_id: &str) -> u64 {
    if fix_id.contains(',') {
        return fix_id
            .split(',')
            .filter_map(|p| lookup_fix(p).map(|(s, _)| s.settle_ms))
            .max()
            .unwrap_or(0);
    }
    lookup_fix(fix_id).map(|(s, _)| s.settle_ms).unwrap_or(0)
}

pub fn cooldown_secs_of(fix_id: &str) -> i64 {
    if fix_id.contains(',') {
        return fix_id
            .split(',')
            .filter_map(|p| lookup_fix(p).map(|(s, _)| s.cooldown_secs))
            .max()
            .unwrap_or(30);
    }
    lookup_fix(fix_id)
        .map(|(s, _)| s.cooldown_secs)
        .unwrap_or(30)
}

#[allow(dead_code)]
pub fn writes_flash(fix_id: &str) -> bool {
    fix_id
        .split(',')
        .any(|p| lookup_fix(p).is_some_and(|(s, _)| s.writes_flash))
}

pub fn is_applicable_for_platform(spec: &FixSpec, is_entware: bool, is_keenetic: bool) -> bool {
    match spec.platform {
        PlatformScope::All => true,
        PlatformScope::OpenWrtOnly => !is_entware,
        PlatformScope::EntwareOnly => is_entware,
        PlatformScope::KeeneticOnly => is_keenetic,
    }
}

pub fn is_applicable_for_edition(spec: &FixSpec) -> bool {
    match spec.edition {
        EditionScope::All => true,
        EditionScope::FullOnly => cfg!(feature = "monitoring-full"),
        EditionScope::WarpAuto => cfg!(feature = "warp-auto"),
        EditionScope::Stream => cfg!(feature = "stream"),
        EditionScope::ServerInbounds => crate::store::HAS_SERVER_INBOUNDS,
    }
}

pub fn format_fix_label(fix_id: &str, en: bool) -> String {
    let trimmed = fix_id.trim();
    if let Some((spec, arg_opt)) = lookup_fix(trimmed) {
        let base = if en { spec.label_en } else { spec.label_ru };
        if let Some(arg) = arg_opt {
            return if en {
                format!("{base} \"{arg}\"")
            } else {
                format!("{base} «{arg}»")
            };
        }
        return base.to_string();
    }
    trimmed.to_string()
}

pub fn catalog_json_for_current_host(en: bool) -> Vec<Value> {
    let is_entware = crate::platform::is_entware();
    let is_keenetic = crate::platform::is_keenetic();
    FIX_CATALOG
        .iter()
        .map(|s| {
            let applicable = is_applicable_for_platform(s, is_entware, is_keenetic)
                && is_applicable_for_edition(s);
            json!({
                "id": s.id,
                "accepts_arg": s.accepts_arg,
                "risk_tier": s.risk_tier.as_str(),
                "writes_flash": s.writes_flash,
                "auto_heal": s.auto_heal,
                "cooldown_secs": s.cooldown_secs,
                "causal_priority": s.causal_priority,
                "applicable": applicable,
                "label": if en { s.label_en } else { s.label_ru },
                "description": if en { s.description_en } else { s.description_ru },
            })
        })
        .collect()
}

#[cfg(test)]
pub fn ai_doctor_allowed_fix_ids(is_entware: bool) -> String {
    let is_keenetic = is_entware && crate::platform::is_keenetic();
    let mut ids = Vec::new();
    for s in FIX_CATALOG {
        if !s.ai_exposed
            || !is_applicable_for_platform(s, is_entware, is_keenetic)
            || !is_applicable_for_edition(s)
        {
            continue;
        }
        ids.push(s.id.to_string());
        if s.accepts_arg {
            ids.push(format!("{}:<arg>", s.id));
        }
    }
    ids.join(", ")
}

#[cfg_attr(not(feature = "ai-doctor"), allow(dead_code))]
pub fn ai_doctor_allowed_fixes_catalog(is_entware: bool, en: bool) -> String {
    let is_keenetic = is_entware && crate::platform::is_keenetic();
    let mut lines = Vec::new();
    for s in FIX_CATALOG {
        if !s.ai_exposed
            || !is_applicable_for_platform(s, is_entware, is_keenetic)
            || !is_applicable_for_edition(s)
        {
            continue;
        }
        let arg = if s.accepts_arg { ":<arg>" } else { "-" };
        let desc = if en {
            s.description_en
        } else {
            s.description_ru
        };
        lines.push(format!(
            "{} | {} | {} | {}",
            s.id,
            s.risk_tier.as_str(),
            desc,
            arg
        ));
    }
    lines.join("\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoctorPlanMode {
    SafeOnly,
    AllApproved,
    Selected(Vec<String>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkippedFixInfo {
    pub fix_id: String,
    pub label: String,
    pub risk_tier: String,
    pub finding_id: String,
    pub finding_title: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdvisoryInfo {
    pub finding_id: String,
    pub severity: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorPlanResult {
    #[serde(default)]
    pub ok: bool,
    pub fixed: Vec<VerifiedFixResult>,
    pub failed: Vec<VerifiedFixResult>,
    pub skipped_needs_confirmation: Vec<SkippedFixInfo>,
    pub advisory_only: Vec<AdvisoryInfo>,
    pub final_report: DoctorReport,
}

#[derive(Debug, Clone)]
pub struct PlannedFixCandidate {
    pub fix_id: String,
    pub label: String,
    pub finding_id: String,
    pub finding_title: String,
    pub severity: String,
    pub detail: String,
    pub risk_tier: RiskTier,
    pub batch_safe: bool,
    pub causal_priority: u8,
}

pub fn collect_plan_candidates(report: &DoctorReport) -> Vec<PlannedFixCandidate> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for f in &report.findings {
        if f.suppressed_by.is_some() {
            continue;
        }
        let fid = f.quick_fix_id.trim();
        if fid.is_empty() {
            out.push(PlannedFixCandidate {
                fix_id: String::new(),
                label: String::new(),
                finding_id: f.id.clone(),
                finding_title: f.title.clone(),
                severity: f.severity.clone(),
                detail: f.detail.clone(),
                risk_tier: RiskTier::Advisory,
                batch_safe: false,
                causal_priority: 250,
            });
            continue;
        }
        if !seen.insert(fid.to_string()) {
            continue;
        }
        let Some((spec, _)) = lookup_fix(fid) else {
            out.push(PlannedFixCandidate {
                fix_id: fid.to_string(),
                label: f.quick_fix_label.clone(),
                finding_id: f.id.clone(),
                finding_title: f.title.clone(),
                severity: f.severity.clone(),
                detail: f.detail.clone(),
                risk_tier: RiskTier::Advisory,
                batch_safe: false,
                causal_priority: 240,
            });
            continue;
        };
        out.push(PlannedFixCandidate {
            fix_id: fid.to_string(),
            label: if f.quick_fix_label.trim().is_empty() {
                format_fix_label(fid, false)
            } else {
                f.quick_fix_label.clone()
            },
            finding_id: f.id.clone(),
            finding_title: f.title.clone(),
            severity: f.severity.clone(),
            detail: f.detail.clone(),
            risk_tier: spec.risk_tier,
            batch_safe: spec.batch_safe,
            causal_priority: spec.causal_priority,
        });
    }
    out.sort_by_key(|c| (c.causal_priority, c.fix_id.clone()));
    out
}

#[inline(never)]
fn run_doctor_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = DoctorReport> + Send + 'a>> {
    Box::pin(diagnostics::run_local_doctor_with_core(state, core))
}

#[inline(never)]
fn run_verified_fix_with_before_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
    trigger: &'a str,
    before_report: Option<Box<DoctorReport>>,
) -> std::pin::Pin<
    Box<
        dyn std::future::Future<Output = anyhow::Result<diagnostics::VerifiedFixOutcome>>
            + Send
            + 'a,
    >,
> {
    Box::pin(diagnostics::apply_quick_fix_verified_with_before(
        state,
        core,
        fix_id,
        false,
        true,
        trigger,
        before_report,
    ))
}

pub async fn apply_doctor_plan(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    mode: DoctorPlanMode,
    trigger: &str,
) -> DoctorPlanResult {
    let mut current_report = Box::new(run_doctor_boxed(state, core).await);
    let mut fixed = Vec::new();
    let mut failed = Vec::new();
    let mut skipped_needs_confirmation = Vec::new();
    let mut advisory_only = Vec::new();
    let mut attempted = HashSet::new();
    let is_entware = crate::platform::is_entware();
    let is_keenetic = crate::platform::is_keenetic();

    let selected_set: Option<HashSet<String>> = match &mode {
        DoctorPlanMode::Selected(list) => Some(
            list.iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
        ),
        _ => None,
    };

    for _round in 0..12 {
        let candidates = collect_plan_candidates(&current_report);
        let mut next_to_run: Option<PlannedFixCandidate> = None;

        for cand in candidates {
            if cand.fix_id.is_empty() || cand.risk_tier == RiskTier::Advisory {
                if !advisory_only
                    .iter()
                    .any(|a: &AdvisoryInfo| a.finding_id == cand.finding_id)
                {
                    advisory_only.push(AdvisoryInfo {
                        finding_id: cand.finding_id,
                        severity: cand.severity,
                        title: cand.finding_title,
                        detail: cand.detail,
                    });
                }
                continue;
            }
            if attempted.contains(&cand.fix_id) {
                continue;
            }
            if let Some(ref sel) = selected_set
                && !sel.contains(&cand.fix_id)
            {
                continue;
            }
            if let Some((spec, _)) = lookup_fix(&cand.fix_id)
                && (!is_applicable_for_platform(spec, is_entware, is_keenetic)
                    || !is_applicable_for_edition(spec))
            {
                continue;
            }
            match mode {
                DoctorPlanMode::SafeOnly => {
                    if cand.risk_tier == RiskTier::ConfigChange {
                        if !skipped_needs_confirmation
                            .iter()
                            .any(|s: &SkippedFixInfo| s.fix_id == cand.fix_id)
                        {
                            skipped_needs_confirmation.push(SkippedFixInfo {
                                fix_id: cand.fix_id,
                                label: cand.label,
                                risk_tier: cand.risk_tier.as_str().to_string(),
                                finding_id: cand.finding_id,
                                finding_title: cand.finding_title,
                                reason: "Требуется подтверждение изменения конфигурации"
                                    .to_string(),
                            });
                        }
                        continue;
                    }
                    if !cand.batch_safe {
                        continue;
                    }
                }
                DoctorPlanMode::AllApproved => {
                    if !cand.batch_safe && cand.risk_tier != RiskTier::ConfigChange {
                        continue;
                    }
                }
                DoctorPlanMode::Selected(_) => {}
            }
            next_to_run = Some(cand);
            break;
        }

        let Some(cand) = next_to_run else {
            break;
        };
        attempted.insert(cand.fix_id.clone());

        let before_healthy = current_report.healthy;
        let before_findings = current_report
            .findings
            .iter()
            .filter(|f| f.suppressed_by.is_none())
            .count();
        let outcome = run_verified_fix_with_before_boxed(
            state,
            core,
            &cand.fix_id,
            trigger,
            Some(current_report),
        )
        .await;
        match outcome {
            Ok((res, after_opt)) => {
                if res.ok {
                    fixed.push(res);
                } else {
                    failed.push(res);
                }
                current_report = match after_opt {
                    Some(after) => after,
                    None => Box::new(run_doctor_boxed(state, core).await),
                };
            }
            Err(err) => {
                failed.push(VerifiedFixResult {
                    ok: false,
                    fix_id: cand.fix_id.clone(),
                    risk_tier: cand.risk_tier.as_str().to_string(),
                    dry_run: false,
                    message: format!("{err:#}"),
                    before_healthy,
                    after_healthy: before_healthy,
                    before_findings,
                    after_findings: before_findings,
                    rolled_back: false,
                    cooldown_blocked: false,
                    duration_ms: 0,
                    target_resolved: false,
                    cooldown_remaining_secs: 0,
                    new_critical_findings: 0,
                    label: cand.label.clone(),
                    trigger: trigger.to_string(),
                    status: "failed".to_string(),
                    preview: None,
                });
                current_report = Box::new(run_doctor_boxed(state, core).await);
            }
        }
    }

    let final_report = *current_report;
    let ok = compute_plan_ok(
        &mode,
        &fixed,
        &failed,
        &skipped_needs_confirmation,
        &advisory_only,
    );
    DoctorPlanResult {
        ok,
        fixed,
        failed,
        skipped_needs_confirmation,
        advisory_only,
        final_report,
    }
}

pub(crate) fn compute_plan_ok(
    mode: &DoctorPlanMode,
    fixed: &[VerifiedFixResult],
    failed: &[VerifiedFixResult],
    skipped_needs_confirmation: &[SkippedFixInfo],
    advisory_only: &[AdvisoryInfo],
) -> bool {
    match mode {
        DoctorPlanMode::Selected(_) => failed.is_empty() && !fixed.is_empty(),
        _ => {
            failed.is_empty()
                && (!fixed.is_empty()
                    || (skipped_needs_confirmation.is_empty() && advisory_only.is_empty()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::DoctorFinding;

    #[test]
    fn catalog_ids_are_unique_and_non_empty() {
        let mut seen = HashSet::new();
        for spec in FIX_CATALOG {
            assert!(!spec.id.is_empty(), "empty fix id in FIX_CATALOG");
            assert!(
                seen.insert(spec.id),
                "duplicate fix id '{}' in FIX_CATALOG",
                spec.id
            );
            assert!(
                !spec.label_ru.is_empty(),
                "missing label_ru for {}",
                spec.id
            );
            assert!(
                !spec.label_en.is_empty(),
                "missing label_en for {}",
                spec.id
            );
            assert!(
                spec.id != "restart_zapret",
                "legacy restart_zapret must be removed"
            );
        }
    }

    #[test]
    fn parameterized_lookup_and_label_formatting() {
        assert!(is_known_fix("reset_outbound_pool:node-1"));
        assert!(!is_known_fix("reset_outbound_pool:"));
        assert!(!is_known_fix("restart_core:extra"));
        assert!(is_known_fix("trim_core_memory,flush_core_dns"));
        assert!(!is_known_fix("trim_core_memory,nonexistent_fix"));
        assert_eq!(
            risk_tier_str("trim_core_memory,fix_bootstrap_dns"),
            "config_change"
        );
        assert_eq!(risk_tier_str("trim_core_memory,restart_core"), "disruptive");
        assert!(format_fix_label("reset_outbound_pool:de-01", false).contains("de-01"));
        assert!(format_fix_label("reset_outbound_pool:de-01", true).contains("de-01"));
    }

    #[test]
    fn platform_filtering_excludes_openwrt_only_on_entware() {
        let dnsmasq = lookup_fix("fix_dnsmasq").unwrap().0;
        let opkg = lookup_fix("install_entware_netfilter_pkgs").unwrap().0;
        assert!(is_applicable_for_platform(dnsmasq, false, false));
        assert!(!is_applicable_for_platform(dnsmasq, true, true));
        assert!(is_applicable_for_platform(opkg, true, true));
        assert!(!is_applicable_for_platform(opkg, false, false));
        assert!(!ai_doctor_allowed_fix_ids(true).contains("fix_dnsmasq"));
        assert!(ai_doctor_allowed_fix_ids(false).contains("fix_dnsmasq"));
    }

    #[test]
    fn collect_plan_candidates_orders_causally_and_skips_suppressed() {
        let rep = DoctorReport {
            findings: vec![
                DoctorFinding {
                    id: "fd_exhaustion".into(),
                    severity: "critical".into(),
                    subsystem: "resources".into(),
                    title: "FD".into(),
                    quick_fix_id: "flush_conntrack".into(),
                    ..Default::default()
                },
                DoctorFinding {
                    id: "dns_unhealthy".into(),
                    severity: "critical".into(),
                    subsystem: "dns".into(),
                    title: "DNS".into(),
                    quick_fix_id: "flush_core_dns".into(),
                    suppressed_by: Some("core_stopped".into()),
                    ..Default::default()
                },
                DoctorFinding {
                    id: "clock_skew".into(),
                    severity: "critical".into(),
                    subsystem: "time".into(),
                    title: "Clock".into(),
                    quick_fix_id: "fix_system_time".into(),
                    ..Default::default()
                },
                DoctorFinding {
                    id: "entware_non_posix_storage".into(),
                    severity: "critical".into(),
                    subsystem: "resources".into(),
                    title: "FAT32".into(),
                    quick_fix_id: String::new(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let cands = collect_plan_candidates(&rep);
        assert_eq!(cands.len(), 3);
        assert_eq!(cands[0].fix_id, "fix_system_time");
        assert_eq!(cands[1].fix_id, "flush_conntrack");
        assert_eq!(cands[2].risk_tier, RiskTier::Advisory);
    }

    #[test]
    fn compute_plan_ok_ignores_unrelated_advisory_in_selected_mode() {
        let fixed_one = vec![VerifiedFixResult {
            ok: true,
            fix_id: "trim_core_memory".into(),
            status: "resolved".into(),
            ..Default::default()
        }];
        let advisory = vec![AdvisoryInfo {
            finding_id: "entware_non_posix_storage".into(),
            severity: "warning".into(),
            title: "FAT32".into(),
            detail: String::new(),
        }];
        let selected = DoctorPlanMode::Selected(vec!["trim_core_memory".into()]);
        assert!(compute_plan_ok(&selected, &fixed_one, &[], &[], &advisory));
        assert!(!compute_plan_ok(&selected, &[], &[], &[], &advisory));
        assert!(!compute_plan_ok(
            &DoctorPlanMode::SafeOnly,
            &[],
            &[],
            &[],
            &advisory
        ));
        assert!(compute_plan_ok(
            &DoctorPlanMode::SafeOnly,
            &[],
            &[],
            &[],
            &[]
        ));
    }

    #[test]
    fn phase2_catalog_entries_and_applicable_flag() {
        assert!(!is_known_fix("fix_uci_config"));
        for id in [
            "reselect_outbound_group:sel-Main",
            "reset_desync_cache",
            "reset_desync_host:example.org",
        ] {
            assert!(is_known_fix(id), "expected {id} to be registered");
            let (spec, _) = lookup_fix(id).unwrap();
            assert_eq!(spec.risk_tier, RiskTier::Safe);
            assert!(spec.ai_exposed);
            assert!(!spec.writes_flash);
        }
        assert!(!is_known_fix("reselect_outbound_group:"));
        assert!(!is_known_fix("reset_desync_host:"));
        let items = catalog_json_for_current_host(true);
        assert!(!items.is_empty());
        assert!(
            items
                .iter()
                .all(|v| v.get("applicable").and_then(Value::as_bool).is_some())
        );
        assert!(!items.iter().any(|v| v["id"] == "fix_uci_config"));
    }

    #[test]
    fn typed_config_patch_validation_and_desync_whitelist() {
        let mut store = crate::store::RouterStoreData::default();
        store.sections.push(crate::store::RoutingSection {
            id: "sec_yt".to_string(),
            label: "YouTube".to_string(),
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_backup".to_string(),
            label: "Backup".to_string(),
            ..Default::default()
        });
        store.balancers.push(crate::store::BalancerConfig {
            id: "bal_main".to_string(),
            name: "Main".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_desync".to_string(),
            name: "Desync".to_string(),
            source_type: "desync".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_vless".to_string(),
            name: "VLESS".to_string(),
            source_type: "proxy_links".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_dns".to_string(),
            name: "DNS".to_string(),
            source_type: "dns".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_hosts".to_string(),
            name: "Hosts".to_string(),
            source_type: "hosts".to_string(),
            ..Default::default()
        });
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "src_zapret".to_string(),
            name: "Zapret".to_string(),
            source_type: "zapret2".to_string(),
            ..Default::default()
        });

        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetSectionFallback {
                    section_id: "sec_yt".into(),
                    fallback_outbound: "sec_backup".into(),
                }
            )
            .is_ok()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetSectionFallback {
                    section_id: "sec_yt".into(),
                    fallback_outbound: "sec_yt".into(),
                }
            )
            .is_err()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetSectionOutbound {
                    section_id: "sec_yt".into(),
                    outbound_tag: "bal_main".into(),
                }
            )
            .is_ok()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetSectionOutbound {
                    section_id: "sec_yt".into(),
                    outbound_tag: "ghost_outbound".into(),
                }
            )
            .is_err()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetDnsServers {
                    dns_type: Some("doh".into()),
                    servers: vec!["https://1.1.1.1/dns-query".into()],
                }
            )
            .is_ok()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetDnsServers {
                    dns_type: Some("bogus".into()),
                    servers: vec!["https://1.1.1.1/dns-query".into()],
                }
            )
            .is_err()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetBootstrapDns {
                    servers: vec!["77.88.8.8".into(), "1.1.1.1".into()],
                }
            )
            .is_ok()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetBootstrapDns {
                    servers: vec!["dns.google".into()],
                }
            )
            .is_err()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetDesyncOption {
                    source_id: "src_desync".into(),
                    key: "desync_ttl".into(),
                    value: "4".into(),
                }
            )
            .is_ok()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetDesyncOption {
                    source_id: "src_desync".into(),
                    key: "desync_opts".into(),
                    value: "--evil".into(),
                }
            )
            .is_err()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetDesyncOption {
                    source_id: "src_desync".into(),
                    key: "desync_ttl".into(),
                    value: "255".into(),
                }
            )
            .is_err()
        );
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetDesyncOption {
                    source_id: "src_vless".into(),
                    key: "desync_ttl".into(),
                    value: "4".into(),
                }
            )
            .is_err()
        );
        for bad_src in ["src_dns", "src_hosts"] {
            assert!(
                validate_typed_patch(
                    &store,
                    &TypedConfigPatch::SetSectionOutbound {
                        section_id: "sec_yt".into(),
                        outbound_tag: bad_src.into(),
                    }
                )
                .is_err(),
                "expected non-routable source '{bad_src}' to be rejected"
            );
        }
        let mut zap_store = store.clone();
        apply_typed_patch_to_store(
            &mut zap_store,
            &TypedConfigPatch::SetSectionOutbound {
                section_id: "sec_yt".into(),
                outbound_tag: "src_zapret".into(),
            },
        )
        .unwrap();
        assert_eq!(zap_store.sections[0].connection_type, "desync");
        assert!(
            validate_typed_patch(
                &store,
                &TypedConfigPatch::SetDnsServers {
                    dns_type: Some("h3".into()),
                    servers: vec!["h3://1.1.1.1/dns-query".into()],
                }
            )
            .is_ok()
        );
        for bad_dns in [
            "https://user@1.1.1.1/dns-query",
            "https://1.1.1.1/dns-query;id",
            "https://1.1.1.1/<script>",
            "https://1.1.1.1/{foo}",
            "https://1.1.1.1/\"quote\"",
        ] {
            assert!(
                validate_typed_patch(
                    &store,
                    &TypedConfigPatch::SetDnsServers {
                        dns_type: Some("doh".into()),
                        servers: vec![bad_dns.into()],
                    }
                )
                .is_err(),
                "expected unsafe dns entry '{bad_dns}' to be rejected"
            );
        }
        let mut h3_store = store.clone();
        apply_typed_patch_to_store(
            &mut h3_store,
            &TypedConfigPatch::SetDnsServers {
                dns_type: Some("h3".into()),
                servers: vec!["h3://1.1.1.1/dns-query".into()],
            },
        )
        .unwrap();
        assert_eq!(h3_store.settings.dns_type, "h3");
    }

    #[test]
    fn typed_config_patch_dry_run_apply_and_rollback() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let dir = std::env::temp_dir().join(format!("tachyon-patch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cfg_file = dir.join("core-cfg.json");
        std::fs::write(
            &cfg_file,
            json!({
                "experimental": {
                    "clash_api": { "external_controller": addr.to_string(), "secret": "" }
                }
            })
            .to_string(),
        )
        .unwrap();
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let seen_put = Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
        let seen_put_c = Arc::clone(&seen_put);
        let fail_configs = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let fail_configs_c = Arc::clone(&fail_configs);

        let srv = tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let seen_put_conn = Arc::clone(&seen_put_c);
                let fail_cfg_conn = Arc::clone(&fail_configs_c);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let mut header_end = None;
                    let mut content_len = 0usize;
                    while let Ok(n) = s.read(&mut tmp).await {
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if header_end.is_none()
                            && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                        {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':')
                                    && k.trim().eq_ignore_ascii_case("content-length")
                                {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                        if let Some(he) = header_end
                            && buf.len() >= he + content_len
                        {
                            break;
                        }
                    }
                    let req = String::from_utf8_lossy(&buf).to_string();
                    let first = req.lines().next().unwrap_or("");
                    let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
                    if first.starts_with("PUT /proxies/") {
                        seen_put_conn
                            .lock()
                            .unwrap()
                            .push((first.to_string(), body.to_string()));
                    }
                    let (status_line, resp) = if first.starts_with("GET /proxies/") {
                        ("HTTP/1.1 200 OK", br#"{"now":"node-prev-0"}"#.as_slice())
                    } else if first.starts_with("PUT /configs")
                        && fail_cfg_conn.load(std::sync::atomic::Ordering::SeqCst)
                    {
                        (
                            "HTTP/1.1 500 Internal Server Error",
                            br#"{"ok":false}"#.as_slice(),
                        )
                    } else {
                        ("HTTP/1.1 200 OK", br#"{"ok":true}"#.as_slice())
                    };
                    let hdr = format!(
                        "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        resp.len()
                    );
                    let _ = s.write_all(hdr.as_bytes()).await;
                    let _ = s.write_all(resp).await;
                    let _ = s.shutdown().await;
                });
            }
        });

        {
            let mut d = state.data.write().await;
            d.settings.core_config_path = cfg_file.to_string_lossy().into_owned();
            d.settings.clash_api_addr = addr.to_string();
            d.settings.clash_api_secret.clear();
            d.sections.push(crate::store::RoutingSection {
                id: "sec_yt".to_string(),
                label: "YouTube".to_string(),
                disable_fakeip: false,
                ..Default::default()
            });
            d.balancers.push(crate::store::BalancerConfig {
                id: "bal_main".to_string(),
                name: "Main".to_string(),
                ..Default::default()
            });
        }
        let core = CoreManager::new(Arc::clone(&state));

        // 1. Dry-run returns structured diff without mutating store
        let fakeip_patch = TypedConfigPatch::SetSectionFakeip {
            section_id: "sec_yt".into(),
            disable_fakeip: true,
        };
        let dry = apply_typed_config_patch_verified(&state, &core, &fakeip_patch, true, "test")
            .await
            .unwrap();
        assert!(dry.ok);
        assert!(dry.dry_run);
        let preview = dry.preview.expect("dry_run must include preview");
        assert!(preview.writes_flash);
        assert!(
            preview
                .changes
                .iter()
                .any(|c| c.path == "sections[sec_yt].disable_fakeip" && c.after == "true")
        );
        assert!(
            !state
                .data
                .read()
                .await
                .sections
                .iter()
                .find(|s| s.id == "sec_yt")
                .unwrap()
                .disable_fakeip
        );

        // 2. Real apply on SelectBalancerNode calls PUT /proxies/bal_main
        let sel_patch = TypedConfigPatch::SelectBalancerNode {
            balancer_id: "bal_main".into(),
            node_tag: "node-eu-1".into(),
        };
        let sel_res = apply_typed_config_patch_verified(&state, &core, &sel_patch, false, "test")
            .await
            .unwrap();
        assert!(sel_res.ok, "select balancer failed: {}", sel_res.message);
        assert_eq!(sel_res.status, "resolved");
        {
            let puts = seen_put.lock().unwrap();
            assert_eq!(puts.len(), 1);
            assert!(puts[0].0.contains("bal_main"));
            assert!(puts[0].1.contains("node-eu-1"));
        }

        // 3. Real apply on store patch succeeds when core reload returns 200
        let applied =
            apply_typed_config_patch_verified(&state, &core, &fakeip_patch, false, "test")
                .await
                .unwrap();
        assert!(applied.ok, "expected apply ok, got: {}", applied.message);
        assert_eq!(applied.status, "resolved");
        assert!(
            state
                .data
                .read()
                .await
                .sections
                .iter()
                .find(|s| s.id == "sec_yt")
                .unwrap()
                .disable_fakeip
        );

        // 4. Store patch when core reload fails must roll back cleanly
        fail_configs.store(true, std::sync::atomic::Ordering::SeqCst);
        let revert_patch = TypedConfigPatch::SetSectionFakeip {
            section_id: "sec_yt".into(),
            disable_fakeip: false,
        };
        let failed = apply_typed_config_patch_verified(&state, &core, &revert_patch, false, "test")
            .await
            .unwrap();
        assert!(!failed.ok);
        assert!(failed.rolled_back);
        assert_eq!(failed.status, "rolled_back");
        assert!(
            state
                .data
                .read()
                .await
                .sections
                .iter()
                .find(|s| s.id == "sec_yt")
                .unwrap()
                .disable_fakeip
        );

        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
                });
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[tokio::test]
    async fn execute_remediation_plan_supports_fix_outside_findings_and_typed_patch() {
        let dir = std::env::temp_dir().join(format!("tachyon-exec-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        {
            let mut d = state.data.write().await;
            d.sections.push(crate::store::RoutingSection {
                id: "sec_media".to_string(),
                label: "Media".to_string(),
                ..Default::default()
            });
        }
        let core = CoreManager::new(Arc::clone(&state));

        // Without confirm_high_risk, config_change/disruptive/patch are skipped
        let blocked = crate::api::dispatch_test_execute_remediation_plan(
            &state,
            &core,
            &json!({
                "dry_run": false,
                "confirm_high_risk": false,
                "steps": [
                    { "fix_id": "switch_to_doh" },
                    { "patch": { "op": "set_section_fakeip", "section_id": "sec_media", "disable_fakeip": true } }
                ]
            }),
        )
        .await;
        assert_eq!(blocked["ok"], false);
        assert_eq!(blocked["skipped"].as_array().unwrap().len(), 2);

        // Dry-run works for both fix_id outside DoctorReport.findings and TypedConfigPatch
        let preview = crate::api::dispatch_test_execute_remediation_plan(
            &state,
            &core,
            &json!({
                "dry_run": true,
                "confirm_high_risk": false,
                "steps": [
                    { "fix_id": "capture_blackbox" },
                    { "patch": { "op": "set_section_fakeip", "section_id": "sec_media", "disable_fakeip": true } }
                ]
            }),
        )
        .await;
        assert_eq!(preview["ok"], true);
        assert_eq!(preview["dry_run"], true);
        assert_eq!(preview["results"].as_array().unwrap().len(), 2);
        assert!(preview["results"][1]["preview"]["changes"].is_array());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
