// @ts-nocheck
/* eslint-disable */
const MASKED_VALUE = '*******';

const CORE_CONFIG_MASKED_KEYS = new Set([
  'auth_key',
  'auth_token',
  'access_token',
  'token',
  'control_url',
  'exit_node',
  'hostname',
  'listen',
  'listen_port',
  'username',
  'user',
  'uuid',
  'server',
  'server_name',
  'sni',
  'secret',
  'password',
  'psk',
  'pre_shared_key',
  'preshared_key',
  'private_key',
  'public_key',
  'peer_public_key',
  'short_id',
  'fingerprint',
  'server_port',
  'server_ports',
  'endpoint',
  'endpoints',
  'address',
  'local_address',
  'advertise_routes',
  'domain',
  'domain_suffix',
  'domain_keyword',
  'domain_regex',
  'ip_cidr',
  'source_ip_cidr',
  'certificate',
  'client_certificate',
  'client_key',
  'key',
  'cookie',
  'obfs_password',
  'header_protection_key',
  'clash_api_secret',
  'server_subscription_token',
  'agent_api_token',
  'session_secret',
  'admin_pass_hash',
  'admin_pass_salt',
  'bot_token',
  'api_key',
  'subscription_urls',
  'sub_web_page_url',
  'web_page_url',
  'webPageUrl',
  'webpageurl',
  'hwid',
  'amnezia_conf_text',
  'amnezia_configs',
  'masque_configs',
  'proxy_links',
  'proxy_links_text',
  'outbound_json',
  'outbound_jsons',
  'reality_private_key',
  'reality_public_key',
  'reality_short_id',
  'server_uuid',
  'server_password',
  'hysteria2_obfs_password',
  'mtproto_secret',
  'inbound_json',
]);

const TACHYON_MASK_AFTER_TOKEN = [
  'option proxy_string',
  'option hwid',
  'option subscription_url',
  'list subscription_urls',
  'option sub_web_page_url',
  'list urltest_proxy_links',
  'list selector_proxy_links',
  'list proxy_links',
  'option proxy_links_text',
  'option selector_proxy_links_text',
  'option urltest_proxy_links_text',
  'list selector_amnezia_configs',
  'option selector_amnezia_configs',
  'list amnezia_configs',
  'option amnezia_config',
  'option amnezia_conf_text',
  'list masque_configs',
  'option masque_configs',
  'list server_users',
  'option server_uuid',
  'option server_username',
  'option server_password',
  'option mtproto_secret',
  'option hysteria2_obfs_password',
  'option reality_private_key',
  'option reality_public_key',
  'option reality_short_id',
  'list reality_short_id',
  'option yacd_secret_key',
];

const TACHYON_MASK_AFTER_TOKEN_SPACE = [
  'option outbound_json',
  'list outbound_jsons',
  'list domain',
  'list domain_suffix',
  'list domain_keyword',
  'list domain_regex',
  'list ip_cidr',
  'list source_ip_cidr',
  'list fully_routed_ips',
  'list excluded_ips',
  'option dns_server',
  'option bootstrap_dns_server',
  'list dns_server',
  'list bootstrap_dns_server',
  'option dns_mtls_client_certificate',
  'option dns_mtls_client_key',
  'option dns_mtls_ca',
  'option dns_mtls_certificate',
  'option dns_mtls_endpoint',
  'option listen',
  'option listen_port',
  'option public_host',
  'option mtproto_faketls',
  'option mtproto_domain_fronting_ip',
  'option tls_server_name',
  'option reality_handshake_server',
  'option reality_handshake_server_port',
  'option transport_host',
  'list transport_hosts',
  'option tailscale_auth_key',
  'option tailscale_control_url',
  'option tailscale_hostname',
  'list tailscale_advertise_routes',
  'option tailscale_ephemeral',
  'option tailscale_exit_node',
  'option tailscale_exit_node_allow_lan_access',
  'option mixed_proxy_username',
  'option mixed_proxy_password',
  'option ai_doctor_api_key',
  'option tuic_password',
  'option ipaddr',
  'option netmask',
  'option gateway',
  'option username',
  'option password',
  'option private_key',
  'option awg_private_key',
  'option awg_peer_public_key',
  'option awg_preshared_key',
  'option awg_server_address',
  'option awg_server_port',
  'option awg_endpoint',
  'option awg_header_protection_key',
  'option bot_token',
  'option agent_api_token',
  'option admin_ids',
  'option url',
  'option access_token',
  'option warp_private_key',
  'option warp_peer_public_key',
  'option warp_access_token',
  'option warp_account_id',
  'option warp_endpoint_host',
  'option masque_private_key',
  'option masque_peer_public_key',
  'option masque_access_token',
  'option masque_server',
  'option openvpn_server',
  'option openvpn_username',
  'option openvpn_password',
  'option openvpn_key',
  'option openvpn_cert',
  'option openvpn_ca',
  'option openvpn_tls_auth',
  'option openvpn_tls_crypt',
  'option openconnect_server',
  'option openconnect_username',
  'option openconnect_password',
  'option openconnect_cookie',
  'option openconnect_servercert',
  'option tewfai_server',
  'option tewfai_uuid',
  'option tewfai_password',
  'option trusttunnel_server',
  'option trusttunnel_username',
  'option trusttunnel_password',
  'option shadowtls_server',
  'option shadowtls_password',
  'option mieru_server',
  'option mieru_username',
  'option mieru_password',
  'option snell_server',
  'option snell_psk',
  'option naive_server',
  'option naive_username',
  'option naive_password',
  'option anytls_server',
  'option anytls_password',
  'option user_agent',
  'option hwid_token',
  'option anytls_sni',
  'option naive_sni',
  'option tewfai_sni',
  'option trusttunnel_sni',
  'option openconnect_sni',
  'option sni',
  'option server',
  'option transport_path',
];

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === 'object' && !Array.isArray(value);
}

