export type Edition = 'full' | 'light';
export type UiMode = 'simple' | 'advanced';
export type Lang = 'ru' | 'en';
export type SidebarPos = 'left' | 'top' | 'right';
export type DraftScope = 'settings' | 'telegram' | 'guest_mode';

export type JsonRecord = Record<string, unknown>;

export interface EditionCapabilities {
  edition?: Edition;
  tg_bot?: boolean;
  mcp?: boolean;
  parental?: boolean;
  server_inbounds?: boolean;
  config_history?: boolean;
  stream?: boolean;
  tv_skip?: boolean;
  [key: string]: unknown;
}

export interface PlatformInfo {
  os?: string;
  arch?: string;
  kind?: string;
  model?: string;
  is_keenetic?: boolean;
  is_openwrt?: boolean;
  [key: string]: unknown;
}

export interface PanelMeta {
  ok?: boolean;
  version?: string;
  commit?: string;
  edition?: Edition;
  edition_capabilities?: EditionCapabilities;
  platform?: PlatformInfo;
  lang?: string;
  router_name?: string;
  auth_enabled?: boolean;
  auth_mode?: string;
}

export interface AuthStatus {
  ok?: boolean;
  authenticated?: boolean;
  auth_enabled?: boolean;
  auth_mode?: string;
  username?: string;
  [key: string]: unknown;
}

export interface UiPrefs {
  ui_mode?: UiMode;
  sidebar_pos?: SidebarPos;
  accent_theme?: string;
  layout_width?: string;
  sidebar_collapsed?: boolean;
  topbar_collapsed?: boolean;
  dashboard_show_hidden?: boolean;
  dashboard_layout?: JsonRecord | null;
  studio_views?: JsonRecord;
  [key: string]: unknown;
}

export interface StoreSnapshot {
  settings?: JsonRecord;
  telegram?: JsonRecord;
  guest_mode?: JsonRecord;
  sections?: unknown[];
  sources?: unknown[];
  outbound_sources?: unknown[];
  groups?: unknown[];
  outbound_groups?: unknown[];
  conditions?: unknown[];
  balancers?: unknown[];
  servers?: unknown[];
  devices?: unknown[];
  profiles?: unknown[];
  schedules?: unknown[];
  [key: string]: unknown;
}

export interface BootstrapPayload {
  version?: string;
  edition?: Edition;
  edition_capabilities?: EditionCapabilities;
  platform?: PlatformInfo;
  system?: JsonRecord;
  store?: StoreSnapshot;
  ui_prefs?: UiPrefs;
  live?: JsonRecord;
  doctor?: JsonRecord;
  updates?: JsonRecord;
}

export interface StatusPayload {
  ok?: boolean;
  running?: boolean;
  core_running?: boolean;
  version?: string;
  uptime?: number;
  [key: string]: unknown;
}

export interface ApiOkResponse {
  ok?: boolean;
  success?: boolean;
  error?: string;
  [key: string]: unknown;
}

export interface ApplyBatchPayload {
  settings?: JsonRecord;
  telegram?: JsonRecord;
  guest_mode?: JsonRecord;
  apply?: boolean;
}

export interface ApplyBatchResponse extends ApiOkResponse {
  revision_id?: string | null;
  applied?: boolean;
  reload_error?: string;
  plan?: unknown;
}

export interface SecretsPayload {
  agent_api_token?: string;
  yacd_secret_key?: string;
  clash_api_secret?: string;
  server_subscription_token?: string;
}

export interface SecretsResponse extends ApiOkResponse {
  updated?: string[];
  applied?: boolean;
  reload_error?: string;
}

export interface RulesetPreviewRequest {
  name?: string;
  source?: string;
  url?: string;
  path?: string;
  section_id?: string;
  format?: string;
  limit?: number;
}

export interface RuntimeSectionStateResponse extends ApiOkResponse {
  priority?: JsonRecord;
  section_cache?: JsonRecord;
  errors?: JsonRecord;
}

export interface RequestOptions {
  headers?: Record<string, string>;
  signal?: AbortSignal;
  timeoutMs?: number;
  cache?: RequestCache;
  skipUnauthorizedNotify?: boolean;
}
