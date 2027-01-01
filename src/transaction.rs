//! 8-phase atomic Transaction Engine (`PLAN -> PREFLIGHT -> SNAPSHOT -> MUTATE -> VALIDATE -> ACTIVATE -> VERIFY -> COMMIT`),
//! Dry-Run Configuration Planner (`config_plan`), and Last Known Good (`known_good`) snapshot manager.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

/// Optimistic concurrency precondition verified under the commit lock and write lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitPrecondition {
    pub expected_generation: u64,
    pub expected_fingerprint: [u8; 32],
}

/// Returned when `AppState` changed concurrently between snapshot read and commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleTransactionError {
    pub expected_generation: u64,
    pub actual_generation: u64,
    pub fingerprint_matched: bool,
}

impl std::fmt::Display for StaleTransactionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Stale store transaction rejected (expected_gen={}, actual_gen={}, fingerprint_matched={})",
            self.expected_generation, self.actual_generation, self.fingerprint_matched
        )
    }
}

impl std::error::Error for StaleTransactionError {}

mod compact_fingerprint {
    use serde::Serialize;
    use serde::ser::{
        SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
        SerializeTupleStruct, SerializeTupleVariant, Serializer,
    };
    use sha2::{Digest as _, Sha256};

    const MAX_NESTED_ITEMS: usize = 64;
    const EDGE_ITEMS: usize = 32;
    const MAX_STR_BYTES: usize = 4096;
    const STR_EDGE_BYTES: usize = 1024;

    #[derive(Debug)]
    pub(super) struct HashSerError;

    impl std::fmt::Display for HashSerError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("fingerprint serialization failed")
        }
    }

    impl std::error::Error for HashSerError {}

    impl serde::ser::Error for HashSerError {
        fn custom<T: std::fmt::Display>(_msg: T) -> Self {
            Self
        }
    }

    pub(super) struct CompactHasher<'a> {
        pub(super) hasher: &'a mut Sha256,
    }

    impl CompactHasher<'_> {
        #[inline]
        fn feed_bounded_bytes(&mut self, tag: u8, bytes: &[u8]) {
            self.hasher.update([tag]);
            self.hasher.update((bytes.len() as u64).to_le_bytes());
            if bytes.len() <= MAX_STR_BYTES {
                self.hasher.update(bytes);
            } else {
                self.hasher.update(&bytes[..STR_EDGE_BYTES]);
                self.hasher.update(&bytes[bytes.len() - STR_EDGE_BYTES..]);
            }
        }
    }

    #[inline]
    fn should_include_item(idx: usize, len: Option<usize>) -> bool {
        match len {
            Some(n) if n <= MAX_NESTED_ITEMS => true,
            Some(n) => idx < EDGE_ITEMS || idx >= n.saturating_sub(EDGE_ITEMS),
            None => idx < MAX_NESTED_ITEMS,
        }
    }

    pub(super) struct CompactSeqHasher<'a> {
        hasher: &'a mut Sha256,
        len: Option<usize>,
        idx: usize,
    }

    impl SerializeSeq for CompactSeqHasher<'_> {
        type Ok = ();
        type Error = HashSerError;

        fn serialize_element<T: ?Sized + Serialize>(
            &mut self,
            value: &T,
        ) -> Result<(), Self::Error> {
            let include = should_include_item(self.idx, self.len);
            self.idx = self.idx.saturating_add(1);
            if include {
                value.serialize(&mut CompactHasher {
                    hasher: self.hasher,
                })?;
            }
            Ok(())
        }

        fn end(self) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x52]);
            self.hasher.update((self.idx as u64).to_le_bytes());
            Ok(())
        }
    }

    impl SerializeTuple for CompactSeqHasher<'_> {
        type Ok = ();
        type Error = HashSerError;

        fn serialize_element<T: ?Sized + Serialize>(
            &mut self,
            value: &T,
        ) -> Result<(), Self::Error> {
            SerializeSeq::serialize_element(self, value)
        }

        fn end(self) -> Result<Self::Ok, Self::Error> {
            SerializeSeq::end(self)
        }
    }

    impl SerializeTupleStruct for CompactSeqHasher<'_> {
        type Ok = ();
        type Error = HashSerError;

        fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
            SerializeSeq::serialize_element(self, value)
        }

        fn end(self) -> Result<Self::Ok, Self::Error> {
            SerializeSeq::end(self)
        }
    }

    impl SerializeTupleVariant for CompactSeqHasher<'_> {
        type Ok = ();
        type Error = HashSerError;

        fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
            SerializeSeq::serialize_element(self, value)
        }

        fn end(self) -> Result<Self::Ok, Self::Error> {
            SerializeSeq::end(self)
        }
    }

    pub(super) struct CompactMapHasher<'a> {
        hasher: &'a mut Sha256,
        len: Option<usize>,
        idx: usize,
        include_current: bool,
    }

    impl SerializeMap for CompactMapHasher<'_> {
        type Ok = ();
        type Error = HashSerError;

        fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
            self.include_current = should_include_item(self.idx, self.len);
            self.idx = self.idx.saturating_add(1);
            if self.include_current {
                key.serialize(&mut CompactHasher {
                    hasher: self.hasher,
                })?;
            }
            Ok(())
        }

        fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
            if self.include_current {
                value.serialize(&mut CompactHasher {
                    hasher: self.hasher,
                })?;
            }
            Ok(())
        }

        fn serialize_entry<K: ?Sized + Serialize, V: ?Sized + Serialize>(
            &mut self,
            key: &K,
            value: &V,
        ) -> Result<(), Self::Error> {
            let include = should_include_item(self.idx, self.len);
            self.idx = self.idx.saturating_add(1);
            if include {
                key.serialize(&mut CompactHasher {
                    hasher: self.hasher,
                })?;
                value.serialize(&mut CompactHasher {
                    hasher: self.hasher,
                })?;
            }
            Ok(())
        }

        fn end(self) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x54]);
            self.hasher.update((self.idx as u64).to_le_bytes());
            Ok(())
        }
    }

    pub(super) struct CompactStructHasher<'a> {
        hasher: &'a mut Sha256,
    }

    impl SerializeStruct for CompactStructHasher<'_> {
        type Ok = ();
        type Error = HashSerError;

        fn serialize_field<T: ?Sized + Serialize>(
            &mut self,
            key: &'static str,
            value: &T,
        ) -> Result<(), Self::Error> {
            // Skip oversized per-node JSON ASTs and raw URIs; structural node metadata + count are still hashed.
            if matches!(key, "outbound_json" | "raw_uri") {
                return Ok(());
            }
            self.hasher.update([0x55]);
            self.hasher.update((key.len() as u64).to_le_bytes());
            self.hasher.update(key.as_bytes());
            value.serialize(&mut CompactHasher {
                hasher: self.hasher,
            })
        }

        fn end(self) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x56]);
            Ok(())
        }
    }

    impl SerializeStructVariant for CompactStructHasher<'_> {
        type Ok = ();
        type Error = HashSerError;

        fn serialize_field<T: ?Sized + Serialize>(
            &mut self,
            key: &'static str,
            value: &T,
        ) -> Result<(), Self::Error> {
            SerializeStruct::serialize_field(self, key, value)
        }

        fn end(self) -> Result<Self::Ok, Self::Error> {
            SerializeStruct::end(self)
        }
    }

    impl<'a> Serializer for &'a mut CompactHasher<'_> {
        type Ok = ();
        type Error = HashSerError;
        type SerializeSeq = CompactSeqHasher<'a>;
        type SerializeTuple = CompactSeqHasher<'a>;
        type SerializeTupleStruct = CompactSeqHasher<'a>;
        type SerializeTupleVariant = CompactSeqHasher<'a>;
        type SerializeMap = CompactMapHasher<'a>;
        type SerializeStruct = CompactStructHasher<'a>;
        type SerializeStructVariant = CompactStructHasher<'a>;

        fn serialize_bool(self, v: bool) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x10, u8::from(v)]);
            Ok(())
        }

        fn serialize_i8(self, v: i8) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x11]);
            self.hasher.update(v.to_le_bytes());
            Ok(())
        }

        fn serialize_i16(self, v: i16) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x12]);
            self.hasher.update(v.to_le_bytes());
            Ok(())
        }

        fn serialize_i32(self, v: i32) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x13]);
            self.hasher.update(v.to_le_bytes());
            Ok(())
        }

        fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x14]);
            self.hasher.update(v.to_le_bytes());
            Ok(())
        }

        fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x21, v]);
            Ok(())
        }

        fn serialize_u16(self, v: u16) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x22]);
            self.hasher.update(v.to_le_bytes());
            Ok(())
        }

        fn serialize_u32(self, v: u32) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x23]);
            self.hasher.update(v.to_le_bytes());
            Ok(())
        }

        fn serialize_u64(self, v: u64) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x24]);
            self.hasher.update(v.to_le_bytes());
            Ok(())
        }

        fn serialize_f32(self, v: f32) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x31]);
            self.hasher.update(v.to_bits().to_le_bytes());
            Ok(())
        }

        fn serialize_f64(self, v: f64) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x32]);
            self.hasher.update(v.to_bits().to_le_bytes());
            Ok(())
        }

        fn serialize_char(self, v: char) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x33]);
            self.hasher.update((v as u32).to_le_bytes());
            Ok(())
        }

        fn serialize_str(self, v: &str) -> Result<Self::Ok, Self::Error> {
            self.feed_bounded_bytes(0x40, v.as_bytes());
            Ok(())
        }

        fn serialize_bytes(self, v: &[u8]) -> Result<Self::Ok, Self::Error> {
            self.feed_bounded_bytes(0x41, v);
            Ok(())
        }

        fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x00]);
            Ok(())
        }

        fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x01]);
            value.serialize(self)
        }

        fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x02]);
            Ok(())
        }

        fn serialize_unit_struct(self, name: &'static str) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x03]);
            self.hasher.update(name.as_bytes());
            Ok(())
        }

        fn serialize_unit_variant(
            self,
            _name: &'static str,
            variant_index: u32,
            variant: &'static str,
        ) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x04]);
            self.hasher.update(variant_index.to_le_bytes());
            self.hasher.update(variant.as_bytes());
            Ok(())
        }

        fn serialize_newtype_struct<T: ?Sized + Serialize>(
            self,
            name: &'static str,
            value: &T,
        ) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x05]);
            self.hasher.update(name.as_bytes());
            value.serialize(self)
        }

        fn serialize_newtype_variant<T: ?Sized + Serialize>(
            self,
            _name: &'static str,
            variant_index: u32,
            variant: &'static str,
            value: &T,
        ) -> Result<Self::Ok, Self::Error> {
            self.hasher.update([0x06]);
            self.hasher.update(variant_index.to_le_bytes());
            self.hasher.update(variant.as_bytes());
            value.serialize(self)
        }

        fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
            self.hasher.update([0x51]);
            self.hasher
                .update(len.map(|n| n as u64).unwrap_or(u64::MAX).to_le_bytes());
            Ok(CompactSeqHasher {
                hasher: self.hasher,
                len,
                idx: 0,
            })
        }

        fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
            self.serialize_seq(Some(len))
        }

        fn serialize_tuple_struct(
            self,
            _name: &'static str,
            len: usize,
        ) -> Result<Self::SerializeTupleStruct, Self::Error> {
            self.serialize_seq(Some(len))
        }

        fn serialize_tuple_variant(
            self,
            _name: &'static str,
            variant_index: u32,
            variant: &'static str,
            len: usize,
        ) -> Result<Self::SerializeTupleVariant, Self::Error> {
            self.hasher.update([0x50]);
            self.hasher.update(variant_index.to_le_bytes());
            self.hasher.update(variant.as_bytes());
            self.serialize_seq(Some(len))
        }

        fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
            self.hasher.update([0x53]);
            self.hasher
                .update(len.map(|n| n as u64).unwrap_or(u64::MAX).to_le_bytes());
            Ok(CompactMapHasher {
                hasher: self.hasher,
                len,
                idx: 0,
                include_current: true,
            })
        }

        fn serialize_struct(
            self,
            name: &'static str,
            len: usize,
        ) -> Result<Self::SerializeStruct, Self::Error> {
            self.hasher.update([0x55]);
            self.hasher.update(name.as_bytes());
            self.hasher.update((len as u64).to_le_bytes());
            Ok(CompactStructHasher {
                hasher: self.hasher,
            })
        }

        fn serialize_struct_variant(
            self,
            _name: &'static str,
            variant_index: u32,
            variant: &'static str,
            len: usize,
        ) -> Result<Self::SerializeStructVariant, Self::Error> {
            self.hasher.update([0x57]);
            self.hasher.update(variant_index.to_le_bytes());
            self.hasher.update(variant.as_bytes());
            self.hasher.update((len as u64).to_le_bytes());
            Ok(CompactStructHasher {
                hasher: self.hasher,
            })
        }
    }

    pub(super) fn feed_item<T: Serialize>(hasher: &mut Sha256, tag: u8, val: &T) {
        hasher.update([tag]);
        let _ = val.serialize(&mut CompactHasher { hasher });
    }

    pub(super) fn feed_slice<T: Serialize>(hasher: &mut Sha256, tag: u8, items: &[T]) {
        hasher.update([tag]);
        hasher.update((items.len() as u64).to_le_bytes());
        for item in items {
            hasher.update([0x7f]);
            let _ = item.serialize(&mut CompactHasher { hasher });
        }
    }
}