function isSpaceChar(value: string) {
  return value === ' ' || value === '\t' || value === '\r' || value === '\n';
}

function maskAfterToken(line: string, token: string) {
  const position = line.indexOf(token);

  return position < 0
    ? line
    : `${line.slice(0, position)}${token} '${MASKED_VALUE}'`;
}

function maskAfterTokenSpace(line: string, token: string) {
  const position = line.indexOf(token);

  if (position < 0) {
    return line;
  }

  const spacePosition = position + token.length;

  if (
    spacePosition >= line.length ||
    !isSpaceChar(line.slice(spacePosition, spacePosition + 1))
  ) {
    return line;
  }

  return `${line.slice(0, spacePosition + 1)}'${MASKED_VALUE}'`;
}

function maskOptionPath(line: string, token: string) {
  const position = line.indexOf(token);

  if (position < 0) {
    return line;
  }

  const slashOffset = line.slice(position + token.length).indexOf('/');

  if (slashOffset < 0) {
    return line;
  }

  const slash = slashOffset + position + token.length;
  const quoteOffset = line.slice(slash + 1).indexOf("'");

  if (quoteOffset < 0) {
    return line;
  }

  const quote = quoteOffset + slash + 1;

  return `${line.slice(0, slash)}/*******'${line.slice(quote + 1)}`;
}

const WG_KEY_PATTERN = /((?:PrivateKey|PresharedKey)\s*=\s*)[A-Za-z0-9+/=]+/gi;

function maskGlobalCheckLine(line: string) {
  let maskedLine = line;

  for (const token of TACHYON_MASK_AFTER_TOKEN) {
    maskedLine = maskAfterToken(maskedLine, token);
  }

  for (const token of TACHYON_MASK_AFTER_TOKEN_SPACE) {
    maskedLine = maskAfterTokenSpace(maskedLine, token);
  }

  maskedLine = maskOptionPath(maskedLine, "option dns_server '");
  maskedLine = maskOptionPath(maskedLine, "list dns_server '");
  maskedLine = maskedLine.replace(WG_KEY_PATTERN, '$1*******');
  maskedLine = maskedLine.replace(/tdns:\/\/[^\s'"`]+/gi, 'tdns://*******');
  return maskedLine;
}

function maskMultilineContinuation(line: string) {
  const leadingSpace = line.match(/^\s*/)?.[0] ?? '';
  const hasClosingQuote = line.includes("'");

  return `${leadingSpace}${MASKED_VALUE}${hasClosingQuote ? "'" : ''}`;
}

export function maskCoreConfigValue(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map((item) => maskCoreConfigValue(item));
  }

  if (isRecord(value)) {
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [
        key,
        CORE_CONFIG_MASKED_KEYS.has(key)
          ? MASKED_VALUE
          : maskCoreConfigValue(item),
      ]),
    );
  }

  return value;
}

export function stringifyCoreConfig(value: unknown) {
  return typeof value === 'string' ? value : JSON.stringify(value, null, 2);
}

