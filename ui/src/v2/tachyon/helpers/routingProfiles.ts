// @ts-nocheck
/* eslint-disable */
export type RoutingProfileTriggerMode =
  | 'manual'
  | 'wan_backup'
  | 'wan_primary'
  | 'wan_iface';

export type RoutingStrategyOverride = '' | 'split' | 'full_tunnel';

export type KickConnectionsMode = 'affected' | 'all' | 'none';

export type SectionOverrideBehavior =
  | 'inherit'
  | 'disable'
  | 'direct'
  | 'block'
  | 'section'
  | 'outbound';

export type RoutingProfile = {
  id: string;
  name: string;
  enabled: boolean;
  trigger_mode: RoutingProfileTriggerMode;
  trigger_ifaces: string[];
  routing_strategy_override: RoutingStrategyOverride;
  default_tunnel_section: string;
  kick_connections: KickConnectionsMode;
  priority: number;
};

export type SectionModeOverride = {
  mode: string;
  behavior: SectionOverrideBehavior;
  target_section_id: string;
  target_outbound: string;
  replace_conditions?: boolean;
  domains?: string[];
  condition_refs?: string[];
};

export type Mwan3Status = {
  installed: boolean;
  running: boolean;
  hook_installed: boolean;
  online_ifaces: string[];
  offline_ifaces: string[];
  active_iface: string;
  active_device: string;
};

export type RoutingProfileSectionRef = {
  id: string;
  label: string;
  enabled: boolean;
  action: string;
  connection_type: string;
};

export type RoutingProfilesOverview = {
  ok?: boolean;
  active_profile: string;
  mode: 'auto' | 'manual';
  reason: string;
  effective_routing_strategy?: string;
  profiles: RoutingProfile[];
  uplink?: {
    active_iface?: string;
    active_device?: string;
    wan_failover_active?: string;
    is_on_backup?: boolean;
    source?: string;
  };
  mwan3?: Mwan3Status;
  sections?: RoutingProfileSectionRef[];
};

export function slugifyProfileName(
  raw: string,
  existingIds: string[] = [],
): string {
  const mapRu: Record<string, string> = {
    а: 'a',
    б: 'b',
    в: 'v',
    г: 'g',
    д: 'd',
    е: 'e',
    ё: 'e',
    ж: 'zh',
    з: 'z',
    и: 'i',
    й: 'y',
    к: 'k',
    л: 'l',
    м: 'm',
    н: 'n',
    о: 'o',
    п: 'p',
    р: 'r',
    с: 's',
    т: 't',
    у: 'u',
    ф: 'f',
    х: 'h',
    ц: 'ts',
    ч: 'ch',
    ш: 'sh',
    щ: 'sch',
    ъ: '',
    ы: 'y',
    ь: '',
    э: 'e',
    ю: 'yu',
    я: 'ya',
  };
  const translit = String(raw || '')
    .trim()
    .toLowerCase()
    .split('')
    .map((ch) => mapRu[ch] ?? ch)
    .join('')
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^[-_]+|[-_]+$/g, '')
    .slice(0, 28);
  let base = translit || 'profile';
  if (base === 'rule') {
    base = 'custom';
  }
  const taken = new Set(existingIds.map((x) => x.trim().toLowerCase()));
  if (!taken.has(base)) {
    return base;
  }
  let idx = 2;
  while (taken.has(`${base}_${idx}`)) {
    idx += 1;
  }
  return `${base}_${idx}`.slice(0, 32);
}

export function createBackupWanPreset(
  existing: RoutingProfile[] = [],
  defaultIface = 'wanb',
): RoutingProfile {
  const id = slugifyProfileName(
    'backup',
    existing.map((p) => p.id),
  );
  return {
    id,
    name: existing.some((p) => p.id === 'backup')
      ? `Резервный WAN (${id})`
      : 'Резервный WAN',
    enabled: true,
    trigger_mode: 'wan_backup',
    trigger_ifaces: defaultIface ? [defaultIface] : ['wanb'],
    routing_strategy_override: '',
    default_tunnel_section: '',
    kick_connections: 'affected',
    priority: 150,
  };
}