/// Compute a fast, bounded SHA-256 structural fingerprint of `RouterStoreData`.
///
/// Streams fields directly into SHA-256 without full-store JSON allocations, skips heavy
/// per-node `outbound_json` / `raw_uri` blobs, bounds large nested lists/strings, and uses
/// an order-independent commutative digest for `device_registry`.
pub fn compute_store_fingerprint(data: &RouterStoreData) -> [u8; 32] {
    let mut hasher = Sha256::new();
    compact_fingerprint::feed_item(&mut hasher, 0x01, &data.settings);
    compact_fingerprint::feed_slice(&mut hasher, 0x02, &data.sections);
    compact_fingerprint::feed_slice(&mut hasher, 0x03, &data.conditions);
    compact_fingerprint::feed_slice(&mut hasher, 0x04, &data.outbound_sources);
    compact_fingerprint::feed_slice(&mut hasher, 0x05, &data.balancers);
    compact_fingerprint::feed_slice(&mut hasher, 0x06, &data.outbound_groups);
    compact_fingerprint::feed_slice(&mut hasher, 0x07, &data.servers);
    compact_fingerprint::feed_slice(&mut hasher, 0x08, &data.profiles);
    compact_fingerprint::feed_slice(&mut hasher, 0x09, &data.schedules);
    compact_fingerprint::feed_item(&mut hasher, 0x0a, &data.guest_mode);
    compact_fingerprint::feed_item(&mut hasher, 0x0b, &data.telegram);
    compact_fingerprint::feed_slice(&mut hasher, 0x0c, &data.applied_migrations);

    hasher.update([0x0d]);
    hasher.update((data.device_registry.len() as u64).to_le_bytes());
    let mut reg_acc = [0u64; 4];
    for (k, meta) in &data.device_registry {
        let mut entry_hasher = Sha256::new();
        compact_fingerprint::feed_item(&mut entry_hasher, 0x0e, k);
        compact_fingerprint::feed_item(&mut entry_hasher, 0x0f, meta);
        let digest: [u8; 32] = entry_hasher.finalize().into();
        let (chunks, _) = digest.as_chunks::<8>();
        for (lane, chunk) in reg_acc.iter_mut().zip(chunks) {
            *lane = lane.wrapping_add(u64::from_le_bytes(*chunk));
        }
    }
    for lane in reg_acc {
        hasher.update(lane.to_le_bytes());
    }
    hasher.finalize().into()
}

fn verify_commit_precondition(
    state: &AppState,
    current: &RouterStoreData,
    pre: CommitPrecondition,
) -> anyhow::Result<()> {
    let actual_gen = state.store_generation();
    if actual_gen != pre.expected_generation {
        return Err(anyhow::Error::new(StaleTransactionError {
            expected_generation: pre.expected_generation,
            actual_generation: actual_gen,
            fingerprint_matched: false,
        }));
    }
    let fp_match = compute_store_fingerprint(current) == pre.expected_fingerprint;
    if !fp_match {
        return Err(anyhow::Error::new(StaleTransactionError {
            expected_generation: pre.expected_generation,
            actual_generation: actual_gen,
            fingerprint_matched: false,
        }));
    }
    Ok(())
}

use crate::config_gen;
use crate::crypto_gen;
use crate::store::{
    AppState, RouterStoreData, cidrs_overlap, parse_ipv4_cidr, parse_ipv6_cidr, unix_now_secs,
};

pub const LKG_OBSERVATION_WINDOW_SECS: u64 = 180;

static COMMIT_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

fn commit_lock() -> &'static tokio::sync::Mutex<()> {
    COMMIT_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn valid_cidr_with_slash_v4(raw: &str) -> bool {
    let s = raw.trim();
    s.contains('/') && parse_ipv4_cidr(s).is_some()
}

fn valid_cidr_with_slash_v6(raw: &str) -> bool {
    let s = raw.trim();
    s.contains('/') && parse_ipv6_cidr(s).is_some()
}

fn valid_bool_setting_text(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "0" | "1" | "true" | "false" | "yes" | "no" | "on" | "off"
    )
}

fn validate_fragment_range_value(
    raw: &str,
    min_val: u64,
    suffix_allowed: bool,
    holder_label: &str,
    field_name: &str,
    example: &str,
    errors: &mut Vec<String>,
) {
    let val = raw.trim();
    if val.is_empty() {
        return;
    }
    let clean = if suffix_allowed {
        val.strip_suffix("ms")
            .or_else(|| val.strip_suffix('s'))
            .unwrap_or(val)
    } else {
        val
    };
    let parsed = if let Some((lo_s, hi_s)) = clean.split_once('-') {
        if lo_s.is_empty()
            || hi_s.is_empty()
            || !lo_s.bytes().all(|b| b.is_ascii_digit())
            || !hi_s.bytes().all(|b| b.is_ascii_digit())
        {
            None
        } else {
            lo_s.parse::<u64>().ok().zip(hi_s.parse::<u64>().ok())
        }
    } else if clean.bytes().all(|b| b.is_ascii_digit()) {
        clean.parse::<u64>().ok().map(|n| (n, n))
    } else {
        None
    };

    let Some((lo, hi)) = parsed else {
        errors.push(format!(
            "{holder_label} has invalid {field_name} '{val}'. Expected e.g. '{example}'."
        ));
        return;
    };
    if lo < min_val || hi < lo {
        errors.push(format!(
            "{holder_label} has invalid {field_name} '{val}' (range bounds out of order)."
        ));
    }
}

fn validate_source_fragment_options(
    tls_fragment_mode: &str,
    tcp_fragment_length: &str,
    tcp_fragment_delay: &str,
    holder_label: &str,
    errors: &mut Vec<String>,
) {
    let mode = tls_fragment_mode.trim().to_ascii_lowercase();
    if !mode.is_empty()
        && !matches!(
            mode.as_str(),
            "tls_record" | "tls_fragment" | "tcp_fragment"
        )
    {
        errors.push(format!(
            "{holder_label} has invalid tls_fragment_mode '{mode}'. Expected tls_record, tls_fragment, or tcp_fragment."
        ));
    }
    validate_fragment_range_value(
        tcp_fragment_length,
        1,
        false,
        holder_label,
        "tcp_fragment_length",
        "20-60",
        errors,
    );
    validate_fragment_range_value(
        tcp_fragment_delay,
        0,
        true,
        holder_label,
        "tcp_fragment_delay",
        "0-2ms",
        errors,
    );
}

fn validate_local_ruleset_file(
    raw_ref: &str,
    owner_label: &str,
    field_name: &str,
    errors: &mut Vec<String>,
) {
    let clean = raw_ref.trim();
    if clean.is_empty()
        || config_gen::is_remote_ruleset_url(clean)
        || config_gen::is_community_list_token(clean)
        || !config_gen::is_local_ruleset_path(clean)
    {
        return;
    }

    let path = Path::new(clean);
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) => {
            errors.push(format!(
                "{owner_label} {field_name} references local rule-set '{clean}' which does not exist or is unreadable: {e}"
            ));
            return;
        }
    };
    let meta = match file.metadata() {
        Ok(m) => m,
        Err(e) => {
            errors.push(format!(
                "{owner_label} {field_name} local rule-set '{clean}' metadata could not be read: {e}"
            ));
            return;
        }
    };
    if !meta.is_file() {
        errors.push(format!(
            "{owner_label} {field_name} local rule-set '{clean}' is not a regular file"
        ));
        return;
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("json") => {
            if meta.len() == 0 {
                errors.push(format!(
                    "{owner_label} {field_name} local JSON rule-set '{clean}' is empty"
                ));
                return;
            }
            let parsed: Value = match serde_json::from_reader(std::io::BufReader::new(file)) {
                Ok(v) => v,
                Err(e) => {
                    errors.push(format!(
                        "{owner_label} {field_name} local JSON rule-set '{clean}' is invalid JSON: {e}"
                    ));
                    return;
                }
            };
            if !parsed
                .as_object()
                .is_some_and(|obj| obj.get("rules").is_some_and(Value::is_array))
            {
                errors.push(format!(
                    "{owner_label} {field_name} local JSON rule-set '{clean}' must be a JSON object containing a 'rules' array"
                ));
            }
        }
        Some("trs") | Some("tsr") => {
            if meta.len() == 0 {
                errors.push(format!(
                    "{owner_label} {field_name} local .trs rule-set '{clean}' is empty"
                ));
                return;
            }
            if meta.len() < 16 {
                errors.push(format!(
                    "{owner_label} {field_name} local .trs rule-set '{clean}' is truncated ({} bytes; expected >= 16 bytes with TRS/TSRS/TCRS header)",
                    meta.len()
                ));
                return;
            }
            let mut hdr = [0u8; 4];
            if let Err(e) = file.read_exact(&mut hdr) {
                errors.push(format!(
                    "{owner_label} {field_name} local .trs rule-set '{clean}' could not read header: {e}"
                ));
                return;
            }
            if !(hdr.starts_with(b"TRS") || hdr == *b"TSRS" || hdr == *b"TCRS") {
                errors.push(format!(
                    "{owner_label} {field_name} local .trs rule-set '{clean}' has invalid TRS magic/header"
                ));
            }
        }
        Some("srs") => {
            if meta.len() == 0 {
                errors.push(format!(
                    "{owner_label} {field_name} local .srs rule-set '{clean}' is empty"
                ));
                return;
            }
            if meta.len() < 16 {
                errors.push(format!(
                    "{owner_label} {field_name} local .srs rule-set '{clean}' is truncated ({} bytes; expected >= 16 bytes with SRS header)",
                    meta.len()
                ));
                return;
            }
            let mut hdr = [0u8; 4];
            if let Err(e) = file.read_exact(&mut hdr) {
                errors.push(format!(
                    "{owner_label} {field_name} local .srs rule-set '{clean}' could not read header: {e}"
                ));
                return;
            }
            if !hdr.starts_with(b"SRS") {
                errors.push(format!(
                    "{owner_label} {field_name} local .srs rule-set '{clean}' has invalid SRS magic/header"
                ));
            }
        }
        Some("txt") | Some("lst") => {
            let mut buf = String::new();
            if let Err(e) = file.read_to_string(&mut buf) {
                errors.push(format!(
                    "{owner_label} {field_name} local plain rule-set '{clean}' is not valid UTF-8 text: {e}"
                ));
            }
        }
        _ => {}
    }
}

fn validate_condition_local_rulesets<'a>(
    cond: &'a crate::store::TrafficCondition,
    cond_map: &HashMap<&'a str, &'a crate::store::TrafficCondition>,
    visited: &mut HashSet<&'a str>,
    errors: &mut Vec<String>,
) {
    if !cond.enabled || !visited.insert(cond.id.as_str()) {
        return;
    }
    let label = format!("Condition '{}'", cond.id);
    for r in &cond.rule_set {
        validate_local_ruleset_file(r, &label, "rule_set", errors);
    }
    for r in &cond.rule_set_with_subnets {
        validate_local_ruleset_file(r, &label, "rule_set_with_subnets", errors);
    }
    for child_id in &cond.children {
        if let Some(child) = cond_map.get(child_id.trim()).copied() {
            validate_condition_local_rulesets(child, cond_map, visited, errors);
        }
    }
}

