use super::schema::*;
use super::uci_parser::*;
use super::*;

pub(super) fn strip_one_condition_clone_suffix(s: &str) -> Option<&str> {
    if !s.starts_with("cond_") {
        return None;
    }
    if let Some(pos) = s.rfind("_copy") {
        let tail = &s[pos + 5..];
        let digits_tail = tail.strip_prefix('_').unwrap_or(tail);
        if pos > "cond_".len()
            && (tail.is_empty()
                || (!digits_tail.is_empty() && digits_tail.bytes().all(|b| b.is_ascii_digit())))
        {
            return Some(&s[..pos]);
        }
    }
    if let Some(pos) = s.rfind('_') {
        let tail = &s[pos + 1..];
        let bytes = tail.as_bytes();
        let is_clone_index = match bytes.len() {
            0 => false,
            1 => (b'2'..=b'9').contains(&bytes[0]),
            _ => (b'1'..=b'9').contains(&bytes[0]) && bytes[1..].iter().all(|b| b.is_ascii_digit()),
        };
        if pos > "cond_".len() && is_clone_index {
            return Some(&s[..pos]);
        }
    }
    None
}

pub(super) fn condition_clone_base_id(cid: &str) -> String {
    let mut base = cid;
    while let Some(next) = strip_one_condition_clone_suffix(base) {
        base = next;
    }
    base.to_string()
}