export function formatMaskedYamlConfig(raw: string): string {
  const lines = raw.split('\n');
  const out: string[] = [];
  let maskedBlockIndent: number | null = null;

  for (const line of lines) {
    const trimmed = line.trim();
    const indent = line.length - line.trimStart().length;

    if (trimmed === '' || trimmed.startsWith('#')) {
      out.push(line);
      continue;
    }

    if (maskedBlockIndent !== null) {
      if (indent > maskedBlockIndent) {
        const prefix = line.slice(0, indent);
        if (trimmed.startsWith('- ')) {
          out.push(`${prefix}- ***`);
        } else if (trimmed.includes(':')) {
          const kv = line.match(/^(\s*[^:#][^:]*:\s*)(.*)$/);
          out.push(kv ? `${kv[1]}***` : `${prefix}***`);
        } else {
          out.push(`${prefix}***`);
        }
        continue;
      }
      maskedBlockIndent = null;
    }

    const kvMatch = line.match(/^(\s*(?:-\s+)?)([A-Za-z0-9_.-]+):(.*)$/);
    if (kvMatch) {
      const [, leading, key, rest] = kvMatch;
      const lower = key.toLowerCase();
      if (
        CORE_CONFIG_MASKED_KEYS.has(lower) ||
        lower.endsWith('_token') ||
        lower.endsWith('_secret') ||
        lower.endsWith('_password') ||
        lower.endsWith('_key')
      ) {
        const restTrim = rest.trim();
        if (restTrim === '' || restTrim === '|' || restTrim === '>') {
          out.push(`${leading}${key}:${restTrim ? ` ${restTrim}` : ''}`);
          maskedBlockIndent = indent;
        } else {
          out.push(`${leading}${key}: ***`);
        }
        continue;
      }
    }

    const scrubbed = line
      .replace(
        /\b(?:vless|vmess|trojan|ss|ssr|hy2|hysteria2|tuic|wg|awg|anytls|naive(?:\+https)?|snell|masque|mierus?|tewfai|trusttunnel|shadowtls):\/\/[^\s'",\]})<]+/gi,
        (m) => `${m.slice(0, m.indexOf('://') + 3)}***`,
      )
      .replace(WG_KEY_PATTERN, '$1***')
      .replace(
        /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/gi,
        '***',
      );
    out.push(scrubbed);
  }

  return out.join('\n');
}

export function formatMaskedCoreConfig(value: unknown) {
  if (typeof value === 'string') {
    try {
      return JSON.stringify(maskCoreConfigValue(JSON.parse(value)), null, 2);
    } catch (_error) {
      return formatMaskedYamlConfig(value);
    }
  }

  return JSON.stringify(maskCoreConfigValue(value), null, 2);
}

export function maskGlobalCheckText(text: string = '') {
  let inMaskedMultiline = false;

  return `${text}`
    .split('\n')
    .map((line) => {
      if (inMaskedMultiline) {
        if (line.includes("'")) {
          inMaskedMultiline = false;
        }

        return maskMultilineContinuation(line);
      }

      const maskedLine = maskGlobalCheckLine(line);

      if (
        line.includes('option outbound_json') ||
        line.includes('list outbound_jsons') ||
        line.includes('selector_amnezia_configs') ||
        line.includes('amnezia_config') ||
        line.includes('amnezia_conf_text') ||
        line.includes('masque_configs') ||
        line.includes('proxy_links_text') ||
        line.includes('openvpn_key') ||
        line.includes('openvpn_cert') ||
        line.includes('openvpn_ca') ||
        line.includes('openvpn_tls_')
      ) {
        const firstQuote = line.indexOf("'");

        if (firstQuote >= 0 && line.slice(firstQuote + 1).indexOf("'") < 0) {
          inMaskedMultiline = true;
        }
      }

      return maskedLine;
    })
    .join('\n');
}

// Hostnames, addresses and URLs in syslog lines identify the user's provider
// infrastructure (a node shows up as `host:port` in every tachyon-core dial/TLS
// line) and the sites they browse. maskGlobalCheckText cannot help there: it
// only rewrites UCI `option`/`list` tokens, and log lines have none.
const LOG_URL = /[a-z][a-z0-9+.-]*:\/\/\S+/gi;
// A host is a dotted name whose last label starts with a letter, a dotted
// quad, or localhost. The alphabetic TLD is what keeps version strings
// (1.14.2-lx.8) and clock times (10:00:27) intact.
const LOG_HOST =
  '[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\\.[a-z0-9-]+)*\\.[a-z][a-z0-9-]*|\\d{1,3}(?:\\.\\d{1,3}){3}|localhost';
const LOG_HOST_PORT = new RegExp(`(${LOG_HOST})(:\\d{1,5})`, 'gi');
// `<facility>.<priority>` is syslog framing, not a host: `daemon.err` and
// `user.notice` name the facility and severity that produced the line, which is
// exactly the part a bug report needs. Refusing the match at the start of the
// token is enough — the lookbehind already rejects every later start position,
// so the tag cannot be re-entered one character in.
const LOG_SYSLOG_TAG =
  '(?:daemon|user|kern|kernel|local\\d*|auth|authpriv|cron|mail|news|syslog|ftp)\\.(?:emerg|alert|crit|err|error|warn|warning|notice|info|debug)\\b';
const LOG_BARE_HOST = new RegExp(
  `(^|[^/\\w.-])(?!${LOG_SYSLOG_TAG})(${LOG_HOST})(?![/\\w-])`,
  'gi',
);

function maskLogLine(line: string) {
  return line
    .replace(LOG_URL, '*******')
    .replace(LOG_HOST_PORT, '*******$2')
    .replace(LOG_BARE_HOST, '$1*******')
    .replace(WG_KEY_PATTERN, '$1*******');
}

export function maskLogText(text: string = '') {
  return `${text}`.split('\n').map(maskLogLine).join('\n');
}