fn validate_local_ruleset_paths(candidate: &RouterStoreData, errors: &mut Vec<String>) {
    let cond_map: HashMap<&str, &crate::store::TrafficCondition> = candidate
        .conditions
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();
    let mut visited_conds: HashSet<&str> = HashSet::new();

    for sec in candidate.sections.iter().filter(|s| s.enabled) {
        let label = format!("Section '{}'", sec.id);
        for r in &sec.rule_set_urls {
            validate_local_ruleset_file(r, &label, "rule_set_urls", errors);
        }
        for r in &sec.rule_set_with_subnets {
            validate_local_ruleset_file(r, &label, "rule_set_with_subnets", errors);
        }
        for cref in &sec.condition_refs {
            if let Some(cond) = cond_map.get(cref.trim()).copied() {
                validate_condition_local_rulesets(cond, &cond_map, &mut visited_conds, errors);
            }
        }
    }

    for cond in candidate.conditions.iter().filter(|c| c.enabled) {
        validate_condition_local_rulesets(cond, &cond_map, &mut visited_conds, errors);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigPlanReport {
    pub valid: bool,
    pub restart_impact: String,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    #[cfg(feature = "monitoring-full")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub route_warnings: Vec<crate::route_guard::RouteGuardFinding>,
    #[cfg(feature = "monitoring-full")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub route_regressions: Vec<crate::route_guard::RouteRegressionDiff>,
    pub summary: Value,
}

/// Validate semantic integrity of `RouterStoreData` (port collisions, dangling references,
/// rule shadowing, and server section cascade invariants) and return the compiled core JSON
/// when compilation succeeds so callers do not have to recompile the identical snapshot.
pub(crate) fn analyze_config_plan_with_compiled(
    candidate: &RouterStoreData,
) -> (ConfigPlanReport, Option<Value>) {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let cond_ids: HashSet<&str> = candidate.conditions.iter().map(|c| c.id.as_str()).collect();
    let src_ids: HashSet<&str> = candidate
        .outbound_sources
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    let bal_ids: HashSet<&str> = candidate.balancers.iter().map(|b| b.id.as_str()).collect();
    let grp_ids: HashSet<&str> = candidate
        .outbound_groups
        .iter()
        .map(|g| g.id.as_str())
        .collect();
    let sec_ids: HashSet<&str> = candidate.sections.iter().map(|s| s.id.as_str()).collect();

    for sec in &candidate.sections {
        for cref in &sec.condition_refs {
            if !cond_ids.contains(cref.as_str()) {
                errors.push(format!(
                    "Section '{}' references missing condition '{}'",
                    sec.id, cref
                ));
            }
        }
        for sref in &sec.outbound_source_refs {
            if !src_ids.contains(sref.as_str()) {
                errors.push(format!(
                    "Section '{}' references missing outbound_source '{}'",
                    sec.id, sref
                ));
            }
        }
        for bref in &sec.balancer_refs {
            if !bal_ids.contains(bref.as_str()) {
                errors.push(format!(
                    "Section '{}' references missing balancer '{}'",
                    sec.id, bref
                ));
            }
        }
        if !sec.outbound_group_ref.is_empty() && !grp_ids.contains(sec.outbound_group_ref.as_str())
        {
            errors.push(format!(
                "Section '{}' references missing outbound_group '{}'",
                sec.id, sec.outbound_group_ref
            ));
        }
        for gref in &sec.outbound_group_refs {
            if !gref.trim().is_empty() && !grp_ids.contains(gref.as_str()) {
                errors.push(format!(
                    "Section '{}' references missing outbound_group '{}'",
                    sec.id, gref
                ));
            }
        }
        for sref in &sec.section_refs {
            if sref == &sec.id {
                errors.push(format!(
                    "Section '{}' cannot reference itself in section_refs",
                    sec.id
                ));
            } else if !sec_ids.contains(sref.as_str()) {
                errors.push(format!(
                    "Section '{}' references missing section '{}'",
                    sec.id, sref
                ));
            }
        }
        let raw_v6_sup = sec.ipv6_support.trim().to_ascii_lowercase();
        if !raw_v6_sup.is_empty() && raw_v6_sup != "auto" && !valid_bool_setting_text(&raw_v6_sup) {
            errors.push(format!(
                "Section '{}' has invalid ipv6_support '{}' (expected auto, 0, or 1)",
                sec.id, sec.ipv6_support
            ));
        }
        if sec.enabled
            && matches!(
                sec.connection_type.as_str(),
                "proxy" | "desync" | "wdtt" | "fptn" | "tailscale"
            )
            && sec.outbound_source_refs.is_empty()
            && sec.outbound_group_ref.is_empty()
            && sec.outbound_group_refs.is_empty()
        {
            warnings.push(format!(
                "Section '{}' ({}) has no outbound sources assigned; will fallback to built-in default",
                sec.label, sec.connection_type
            ));
        }
    }

    let prepared_sources = crate::config_gen::PreparedSources::build(candidate);
    let group_tag_map = &prepared_sources.raw_group_tag_map;
    let src_by_id: std::collections::HashMap<&str, &crate::store::OutboundSource> = candidate
        .outbound_sources
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();
    for sec in candidate.sections.iter().filter(|s| s.enabled) {
        if !matches!(
            sec.connection_type.as_str(),
            "proxy"
                | "connection"
                | "desync"
                | "wdtt"
                | "fptn"
                | "tailscale"
                | "outbound"
                | "vpn"
                | "awg"
        ) {
            continue;
        }
        let mut has_refs = false;
        let mut total_candidates = 0usize;
        for sref in &sec.outbound_source_refs {
            has_refs = true;
            if let Some(src) = src_by_id.get(sref.as_str()).copied() {
                if !src.enabled {
                    continue;
                }
                let stype = src.source_type.trim().to_ascii_lowercase();
                if matches!(stype.as_str(), "desync" | "interface" | "tailscale") {
                    total_candidates += 1;
                    continue;
                }
                let cnt = prepared_sources.all_built.get(&src.id).map_or_else(
                    || crate::config_gen::build_source_outbounds(src).len(),
                    Vec::len,
                );
                if cnt == 0 {
                    warnings.push(format!(
                        "Section '{}': source '{}' contributes 0 candidates",
                        sec.id, sref
                    ));
                } else {
                    total_candidates += cnt;
                }
            }
        }
        let mut grefs: Vec<&str> = Vec::new();
        if !sec.outbound_group_ref.trim().is_empty() {
            grefs.push(sec.outbound_group_ref.trim());
        }
        for gref in &sec.outbound_group_refs {
            let trimmed = gref.trim();
            if !trimmed.is_empty() && !grefs.contains(&trimmed) {
                grefs.push(trimmed);
            }
        }
        for gref in grefs {
            has_refs = true;
            if let Some(grp) = candidate.outbound_groups.iter().find(|g| g.id == gref)
                && grp.enabled
            {
                let cnt = group_tag_map.get(gref).map_or(0, Vec::len);
                if cnt == 0 {
                    warnings.push(format!(
                        "Section '{}': outbound_group '{}' contributes 0 candidates",
                        sec.id, gref
                    ));
                } else {
                    total_candidates += cnt;
                }
            }
        }
        if has_refs {
            let effective_empty =
                crate::config_gen::resolve_section_allowed_member_tags_with_prepared(
                    candidate,
                    sec,
                    &prepared_sources,
                )
                .map_or(total_candidates == 0, |set| set.is_empty());
            if effective_empty {
                warnings.push(format!(
                    "Section '{}': effective outbound pool is empty (0 candidates)",
                    sec.id
                ));
            }
        }
        let raw_bs = sec.balancer_settings.trim();
        if !raw_bs.is_empty()
            && let Ok(Value::Object(bs_map)) = serde_json::from_str::<Value>(raw_bs)
        {
            for bref in &sec.balancer_refs {
                let Some(bal) = candidate
                    .balancers
                    .iter()
                    .find(|b| b.id == *bref && b.enabled)
                else {
                    continue;
                };
                if let Some(Value::Object(st)) = bs_map.get(&bal.id) {
                    let fmode = st
                        .get("filter_mode")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    if fmode == "include" {
                        let has_any = [
                            "include_outbounds",
                            "include_servers",
                            "include_countries",
                            "include_country_flags",
                            "include_regex",
                            "include_name_regex",
                            "include_protocols",
                            "include_transports",
                            "include_securities",
                            "include_security_types",
                            "include_ports",
                            "include_proxy_parameters",
                        ]
                        .iter()
                        .any(|k| match st.get(*k) {
                            Some(Value::Array(arr)) => arr
                                .iter()
                                .any(|v| v.as_str().is_some_and(|s| !s.trim().is_empty())),
                            Some(Value::String(s)) => !s.trim().is_empty(),
                            _ => false,
                        });
                        if !has_any {
                            warnings.push(format!(
                                "Section '{}', balancer '{}': filter_mode is 'include' with no criteria; full section pool will be used",
                                sec.id, bal.id
                            ));
                        }
                    }
                }
            }
        }
    }
    #[cfg(feature = "monitoring-full")]
    let route_warnings = crate::route_guard::analyze_route_guard(candidate, &prepared_sources);
    #[cfg(feature = "monitoring-full")]
    for rw in &route_warnings {
        warnings.push(rw.message.clone());
    }
    drop(prepared_sources);

    // Check inbound server port collisions and Tailscale network options
    let mut used_ports: HashSet<u16> = HashSet::new();
    used_ports.insert(candidate.settings.listen_port);
    used_ports.insert(1602);
    #[cfg(feature = "server-inbounds")]
    for srv in candidate.servers.iter().filter(|s| s.enabled) {
        if srv.is_tailscale() {
            if let Err(msg) = crate::store::validate_tailscale_network_options(
                &srv.tailscale_relay_server_port,
                &srv.tailscale_system_interface_mtu,
                &format!("Server '{}'", srv.id),
            ) {
                errors.push(msg);
            }
            continue;
        }
        if srv.listen_port == 0 {
            errors.push(format!("Inbound server '{}' has invalid port 0", srv.id));
        } else if !used_ports.insert(srv.listen_port) {
            errors.push(format!(
                "Port collision detected on port {} (inbound server '{}')",
                srv.listen_port, srv.label
            ));
        }
    }

    for sec in candidate.sections.iter().filter(|s| s.enabled) {
        if sec.mixed_proxy_enabled
            && sec.mixed_proxy_port > 0
            && !used_ports.insert(sec.mixed_proxy_port)
        {
            warnings.push(format!(
                "Section '{}' mixed_proxy_port {} conflicts with another enabled inbound/section and will be skipped",
                sec.id, sec.mixed_proxy_port
            ));
        }
        if sec.is_tailscale()
            && let Err(msg) = crate::store::validate_tailscale_network_options(
                &sec.tailscale_relay_server_port,
                &sec.tailscale_system_interface_mtu,
                &format!("Section '{}'", sec.id),
            )
        {
            errors.push(msg);
        }
    }

    for src in candidate.outbound_sources.iter().filter(|s| s.enabled) {
        let stype = src.source_type.trim().to_ascii_lowercase();
        if stype == "tailscale"
            && let Err(msg) = crate::store::validate_tailscale_network_options(
                &src.tailscale_relay_server_port,
                &src.tailscale_system_interface_mtu,
                &format!("Tailscale source '{}'", src.id),
            )
        {
            errors.push(msg);
        }
        if matches!(stype.as_str(), "subscription" | "proxy_links") {
            validate_source_fragment_options(
                &src.tls_fragment_mode,
                &src.tcp_fragment_length,
                &src.tcp_fragment_delay,
                &format!("Outbound source '{}'", src.id),
                &mut errors,
            );
        }
    }

    let fakeip4 = candidate.settings.fakeip_inet4_range.trim();
    if !fakeip4.is_empty() && !valid_cidr_with_slash_v4(fakeip4) {
        errors.push(format!("Invalid FakeIPv4 CIDR range '{fakeip4}'"));
    }
    let fakeip6 = candidate.settings.fakeip_inet6_range.trim();
    if !fakeip6.is_empty() && !valid_cidr_with_slash_v6(fakeip6) {
        errors.push(format!("Invalid FakeIPv6 CIDR range '{fakeip6}'"));
    }
    let tun4 = candidate.settings.tun_inet4.trim();
    if !tun4.is_empty() && !valid_cidr_with_slash_v4(tun4) {
        errors.push(format!("Invalid TUN IPv4 CIDR '{tun4}'"));
    }
    let tun6 = candidate.settings.tun_inet6.trim();
    if !tun6.is_empty() && !valid_cidr_with_slash_v6(tun6) {
        errors.push(format!("Invalid TUN IPv6 CIDR '{tun6}'"));
    }

    let eff_fakeip4 = if fakeip4.is_empty() {
        "198.18.0.0/15"
    } else {
        fakeip4
    };
    let eff_fakeip6 = if fakeip6.is_empty() {
        crate::store::DEFAULT_FAKEIP_V6
    } else {
        fakeip6
    };
    if !tun4.is_empty()
        && valid_cidr_with_slash_v4(tun4)
        && valid_cidr_with_slash_v4(eff_fakeip4)
        && cidrs_overlap(tun4, eff_fakeip4)
    {
        errors.push(format!(
            "TUN IPv4 CIDR '{tun4}' overlaps FakeIPv4 range '{eff_fakeip4}'"
        ));
    }
    if !tun6.is_empty()
        && valid_cidr_with_slash_v6(tun6)
        && valid_cidr_with_slash_v6(eff_fakeip6)
        && cidrs_overlap(tun6, eff_fakeip6)
    {
        errors.push(format!(
            "TUN IPv6 CIDR '{tun6}' overlaps FakeIPv6 range '{eff_fakeip6}'"
        ));
    }

    validate_local_ruleset_paths(candidate, &mut errors);

    let quic_mode = candidate
        .settings
        .disable_quic_mode
        .trim()
        .to_ascii_lowercase();
    if !matches!(
        quic_mode.as_str(),
        "" | "off" | "tunneled" | "proxied" | "all"
    ) {
        errors.push(format!(
            "Invalid disable_quic_mode '{}' (expected off, tunneled, or all)",
            candidate.settings.disable_quic_mode
        ));
    }

    // Validate compiled `tachyon-core` JSON generation
    let compiled_core = match config_gen::compile_core_config(candidate) {
        Ok(cfg) => Some(cfg),
        Err(e) => {
            errors.push(format!("Core config compilation error: {e}"));
            None
        }
    };

    warnings.extend(crate::keenetic_policy::source_policies_scope_warnings(
        candidate,
    ));

    let report = ConfigPlanReport {
        valid: errors.is_empty(),
        restart_impact: "hot_reload".to_string(),
        errors,
        warnings,
        #[cfg(feature = "monitoring-full")]
        route_warnings,
        #[cfg(feature = "monitoring-full")]
        route_regressions: Vec::new(),
        summary: json!({
            "sections_total": candidate.sections.len(),
            "sections_enabled": candidate.sections.iter().filter(|s| s.enabled).count(),
            "conditions_total": candidate.conditions.len(),
            "outbound_sources_total": candidate.outbound_sources.len(),
            "balancers_total": candidate.balancers.len(),
            "servers_enabled": candidate.preserved_servers_counts().1,
            "profiles_enabled": candidate.preserved_enabled_profiles_count(),
            "schedules_enabled": candidate.preserved_enabled_schedules_count(),
        }),
    };
    (report, compiled_core)
}

/// Validate semantic integrity of `RouterStoreData` (port collisions, dangling references,
/// rule shadowing, and server section cascade invariants).
pub fn analyze_config_plan(candidate: &RouterStoreData) -> ConfigPlanReport {
    analyze_config_plan_with_compiled(candidate).0
}

/// Section reorder move (`from` placed immediately before `to`), matching UCI `move(from, to)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionMove {
    pub from: String,
    pub to: String,
}

/// Apply ordered section moves onto a cloned `RouterStoreData` without mutating the caller's store.
pub fn apply_section_moves(store: &RouterStoreData, moves: &[SectionMove]) -> RouterStoreData {
    let mut out = store.clone();
    for m in moves {
        let from = m.from.trim();
        let to = m.to.trim();
        if from.is_empty() || to.is_empty() || from == to {
            continue;
        }
        let Some(from_idx) = out.sections.iter().position(|s| s.id == from) else {
            continue;
        };
        if !out.sections.iter().any(|s| s.id == to) {
            continue;
        }
        let sec = out.sections.remove(from_idx);
        if let Some(to_idx) = out.sections.iter().position(|s| s.id == to) {
            out.sections.insert(to_idx, sec);
        } else {
            out.sections.push(sec);
        }
    }
    out
}

/// Preview the config plan and route regressions produced by applying `moves` to `store`.
pub fn preview_section_reorder(store: &RouterStoreData, moves: &[SectionMove]) -> ConfigPlanReport {
    let candidate = apply_section_moves(store, moves);
    #[cfg(feature = "monitoring-full")]
    {
        analyze_config_plan_with_diff(store, &candidate).0
    }
    #[cfg(not(feature = "monitoring-full"))]
    {
        analyze_config_plan(&candidate)
    }
}

/// Determine whether transitioning from `prev` to `next` requires a cold core restart
/// instead of a hot reload.
pub fn compute_restart_impact(prev: &RouterStoreData, next: &RouterStoreData) -> &'static str {
    let a = &prev.settings;
    let b = &next.settings;
    let mode_changed = !a
        .proxy_mode
        .trim()
        .eq_ignore_ascii_case(b.proxy_mode.trim());
    let cold_field_changed = mode_changed
        || a.tun_interface.trim() != b.tun_interface.trim()
        || !a.tun_stack.trim().eq_ignore_ascii_case(b.tun_stack.trim())
        || a.tun_auto_route != b.tun_auto_route
        || a.tun_mtu != b.tun_mtu
        || a.tun_inet4.trim() != b.tun_inet4.trim()
        || a.tun_inet6.trim() != b.tun_inet6.trim()
        || a.tun_gso != b.tun_gso
        || a.tun_endpoint_independent_nat != b.tun_endpoint_independent_nat
        || a.ebpf_interfaces != b.ebpf_interfaces
        || a.ebpf_auto_fallback_tproxy != b.ebpf_auto_fallback_tproxy
        || !a.ipv6_mode.trim().eq_ignore_ascii_case(b.ipv6_mode.trim())
        || a.enable_ipv6 != b.enable_ipv6
        || a.selective_tproxy != b.selective_tproxy
        || a.fakeip_enabled != b.fakeip_enabled
        || a.fakeip_inet4_range.trim() != b.fakeip_inet4_range.trim()
        || a.fakeip_inet6_range.trim() != b.fakeip_inet6_range.trim()
        || a.dns_intercept_all != b.dns_intercept_all
        || !a
            .dns_intercept_all_mode
            .trim()
            .eq_ignore_ascii_case(b.dns_intercept_all_mode.trim())
        || a.entware_dns_port != b.entware_dns_port
        || a.direct_bypass_enabled != b.direct_bypass_enabled
        || a.enable_yacd != b.enable_yacd
        || a.core_overlay_path.trim() != b.core_overlay_path.trim()
        || prev
            .sections
            .iter()
            .filter(|s| s.enabled && s.mixed_proxy_enabled)
            .map(|s| (s.id.as_str(), s.mixed_proxy_port))
            .collect::<Vec<_>>()
            != next
                .sections
                .iter()
                .filter(|s| s.enabled && s.mixed_proxy_enabled)
                .map(|s| (s.id.as_str(), s.mixed_proxy_port))
                .collect::<Vec<_>>()
        || serde_json::to_vec(&prev.servers).ok() != serde_json::to_vec(&next.servers).ok();
    if cold_field_changed {
        "cold_restart"
    } else {
        "hot_reload"
    }
}

