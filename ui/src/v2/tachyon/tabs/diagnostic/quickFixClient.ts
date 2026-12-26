// @ts-nocheck
/* eslint-disable */
import { showToast } from '../../../helpers/showToast';
import { tr } from '../../helpers/i18n';
import { TachyonShellMethods } from '../../methods';

export interface ParsedQuickFixResult {
  ok: boolean;
  fixId: string;
  label: string;
  message: string;
  riskTier: string;
  rolledBack: boolean;
  cooldownBlocked: boolean;
  cooldownRemainingSecs: number;
  targetResolved: boolean;
  beforeFindings: number;
  afterFindings: number;
  durationMs: number;
}

export interface ExecuteQuickFixOptions {
  label?: string;
  riskTier?: string;
  force?: boolean;
  dryRun?: boolean;
  async?: boolean;
  skipConfirm?: boolean;
  silentToast?: boolean;
}

export const QUICK_FIX_LABELS: Record<string, string> = {
  doctor_fix: _('Auto-repair config & IPv6 rules (doctor --fix)'),
  start_core: _('Start core service'),
  restart_core: _('Restart core service'),
  start_tachyon_core: _('Start Tachyon Core'),
  hot_reload_core: _('Hot-reload Tachyon Core'),
  restart_tachyon_daemon: _('Restart Tachyon daemon'),
  switch_core_full: _('Switch core to Full edition'),
  heal_network_stack: _('Auto-heal network stack'),
  rebuild_rules: _('Rebuild firewall rules'),
  reconcile_nftables: _('Reconcile nftables rules'),
  reconcile_firewall: _('Reconcile firewall rules'),
  reset_firewall: _('Restart firewall'),
  flush_nftables: _('Flush nftables rules'),
  fix_dnsmasq: _('Restart dnsmasq'),
  fix_odhcpd_ipv6_dns: _('Repair odhcpd IPv6 DNS'),
  fix_resolv_symlink: _('Fix resolv.conf'),
  fix_ip_symlink: _('Restore /sbin/ip symlink'),
  start_watchdog: _('Start watchdog'),
  restart_core_dns: _('Restart core DNS'),
  restart_tachyon_core_dns: _('Restart Tachyon Core DNS'),
  flush_core_dns: _('Flush Tachyon Core DNS cache'),
  fix_uci_config: _('Restore config backup'),
  restore_lkg: _('Restore Last Known Good config'),
  rollback_known_good: _('Rollback to Last Known Good snapshot'),
  rollback_core_binary: _('Rollback Tachyon Core binary'),
  upgrade_core: _('Upgrade Tachyon Core'),
  fix_wan_interface: _('Reconnect WAN'),
  fix_gateway: _('Resolve gateway'),
  clear_dns_cache: _('Clear DNS cache'),
  update_subscriptions: _('Update subscriptions'),
  update_rulesets: _('Update rule-sets'),
  restart_providers: _('Restart outbound providers'),
  restart_network: _('Restart network'),
  optimize_memory: _('Optimize RAM memory'),
  trim_core_memory: _('Trim Tachyon Core memory'),
  cleanup_tmpfs_artifacts: _('Clean temporary tmpfs files'),
  switch_to_doh: _('Switch DNS to DoH'),
  enable_safe_bypass: _('Enable Direct WAN Bypass'),
  restore_native_internet: _('Restore Native Internet (Stop Tachyon)'),
  disable_flow_offloading: _('Disable flow offloading'),
  sync_flow_offload_guard: _('Sync flow offloading guard'),
  reset_outbound_pool: _('Reset outbound pool state'),
  repair_warp_auto: _('Repair WARP auto pool'),
  restore_primary_failover: _('Restore primary failover group'),
  capture_blackbox: _('Capture diagnostics blackbox'),
  enable_autostart: _('Enable service autostart'),
  fix_system_time: _('Sync System Time (NTP)'),
  flush_conntrack: _('Flush Conntrack Table'),
  fix_bootstrap_dns: _('Reset Bootstrap DNS'),
  fix_fakeip_cidr: _('Change FakeIP subnet'),
  enable_fakeip_for_domain_sections: _('Enable FakeIP for domain sections'),
  fix_route_guard_order: _('Fix routing section order'),
  fix_quic_brutal_rate: _('Clamp Hysteria2 Brutal rate'),
  fix_masque_mtu: _('Normalize MASQUE MTU'),
  fix_quic_urltest: _('Relax QUIC urltest interval'),
  stabilize_flapping_group: _('Stabilize flapping failover group'),
  repair_tun_or_switch_tproxy: _('Repair TUN / switch mode'),
  install_entware_netfilter_pkgs: _('Install Entware netfilter packages'),
  restart_stream_service: _('Restart tachyon-stream'),
  ack_store_recovery: _('Acknowledge store recovery'),
  optimize_mtu: _('Optimize AWG MTU'),
};

