//! Persistent compatibility matrix cache with differential TTLs and context invalidation.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::crypto_gen::{sha256_bytes_hex, write_bytes_with_mode_if_changed};

use super::super::types::{ServiceEvalRecord, read_bounded_non_symlink_text};
use super::{
    MAX_MATRIX_ENTRIES, STATUS_FAILED, STATUS_INSUFFICIENT, STATUS_NOT_TESTED, STATUS_PARTIAL,
    STATUS_REACHABLE_GENERIC, STATUS_STALE, STATUS_UNKNOWN, STATUS_UNTESTED, STATUS_VERIFIED,
};

/// Differential TTL per compatibility outcome so negative or uncertain results re-check quickly
/// instead of being poisoned for a full hour.
pub fn ttl_for_status(status: &str) -> i64 {
    match status.trim() {
        STATUS_VERIFIED => 3600,
        STATUS_REACHABLE_GENERIC => 1800,
        STATUS_PARTIAL => 900,
        STATUS_FAILED => 300,
        STATUS_INSUFFICIENT | STATUS_UNKNOWN => 60,
        _ => 0,
    }
}

/// True when a valid cached entry has elapsed >75% of its differential TTL.
pub fn is_near_stale(ev: &ServiceEvalRecord, now_unix: i64) -> bool {
    let ttl = ttl_for_status(&ev.status);
    if ttl <= 0 || ev.checked_unix <= 0 {
        return false;
    }
    let age = now_unix.saturating_sub(ev.checked_unix);
    age <= ttl && age > (ttl * 3) / 4
}

// ---------------------------------------------------------------------------
// Compatibility Matrix Store (TTL + context/core/params/colo invalidation)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MatrixEndpointEntry {
    pub transport: String,
    pub endpoint: String,
    #[serde(default)]
    pub colo: String,
    #[serde(default)]
    pub colo_country: String,
    #[serde(default)]
    pub exit_country: String,
    #[serde(default)]
    pub egress_ip_hash: String,
    #[serde(default)]
    pub network_context: String,
    #[serde(default)]
    pub core_version: String,
    #[serde(default)]
    pub transport_params_hash: String,
    #[serde(default)]
    pub services: HashMap<String, ServiceEvalRecord>,
}

#[derive(Debug, Clone)]
pub struct MatrixLookup<'a> {
    pub transport: &'a str,
    pub endpoint: &'a str,
    pub service_id: &'a str,
    pub network_context: &'a str,
    pub core_version: &'a str,
    pub params_hash: &'a str,
    pub observed_colo: &'a str,
    pub observed_exit_country: &'a str,
    pub observed_egress_ip_hash: &'a str,
}

#[derive(Debug, Default)]
pub struct CompatibilityMatrix {
    pub path: Option<PathBuf>,
    pub ttl_secs: i64,
    pub entries: HashMap<String, MatrixEndpointEntry>,
    pub corrupt_recovered: bool,
}

impl CompatibilityMatrix {
    pub fn load_or_empty(path: Option<PathBuf>, ttl_secs: i64) -> Self {
        let mut out = Self {
            path: path.clone(),
            ttl_secs,
            entries: HashMap::new(),
            corrupt_recovered: false,
        };
        if let Some(p) = path
            && std::fs::symlink_metadata(&p).is_ok()
        {
            match read_bounded_non_symlink_text(&p, 2 * 1024 * 1024) {
                Some(raw) => {
                    match crate::store::from_json_str_via_value::<
                        HashMap<String, MatrixEndpointEntry>,
                    >(&raw)
                    {
                        Ok(m) => out.entries = m,
                        Err(_) => {
                            out.entries.clear();
                            out.corrupt_recovered = true;
                        }
                    }
                }
                None => {
                    out.corrupt_recovered = true;
                }
            }
        }
        out
    }

    pub fn key_for(transport: &str, endpoint: &str) -> String {
        format!(
            "{}|{}",
            transport.trim().to_ascii_lowercase(),
            endpoint.trim()
        )
    }

    pub fn transport_params_hash_ext(
        protocol: &str,
        sni: &str,
        mtu: u16,
        i1: &str,
        awg_params: &str,
        dns_strategy: &str,
        extra: &str,
    ) -> String {
        let raw = format!("{protocol}|{sni}|{mtu}|{i1}|{awg_params}|{dns_strategy}|{extra}");
        sha256_bytes_hex(raw.as_bytes())[..16].to_string()
    }

    #[cfg(test)]
    pub fn transport_params_hash(protocol: &str, sni: &str, i1: &str) -> String {
        Self::transport_params_hash_ext(protocol, sni, 1280, i1, "", "", "")
    }