/// Analyze `candidate` while also computing bounded route regression diffs against `current`.
#[cfg(feature = "monitoring-full")]
pub fn analyze_config_plan_with_diff(
    current: &RouterStoreData,
    candidate: &RouterStoreData,
) -> (ConfigPlanReport, Option<Value>) {
    let (mut report, compiled) = analyze_config_plan_with_compiled(candidate);
    report.restart_impact = compute_restart_impact(current, candidate).to_string();
    report.route_regressions = crate::route_guard::diff_route_regressions(current, candidate);
    (report, compiled)
}

/// Enforce the server-section cascade rule from `08_UCI_CONFIGURATION_SCHEMA.md`:
/// disabling a routing section also disables enabled inbound servers with
/// `routing_mode == "section"` and matching `routing_section`.
pub fn enforce_section_server_cascade(data: &mut RouterStoreData) {
    #[cfg(not(feature = "server-inbounds"))]
    let _ = data;
    #[cfg(feature = "server-inbounds")]
    {
        let disabled_sections: HashSet<String> = data
            .sections
            .iter()
            .filter(|s| !s.enabled)
            .map(|s| s.id.clone())
            .collect();

        for srv in &mut data.servers {
            if srv.enabled
                && srv.routing_mode == "section"
                && disabled_sections.contains(&srv.routing_section)
            {
                srv.enabled = false;
            }
        }
    }
}

/// Capture current working `RouterStoreData` into the Last Known Good (`tachyon.known_good.yaml` / `.json`) snapshot.
pub fn promote_to_known_good(lkg_path: &Path, data: &RouterStoreData) -> anyhow::Result<bool> {
    if !crate::store::store_has_user_entities(data)
        && lkg_path.is_file()
        && load_known_good_boxed(lkg_path)
            .is_ok_and(|existing| crate::store::store_has_user_entities(&existing))
    {
        return Ok(false);
    }
    crate::store::write_store_json_if_changed(lkg_path, data)
}

/// Clone `RouterStoreData` onto the heap without keeping temporary stack copies in async futures.
#[cfg(test)]
#[inline(never)]
fn clone_store_boxed(src: &RouterStoreData) -> Box<RouterStoreData> {
    Box::new(src.clone())
}

/// Restore heap-allocated `Box<RouterStoreData>` from Last Known Good (`tachyon.known_good.yaml` / `.json`).
#[inline(never)]
pub fn load_known_good_boxed(lkg_path: &Path) -> anyhow::Result<Box<RouterStoreData>> {
    let raw = match std::fs::read_to_string(lkg_path) {
        Ok(r) => r,
        Err(e) => {
            let legacy = lkg_path.with_file_name("tachyon.known_good.json");
            if legacy != lkg_path && legacy.exists() {
                std::fs::read_to_string(&legacy)?
            } else {
                return Err(e.into());
            }
        }
    };
    let (parsed, _) = crate::store::parse_store_from_str_tolerant(&raw)?;
    Ok(Box::new(parsed))
}

/// Restore `RouterStoreData` from Last Known Good (`tachyon.known_good.json`) if available.
pub fn load_known_good(lkg_path: &Path) -> anyhow::Result<RouterStoreData> {
    Ok(*load_known_good_boxed(lkg_path)?)
}

async fn prepare_transaction_candidate(
    candidate: Box<RouterStoreData>,
) -> anyhow::Result<(Box<RouterStoreData>, ConfigPlanReport, Value)> {
    let (candidate, mut plan, core_cfg) = tokio::task::spawn_blocking(move || {
        let mut candidate = candidate;
        candidate.deduplicate_cloned_conditions();
        enforce_section_server_cascade(&mut candidate);

        let (plan, compiled_core) = analyze_config_plan_with_compiled(&candidate);
        if !plan.valid {
            anyhow::bail!("Transaction validation failed: {}", plan.errors.join("; "));
        }
        let core_cfg = match compiled_core {
            Some(cfg) => cfg,
            None => config_gen::compile_core_config(&candidate)?,
        };
        Ok::<_, anyhow::Error>((candidate, plan, core_cfg))
    })
    .await
    .map_err(|e| anyhow::anyhow!("Transaction compile task failed: {e}"))??;
    if candidate.settings.selected_policies() {
        let scope = crate::keenetic_policy::preflight(&candidate).await?;
        plan.summary["keenetic_policy_marks"] = json!(scope.bindings);
    }
    Ok((candidate, plan, core_cfg))
}

fn write_fallback_core_cfg(
    state: &Arc<AppState>,
    core_cfg: &Value,
    primary_err: impl std::fmt::Display,
) -> anyhow::Result<()> {
    // Preserve the existing development-host fallback.
    if let Some(parent) = state.path.parent() {
        let fallback_core = parent.join("tachyon-core-config.json");
        crypto_gen::write_json_if_changed(&fallback_core, core_cfg)
            .map(|_| ())
            .map_err(|fe| anyhow::anyhow!("Failed writing core config ({primary_err} / {fe})"))
    } else {
        Err(anyhow::anyhow!("{primary_err}"))
    }
}

fn commit_locked_swap_and_persist(
    state: &Arc<AppState>,
    committed: &mut RouterStoreData,
    mut candidate: Box<RouterStoreData>,
    core_cfg: &Value,
    source: &str,
    hist_dir: Option<&Path>,
    use_effective_core_path: bool,
) -> anyhow::Result<Option<String>> {
    if !state.lkg_path.exists() {
        let _ = promote_to_known_good(&state.lkg_path, committed);
    }
    // Reuse the heap candidate as the rollback snapshot.
    std::mem::swap(committed, &mut *candidate);
    let mut previous = candidate;

    if let Err(e) = state.save_locked(committed) {
        std::mem::swap(committed, &mut *previous);
        state.bump_generation();
        anyhow::bail!("Transaction commit failed, rolled back in-memory state: {e}");
    }

    let core_cfg_res = if use_effective_core_path {
        let eff_path = crate::core_mgr::CoreManager::effective_core_config_path_for(
            state,
            &committed.settings,
        );
        crate::core_mgr::CoreManager::write_core_runtime_config_if_changed(&eff_path, core_cfg)
            .map(|written| {
                if written && eff_path == state.path {
                    state.refresh_disk_fingerprint();
                }
            })
            .or_else(|e| write_fallback_core_cfg(state, core_cfg, e))
    } else {
        let core_cfg_path = Path::new(&committed.settings.core_config_path);
        crypto_gen::write_json_if_changed(core_cfg_path, core_cfg)
            .map(|_| ())
            .or_else(|e| write_fallback_core_cfg(state, core_cfg, e))
    };
    if let Err(e) = core_cfg_res {
        std::mem::swap(committed, &mut *previous);
        state.bump_generation();
        if let Err(rollback) = state.save_locked(committed) {
            anyhow::bail!(
                "Transaction commit failed writing core config: {e}; store rollback failed: {rollback}"
            );
        }
        anyhow::bail!("Transaction commit failed writing core config, rolled back state: {e}");
    }

    #[cfg(feature = "config-history")]
    {
        Ok(match hist_dir {
            Some(dir) => {
                crate::config_history::record_commit_revision_in(dir, &previous, committed, source)
            }
            None => crate::config_history::record_commit_revision(&previous, committed, source),
        }
        .map(|s| s.id))
    }
    #[cfg(not(feature = "config-history"))]
    {
        let _ = (&hist_dir, &previous, &source);
        Ok(None)
    }
}

async fn finalize_live_transaction_state(
    state: &Arc<AppState>,
    recorded_id: Option<String>,
    source: &str,
) {
    let mut live = state.live.write().await;
    if let Some(id) = recorded_id {
        live.active_revision_id = id;
    }
    if source == "auto_rollback" || source == "subscription" {
        live.lkg_observing = false;
        live.lkg_remaining_secs = 0;
        if source == "auto_rollback" {
            live.push_event(
                "warn",
                "transaction",
                &format!("Committed automatic rollback at {}", unix_now_secs()),
            );
        }
    } else {
        live.lkg_observing = true;
        live.lkg_remaining_secs = LKG_OBSERVATION_WINDOW_SECS;
        live.push_event(
            "info",
            "transaction",
            &format!(
                "Committed transaction at {} (LKG observation window: {}s)",
                unix_now_secs(),
                LKG_OBSERVATION_WINDOW_SECS
            ),
        );
    }
}

/// Execute an 8-phase atomic configuration transaction with LIFO rollback on failure,
/// recording a structural history entry with the supplied `source` tag into `hist_dir`
/// when `precondition` matches the active state generation and compact structural fingerprint.
#[inline(never)]
pub fn commit_transaction_boxed_checked_in_history_dir<'a>(
    state: &'a Arc<AppState>,
    candidate: Box<RouterStoreData>,
    source: &'a str,
    hist_dir: Option<std::path::PathBuf>,
    precondition: Option<CommitPrecondition>,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = anyhow::Result<ConfigPlanReport>> + Send + 'a>,
> {
    Box::pin(async move {
        let _commit_guard = commit_lock().lock().await;

        if let Some(pre) = precondition {
            let current = state.data.read().await;
            verify_commit_precondition(state, &current, pre)?;
        }

        // Phase 1: PLAN (deduplicate cloned conditions and enforce cascade invariants)
        // Phase 2: PREFLIGHT & Phase 5: VALIDATE (offloaded so single-thread Tokio runtime stays responsive)
        let (candidate, mut plan, core_cfg) = prepare_transaction_candidate(candidate).await?;

        // Keep the data lock through persistence, rollback and history. No other
        // in-process writer may interleave with publication of these two files.
        let recorded_id = {
            let mut committed = state.data.write().await;
            if let Some(pre) = precondition {
                verify_commit_precondition(state, &committed, pre)?;
            }
            plan.restart_impact = compute_restart_impact(&committed, &candidate).to_string();
            commit_locked_swap_and_persist(
                state,
                &mut committed,
                candidate,
                &core_cfg,
                source,
                hist_dir.as_deref(),
                true,
            )?
        };

        // Phase 6-8: ACTIVATE & COMMIT (start LKG 180s observation window unless auto_rollback)
        finalize_live_transaction_state(state, recorded_id, source).await;

        Ok(plan)
    })
}