export function createWhitelistPreset(
  existing: RoutingProfile[] = [],
  defaultSection = '',
): RoutingProfile {
  const id = slugifyProfileName(
    'whitelist',
    existing.map((p) => p.id),
  );
  return {
    id,
    name: existing.some((p) => p.id === 'whitelist')
      ? `Белые списки (${id})`
      : 'Белые списки',
    enabled: true,
    trigger_mode: 'manual',
    trigger_ifaces: [],
    routing_strategy_override: 'full_tunnel',
    default_tunnel_section: defaultSection,
    kick_connections: 'all',
    priority: 200,
  };
}

export function createCustomProfilePreset(
  existing: RoutingProfile[] = [],
): RoutingProfile {
  const id = slugifyProfileName(
    `scenario_${existing.length + 1}`,
    existing.map((p) => p.id),
  );
  return {
    id,
    name: `Сценарий ${existing.length + 1}`,
    enabled: true,
    trigger_mode: 'manual',
    trigger_ifaces: [],
    routing_strategy_override: '',
    default_tunnel_section: '',
    kick_connections: 'affected',
    priority: 100,
  };
}

export function normalizeModeOverrides(
  items: SectionModeOverride[],
): SectionModeOverride[] {
  const seen = new Set<string>();
  const out: SectionModeOverride[] = [];
  for (const raw of items) {
    const mode = String(raw?.mode || '')
      .trim()
      .toLowerCase();
    if (!mode || mode === 'rule' || seen.has(mode)) continue;
    seen.add(mode);
    const behavior = (raw?.behavior || 'inherit') as SectionOverrideBehavior;
    const targetSection = String(raw?.target_section_id || '').trim();
    const targetOutbound = String(raw?.target_outbound || '').trim();
    const trivial =
      behavior === 'inherit' &&
      !raw?.replace_conditions &&
      (!raw?.domains || raw.domains.length === 0) &&
      (!raw?.condition_refs || raw.condition_refs.length === 0);
    if (trivial) continue;
    if (behavior === 'section' && !targetSection) continue;
    if (behavior === 'outbound' && !targetOutbound) continue;
    out.push({
      mode,
      behavior,
      target_section_id: behavior === 'section' ? targetSection : '',
      target_outbound: behavior === 'outbound' ? targetOutbound : '',
      ...(raw?.replace_conditions ? { replace_conditions: true } : {}),
      ...(raw?.domains && raw.domains.length > 0
        ? { domains: raw.domains }
        : {}),
      ...(raw?.condition_refs && raw.condition_refs.length > 0
        ? { condition_refs: raw.condition_refs }
        : {}),
    });
  }
  return out;
}

export function parseModeOverridesJson(raw: unknown): SectionModeOverride[] {
  if (Array.isArray(raw)) {
    return normalizeModeOverrides(raw as SectionModeOverride[]);
  }
  if (typeof raw !== 'string') return [];
  const trimmed = raw.trim();
  if (!trimmed) return [];
  try {
    const parsed = JSON.parse(trimmed);
    return Array.isArray(parsed)
      ? normalizeModeOverrides(parsed as SectionModeOverride[])
      : [];
  } catch {
    return [];
  }
}

export function serializeModeOverridesJson(
  items: SectionModeOverride[],
): string {
  const clean = normalizeModeOverrides(items);
  return clean.length > 0 ? JSON.stringify(clean) : '';
}

export function formatProfileTrigger(prof: RoutingProfile, ru = true): string {
  switch (prof.trigger_mode) {
    case 'wan_backup':
      return ru ? 'Авто: при переходе на резерв' : 'Auto: on backup WAN';
    case 'wan_primary':
      return ru ? 'Авто: на основном канале' : 'Auto: on primary WAN';
    case 'wan_iface':
      return prof.trigger_ifaces.length > 0
        ? `${ru ? 'Авто: интерфейс' : 'Auto: iface'} ${prof.trigger_ifaces.join(', ')}`
        : ru
          ? 'Авто: по интерфейсу'
          : 'Auto: by interface';
    default:
      return ru ? 'Только вручную' : 'Manual only';
  }
}

export function formatProfileLabel(
  overview: RoutingProfilesOverview | null | undefined,
  ru = true,
): string {
  if (!overview) return ru ? 'Основной' : 'Primary';
  const active = String(overview.active_profile || 'rule').trim() || 'rule';
  if (active === 'rule') {
    return ru ? 'Основной' : 'Primary';
  }
  const found = (overview.profiles || []).find((p) => p.id === active);
  return found?.name || active;
}