pub(super) fn normalize_sig_tokens<'a, I>(items: I) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut out = Vec::new();
    for raw in items {
        for part in raw.split(['\n', '\r']) {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

pub(super) fn condition_rule_signature(cond: &TrafficCondition) -> Option<String> {
    let raw_type = cond.condition_type.trim().to_ascii_lowercase();
    if !cond.children.is_empty()
        || !cond.expression.trim().is_empty()
        || matches!(raw_type.as_str(), "composite" | "all" | "any" | "not")
    {
        return None;
    }

    let norm_type = if raw_type.is_empty() {
        "atomic"
    } else {
        raw_type.as_str()
    };

    let mut has_rule_content = false;
    let mut parts: Vec<(&str, Vec<String>)> = vec![
        (
            "enabled",
            vec![if cond.enabled { "1" } else { "0" }.to_string()],
        ),
        ("condition_type", vec![norm_type.to_string()]),
    ];

    let list_fields: [(&str, &[String]); 28] = [
        ("community_lists", &cond.community_lists),
        ("domains", &cond.domains),
        ("user_domains", &cond.user_domains),
        ("exclude_domains", &cond.exclude_domains),
        ("user_subnets", &cond.user_subnets),
        ("exclude_subnets", &cond.exclude_subnets),
        ("asn_list", &cond.asn_list),
        ("remote_domain_lists", &cond.remote_domain_lists),
        ("remote_subnet_lists", &cond.remote_subnet_lists),
        ("geoip_codes", &cond.geoip_codes),
        ("geosite_codes", &cond.geosite_codes),
        ("client_ips", &cond.client_ips),
        ("exclude_client_ips", &cond.exclude_client_ips),
        ("ports", &cond.ports),
        ("source_ports", &cond.source_ports),
        ("exclude_ports", &cond.exclude_ports),
        ("protocol", &cond.protocol),
        ("excluded_protocol", &cond.excluded_protocol),
        ("dscp", &cond.dscp),
        ("rule_set", &cond.rule_set),
        ("rule_set_with_subnets", &cond.rule_set_with_subnets),
        ("domain_ip_lists", &cond.domain_ip_lists),
        ("fully_routed_ips", &cond.fully_routed_ips),
        ("source_macs", &cond.source_macs),
        ("source_hostnames", &cond.source_hostnames),
        ("source_inbounds", &cond.source_inbounds),
        ("clash_modes", &cond.clash_modes),
        ("source_policies", &cond.source_policies),
    ];

    for (name, slice) in list_fields {
        let tokens = normalize_sig_tokens(slice.iter().map(String::as_str));
        if !tokens.is_empty() {
            has_rule_content = true;
            parts.push((name, tokens));
        }
    }

    for (name, raw) in [
        ("l4_proto", cond.l4_proto.as_str()),
        ("time_window", cond.time_window.as_str()),
        ("override_address", cond.override_address.as_str()),
        ("udp_timeout", cond.udp_timeout.as_str()),
    ] {
        let tokens = normalize_sig_tokens([raw]);
        if !tokens.is_empty() {
            has_rule_content = true;
            parts.push((name, tokens));
        }
    }

    let gmode = cond.geoip_mode.trim().to_ascii_lowercase();
    if !cond.geoip_codes.is_empty() || (!gmode.is_empty() && gmode != "include") {
        let eff_gmode = if gmode.is_empty() {
            "include".to_string()
        } else {
            gmode
        };
        parts.push(("geoip_mode", vec![eff_gmode]));
    }

    parts.push((
        "community_subnets",
        vec![if cond.community_subnets { "1" } else { "0" }.to_string()],
    ));

    if cond.invert {
        has_rule_content = true;
        parts.push(("invert", vec!["1".to_string()]));
    }

    if !has_rule_content {
        return None;
    }

    serde_json::to_string(&parts).ok()
}

pub(super) fn cond_uf_find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

pub(super) fn cond_uf_union(parent: &mut [usize], a: usize, b: usize) {
    let ra = cond_uf_find(parent, a);
    let rb = cond_uf_find(parent, b);
    if ra == rb {
        return;
    }
    if ra < rb {
        parent[rb] = ra;
    } else {
        parent[ra] = rb;
    }
}

pub(super) fn is_cond_expr_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

pub(super) fn replace_condition_expression_ids(
    expr: &str,
    id_remap: &HashMap<String, String>,
) -> String {
    let mut out = String::with_capacity(expr.len());
    let mut ident_start: Option<usize> = None;

    for (idx, ch) in expr.char_indices() {
        if is_cond_expr_ident_char(ch) {
            if ident_start.is_none() {
                ident_start = Some(idx);
            }
        } else {
            if let Some(start) = ident_start.take() {
                let ident = &expr[start..idx];
                if let Some(mapped) = id_remap.get(ident) {
                    out.push_str(mapped);
                } else {
                    out.push_str(ident);
                }
            }
            out.push(ch);
        }
    }

    if let Some(start) = ident_start {
        let ident = &expr[start..];
        if let Some(mapped) = id_remap.get(ident) {
            out.push_str(mapped);
        } else {
            out.push_str(ident);
        }
    }

    out
}

pub(super) fn remap_cond_ref_vec(
    items: Vec<String>,
    id_remap: &HashMap<String, String>,
) -> Vec<String> {
    let mut out = Vec::with_capacity(items.len());
    let mut seen = std::collections::HashSet::with_capacity(items.len());
    for item in items {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mapped = id_remap.get(trimmed).map(String::as_str).unwrap_or(trimmed);
        if seen.insert(mapped.to_string()) {
            out.push(mapped.to_string());
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConditionBoolExpr {
    Cond(String),
    Not(Box<ConditionBoolExpr>),
    And(Vec<ConditionBoolExpr>),
    Or(Vec<ConditionBoolExpr>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CondBoolToken {
    LParen,
    RParen,
    And,
    Or,
    Not,
    Ident(String),
}

pub(super) fn tokenize_condition_bool_expr(raw: &str) -> Option<Vec<CondBoolToken>> {
    let mut tokens = Vec::new();
    let mut chars = raw.char_indices().peekable();
    while let Some(&(idx, ch)) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        match ch {
            '(' => {
                chars.next();
                tokens.push(CondBoolToken::LParen);
            }
            ')' => {
                chars.next();
                tokens.push(CondBoolToken::RParen);
            }
            '!' => {
                chars.next();
                tokens.push(CondBoolToken::Not);
            }
            '&' => {
                chars.next();
                if chars.peek().is_some_and(|&(_, next)| next == '&') {
                    chars.next();
                }
                tokens.push(CondBoolToken::And);
            }
            '|' => {
                chars.next();
                if chars.peek().is_some_and(|&(_, next)| next == '|') {
                    chars.next();
                }
                tokens.push(CondBoolToken::Or);
            }
            c if is_cond_expr_ident_char(c) => {
                let start = idx;
                let mut end = idx + c.len_utf8();
                chars.next();
                while let Some(&(next_idx, next_ch)) = chars.peek() {
                    if is_cond_expr_ident_char(next_ch) {
                        end = next_idx + next_ch.len_utf8();
                        chars.next();
                    } else {
                        break;
                    }
                }
                let word = &raw[start..end];
                if word.eq_ignore_ascii_case("and") {
                    tokens.push(CondBoolToken::And);
                } else if word.eq_ignore_ascii_case("or") {
                    tokens.push(CondBoolToken::Or);
                } else if word.eq_ignore_ascii_case("not") {
                    tokens.push(CondBoolToken::Not);
                } else {
                    tokens.push(CondBoolToken::Ident(word.to_string()));
                }
            }
            _ => return None,
        }
    }
    (!tokens.is_empty()).then_some(tokens)
}

pub fn parse_condition_bool_expr(raw: &str) -> Option<ConditionBoolExpr> {
    const MAX_EXPR_DEPTH: usize = 16;

    fn parse_or(
        tokens: &[CondBoolToken],
        pos: &mut usize,
        depth: usize,
    ) -> Option<ConditionBoolExpr> {
        if depth > MAX_EXPR_DEPTH {
            return None;
        }
        let first = parse_and(tokens, pos, depth)?;
        let mut items = vec![first];
        while tokens.get(*pos) == Some(&CondBoolToken::Or) {
            *pos += 1;
            items.push(parse_and(tokens, pos, depth)?);
        }
        if items.len() == 1 {
            items.pop()
        } else {
            Some(ConditionBoolExpr::Or(items))
        }
    }

    fn parse_and(
        tokens: &[CondBoolToken],
        pos: &mut usize,
        depth: usize,
    ) -> Option<ConditionBoolExpr> {
        if depth > MAX_EXPR_DEPTH {
            return None;
        }
        let first = parse_unary(tokens, pos, depth)?;
        let mut items = vec![first];
        while tokens.get(*pos) == Some(&CondBoolToken::And) {
            *pos += 1;
            items.push(parse_unary(tokens, pos, depth)?);
        }
        if items.len() == 1 {
            items.pop()
        } else {
            Some(ConditionBoolExpr::And(items))
        }
    }

    fn parse_unary(
        tokens: &[CondBoolToken],
        pos: &mut usize,
        depth: usize,
    ) -> Option<ConditionBoolExpr> {
        if depth > MAX_EXPR_DEPTH {
            return None;
        }
        match tokens.get(*pos)? {
            CondBoolToken::Not => {
                *pos += 1;
                let inner = parse_unary(tokens, pos, depth + 1)?;
                Some(ConditionBoolExpr::Not(Box::new(inner)))
            }
            CondBoolToken::LParen => {
                *pos += 1;
                let inner = parse_or(tokens, pos, depth + 1)?;
                if tokens.get(*pos) != Some(&CondBoolToken::RParen) {
                    return None;
                }
                *pos += 1;
                Some(inner)
            }
            CondBoolToken::Ident(id) => {
                *pos += 1;
                Some(ConditionBoolExpr::Cond(id.clone()))
            }
            _ => None,
        }
    }

    let tokens = tokenize_condition_bool_expr(raw.trim())?;
    let mut pos = 0usize;
    let expr = parse_or(&tokens, &mut pos, 0)?;
    (pos == tokens.len()).then_some(expr)
}

impl RouterStoreData {
    pub fn seed_defaults(&mut self) {
        if self.conditions.is_empty() {
            self.conditions.push(TrafficCondition {
                id: "cond_media".to_string(),
                enabled: true,
                name: "YouTube & Media".to_string(),
                condition_type: "atomic".to_string(),
                community_lists: vec!["youtube".to_string(), "discord".to_string()],
                domains: vec!["googlevideo.com".to_string(), "ytimg.com".to_string()],
                ..Default::default()
            });
            self.conditions.push(TrafficCondition {
                id: "cond_ai".to_string(),
                enabled: true,
                name: "AI & Cloud Services".to_string(),
                condition_type: "atomic".to_string(),
                community_lists: vec![
                    "openai".to_string(),
                    "anthropic".to_string(),
                    "google_ai".to_string(),
                ],
                ..Default::default()
            });
        }
        if self.outbound_sources.is_empty() {
            self.outbound_sources.push(OutboundSource {
                id: "src_adaptive_desync".to_string(),
                enabled: true,
                name: "Adaptive Desync 2.0".to_string(),
                source_type: "desync".to_string(),
                desync_preset: "adaptive".to_string(),
                desync_auto_tune: true,
                ..Default::default()
            });
        }
        if self.balancers.is_empty() {
            self.balancers.push(BalancerConfig {
                id: "bal_fastest".to_string(),
                enabled: true,
                name: "Fastest Node (URLTest)".to_string(),
                balancer_type: "urltest".to_string(),
                mode: "least_test".to_string(),
                testing_url: "https://www.gstatic.com/generate_204".to_string(),
                check_interval: 180,
                tolerance: 50,
                sticky_hash: String::new(),
                passive_check: true,
                interrupt_exist_connections: false,
                active_check_interval: "15s".to_string(),
                check_timeout: "2s".to_string(),
                recovery_check_interval: "30s".to_string(),
                fastest_check_interval: "10m".to_string(),
                ..Default::default()
            });
        }
        if self.sections.is_empty() {
            self.sections.push(RoutingSection {
                id: "sec_media_desync".to_string(),
                enabled: true,
                label: "Media Adaptive Desync".to_string(),
                connection_type: "desync".to_string(),
                action: "desync".to_string(),
                condition_refs: vec!["cond_media".to_string()],
                condition_operator: "or".to_string(),
                outbound_source_refs: vec!["src_adaptive_desync".to_string()],
                ..Default::default()
            });
        }
    }

    /// Remove all dangling references to a deleted routing section ID across the store.
    pub fn cleanup_dangling_section_refs(&mut self, removed_id: &str) {
        let target = removed_id.trim();
        if target.is_empty() {
            return;
        }
        for sec in &mut self.sections {
            if sec.outbound_detour_section.trim() == target {
                sec.outbound_detour_section.clear();
                sec.outbound_detour_enabled = false;
            }
            if sec.dns_detour_section.trim() == target {
                sec.dns_detour_section.clear();
            }
            sec.mode_overrides
                .retain(|ov| ov.target_section_id.trim() != target);
        }
        for bal in &mut self.balancers {
            if bal.fallback_section.trim() == target {
                bal.fallback_section.clear();
            }
        }
        for src in &mut self.outbound_sources {
            if src.download_via_proxy_section.trim() == target {
                src.download_via_proxy_section.clear();
            }
            if src.outbound_detour_section.trim() == target {
                src.outbound_detour_section.clear();
            }
        }
        #[cfg(feature = "server-inbounds")]
        for srv in &mut self.servers {
            if srv.routing_section.trim() == target {
                srv.routing_section.clear();
            }
        }
        #[cfg(feature = "tg-bot")]
        if self.telegram.bot_proxy_section.trim() == target {
            self.telegram.bot_proxy_section.clear();
        }
        for field in [
            &mut self.settings.default_tunnel_section,
            &mut self.settings.route_router_traffic_section,
            &mut self.settings.dns_detour_section,
            &mut self.settings.smart_detect_section,
            &mut self.settings.download_lists_via_proxy_section,
            &mut self.settings.download_components_via_proxy_section,
            &mut self.settings.warp_proxy_section,
        ] {
            if field.trim() == target {
                field.clear();
            }
        }
        for prof in &mut self.settings.routing_profiles {
            if prof.default_tunnel_section.trim() == target {
                prof.default_tunnel_section.clear();
            }
        }
    }

    pub(super) fn mark_legacy_uci_imported(&mut self) {
        if !self
            .applied_migrations
            .iter()
            .any(|m| m == LEGACY_UCI_IMPORTED_MIGRATION)
        {
            self.applied_migrations
                .push(LEGACY_UCI_IMPORTED_MIGRATION.to_string());
        }
    }

    pub(super) fn is_seeded_default_store(&self) -> bool {
        self.sections.len() == 1
            && self.sections[0].id == "sec_media_desync"
            && self.servers.is_empty()
            && self.outbound_sources.len() == 1
            && self.outbound_sources[0].id == "src_adaptive_desync"
    }

    /// Apply one-shot probe interval relaxation (`relax_probe_intervals_v1`) idempotently.
    /// Returns `true` when `applied_migrations` was updated so callers can persist the marker.
    pub fn apply_relax_probe_intervals_v1(&mut self) -> bool {
        const MIGRATION_ID: &str = "relax_probe_intervals_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }
        if matches!(
            self.settings.dns_check_interval.trim(),
            "10s" | "10" | "15s" | "15"
        ) {
            self.settings.dns_check_interval = "30s".to_string();
        }
        if self.settings.ai_proxy_health_interval == 30 {
            self.settings.ai_proxy_health_interval = 60;
        }
        if self.settings.ai_dns_interval == 60 {
            self.settings.ai_dns_interval = 180;
        }
        for bal in &mut self.balancers {
            if matches!(bal.active_check_interval.trim(), "5s" | "5") {
                bal.active_check_interval = "15s".to_string();
            }
            if matches!(bal.recovery_check_interval.trim(), "15s" | "15") {
                bal.recovery_check_interval = "30s".to_string();
            }
            if matches!(
                bal.urltest_active_check_interval.trim(),
                "5s" | "5" | "10s" | "10"
            ) {
                bal.urltest_active_check_interval = "30s".to_string();
            }
            if matches!(bal.check_interval, 5 | 10) {
                bal.check_interval = 30;
            }
        }
        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// Apply one-shot migration for `dns_intercept_all` and `webrtc_leak_protect`
    /// from legacy `'0'` default to `'auto'` (`fail_closed_auto_defaults`).
    pub fn apply_fail_closed_auto_defaults(&mut self) -> bool {
        const MIGRATION_ID: &str = "fail_closed_auto_defaults";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }
        if !self.settings.dns_intercept_all {
            self.settings.dns_intercept_all_mode = "auto".to_string();
        }
        if !self.settings.webrtc_leak_protect {
            self.settings.webrtc_leak_protect_mode = "auto".to_string();
        }
        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// One-shot migration enabling `selective_tproxy` by default so direct LAN/WAN
    /// traffic (including game console STUN/P2P UDP for NAT Type 2) stays on native
    /// kernel forwarding and preserves Flow Offloading unless explicitly disabled.
    pub fn apply_selective_tproxy_default_v1(&mut self) -> bool {
        const MIGRATION_ID: &str = "selective_tproxy_default_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }
        self.settings.selective_tproxy = true;
        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// One-shot migration disabling `luci_launcher_auto_open` on upgraded installs
    /// so visiting Services -> Tachyon in LuCI shows the manual launch page instead
    /// of popping open a new tab automatically.
    pub fn apply_disable_luci_launcher_auto_open_v1(&mut self) -> bool {
        const MIGRATION_ID: &str = "disable_luci_launcher_auto_open_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }
        self.settings.luci_launcher_auto_open = false;
        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// Apply one-shot migration for AI rule-sets (`ai_lists_1_8`):
    /// - Add `qwen` and `kimi` when a proxy section or proxy-only condition has >=2
    ///   per-provider AI lists and no `ai_all`.
    /// - Add `google_services` when absent everywhere and `google_ai` + (`ai_all` or
    ///   >=2 AI lists) are present (including split across proxy-only conditions).
    pub fn apply_ai_lists_1_8(&mut self) -> bool {
        const MIGRATION_ID: &str = "ai_lists_1_8";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }

        const NON_PROXY_ACTIONS: [&str; 5] = ["direct", "bypass", "block", "dns", "hosts"];
        const PER_PROVIDER_AI_LISTS: [&str; 14] = [
            "openai",
            "anthropic",
            "google_ai",
            "xai",
            "openrouter",
            "cursor",
            "perplexity",
            "copilot",
            "deepseek",
            "midjourney",
            "elevenlabs",
            "ai_video",
            "ai_cloud_gpu",
            "huggingface",
        ];

        fn collect_cond_refs_recursive(
            conds: &[TrafficCondition],
            cond_idx_by_id: &HashMap<&str, usize>,
            refs: &[String],
            visited: &mut HashSet<String>,
        ) {
            for cname in refs {
                let cname = cname.trim();
                if cname.is_empty() || !visited.insert(cname.to_string()) {
                    continue;
                }
                if let Some(&idx) = cond_idx_by_id.get(cname) {
                    collect_cond_refs_recursive(
                        conds,
                        cond_idx_by_id,
                        &conds[idx].children,
                        visited,
                    );
                }
            }
        }

        fn update_target_lists(lists: &mut Vec<String>, has_google_services_anywhere: &mut bool) {
            let has_ai_all = lists.iter().any(|x| x == "ai_all");
            let has_google_ai = lists.iter().any(|x| x == "google_ai");
            let provider_count = PER_PROVIDER_AI_LISTS
                .iter()
                .filter(|&&k| lists.iter().any(|x| x == k))
                .count();

            if !has_ai_all && provider_count >= 2 {
                if !lists.iter().any(|x| x == "qwen") {
                    lists.push("qwen".to_string());
                }
                if !lists.iter().any(|x| x == "kimi") {
                    lists.push("kimi".to_string());
                }
            }

            if !*has_google_services_anywhere
                && has_google_ai
                && (has_ai_all || provider_count >= 2)
                && !lists.iter().any(|x| x == "google_services")
            {
                lists.push("google_services".to_string());
                *has_google_services_anywhere = true;
            }
        }

        let mut has_google_services_anywhere = self
            .conditions
            .iter()
            .any(|c| c.community_lists.iter().any(|x| x == "google_services"))
            || self
                .sections
                .iter()
                .any(|s| s.community_lists.iter().any(|x| x == "google_services"));

        let cond_idx_by_id: HashMap<&str, usize> = self
            .conditions
            .iter()
            .enumerate()
            .filter_map(|(idx, c)| {
                let id = c.id.trim();
                (!id.is_empty()).then_some((id, idx))
            })
            .collect();

        let mut cond_in_proxy: HashSet<String> = HashSet::new();
        let mut cond_in_non_proxy: HashSet<String> = HashSet::new();
        let mut proxy_sec_indices: Vec<usize> = Vec::new();

        for (sec_idx, sec) in self.sections.iter().enumerate() {
            let act_raw = if !sec.action.trim().is_empty() {
                sec.action.trim().to_ascii_lowercase()
            } else {
                sec.connection_type.trim().to_ascii_lowercase()
            };
            let is_non_proxy = NON_PROXY_ACTIONS.contains(&act_raw.as_str());
            let mut refs_map = HashSet::new();
            collect_cond_refs_recursive(
                &self.conditions,
                &cond_idx_by_id,
                &sec.condition_refs,
                &mut refs_map,
            );
            for cname in refs_map {
                if is_non_proxy {
                    cond_in_non_proxy.insert(cname);
                } else {
                    cond_in_proxy.insert(cname);
                }
            }
            if !is_non_proxy {
                proxy_sec_indices.push(sec_idx);
            }
        }

        for &sec_idx in &proxy_sec_indices {
            if !self.sections[sec_idx].community_lists.is_empty() {
                update_target_lists(
                    &mut self.sections[sec_idx].community_lists,
                    &mut has_google_services_anywhere,
                );
            }
        }
        for cond in &mut self.conditions {
            let cname = cond.id.trim();
            if !cname.is_empty()
                && cond_in_proxy.contains(cname)
                && !cond_in_non_proxy.contains(cname)
                && !cond.community_lists.is_empty()
            {
                update_target_lists(&mut cond.community_lists, &mut has_google_services_anywhere);
            }
        }

        // Handle proxy sections whose `ai_all` and `google_ai` live in separate proxy-only conditions.
        if !has_google_services_anywhere {
            let cond_idx_by_id_owned: HashMap<String, usize> = self
                .conditions
                .iter()
                .enumerate()
                .filter_map(|(idx, c)| {
                    let id = c.id.trim().to_string();
                    (!id.is_empty()).then_some((id, idx))
                })
                .collect();
            for &sec_idx in &proxy_sec_indices {
                if has_google_services_anywhere {
                    break;
                }
                let mut refs_map = HashSet::new();
                collect_cond_refs_recursive(
                    &self.conditions,
                    &cond_idx_by_id_owned
                        .iter()
                        .map(|(k, &v)| (k.as_str(), v))
                        .collect(),
                    &self.sections[sec_idx].condition_refs,
                    &mut refs_map,
                );
                let mut combined: Vec<String> = self.sections[sec_idx].community_lists.clone();
                enum GoogleTarget {
                    Section(usize),
                    Condition(usize),
                }
                let mut google_target = self.sections[sec_idx]
                    .community_lists
                    .iter()
                    .any(|x| x == "google_ai")
                    .then_some(GoogleTarget::Section(sec_idx));

                let mut sorted_refs: Vec<String> = refs_map.into_iter().collect();
                sorted_refs.sort();
                for cname in sorted_refs {
                    if let Some(&c_idx) = cond_idx_by_id_owned.get(&cname) {
                        combined.extend(self.conditions[c_idx].community_lists.iter().cloned());
                        if google_target.is_none()
                            && cond_in_proxy.contains(&cname)
                            && !cond_in_non_proxy.contains(&cname)
                            && self.conditions[c_idx]
                                .community_lists
                                .iter()
                                .any(|x| x == "google_ai")
                        {
                            google_target = Some(GoogleTarget::Condition(c_idx));
                        }
                    }
                }
                if combined.iter().any(|x| x == "ai_all")
                    && combined.iter().any(|x| x == "google_ai")
                    && let Some(target) = google_target
                {
                    let lists = match target {
                        GoogleTarget::Section(idx) => &mut self.sections[idx].community_lists,
                        GoogleTarget::Condition(idx) => &mut self.conditions[idx].community_lists,
                    };
                    if !lists.iter().any(|x| x == "google_services") {
                        lists.push("google_services".to_string());
                        has_google_services_anywhere = true;
                    }
                }
            }
        }

        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// One-shot migration: strip redundant `user_domains` copied onto composite conditions
    /// (`all` / `any` / `not` / `composite` with non-empty `children` or `expression`) when every
    /// section referencing that condition already includes all of those domains in its own
    /// `user_domains` / `domains`.
    ///
    /// Legacy UI and domain-add paths mirrored a section's `user_domains` onto its first
    /// `condition_refs` entry even when that condition was composite. Once `build_condition_rule`
    /// began intersecting parent criteria with child branches via logical `and`, that redundant
    /// copy silently blocked child branches whose domains were not in the copied parent list.
    ///
    /// Intentional parent criteria (domains NOT duplicated on the referencing section) are
    /// preserved untouched.
    pub fn apply_strip_redundant_composite_parent_domains_v1(&mut self) -> bool {
        const MIGRATION_ID: &str = "strip_redundant_composite_parent_domains_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }

        fn normalize_domain_tokens(items: &[String]) -> Vec<String> {
            items
                .iter()
                .flat_map(|raw| raw.split(|c: char| c.is_whitespace() || c == ',' || c == ';'))
                .map(|tok| tok.trim().to_ascii_lowercase())
                .filter(|tok| !tok.is_empty())
                .collect()
        }

        fn section_references_condition(sec: &RoutingSection, cid: &str) -> bool {
            if sec.condition_refs.iter().any(|r| r.trim() == cid) {
                return true;
            }
            if !sec.condition_expression.trim().is_empty()
                && sec
                    .condition_expression
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .any(|tok| tok == cid)
            {
                return true;
            }
            sec.condition_refs.is_empty()
                && sec.condition_expression.trim().is_empty()
                && format!("cond_{}", sec.id) == cid
        }

        let section_domain_sets: Vec<(&RoutingSection, std::collections::HashSet<String>)> = self
            .sections
            .iter()
            .map(|sec| {
                let mut set = std::collections::HashSet::new();
                for tok in normalize_domain_tokens(&sec.user_domains) {
                    set.insert(tok);
                }
                for tok in normalize_domain_tokens(&sec.domains) {
                    set.insert(tok);
                }
                (sec, set)
            })
            .collect();

        for cond in &mut self.conditions {
            let has_nested = cond.children.iter().any(|c| !c.trim().is_empty())
                || !cond.expression.trim().is_empty();
            if !cond.is_composite()
                || !has_nested
                || (cond.user_domains.is_empty() && cond.domains.is_empty())
            {
                continue;
            }

            let mut matched_sections = 0usize;
            let mut matched_sets: Vec<&std::collections::HashSet<String>> = Vec::new();
            for (sec, sec_tokens) in &section_domain_sets {
                if section_references_condition(sec, &cond.id) {
                    matched_sections += 1;
                    matched_sets.push(sec_tokens);
                }
            }
            if matched_sections == 0 {
                continue;
            }

            if !cond.user_domains.is_empty() {
                let tok = normalize_domain_tokens(&cond.user_domains);
                if !tok.is_empty()
                    && matched_sets
                        .iter()
                        .all(|sec_tokens| tok.iter().all(|t| sec_tokens.contains(t)))
                {
                    cond.user_domains.clear();
                }
            }
            if !cond.domains.is_empty() {
                let tok = normalize_domain_tokens(&cond.domains);
                if !tok.is_empty()
                    && matched_sets
                        .iter()
                        .all(|sec_tokens| tok.iter().all(|t| sec_tokens.contains(t)))
                {
                    cond.domains.clear();
                }
            }
        }

        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// One-shot migration: separate explicit `domain`/`domains` from auto-detected `user_domains`
    /// on conditions and sections while preserving inline `//` comments in `config_sections.json`.
    pub fn apply_separate_condition_domains_v1(
        &mut self,
        sections_json_path: Option<&Path>,
    ) -> bool {
        const MIGRATION_ID: &str = "separate_condition_domains_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }

        fn deduplicate_pair(
            domains: &mut Vec<String>,
            user_domains: &mut Vec<String>,
            mut obj: Option<&mut serde_json::Map<String, Value>>,
        ) -> bool {
            let mut json_dirty = false;
            if let Some(ref map) = obj {
                for tok in extract_explicit_domain_tokens_from_json_obj(map) {
                    if !domains.iter().any(|d| d.eq_ignore_ascii_case(&tok)) {
                        domains.push(tok);
                    }
                }
            }
            if !domains.is_empty() {
                let explicit_keys: std::collections::HashSet<String> = domains
                    .iter()
                    .map(|d| norm_domain_compare_key(d))
                    .filter(|k| !k.is_empty())
                    .collect();
                if !user_domains.is_empty() {
                    let before_len = user_domains.len();
                    user_domains.retain(|u| !explicit_keys.contains(&norm_domain_compare_key(u)));
                    if let Some(map) = obj.as_deref_mut()
                        && (user_domains.len() != before_len
                            || (user_domains.is_empty() && map.contains_key("user_domains")))
                    {
                        if user_domains.is_empty() {
                            json_dirty |= map.remove("user_domains").is_some();
                        } else {
                            map.insert("user_domains".to_string(), json!(user_domains));
                            json_dirty = true;
                        }
                    }
                } else if let Some(map) = obj
                    && let Some(raw_ud) = map.get("user_domains")
                {
                    let cleaned = clean_domain_tokens_from_json_value(raw_ud);
                    let remaining: Vec<String> = cleaned
                        .into_iter()
                        .filter(|u| !explicit_keys.contains(&norm_domain_compare_key(u)))
                        .collect();
                    if remaining.is_empty() {
                        json_dirty |= map.remove("user_domains").is_some();
                    }
                }
            }
            json_dirty
        }

        let mut loaded_map = sections_json_path
            .filter(|p| p.exists())
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            });
        let mut json_dirty = false;

        for cond in &mut self.conditions {
            let obj_opt = loaded_map
                .as_mut()
                .and_then(|m| m.get_mut(&cond.id))
                .and_then(Value::as_object_mut);
            json_dirty |= deduplicate_pair(&mut cond.domains, &mut cond.user_domains, obj_opt);
        }
        for sec in &mut self.sections {
            let obj_opt = loaded_map
                .as_mut()
                .and_then(|m| m.get_mut(&sec.id))
                .and_then(Value::as_object_mut);
            json_dirty |= deduplicate_pair(&mut sec.domains, &mut sec.user_domains, obj_opt);
        }

        if json_dirty && let (Some(sec_path), Some(map)) = (sections_json_path, loaded_map) {
            let _ = crypto_gen::write_json_if_changed(sec_path, &Value::Object(map));
        }

        self.applied_migrations.push(MIGRATION_ID.to_string());
        true
    }

    /// One-shot migration (`section_condition_operator_default_or_v1`):
    /// - Switch sections with `< 2` condition_refs and `condition_operator == "and"` (or `""`) to `"or"`.
    /// - Switch sections with `>= 2` condition_refs, `condition_operator == "and"`, and empty
    ///   `condition_expression` to `"or"` when `>= 2` active referenced conditions contain only
    ///   destination criteria without source/L4 filters (preserving intentional `device AND dest`
    ///   or `TCP AND port` intersections).
    /// - Restore default `community_lists = ["openai", "anthropic", "google_ai"]` on `cond_ai`
    ///   (`name == "AI & Cloud Services"`) if all of its matchers, `children`, and `expression`
    ///   were wiped empty.
    pub fn apply_section_condition_operator_default_or_v1(&mut self) -> bool {
        self.apply_section_condition_operator_default_or_v1_with_json(None)
    }

    pub fn apply_section_condition_operator_default_or_v1_with_json(
        &mut self,
        sections_json_path: Option<&Path>,
    ) -> bool {
        const MIGRATION_ID: &str = "section_condition_operator_default_or_v1";
        if self.applied_migrations.iter().any(|m| m == MIGRATION_ID) {
            return false;
        }

        fn has_tokens(items: &[String]) -> bool {
            items.iter().any(|s| !s.trim().is_empty())
        }

        fn is_empty_builtin_cond_ai(cond: &TrafficCondition) -> bool {
            cond.id.trim() == "cond_ai"
                && cond.name.trim() == "AI & Cloud Services"
                && !cond.invert
                && !has_tokens(&cond.children)
                && cond.expression.trim().is_empty()
                && !has_tokens(&cond.community_lists)
                && !has_tokens(&cond.domains)
                && !cond
                    .domains_raw
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                && !has_tokens(&cond.user_domains)
                && !has_tokens(&cond.exclude_domains)
                && !has_tokens(&cond.user_subnets)
                && !cond
                    .user_subnets_raw
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                && !has_tokens(&cond.exclude_subnets)
                && !has_tokens(&cond.asn_list)
                && !has_tokens(&cond.remote_domain_lists)
                && !has_tokens(&cond.remote_subnet_lists)
                && !has_tokens(&cond.geoip_codes)
                && !has_tokens(&cond.geosite_codes)
                && !has_tokens(&cond.client_ips)
                && !has_tokens(&cond.exclude_client_ips)
                && !has_tokens(&cond.ports)
                && !has_tokens(&cond.source_ports)
                && !has_tokens(&cond.exclude_ports)
                && cond.l4_proto.trim().is_empty()
                && !has_tokens(&cond.protocol)
                && !has_tokens(&cond.excluded_protocol)
                && !has_tokens(&cond.dscp)
                && cond.time_window.trim().is_empty()
                && !has_tokens(&cond.rule_set)
                && !has_tokens(&cond.rule_set_with_subnets)
                && !has_tokens(&cond.domain_ip_lists)
                && !has_tokens(&cond.fully_routed_ips)
                && !has_tokens(&cond.source_macs)
                && !has_tokens(&cond.source_hostnames)
                && !has_tokens(&cond.source_inbounds)
                && !has_tokens(&cond.clash_modes)
        }

        fn is_dest_only_active_condition(cond: &TrafficCondition) -> bool {
            if !cond.enabled || cond.invert || cond.is_composite() {
                return false;
            }
            let has_dest = has_tokens(&cond.community_lists)
                || has_tokens(&cond.domains)
                || cond
                    .domains_raw
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                || has_tokens(&cond.user_domains)
                || has_tokens(&cond.rule_set)
                || has_tokens(&cond.remote_domain_lists)
                || has_tokens(&cond.rule_set_with_subnets)
                || has_tokens(&cond.domain_ip_lists)
                || has_tokens(&cond.remote_subnet_lists)
                || has_tokens(&cond.user_subnets)
                || cond
                    .user_subnets_raw
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                || has_tokens(&cond.geoip_codes)
                || has_tokens(&cond.geosite_codes);
            let has_source_or_l4 = has_tokens(&cond.client_ips)
                || has_tokens(&cond.exclude_client_ips)
                || has_tokens(&cond.source_macs)
                || has_tokens(&cond.source_hostnames)
                || has_tokens(&cond.fully_routed_ips)
                || has_tokens(&cond.ports)
                || has_tokens(&cond.source_ports)
                || has_tokens(&cond.exclude_ports)
                || !cond.l4_proto.trim().is_empty()
                || has_tokens(&cond.protocol)
                || has_tokens(&cond.excluded_protocol)
                || has_tokens(&cond.dscp)
                || has_tokens(&cond.clash_modes)
                || has_tokens(&cond.source_inbounds)
                || !cond.time_window.trim().is_empty();
            has_dest && !has_source_or_l4
        }

        let mut restored_cond_ai = false;
        for cond in &mut self.conditions {
            if is_empty_builtin_cond_ai(cond) {
                cond.community_lists = vec![
                    "openai".to_string(),
                    "anthropic".to_string(),
                    "google_ai".to_string(),
                ];
                restored_cond_ai = true;
            }
        }

        let cond_by_id: HashMap<&str, &TrafficCondition> = self
            .conditions
            .iter()
            .filter_map(|c| {
                let cid = c.id.trim();
                (!cid.is_empty()).then_some((cid, c))
            })
            .collect();

        let mut migrated_section_ids: Vec<String> = Vec::new();
        for sec in &mut self.sections {
            let op = sec.condition_operator.trim();
            let non_empty_refs: Vec<&str> = sec
                .condition_refs
                .iter()
                .map(|r| r.trim())
                .filter(|r| !r.is_empty())
                .collect();
            let should_switch_to_or = if non_empty_refs.len() < 2 {
                op.is_empty() || op.eq_ignore_ascii_case("and")
            } else if op.is_empty() {
                true
            } else if op.eq_ignore_ascii_case("and") && sec.condition_expression.trim().is_empty() {
                let dest_only_cnt = non_empty_refs
                    .iter()
                    .filter(|&&cid| {
                        cond_by_id
                            .get(cid)
                            .copied()
                            .is_some_and(is_dest_only_active_condition)
                    })
                    .count();
                dest_only_cnt >= 2
            } else {
                false
            };

            if should_switch_to_or {
                sec.condition_operator = "or".to_string();
                migrated_section_ids.push(sec.id.clone());
            }
        }

        self.applied_migrations.push(MIGRATION_ID.to_string());

        if let Some(sec_path) = sections_json_path
            && sec_path.exists()
            && let Ok(raw) = std::fs::read_to_string(sec_path)
            && let Ok(Value::Object(mut map)) = serde_json::from_str::<Value>(&raw)
        {
            let mut json_dirty = false;
            if restored_cond_ai
                && let Some(cond_obj) = map.get_mut("cond_ai").and_then(Value::as_object_mut)
            {
                cond_obj.insert(
                    "community_lists".to_string(),
                    json!(["openai", "anthropic", "google_ai"]),
                );
                json_dirty = true;
            }
            for sid in &migrated_section_ids {
                if let Some(sec_obj) = map.get_mut(sid).and_then(Value::as_object_mut) {
                    sec_obj.insert("condition_operator".to_string(), json!("or"));
                    json_dirty = true;
                }
            }
            if let Some(settings_obj) = map.get_mut("settings").and_then(Value::as_object_mut) {
                settings_obj.insert(
                    "applied_migrations".to_string(),
                    json!(self.applied_migrations),
                );
                json_dirty = true;
            }
            if json_dirty {
                let _ = crypto_gen::write_json_if_changed(sec_path, &Value::Object(map));
            }
        }

        true
    }

    /// Collapse duplicate cloned atomic `TrafficCondition` entries (`*_copy*`, `*_2*`, or
    /// matching `"<X> Rules"` labels with identical rule signatures) and rewrite condition
    /// references in sections and composite conditions using token-boundary matching.
    ///
    /// Returns the number of duplicate conditions removed.
    pub fn deduplicate_cloned_conditions(&mut self) -> usize {
        let n = self.conditions.len();
        if n < 2 {
            return 0;
        }

        let mut parent: Vec<usize> = (0..n).collect();
        let mut by_base_sig: HashMap<(String, String), Vec<usize>> = HashMap::new();
        let mut by_name_sig: HashMap<(String, String), Vec<usize>> = HashMap::new();

        for (idx, cond) in self.conditions.iter().enumerate() {
            let Some(sig) = condition_rule_signature(cond) else {
                continue;
            };
            let cid = cond.id.trim();
            if !cid.is_empty() {
                let base = condition_clone_base_id(cid);
                by_base_sig
                    .entry((base, sig.clone()))
                    .or_default()
                    .push(idx);
            }
            let cname = cond.name.trim();
            if cname.ends_with(" Rules") {
                by_name_sig
                    .entry((cname.to_string(), sig))
                    .or_default()
                    .push(idx);
            }
        }

        for indices in by_base_sig.values().chain(by_name_sig.values()) {
            if indices.len() > 1 {
                let first = indices[0];
                for &other in &indices[1..] {
                    cond_uf_union(&mut parent, first, other);
                }
            }
        }

        let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
        for idx in 0..n {
            let root = cond_uf_find(&mut parent, idx);
            groups.entry(root).or_default().push(idx);
        }

        let mut removed_mask = vec![false; n];
        let mut id_remap: HashMap<String, String> = HashMap::new();

        for mut members in groups.into_values() {
            if members.len() < 2 {
                continue;
            }
            members.sort_unstable();

            let canon_idx = members
                .iter()
                .copied()
                .find(|&idx| {
                    let cid = self.conditions[idx].id.trim();
                    !cid.is_empty() && cid == condition_clone_base_id(cid)
                })
                .unwrap_or(members[0]);

            let canon_id = self.conditions[canon_idx].id.trim().to_string();
            if canon_id.is_empty() {
                continue;
            }

            for &idx in &members {
                if idx == canon_idx {
                    continue;
                }
                let dup_id = self.conditions[idx].id.trim();
                if !dup_id.is_empty() && dup_id != canon_id {
                    id_remap.insert(dup_id.to_string(), canon_id.clone());
                }
                removed_mask[idx] = true;
            }
        }

        let before_len = self.conditions.len();
        if !removed_mask.iter().any(|&r| r) {
            return 0;
        }

        let mut idx = 0usize;
        self.conditions.retain(|_| {
            let keep = !removed_mask[idx];
            idx += 1;
            keep
        });
        let removed_count = before_len - self.conditions.len();

        if !id_remap.is_empty() {
            for sec in &mut self.sections {
                sec.condition_refs =
                    remap_cond_ref_vec(std::mem::take(&mut sec.condition_refs), &id_remap);
                if !sec.condition_expression.is_empty() {
                    sec.condition_expression =
                        replace_condition_expression_ids(&sec.condition_expression, &id_remap);
                }
            }
            for cond in &mut self.conditions {
                cond.children = remap_cond_ref_vec(std::mem::take(&mut cond.children), &id_remap);
                if !cond.expression.is_empty() {
                    cond.expression = replace_condition_expression_ids(&cond.expression, &id_remap);
                }
            }
        }

        removed_count
    }

    /// Import router configuration from explicit UCI paths (first readable non-empty wins)
    /// and load subscription node caches from `sub_cache_dir`.
    pub fn import_legacy_router_files_with_cache(
        &mut self,
        uci_paths: &[&Path],
        sub_cache_dir: &Path,
    ) -> usize {
        let raw = uci_paths.iter().find_map(|p| {
            std::fs::read_to_string(p)
                .ok()
                .filter(|s| !s.trim().is_empty())
        });
        let Some(raw) = raw else {
            return 0;
        };
        let blocks = parse_legacy_uci_blocks(&raw);
        let imported = self.import_from_blocks_with_cache(&blocks, sub_cache_dir);
        if imported > 0 {
            self.mark_legacy_uci_imported();
        }
        imported
    }

    /// Import router configuration from `primary` (`/etc/config/tachyon`), falling back to `backup`
    /// (`/etc/tachyon/backup-pre-2.0/tachyon.uci`) if the primary file is absent or empty.
    pub fn import_legacy_router_files_from(&mut self, primary: &Path, backup: &Path) -> usize {
        self.import_legacy_router_files_with_cache(
            &[primary, backup],
            Path::new("/etc/tachyon/subscription-cache"),
        )
    }

    /// Import existing router configuration from `/etc/config/tachyon` (with fallback to
    /// `/etc/tachyon/backup-pre-2.0/tachyon.uci`) and `/etc/tachyon/subscription-cache/*.json`
    /// into native `RouterStoreData` (`tachyon.json`) with zero runtime UCI dependency.
    pub fn import_legacy_router_files(&mut self) -> usize {
        self.import_legacy_router_files_from(
            Path::new("/etc/config/tachyon"),
            Path::new(LEGACY_UCI_BACKUP_PATH),
        )
    }
}