/// Execute an 8-phase atomic configuration transaction with LIFO rollback on failure,
/// recording a structural history entry with the supplied `source` tag into `hist_dir`.
#[inline(never)]
pub fn commit_transaction_boxed_in_history_dir<'a>(
    state: &'a Arc<AppState>,
    candidate: Box<RouterStoreData>,
    source: &'a str,
    hist_dir: Option<std::path::PathBuf>,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = anyhow::Result<ConfigPlanReport>> + Send + 'a>,
> {
    commit_transaction_boxed_checked_in_history_dir(state, candidate, source, hist_dir, None)
}

/// Execute an 8-phase atomic configuration transaction guarded by [`CommitPrecondition`].
#[inline(never)]
pub fn commit_transaction_boxed_checked<'a>(
    state: &'a Arc<AppState>,
    candidate: Box<RouterStoreData>,
    source: &'a str,
    precondition: CommitPrecondition,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = anyhow::Result<ConfigPlanReport>> + Send + 'a>,
> {
    commit_transaction_boxed_checked_in_history_dir(
        state,
        candidate,
        source,
        None,
        Some(precondition),
    )
}

/// Execute an 8-phase atomic configuration transaction with LIFO rollback on failure,
/// taking a heap-allocated `Box<RouterStoreData>` to keep async task frames small on 512 KiB stacks.
#[inline(never)]
pub fn commit_transaction_boxed<'a>(
    state: &'a Arc<AppState>,
    candidate: Box<RouterStoreData>,
    source: &'a str,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = anyhow::Result<ConfigPlanReport>> + Send + 'a>,
> {
    commit_transaction_boxed_in_history_dir(state, candidate, source, None)
}

/// Execute an 8-phase atomic configuration transaction with LIFO rollback on failure,
/// recording a structural history entry with the supplied `source` tag.
#[allow(dead_code)]
pub async fn commit_transaction_with_source(
    state: &Arc<AppState>,
    candidate: RouterStoreData,
    source: &str,
) -> anyhow::Result<ConfigPlanReport> {
    commit_transaction_boxed(state, Box::new(candidate), source).await
}

/// Execute an 8-phase atomic configuration transaction with LIFO rollback on failure.
pub async fn commit_transaction(
    state: &Arc<AppState>,
    candidate: RouterStoreData,
) -> anyhow::Result<ConfigPlanReport> {
    commit_transaction_boxed(state, Box::new(candidate), "save").await
}

/// Bounded retry budget for generation-checked targeted store patches.
#[cfg_attr(not(feature = "warp-auto"), allow(dead_code))]
pub(crate) const MAX_PATCH_GENERATION_RETRIES: usize = 4;

/// Error returned when bounded generation retries exhaust due to concurrent store writes.
#[cfg_attr(not(feature = "warp-auto"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GenerationConflictError {
    pub expected_generation: u64,
    pub actual_generation: u64,
}

impl std::fmt::Display for GenerationConflictError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Store generation conflict after retries (expected generation {}, observed {})",
            self.expected_generation, self.actual_generation
        )
    }
}

impl std::error::Error for GenerationConflictError {}

/// Decision returned by a targeted patch callback after inspecting live store state.
#[cfg_attr(not(feature = "warp-auto"), allow(dead_code))]
pub(crate) enum StorePatchOutcome<T> {
    Commit(T),
    Abort(T),
}

/// Apply a targeted mutation over the latest live store state with generation verification and retry.
#[cfg_attr(not(feature = "warp-auto"), allow(dead_code))]
pub(crate) async fn commit_patched_transaction_boxed<T, F>(
    state: &Arc<AppState>,
    source: &str,
    patch: F,
) -> anyhow::Result<StorePatchOutcome<T>>
where
    T: Send + 'static,
    F: FnMut(&mut RouterStoreData) -> StorePatchOutcome<T> + Send,
{
    Box::pin(commit_patched_transaction_boxed_core(
        state,
        source,
        MAX_PATCH_GENERATION_RETRIES,
        |_, _| std::future::ready(()),
        patch,
    ))
    .await
}

/// Apply a targeted store patch with an async pre-commit hook invoked before write-lock acquisition.
#[cfg_attr(not(feature = "warp-auto"), allow(dead_code))]
#[inline(never)]
pub(crate) async fn commit_patched_transaction_boxed_core<T, F, H, HFut>(
    state: &Arc<AppState>,
    source: &str,
    max_retries: usize,
    mut before_write_hook: H,
    mut patch: F,
) -> anyhow::Result<StorePatchOutcome<T>>
where
    T: Send + 'static,
    F: FnMut(&mut RouterStoreData) -> StorePatchOutcome<T> + Send,
    H: FnMut(usize, u64) -> HFut + Send,
    HFut: std::future::Future<Output = ()> + Send,
{
    for attempt in 0..=max_retries {
        let (observed_gen, mut candidate) = {
            let guard = state.data.read().await;
            (state.store_generation(), Box::new(guard.clone()))
        };
        let value = match patch(&mut candidate) {
            StorePatchOutcome::Commit(val) => val,
            StorePatchOutcome::Abort(val) => return Ok(StorePatchOutcome::Abort(val)),
        };

        let (candidate, _plan, core_cfg) = prepare_transaction_candidate(candidate).await?;

        // Invoked unlocked so concurrent writers/tests can race before lock acquisition.
        before_write_hook(attempt, observed_gen).await;

        let _commit_guard = commit_lock().lock().await;
        let recorded_id = {
            let mut committed = state.data.write().await;
            let actual_gen = state.store_generation();
            if actual_gen != observed_gen {
                drop(committed);
                drop(_commit_guard);
                if attempt < max_retries {
                    continue;
                }
                return Err(anyhow::Error::new(GenerationConflictError {
                    expected_generation: observed_gen,
                    actual_generation: actual_gen,
                }));
            }
            commit_locked_swap_and_persist(
                state,
                &mut committed,
                candidate,
                &core_cfg,
                source,
                None,
                true,
            )?
        };
        drop(_commit_guard);

        finalize_live_transaction_state(state, recorded_id, source).await;
        return Ok(StorePatchOutcome::Commit(value));
    }
    unreachable!("loop always returns on max_retries")
}

/// Apply a targeted mutation with strict compare-and-swap on `expected_generation`.
/// When `expected_generation` is `Some(g)` and the live generation differs (before
/// preparation or at commit lock acquisition), fails immediately with `GenerationConflictError`.
#[cfg_attr(not(feature = "server-inbounds"), allow(dead_code))]
#[inline(never)]
pub(crate) async fn commit_patched_transaction_with_expected_generation<T, F>(
    state: &Arc<AppState>,
    source: &str,
    expected_generation: Option<u64>,
    mut patch: F,
) -> anyhow::Result<StorePatchOutcome<(T, u64, Option<ConfigPlanReport>)>>
where
    T: Send + 'static,
    F: FnMut(&mut RouterStoreData) -> StorePatchOutcome<T> + Send,
{
    let (observed_gen, mut candidate) = {
        let guard = state.data.read().await;
        (state.store_generation(), Box::new(guard.clone()))
    };
    if let Some(expected) = expected_generation
        && observed_gen != expected
    {
        return Err(anyhow::Error::new(GenerationConflictError {
            expected_generation: expected,
            actual_generation: observed_gen,
        }));
    }
    let value = match patch(&mut candidate) {
        StorePatchOutcome::Commit(val) => val,
        StorePatchOutcome::Abort(val) => {
            return Ok(StorePatchOutcome::Abort((val, observed_gen, None)));
        }
    };
    let (candidate, plan, core_cfg) = prepare_transaction_candidate(candidate).await?;

    let _commit_guard = commit_lock().lock().await;
    let (recorded_id, new_gen) = {
        let mut committed = state.data.write().await;
        let actual_gen = state.store_generation();
        let required_gen = expected_generation.unwrap_or(observed_gen);
        if actual_gen != required_gen {
            return Err(anyhow::Error::new(GenerationConflictError {
                expected_generation: required_gen,
                actual_generation: actual_gen,
            }));
        }
        let rec_id = commit_locked_swap_and_persist(
            state,
            &mut committed,
            candidate,
            &core_cfg,
            source,
            None,
            true,
        )?;
        (rec_id, state.store_generation())
    };
    drop(_commit_guard);

    finalize_live_transaction_state(state, recorded_id, source).await;
    Ok(StorePatchOutcome::Commit((value, new_gen, Some(plan))))
}

#[cfg(test)]
mod bug005_transaction_tests {
    use super::*;

    #[test]
    fn test_bug005_transaction_validates_outbound_group_refs_and_section_refs() {
        let candidate = RouterStoreData {
            sections: vec![crate::store::RoutingSection {
                id: "sec_1".into(),
                enabled: true,
                label: "Sec1".into(),
                action: "connection".into(),
                connection_type: "proxy".into(),
                outbound_group_refs: vec!["missing_grp".into()],
                section_refs: vec!["sec_1".into(), "missing_sec".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let report = analyze_config_plan(&candidate);
        assert!(
            !report.valid,
            "missing outbound_group_refs and invalid section_refs must fail validation"
        );
        assert!(report.errors.iter().any(|e| e.contains("missing_grp")));
        assert!(report.errors.iter().any(|e| e.contains("missing_sec")));
        assert!(report.errors.iter().any(|e| e.contains("sec_1")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "server-inbounds")]
    use crate::store::InboundServer;
    use crate::store::OutboundSource;

    #[tokio::test]
    async fn test_locked_transaction_core_write_failure_rolls_back_store() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_tx_core_write_fail_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let store_path = tmp_dir.join("store.json");
        let core_path = tmp_dir.join("blocked-core.json");
        // Both the primary and fallback destination are directories, so
        // atomic rename cannot publish a Core configuration at either path.
        std::fs::create_dir(&core_path).expect("block primary");
        std::fs::create_dir(tmp_dir.join("tachyon-core-config.json")).expect("block fallback");
        let state = AppState::load_or_create(&store_path).expect("load store");
        let mut candidate = {
            let current = state.data.read().await;
            clone_store_boxed(&current)
        };
        let original_label = candidate.sections[0].label.clone();
        let original_bytes = std::fs::read(&store_path).expect("read original store");
        candidate.settings.core_config_path = core_path.to_string_lossy().into_owned();
        candidate.settings.tun_inet4 = "172.19.0.1/30".into();
        candidate.settings.fakeip_inet4_range = "198.18.0.0/15".into();
        candidate.settings.tun_inet6 = "fdfe:dcba:9876::1/126".into();
        candidate.settings.fakeip_inet6_range = "fc00::/18".into();
        candidate.sections[0].label = "must roll back".into();
        let history_dir = tmp_dir.join("history");
        let result = commit_transaction_boxed_in_history_dir(
            &state,
            candidate,
            "subscription",
            Some(history_dir.clone()),
        )
        .await;
        let error = result.expect_err("blocked Core destinations must fail");
        assert!(
            error.to_string().contains("rolled back state"),
            "unexpected error: {error}"
        );
        assert_eq!(state.data.read().await.sections[0].label, original_label);
        assert_eq!(std::fs::read(&store_path).unwrap(), original_bytes);
        assert!(!history_dir.exists());
        assert!(core_path.is_dir());
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_locked_transaction_commits_current_candidate() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_tx_current_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let store_path = tmp_dir.join("store.json");
        let core_path = tmp_dir.join("tachyon-core-config.json");
        let state = AppState::load_or_create(&store_path).expect("load store");
        let mut candidate = {
            let current = state.data.read().await;
            clone_store_boxed(&current)
        };
        let original_label = candidate.sections[0].label.clone();
        let generation = state.store_generation();
        candidate.settings.core_config_path = core_path.to_string_lossy().into_owned();
        candidate.settings.tun_inet4 = "172.19.0.1/30".into();
        candidate.settings.fakeip_inet4_range = "198.18.0.0/15".into();
        candidate.settings.tun_inet6 = "fdfe:dcba:9876::1/126".into();
        candidate.settings.fakeip_inet6_range = "fc00::/18".into();
        candidate.sections[0].label = "guarded candidate".into();
        let report = commit_transaction_boxed_in_history_dir(
            &state,
            candidate,
            "subscription",
            Some(tmp_dir.join("history")),
        )
        .await
        .expect("current candidate commits");
        assert!(report.valid);
        assert!(state.store_generation() > generation);
        assert_eq!(
            state.data.read().await.sections[0].label,
            "guarded candidate"
        );
        let persisted = AppState::load_or_create(&store_path).expect("reload committed store");
        assert_eq!(
            persisted.data.read().await.sections[0].label,
            "guarded candidate"
        );
        let known_good: RouterStoreData =
            serde_json::from_slice(&std::fs::read(&state.lkg_path).expect("read LKG"))
                .expect("parse LKG");
        assert_eq!(known_good.sections[0].label, original_label);
        let core: Value = serde_json::from_slice(&std::fs::read(&core_path).expect("read core"))
            .expect("parse compiled core");
        assert!(core.is_object());
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_commit_rejects_invalid_disable_quic_mode_and_keeps_store() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_tx_quic_mode_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let store_path = tmp_dir.join("store.json");
        let core_path = tmp_dir.join("tachyon-core-config.json");
        let state = AppState::load_or_create(&store_path).expect("load store");
        let mut candidate = {
            let current = state.data.read().await;
            clone_store_boxed(&current)
        };
        candidate.settings.core_config_path = core_path.to_string_lossy().into_owned();
        candidate.settings.tun_inet4 = "172.19.0.1/30".into();
        candidate.settings.fakeip_inet4_range = "198.18.0.0/15".into();
        candidate.settings.tun_inet6 = "fdfe:dcba:9876::1/126".into();
        candidate.settings.fakeip_inet6_range = "fc00::/18".into();
        candidate.settings.disable_quic_mode = "banana".into();
        let original_bytes = std::fs::read(&store_path).expect("read original store");

        let err = commit_transaction(&state, *candidate)
            .await
            .expect_err("invalid disable_quic_mode must be rejected before commit");
        assert!(
            err.to_string().contains("disable_quic_mode"),
            "error must name the field: {err}"
        );
        assert_eq!(state.data.read().await.settings.disable_quic_mode, "off");
        assert_eq!(
            std::fs::read(&store_path).unwrap(),
            original_bytes,
            "store file must stay untouched"
        );
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[cfg(feature = "server-inbounds")]
    #[test]
    fn test_section_disable_cascades_to_bound_server() {
        let mut data = RouterStoreData::default();
        data.sections[0].id = "sec_main".to_string();
        data.sections[0].enabled = false;
        data.servers.push(InboundServer {
            id: "srv1".to_string(),
            enabled: true,
            label: "Guest Server".to_string(),
            protocol: "vless".to_string(),
            listen: "0.0.0.0".to_string(),
            listen_port: 8443,
            routing_mode: "section".to_string(),
            routing_section: "sec_main".to_string(),
            ..Default::default()
        });
        enforce_section_server_cascade(&mut data);
        assert!(!data.servers[0].enabled);
    }

    #[test]
    fn test_analyze_config_plan_cidr_overlap_and_syntax() {
        let mut data = RouterStoreData::default();
        data.settings.tun_inet4 = "172.19.0.1/30".to_string();
        data.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
        data.settings.tun_inet6 = "fdfe:dcba:9876::1/126".to_string();
        data.settings.fakeip_inet6_range = "fc00::/18".to_string();
        let baseline = analyze_config_plan(&data);
        assert!(baseline.valid, "unexpected errors: {:?}", baseline.errors);

        // Bare IPs without /prefix must be rejected
        let mut bare_fakeip4 = data.clone();
        bare_fakeip4.settings.fakeip_inet4_range = "198.18.0.0".to_string();
        let report = analyze_config_plan(&bare_fakeip4);
        assert!(!report.valid);
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("Invalid FakeIPv4 CIDR range"))
        );

        let mut bad_fakeip6 = data.clone();
        bad_fakeip6.settings.fakeip_inet6_range = "fc00::/129".to_string();
        let report = analyze_config_plan(&bad_fakeip6);
        assert!(!report.valid);
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("Invalid FakeIPv6 CIDR range"))
        );

        let mut bad_tun4 = data.clone();
        bad_tun4.settings.tun_inet4 = "999.0.0.1/24".to_string();
        let report = analyze_config_plan(&bad_tun4);
        assert!(!report.valid);
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("Invalid TUN IPv4 CIDR"))
        );