export function formatFixLabel(code: string, fallbackLabel?: string): string {
  const trimmed = String(code || '').trim();
  if (!trimmed) return fallbackLabel || '';
  const colonIdx = trimmed.indexOf(':');
  if (colonIdx > 0) {
    const base = trimmed.slice(0, colonIdx);
    const arg = trimmed.slice(colonIdx + 1);
    const baseLabel = QUICK_FIX_LABELS[base] || fallbackLabel || base;
    return `${baseLabel}: ${arg}`;
  }
  return QUICK_FIX_LABELS[trimmed] || fallbackLabel || trimmed;
}

export function parseQuickFixResponse(
  raw: unknown,
  fallbackFixId = '',
  fallbackLabel = '',
): ParsedQuickFixResult {
  const base: ParsedQuickFixResult = {
    ok: false,
    fixId: fallbackFixId,
    label: fallbackLabel || formatFixLabel(fallbackFixId),
    message: '',
    riskTier: 'safe',
    rolledBack: false,
    cooldownBlocked: false,
    cooldownRemainingSecs: 0,
    targetResolved: false,
    beforeFindings: 0,
    afterFindings: 0,
    durationMs: 0,
  };

  if (!raw || typeof raw !== 'object') {
    base.message = _('Unknown error');
    return base;
  }

  const outer = raw as Record<string, unknown>;
  const outerSuccess = Boolean(outer.success);
  const rawData = outer.data;

  if (!outerSuccess) {
    const dataObj =
      rawData && typeof rawData === 'object'
        ? (rawData as Record<string, unknown>)
        : null;
    base.message = String(
      outer.error ?? dataObj?.message ?? dataObj?.error ?? _('Command failed'),
    );
    return base;
  }

  if (rawData && typeof rawData === 'object') {
    const d = rawData as Record<string, unknown>;
    const hasInnerOk = typeof d.ok === 'boolean';
    const hasInnerSuccess = typeof d.success === 'boolean';
    const innerOk = hasInnerOk
      ? Boolean(d.ok)
      : hasInnerSuccess
        ? Boolean(d.success)
        : true;
    const rolledBack = Boolean(d.rolled_back);
    const cooldownBlocked = Boolean(d.cooldown_blocked);

    return {
      ok: innerOk && !rolledBack && !cooldownBlocked,
      fixId: String(d.fix_id ?? fallbackFixId),
      label: String(d.label ?? base.label),
      message: String(d.message ?? d.error ?? ''),
      riskTier: String(d.risk_tier ?? 'safe'),
      rolledBack,
      cooldownBlocked,
      cooldownRemainingSecs: Number(d.cooldown_remaining_secs ?? 0) || 0,
      targetResolved: Boolean(d.target_resolved),
      beforeFindings: Number(d.before_findings ?? 0) || 0,
      afterFindings: Number(d.after_findings ?? 0) || 0,
      durationMs: Number(d.duration_ms ?? 0) || 0,
    };
  }

  return {
    ...base,
    ok: outerSuccess,
    message: typeof rawData === 'string' ? rawData : '',
  };
}

export async function executeQuickFix(
  code: string,
  opts: ExecuteQuickFixOptions = {},
): Promise<ParsedQuickFixResult> {
  const label = opts.label || formatFixLabel(code);
  const riskTier = opts.riskTier || 'safe';

  if (riskTier === 'config_change' && !opts.skipConfirm && !opts.dryRun) {
    const confirmMsg = tr(
      `Действие "${label}" изменит конфигурацию роутера. Продолжить?`,
      `Action "${label}" will modify router configuration. Continue?`,
    );
    if (typeof window !== 'undefined' && typeof window.confirm === 'function') {
      if (!window.confirm(confirmMsg)) {
        return {
          ok: false,
          fixId: code,
          label,
          message: tr('Отменено пользователем', 'Cancelled by user'),
          riskTier,
          rolledBack: false,
          cooldownBlocked: false,
          cooldownRemainingSecs: 0,
          targetResolved: false,
          beforeFindings: 0,
          afterFindings: 0,
          durationMs: 0,
        };
      }
    }
  }

  const raw = await TachyonShellMethods.applyQuickFix(code, {
    force: opts.force,
    dryRun: opts.dryRun,
    async: opts.async,
  });
  const parsed = parseQuickFixResponse(raw, code, label);

  if (!opts.silentToast) {
    if (parsed.ok) {
      const delta =
        parsed.beforeFindings !== parsed.afterFindings
          ? ` (${parsed.beforeFindings} -> ${parsed.afterFindings})`
          : '';
      showToast(`${_('Fix applied')}: ${label}${delta}`, 'success');
    } else if (parsed.cooldownBlocked) {
      const wait =
        parsed.cooldownRemainingSecs > 0
          ? ` (${parsed.cooldownRemainingSecs}s)`
          : '';
      showToast(
        `${tr('Повтор доступен позже', 'Cooldown active')}: ${label}${wait}`,
        'warning',
      );
    } else if (parsed.rolledBack) {
      showToast(
        `${tr('Исправление откатилось', 'Fix rolled back')}: ${label}${parsed.message ? ` — ${parsed.message}` : ''}`,
        'warning',
      );
    } else {
      showToast(
        `${_('Failed to apply fix')}: ${label}${parsed.message ? ` — ${parsed.message}` : ''}`,
        'error',
      );
    }
  }

  return parsed;
}