    pub fn effective_status(&self, query: &MatrixLookup<'_>, now_unix: i64) -> String {
        let k = Self::key_for(query.transport, query.endpoint);
        let Some(rec) = self.entries.get(&k) else {
            return STATUS_UNTESTED.to_string();
        };
        if (!query.network_context.is_empty() && rec.network_context != query.network_context)
            || (!query.core_version.is_empty() && rec.core_version != query.core_version)
            || (!query.params_hash.is_empty() && rec.transport_params_hash != query.params_hash)
        {
            return STATUS_STALE.to_string();
        }
        if !query.observed_colo.is_empty()
            && !rec.colo.is_empty()
            && !rec.colo.eq_ignore_ascii_case(query.observed_colo)
        {
            return STATUS_STALE.to_string();
        }
        if !query.observed_exit_country.is_empty()
            && !rec.exit_country.is_empty()
            && !rec
                .exit_country
                .eq_ignore_ascii_case(query.observed_exit_country)
        {
            return STATUS_STALE.to_string();
        }
        if !query.observed_egress_ip_hash.is_empty()
            && !rec.egress_ip_hash.is_empty()
            && rec.egress_ip_hash != query.observed_egress_ip_hash
        {
            return STATUS_STALE.to_string();
        }
        let Some(svc) = rec.services.get(query.service_id) else {
            return STATUS_UNTESTED.to_string();
        };
        let eff_ttl = if self.ttl_secs > 0 {
            ttl_for_status(&svc.status).min(self.ttl_secs)
        } else {
            ttl_for_status(&svc.status)
        };
        if eff_ttl <= 0
            || svc.checked_unix <= 0
            || now_unix.saturating_sub(svc.checked_unix) > eff_ttl
        {
            return STATUS_STALE.to_string();
        }
        svc.status.clone()
    }

    pub fn get_fresh_eval(
        &self,
        query: &MatrixLookup<'_>,
        profile_version: &str,
        now_unix: i64,
    ) -> Option<ServiceEvalRecord> {
        let eff = self.effective_status(query, now_unix);
        if matches!(
            eff.as_str(),
            STATUS_UNTESTED | STATUS_STALE | STATUS_NOT_TESTED | STATUS_UNKNOWN
        ) {
            return None;
        }
        let rec = self
            .entries
            .get(&Self::key_for(query.transport, query.endpoint))?;
        let ev = rec.services.get(query.service_id)?;
        if !profile_version.is_empty() && ev.profile_version != profile_version {
            return None;
        }
        Some(ev.clone())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        transport: &str,
        endpoint: &str,
        colo: &str,
        colo_country: &str,
        exit_country: &str,
        egress_ip_hash: &str,
        network_context: &str,
        core_version: &str,
        params_hash: &str,
        ev: ServiceEvalRecord,
    ) {
        let k = Self::key_for(transport, endpoint);
        if !self.entries.contains_key(&k) && self.entries.len() >= MAX_MATRIX_ENTRIES {
            let oldest_k = self
                .entries
                .iter()
                .min_by_key(|(_, e)| {
                    e.services
                        .values()
                        .map(|s| s.checked_unix)
                        .max()
                        .unwrap_or(0)
                })
                .map(|(ek, _)| ek.clone());
            if let Some(rm) = oldest_k {
                self.entries.remove(&rm);
            }
        }
        let entry = self
            .entries
            .entry(k)
            .or_insert_with(|| MatrixEndpointEntry {
                transport: transport.to_string(),
                endpoint: endpoint.to_string(),
                ..Default::default()
            });
        if !colo.is_empty() {
            entry.colo = colo.to_string();
        }
        if !colo_country.is_empty() {
            entry.colo_country = colo_country.to_string();
        }
        if !exit_country.is_empty() {
            entry.exit_country = exit_country.to_string();
        }
        if !egress_ip_hash.is_empty() {
            entry.egress_ip_hash = egress_ip_hash.to_string();
        }
        entry.network_context = network_context.to_string();
        entry.core_version = core_version.to_string();
        entry.transport_params_hash = params_hash.to_string();
        entry.services.insert(ev.service_id.clone(), ev);
    }

    pub fn prune_expired(&mut self, now_unix: i64) {
        self.entries.retain(|_, entry| {
            entry.services.retain(|_, svc| {
                let ttl = ttl_for_status(&svc.status);
                ttl > 0
                    && svc.checked_unix > 0
                    && now_unix.saturating_sub(svc.checked_unix) <= ttl * 2
            });
            !entry.services.is_empty()
        });
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let Some(ref path) = self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        if let Ok(meta) = std::fs::symlink_metadata(path)
            && meta.file_type().is_symlink()
        {
            anyhow::bail!("refusing to overwrite compatibility matrix symlink");
        }
        let raw = crate::store::to_json_vec_pretty_via_compact(&self.entries)?;
        write_bytes_with_mode_if_changed(path, &raw, 0o600)?;
        Ok(())
    }
}