        let mut bad_tun6 = data.clone();
        bad_tun6.settings.tun_inet6 = "not-an-ipv6".to_string();
        let report = analyze_config_plan(&bad_tun6);
        assert!(!report.valid);
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("Invalid TUN IPv6 CIDR"))
        );

        // Explicit IPv4 overlap
        let mut overlap4 = data.clone();
        overlap4.settings.tun_inet4 = "198.19.0.1/30".to_string();
        let report = analyze_config_plan(&overlap4);
        assert!(!report.valid);
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("overlaps FakeIPv4 range"))
        );

        // Default FakeIPv4 fallback (empty fakeip_inet4_range -> 198.18.0.0/15) still detects overlap
        let mut overlap4_default = data.clone();
        overlap4_default.settings.fakeip_inet4_range.clear();
        overlap4_default.settings.tun_inet4 = "198.18.42.1/30".to_string();
        let report = analyze_config_plan(&overlap4_default);
        assert!(!report.valid);
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("overlaps FakeIPv4 range '198.18.0.0/15'"))
        );

        // Explicit IPv6 overlap
        let mut overlap6 = data.clone();
        overlap6.settings.tun_inet6 = "fc00:10::1/126".to_string();
        let report = analyze_config_plan(&overlap6);
        assert!(!report.valid);
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("overlaps FakeIPv6 range"))
        );

        // Default FakeIPv6 fallback (empty fakeip_inet6_range -> 2001:2::/48) still detects overlap
        let mut overlap6_default = data.clone();
        overlap6_default.settings.fakeip_inet6_range.clear();
        overlap6_default.settings.tun_inet6 = "2001:2:0:1::1/126".to_string();
        let report = analyze_config_plan(&overlap6_default);
        assert!(!report.valid);
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("overlaps FakeIPv6 range '2001:2::/48'"))
        );
    }

    #[test]
    fn test_analyze_config_plan_validates_section_ipv6_support() {
        let mut data = RouterStoreData::default();
        for valid_val in ["", "auto", "true", "false", "0", "1", "on", "off"] {
            data.sections[0].ipv6_support = valid_val.to_string();
            let report = analyze_config_plan(&data);
            assert!(
                !report.errors.iter().any(|e| e.contains("ipv6_support")),
                "unexpected ipv6_support error for '{valid_val}': {:?}",
                report.errors
            );
        }

        data.sections[0].ipv6_support = "prefer_v6".to_string();
        let report = analyze_config_plan(&data);
        assert!(!report.valid);
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("invalid ipv6_support"))
        );
    }

    #[tokio::test]
    async fn test_commit_transaction_deduplicates_cloned_conditions() {
        use crate::store::{RoutingSection, TrafficCondition};

        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_tx_dedup_{}_{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let store_path = tmp_dir.join("store.json");
        let core_path = tmp_dir.join("tachyon-core-config.json");

        let state = AppState::load_or_create(&store_path).expect("load_or_create");
        let mut candidate = RouterStoreData::default();
        candidate.settings.core_config_path = core_path.to_string_lossy().into_owned();
        candidate.settings.tun_inet4 = "172.19.0.1/30".to_string();
        candidate.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
        candidate.settings.tun_inet6 = "fdfe:dcba:9876::1/126".to_string();
        candidate.settings.fakeip_inet6_range = "fc00::/18".to_string();

        let base_cond = TrafficCondition {
            id: "cond_dup_base".to_string(),
            enabled: true,
            name: "Base Rule".to_string(),
            condition_type: "atomic".to_string(),
            user_domains: vec!["example.org".to_string()],
            community_subnets: true,
            ..Default::default()
        };
        let mut clone_cond = base_cond.clone();
        clone_cond.id = "cond_dup_base_copy".to_string();

        let before_count = candidate.conditions.len();
        candidate.conditions.push(base_cond);
        candidate.conditions.push(clone_cond);
        candidate.sections.push(RoutingSection {
            id: "sec_dedup_test".to_string(),
            enabled: true,
            label: "Dedup Direct".to_string(),
            connection_type: "direct".to_string(),
            action: "direct".to_string(),
            condition_refs: vec!["cond_dup_base_copy".to_string()],
            condition_expression: "cond_dup_base_copy".to_string(),
            ipv6_support: "auto".to_string(),
            ..Default::default()
        });

        let report = commit_transaction(&state, candidate)
            .await
            .expect("commit_transaction should succeed");
        assert!(report.valid);
        assert_eq!(
            report.summary["conditions_total"].as_u64(),
            Some((before_count + 1) as u64)
        );

        let committed = state.data.read().await;
        assert!(committed.conditions.iter().any(|c| c.id == "cond_dup_base"));
        assert!(
            !committed
                .conditions
                .iter()
                .any(|c| c.id == "cond_dup_base_copy")
        );
        let sec = committed
            .sections
            .iter()
            .find(|s| s.id == "sec_dedup_test")
            .expect("sec_dedup_test present");
        assert_eq!(sec.condition_refs, vec!["cond_dup_base"]);
        assert_eq!(sec.condition_expression, "cond_dup_base");
        drop(committed);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_source_fragment_options_validation() {
        let mut ok_store = RouterStoreData::default();
        ok_store.outbound_sources.push(OutboundSource {
            id: "sub_frag_ok".to_string(),
            enabled: true,
            source_type: "subscription".to_string(),
            tls_fragment_mode: "tcp_fragment".to_string(),
            tcp_fragment_length: "20-60".to_string(),
            tcp_fragment_delay: "0-2ms".to_string(),
            ..Default::default()
        });
        let report_ok = analyze_config_plan(&ok_store);
        assert!(report_ok.valid, "unexpected errors: {:?}", report_ok.errors);

        let mut bad_store = RouterStoreData::default();
        bad_store.outbound_sources.push(OutboundSource {
            id: "sub_frag_bad".to_string(),
            enabled: true,
            source_type: "proxy_links".to_string(),
            tls_fragment_mode: "bogus_mode".to_string(),
            tcp_fragment_length: "60-20".to_string(),
            tcp_fragment_delay: "bad".to_string(),
            ..Default::default()
        });
        let report_bad = analyze_config_plan(&bad_store);
        assert!(!report_bad.valid);
        let joined = report_bad.errors.join("\n");
        assert!(joined.contains("tls_fragment_mode"));
        assert!(joined.contains("tcp_fragment_length"));
        assert!(joined.contains("tcp_fragment_delay"));
    }

    #[test]
    fn test_analyze_config_plan_validates_local_ruleset_files() {
        use crate::store::{RoutingSection, TrafficCondition};

        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_tx_rs_val_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(&tmp_dir).expect("create temp dir");

        let valid_json = tmp_dir.join("valid.json");
        std::fs::write(
            &valid_json,
            r#"{"version":3,"rules":[{"domain":["example.com"]}]}"#,
        )
        .unwrap();

        let malformed_json = tmp_dir.join("malformed.json");
        std::fs::write(&malformed_json, b"{broken").unwrap();

        let no_rules_json = tmp_dir.join("no_rules.json");
        std::fs::write(&no_rules_json, r#"{"version":3}"#).unwrap();

        let wrong_rules_type_json = tmp_dir.join("wrong_rules.json");
        std::fs::write(
            &wrong_rules_type_json,
            r#"{"version":3,"rules":"not-array"}"#,
        )
        .unwrap();

        let valid_trs = tmp_dir.join("valid.trs");
        let mut trs_bytes = b"TSRS".to_vec();
        trs_bytes.resize(32, 0x01);
        std::fs::write(&valid_trs, &trs_bytes).unwrap();

        let empty_trs = tmp_dir.join("empty.trs");
        std::fs::write(&empty_trs, b"").unwrap();

        let short_trs = tmp_dir.join("short.trs");
        std::fs::write(&short_trs, b"TSRS").unwrap();

        let bad_magic_trs = tmp_dir.join("bad_magic.trs");
        std::fs::write(&bad_magic_trs, b"BADMAGIC_1234567890").unwrap();

        let valid_srs = tmp_dir.join("valid.srs");
        let srs_bytes = b"\x53\x52\x53\x02\x78\xda\x62\x00\x04\x00\x00\xff\xff\x00\x01\x00\x01";
        std::fs::write(&valid_srs, srs_bytes).unwrap();

        let empty_srs = tmp_dir.join("empty.srs");
        std::fs::write(&empty_srs, b"").unwrap();

        let short_srs = tmp_dir.join("short.srs");
        std::fs::write(&short_srs, b"SRS\x02tiny").unwrap();

        let bad_magic_srs = tmp_dir.join("bad_magic.srs");
        std::fs::write(&bad_magic_srs, b"NOT_SRS_1234567890").unwrap();

        let missing_json = tmp_dir.join("missing.json");

        // 1. Valid local JSON + .trs + .srs + remote URLs + plain built-in tokens + disabled missing file pass
        let ok_store = RouterStoreData {
            sections: vec![
                RoutingSection {
                    id: "sec_ok".to_string(),
                    enabled: true,
                    action: "direct".to_string(),
                    connection_type: "direct".to_string(),
                    rule_set_urls: vec![
                        valid_json.to_string_lossy().into_owned(),
                        "https://example.com/remote.trs".to_string(),
                        "youtube".to_string(),
                    ],
                    rule_set_with_subnets: vec![
                        valid_srs.to_string_lossy().into_owned(),
                        "http://example.com/list.json".to_string(),
                        "refilter".to_string(),
                    ],
                    condition_refs: vec!["cond_parent".to_string()],
                    ..Default::default()
                },
                RoutingSection {
                    id: "sec_disabled".to_string(),
                    enabled: false,
                    action: "direct".to_string(),
                    connection_type: "direct".to_string(),
                    rule_set_urls: vec![missing_json.to_string_lossy().into_owned()],
                    ..Default::default()
                },
            ],
            conditions: vec![
                TrafficCondition {
                    id: "cond_child".to_string(),
                    enabled: true,
                    condition_type: "atomic".to_string(),
                    rule_set: vec![valid_trs.to_string_lossy().into_owned()],
                    rule_set_with_subnets: vec![valid_json.to_string_lossy().into_owned()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "cond_parent".to_string(),
                    enabled: true,
                    condition_type: "all".to_string(),
                    children: vec!["cond_child".to_string()],
                    ..Default::default()
                },
                TrafficCondition {
                    id: "cond_disabled".to_string(),
                    enabled: false,
                    condition_type: "atomic".to_string(),
                    rule_set: vec![missing_json.to_string_lossy().into_owned()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let ok_report = analyze_config_plan(&ok_store);
        assert!(ok_report.valid, "unexpected errors: {:?}", ok_report.errors);

        // 2. Missing local file (absolute and relative)
        let mut missing_store = RouterStoreData::default();
        missing_store.sections[0].rule_set_urls = vec![
            missing_json.to_string_lossy().into_owned(),
            "./missing_rel.trs".to_string(),
        ];
        let r_missing = analyze_config_plan(&missing_store);
        assert!(!r_missing.valid);
        assert!(r_missing.errors.len() >= 2);
        assert!(r_missing.errors.iter().any(|e| e.contains("missing.json")));
        assert!(
            r_missing
                .errors
                .iter()
                .any(|e| e.contains("missing_rel.trs"))
        );

        // 3. Malformed JSON, JSON without 'rules', JSON with non-array 'rules'
        for (bad_path, expected_substr) in [
            (&malformed_json, "invalid JSON"),
            (&no_rules_json, "'rules' array"),
            (&wrong_rules_type_json, "'rules' array"),
        ] {
            let mut st = RouterStoreData::default();
            st.conditions.push(TrafficCondition {
                id: "c_json_bad".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                rule_set: vec![bad_path.to_string_lossy().into_owned()],
                ..Default::default()
            });
            let rep = analyze_config_plan(&st);
            assert!(!rep.valid, "expected invalid for {:?}", bad_path);
            assert!(
                rep.errors.iter().any(|e| e.contains(expected_substr)),
                "errors {:?} did not mention {expected_substr}",
                rep.errors
            );
        }

        // 4. Empty / truncated / bad-magic .trs and .srs in child condition & rule_set_with_subnets
        for (bad_bin, expected_substr) in [
            (&empty_trs, "is empty"),
            (&short_trs, "truncated"),
            (&bad_magic_trs, "invalid TRS magic"),
            (&empty_srs, "is empty"),
            (&short_srs, "truncated"),
            (&bad_magic_srs, "invalid SRS magic"),
        ] {
            let mut st = RouterStoreData::default();
            st.conditions.push(TrafficCondition {
                id: "c_bin_child".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                rule_set_with_subnets: vec![bad_bin.to_string_lossy().into_owned()],
                ..Default::default()
            });
            st.conditions.push(TrafficCondition {
                id: "c_bin_parent".to_string(),
                enabled: true,
                condition_type: "all".to_string(),
                children: vec!["c_bin_child".to_string()],
                ..Default::default()
            });
            let rep = analyze_config_plan(&st);
            assert!(!rep.valid, "expected invalid for {:?}", bad_bin);
            assert!(
                rep.errors.iter().any(|e| e.contains(expected_substr)),
                "errors {:?} did not mention {expected_substr}",
                rep.errors
            );
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_commit_transaction_aborts_on_bad_local_ruleset_keeping_previous_config() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_tx_abort_rs_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let store_path = tmp_dir.join("store.json");
        let core_path = tmp_dir.join("tachyon-core-config.json");
        let bad_trs = tmp_dir.join("corrupt.trs");
        std::fs::write(&bad_trs, b"not-valid-trs-data-here").unwrap();

        let state = AppState::load_or_create(&store_path).expect("load_or_create");
        let mut initial = RouterStoreData::default();
        initial.settings.core_config_path = core_path.to_string_lossy().into_owned();
        initial.settings.tun_inet4 = "172.19.0.1/30".to_string();
        initial.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
        initial.settings.tun_inet6 = "fdfe:dcba:9876::1/126".to_string();
        initial.settings.fakeip_inet6_range = "fc00::/18".to_string();
        initial.sections[0].label = "Known Good Label".to_string();
        commit_transaction(&state, initial.clone())
            .await
            .expect("initial commit succeeds");

        let before_store_bytes = std::fs::read(&store_path).expect("read initial store.json");
        let before_core_bytes = std::fs::read(&core_path).expect("read initial core config");

        let mut bad_candidate = initial.clone();
        bad_candidate.sections[0].label = "Broken Label Must Not Persist".to_string();
        bad_candidate.sections[0]
            .rule_set_with_subnets
            .push(bad_trs.to_string_lossy().into_owned());

        let err = commit_transaction(&state, bad_candidate)
            .await
            .expect_err("commit_transaction must abort in VALIDATE on bad .trs");
        assert!(
            err.to_string().contains("Transaction validation failed"),
            "unexpected error: {err}"
        );

        let guard = state.data.read().await;
        assert_eq!(guard.sections[0].label, "Known Good Label");
        assert!(guard.sections[0].rule_set_with_subnets.is_empty());
        drop(guard);

        assert_eq!(
            std::fs::read(&store_path).expect("read store.json after abort"),
            before_store_bytes
        );
        assert_eq!(
            std::fs::read(&core_path).expect("read core config after abort"),
            before_core_bytes
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_commit_transaction_on_current_thread_runtime_yields_to_concurrent_tasks() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_tx_current_thread_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let store_path = tmp_dir.join("store.json");
        let core_path = tmp_dir.join("tachyon-core-config.json");

        let rt = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(4)
            .thread_stack_size(512 * 1024)
            .enable_all()
            .build()
            .expect("build current_thread runtime");

        rt.block_on(async {
            let state = AppState::load_or_create(&store_path).expect("load_or_create");
            let mut candidate = RouterStoreData::default();
            candidate.settings.core_config_path = core_path.to_string_lossy().into_owned();
            candidate.settings.tun_inet4 = "172.19.0.1/30".to_string();
            candidate.settings.fakeip_inet4_range = "198.18.0.0/15".to_string();
            candidate.settings.tun_inet6 = "fdfe:dcba:9876::1/126".to_string();
            candidate.settings.fakeip_inet6_range = "fc00::/18".to_string();
            candidate.sections[0].label = "Current Thread Tx".to_string();

            let tick_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let tick_clone = std::sync::Arc::clone(&tick_count);
            let tx_handle =
                tokio::spawn(async move { commit_transaction(&state, candidate).await });
            let ticker = tokio::spawn(async move {
                while tick_clone.load(std::sync::atomic::Ordering::Relaxed) < 3 {
                    tick_clone.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    tokio::task::yield_now().await;
                }
            });

            let (tx_res, tick_res) = tokio::join!(tx_handle, ticker);
            tx_res
                .expect("tx join")
                .expect("commit_transaction succeeds on current_thread runtime");
            tick_res.expect("ticker join");
            assert!(
                tick_count.load(std::sync::atomic::Ordering::Relaxed) >= 3,
                "concurrent task must make progress while commit_transaction yields"
            );
        });

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_analyze_config_plan_warns_on_empty_source_and_group() {
        use crate::store::{OutboundGroup, OutboundSource, RoutingSection};

        let candidate = RouterStoreData {
            outbound_sources: vec![OutboundSource {
                id: "src_empty".into(),
                name: "Empty Sub".into(),
                source_type: "subscription".into(),
                enabled: true,
                ..Default::default()
            }],
            outbound_groups: vec![OutboundGroup {
                id: "grp_empty".into(),
                enabled: true,
                name: "Empty Group".into(),
                source_refs: vec!["src_empty".into()],
                filter_mode: "include".into(),
                include_servers: vec!["NonExistent".into()],
                ..Default::default()
            }],
            sections: vec![RoutingSection {
                id: "ai".into(),
                label: "AI".into(),
                enabled: true,
                connection_type: "proxy".into(),
                outbound_source_refs: vec!["src_empty".into()],
                outbound_group_refs: vec!["grp_empty".into()],
                ..Default::default()
            }],
            ..Default::default()
        };

        let report = analyze_config_plan(&candidate);
        assert!(
            report.valid,
            "warnings must not invalidate plan: {:?}",
            report.errors
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("src_empty") && w.contains("0 candidates")),
            "expected empty source warning, got {:?}",
            report.warnings
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("grp_empty") && w.contains("0 candidates")),
            "expected empty group warning, got {:?}",
            report.warnings
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("effective outbound pool is empty")),
            "expected empty pool warning, got {:?}",
            report.warnings
        );
    }

    #[test]
    fn test_analyze_config_plan_with_compiled_matches_compile_core_config() {
        let data = RouterStoreData::default();
        let (plan, compiled) = analyze_config_plan_with_compiled(&data);
        let standalone_plan = analyze_config_plan(&data);
        assert_eq!(plan.valid, standalone_plan.valid);
        assert_eq!(plan.errors, standalone_plan.errors);
        assert_eq!(plan.warnings, standalone_plan.warnings);
        assert_eq!(plan.summary, standalone_plan.summary);
        let direct_core = config_gen::compile_core_config(&data).expect("compile core");
        assert_eq!(compiled.expect("compiled core present"), direct_core);

        let mut tdns_data = RouterStoreData::default();
        tdns_data.settings.dns_servers = vec![
            "tdns://0123456789abcdef:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA@203.0.113.53:853"
                .into(),
        ];
        let (tdns_plan, tdns_compiled) = analyze_config_plan_with_compiled(&tdns_data);
        assert!(tdns_plan.valid);
        assert_eq!(
            tdns_compiled.expect("tdns compiled core present"),
            config_gen::compile_core_config(&tdns_data).expect("compile tdns core")
        );
    }

    #[tokio::test]
    async fn test_commit_transaction_reuses_compiled_config_and_aborts_on_invalid() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_tx_reuse_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let store_path = tmp_dir.join("store.json");
        let core_path = tmp_dir.join("core.json");
        let history_dir = tmp_dir.join("history");

        let state = AppState::load_or_create(&store_path).expect("load store");
        let mut candidate = {
            let current = state.data.read().await;
            clone_store_boxed(&current)
        };
        candidate.settings.core_config_path = core_path.to_string_lossy().into_owned();
        candidate.settings.tun_inet4 = "172.19.0.1/30".into();
        candidate.settings.fakeip_inet4_range = "198.18.0.0/15".into();
        candidate.settings.tun_inet6 = "fdfe:dcba:9876::1/126".into();
        candidate.settings.fakeip_inet6_range = "fc00::/18".into();
        candidate.sections[0].label = "Committed Reuse".into();

        let report = commit_transaction_boxed_in_history_dir(
            &state,
            candidate,
            "save",
            Some(history_dir.clone()),
        )
        .await
        .expect("commit should succeed");
        assert!(report.valid);
        let written_core: Value =
            serde_json::from_slice(&std::fs::read(&core_path).expect("read written core"))
                .expect("valid core json");
        let expected_core = {
            let committed = state.data.read().await;
            config_gen::compile_core_config(&committed).expect("compile committed")
        };
        assert_eq!(written_core, expected_core);

        #[cfg(feature = "config-history")]
        {
            let rev_count = crate::config_history::list_revisions_in(&history_dir).len();
            assert_eq!(rev_count, 1);
        }
        #[cfg(not(feature = "config-history"))]
        let _ = &history_dir;

        let before_store = std::fs::read(&store_path).expect("read store");
        let before_core = std::fs::read(&core_path).expect("read core");

        let mut bad_candidate = {
            let current = state.data.read().await;
            clone_store_boxed(&current)
        };
        bad_candidate.settings.fakeip_inet4_range = "not-a-cidr".into();
        bad_candidate.sections[0].label = "Must Abort".into();
        let err = commit_transaction_boxed_in_history_dir(
            &state,
            bad_candidate,
            "save",
            Some(history_dir.clone()),
        )
        .await
        .expect_err("invalid candidate must abort");
        assert!(err.to_string().contains("Transaction validation failed"));
        assert_eq!(std::fs::read(&store_path).expect("store"), before_store);
        assert_eq!(std::fs::read(&core_path).expect("core"), before_core);
        #[cfg(feature = "config-history")]
        assert_eq!(
            crate::config_history::list_revisions_in(&history_dir).len(),
            1
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_analyze_config_plan_warnings_and_errors_with_prepared_sources() {
        let mut store = RouterStoreData::default();
        store.outbound_sources = vec![
            crate::store::OutboundSource {
                id: "src_empty".into(),
                enabled: true,
                name: "EmptySrc".into(),
                source_type: "proxy_links".into(),
                ..Default::default()
            },
            crate::store::OutboundSource {
                id: "src_nonempty".into(),
                enabled: true,
                name: "FilledSrc".into(),
                source_type: "proxy_links".into(),
                proxy_links: vec![
                    "vless://11111111-2222-4333-8444-555555555555@203.0.113.10:443?encryption=none#DE-N1".into(),
                ],
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "DE-N1".to_string(),
                    protocol: "vless".to_string(),
                    server: "203.0.113.10".to_string(),
                    server_port: 443,
                    country: "DE".to_string(),
                    raw_uri: "vless://11111111-2222-4333-8444-555555555555@203.0.113.10:443?encryption=none#DE-N1".to_string(),
                    outbound_json: serde_json::json!({
                        "type": "vless",
                        "tag": "DE-N1",
                        "server": "203.0.113.10",
                        "server_port": 443,
                        "uuid": "11111111-2222-4333-8444-555555555555"
                    }),
                }],
                ..Default::default()
            },
        ];
        store.conditions = vec![crate::store::TrafficCondition {
            id: "cond_1".into(),
            enabled: true,
            name: "Cond1".into(),
            condition_type: "atomic".into(),
            domains: vec!["example.org".into()],
            ..Default::default()
        }];
        store.sections = vec![crate::store::RoutingSection {
            id: "sec_empty_warn".into(),
            enabled: true,
            label: "WarnSec".into(),
            connection_type: "proxy".into(),
            action: "proxy".into(),
            condition_refs: vec!["cond_1".into()],
            outbound_source_refs: vec!["src_empty".into()],
            ..Default::default()
        }];
        let plan = analyze_config_plan(&store);
        assert!(plan.valid, "empty source produces warnings, not errors");
        assert!(
            plan.warnings
                .iter()
                .any(|w| w.contains("contributes 0 candidates")),
            "expected zero-candidates warning, got {:?}",
            plan.warnings
        );
        assert!(
            plan.warnings
                .iter()
                .any(|w| w.contains("effective outbound pool is empty")),
            "expected empty effective pool warning, got {:?}",
            plan.warnings
        );

        // Switching ref to a populated source eliminates both empty-pool warnings
        store.sections[0].outbound_source_refs = vec!["src_nonempty".into()];
        let (clean_plan, compiled) = analyze_config_plan_with_compiled(&store);
        assert!(clean_plan.valid);
        assert!(
            !clean_plan
                .warnings
                .iter()
                .any(|w| w.contains("contributes 0 candidates")
                    || w.contains("effective outbound pool is empty")),
            "unexpected empty warnings: {:?}",
            clean_plan.warnings
        );
        assert!(compiled.is_some());
    }

    #[test]
    fn test_compute_store_fingerprint_deterministic_across_registry_order() {
        let mut s1 = RouterStoreData::default();
        let mut s2 = s1.clone();
        s2.device_registry.clear();
        let mk_dev = |mac: &str| crate::store::DeviceMeta {
            custom_name: mac.to_string(),
            ..Default::default()
        };
        for mac in ["aa:01", "aa:02", "aa:03", "aa:04", "aa:05"] {
            s1.device_registry.insert(mac.to_string(), mk_dev(mac));
        }
        for mac in ["aa:05", "aa:03", "aa:01", "aa:04", "aa:02"] {
            s2.device_registry.insert(mac.to_string(), mk_dev(mac));
        }
        assert_eq!(
            compute_store_fingerprint(&s1),
            compute_store_fingerprint(&s2)
        );

        s2.sections[0].label = "Modified".to_string();
        assert_ne!(
            compute_store_fingerprint(&s1),
            compute_store_fingerprint(&s2)
        );
    }

    #[test]
    fn test_compute_store_fingerprint_detects_structural_changes_and_skips_oversized_node_json() {
        let mut s1 = RouterStoreData::default();
        let large_nodes: Vec<crate::store::ParsedProxyNode> = (0..300)
            .map(|i| crate::store::ParsedProxyNode {
                tag: format!("Node-{i}"),
                protocol: "vless".to_string(),
                server: format!("198.51.100.{}", i % 250),
                server_port: 443,
                country: "DE".to_string(),
                raw_uri: format!("vless://uuid-{i}@198.51.100.1:443#Node-{i}"),
                outbound_json: json!({
                    "type": "vless",
                    "tag": format!("Node-{i}"),
                    "tls": { "reality": { "short_id": format!("{i:08x}") } }
                }),
            })
            .collect();
        let sub_idx = s1.outbound_sources.len();
        s1.outbound_sources.push(crate::store::OutboundSource {
            id: "sub_big".to_string(),
            source_type: "subscription".to_string(),
            cached_nodes: large_nodes,
            ..Default::default()
        });

        let mut s2 = s1.clone();
        // Churn strictly inside node `outbound_json` / `raw_uri` must NOT trigger re-hashing of ASTs.
        s2.outbound_sources[sub_idx].cached_nodes[0].outbound_json["tls"]["reality"]["short_id"] =
            json!("deadbeef");
        s2.outbound_sources[sub_idx].cached_nodes[0].raw_uri = "vless://other".to_string();
        assert_eq!(
            compute_store_fingerprint(&s1),
            compute_store_fingerprint(&s2)
        );

        // Selection change, head/tail node tag change, or node count change MUST change fingerprint.
        let mut s3 = s1.clone();
        s3.sections[0].active_selected_tag = "Node-42".to_string();
        assert_ne!(
            compute_store_fingerprint(&s1),
            compute_store_fingerprint(&s3)
        );

        let mut s4 = s1.clone();
        s4.outbound_sources[sub_idx].cached_nodes.pop();
        assert_ne!(
            compute_store_fingerprint(&s1),
            compute_store_fingerprint(&s4)
        );

        let mut s5 = s1.clone();
        s5.outbound_sources[sub_idx].cached_nodes[299].tag = "Node-Last-Edited".to_string();
        assert_ne!(
            compute_store_fingerprint(&s1),
            compute_store_fingerprint(&s5)
        );
    }

    #[tokio::test]
    async fn test_commit_transaction_checked_rejects_stale_generation_and_fingerprint() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_tx_checked_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let store_path = tmp_dir.join("store.json");
        let state = AppState::load_or_create(&store_path).expect("load store");

        let (initial_gen, initial_fp, base_store) = {
            let guard = state.data.read().await;
            (
                state.store_generation(),
                compute_store_fingerprint(&guard),
                clone_store_boxed(&guard),
            )
        };

        // Concurrent user edit commits first.
        let mut edit = clone_store_boxed(&base_store);
        edit.sections[0].label = "ConcurrentUserLabel".to_string();
        commit_transaction_boxed(&state, edit, "save")
            .await
            .expect("concurrent edit commits cleanly");

        // Stale caller tries committing with old precondition -> must reject without clobbering.
        let mut stale_candidate = clone_store_boxed(&base_store);
        stale_candidate.sections[0].label = "StaleOverwrite".to_string();
        let err = commit_transaction_boxed_checked(
            &state,
            stale_candidate,
            "subscription",
            CommitPrecondition {
                expected_generation: initial_gen,
                expected_fingerprint: initial_fp,
            },
        )
        .await
        .expect_err("stale precondition must be rejected");
        assert!(
            err.downcast_ref::<StaleTransactionError>().is_some(),
            "expected StaleTransactionError, got {err:#}"
        );
        assert_eq!(
            state.data.read().await.sections[0].label,
            "ConcurrentUserLabel"
        );

        // Also reject fingerprint mismatch even if generation counter matches (in-memory edit before save).
        let same_gen = state.store_generation();
        let mut stale_fp = initial_fp;
        stale_fp[0] ^= 0xFF;
        let cand2 = clone_store_boxed(&*state.data.read().await);
        let err2 = commit_transaction_boxed_checked(
            &state,
            cand2,
            "subscription",
            CommitPrecondition {
                expected_generation: same_gen,
                expected_fingerprint: stale_fp,
            },
        )
        .await
        .expect_err("mismatched fingerprint must be rejected");
        assert!(err2.downcast_ref::<StaleTransactionError>().is_some());

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[cfg(feature = "monitoring-full")]
    #[test]
    fn preview_section_reorder_reports_wide_bypass_conflict_and_undetermined_guard() {
        let mut store = RouterStoreData::default();
        store.outbound_sources.push(crate::store::OutboundSource {
            id: "vless_1".to_string(),
            enabled: true,
            source_type: "vless".to_string(),
            server: "198.51.100.10".to_string(),
            server_port: 443,
            ..Default::default()
        });
        store.sections = vec![
            crate::store::RoutingSection {
                id: "sec_host_vpn".to_string(),
                enabled: true,
                label: "Host VPN".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                user_subnets: vec!["10.1.2.3/32".to_string()],
                outbound_source_refs: vec!["vless_1".to_string()],
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "bypass_wide".to_string(),
                enabled: true,
                label: "Bypass Wide".to_string(),
                action: "bypass".to_string(),
                connection_type: "direct".to_string(),
                user_subnets: vec!["10.0.0.0/8".to_string()],
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "sec_geo".to_string(),
                enabled: true,
                label: "Geo Section".to_string(),
                action: "proxy".to_string(),
                connection_type: "proxy".to_string(),
                geoip_codes: vec!["ru".to_string()],
                outbound_source_refs: vec!["vless_1".to_string()],
                ..Default::default()
            },
        ];

        let moves = vec![SectionMove {
            from: "bypass_wide".to_string(),
            to: "sec_host_vpn".to_string(),
        }];
        let plan = preview_section_reorder(&store, &moves);

        assert!(
            plan.route_warnings
                .iter()
                .any(|w| w.code == "cidr_conflict" && w.shadowed_by == "bypass_wide"),
            "expected cidr_conflict warning when moving wide bypass above host VPN: {:?}",
            plan.route_warnings
        );
        assert!(
            plan.route_regressions.iter().any(|r| {
                r.before_section == "sec_host_vpn"
                    && r.after_section == "bypass_wide"
                    && !r.undetermined
            }),
            "expected route regression for 10.1.2.3 moved from sec_host_vpn to bypass_wide: {:?}",
            plan.route_regressions
        );
    }

    #[test]
    fn test_source_policies_scope_warning_tproxy_required() {
        use crate::store::{RouterStoreData, RoutingSection, TrafficCondition};

        // tun + section policy -> warning, plan stays valid
        let mut d = RouterStoreData::factory_defaults();
        d.settings.proxy_mode = "tun".into();
        d.sections.push(RoutingSection {
            id: "Main".into(),
            enabled: true,
            source_policies: vec!["Test".into()],
            ..Default::default()
        });
        d.conditions.push(TrafficCondition {
            id: "condA".into(),
            enabled: true,
            source_policies: vec!["VPN".into()],
            ..Default::default()
        });
        let report = analyze_config_plan(&d);
        assert!(
            report.valid,
            "soft warning must not invalidate: {:?}",
            report.errors
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("Main") && w.contains("proxy_mode=tproxy")),
            "section warning expected: {:?}",
            report.warnings
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("condA") && w.contains("proxy_mode=tproxy")),
            "condition warning expected: {:?}",
            report.warnings
        );

        // tproxy (case-insensitive) -> no warning
        let mut t = RouterStoreData::factory_defaults();
        t.settings.proxy_mode = "TPROXY".into();
        t.sections.push(RoutingSection {
            id: "Main".into(),
            enabled: true,
            source_policies: vec!["Test".into()],
            ..Default::default()
        });
        let rt = analyze_config_plan(&t);
        assert!(
            !rt.warnings.iter().any(|w| w.contains("proxy_mode=tproxy")),
            "no warning when tproxy: {:?}",
            rt.warnings
        );

        // disabled section / empty source_policies -> no warning
        let mut s = RouterStoreData::factory_defaults();
        s.settings.proxy_mode = "tun".into();
        s.sections.push(RoutingSection {
            id: "Off".into(),
            enabled: false,
            source_policies: vec!["Test".into()],
            ..Default::default()
        });
        s.sections.push(RoutingSection {
            id: "Empty".into(),
            enabled: true,
            source_policies: vec![],
            ..Default::default()
        });
        let rs = analyze_config_plan(&s);
        assert!(
            !rs.warnings
                .iter()
                .any(|w| w.contains("Off") || w.contains("Empty")),
            "disabled/empty must not warn: {:?}",
            rs.warnings
        );
    }

    #[test]
    fn test_compute_restart_impact_detects_cold_restart_fields() {
        let prev = RouterStoreData::factory_defaults();
        let same = prev.clone();
        assert_eq!(compute_restart_impact(&prev, &same), "hot_reload");

        let mut changed_mode = prev.clone();
        changed_mode.settings.proxy_mode = "tproxy".to_string();
        if prev.settings.proxy_mode.eq_ignore_ascii_case("tproxy") {
            changed_mode.settings.proxy_mode = "ebpf".to_string();
        }
        assert_eq!(compute_restart_impact(&prev, &changed_mode), "cold_restart");

        let mut changed_dns_label = prev.clone();
        changed_dns_label.settings.router_name = "Renamed".to_string();
        assert_eq!(
            compute_restart_impact(&prev, &changed_dns_label),
            "hot_reload"
        );
    }

    #[test]
    fn test_commit_yaml_store_never_writes_config_json() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let dir = std::env::temp_dir().join(format!(
                "tachyon_zero_cfg_json_{}_{}",
                std::process::id(),
                crate::crypto_gen::generate_hex(4)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let yaml_path = dir.join("tachyon.yaml");
            let fallback_json = dir.join("tachyon-core-config.json");
            let hist_dir = dir.join("history");

            let state = AppState::load_or_create(yaml_path.clone()).unwrap();
            let mut candidate = state.data.read().await.clone();
            candidate.settings.core_config_path = "/etc/tachyon-core/config.json".to_string();
            candidate.settings.router_name = "UnifiedYamlTest".to_string();

            let res = commit_transaction_boxed_checked_in_history_dir(
                &state,
                Box::new(candidate),
                "test",
                Some(hist_dir),
                None,
            )
            .await;
            assert!(res.is_ok(), "commit failed: {res:?}");
            assert!(yaml_path.is_file(), "tachyon.yaml must exist");
            let saved_yaml = std::fs::read_to_string(&yaml_path).unwrap();
            assert!(
                saved_yaml.contains("UnifiedYamlTest"),
                "tachyon.yaml must contain committed router_name"
            );
            assert!(
                !fallback_json.exists(),
                "tachyon-core-config.json fallback must not be written when using tachyon.yaml"
            );
            let _ = std::fs::remove_dir_all(&dir);
        });
    }
}
