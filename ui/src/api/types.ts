export interface ParsedProxyNode {
  tag: string;
  protocol?: string;
  server?: string;
  country?: string;
}

export interface AmneziaPremiumLocation {
  country_code?: string;
  country_name?: string;
  protocols?: string[];
}

export interface AmneziaPremiumMeta {
  description?: string;
  api_endpoint?: string;
  service_type?: string;
  subscription_status?: string;
  end_date?: string;
  expire_unix?: number;
  active_device_count?: number;
  max_device_count?: number;
  locations?: AmneziaPremiumLocation[];
  active_countries?: string[];
  last_error?: string;
  last_sync_unix?: number;
  rate_limited_until_unix?: number;
}

export interface OutboundSource {
  id: string;
  enabled: boolean;
  name: string;
  source_type: string;
  subscription_urls?: string[];
  proxy_links?: string[];
  amnezia_configs?: string[];
  amnezia_conf_text?: string;
  amnezia_premium_key?: string;
  amnezia_premium_endpoint?: string;
  amnezia_premium_public_key?: string;
  amnezia_premium_protocol?: string;
  amnezia_premium_countries?: string[];
  amnezia_device_uuid?: string;
  amnezia_premium_meta?: AmneziaPremiumMeta | null;
  masque_configs?: string[];
  custom_json?: string;
  cached_nodes?: ParsedProxyNode[];
  last_updated_unix?: number;
  sub_last_error?: string;
  sub_expire_unix?: number;
  sub_title?: string;
  subscription_update_enabled?: boolean;
  subscription_update_interval?: string;
}

export interface BalancerItem {
  id: string;
  name?: string;
  enabled?: boolean;
  balancer_type?: string;
  mode?: string;
  testing_url?: string;
  testing_interval?: string;
  source_refs?: string[];
  group_refs?: string[];
}

export interface TrafficCondition {
  id: string;
  enabled?: boolean;
  name?: string;
  condition_type?: string;
  community_lists?: string[];
  domains?: string[];
  subnets?: string[];
  source_ip_cidr?: string[];
  ports?: string[];
  protocol?: string[];
}

export interface DeviceItem {
  ip?: string;
  mac?: string;
  hostname?: string;
  custom_name?: string;
  note?: string;
  online?: boolean;
  section_id?: string;
  limit_up_bps?: number;
  limit_down_bps?: number;
}

export interface RoutingSection {
  id: string;
  enabled: boolean;
  label?: string;
  name?: string;
  connection_type?: string;
  action?: string;
  outbound_source_refs?: string[];
  outbound_group_refs?: string[];
  balancer_refs?: string[];
  active_selected_tag?: string;
  community_lists?: string[];
  community_subnets?: boolean;
  user_domains?: string[];
  user_subnets?: string[];
  exclude_domains?: string[];
  exclude_subnets?: string[];
  fully_routed_ips?: string[];
  excluded_ips?: string[];
  source_ip_cidr?: string[];
  output_interface?: string;
}

export interface InboundClient {
  id: string;
  name: string;
  enabled: boolean;
  status?: string;
  uuid?: string;
  password?: string;
  flow?: string;
  sub_id?: string;
  up?: number;
  down?: number;
  traffic_accounting_supported?: boolean;
  total_limit_bytes?: number;
  expiry_time?: number;
  ip_limit?: number;
  wg_public_key?: string;
  wg_client_ip?: string;
  uri?: string;
  wg_conf?: string;
  sub_url?: string;
}

export interface InboundServer {
  id: string;
  enabled: boolean;
  label?: string;
  country?: string;
  protocol: string;
  listen?: string;
  listen_port?: number;
  public_host?: string;
  public_port?: number;
  open_firewall_port?: boolean;
  routing_mode?: string;
  routing_section?: string;
  security?: string;
  server_uuid?: string;
  password?: string;
  method?: string;
  tls_server_name?: string;
  reality_handshake_server?: string;
  reality_private_key?: string;
  reality_public_key?: string;
  reality_short_id?: string;
  transport?: string;
  clients_managed?: boolean;
  clients?: InboundClient[];
}

export interface ParentalProfile {
  id: string;
  enabled: boolean;
  label: string;
  avatar?: string;
  device_ips?: string[];
  safe_search?: boolean;
  block_doh?: boolean;
  daily_quota_minutes?: number;
  used_minutes_today?: number;
  paused_until_unix?: number;
  blocked_categories?: string[];
  blocked_domains?: string[];
  schedule_ref?: string;
  notify?: boolean;
}

export interface ScheduleRule {
  id: string;
  enabled: boolean;
  label: string;
  profile_refs?: string[];
  device_ips?: string[];
  target?: string;
  sections?: string[];
  action?: string;
  time_mode?: string;
  start_time?: string;
  end_time?: string;
  days?: string[];
  daily_quota_minutes?: number;
  blocked_domains?: string[];
  blocked_categories?: string[];
  notify?: boolean;
}

export interface GuestModeConfig {
  enabled: boolean;
  mode?: string;
  guest_devices?: string[];
  trusted_devices?: string[];
  isolate_lan?: boolean;
  block_router_admin?: boolean;
  allow_proxy?: boolean;
  daily_time_limit?: number;
  daily_traffic_limit?: number;
  bandwidth_limit_mbps?: number;
  start_time?: string;
  end_time?: string;
  days?: string[];
  notify?: boolean;
}

export interface StoreData {
  settings?: Record<string, unknown>;
  sections?: RoutingSection[];
  outbound_sources?: OutboundSource[];
  outbound_groups?: Array<{ id: string; name?: string }>;
  balancers?: BalancerItem[];
  traffic_conditions?: Array<{ id: string; name?: string }>;
  devices?: Array<Record<string, unknown>>;
  servers?: InboundServer[];
  profiles?: ParentalProfile[];
  schedules?: ScheduleRule[];
  guest_mode?: GuestModeConfig;
}

export interface CoreActionResponse {
  ok?: boolean;
  error?: string;
  status?: string;
}

export interface SourceRefreshResponse {
  ok?: boolean;
  updated?: number;
  accepted?: number;
  skipped?: number;
  error?: string;
}

export interface AmneziaInspectResponse {
  ok?: boolean;
  error?: string;
  info?: {
    service_type?: string;
    api_endpoint?: string;
    default_protocol?: string;
    available_countries?: AmneziaPremiumLocation[];
  };
  meta?: AmneziaPremiumMeta;
  is_expired?: boolean;
  available_protocols?: string[];
}

export interface AmneziaSyncResponse {
  ok?: boolean;
  error?: string;
  source_id?: string;
  node_count?: number;
  locations?: AmneziaPremiumLocation[];
  protocols?: string[];
  meta?: AmneziaPremiumMeta;
  warnings?: string[];
}
