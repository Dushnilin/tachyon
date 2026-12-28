//! Native `tachyon-core` Desync Strategy Fuzzer & Isolated Sandbox Benchmark Runner.
//!
//! Spawns ephemeral `tachyon-core` instances bound to `127.0.0.1:<port>` with
//! `routing_mark = 0x40000000` (`1073741824`, matching `BYPASS_FWMARK`) so probes
//! traverse the real WAN path without mutating `nftables` or interrupting active LAN sessions.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream as TokioTcpStream, UdpSocket as TokioUdpSocket};
use tokio::process::Command;

use crate::crypto_gen;
use crate::store::{PortableAtomicU64, unix_now_secs};

const SANDBOX_ROUTING_MARK: u32 = crate::net_stack::BYPASS_FWMARK_U32; // 1_073_741_824 (matches net_stack::BYPASS_FWMARK)
pub const TUN_BYPASS_ROUTING_MARK: u32 = 8226; // 0x2022 (matches TUN default_mark)

pub fn inspect_routing_mark_for_proxy_mode(proxy_mode: &str) -> u32 {
    if proxy_mode.trim().eq_ignore_ascii_case("tun") {
        TUN_BYPASS_ROUTING_MARK
    } else {
        SANDBOX_ROUTING_MARK
    }
}
fn state_file() -> std::path::PathBuf {
    crate::store::runtime_state_dir().join("fuzzer-state.json")
}
fn patterns_file() -> std::path::PathBuf {
    crate::store::runtime_state_dir()
        .join("ui-state")
        .join("fuzzer-patterns.json")
}
fn history_file() -> std::path::PathBuf {
    crate::store::runtime_state_dir()
        .join("ui-state")
        .join("fuzzer-history.json")
}
fn ai_strategies_file() -> std::path::PathBuf {
    crate::store::runtime_state_dir().join("fuzzer_ai_strategies.json")
}
const MAX_FUZZER_STATE_BYTES: usize = 48_000;
const MAX_FUZZER_ENDPOINTS: usize = 12;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

static FUZZER_STATE: OnceLock<Mutex<Value>> = OnceLock::new();
static FUZZER_ABORT: AtomicBool = AtomicBool::new(false);
static FUZZER_ACTIVE_PID: AtomicU32 = AtomicU32::new(0);
static FUZZER_JOB_SEQ: PortableAtomicU64 = PortableAtomicU64::new(1);
static FUZZER_ACTIVE_GEN: PortableAtomicU64 = PortableAtomicU64::new(0);
static FUZZER_START_GATE: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static FUZZER_TASK_SLOT: OnceLock<tokio::sync::Mutex<FuzzerTaskSlot>> = OnceLock::new();

#[derive(Default)]
struct FuzzerTaskSlot {
    active_gen: u64,
    abort_flag: Option<Arc<AtomicBool>>,
    task_handle: Option<tokio::task::JoinHandle<()>>,
}

fn start_gate() -> &'static tokio::sync::Mutex<()> {
    FUZZER_START_GATE.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn task_slot() -> &'static tokio::sync::Mutex<FuzzerTaskSlot> {
    FUZZER_TASK_SLOT.get_or_init(|| tokio::sync::Mutex::new(FuzzerTaskSlot::default()))
}

fn is_run_aborted(run_gen: u64, run_abort: &AtomicBool) -> bool {
    run_abort.load(Ordering::Acquire)
        || FUZZER_ABORT.load(Ordering::Acquire)
        || FUZZER_ACTIVE_GEN.load(Ordering::Acquire) != run_gen
}

fn save_state_if_gen(run_gen: u64, val: &Value) -> bool {
    if FUZZER_ACTIVE_GEN.load(Ordering::Acquire) != run_gen {
        return false;
    }
    save_state(val);
    true
}

async fn kill_active_fuzzer_pid() {
    let pid = FUZZER_ACTIVE_PID.swap(0, Ordering::SeqCst);
    if pid > 1 && cfg!(target_os = "linux") {
        let mut cmd = Command::new("kill");
        cmd.args(["-9", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let _ = tokio::time::timeout(Duration::from_secs(2), cmd.status()).await;
    }
}

async fn stop_active_benchmark_locked() {
    FUZZER_ABORT.store(true, Ordering::SeqCst);
    FUZZER_ACTIVE_GEN.fetch_add(1, Ordering::AcqRel);

    let (prev_abort, prev_handle) = {
        let mut slot = task_slot().lock().await;
        slot.active_gen = FUZZER_ACTIVE_GEN.load(Ordering::Acquire);
        (slot.abort_flag.take(), slot.task_handle.take())
    };
    if let Some(flag) = prev_abort {
        flag.store(true, Ordering::SeqCst);
    }

    kill_active_fuzzer_pid().await;

    if let Some(mut handle) = prev_handle
        && tokio::time::timeout(Duration::from_millis(250), &mut handle)
            .await
            .is_err()
    {
        handle.abort();
        let _ = handle.await;
    }
}

async fn launch_serialized_fuzzer_task<F, Fut>(initial_state: Option<&Value>, make_worker: F) -> u64
where
    F: FnOnce(u64, Arc<AtomicBool>) -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    stop_active_benchmark_locked().await;

    let run_gen = FUZZER_ACTIVE_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    let run_abort = Arc::new(AtomicBool::new(false));
    FUZZER_ABORT.store(false, Ordering::SeqCst);

    if let Some(state_val) = initial_state {
        save_state(state_val);
    }

    let worker_abort = Arc::clone(&run_abort);
    let fut = make_worker(run_gen, worker_abort);
    let handle = tokio::spawn(async move {
        fut.await;
        if FUZZER_ACTIVE_GEN.load(Ordering::Acquire) == run_gen
            && let Ok(mut slot) = task_slot().try_lock()
            && slot.active_gen == run_gen
        {
            slot.abort_flag = None;
            slot.task_handle = None;
        }
    });

    let mut slot = task_slot().lock().await;
    slot.active_gen = run_gen;
    slot.abort_flag = Some(run_abort);
    slot.task_handle = Some(handle);
    run_gen
}

#[derive(Clone, Debug)]
pub struct StrategySpec {
    pub id: String,
    pub name: String,
    pub args: String,
    pub description: String,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProbeEndpoint {
    url: String,
    target_name: String,
    probe_kind: String,
    allow_api_status: bool,
    optional: bool,
}

#[derive(Clone, Debug)]
struct SingleProbeMetrics {
    target_name: String,
    url: String,
    success: bool,
    optional: bool,
    http_code: u16,
    handshake_ms: u32,
    ttfb_ms: u32,
    speed_kbps: u32,
    data_bytes: u64,
    data_verified: bool,
    dpi_verdict: &'static str,
    exit_code: i32,
    error: String,
}

fn idle_state_json() -> Value {
    json!({
        "success": true,
        "running": false,
        "completed": false,
        "aborted": false,
        "engine": "desync",
        "target": "youtube_suite",
        "url": "",
        "mode": "presets",
        "phase": "idle",
        "stage": 0,
        "started_at": 0,
        "finished_at": 0,
        "total_strategies": 0,
        "current_index": 0,
        "current_strategy": null,
        "progress_pct": 0,
        "best_strategy": null,
        "dpi_detection": null,
        "results": []
    })
}

fn state_lock() -> &'static Mutex<Value> {
    FUZZER_STATE.get_or_init(|| {
        if let Ok(raw) = std::fs::read_to_string(state_file())
            && let Ok(mut parsed) = serde_json::from_str::<Value>(&raw)
            && parsed.is_object()
        {
            if parsed.get("running").and_then(Value::as_bool) == Some(true)
                && let Some(obj) = parsed.as_object_mut()
            {
                obj.insert("running".into(), json!(false));
                obj.insert("aborted".into(), json!(true));
            }
            return Mutex::new(parsed);
        }
        Mutex::new(idle_state_json())
    })
}

fn slim_sub_probes_compact(item: &mut Value) {
    let Some(obj) = item.as_object_mut() else {
        return;
    };
    let Some(arr) = obj.get("sub_probes").and_then(Value::as_array) else {
        return;
    };
    let compact: Vec<Value> = arr
        .iter()
        .take(MAX_FUZZER_ENDPOINTS)
        .map(|sp| {
            let name: String = sp
                .get("target_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(32)
                .collect();
            json!({
                "target_name": name,
                "success": sp.get("success").and_then(Value::as_bool).unwrap_or(false),
                "http_code": sp.get("http_code").and_then(Value::as_u64).unwrap_or(0),
                "ttfb_ms": sp.get("ttfb_ms").and_then(Value::as_u64).unwrap_or(0)
            })
        })
        .collect();
    obj.insert("sub_probes".into(), Value::Array(compact));
}

fn strip_sub_probes_minimal(item: &mut Value) {
    let Some(obj) = item.as_object_mut() else {
        return;
    };
    if let Some(arr) = obj.get("sub_probes").and_then(Value::as_array) {
        let minimal: Vec<Value> = arr
            .iter()
            .map(|sp| {
                json!({
                    "success": sp.get("success").and_then(Value::as_bool).unwrap_or(false)
                })
            })
            .collect();
        obj.insert("sub_probes".into(), Value::Array(minimal));
    }
    obj.remove("endpoints");
}

pub fn cap_state_json_under_limit(val: &Value, max_bytes: usize) -> Value {
    if serde_json::to_string(val)
        .map(|s| s.len() <= max_bytes)
        .unwrap_or(true)
    {
        return val.clone();
    }

    let mut out = val.clone();
    if let Some(results) = out.get_mut("results").and_then(Value::as_array_mut) {
        for r in results.iter_mut() {
            slim_sub_probes_compact(r);
        }
    }
    if let Some(best) = out.get_mut("best_strategy")
        && best.is_object()
    {
        slim_sub_probes_compact(best);
    }
    if serde_json::to_string(&out)
        .map(|s| s.len() <= max_bytes)
        .unwrap_or(true)
    {
        return out;
    }

    if let Some(results) = out.get_mut("results").and_then(Value::as_array_mut) {
        for r in results.iter_mut() {
            strip_sub_probes_minimal(r);
        }
    }
    if let Some(best) = out.get_mut("best_strategy")
        && best.is_object()
    {
        strip_sub_probes_minimal(best);
    }

    loop {
        let len = serde_json::to_string(&out).map(|s| s.len()).unwrap_or(0);
        if len <= max_bytes {
            break;
        }
        let Some(results) = out.get_mut("results").and_then(Value::as_array_mut) else {
            break;
        };
        if results.is_empty() {
            break;
        }
        let cut = (results.len() * 3 / 4).min(results.len() - 1);
        results.truncate(cut);
    }
    out
}

fn save_state(val: &Value) {
    let capped = cap_state_json_under_limit(val, MAX_FUZZER_STATE_BYTES);
    if let Ok(mut guard) = state_lock().lock() {
        *guard = capped.clone();
    }
    if cfg!(target_os = "linux") {
        let rt_dir = crate::store::runtime_state_dir();
        let _ = std::fs::create_dir_all(&rt_dir);
        if let Ok(raw) = serde_json::to_string(&capped) {
            let _ = std::fs::write(state_file(), raw.as_bytes());
        }
    }
}

pub fn get_status() -> Value {
    state_lock()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| idle_state_json())
}

pub fn default_patterns_config() -> Value {
    json!({
        "zapret2": {
            "splits": ["1", "2", "midsld", "sniext+1"],
            "foolings": ["tcp_md5", "badsum"],
            "ttls": [4, 5, 6],
            "seqovls": ["1", "2"],
            "wsizes": ["1"],
            "payloads": ["tls_client_hello"]
        },
        "zapret": {
            "splits": ["1", "midsld"],
            "foolings": ["badseq", "md5sig"],
            "ttls": [4, 6],
            "split_modes": ["fake,split2"]
        },
        "byedpi": {
            "splits": ["1", "midsld"],
            "disorders": ["1"],
            "ttls": [4, 6],
            "oobs": ["1"],
            "autos": ["t,r,a,s"],
            "tlsrecs": ["1+sniext"],
            "ipfrags": ["24"]
        },
        "desync": {
            "modes": ["fake_disorder", "fake_split", "fakedsplit", "fakeddisorder", "firstbyte", "tlsrec", "disorder", "split", "oob"],
            "split_poses": ["sni", "midsld", "1,sni", "sni,endhost-1", 1, 2],
            "fake_ttls": [4, 5, 6, 8],
            "fake_snis": ["www.google.com", "ozon.ru", "rzd.ru", "ya.ru", "dl.google.com"],
            "repeats": [1, 2, 3, 4],
            "split_delays": [1, 2, 3],
            "udp_fakes": [true, false]
        },
        "custom_strategies": []
    })
}

pub fn get_patterns() -> Value {
    if let Ok(raw) = std::fs::read_to_string(patterns_file())
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && val.get("patterns").and_then(|p| p.get("desync")).is_some()
    {
        return val;
    }
    json!({
        "success": true,
        "patterns": default_patterns_config()
    })
}

pub fn save_patterns(raw_arg: &str) -> Value {
    let parsed =
        serde_json::from_str::<Value>(raw_arg).unwrap_or_else(|_| default_patterns_config());
    let patterns = if parsed.get("desync").is_some() {
        parsed
    } else if let Some(inner) = parsed.get("patterns").cloned() {
        inner
    } else {
        default_patterns_config()
    };
    let payload = json!({
        "success": true,
        "message": "Паттерны матрицы сохранены",
        "patterns": patterns
    });
    if cfg!(target_os = "linux") {
        let ui_dir = crate::store::runtime_state_dir().join("ui-state");
        let _ = std::fs::create_dir_all(&ui_dir);
        if let Ok(s) = serde_json::to_string(&payload) {
            let _ = crypto_gen::write_file_if_changed(patterns_file(), s.as_bytes());
        }
    }
    payload
}

pub fn reset_patterns() -> Value {
    let _ = std::fs::remove_file(patterns_file());
    json!({
        "success": true,
        "message": "Паттерны сброшены к заводским значениям",
        "patterns": default_patterns_config()
    })
}

pub fn builtin_desync_strategies() -> Vec<StrategySpec> {
    let items: &[(&str, &str, &str, &str)] = &[
        (
            "ds_preset_auto",
            "Adaptive Auto-Tune (tachyon-core)",
            "preset=auto",
            "Автоматический адаптивный выбор параметров сегментации и TTL на лету",
        ),
        (
            "ds_preset_fake_disorder",
            "Preset: Fake + Disorder @ SNI",
            "preset=fake_disorder",
            "Отправка ложного пакета с AutoTTL и обратным порядком сегментов TLS",
        ),
        (
            "ds_preset_fake_split",
            "Preset: Fake + Split @ SNI",
            "preset=fake_split",
            "Ложный ClientHello с AutoTTL и разделением записи по полю SNI",
        ),
        (
            "ds_preset_multi_disorder",
            "Preset: Multi-Disorder (SNI + EndHost)",
            "preset=multi_disorder",
            "Многоточечная перестановка сегментов TLS вокруг SNI и конца имени хоста",
        ),
        (
            "ds_preset_multi_split",
            "Preset: Multi-Split (1 + SNI)",
            "preset=multi_split",
            "Двухточечная сегментация первого байта и расширения SNI",
        ),
        (
            "ds_preset_tlsrec",
            "Preset: TLS Record Fragmentation",
            "preset=tlsrec",
            "Дробление TLS ClientHello на уровне записей протокола без модификации TTL",
        ),
        (
            "ds_hostfakesplit_md5_badack",
            "HostFakeSplit + Disorder (MD5+BadACK, seqovl=4)",
            "mode=fake_disorder split_pos=sni,endhost-1 fooling=md5_badack fake_sni=rzd.ru seqovl=4 repeats=2",
            "Двухточечный разрез SNI с перекрытием seqovl=4 и комбинированным MD5+BadACK",
        ),
        (
            "ds_7point_multidisorder",
            "7-Point Multi-Disorder (ozon.ru, seqovl=6)",
            "mode=fake_disorder split_pos=1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1 fooling=md5_badack fake_sni=ozon.ru seqovl=6 repeats=3",
            "Семиточечная перестановка сегментов TCP с перекрытием последовательности",
        ),
        (
            "ds_fakesplit_midsld_autottl",
            "Fake + Split @ MidSLD (AutoTTL, google.com)",
            "mode=fake_split split_pos=midsld fooling=autottl fake_sni=www.google.com repeats=2 split_delay_ms=2",
            "Разрез посередине домена второго уровня с автоматическим расчётом TTL",
        ),
        (
            "ds_fakedisorder_midsld_autottl",
            "Fake + Disorder @ MidSLD (AutoTTL, ya.ru)",
            "mode=fake_disorder split_pos=midsld fooling=autottl fake_sni=ya.ru repeats=2 split_delay_ms=2",
            "Обратный порядок сегментов на середине домена с маскировкой под ya.ru",
        ),
        (
            "ds_fakesplit_badseq_ttl5",
            "Fake + Split @ SNI (BadSeq, TTL=5)",
            "mode=fake_split split_pos=sni fooling=badseq fake_ttl=5 fake_sni=ozon.ru repeats=2 split_delay_ms=2",
            "Смещение номера последовательности TCP с фиксированным TTL=5",
        ),
        (
            "ds_fakesplit_md5sig_ttl6",
            "Fake + Split @ SNI (TCP MD5Sig, TTL=6)",
            "mode=fake_split split_pos=sni fooling=md5sig fake_ttl=6 fake_sni=www.google.com repeats=2 split_delay_ms=2",
            "Опция заголовка TCP MD5 (RFC 2385) с разделением на границе SNI",
        ),
        (
            "ds_fakedisorder_1_sni_badack_ttl4",
            "Multi Fake + Disorder 1+SNI (BadACK, TTL=4)",
            "mode=fake_disorder split_pos=1,sni fooling=badack fake_ttl=4 fake_sni=vk.com repeats=2",
            "Двойной разрез 1+SNI с модификацией подтверждения TCP ACK и малым TTL",
        ),
        (
            "ds_tlsrec_midsld_first",
            "TLS Record Split @ MidSLD (tlsrec_first)",
            "mode=tlsrec split_pos=midsld tlsrec_first=true split_delay_ms=1",
            "Разделение первой TLS-записи посередине SLD без инжекции ложных пакетов",
        ),
        (
            "ds_disorder_wsize2",
            "Window Clamp wsize=2 + Disorder @ 1,MidSLD",
            "mode=disorder split_pos=1,midsld split_delay_ms=2 wsize=2",
            "Ограничение TCP-окна при рукопожатии и обратный порядок отправки сегментов",
        ),
        (
            "ds_syndata_fakesplit",
            "TCP SYN-Data + Fake Split @ SNI",
            "mode=fake_split split_pos=sni fooling=autottl fake_sni=dl.google.com repeats=2 syndata=true",
            "Раннее вложение полезных данных и сегментация на границе SNI",
        ),
        (
            "ds_youtube_quic_hybrid",
            "Hybrid TCP + QUIC UDP Burst (YouTube / H3)",
            "mode=fake_disorder split_pos=sni fooling=autottl fake_sni=www.google.com repeats=3 udp_fake=true udp_repeats=4 udp_fake_ttl=5",
            "Комбинированный профиль для потокового видео TCP 443 и инициализации QUIC UDP 443",
        ),
        (
            "ds_fakesplit_md5_badack_quic",
            "FakeSplit + MD5BadAck @ MidSLD + QUIC Burst",
            "mode=fake_split split_pos=midsld fooling=md5_badack repeats=2 udp_fake=true udp_repeats=4 udp_fake_ttl=5",
            "Боевой профиль для потокового видео с обходом постобработки через MD5+BadAck и серией QUIC-пакетов",
        ),
        (
            "ds_hostfakesplit_md5_badack_quic",
            "HostFakeSplit + MD5BadAck + QUIC Burst",
            "mode=hostfakesplit split_pos=sni,endhost-1 fooling=md5_badack fake_sni=ozon.ru repeats=2 udp_fake=true udp_repeats=4 udp_fake_ttl=5",
            "Подмена заголовка SNI с MD5+BadAck против заморозки медиа-потоков и поддержкой QUIC",
        ),
        (
            "ds_discord_voice_hybrid",
            "Discord Gateway + Voice UDP (udplen=64, 6x)",
            "mode=fake_split split_pos=midsld fooling=autottl fake_sni=cloudflare.com repeats=2 udp_fake=true udp_repeats=6 udp_fake_ttl=6 udplen=64",
            "Сегментация шлюза TLS и серия стартовых UDP-пакетов для голосовых каналов",
        ),
        (
            "ds_gaming_cs2_faceit",
            "Gaming & Matchmaking TCP+UDP (CS2 / Faceit)",
            "mode=fake_split split_pos=sni fooling=autottl fake_sni=ozon.ru repeats=2 udp_fake=true udp_repeats=6 udp_fake_ttl=5",
            "Низколатентный профиль без задержек сегментации для игровых API и UDP",
        ),
        (
            "ds_preset_disorder",
            "Pure TCP Disorder @ SNI",
            "preset=disorder",
            "Перестановка сегментов TCP без отправки ложных пакетов (нулевой риск HTTP 400)",
        ),
        (
            "ds_preset_split",
            "Pure TCP Split @ SNI",
            "preset=split",
            "Базовое разделение TCP-сегмента по смещению поля SNI",
        ),
        (
            "ds_oob_midsld",
            "TCP OOB Urgent Pointer @ MidSLD",
            "mode=oob split_pos=midsld split_delay_ms=1",
            "Внеполосный байт TCP Urgent Pointer на границе имени домена",
        ),
        (
            "ds_multidisorder_nofake_1_midsld",
            "Pure Multi-Disorder 1+SNIExt+MidSLD (No Fake)",
            "mode=multidisorder split_pos=1,sniext+1,midsld split_delay_ms=1",
            "Чистый обратный порядок сегментов без ложных пакетов для фильтров класса L0",
        ),
        (
            "ds_seqovl5_midsld",
            "Multi-Disorder + SeqOvl=5 @ MidSLD",
            "mode=multidisorder split_pos=1,sniext+1,midsld seqovl=5 split_delay_ms=1",
            "Сегментация с перекрытием последовательности seqovl=5 без инъекции TTL-фейков",
        ),
        (
            "ds_window_wsize1_wscale6",
            "Window Clamp wsize=1 + wscale=6 + Disorder",
            "mode=disorder split_pos=1,midsld wsize=1 wscale=6 split_delay_ms=1",
            "Жёсткое ограничение TCP-окна (wsize=1, scale=6) против постобработки ответа сервера",
        ),
        (
            "ds_fakedisorder_badsum_dose2",
            "Fake + Disorder @ MidSLD (BadSum, repeats=2)",
            "mode=fake_disorder split_pos=midsld fooling=badsum repeats=2",
            "Дозированная десинхронизация с повреждённой контрольной суммой (2 повтора)",
        ),
        (
            "ds_fakedsplit_seqovl384",
            "FakedSplit + Deep SeqOvl 384B (MD5 + RST Shield)",
            "mode=fakedsplit split_pos=midsld fooling=md5 tlsrec_first=true fake_sni=vk.com seqovl=384 rst_shield=true",
            "Раздвоенное перекрытие последовательности до 384 Б с защитой от инъекции RST",
        ),
        (
            "ds_fakeddisorder_seqovl512",
            "FakedDisorder + Deep SeqOvl 512B (MD5+BadAck)",
            "mode=fakeddisorder split_pos=midsld fooling=md5_badack fake_sni=www.google.com seqovl=512 rst_shield=true",
            "Глубокий out-of-order overlap до 512 Б со щитом приёма RST",
        ),
        (
            "ds_firstbyte_tlsminor",
            "FirstByte 1B Pacing + TLS Minor Version",
            "mode=firstbyte split_pos=sni firstbyte_delay_ms=35 tls_minor=3",
            "Отправка первого байта без PSH с микропаузой и мягкой модификацией версии TLS-записи",
        ),
        (
            "ds_tcbteardown_multidisorder",
            "TcbTeardown + 7-Point Multi-Disorder",
            "mode=multidisorder split_pos=1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1 fooling=tcb_teardown fake_sni=max.ru",
            "Предварительный сброс состояния транзитного парсера и 7-точечный обратный порядок сегментов",
        ),
        (
            "ds_fakesplit_pastseq",
            "FakeSplit + PastSeq Window Fooling (IP-ID Seq)",
            "mode=fake_split split_pos=sni fooling=pastseq fake_sni=gosuslugi.ru repeats=2 ip_id=seq",
            "Изолированная доставка ложных пакетов за счёт смещения sequence назад от текущего окна",
        ),
        (
            "ds_tls12_cert_breaker",
            "TLS 1.2 Cert-Stage Breaker (WS1/6 + SeqOvl=64)",
            "mode=fake_disorder split_pos=sni fooling=md5_badack tlsrec_first=true wsize=1 wscale=6 seqovl=64 fake_sni=rzd.ru rst_shield=true",
            "Защита этапа проверки сертификата TLS 1.2 через зажатое TCP-окно и 64B seqovl",
        ),
    ];

    items
        .iter()
        .map(|(id, name, args, desc)| StrategySpec {
            id: (*id).to_string(),
            name: (*name).to_string(),
            args: (*args).to_string(),
            description: (*desc).to_string(),
            source: "tachyon-core".to_string(),
        })
        .collect()
}

fn generate_combinatorial_strategies(patterns: &Value, cap: usize) -> Vec<StrategySpec> {
    let ds = patterns.get("desync");
    let modes: Vec<String> = ds
        .and_then(|d| d.get("modes"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| vec!["fake_disorder".into(), "fake_split".into(), "tlsrec".into()]);

    let split_poses: Vec<String> = ds
        .and_then(|d| d.get("split_poses"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| {
                    v.as_str()
                        .map(String::from)
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                })
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| vec!["sni".into(), "midsld".into(), "1,sni".into()]);

    let ttls: Vec<u8> = ds
        .and_then(|d| d.get("fake_ttls"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_u64().map(|n| n as u8))
                .collect()
        })
        .filter(|v: &Vec<u8>| !v.is_empty())
        .unwrap_or_else(|| vec![4, 5, 6]);

    let snis: Vec<String> = ds
        .and_then(|d| d.get("fake_snis"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| vec!["www.google.com".into(), "ozon.ru".into()]);

    let repeats: Vec<u8> = ds
        .and_then(|d| d.get("repeats"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_u64().map(|n| n as u8))
                .collect()
        })
        .filter(|v: &Vec<u8>| !v.is_empty())
        .unwrap_or_else(|| vec![2, 3]);

    let mut out = Vec::new();
    let mut seq = 1usize;
    'outer: for mode in &modes {
        for sp in &split_poses {
            if mode == "tlsrec" || mode == "split" || mode == "disorder" || mode == "oob" {
                let args = format!("mode={mode} split_pos={sp} split_delay_ms=1");
                out.push(StrategySpec {
                    id: format!("ds_matrix_{seq}"),
                    name: format!("Matrix #{seq}: {mode} @ {sp}"),
                    args,
                    description: format!("Комбинаторный профиль {mode} со смещением {sp}"),
                    source: "matrix".to_string(),
                });
                seq += 1;
                if out.len() >= cap {
                    break 'outer;
                }
            } else {
                for &ttl in ttls.iter().take(2) {
                    let sni = &snis[(seq - 1) % snis.len()];
                    let rep = repeats[(seq - 1) % repeats.len()];
                    let args = format!(
                        "mode={mode} split_pos={sp} fooling=badseq fake_ttl={ttl} fake_sni={sni} repeats={rep}"
                    );
                    out.push(StrategySpec {
                        id: format!("ds_matrix_{seq}"),
                        name: format!("Matrix #{seq}: {mode} @ {sp} TTL={ttl}"),
                        args,
                        description: format!(
                            "Комбинаторный профиль {mode} ({sp}, TTL={ttl}, SNI={sni})"
                        ),
                        source: "matrix".to_string(),
                    });
                    seq += 1;
                    if out.len() >= cap {
                        break 'outer;
                    }
                }
            }
        }
    }
    out
}

fn load_custom_strategies(patterns: &Value) -> Vec<StrategySpec> {
    let mut out = Vec::new();
    if let Some(arr) = patterns.get("custom_strategies").and_then(Value::as_array) {
        for (i, item) in arr.iter().enumerate() {
            let eng = item
                .get("engine")
                .and_then(Value::as_str)
                .unwrap_or("desync");
            if eng != "desync" {
                continue;
            }
            let Some(args) = item.get("args").and_then(Value::as_str) else {
                continue;
            };
            if args.trim().is_empty() {
                continue;
            }
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Пользовательская стратегия");
            out.push(StrategySpec {
                id: item
                    .get("id")
                    .and_then(Value::as_str)
                    .map(String::from)
                    .unwrap_or_else(|| format!("custom_ds_{}", i + 1)),
                name: name.to_string(),
                args: args.trim().to_string(),
                description: item
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("Пользовательский профиль tachyon-core desync")
                    .to_string(),
                source: "custom".to_string(),
            });
        }
    }
    out
}

pub fn is_desync_engine_installed(bin_path: &str) -> bool {
    let trimmed = bin_path.trim();
    if trimmed.is_empty() {
        return false;
    }
    let p = Path::new(trimmed);
    if p.components().count() > 1 || trimmed.contains('/') || trimmed.contains('\\') {
        return p.is_file();
    }
    if Path::new("/usr/bin").join(trimmed).is_file() {
        return true;
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            if dir.join(trimmed).is_file() {
                return true;
            }
        }
    }
    false
}

pub fn validate_engine_request(engine: &str, bin_path: &str) -> Result<&'static str, String> {
    let norm = engine.trim().to_ascii_lowercase();
    match norm.as_str() {
        "desync" => {
            if is_desync_engine_installed(bin_path) {
                Ok("desync")
            } else {
                Err("Бинарный файл tachyon-core не установлен на маршрутизаторе".to_string())
            }
        }
        "all" => Err("Режим 'all' отключён; выберите установленный движок (desync)".to_string()),
        "zapret2" | "zapret" | "byedpi" => Err(format!(
            "Движок '{norm}' не установлен в pure-Rust сборке tachyon"
        )),
        "" => Err("Не указан движок проверки стратегий".to_string()),
        other => Err(format!("Неподдерживаемый движок: '{other}'")),
    }
}

pub fn is_pure_udp_strategy(spec: &StrategySpec) -> bool {
    let a = spec.args.to_ascii_lowercase();
    if a.contains("--filter-udp") && !a.contains("--filter-tcp") {
        return true;
    }
    a.contains("udp_fake=true") && !a.contains("mode=") && !a.contains("preset=")
}

pub fn target_includes_udp(target: &str, custom_url: &str) -> bool {
    let t = target.to_ascii_lowercase();
    let cu = custom_url.to_ascii_lowercase();
    t.contains("quic_http3")
        || t.contains("gaming_udp")
        || t.contains("discord")
        || t.contains("cs2")
        || t.contains("faceit")
        || t.contains("udp://")
        || cu.contains("udp://")
}

pub fn filter_strategies_for_target(
    list: Vec<StrategySpec>,
    target: &str,
    custom_url: &str,
) -> Vec<StrategySpec> {
    if (target.trim().is_empty() && custom_url.trim().is_empty())
        || target_includes_udp(target, custom_url)
    {
        return list;
    }
    list.into_iter()
        .filter(|s| !is_pure_udp_strategy(s))
        .collect()
}

pub fn normalize_device_profile(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "desktop" | "pc" | "windows" | "macos" | "linux" | "browser" => "desktop",
        "mobile_android" | "android" => "mobile_android",
        "mobile_ios" | "ios" | "iphone" | "ipad" => "mobile_ios",
        "smart_tv" | "tv" | "webos" | "tizen" | "android_tv" | "apple_tv" => "smart_tv",
        "console" | "ps" | "ps4" | "ps5" | "xbox" | "switch" => "console",
        _ => "auto",
    }
}

pub fn infer_device_profile_from_hint(name: &str, vendor: &str, _mac: &str) -> &'static str {
    let hay = format!("{} {}", name.trim(), vendor.trim()).to_ascii_lowercase();
    if hay.trim().is_empty() {
        return "auto";
    }
    if [
        "playstation",
        "ps4",
        "ps5",
        "xbox",
        "nintendo",
        "switch",
        "steamdeck",
        "steam deck",
    ]
    .iter()
    .any(|kw| hay.contains(kw))
    {
        return "console";
    }
    if [
        "smart tv",
        "smart-tv",
        "webos",
        "tizen",
        "bravia",
        "appletv",
        "apple tv",
        "apple-tv",
        "mibox",
        "mi box",
        "mi tv",
        "shield",
        "firetv",
        "fire tv",
        "roku",
        "chromecast",
        "hisense",
        "tcl",
        "lg tv",
        "lgtv",
        "oled",
        "qled",
        "androidtv",
        "android tv",
        "kodi",
    ]
    .iter()
    .any(|kw| hay.contains(kw))
        || hay
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| matches!(tok, "tv" | "lg" | "bravia" | "webos" | "tizen"))
    {
        return "smart_tv";
    }
    if ["iphone", "ipad", "ipod", "ios"]
        .iter()
        .any(|kw| hay.contains(kw))
    {
        return "mobile_ios";
    }
    if [
        "android", "pixel", "galaxy", "xiaomi", "redmi", "poco", "oneplus", "honor", "huawei",
        "realme", "vivo", "oppo", "nothing",
    ]
    .iter()
    .any(|kw| hay.contains(kw))
    {
        return "mobile_android";
    }
    if [
        "windows",
        "win10",
        "win11",
        "workstation",
        "desktop",
        "laptop",
        "macbook",
        "imac",
        "mac-mini",
        "mac mini",
        "linux",
        "ubuntu",
        "debian",
        "arch",
        "thinkpad",
        "zenbook",
    ]
    .iter()
    .any(|kw| hay.contains(kw))
        || hay
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| matches!(tok, "pc" | "mac"))
    {
        return "desktop";
    }
    "auto"
}

pub fn get_device_profiles_catalog() -> Value {
    json!({
        "success": true,
        "profiles": [
            {
                "id": "auto",
                "name": "Общий / Авто (все устройства)",
                "name_en": "Auto / All Devices",
                "quic_policy": "optional",
                "description": "Универсальный профиль: проверка Web TLS + потоковый CDN + опциональный QUIC/HTTP3"
            },
            {
                "id": "desktop",
                "name": "ПК / Браузер (Chrome, Firefox, macOS/Linux)",
                "name_en": "Desktop / Browser",
                "quic_policy": "preferred",
                "description": "Приоритет гибридным стратегиям и сегментации крупных TLS ClientHello (sniext+1 / tlsrec / hostfakesplit)"
            },
            {
                "id": "mobile_android",
                "name": "Android (телефон / планшет)",
                "name_en": "Android Mobile",
                "quic_policy": "required",
                "description": "Упор на мобильный клиент YouTube: TLS + YouTube API + обязательная проверка QUIC UDP 443"
            },
            {
                "id": "mobile_ios",
                "name": "iPhone / iPad (iOS)",
                "name_en": "iPhone / iPad (iOS)",
                "quic_policy": "preferred",
                "description": "Оптимизация под iOS NetworkExtension/QUIC и чистую TCP-сегментацию без агрессивных OOB-флагов"
            },
            {
                "id": "smart_tv",
                "name": "Smart TV (LG WebOS, Samsung Tizen, Android TV, Apple TV)",
                "name_en": "Smart TV",
                "quic_policy": "block",
                "description": "TCP-приоритет и отключение нестабильных OOB/SYN-Data флагов, на ТВ-клиентах обычно отключается QUIC на 443/UDP"
            },
            {
                "id": "console",
                "name": "Игровая консоль (PS4/PS5, Xbox, Nintendo Switch)",
                "name_en": "Gaming Console",
                "quic_policy": "block",
                "description": "Строгий TCP TLS-обход без модификации TCP-окна и OOB для максимальной совместимости со стеком консоли"
            }
        ]
    })
}

fn strategy_device_priority(args: &str, profile: &str) -> (bool, i32) {
    let low = args.to_ascii_lowercase();
    let uses_oob_or_syndata = low.contains("mode=oob")
        || low.contains("mode=disoob")
        || low.contains("preset=oob")
        || low.contains("syndata=true")
        || low.contains("wsize=1");
    let uses_quic_burst = low.contains("udp_fake=true") || low.contains("quic_fake=true");
    let uses_clean_split = low.contains("mode=tlsrec")
        || low.contains("mode=fake_split")
        || low.contains("mode=hostfakesplit")
        || low.contains("mode=multidisorder")
        || low.contains("mode=disorder");

    match normalize_device_profile(profile) {
        "smart_tv" | "console" => {
            if uses_oob_or_syndata {
                return (false, -100);
            }
            let mut rank = 0;
            if low.contains("mode=tlsrec")
                || low.contains("mode=fake_split")
                || low.contains("mode=hostfakesplit")
            {
                rank += 20;
            }
            if !uses_quic_burst {
                rank += 10;
            }
            (true, rank)
        }
        "mobile_android" => {
            let mut rank = 0;
            if uses_quic_burst {
                rank += 30;
            }
            if uses_clean_split {
                rank += 10;
            }
            (true, rank)
        }
        "mobile_ios" => {
            if uses_oob_or_syndata {
                return (true, -40);
            }
            let mut rank = 0;
            if uses_quic_burst {
                rank += 20;
            }
            if low.contains("mode=tlsrec") || low.contains("mode=fake_split") {
                rank += 15;
            }
            (true, rank)
        }
        "desktop" => {
            let mut rank = 0;
            if low.contains("sniext")
                || low.contains("mode=tlsrec")
                || low.contains("hostfakesplit")
            {
                rank += 20;
            }
            if uses_quic_burst {
                rank += 15;
            }
            (true, rank)
        }
        _ => (true, 0),
    }
}

pub fn filter_and_rank_strategies_for_device_profile(
    list: Vec<StrategySpec>,
    target: &str,
    custom_url: &str,
    device_profile: &str,
) -> Vec<StrategySpec> {
    let base = filter_strategies_for_target(list, target, custom_url);
    let profile = normalize_device_profile(device_profile);
    if profile == "auto" {
        return base;
    }

    let mut weighted: Vec<(i32, usize, StrategySpec)> = Vec::new();
    for (idx, s) in base.iter().cloned().enumerate() {
        let (keep, weight) = strategy_device_priority(&s.args, profile);
        if keep {
            weighted.push((weight, idx, s));
        }
    }
    if weighted.is_empty() {
        return base;
    }
    weighted.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    weighted.into_iter().map(|(_, _, s)| s).collect()
}

#[cfg(test)]
pub fn get_strategies_catalog(mode: &str, engine_filter: &str, bin_path: &str) -> Value {
    get_strategies_catalog_for_target(mode, engine_filter, "", bin_path)
}

pub fn get_strategies_catalog_for_target(
    mode: &str,
    engine_filter: &str,
    target: &str,
    bin_path: &str,
) -> Value {
    let desync_installed = is_desync_engine_installed(bin_path);
    let available_engines = json!({
        "zapret2": false,
        "zapret": false,
        "byedpi": false,
        "desync": desync_installed
    });

    let ef = engine_filter.trim();
    if !ef.is_empty()
        && let Err(err) = validate_engine_request(ef, bin_path)
    {
        return json!({
            "success": false,
            "error": err,
            "available_engines": available_engines,
            "zapret2": [],
            "zapret": [],
            "byedpi": [],
            "desync": [],
            "strategies": []
        });
    }

    if !desync_installed {
        return json!({
            "success": true,
            "available_engines": available_engines,
            "zapret2": [],
            "zapret": [],
            "byedpi": [],
            "desync": [],
            "strategies": []
        });
    }

    let patterns = get_patterns()
        .get("patterns")
        .cloned()
        .unwrap_or_else(default_patterns_config);
    let mut list = builtin_desync_strategies();
    list.extend(load_custom_strategies(&patterns));
    if mode == "deep" || mode == "combinatorial" {
        list.extend(generate_combinatorial_strategies(&patterns, 24));
    }
    let filtered = filter_strategies_for_target(list, target, "");

    let desync_json: Vec<Value> = filtered
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "name": s.name,
                "description": s.description,
                "engine": "desync",
                "args": s.args,
                "source": s.source,
            })
        })
        .collect();

    json!({
        "success": true,
        "available_engines": available_engines,
        "zapret2": [],
        "zapret": [],
        "byedpi": [],
        "desync": desync_json,
        "strategies": desync_json
    })
}

#[allow(unused_imports)]
pub(crate) use crate::config_gen::{
    insert_desync_udp_fake_payload, insert_desync_udp_keep_socket, insert_desync_udp_out_range,
    parse_desync_args_to_outbound,
};

fn normalize_desync_arg_key(raw: &str) -> String {
    let stripped = raw.trim().strip_prefix("--").unwrap_or(raw.trim());
    let underscored = stripped.replace('-', "_").to_ascii_lowercase();
    underscored
        .strip_prefix("dpi_desync_")
        .unwrap_or(&underscored)
        .to_string()
}

/// Apply parsed `desync` strategy fields onto a UCI/JSON section object (`outbound_source` or `section`).
pub fn apply_desync_args_to_section_map(sec_obj: &mut Map<String, Value>, args_str: &str) {
    let stale_keys = [
        "desync_preset",
        "desync_mode",
        "desync_split_pos",
        "desync_fooling",
        "desync_fake_ttl",
        "desync_ttl",
        "desync_fake_sni",
        "desync_repeats",
        "desync_split_delay_ms",
        "desync_tlsrec_first",
        "desync_seqovl",
        "desync_syndata",
        "desync_wsize",
        "desync_wscale",
        "desync_ipfrag",
        "desync_udp_fake",
        "desync_quic_fake",
        "desync_udp_repeats",
        "desync_udp_fake_ttl",
        "desync_udp_fake_payload",
        "desync_udp_out_range",
        "desync_udp_keep_socket",
        "desync_udplen",
        "desync_auto_tune",
        "desync_host_fake",
        "desync_sni_pool",
        "desync_fake_payload",
        "desync_fake_tls",
    ];
    let prev_udp_fake = ["desync_udp_fake", "desync_quic_fake"].iter().any(|k| {
        sec_obj.get(*k).is_some_and(|v| {
            v == &json!(true)
                || v.as_str()
                    .is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true"))
        })
    });
    for k in stale_keys {
        sec_obj.remove(k);
    }
    sec_obj.insert("desync_opts".into(), json!(args_str.trim()));

    let mut explicit_preset = false;
    let mut is_hostfakesplit = false;
    let mut explicit_host_fake = false;
    let mut explicit_auto_tune = false;
    let mut explicit_udp_fake = false;
    for tok in args_str.split_whitespace() {
        let Some((k, v)) = tok.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match key {
            "preset" => {
                sec_obj.insert("desync_preset".into(), json!(val));
                explicit_preset = true;
            }
            "mode" => {
                if val == "hostfakesplit" {
                    is_hostfakesplit = true;
                }
                sec_obj.insert("desync_mode".into(), json!(val));
            }
            "split_pos" => {
                sec_obj.insert("desync_split_pos".into(), json!(val));
            }
            "fooling" => {
                sec_obj.insert("desync_fooling".into(), json!(val));
            }
            "fake_ttl" | "ttl" => {
                if let Ok(n) = val.parse::<u8>() {
                    let clamped = n.clamp(1, 128).to_string();
                    sec_obj.insert("desync_fake_ttl".into(), json!(clamped));
                    sec_obj.insert("desync_ttl".into(), json!(clamped));
                }
            }
            "fake_sni" => {
                sec_obj.insert("desync_fake_sni".into(), json!(val));
            }
            "repeats" => {
                sec_obj.insert("desync_repeats".into(), json!(val));
            }
            "split_delay_ms" => {
                sec_obj.insert("desync_split_delay_ms".into(), json!(val));
            }
            "tlsrec_first" => {
                let b = if val == "true" || val == "1" {
                    "1"
                } else {
                    "0"
                };
                sec_obj.insert("desync_tlsrec_first".into(), json!(b));
            }
            "seqovl" => {
                sec_obj.insert("desync_seqovl".into(), json!(val));
            }
            "syndata" => {
                let b = if val == "true" || val == "1" {
                    "1"
                } else {
                    "0"
                };
                sec_obj.insert("desync_syndata".into(), json!(b));
            }
            "wsize" => {
                sec_obj.insert("desync_wsize".into(), json!(val));
            }
            "wscale" | "scale" => {
                if let Ok(n) = val.parse::<u8>() {
                    sec_obj.insert("desync_wscale".into(), json!(n.clamp(0, 14).to_string()));
                }
            }
            "ipfrag" => {
                let b = if val == "true" || val == "1" {
                    "1"
                } else {
                    "0"
                };
                sec_obj.insert("desync_ipfrag".into(), json!(b));
            }
            "udp_fake" | "quic_fake" => {
                explicit_udp_fake = true;
                let b = if val == "true" || val == "1" {
                    "1"
                } else {
                    "0"
                };
                sec_obj.insert("desync_udp_fake".into(), json!(b));
                sec_obj.insert("desync_quic_fake".into(), json!(b));
            }
            "udp_repeats" => {
                sec_obj.insert("desync_udp_repeats".into(), json!(val));
            }
            "udp_fake_ttl" => {
                if let Ok(n) = val.parse::<u8>() {
                    sec_obj.insert(
                        "desync_udp_fake_ttl".into(),
                        json!(n.clamp(1, 128).to_string()),
                    );
                }
            }
            "udplen" => {
                sec_obj.insert("desync_udplen".into(), json!(val));
            }
            "auto_tune" => {
                explicit_auto_tune = true;
                let b = if val == "true" || val == "1" {
                    "1"
                } else {
                    "0"
                };
                sec_obj.insert("desync_auto_tune".into(), json!(b));
            }
            "host_fake" => {
                explicit_host_fake = true;
                let b = if val == "true" || val == "1" {
                    "1"
                } else {
                    "0"
                };
                sec_obj.insert("desync_host_fake".into(), json!(b));
            }
            "sni_pool" => {
                let cleaned: Vec<&str> = val
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                if !cleaned.is_empty() {
                    sec_obj.insert("desync_sni_pool".into(), json!(cleaned.join(",")));
                }
            }
            "fake_payload" => {
                sec_obj.insert("desync_fake_payload".into(), json!(val));
            }
            "fake_tls" => {
                sec_obj.insert("desync_fake_tls".into(), json!(val));
            }
            _ => match normalize_desync_arg_key(key).as_str() {
                "udp_fake_payload" => {
                    sec_obj.insert("desync_udp_fake_payload".into(), json!(val));
                }
                "udp_out_range" => {
                    sec_obj.insert("desync_udp_out_range".into(), json!(val));
                }
                "udp_keep_socket" => {
                    let v = match val.to_ascii_lowercase().as_str() {
                        "1" | "true" | "yes" | "on" => "1",
                        "0" | "false" | "no" | "off" => "0",
                        _ => val,
                    };
                    sec_obj.insert("desync_udp_keep_socket".into(), json!(v));
                }
                _ => {}
            },
        }
    }
    if is_hostfakesplit && !explicit_host_fake {
        sec_obj.insert("desync_host_fake".into(), json!("1"));
    }
    if !explicit_preset {
        sec_obj.insert("desync_preset".into(), json!("custom"));
    }
    if !explicit_auto_tune {
        sec_obj.insert("desync_auto_tune".into(), json!("1"));
    }
    if !explicit_udp_fake && prev_udp_fake {
        sec_obj.insert("desync_udp_fake".into(), json!("1"));
        sec_obj.insert("desync_quic_fake".into(), json!("1"));
    }
}

pub fn is_valid_hostname(host: &str) -> bool {
    let host = host.trim();
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if host.parse::<Ipv4Addr>().is_ok() {
        return true;
    }
    let mut has_label = false;
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        let bytes = label.as_bytes();
        if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
            return false;
        }
        if !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        {
            return false;
        }
        has_label = true;
    }
    has_label
}

pub fn normalize_target_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches(|c| c == ',' || c == ';').trim();
    if trimmed.is_empty() || trimmed.len() > 1024 {
        return None;
    }
    if trimmed.chars().any(|c| {
        c.is_ascii_whitespace()
            || matches!(
                c,
                ';' | '|'
                    | '&'
                    | '$'
                    | '`'
                    | '<'
                    | '>'
                    | '\\'
                    | '\''
                    | '"'
                    | '{'
                    | '}'
                    | '('
                    | ')'
                    | '['
                    | ']'
            )
    }) {
        return None;
    }

    let (scheme, rest, had_scheme) = if let Some(idx) = trimmed.find("://") {
        let sch = trimmed[..idx].to_ascii_lowercase();
        if !matches!(sch.as_str(), "http" | "https" | "udp" | "quic") {
            return None;
        }
        (sch, &trimmed[idx + 3..], true)
    } else {
        ("https".to_string(), trimmed, false)
    };

    let (authority, path_part) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() {
        return None;
    }

    let (host, port_part) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };

    if !had_scheme && !host.contains('.') {
        return None;
    }
    if !is_valid_hostname(host) {
        return None;
    }
    if let Some(p_str) = port_part {
        if p_str.is_empty() || p_str.len() > 5 {
            return None;
        }
        let Ok(port_num) = p_str.parse::<u16>() else {
            return None;
        };
        if port_num == 0 {
            return None;
        }
    }

    if path_part.contains('?') && path_part.contains('#') {
        return None;
    }

    Some(format!(
        "{scheme}://{host}{}{path_part}",
        port_part.map(|p| format!(":{p}")).unwrap_or_default()
    ))
}

pub fn validate_custom_targets_input(raw: &str) -> Result<Vec<String>, String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("Не указаны целевые домены или URL".to_string());
    }
    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    for tok in text.split(|c: char| c.is_ascii_whitespace() || c == ',' || c == ';') {
        let tok = tok.trim();
        if tok.is_empty() {
            continue;
        }
        let Some(norm) = normalize_target_url(tok) else {
            return Err(format!("Некорректный домен или URL цели: '{tok}'"));
        };
        if seen.insert(norm.clone()) {
            urls.push(norm);
        }
    }
    if urls.is_empty() {
        return Err("Не указаны целевые домены или URL".to_string());
    }
    Ok(urls)
}

fn display_target_name(url: &str) -> String {
    let no_scheme = url.find("://").map(|i| &url[i + 3..]).unwrap_or(url);
    no_scheme
        .split('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(url)
        .to_string()
}

fn push_endpoint_with_opts(
    endpoints: &mut Vec<ProbeEndpoint>,
    url: &str,
    target_name: Option<&str>,
    probe_kind: Option<&str>,
    allow_api: bool,
    optional: bool,
) {
    if !endpoints.iter().any(|e| e.url == url) {
        let kind = probe_kind
            .unwrap_or_else(|| {
                if url.starts_with("udp://") {
                    "udp_stun"
                } else {
                    "tls_http"
                }
            })
            .to_string();
        let name = target_name
            .map(String::from)
            .unwrap_or_else(|| display_target_name(url));
        endpoints.push(ProbeEndpoint {
            url: url.to_string(),
            target_name: name,
            probe_kind: kind,
            allow_api_status: allow_api,
            optional,
        });
    }
}

fn push_unique_endpoint(
    endpoints: &mut Vec<ProbeEndpoint>,
    url: &str,
    target_name: Option<&str>,
    probe_kind: Option<&str>,
    allow_api: bool,
) {
    push_endpoint_with_opts(endpoints, url, target_name, probe_kind, allow_api, false);
}

fn is_streaming_url(url: &str) -> bool {
    let low = url.to_ascii_lowercase();
    low.contains("googlevideo.com") || low.contains("/videoplayback")
}

fn resolve_suite_endpoints(target: &str, custom_url: &str) -> Vec<ProbeEndpoint> {
    resolve_target_endpoints_for_profile(target, custom_url, "auto")
}

fn resolve_target_endpoints_for_profile(
    target: &str,
    custom_url: &str,
    device_profile: &str,
) -> Vec<ProbeEndpoint> {
    let profile = normalize_device_profile(device_profile);
    let mut endpoints: Vec<ProbeEndpoint> = Vec::new();
    let custom_trimmed = custom_url.trim();
    let target_trimmed = target.trim();

    if !custom_trimmed.is_empty()
        && (target_trimmed.is_empty()
            || target_trimmed
                .split(',')
                .any(|p| p.trim().eq_ignore_ascii_case("custom")))
        && let Ok(custom_list) = validate_custom_targets_input(custom_trimmed)
    {
        for u in custom_list {
            let kind = if u.starts_with("udp://") {
                "udp_stun"
            } else if is_streaming_url(&u) {
                "streaming"
            } else {
                "tls_http"
            };
            push_unique_endpoint(&mut endpoints, &u, None, Some(kind), true);
        }
    }

    for part in target_trimmed
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        match part {
            "youtube" | "youtube_suite" => {
                push_unique_endpoint(
                    &mut endpoints,
                    "https://www.youtube.com",
                    Some("www.youtube.com"),
                    Some("tls_http"),
                    false,
                );
                push_endpoint_with_opts(
                    &mut endpoints,
                    "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
                    Some("i.ytimg.com"),
                    Some("tls_http"),
                    false,
                    true,
                );
                push_unique_endpoint(
                    &mut endpoints,
                    "https://googlevideo.com/videoplayback",
                    Some("googlevideo.com"),
                    Some("streaming"),
                    true,
                );
                if matches!(
                    profile,
                    "mobile_android" | "mobile_ios" | "smart_tv" | "console"
                ) {
                    push_endpoint_with_opts(
                        &mut endpoints,
                        "https://youtubei.googleapis.com/generate_204",
                        Some("youtubei.googleapis.com"),
                        Some("tls_http"),
                        true,
                        false,
                    );
                }
                if !matches!(profile, "smart_tv" | "console") {
                    let quic_optional = !matches!(profile, "mobile_android");
                    push_endpoint_with_opts(
                        &mut endpoints,
                        "quic://www.youtube.com:443",
                        Some("www.youtube.com (QUIC)"),
                        Some("udp_quic"),
                        true,
                        quic_optional,
                    );
                }
            }
            "discord" | "discord_suite" => {
                push_unique_endpoint(
                    &mut endpoints,
                    "https://discord.com/api/v9/experiments",
                    Some("discord.com"),
                    Some("tls_http"),
                    true,
                );
                push_unique_endpoint(
                    &mut endpoints,
                    "https://gateway.discord.gg",
                    Some("gateway.discord.gg"),
                    Some("tls_http"),
                    true,
                );
            }
            "cs2_faceit_suite" | "gaming_udp_suite" => {
                push_unique_endpoint(
                    &mut endpoints,
                    "https://www.faceit.com",
                    Some("www.faceit.com"),
                    Some("tls_http"),
                    true,
                );
                push_unique_endpoint(
                    &mut endpoints,
                    "https://api.steampowered.com/ISteamWebAPIUtil/GetServerInfo/v1/",
                    Some("api.steampowered.com"),
                    Some("tls_http"),
                    true,
                );
            }
            "twitch" | "twitch_suite" => {
                push_unique_endpoint(
                    &mut endpoints,
                    "https://www.twitch.tv",
                    Some("www.twitch.tv"),
                    Some("tls_http"),
                    false,
                );
            }
            "twitter" | "twitter_suite" => {
                push_unique_endpoint(
                    &mut endpoints,
                    "https://x.com",
                    Some("x.com"),
                    Some("tls_http"),
                    true,
                );
            }
            "chatgpt" | "chatgpt_suite" => {
                push_unique_endpoint(
                    &mut endpoints,
                    "https://chatgpt.com",
                    Some("chatgpt.com"),
                    Some("tls_http"),
                    true,
                );
                push_unique_endpoint(
                    &mut endpoints,
                    "https://api.openai.com/v1/models",
                    Some("api.openai.com"),
                    Some("tls_http"),
                    true,
                );
            }
            "instagram" | "instagram_suite" => {
                push_unique_endpoint(
                    &mut endpoints,
                    "https://www.instagram.com",
                    Some("www.instagram.com"),
                    Some("tls_http"),
                    true,
                );
            }
            "telegram" | "telegram_suite" => {
                push_unique_endpoint(
                    &mut endpoints,
                    "https://web.telegram.org",
                    Some("web.telegram.org"),
                    Some("tls_http"),
                    false,
                );
                push_unique_endpoint(
                    &mut endpoints,
                    "https://api.telegram.org",
                    Some("api.telegram.org"),
                    Some("tls_http"),
                    true,
                );
            }
            "rutracker" | "rutracker_suite" => {
                push_unique_endpoint(
                    &mut endpoints,
                    "https://rutracker.org",
                    Some("rutracker.org"),
                    Some("tls_http"),
                    true,
                );
            }
            "quic_http3" => {
                push_unique_endpoint(
                    &mut endpoints,
                    "quic://www.youtube.com:443",
                    Some("www.youtube.com (QUIC)"),
                    Some("udp_quic"),
                    true,
                );
                push_unique_endpoint(
                    &mut endpoints,
                    "quic://cloudflare-quic.com:443",
                    Some("cloudflare-quic.com (QUIC)"),
                    Some("udp_quic"),
                    true,
                );
                push_unique_endpoint(
                    &mut endpoints,
                    "https://www.youtube.com",
                    Some("www.youtube.com"),
                    Some("tls_http"),
                    false,
                );
                push_unique_endpoint(
                    &mut endpoints,
                    "https://cloudflare-quic.com",
                    Some("cloudflare-quic.com"),
                    Some("tls_http"),
                    false,
                );
            }
            "custom" => {
                if let Ok(custom_list) = validate_custom_targets_input(custom_trimmed) {
                    for u in custom_list {
                        let kind = if u.starts_with("udp://") {
                            "udp_stun"
                        } else if u.starts_with("quic://") {
                            "udp_quic"
                        } else if is_streaming_url(&u) {
                            "streaming"
                        } else {
                            "tls_http"
                        };
                        push_unique_endpoint(&mut endpoints, &u, None, Some(kind), true);
                    }
                }
            }
            other => {
                if let Some(norm) = normalize_target_url(other) {
                    let kind = if is_streaming_url(&norm) {
                        Some("streaming")
                    } else {
                        None
                    };
                    push_unique_endpoint(&mut endpoints, &norm, None, kind, true);
                }
            }
        }
    }

    if endpoints.is_empty() && custom_trimmed.is_empty() {
        push_unique_endpoint(
            &mut endpoints,
            "https://www.youtube.com",
            Some("www.youtube.com"),
            Some("tls_http"),
            false,
        );
    }
    endpoints.truncate(MAX_FUZZER_ENDPOINTS);
    endpoints
}

fn pick_sandbox_port() -> u16 {
    for port in 11090..11160 {
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        if TcpListener::bind(addr).is_ok() {
            return port;
        }
    }
    11090
}

async fn wait_local_port_ready(
    port: u16,
    max_wait_ms: u64,
    child: &mut tokio::process::Child,
) -> Option<String> {
    let deadline = Instant::now() + Duration::from_millis(max_wait_ms);
    let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
    while Instant::now() < deadline {
        if FUZZER_ABORT.load(Ordering::Relaxed) {
            return Some("Тест песочницы прерван".to_string());
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Some(format!(
                "Песочница tachyon-core завершилась досрочно ({status})"
            ));
        }
        if TcpStream::connect_timeout(&addr, Duration::from_millis(25)).is_ok() {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Some("Песочница tachyon-core не открыла локальный порт вовремя".to_string())
}

fn extract_host_port(url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let default_port: u16 = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" | "quic" => 443,
        "udp" => 19302,
        _ => return None,
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    if authority.is_empty() {
        return None;
    }
    let host = crate::config_gen::extract_host_only(authority);
    if host.is_empty() {
        return None;
    }
    let port = crate::config_gen::extract_host_port(authority, default_port);
    Some((host, port))
}

fn is_usable_wan_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            let is_cgnat = o[0] == 100 && (64..=127).contains(&o[1]);
            let is_fakeipv4 = o[0] == 198 && (o[1] == 18 || o[1] == 19);
            !(v4.is_loopback()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || o[0] == 0
                || o[0] >= 240
                || is_cgnat
                || is_fakeipv4)
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            let seg0 = seg[0];
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            // ULA fc00::/7 includes legacy FakeIPv6 fc00::/18
            let is_ula = (seg0 & 0xfe00) == 0xfc00;
            // RFC 5180 benchmarking 2001:2::/48 (default FakeIPv6)
            let is_fakeipv6 = seg[0] == 0x2001 && seg[1] == 0x0002 && seg[2] == 0x0000;
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_link_local
                || is_ula
                || is_fakeipv6)
        }
    }
}

fn parse_isp_nameservers(raw: &str) -> Vec<IpAddr> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        let mut parts = trimmed.split_whitespace();
        if parts.next() == Some("nameserver")
            && let Some(addr_str) = parts.next()
            && let Ok(ip) = addr_str.parse::<IpAddr>()
        {
            let canon = ip.to_canonical();
            if is_usable_wan_ip(canon) && !out.contains(&canon) {
                out.push(canon);
            }
        }
    }
    out
}

fn is_googlevideo_host(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h == "googlevideo.com" || h.ends_with(".googlevideo.com")
}

fn is_rr_googlevideo_host(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h.starts_with("rr") && h.ends_with(".googlevideo.com")
}

/// Filter out bogon, FakeIP, loopback, documentation, and well-known public resolver
/// addresses that providers or DNS sinks sometimes return instead of genuine cache nodes.
pub(crate) fn is_plausible_ggc_ip(ip: IpAddr) -> bool {
    if !is_usable_wan_ip(ip) {
        return false;
    }
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            let is_doc = (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113);
            let is_public_resolver = matches!(
                o,
                [8, 8, 8, 8]
                    | [8, 8, 4, 4]
                    | [1, 1, 1, 1]
                    | [1, 0, 0, 1]
                    | [9, 9, 9, 9]
                    | [77, 88, 8, 8]
                    | [77, 88, 8, 1]
            );
            !is_doc && !is_public_resolver
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            !(s[0] == 0x2001 && s[1] == 0x0db8)
        }
    }
}

/// Extract cluster group key from `rrN---sn-X.googlevideo.com` (e.g. `sn-X`).
pub(crate) fn normalize_ggc_group_key(host: &str) -> String {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let label = h.split('.').next().unwrap_or(&h);
    if let Some((_, cluster)) = label.split_once("---")
        && !cluster.is_empty()
    {
        return cluster.to_string();
    }
    label.to_string()
}

pub(crate) fn discover_live_video_nodes(
    candidates: &[(&str, IpAddr)],
) -> std::collections::BTreeMap<String, Vec<(String, IpAddr)>> {
    let mut groups: std::collections::BTreeMap<String, Vec<(String, IpAddr)>> =
        std::collections::BTreeMap::new();
    for &(host, ip) in candidates {
        let canon = ip.to_canonical();
        if !is_googlevideo_host(host) || !is_plausible_ggc_ip(canon) {
            continue;
        }
        let key = normalize_ggc_group_key(host);
        let bucket = groups.entry(key).or_default();
        if !bucket.iter().any(|(_, existing)| *existing == canon) {
            bucket.push((host.trim().to_ascii_lowercase(), canon));
        }
    }
    groups
}

fn build_dns_a_query(domain: &str, txid: u16) -> Option<Vec<u8>> {
    let clean = domain.trim().trim_end_matches('.');
    if clean.is_empty() || clean.len() > 253 {
        return None;
    }
    let mut pkt = Vec::with_capacity(18 + clean.len());
    pkt.extend_from_slice(&txid.to_be_bytes());
    pkt.extend_from_slice(&[0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for label in clean.split('.') {
        let b = label.as_bytes();
        if b.is_empty() || b.len() > 63 {
            return None;
        }
        pkt.push(b.len() as u8);
        pkt.extend_from_slice(b);
    }
    pkt.push(0);
    pkt.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);
    Some(pkt)
}

fn skip_dns_wire_name(buf: &[u8], mut pos: usize) -> Option<usize> {
    for _ in 0..128 {
        let len = *buf.get(pos)?;
        if len == 0 {
            return Some(pos + 1);
        }
        if (len & 0xc0) == 0xc0 {
            return (pos + 2 <= buf.len()).then_some(pos + 2);
        }
        if (len & 0xc0) != 0 {
            return None;
        }
        pos = pos.checked_add(1 + usize::from(len))?;
        if pos > buf.len() {
            return None;
        }
    }
    None
}

fn parse_dns_a_response(buf: &[u8], expected_txid: Option<u16>) -> Option<IpAddr> {
    if buf.len() < 12 || (buf[2] & 0x80) == 0 {
        return None;
    }
    if let Some(txid) = expected_txid
        && u16::from_be_bytes([buf[0], buf[1]]) != txid
    {
        return None;
    }
    if (buf[3] & 0x0f) != 0 {
        return None;
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    if ancount == 0 {
        return None;
    }

    let mut pos = 12usize;
    for _ in 0..qdcount.min(32) {
        let after_name = skip_dns_wire_name(buf, pos)?;
        pos = after_name.checked_add(4)?;
        if pos > buf.len() {
            return None;
        }
    }

    for _ in 0..ancount.min(32) {
        let after_name = skip_dns_wire_name(buf, pos)?;
        let hdr_end = after_name.checked_add(10)?;
        let hdr = buf.get(after_name..hdr_end)?;
        let rtype = u16::from_be_bytes([hdr[0], hdr[1]]);
        let rclass = u16::from_be_bytes([hdr[2], hdr[3]]);
        let rdlength = u16::from_be_bytes([hdr[8], hdr[9]]) as usize;
        let rdata_end = hdr_end.checked_add(rdlength)?;
        let rdata = buf.get(hdr_end..rdata_end)?;
        if rtype == 1 && rclass == 1 && rdata.len() == 4 {
            let ip = IpAddr::V4(Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3]));
            if is_usable_wan_ip(ip) {
                return Some(ip);
            }
        }
        pos = rdata_end;
    }
    None
}

pub(crate) async fn query_dns_a_udp(server: IpAddr, domain: &str) -> Option<IpAddr> {
    let txid = (rand::thread_rng().next_u32() as u16) | 1;
    let query = build_dns_a_query(domain, txid)?;
    let bind_addr = if server.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let sock = TokioUdpSocket::bind(bind_addr).await.ok()?;
    let _ = crate::net_stack::set_bypass_fwmark(&sock);
    let target = SocketAddr::new(server, 53);
    tokio::time::timeout(Duration::from_millis(800), async {
        sock.send_to(&query, target).await?;
        let mut buf = [0u8; 512];
        loop {
            let (n, _) = sock.recv_from(&mut buf).await?;
            if let Some(ip) = parse_dns_a_response(&buf[..n], Some(txid)) {
                return Ok::<Option<IpAddr>, std::io::Error>(Some(ip));
            }
            if n >= 12 && u16::from_be_bytes([buf[0], buf[1]]) == txid && (buf[2] & 0x80) != 0 {
                return Ok(None);
            }
        }
    })
    .await
    .ok()?
    .ok()
    .flatten()
}

async fn lookup_usable_host_ip(host: &str, port: u16) -> Option<IpAddr> {
    let lookup = tokio::time::timeout(
        Duration::from_secs(2),
        tokio::net::lookup_host((host, port)),
    )
    .await;
    let Ok(Ok(addrs)) = lookup else {
        return None;
    };
    let mut picked_v6: Option<IpAddr> = None;
    for sa in addrs {
        let ip = sa.ip().to_canonical();
        if !is_usable_wan_ip(ip) {
            continue;
        }
        if ip.is_ipv4() {
            return Some(ip);
        }
        if picked_v6.is_none() {
            picked_v6 = Some(ip);
        }
    }
    picked_v6
}

fn collect_fuzzer_anycast_overrides_from_sections(
    sections: &Map<String, Value>,
) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for val in sections.values() {
        let Some(obj) = val.as_object() else {
            continue;
        };
        if obj.get(".type").and_then(Value::as_str) != Some("section") {
            continue;
        }
        let enabled = match obj.get("enabled") {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => !matches!(s.trim(), "0" | "false" | "no" | "off"),
            _ => true,
        };
        if !enabled {
            continue;
        }
        let Some(raw_val) = obj.get("anycast_ip_overrides") else {
            continue;
        };
        let mut push_entry = |raw: &str| {
            if let Some((dom, ip)) = crate::config_gen::parse_anycast_ip_override(raw) {
                let bucket = out.entry(dom.to_ascii_lowercase()).or_default();
                if !bucket.contains(&ip) {
                    bucket.push(ip);
                }
            }
        };
        match raw_val {
            Value::String(s) => {
                for line in s.lines() {
                    push_entry(line);
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        push_entry(s);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn load_fuzzer_anycast_overrides() -> BTreeMap<String, Vec<String>> {
    let sections = crate::ubus_bridge::get_json_sections_snapshot();
    collect_fuzzer_anycast_overrides_from_sections(&sections)
}

async fn resolve_host_for_fuzzer(
    host: &str,
    port: u16,
    isp_nameservers: &[IpAddr],
) -> Option<IpAddr> {
    let host_key = host.trim().to_ascii_lowercase();
    if let Some(ips) = load_fuzzer_anycast_overrides().get(&host_key) {
        for raw_ip in ips {
            if let Ok(ip) = raw_ip.parse::<IpAddr>() {
                return Some(ip);
            }
        }
    }
    if is_googlevideo_host(host) {
        for &ns in isp_nameservers.iter().take(3) {
            if let Some(ip) = query_dns_a_udp(ns, host).await
                && is_plausible_ggc_ip(ip)
            {
                return Some(ip);
            }
        }
    }
    if let Some(ip) = lookup_usable_host_ip(host, port).await
        && (!is_googlevideo_host(host) || is_plausible_ggc_ip(ip))
    {
        return Some(ip);
    }

    // When FakeIP is active on the router, system resolution can return 198.18.0.0/15
    // (rejected by `is_usable_wan_ip`). Fall back to direct public & ISP DNS A queries.
    let mut dns_servers: Vec<IpAddr> = vec![
        IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
        IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
        IpAddr::V4(Ipv4Addr::new(9, 9, 9, 9)),
    ];
    for &ns in isp_nameservers {
        if !dns_servers.contains(&ns) {
            dns_servers.push(ns);
        }
    }
    for ns in dns_servers {
        if let Some(ip) = query_dns_a_udp(ns, host).await {
            return Some(ip);
        }
    }
    None
}

async fn prewarm_dns_cache(endpoints: &[ProbeEndpoint]) -> HashMap<(String, u16), IpAddr> {
    let mut cache = HashMap::new();
    let mut seen = HashSet::new();
    let isp_nameservers = std::fs::read_to_string("/tmp/resolv.conf.d/resolv.conf.auto")
        .map(|raw| parse_isp_nameservers(&raw))
        .unwrap_or_default();

    for ep in endpoints {
        let Some((host, port)) = extract_host_port(&ep.url) else {
            continue;
        };
        if host.parse::<IpAddr>().is_ok() || !seen.insert((host.clone(), port)) {
            continue;
        }
        let mut chosen = resolve_host_for_fuzzer(&host, port, &isp_nameservers).await;
        if chosen.is_none() && is_rr_googlevideo_host(&host) {
            for fallback in ["redirector.googlevideo.com", "googlevideo.com"] {
                if let Some(&cached) = cache.get(&(fallback.to_string(), port)) {
                    chosen = Some(cached);
                    break;
                }
                if let Some(ip) = resolve_host_for_fuzzer(fallback, port, &isp_nameservers).await {
                    cache.insert((fallback.to_string(), port), ip);
                    chosen = Some(ip);
                    break;
                }
            }
        }
        if let Some(ip) = chosen {
            cache.insert((host, port), ip);
        }
    }
    cache
}

fn build_quic_probe_datagram() -> Vec<u8> {
    // RFC 9000 Long Header packet using a GREASE version (0x0a0a0a0a) and random DCID/SCID
    // padded to 1200 bytes so any compliant QUIC endpoint replies with Version Negotiation.
    let mut pkt = vec![0u8; 1200];
    pkt[0] = 0xc0; // Long Header, fixed bit set
    pkt[1..5].copy_from_slice(&[0x0a, 0x0a, 0x0a, 0x0a]);
    pkt[5] = 8; // DCID len
    rand::thread_rng().fill_bytes(&mut pkt[6..14]);
    pkt[14] = 8; // SCID len
    rand::thread_rng().fill_bytes(&mut pkt[15..23]);
    pkt
}

fn strip_socks5_udp_header(pkt: &[u8]) -> Option<&[u8]> {
    if pkt.len() < 4 || pkt[2] != 0x00 {
        return None;
    }
    let hdr_len = match pkt[3] {
        0x01 => 10,
        0x04 => 22,
        0x03 => 5 + usize::from(*pkt.get(4)?),
        _ => return None,
    };
    (pkt.len() >= hdr_len).then(|| &pkt[hdr_len..])
}

fn is_valid_stun_probe_reply(pkt: &[u8]) -> bool {
    pkt.len() >= 24
}

fn is_valid_quic_probe_reply(pkt: &[u8]) -> bool {
    let Some(payload) = strip_socks5_udp_header(pkt) else {
        return false;
    };
    // Any RFC 9000 QUIC packet (Version Negotiation, Initial, Retry) carries >= 7 bytes.
    payload.len() >= 7 && (payload[0] & 0x80) != 0
}

fn build_stun_probe_datagram() -> Vec<u8> {
    let mut txid = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut txid);
    let mut out = Vec::with_capacity(20);
    out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00, 0x21, 0x12, 0xa4, 0x42]);
    out.extend_from_slice(&txid);
    out
}

async fn run_udp_datagram_via_socks(
    socks_port: u16,
    ep: &ProbeEndpoint,
    dns_cache: &HashMap<(String, u16), IpAddr>,
    proto_label: &str,
    payload: &[u8],
    validate_reply: fn(&[u8]) -> bool,
) -> SingleProbeMetrics {
    let fail = |verdict: &'static str, code: i32, msg: String| SingleProbeMetrics {
        target_name: ep.target_name.clone(),
        url: ep.url.clone(),
        success: false,
        optional: ep.optional,
        http_code: 0,
        handshake_ms: 0,
        ttfb_ms: 0,
        speed_kbps: 0,
        data_bytes: 0,
        data_verified: false,
        dpi_verdict: verdict,
        exit_code: code,
        error: msg,
    };

    let Some((host, dst_port)) = extract_host_port(&ep.url) else {
        return fail("drop", 1, "Некорректный UDP-адрес цели".to_string());
    };
    let dst_ip: Option<IpAddr> = host
        .parse::<IpAddr>()
        .ok()
        .or_else(|| dns_cache.get(&(host.clone(), dst_port)).copied());

    let started = Instant::now();
    let tcp_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, socks_port));
    let Ok(Ok(mut tcp)) =
        tokio::time::timeout(Duration::from_secs(2), TokioTcpStream::connect(tcp_addr)).await
    else {
        return fail(
            "conn_refused",
            7,
            "Нет подключения к SOCKS5 песочницы".to_string(),
        );
    };

    if tcp.write_all(&[0x05, 0x01, 0x00]).await.is_err() {
        return fail("drop", 1, "Ошибка рукопожатия SOCKS5".to_string());
    }
    let mut greeting = [0u8; 2];
    if tcp.read_exact(&mut greeting).await.is_err() || greeting != [0x05, 0x00] {
        return fail("drop", 1, "SOCKS5 отклонил метод авторизации".to_string());
    }

    // UDP ASSOCIATE 0.0.0.0:0
    let req = [0x05, 0x03, 0x00, 0x01, 0, 0, 0, 0, 0, 0];
    if tcp.write_all(&req).await.is_err() {
        return fail("drop", 1, "Ошибка SOCKS5 UDP ASSOCIATE".to_string());
    }
    let mut hdr = [0u8; 4];
    if tcp.read_exact(&mut hdr).await.is_err() || hdr[1] != 0x00 {
        return fail(
            "drop",
            1,
            "SOCKS5 песочницы не поддерживает UDP".to_string(),
        );
    }
    let relay_addr: SocketAddr = match hdr[3] {
        0x01 => {
            let mut b = [0u8; 6];
            if tcp.read_exact(&mut b).await.is_err() {
                return fail("drop", 1, "Некорректный UDP relay ответ".to_string());
            }
            let ip = Ipv4Addr::new(b[0], b[1], b[2], b[3]);
            let relay_ip = if ip.is_unspecified() {
                Ipv4Addr::LOCALHOST
            } else {
                ip
            };
            SocketAddr::V4(SocketAddrV4::new(
                relay_ip,
                u16::from_be_bytes([b[4], b[5]]),
            ))
        }
        0x04 => {
            let mut b = [0u8; 18];
            if tcp.read_exact(&mut b).await.is_err() {
                return fail("drop", 1, "Некорректный UDP relay v6 ответ".to_string());
            }
            SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::LOCALHOST,
                u16::from_be_bytes([b[16], b[17]]),
            ))
        }
        _ => {
            return fail(
                "drop",
                1,
                "Неподдерживаемый тип адреса UDP relay".to_string(),
            );
        }
    };

    let Ok(udp) = TokioUdpSocket::bind("127.0.0.1:0").await else {
        return fail(
            "drop",
            1,
            "Не удалось создать локальный UDP-сокет".to_string(),
        );
    };

    // Build SOCKS5 UDP packet header + payload
    let mut pkt = Vec::with_capacity(32 + payload.len());
    pkt.extend_from_slice(&[0x00, 0x00, 0x00]); // RSV=0, FRAG=0
    match dst_ip {
        Some(IpAddr::V4(v4)) => {
            pkt.push(0x01);
            pkt.extend_from_slice(&v4.octets());
        }
        Some(IpAddr::V6(v6)) => {
            pkt.push(0x04);
            pkt.extend_from_slice(&v6.octets());
        }
        None => {
            let hb = host.as_bytes();
            if hb.len() > 255 {
                return fail("dns_error", 6, "Слишком длинное имя UDP-узла".to_string());
            }
            pkt.push(0x03);
            pkt.push(hb.len() as u8);
            pkt.extend_from_slice(hb);
        }
    }
    pkt.extend_from_slice(&dst_port.to_be_bytes());
    pkt.extend_from_slice(payload);

    if udp.send_to(&pkt, relay_addr).await.is_err() {
        return fail(
            "drop",
            1,
            format!("Не удалось отправить {proto_label} запрос"),
        );
    }

    let mut buf = [0u8; 2048];
    let recv_res =
        match tokio::time::timeout(Duration::from_millis(1300), udp.recv_from(&mut buf)).await {
            Ok(res) => Ok(res),
            Err(_) => {
                let _ = udp.send_to(&pkt, relay_addr).await;
                tokio::time::timeout(Duration::from_millis(1700), udp.recv_from(&mut buf)).await
            }
        };
    match recv_res {
        Ok(Ok((n, _))) if validate_reply(&buf[..n]) => {
            let rtt_ms = started.elapsed().as_millis().max(1) as u32;
            SingleProbeMetrics {
                target_name: ep.target_name.clone(),
                url: ep.url.clone(),
                success: true,
                optional: ep.optional,
                http_code: 200,
                handshake_ms: rtt_ms,
                ttfb_ms: rtt_ms,
                speed_kbps: 0,
                data_bytes: n as u64,
                data_verified: false,
                dpi_verdict: "ok",
                exit_code: 0,
                error: String::new(),
            }
        }
        Ok(Ok(_)) => fail("drop", 1, format!("Неполный ответ {proto_label}")),
        Ok(Err(_)) | Err(_) => fail("timeout", 28, format!("Таймаут {proto_label} ответа (3с)")),
    }
}

async fn run_udp_stun_via_socks(
    socks_port: u16,
    ep: &ProbeEndpoint,
    dns_cache: &HashMap<(String, u16), IpAddr>,
) -> SingleProbeMetrics {
    let payload = build_stun_probe_datagram();
    run_udp_datagram_via_socks(
        socks_port,
        ep,
        dns_cache,
        "UDP STUN",
        &payload,
        is_valid_stun_probe_reply,
    )
    .await
}

async fn run_udp_quic_via_socks(
    socks_port: u16,
    ep: &ProbeEndpoint,
    dns_cache: &HashMap<(String, u16), IpAddr>,
) -> SingleProbeMetrics {
    let payload = build_quic_probe_datagram();
    run_udp_datagram_via_socks(
        socks_port,
        ep,
        dns_cache,
        "UDP QUIC",
        &payload,
        is_valid_quic_probe_reply,
    )
    .await
}

fn curl_timeouts_for_endpoint(ep: &ProbeEndpoint, total_endpoints: usize) -> (u64, u64) {
    if ep.probe_kind == "streaming" {
        (3, 6)
    } else if total_endpoints >= 3 {
        (3, 4)
    } else {
        (3, 5)
    }
}

fn build_curl_args(
    ep: &ProbeEndpoint,
    proxy_url: &str,
    resolve_entry: Option<&str>,
    connect_timeout_secs: u64,
    max_time_secs: u64,
) -> Vec<String> {
    let range_arg = if ep.probe_kind == "streaming" {
        "0-262143"
    } else {
        "0-65535"
    };
    let mut args = vec![
        "-s".to_string(),
        "-S".to_string(),
        "-L".to_string(),
        "-k".to_string(),
        "--http1.1".to_string(),
        "-x".to_string(),
        proxy_url.to_string(),
    ];
    if let Some(res) = resolve_entry {
        args.push("--resolve".to_string());
        args.push(res.to_string());
    }
    args.extend([
        "--connect-timeout".to_string(),
        connect_timeout_secs.to_string(),
        "--max-time".to_string(),
        max_time_secs.to_string(),
        "-r".to_string(),
        range_arg.to_string(),
        "-A".to_string(),
        USER_AGENT.to_string(),
        "-o".to_string(),
        "/dev/null".to_string(),
        "-w".to_string(),
        "%{http_code}|%{time_connect}|%{time_appconnect}|%{time_starttransfer}|%{time_total}|%{speed_download}|%{size_download}".to_string(),
        ep.url.clone(),
    ]);
    args
}

#[cfg_attr(not(test), allow(dead_code))]
fn classify_curl_output(ep: &ProbeEndpoint, exit_code: i32, stdout: &str) -> SingleProbeMetrics {
    classify_curl_output_with_stderr(ep, exit_code, stdout, "")
}

fn classify_curl_output_with_stderr(
    ep: &ProbeEndpoint,
    exit_code: i32,
    stdout: &str,
    stderr: &str,
) -> SingleProbeMetrics {
    let parts: Vec<&str> = stdout.trim().split('|').collect();
    let parse_f64 = |idx: usize| -> f64 {
        parts
            .get(idx)
            .map(|s| s.replace(',', "."))
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0)
    };

    let http_code: u16 = parts
        .first()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .unwrap_or(0);
    let t_conn_ms = (parse_f64(1) * 1000.0).round() as u32;
    let t_tls_ms = (parse_f64(2) * 1000.0).round() as u32;
    let t_ttfb_ms = (parse_f64(3) * 1000.0).round() as u32;
    let t_total_ms = (parse_f64(4) * 1000.0).round() as u32;
    let speed_bps = parse_f64(5);
    let size_bytes = parse_f64(6).max(0.0) as u64;

    let handshake_ms = if t_tls_ms > 0 { t_tls_ms } else { t_conn_ms };
    let ttfb_ms = if t_ttfb_ms > 0 {
        t_ttfb_ms
    } else {
        handshake_ms.max(1)
    };
    let speed_kbps =
        ((speed_bps / 1024.0).round() as u32).max(if size_bytes > 0 && t_total_ms > 0 {
            ((size_bytes as f64 * 1000.0 / t_total_ms as f64) / 1024.0).round() as u32
        } else {
            0
        });

    if http_code == 400 {
        return SingleProbeMetrics {
            target_name: ep.target_name.clone(),
            url: ep.url.clone(),
            success: false,
            optional: ep.optional,
            http_code,
            handshake_ms,
            ttfb_ms,
            speed_kbps,
            data_bytes: size_bytes,
            data_verified: false,
            dpi_verdict: "server_fakes",
            exit_code,
            error: "HTTP 400: маскировочный пакет достиг целевого сервера (уменьшите TTL)"
                .to_string(),
        };
    }

    let is_streaming = ep.probe_kind == "streaming";
    let is_unauth_http = matches!(http_code, 401 | 403 | 404 | 405 | 421 | 429);
    let code_ok = (200..400).contains(&http_code)
        || (ep.allow_api_status && is_unauth_http && handshake_ms > 0)
        || (http_code == 421 && handshake_ms > 0);

    let transfer_ok = if is_streaming {
        exit_code == 0 || (exit_code == 18 && size_bytes >= 131_072)
    } else {
        exit_code == 0 || (exit_code == 18 && size_bytes >= 16_384)
    };

    let throttled_16k = if is_streaming {
        exit_code != 0 && (10_240..32_768).contains(&size_bytes)
    } else {
        code_ok && !ep.allow_api_status && exit_code == 28 && (8_192..24_576).contains(&size_bytes)
    };

    let stream_aborted_http = is_streaming
        && matches!(http_code, 200 | 206)
        && (exit_code == 28 || exit_code == 56 || (exit_code == 18 && size_bytes < 131_072));
    let stream_mid_stall =
        is_streaming && exit_code != 0 && (32_768..131_072).contains(&size_bytes);
    let stream_bw_shaped =
        is_streaming && speed_kbps > 0 && speed_kbps < 40 && size_bytes < 200_000 && ttfb_ms > 2500;
    let throttled_stream =
        !throttled_16k && (stream_aborted_http || stream_mid_stall || stream_bw_shaped);

    let success = code_ok && transfer_ok && !throttled_16k && !throttled_stream;
    let data_verified = success && size_bytes >= 32_768;

    let (dpi_verdict, error) = if success {
        let verdict = if size_bytes >= 196_608 {
            "verified_256k"
        } else if size_bytes >= 32_768 {
            "verified_32k"
        } else {
            "ok"
        };
        (verdict, String::new())
    } else if throttled_16k {
        (
            "throttled_16k",
            "Обрыв потока после ~16 КБ (ограничение окна передачи)".to_string(),
        )
    } else if throttled_stream {
        (
            "throttled_stream",
            format!(
                "Остановка или ограничение полосы потока после {} Б (curl {})",
                size_bytes, exit_code
            ),
        )
    } else {
        match exit_code {
            6 => (
                "dns_error",
                "Ошибка разрешения DNS через песочницу".to_string(),
            ),
            7 => ("conn_refused", "Отказ TCP-соединения".to_string()),
            28 => (
                "timeout",
                if t_conn_ms == 0 {
                    "Таймаут TCP SYN (нет ответа от узла)".to_string()
                } else {
                    "Таймаут TLS ClientHello / чтения ответа".to_string()
                },
            ),
            35 | 56 => (
                "rst",
                "Сброс сессии (TCP RST / обрыв TLS-рукопожатия)".to_string(),
            ),
            97 => {
                let first_err_line = stderr
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                let msg = if first_err_line.is_empty() {
                    "Ошибка SOCKS5-песочницы (код curl 97)".to_string()
                } else {
                    format!("Ошибка SOCKS5-песочницы (код curl 97): {first_err_line}")
                };
                ("proxy_error", msg)
            }
            _ => (
                "drop",
                if http_code > 0 {
                    format!("HTTP {http_code} (код выхода curl {exit_code})")
                } else {
                    format!("Сессия прервана (код curl {exit_code})")
                },
            ),
        }
    };

    SingleProbeMetrics {
        target_name: ep.target_name.clone(),
        url: ep.url.clone(),
        success,
        optional: ep.optional,
        http_code,
        handshake_ms,
        ttfb_ms,
        speed_kbps,
        data_bytes: size_bytes,
        data_verified,
        dpi_verdict,
        exit_code,
        error,
    }
}

async fn run_curl_cmd(
    ep: &ProbeEndpoint,
    proxy_url: &str,
    resolve_entry: Option<&str>,
    connect_timeout_secs: u64,
    max_time_secs: u64,
) -> SingleProbeMetrics {
    let args = build_curl_args(
        ep,
        proxy_url,
        resolve_entry,
        connect_timeout_secs,
        max_time_secs,
    );

    let mut cmd = Command::new("curl");
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(max_time_secs + 2), cmd.output()).await;

    let Ok(Ok(res)) = out else {
        return SingleProbeMetrics {
            target_name: ep.target_name.clone(),
            url: ep.url.clone(),
            success: false,
            optional: ep.optional,
            http_code: 0,
            handshake_ms: 0,
            ttfb_ms: 0,
            speed_kbps: 0,
            data_bytes: 0,
            data_verified: false,
            dpi_verdict: "timeout",
            exit_code: 28,
            error: format!("Таймаут соединения ({max_time_secs}с)"),
        };
    };

    let exit_code = res.status.code().unwrap_or(1);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    classify_curl_output_with_stderr(ep, exit_code, &stdout, &stderr)
}

async fn run_curl_via_socks(
    port: u16,
    ep: &ProbeEndpoint,
    dns_cache: &HashMap<(String, u16), IpAddr>,
    total_endpoints: usize,
) -> SingleProbeMetrics {
    if ep.probe_kind == "udp_stun" {
        return run_udp_stun_via_socks(port, ep, dns_cache).await;
    }
    if ep.probe_kind == "udp_quic" {
        return run_udp_quic_via_socks(port, ep, dns_cache).await;
    }

    let (cto, mto) = curl_timeouts_for_endpoint(ep, total_endpoints);
    let socks_local = format!("socks5://127.0.0.1:{port}");
    let socks_remote = format!("socks5h://127.0.0.1:{port}");

    if let Some((host, dst_port)) = extract_host_port(&ep.url)
        && host.parse::<IpAddr>().is_err()
        && let Some(ip) = dns_cache.get(&(host.clone(), dst_port))
    {
        let resolve_entry = format!("{host}:{dst_port}:{ip}");
        let primary = run_curl_cmd(ep, &socks_local, Some(&resolve_entry), cto, mto).await;
        if primary.success || !matches!(primary.exit_code, 6 | 7 | 28 | 97) {
            return primary;
        }
    }

    run_curl_cmd(ep, &socks_remote, None, cto, mto).await
}

#[cfg(test)]
fn build_fuzzer_sandbox_config(port: u16, outbound_obj: Value) -> Value {
    build_fuzzer_sandbox_config_with_hosts(port, outbound_obj, &BTreeMap::new())
}

fn build_fuzzer_sandbox_config_with_hosts(
    port: u16,
    outbound_obj: Value,
    hosts: &BTreeMap<String, Vec<String>>,
) -> Value {
    let mut dns_servers = vec![
        json!({
            "tag": "dns-direct",
            "type": "https",
            "server": "8.8.8.8",
            "server_port": 443,
            "path": "/dns-query",
            "tls": {
                "enabled": true,
                "server_name": "dns.google"
            },
            "detour": "direct-wan"
        }),
        json!({
            "tag": "dns-cf",
            "type": "https",
            "server": "1.1.1.1",
            "server_port": 443,
            "path": "/dns-query",
            "tls": {
                "enabled": true,
                "server_name": "cloudflare-dns.com"
            },
            "detour": "direct-wan"
        }),
        json!({
            "tag": "dns-fallback",
            "type": "udp",
            "server": "8.8.8.8",
            "server_port": 53,
            "detour": "direct-wan"
        }),
    ];

    let mut predefined = Map::new();
    let mut override_domains = Vec::new();
    for (dom, ips) in hosts {
        if !ips.is_empty() {
            override_domains.push(dom.clone());
            predefined.insert(dom.clone(), json!(ips));
        }
    }

    if !override_domains.is_empty() {
        dns_servers.push(json!({
            "type": "hosts",
            "tag": "dns-custom-hosts",
            "predefined": Value::Object(predefined),
        }));
    }

    let mut dns_obj = json!({
        "servers": dns_servers,
        "final": "dns-direct"
    });
    let mut route_obj = json!({
        "default_mark": SANDBOX_ROUTING_MARK,
        "default_domain_resolver": "dns-direct",
        "final": "fuzzer-out"
    });

    if !override_domains.is_empty() {
        dns_obj.as_object_mut().expect("dns object").insert(
            "rules".to_string(),
            json!([{
                "domain": override_domains,
                "action": "route",
                "server": "dns-custom-hosts",
            }]),
        );
        route_obj.as_object_mut().expect("route object").insert(
            "rules".to_string(),
            json!([{
                "domain": override_domains,
                "action": "resolve",
                "server": "dns-custom-hosts",
            }]),
        );
    }

    json!({
        "log": { "level": "error" },
        "dns": dns_obj,
        "inbounds": [
            {
                "type": "mixed",
                "tag": "fuzzer-in",
                "listen": "127.0.0.1",
                "listen_port": port
            }
        ],
        "outbounds": [
            outbound_obj,
            {
                "type": "direct",
                "tag": "direct-wan",
                "routing_mark": SANDBOX_ROUTING_MARK
            }
        ],
        "route": route_obj
    })
}

struct SandboxHandle {
    port: u16,
    cfg_path: String,
    child: Option<tokio::process::Child>,
}

impl Drop for SandboxHandle {
    fn drop(&mut self) {
        FUZZER_ACTIVE_PID.store(0, Ordering::Relaxed);
        if let Some(ref mut ch) = self.child {
            let _ = ch.start_kill();
        }
        let _ = std::fs::remove_file(&self.cfg_path);
    }
}

impl SandboxHandle {
    async fn shutdown(mut self) {
        FUZZER_ACTIVE_PID.store(0, Ordering::Relaxed);
        if let Some(mut ch) = self.child.take() {
            let _ = ch.kill().await;
            let _ = ch.wait().await;
        }
        let _ = std::fs::remove_file(&self.cfg_path);
    }
}

async fn start_fuzzer_sandbox(
    bin_path: &str,
    outbound_obj: Value,
) -> Result<SandboxHandle, (&'static str, String)> {
    let port = pick_sandbox_port();
    let rt_dir = crate::store::runtime_state_dir();
    let cfg_path = rt_dir
        .join(format!("fuzzer_sandbox_{port}.json"))
        .to_string_lossy()
        .into_owned();
    let hosts = load_fuzzer_anycast_overrides();
    let sandbox_cfg = build_fuzzer_sandbox_config_with_hosts(port, outbound_obj, &hosts);

    let _ = std::fs::create_dir_all(&rt_dir);
    if let Ok(raw) = serde_json::to_string(&sandbox_cfg) {
        let _ = std::fs::write(&cfg_path, raw.as_bytes());
    }

    let child_res = Command::new(bin_path)
        .args(["run", "-c", &cfg_path])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn();

    let Ok(mut child) = child_res else {
        let _ = std::fs::remove_file(&cfg_path);
        return Err((
            "spawn_error",
            format!("Не удалось запустить песочницу {bin_path}"),
        ));
    };

    let pid = child.id().unwrap_or(0);
    FUZZER_ACTIVE_PID.store(pid, Ordering::Relaxed);

    if let Some(fail_reason) = wait_local_port_ready(port, 2500, &mut child).await {
        let mut stderr_tail = String::new();
        if let Some(mut err_pipe) = child.stderr.take() {
            let mut buf = vec![0u8; 512];
            if let Ok(Ok(n)) =
                tokio::time::timeout(Duration::from_millis(120), err_pipe.read(&mut buf)).await
            {
                stderr_tail = String::from_utf8_lossy(&buf[..n]).trim().to_string();
            }
        }
        FUZZER_ACTIVE_PID.store(0, Ordering::Relaxed);
        let _ = child.kill().await;
        let _ = child.wait().await;
        let _ = std::fs::remove_file(&cfg_path);
        let err_msg = if stderr_tail.is_empty() {
            fail_reason
        } else {
            format!("{fail_reason}: {stderr_tail}")
        };
        return Err(("sandbox_timeout", err_msg));
    }

    Ok(SandboxHandle {
        port,
        cfg_path,
        child: Some(child),
    })
}

async fn probe_endpoints_with_port(
    port: u16,
    endpoints: &[ProbeEndpoint],
    dns_cache: &HashMap<(String, u16), IpAddr>,
    is_custom: bool,
) -> Vec<SingleProbeMetrics> {
    let mut metrics = Vec::with_capacity(endpoints.len());
    let mut required_passed_so_far = 0usize;
    for ep in endpoints {
        if FUZZER_ABORT.load(Ordering::Relaxed) {
            break;
        }
        let m = run_curl_via_socks(port, ep, dns_cache, endpoints.len()).await;
        if m.success && !ep.optional {
            required_passed_so_far += 1;
        }
        let failed_required = !m.success && !ep.optional;
        metrics.push(m);
        if !is_custom && failed_required && required_passed_so_far == 0 && endpoints.len() > 6 {
            break;
        }
    }
    metrics
}

fn build_sandbox_failure_metrics(
    endpoints: &[ProbeEndpoint],
    dpi_verdict: &'static str,
    err_msg: &str,
) -> Vec<SingleProbeMetrics> {
    let exit_code = if dpi_verdict == "spawn_error" { 127 } else { 1 };
    endpoints
        .iter()
        .map(|ep| SingleProbeMetrics {
            target_name: ep.target_name.clone(),
            url: ep.url.clone(),
            success: false,
            optional: ep.optional,
            http_code: 0,
            handshake_ms: 0,
            ttfb_ms: 0,
            speed_kbps: 0,
            data_bytes: 0,
            data_verified: false,
            dpi_verdict,
            exit_code,
            error: err_msg.to_string(),
        })
        .collect()
}

async fn probe_outbound_in_sandbox(
    bin_path: &str,
    outbound_obj: Value,
    endpoints: &[ProbeEndpoint],
    dns_cache: &HashMap<(String, u16), IpAddr>,
    is_custom: bool,
) -> Vec<SingleProbeMetrics> {
    match start_fuzzer_sandbox(bin_path, outbound_obj).await {
        Ok(sb) => {
            let metrics = probe_endpoints_with_port(sb.port, endpoints, dns_cache, is_custom).await;
            sb.shutdown().await;
            metrics
        }
        Err((verdict, err_msg)) => build_sandbox_failure_metrics(endpoints, verdict, &err_msg),
    }
}

pub async fn detect_wan_filtering(bin_path: &str, target: &str, custom_url: &str) -> Value {
    let t_lc = target.trim().to_ascii_lowercase();
    if matches!(t_lc.as_str(), "all" | "global" | "default") {
        return json!({
            "success": false,
            "error": "Цели 'all'/'global'/'default' отключены; выберите конкретный сервис или список доменов"
        });
    }
    if (!custom_url.trim().is_empty() || t_lc == "custom")
        && let Err(err) = validate_custom_targets_input(custom_url)
    {
        return json!({ "success": false, "error": err });
    }
    if !is_desync_engine_installed(bin_path) {
        return json!({
            "success": false,
            "error": "Бинарный файл tachyon-core не установлен на маршрутизаторе"
        });
    }

    let endpoints = resolve_suite_endpoints(target, custom_url);
    let dns_cache = prewarm_dns_cache(&endpoints).await;
    detect_wan_filtering_with_cache(bin_path, target, &endpoints, &dns_cache).await
}

fn classify_wan_probe_list(
    probe_list: &[ProbeEndpoint],
    probes: &[SingleProbeMetrics],
) -> (String, &'static str, u8, String) {
    let default_url = probe_list
        .iter()
        .find(|e| e.url.starts_with("https://"))
        .or_else(|| probe_list.first())
        .map(|e| e.url.clone())
        .unwrap_or_else(|| "https://www.youtube.com".to_string());

    if let Some(sb_err) = probes.iter().find(|m| {
        matches!(
            m.dpi_verdict,
            "spawn_error" | "sandbox_timeout" | "proxy_error"
        ) || m.exit_code == 97
    }) {
        return (
            sb_err.url.clone(),
            "sandbox_error",
            95,
            if sb_err.error.is_empty() {
                "Ошибка подключения через локальную песочницу fuzzer (SOCKS5 / curl 97). Проверьте DNS и маркер маршрутизации nftables.".to_string()
            } else {
                sb_err.error.clone()
            },
        );
    }

    let has_required = probes.iter().any(|m| !m.optional);
    let required_ok = if has_required {
        !probes.is_empty() && probes.iter().filter(|m| !m.optional).all(|m| m.success)
    } else {
        !probes.is_empty() && probes.iter().all(|m| m.success)
    };
    let all_ok = !probes.is_empty() && probes.iter().all(|m| m.success);
    if all_ok {
        return (
            default_url,
            "none",
            92,
            "Прямое WAN-соединение проходит штатно без десинхронизации.".to_string(),
        );
    }
    if required_ok {
        return (
            default_url,
            "none",
            88,
            "Основной HTTPS/TCP-канал работает напрямую без десинхронизации (опциональные UDP/QUIC-пробы ограничены отдельно).".to_string(),
        );
    }

    let failing = probes
        .iter()
        .find(|m| !m.success && !m.optional)
        .or_else(|| probes.iter().find(|m| !m.success));
    let fail_url = failing.map(|m| m.url.clone()).unwrap_or(default_url);
    let (dtype, conf, details) = match failing {
        Some(m) if m.dpi_verdict == "rst" => (
            "rst",
            90,
            "Обнаружен активный сброс TCP RST при отправке TLS ClientHello на прямом канале.",
        ),
        Some(m) if m.dpi_verdict == "throttled_stream" => (
            "throttle",
            92,
            "Обнаружено ограничение полосы или обрыв потоковой передачи данных.",
        ),
        Some(m) if m.dpi_verdict == "throttled_16k" => (
            "throttle",
            88,
            "Обнаружено ограничение потока данных после передачи первых ~16 КБ.",
        ),
        Some(m)
            if m.dpi_verdict == "conn_refused" || (m.exit_code == 28 && m.handshake_ms == 0) =>
        {
            (
                "ip_block",
                84,
                "Отсутствует ответ на TCP-подключение на прямом маршруте — вероятна фильтрация по IP-адресу.",
            )
        }
        Some(m) if m.exit_code == 6 || m.dpi_verdict == "dns_error" => {
            ("dns_block", 88, "Не удалось разрешить доменное имя цели.")
        }
        _ => (
            "throttle",
            78,
            "Таймаут TLS-рукопожатия на прямом WAN-маршруте; требуется сегментация пакетов.",
        ),
    };
    (fail_url, dtype, conf, details.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TlsProbeVersion {
    Tls13,
    Tls12,
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParsedTlsResponse {
    ServerHello {
        negotiated_version: &'static str,
    },
    Alert {
        level: u8,
        desc: u8,
        name: &'static str,
    },
    InvalidOrTruncated,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct ProbeTlsStepOutcome {
    pub ok: bool,
    pub tcp_ms: u32,
    pub tls_ms: u32,
    pub tls_version: String,
    pub error: String,
    #[serde(default)]
    pub server_alert: Option<u8>,
    #[serde(default)]
    pub server_unsupported: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FilterDiagnosisReport {
    pub transport_class: String,
    #[serde(default)]
    pub filter_class: String,
    pub class_label: String,
    pub summary: String,
    pub traits: Vec<String>,
    pub probes: Value,
    pub minimal_recommended_strategy: String,
    #[serde(default)]
    pub recommended_strategy_name: String,
    pub recommendation_reason: String,
}

fn append_tls_ext(exts: &mut Vec<u8>, ext_type: u16, payload: &[u8]) {
    exts.extend_from_slice(&ext_type.to_be_bytes());
    exts.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    exts.extend_from_slice(payload);
}

fn build_probe_client_hello(sni: &str, version: TlsProbeVersion) -> Vec<u8> {
    use x25519_dalek::{PublicKey, StaticSecret};

    let mut random = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut random);

    let mut exts = Vec::with_capacity(256);
    let sni_bytes = sni.trim().as_bytes();
    if !sni_bytes.is_empty() && sni_bytes.len() <= 253 {
        let mut sni_payload = Vec::with_capacity(5 + sni_bytes.len());
        sni_payload.extend_from_slice(&((3 + sni_bytes.len()) as u16).to_be_bytes());
        sni_payload.push(0x00);
        sni_payload.extend_from_slice(&(sni_bytes.len() as u16).to_be_bytes());
        sni_payload.extend_from_slice(sni_bytes);
        append_tls_ext(&mut exts, 0x0000, &sni_payload);
    }

    // ec_point_formats (uncompressed)
    append_tls_ext(&mut exts, 0x000b, &[0x01, 0x00]);
    // supported_groups (x25519, secp256r1, secp384r1)
    append_tls_ext(
        &mut exts,
        0x000a,
        &[0x00, 0x06, 0x00, 0x1d, 0x00, 0x17, 0x00, 0x18],
    );
    // ALPN: h2, http/1.1
    append_tls_ext(
        &mut exts,
        0x0010,
        &[
            0x00, 0x0c, 0x02, b'h', b'2', 0x08, b'h', b't', b't', b'p', b'/', b'1', b'.', b'1',
        ],
    );
    // signature_algorithms (ECDSA/RSA-PSS/RSA-PKCS1 SHA256/384/512)
    append_tls_ext(
        &mut exts,
        0x000d,
        &[
            0x00, 0x10, 0x04, 0x03, 0x08, 0x04, 0x04, 0x01, 0x05, 0x03, 0x08, 0x05, 0x05, 0x01,
            0x08, 0x06, 0x06, 0x01,
        ],
    );

    if matches!(version, TlsProbeVersion::Tls12 | TlsProbeVersion::Any) {
        // extended_master_secret (0x0017) & renegotiation_info (0xff01)
        append_tls_ext(&mut exts, 0x0017, &[]);
        append_tls_ext(&mut exts, 0xff01, &[0x00]);
    }

    if matches!(version, TlsProbeVersion::Tls13 | TlsProbeVersion::Any) {
        let ver_list: &[u8] = match version {
            TlsProbeVersion::Tls13 => &[0x02, 0x03, 0x04],
            TlsProbeVersion::Any => &[0x04, 0x03, 0x04, 0x03, 0x03],
            TlsProbeVersion::Tls12 => &[],
        };
        append_tls_ext(&mut exts, 0x002b, ver_list);
        append_tls_ext(&mut exts, 0x002d, &[0x01, 0x01]);

        let mut raw_secret = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut raw_secret);
        let secret = StaticSecret::from(raw_secret);
        let pub_key = PublicKey::from(&secret);
        let mut ks = Vec::with_capacity(38);
        ks.extend_from_slice(&[0x00, 0x24, 0x00, 0x1d, 0x00, 0x20]);
        ks.extend_from_slice(pub_key.as_bytes());
        append_tls_ext(&mut exts, 0x0033, &ks);
    }

    let cipher_bytes: &[u8] = match version {
        TlsProbeVersion::Tls13 => &[0x13, 0x01, 0x13, 0x02, 0x13, 0x03],
        TlsProbeVersion::Tls12 => &[
            0xc0, 0x2b, 0xc0, 0x2f, 0xc0, 0x2c, 0xc0, 0x30, 0xcc, 0xa9, 0xcc, 0xa8, 0xc0, 0x13,
            0xc0, 0x14, 0x00, 0x9c, 0x00, 0x9d, 0x00, 0x2f, 0x00, 0x35,
        ],
        TlsProbeVersion::Any => &[
            0x13, 0x01, 0x13, 0x02, 0x13, 0x03, 0xc0, 0x2b, 0xc0, 0x2f, 0xc0, 0x2c, 0xc0, 0x30,
            0xcc, 0xa9, 0xcc, 0xa8, 0xc0, 0x13, 0xc0, 0x14, 0x00, 0x9c, 0x00, 0x9d, 0x00, 0x2f,
            0x00, 0x35,
        ],
    };

    let mut body = Vec::with_capacity(96 + cipher_bytes.len() + exts.len());
    body.extend_from_slice(&[0x03, 0x03]);
    body.extend_from_slice(&random);
    if matches!(version, TlsProbeVersion::Tls12) {
        body.push(0x00);
    } else {
        let mut session_id = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut session_id);
        body.push(32);
        body.extend_from_slice(&session_id);
    }
    body.extend_from_slice(&(cipher_bytes.len() as u16).to_be_bytes());
    body.extend_from_slice(cipher_bytes);
    body.extend_from_slice(&[0x01, 0x00]); // null compression
    body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
    body.extend_from_slice(&exts);

    let hs_len = body.len();
    let mut handshake = Vec::with_capacity(4 + hs_len);
    handshake.push(0x01);
    handshake.push(((hs_len >> 16) & 0xff) as u8);
    handshake.push(((hs_len >> 8) & 0xff) as u8);
    handshake.push((hs_len & 0xff) as u8);
    handshake.extend_from_slice(&body);

    let mut record = Vec::with_capacity(5 + handshake.len());
    record.extend_from_slice(&[0x16, 0x03, 0x01]);
    record.extend_from_slice(&(handshake.len() as u16).to_be_bytes());
    record.extend_from_slice(&handshake);
    record
}

fn tls_alert_name(desc: u8) -> &'static str {
    match desc {
        0 => "close_notify",
        10 => "unexpected_message",
        20 => "bad_record_mac",
        40 => "handshake_failure",
        42 => "bad_certificate",
        47 => "illegal_parameter",
        48 => "unknown_ca",
        50 => "decode_error",
        70 => "protocol_version",
        71 => "insufficient_security",
        80 => "internal_error",
        86 => "inappropriate_fallback",
        90 => "user_canceled",
        109 => "missing_extension",
        110 => "unsupported_extension",
        112 => "unrecognized_name",
        _ => "tls_alert",
    }
}

fn parse_tls_server_response(buf: &[u8]) -> ParsedTlsResponse {
    if buf.len() >= 7 && buf[0] == 0x15 {
        return ParsedTlsResponse::Alert {
            level: buf[5],
            desc: buf[6],
            name: tls_alert_name(buf[6]),
        };
    }
    if buf.len() < 44 || buf[0] != 0x16 || buf[5] != 0x02 {
        return ParsedTlsResponse::InvalidOrTruncated;
    }
    let rec_len = u16::from_be_bytes([buf[3], buf[4]]) as usize;
    let end = (5 + rec_len).min(buf.len());
    let hs = &buf[5..end];
    if hs.len() < 39 {
        return ParsedTlsResponse::InvalidOrTruncated;
    }
    let legacy_ver = (hs[4], hs[5]);
    let mut pos = 4 + 2 + 32;
    if pos >= hs.len() {
        return ParsedTlsResponse::ServerHello {
            negotiated_version: if legacy_ver == (0x03, 0x03) {
                "TLS 1.2"
            } else {
                "TLS 1.x"
            },
        };
    }
    let sid_len = hs[pos] as usize;
    pos += 1 + sid_len + 2 + 1;
    let mut negotiated = if legacy_ver == (0x03, 0x03) {
        "TLS 1.2"
    } else {
        "TLS 1.x"
    };
    if pos + 2 <= hs.len() {
        let exts_len = u16::from_be_bytes([hs[pos], hs[pos + 1]]) as usize;
        pos += 2;
        let exts_end = (pos + exts_len).min(hs.len());
        while pos + 4 <= exts_end {
            let ext_type = u16::from_be_bytes([hs[pos], hs[pos + 1]]);
            let ext_len = u16::from_be_bytes([hs[pos + 2], hs[pos + 3]]) as usize;
            pos += 4;
            if pos + ext_len > exts_end {
                break;
            }
            if ext_type == 0x002b && ext_len >= 2 && hs[pos] == 0x03 && hs[pos + 1] == 0x04 {
                negotiated = "TLS 1.3";
                break;
            }
            pos += ext_len;
        }
    }
    ParsedTlsResponse::ServerHello {
        negotiated_version: negotiated,
    }
}

async fn socks5_read_reply_addr(stream: &mut TokioTcpStream, atyp: u8) -> Result<(), &'static str> {
    let tail_len = match atyp {
        0x01 => 6usize,
        0x04 => 18usize,
        0x03 => {
            let mut l = [0u8; 1];
            stream
                .read_exact(&mut l)
                .await
                .map_err(|_| "socks5_reply_truncated")?;
            usize::from(l[0]) + 2
        }
        _ => return Err("socks5_bad_atyp"),
    };
    let mut tail = vec![0u8; tail_len];
    stream
        .read_exact(&mut tail)
        .await
        .map_err(|_| "socks5_reply_truncated")?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn probe_tls_via_socks(
    socks_port: u16,
    host: &str,
    ip_override: Option<IpAddr>,
    dst_port: u16,
    sni: &str,
    version: TlsProbeVersion,
    accept_server_alert: bool,
    timeout_ms: u64,
) -> ProbeTlsStepOutcome {
    let fail = |tcp_ms: u32, err: String, server_alert: Option<u8>, unsupported: bool| {
        ProbeTlsStepOutcome {
            ok: false,
            tcp_ms,
            tls_ms: 0,
            tls_version: String::new(),
            error: err,
            server_alert,
            server_unsupported: unsupported,
        }
    };

    let io_timeout = Duration::from_millis(timeout_ms.clamp(400, 10_000));
    let started = Instant::now();
    let proxy_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, socks_port));
    let Ok(Ok(mut stream)) = tokio::time::timeout(
        Duration::from_millis(2000),
        TokioTcpStream::connect(proxy_addr),
    )
    .await
    else {
        return fail(0, "socks5_sandbox_unreachable".to_string(), None, false);
    };
    let _ = stream.set_nodelay(true);

    if stream.write_all(&[0x05, 0x01, 0x00]).await.is_err() {
        return fail(0, "socks5_handshake_write_failed".to_string(), None, false);
    }
    let mut greet = [0u8; 2];
    match tokio::time::timeout(Duration::from_millis(1200), stream.read_exact(&mut greet)).await {
        Ok(Ok(_)) => {}
        _ => return fail(0, "socks5_handshake_timeout".to_string(), None, false),
    }
    if greet != [0x05, 0x00] {
        return fail(0, "socks5_auth_rejected".to_string(), None, false);
    }

    let mut req = Vec::with_capacity(32);
    req.extend_from_slice(&[0x05, 0x01, 0x00]); // CONNECT
    match ip_override.or_else(|| host.parse::<IpAddr>().ok()) {
        Some(IpAddr::V4(v4)) => {
            req.push(0x01);
            req.extend_from_slice(&v4.octets());
        }
        Some(IpAddr::V6(v6)) => {
            req.push(0x04);
            req.extend_from_slice(&v6.octets());
        }
        None => {
            let hb = host.trim().as_bytes();
            if hb.is_empty() || hb.len() > 255 {
                return fail(0, "invalid_target_host".to_string(), None, false);
            }
            req.push(0x03);
            req.push(hb.len() as u8);
            req.extend_from_slice(hb);
        }
    }
    req.extend_from_slice(&dst_port.to_be_bytes());

    if stream.write_all(&req).await.is_err() {
        return fail(0, "socks5_connect_write_failed".to_string(), None, false);
    }
    let mut hdr = [0u8; 4];
    match tokio::time::timeout(io_timeout, stream.read_exact(&mut hdr)).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => {
            return fail(0, format!("tcp_connect_failed: {e}"), None, false);
        }
        Err(_) => {
            return fail(0, "tcp_timeout".to_string(), None, false);
        }
    }
    if socks5_read_reply_addr(&mut stream, hdr[3]).await.is_err() {
        return fail(0, "socks5_reply_truncated".to_string(), None, false);
    }
    if hdr[1] != 0x00 {
        let reason = match hdr[1] {
            0x03 => "network_unreachable",
            0x04 => "host_unreachable",
            0x05 => "connection_refused",
            0x06 => "ttl_expired",
            _ => "socks5_connect_failed",
        };
        return fail(0, format!("{reason} (rep={})", hdr[1]), None, false);
    }

    let tcp_ms = started.elapsed().as_millis().max(1) as u32;
    let tls_started = Instant::now();
    let hello = build_probe_client_hello(sni, version);
    if stream.write_all(&hello).await.is_err() || stream.flush().await.is_err() {
        return fail(tcp_ms, "tls_write_failed".to_string(), None, false);
    }

    let mut resp = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    let deadline = Instant::now() + io_timeout;
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            if resp.is_empty() {
                return fail(tcp_ms, "tls_timeout".to_string(), None, false);
            }
            break;
        }
        match tokio::time::timeout(rem, stream.read(&mut chunk)).await {
            Ok(Ok(0)) => {
                if resp.is_empty() {
                    return fail(tcp_ms, "tls_eof".to_string(), None, false);
                }
                break;
            }
            Ok(Ok(n)) => {
                resp.extend_from_slice(&chunk[..n]);
                if resp.len() >= 5 {
                    let rec_len = u16::from_be_bytes([resp[3], resp[4]]) as usize;
                    if resp.len() >= 5 + rec_len || resp.len() >= 4096 {
                        break;
                    }
                }
            }
            Ok(Err(e)) => {
                if resp.is_empty() {
                    return fail(tcp_ms, format!("tls_rst: {e}"), None, false);
                }
                break;
            }
            Err(_) => {
                if resp.is_empty() {
                    return fail(tcp_ms, "tls_timeout".to_string(), None, false);
                }
                break;
            }
        }
    }

    let tls_ms = tls_started.elapsed().as_millis().max(1) as u32;
    match parse_tls_server_response(&resp) {
        ParsedTlsResponse::ServerHello { negotiated_version } => {
            let version_ok = match version {
                TlsProbeVersion::Tls13 => negotiated_version == "TLS 1.3",
                TlsProbeVersion::Tls12 => negotiated_version == "TLS 1.2",
                TlsProbeVersion::Any => true,
            };
            if version_ok {
                ProbeTlsStepOutcome {
                    ok: true,
                    tcp_ms,
                    tls_ms,
                    tls_version: negotiated_version.to_string(),
                    error: String::new(),
                    server_alert: None,
                    server_unsupported: false,
                }
            } else {
                let expected = match version {
                    TlsProbeVersion::Tls13 => "TLS 1.3",
                    TlsProbeVersion::Tls12 => "TLS 1.2",
                    TlsProbeVersion::Any => "TLS",
                };
                ProbeTlsStepOutcome {
                    ok: false,
                    tcp_ms,
                    tls_ms,
                    tls_version: negotiated_version.to_string(),
                    error: format!(
                        "server_negotiated_{}_instead_of_{}",
                        negotiated_version, expected
                    ),
                    server_alert: None,
                    server_unsupported: true,
                }
            }
        }
        ParsedTlsResponse::Alert { desc, name, .. } => {
            let unsupported = !accept_server_alert && matches!(desc, 40 | 70);
            if accept_server_alert {
                ProbeTlsStepOutcome {
                    ok: true,
                    tcp_ms,
                    tls_ms,
                    tls_version: "TLS Alert".to_string(),
                    error: format!("server_alert:{desc}:{name}"),
                    server_alert: Some(desc),
                    server_unsupported: false,
                }
            } else {
                fail(
                    tcp_ms,
                    format!("tls_alert_{desc} ({name})"),
                    Some(desc),
                    unsupported,
                )
            }
        }
        ParsedTlsResponse::InvalidOrTruncated => {
            fail(tcp_ms, "tls_invalid_response".to_string(), None, false)
        }
    }
}

#[derive(Debug, Clone)]
struct FilterDiagnosisInput<'a> {
    control_ok: bool,
    tls13_ok: bool,
    tls12_ok: bool,
    tls13_unsupported: bool,
    tls12_unsupported: bool,
    repeat_ok: bool,
    main_verdict: &'a str,
    main_handshake_ms: u32,
    main_exit_code: i32,
}

fn classify_filter_diagnosis_detailed(
    input: &FilterDiagnosisInput<'_>,
    probes_snapshot: Value,
) -> FilterDiagnosisReport {
    let mut traits: Vec<String> = Vec::new();
    traits.push(if input.control_ok {
        "control_sni_ok".into()
    } else {
        "control_sni_failed".into()
    });
    if input.tls13_unsupported {
        traits.push("tls13_not_supported_by_server".into());
    } else {
        traits.push(if input.tls13_ok {
            "tls13_ok".into()
        } else {
            "tls13_filtered".into()
        });
    }
    if input.tls12_unsupported {
        traits.push("tls12_not_supported_by_server".into());
    } else {
        traits.push(if input.tls12_ok {
            "tls12_ok".into()
        } else {
            "tls12_filtered".into()
        });
    }

    if matches!(
        input.main_verdict,
        "spawn_error" | "sandbox_timeout" | "proxy_error"
    ) || input.main_exit_code == 97
    {
        traits.push("sandbox_error".into());
        return FilterDiagnosisReport {
            transport_class: "sandbox_error".into(),
            filter_class: "sandbox_error".into(),
            class_label: "Ошибка песочницы диагностики".into(),
            summary: "Локальная песочница tachyon-core не смогла выполнить проверку WAN (проверьте SOCKS5, DNS и маркер маршрутизации nftables).".into(),
            traits,
            probes: probes_snapshot,
            minimal_recommended_strategy: "none".into(),
            recommended_strategy_name: String::new(),
            recommendation_reason: "Невозможно вынести точный диагноз канала, пока песочница не сможет выходить на внешний WAN.".into(),
        };
    }

    if input.main_verdict == "dns_error" || input.main_exit_code == 6 {
        traits.push("dns_failed".into());
        return FilterDiagnosisReport {
            transport_class: "dns".into(),
            filter_class: "dns".into(),
            class_label: "Ошибка разрешения DNS".into(),
            summary: "Не удалось получить валидный внешний IP-адрес для целевого домена на прямом канале.".into(),
            traits,
            probes: probes_snapshot,
            minimal_recommended_strategy: "none".into(),
            recommended_strategy_name: String::new(),
            recommendation_reason: "Проверьте настройки DoH/DoT или системного DNS; пакетная десинхронизация не решает сбой DNS-резолва.".into(),
        };
    }

    if !input.control_ok && !input.tls13_ok && !input.tls12_ok {
        let probe_tcp_ok = |key: &str| {
            probes_snapshot
                .get(key)
                .and_then(|p| p.get("tcp_ms"))
                .and_then(Value::as_u64)
                .is_some_and(|ms| ms > 0)
        };
        let any_tcp_connected = probe_tcp_ok("control_probe")
            || probe_tcp_ok("target_tls13")
            || probe_tcp_ok("target_tls12")
            || input.main_handshake_ms > 0;
        if any_tcp_connected {
            traits.push("tcp_syn_ok_tls_filtered".into());
            return FilterDiagnosisReport {
                transport_class: "sni".into(),
                filter_class: "sni".into(),
                class_label: "Фильтрация на этапе TLS (TCP-соединение установлено)".into(),
                summary: "TCP SYN-ACK прошёл, но рукопожатие TLS было прервано (включая контрольный SNI, который часть серверов сбрасывает сама). Десинхронизация пакетов применима.".into(),
                traits,
                probes: probes_snapshot,
                minimal_recommended_strategy:
                    "preset=auto mode=fake_split split_pos=midsld fooling=autottl auto_tune=true"
                        .into(),
                recommended_strategy_name: "Adaptive Auto-Tune + FakeSplit".into(),
                recommendation_reason: "IP-адрес доступен по TCP; подберите профиль сегментации ClientHello, чтобы предотвратить разрыв TLS-рукопожатия.".into(),
            };
        }
        traits.push("ip_level_loss".into());
        return FilterDiagnosisReport {
            transport_class: "ipdrop".into(),
            filter_class: "ipdrop".into(),
            class_label: "Ограничение на уровне IP или маршрута".into(),
            summary: "Ни контрольный SNI, ни целевой домен не завершают рукопожатие на данном адресе: фильтрация происходит по IP-адресу или порт недоступен.".into(),
            traits,
            probes: probes_snapshot,
            minimal_recommended_strategy: "none".into(),
            recommended_strategy_name: String::new(),
            recommendation_reason: "Локальная сегментация пакетов не снимает ограничения по IP-адресу; направьте домен через внешний туннель или выберите другой адрес.".into(),
        };
    }

    if matches!(input.main_verdict, "throttled_16k" | "throttled_stream") {
        traits.push("post_handshake_cap".into());
        return FilterDiagnosisReport {
            transport_class: "freeze".into(),
            filter_class: "freeze".into(),
            class_label: "Замедление или обрыв потока после 16–32 КБ".into(),
            summary: "Рукопожатие проходит, но передача полезных данных замирает или рвётся внутри стартового окна ~16–32 КБ.".into(),
            traits,
            probes: probes_snapshot,
            minimal_recommended_strategy:
                "mode=fake_disorder split_pos=midsld fooling=autottl wsize=1 wscale=6 auto_tune=true"
                    .into(),
            recommended_strategy_name: "Fake + Disorder + Window Clamp".into(),
            recommendation_reason: "Требуется смена порядка сегментов с ложным ClientHello и ограничением окна передачи, чтобы предотвратить обрыв после стартового окна.".into(),
        };
    }

    let tls13_filtered = !input.tls13_ok && !input.tls13_unsupported;
    let tls12_filtered = !input.tls12_ok && !input.tls12_unsupported;
    let any_tls_ok = input.tls13_ok || input.tls12_ok;

    if input.control_ok && any_tls_ok && !tls13_filtered && !tls12_filtered && !input.repeat_ok {
        traits.push("adaptive_repeat_failed".into());
        return FilterDiagnosisReport {
            transport_class: "adaptive".into(),
            filter_class: "adaptive".into(),
            class_label: "Адаптивный фильтр (повторная сессия ограничена)".into(),
            summary: "Первое соединение с целевым SNI прошло успешно, однако немедленная повторная попытка к тому же узлу была остановлена.".into(),
            traits,
            probes: probes_snapshot,
            minimal_recommended_strategy:
                "preset=auto mode=fake_split split_pos=midsld fooling=autottl auto_tune=true"
                    .into(),
            recommended_strategy_name: "Adaptive Auto-Tune + FakeSplit".into(),
            recommendation_reason: "Необходима активная адаптивная десинхронизация (auto_tune + ротация параметров), так как статическая нарезка на этом узле нестабильна.".into(),
        };
    }

    if input.control_ok && tls13_filtered && input.tls12_ok {
        traits.push("tls13_only_snifilter".into());
        return FilterDiagnosisReport {
            transport_class: "sni".into(),
            filter_class: "sni".into(),
            class_label: "Селективная фильтрация TLS 1.3 по SNI".into(),
            summary: "Контрольный SNI и TLS 1.2 на том же IP-адресе проходят, но TLS 1.3 ClientHello останавливается.".into(),
            traits,
            probes: probes_snapshot,
            minimal_recommended_strategy: "mode=tlsrec split_pos=sni tlsrec_first=true".into(),
            recommended_strategy_name: "TLS Record Split @ SNI".into(),
            recommendation_reason: "Достаточно фрагментации TLS Record без инжекции ложных пакетов и подбора TTL.".into(),
        };
    }

    if input.control_ok && input.tls13_ok && tls12_filtered {
        traits.push("tls12_only_snifilter".into());
        return FilterDiagnosisReport {
            transport_class: "sni".into(),
            filter_class: "sni".into(),
            class_label: "Селективная фильтрация TLS 1.2 по SNI".into(),
            summary: "TLS 1.3 и контрольный SNI проходят, однако соединения по TLS 1.2 на данном адресе останавливаются.".into(),
            traits,
            probes: probes_snapshot,
            minimal_recommended_strategy:
                "mode=multidisorder split_pos=1,sniext+1,midsld split_delay_ms=1".into(),
            recommended_strategy_name: "Pure Multi-Disorder 1+SNIExt+MidSLD".into(),
            recommendation_reason: "Для устойчивой работы как TLS 1.2, так и TLS 1.3 клиентов требуется сегментация ClientHello с обратным порядком.".into(),
        };
    }

    if input.control_ok && (tls13_filtered || tls12_filtered) {
        if input.main_verdict == "rst" {
            traits.push("active_tcp_rst".into());
            return FilterDiagnosisReport {
                transport_class: "sni".into(),
                filter_class: "sni".into(),
                class_label: "Активный сброс TCP RST по полю SNI".into(),
                summary: "Контрольный SNI к тому же узлу отвечает, а целевой SNI вызывает немедленный TCP RST в TLS 1.2 и TLS 1.3.".into(),
                traits,
                probes: probes_snapshot,
                minimal_recommended_strategy:
                    "mode=fake_disorder split_pos=midsld fooling=autottl repeats=2".into(),
                recommended_strategy_name: "Fake + Disorder @ MidSLD (AutoTTL)".into(),
                recommendation_reason: "На транзитный узел с активным RST рекомендуется fake_disorder с AutoTTL и обратным порядком сегментов.".into(),
            };
        }
        if input.main_exit_code == 28 && input.main_handshake_ms > 0 {
            traits.push("post_sni_stall".into());
            return FilterDiagnosisReport {
                transport_class: "freeze".into(),
                filter_class: "freeze".into(),
                class_label: "Остановка ответа ServerHello по SNI".into(),
                summary: "TCP-соединение устанавливается и контрольный SNI проходит, но ответ на целевой ClientHello не приходит (таймаут ожидания).".into(),
                traits,
                probes: probes_snapshot,
                minimal_recommended_strategy:
                    "mode=multidisorder split_pos=1,sniext+1,midsld split_delay_ms=1".into(),
                recommended_strategy_name: "Pure Multi-Disorder 1+SNIExt+MidSLD".into(),
                recommendation_reason: "Оптимальная базовая стратегия — многоточечная сегментация с обратным порядком по границе SNI.".into(),
            };
        }
        traits.push("sni_filtered_both_tls".into());
        return FilterDiagnosisReport {
            transport_class: "sni".into(),
            filter_class: "sni".into(),
            class_label: "Фильтрация по SNI для TLS 1.2 и TLS 1.3".into(),
            summary: "Контрольный SNI открывается штатно, тогда как целевой SNI не проходит ни по TLS 1.2, ни по TLS 1.3.".into(),
            traits,
            probes: probes_snapshot,
            minimal_recommended_strategy:
                "mode=multidisorder split_pos=1,sniext+1,midsld split_delay_ms=1".into(),
            recommended_strategy_name: "Pure Multi-Disorder 1+SNIExt+MidSLD".into(),
            recommendation_reason: "Рекомендуется многоточечная сегментация ClientHello без риска ложных пакетов; при сохранении обрывов бенчмарк подберёт L2-комбинацию.".into(),
        };
    }

    let main_ok = matches!(
        input.main_verdict,
        "ok" | "verified_32k" | "verified_256k" | "none"
    );
    if !main_ok {
        traits.push("http_path_interference".into());
        return FilterDiagnosisReport {
            transport_class: "freeze".into(),
            filter_class: "freeze".into(),
            class_label: "Прерывание после TLS-рукопожатия".into(),
            summary: "Базовое TLS-рукопожатие проходит, однако HTTP-запрос обрывается или отклоняется на маршруте.".into(),
            traits,
            probes: probes_snapshot,
            minimal_recommended_strategy:
                "mode=fake_split split_pos=midsld fooling=autottl auto_tune=true".into(),
            recommended_strategy_name: "Fake + Split @ MidSLD (AutoTTL)".into(),
            recommendation_reason: "Рекомендуется fake_split с AutoTTL для устойчивой доставки стартовых сегментов и данных.".into(),
        };
    }

    traits.push("direct_clean".into());
    let summary = if input.tls12_unsupported {
        "Прямое соединение TLS 1.3 и HTTP проходит без ограничений (сам сервер не поддерживает TLS 1.2).".to_string()
    } else if input.tls13_unsupported {
        "Прямое соединение TLS 1.2 и HTTP проходит без ограничений (сам сервер не поддерживает TLS 1.3).".to_string()
    } else if !input.control_ok {
        "Целевой домен отвечает напрямую без ограничений по TLS 1.2 и TLS 1.3 (контрольный SNI не ответил на данном адресе).".to_string()
    } else {
        "Контрольный SNI, TLS 1.2, TLS 1.3 и повторная проба завершаются без сбоев и замедления."
            .to_string()
    };
    FilterDiagnosisReport {
        transport_class: "pass".into(),
        filter_class: "pass".into(),
        class_label: "Прямое соединение без ограничений".into(),
        summary,
        traits,
        probes: probes_snapshot,
        minimal_recommended_strategy: "none".into(),
        recommended_strategy_name: String::new(),
        recommendation_reason: "Вмешательство промежуточных сетевых узлов не зафиксировано; десинхронизация не требуется.".into(),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
fn classify_filter_diagnosis(
    control_ok: bool,
    tls13_ok: bool,
    tls12_ok: bool,
    repeat_ok: bool,
    main_verdict: &str,
    main_handshake_ms: u32,
    main_exit_code: i32,
    probes_snapshot: Value,
) -> FilterDiagnosisReport {
    classify_filter_diagnosis_detailed(
        &FilterDiagnosisInput {
            control_ok,
            tls13_ok,
            tls12_ok,
            tls13_unsupported: false,
            tls12_unsupported: false,
            repeat_ok,
            main_verdict,
            main_handshake_ms,
            main_exit_code,
        },
        probes_snapshot,
    )
}

fn reconcile_detection_with_filter_diagnosis(
    dtype: &'static str,
    conf: u8,
    details: String,
    diag: &FilterDiagnosisReport,
) -> (&'static str, u8, String) {
    match diag.transport_class.as_str() {
        "sandbox_error" => ("sandbox_error", 95, diag.summary.clone()),
        "dns" => ("dns_block", 90, diag.summary.clone()),
        "ipdrop" => ("ip_block", 88, diag.summary.clone()),
        "pass" => {
            if matches!(dtype, "ip_block" | "dns_block" | "sandbox_error") {
                ("none", 88, diag.summary.clone())
            } else {
                (dtype, conf, details)
            }
        }
        _ => {
            if matches!(dtype, "none" | "ip_block" | "dns_block" | "sandbox_error") {
                let next_type = if diag.traits.iter().any(|t| t == "active_tcp_rst") {
                    "rst"
                } else {
                    "throttle"
                };
                (next_type, 86, diag.summary.clone())
            } else {
                (dtype, conf, details)
            }
        }
    }
}

fn strategy_family(args: &str) -> (&'static str, bool, u16, u32) {
    let mut mode = String::new();
    let mut has_fake = false;
    let mut seqovl = 0u16;
    let mut wsize = 0u32;
    for tok in args.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=') {
            let kl = k.trim().to_ascii_lowercase();
            let vl = v.trim().to_ascii_lowercase();
            match kl.as_str() {
                "preset" => {
                    mode = vl;
                }
                "mode" => {
                    mode = vl;
                }
                "seqovl" => {
                    seqovl = vl.parse::<u16>().unwrap_or(0);
                }
                "wsize" | "wssize" => {
                    wsize = vl
                        .split(':')
                        .next()
                        .and_then(|s| s.parse::<u32>().ok())
                        .unwrap_or(0);
                }
                "fooling" | "fake_sni" | "fake_ttl" if vl != "none" && !vl.is_empty() => {
                    has_fake = true;
                }
                _ => {}
            }
        }
    }
    let uses_fake = has_fake
        || matches!(
            mode.as_str(),
            "fake"
                | "fake_split"
                | "fake_disorder"
                | "hostfakesplit"
                | "fakedsplit"
                | "fakeddisorder"
        );
    (
        match mode.as_str() {
            "tlsrec" | "split" | "multisplit" | "multi_split" | "firstbyte" => "direct_split",
            "disorder" | "multidisorder" | "multi_disorder" => "disorder",
            "fake" | "fake_split" | "fake_disorder" | "hostfakesplit" | "fakedsplit"
            | "fakeddisorder" => "fake_combo",
            "oob" | "disoob" => "oob",
            _ => "auto",
        },
        uses_fake,
        seqovl,
        wsize,
    )
}

fn refine_filter_diagnosis_from_results(base: &Value, results: &[Value]) -> Value {
    let Ok(mut report) = serde_json::from_value::<FilterDiagnosisReport>(base.clone()) else {
        return base.clone();
    };
    let working: Vec<&Value> = results
        .iter()
        .filter(|r| r.get("success").and_then(Value::as_bool) == Some(true))
        .collect();
    if working.is_empty() {
        return base.clone();
    }

    fn is_tls_both(r: &Value) -> bool {
        r.get("tls_support").and_then(Value::as_str) == Some("tls12+13")
            || (r.get("tls13_ok").and_then(Value::as_bool) == Some(true)
                && r.get("tls12_ok").and_then(Value::as_bool) == Some(true))
    }

    fn pick_better<'a>(slot: &mut Option<&'a Value>, cand: &'a Value) {
        let replace = match *slot {
            None => true,
            Some(prev) => {
                let c_both = is_tls_both(cand);
                let p_both = is_tls_both(prev);
                let c_score = cand.get("score").and_then(Value::as_i64).unwrap_or(0);
                let p_score = prev.get("score").and_then(Value::as_i64).unwrap_or(0);
                (c_both, c_score) > (p_both, p_score)
            }
        };
        if replace {
            *slot = Some(cand);
        }
    }

    let mut split_best: Option<&Value> = None;
    let mut disorder_best: Option<&Value> = None;
    let mut seqovl_best: Option<&Value> = None;
    let mut fake_best: Option<&Value> = None;
    let mut window_best: Option<&Value> = None;
    let mut any_best: Option<&Value> = None;

    for item in &working {
        let args = item.get("args").and_then(Value::as_str).unwrap_or("");
        let (fam, uses_fake, seqovl, wsize) = strategy_family(args);
        pick_better(&mut any_best, item);
        if fam == "direct_split" && !uses_fake && seqovl == 0 {
            pick_better(&mut split_best, item);
        } else if fam == "disorder" && !uses_fake && seqovl == 0 && wsize == 0 {
            pick_better(&mut disorder_best, item);
        } else if seqovl > 0 && !uses_fake {
            pick_better(&mut seqovl_best, item);
        } else if wsize == 1 {
            pick_better(&mut window_best, item);
        } else if uses_fake || fam == "fake_combo" {
            pick_better(&mut fake_best, item);
        }
    }

    if report.transport_class == "pass" && split_best.is_none() && working.is_empty() {
        return base.clone();
    }

    let (emp_class, emp_trait, chosen, reason) = if let Some(s) = split_best {
        (
            "L0-",
            "filter_class_l0_minus",
            Some(s),
            "Подтверждено бенчмарком: проходит минимальная сегментация без ложных пакетов (класс L0-).",
        )
    } else if let Some(s) = disorder_best {
        (
            "L0",
            "filter_class_l0",
            Some(s),
            "Подтверждено бенчмарком: прямой разрез не проходит, работает обратный порядок сегментов без ложных пакетов (класс L0).",
        )
    } else if let Some(s) = seqovl_best {
        (
            "L0-seqovl",
            "filter_class_l0_seqovl",
            Some(s),
            "Подтверждено бенчмарком: работает сегментация с перекрытием последовательности seqovl без ложных TTL-пакетов (класс L0-seqovl).",
        )
    } else if let Some(s) = fake_best {
        (
            "L2",
            "filter_class_l2",
            Some(s),
            "Подтверждено бенчмарком: чистая сегментация не проходит, требуется комбинированная десинхронизация с ложными сегментами (класс L2).",
        )
    } else if let Some(s) = window_best {
        (
            "window",
            "filter_class_window",
            Some(s),
            "Подтверждено бенчмарком: помогает жёсткое ограничение TCP-окна wsize=1 / wscale=6 (класс window).",
        )
    } else {
        (
            report.filter_class.as_str(),
            "",
            any_best,
            "Подтверждено бенчмарком: подобрана лучшая рабочая стратегия по итогам многократной проверки.",
        )
    };

    if report.transport_class != "pass" && !emp_class.is_empty() {
        report.filter_class = emp_class.to_string();
    }
    if !emp_trait.is_empty() && !report.traits.iter().any(|t| t == emp_trait) {
        report.traits.push(emp_trait.to_string());
    }
    if let Some(best_item) = chosen
        && report.transport_class != "pass"
        && let Some(best_args) = best_item.get("args").and_then(Value::as_str)
    {
        report.minimal_recommended_strategy = best_args.to_string();
        report.recommended_strategy_name = best_item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        report.recommendation_reason = reason.to_string();
    }

    serde_json::to_value(report).unwrap_or_else(|_| base.clone())
}

async fn detect_wan_filtering_with_cache(
    bin_path: &str,
    target: &str,
    endpoints: &[ProbeEndpoint],
    dns_cache: &HashMap<(String, u16), IpAddr>,
) -> Value {
    let probe_list = if endpoints.is_empty() {
        vec![ProbeEndpoint {
            url: "https://www.youtube.com".to_string(),
            target_name: "www.youtube.com".to_string(),
            probe_kind: "tls_http".to_string(),
            allow_api_status: false,
            optional: false,
        }]
    } else {
        endpoints.to_vec()
    };
    let direct_outbound = json!({
        "type": "direct",
        "tag": "fuzzer-out",
        "routing_mark": SANDBOX_ROUTING_MARK
    });

    let sb_res = start_fuzzer_sandbox(bin_path, direct_outbound).await;
    let Ok(sb) = sb_res else {
        let (verdict, err_msg) = sb_res.err().unwrap_or(("spawn_error", String::new()));
        let probes = build_sandbox_failure_metrics(&probe_list, verdict, &err_msg);
        let (url, dtype, conf, details) = classify_wan_probe_list(&probe_list, &probes);
        let diag = classify_filter_diagnosis_detailed(
            &FilterDiagnosisInput {
                control_ok: false,
                tls13_ok: false,
                tls12_ok: false,
                tls13_unsupported: false,
                tls12_unsupported: false,
                repeat_ok: false,
                main_verdict: verdict,
                main_handshake_ms: 0,
                main_exit_code: 1,
            },
            json!({
                "host": probe_list.first().map(|e| e.target_name.as_str()).unwrap_or(""),
                "phase0_ok": false,
                "tls13_ok": false,
                "tls12_ok": false,
                "repeat_ok": false,
                "sandbox_error": err_msg,
            }),
        );
        return json!({
            "success": true,
            "target": target,
            "url": url,
            "type": dtype,
            "dpi_type": dtype,
            "confidence": conf,
            "details": details,
            "description": details,
            "filter_diagnosis": diag,
            "recommended_engines": ["desync"],
            "recommended_modes": ["presets", "deep"]
        });
    };

    let probes = probe_endpoints_with_port(sb.port, &probe_list, dns_cache, true).await;
    let (url, dtype, conf, details) = classify_wan_probe_list(&probe_list, &probes);

    // Choose a required failing HTTPS/TCP endpoint first so an optional IP-limited CDN
    // endpoint (e.g. i.ytimg.com) does not poison Phase 0 diagnosis for the main service.
    let primary_ep = probes
        .iter()
        .find(|m| !m.success && !m.optional && m.url.starts_with("https://"))
        .or_else(|| {
            probes
                .iter()
                .find(|m| !m.optional && m.url.starts_with("https://"))
        })
        .or_else(|| {
            probes
                .iter()
                .find(|m| !m.success && m.url.starts_with("https://"))
        })
        .or_else(|| probes.iter().find(|m| m.url.starts_with("https://")))
        .map(|m| m.url.as_str())
        .or_else(|| {
            probe_list
                .iter()
                .find(|e| !e.optional && e.url.starts_with("https://"))
                .or_else(|| probe_list.iter().find(|e| e.url.starts_with("https://")))
                .map(|e| e.url.as_str())
        })
        .unwrap_or("https://www.youtube.com");
    let (primary_host, primary_port) =
        extract_host_port(primary_ep).unwrap_or_else(|| ("www.youtube.com".to_string(), 443));
    let primary_ip = dns_cache
        .get(&(primary_host.clone(), primary_port))
        .copied();

    let control_sni = if primary_host.ends_with(".ru") {
        "ya.ru"
    } else {
        "www.gosuslugi.ru"
    };
    let (ctrl_probe, tls13_probe, tls12_probe) = tokio::join!(
        probe_tls_via_socks(
            sb.port,
            &primary_host,
            primary_ip,
            primary_port,
            control_sni,
            TlsProbeVersion::Any,
            true,
            2800,
        ),
        probe_tls_via_socks(
            sb.port,
            &primary_host,
            primary_ip,
            primary_port,
            &primary_host,
            TlsProbeVersion::Tls13,
            false,
            2800,
        ),
        probe_tls_via_socks(
            sb.port,
            &primary_host,
            primary_ip,
            primary_port,
            &primary_host,
            TlsProbeVersion::Tls12,
            false,
            2800,
        ),
    );

    let main_m = probes
        .iter()
        .find(|m| m.url == primary_ep)
        .or_else(|| probes.iter().find(|m| !m.optional))
        .or_else(|| probes.first());

    let control_ok = ctrl_probe.ok;
    let tls13_ok = tls13_probe.ok;
    let tls12_ok = tls12_probe.ok;

    let repeat_probe = if tls13_ok || tls12_ok {
        let repeat_ver = if tls13_ok {
            TlsProbeVersion::Tls13
        } else {
            TlsProbeVersion::Tls12
        };
        tokio::time::sleep(Duration::from_millis(150)).await;
        Some(
            probe_tls_via_socks(
                sb.port,
                &primary_host,
                primary_ip,
                primary_port,
                &primary_host,
                repeat_ver,
                false,
                2800,
            )
            .await,
        )
    } else {
        None
    };
    sb.shutdown().await;

    let repeat_ok = repeat_probe.as_ref().is_some_and(|p| p.ok);
    let main_verdict = main_m.map_or("none", |m| m.dpi_verdict);
    let main_hs = main_m.map_or(0, |m| m.handshake_ms);
    let main_exit = main_m.map_or(0, |m| m.exit_code);

    let ggc_pairs: Vec<(&str, IpAddr)> = dns_cache
        .iter()
        .filter(|((h, _), _)| is_googlevideo_host(h))
        .map(|((h, _), &ip)| (h.as_str(), ip))
        .collect();
    let ggc_clusters = discover_live_video_nodes(&ggc_pairs);

    let probes_snapshot = json!({
        "host": primary_host,
        "resolved_ip": primary_ip.map(|ip| ip.to_string()),
        "control_sni": control_sni,
        "phase0_ok": control_ok,
        "phase0_ms": ctrl_probe.tls_ms.max(ctrl_probe.tcp_ms),
        "tls13_ok": tls13_ok,
        "tls13_ms": tls13_probe.tls_ms.max(tls13_probe.tcp_ms),
        "tls12_ok": tls12_ok,
        "tls12_ms": tls12_probe.tls_ms.max(tls12_probe.tcp_ms),
        "tls13_server_unsupported": tls13_probe.server_unsupported,
        "tls12_server_unsupported": tls12_probe.server_unsupported,
        "repeat_ok": repeat_ok,
        "control_probe": ctrl_probe,
        "target_tls13": tls13_probe,
        "target_tls12": tls12_probe,
        "target_repeat": repeat_probe,
        "ggc_clusters": ggc_clusters,
    });
    let diag = classify_filter_diagnosis_detailed(
        &FilterDiagnosisInput {
            control_ok,
            tls13_ok,
            tls12_ok,
            tls13_unsupported: tls13_probe.server_unsupported,
            tls12_unsupported: tls12_probe.server_unsupported,
            repeat_ok,
            main_verdict,
            main_handshake_ms: main_hs,
            main_exit_code: main_exit,
        },
        probes_snapshot,
    );

    // Keep top-level banner strictly consistent with filter_diagnosis
    let (dtype, conf, details) =
        reconcile_detection_with_filter_diagnosis(dtype, conf, details, &diag);

    eprintln!(
        "[fuzzer] filter_diagnosis target={} host={} class={} filter_class={} minimal={} summary={}",
        target,
        primary_host,
        diag.transport_class,
        diag.filter_class,
        diag.minimal_recommended_strategy,
        diag.summary
    );

    json!({
        "success": true,
        "target": target,
        "url": url,
        "type": dtype,
        "dpi_type": dtype,
        "confidence": conf,
        "details": details,
        "description": details,
        "filter_diagnosis": diag,
        "recommended_engines": ["desync"],
        "recommended_modes": ["presets", "deep"]
    })
}

fn score_strategy_metrics(
    sub: &[SingleProbeMetrics],
    total_endpoints: usize,
) -> (
    bool,
    u16,
    u32,
    u32,
    u32,
    u64,
    bool,
    &'static str,
    i32,
    String,
) {
    if sub.is_empty() {
        return (
            false,
            0,
            0,
            0,
            0,
            0,
            false,
            "drop",
            1,
            "Нет данных проверки".into(),
        );
    }
    let has_required = sub.iter().any(|m| !m.optional);
    let passed_eval = if has_required {
        sub.iter().filter(|m| !m.optional && m.success).count()
    } else {
        sub.iter().filter(|m| m.success).count()
    };
    let required_target = if has_required {
        let req_count = sub.iter().filter(|m| !m.optional).count();
        if total_endpoints >= req_count && total_endpoints == sub.len() {
            req_count
        } else {
            total_endpoints.max(req_count)
        }
    } else {
        total_endpoints
    };
    let all_ok = passed_eval >= required_target && passed_eval > 0;
    let first = &sub[0];
    if !all_ok {
        let failed = sub
            .iter()
            .find(|m| !m.success && !m.optional)
            .or_else(|| sub.iter().find(|m| !m.success))
            .unwrap_or(first);
        return (
            false,
            failed.http_code,
            failed.handshake_ms,
            failed.ttfb_ms,
            failed.speed_kbps,
            failed.data_bytes,
            false,
            failed.dpi_verdict,
            failed.exit_code,
            failed.error.clone(),
        );
    }

    let ok_items: Vec<&SingleProbeMetrics> = sub.iter().filter(|m| m.success).collect();
    let passed = ok_items.len().max(1);
    let avg_hs =
        (ok_items.iter().map(|m| m.handshake_ms as u64).sum::<u64>() / passed as u64) as u32;
    let avg_ttfb = (ok_items.iter().map(|m| m.ttfb_ms as u64).sum::<u64>() / passed as u64) as u32;
    let avg_spd =
        (ok_items.iter().map(|m| m.speed_kbps as u64).sum::<u64>() / passed as u64) as u32;
    let total_bytes = ok_items.iter().map(|m| m.data_bytes).sum::<u64>();
    let has_streaming_ep = sub.iter().any(|m| is_streaming_url(&m.url));
    let streaming_verified_256k = ok_items
        .iter()
        .any(|m| is_streaming_url(&m.url) && m.data_verified && m.data_bytes >= 196_608);
    let verified_256k = ok_items
        .iter()
        .any(|m| m.data_verified && m.data_bytes >= 196_608);
    let verified_32k = ok_items.iter().any(|m| m.data_verified);
    let has_body_data = ok_items.iter().any(|m| m.data_bytes >= 1024);

    // Engineering composite score: rewards fast TTFB, verified payload depth, and throughput
    let latency_pts = 500i64 - (avg_ttfb as i64 / 3).min(380);
    let speed_pts = (avg_spd as i64 / 20).min(350);
    let stream_bonus = if verified_256k && (!has_streaming_ep || streaming_verified_256k) {
        260
    } else if verified_32k {
        150
    } else if has_body_data {
        40
    } else {
        0
    };
    let suite_bonus = (passed as i64 - 1) * 60;
    let optional_bonus: i64 = ok_items
        .iter()
        .filter(|m| m.optional)
        .map(|m| {
            if m.url.starts_with("quic://") {
                160
            } else {
                80
            }
        })
        .sum();
    let total_score =
        (latency_pts + speed_pts + stream_bonus + suite_bonus + optional_bonus).max(50) as i32;
    let verdict = if verified_256k {
        "verified_256k"
    } else if verified_32k {
        "verified_32k"
    } else {
        "ok"
    };

    (
        true,
        first.http_code,
        avg_hs,
        avg_ttfb,
        avg_spd,
        total_bytes,
        verified_32k,
        verdict,
        total_score,
        String::new(),
    )
}

fn adjust_strategy_score_for_suite(base_score: i32, args: &str, sub: &[SingleProbeMetrics]) -> i32 {
    let has_streaming = sub.iter().any(|m| is_streaming_url(&m.url));
    let streaming_verified = sub
        .iter()
        .any(|m| is_streaming_url(&m.url) && m.success && m.data_verified);
    let uses_oob = args.split_whitespace().any(|tok| {
        matches!(
            tok.trim().to_ascii_lowercase().as_str(),
            "mode=oob" | "mode=disoob" | "preset=oob" | "preset=disoob"
        )
    });
    if has_streaming && !streaming_verified && uses_oob {
        base_score.saturating_sub(180).max(50)
    } else {
        base_score
    }
}

fn rank_and_badge_results(results: &mut [Value]) -> Option<Value> {
    results.sort_by(|a, b| {
        let sa = a.get("success").and_then(Value::as_bool).unwrap_or(false);
        let sb = b.get("success").and_then(Value::as_bool).unwrap_or(false);
        let sca = a.get("score").and_then(Value::as_i64).unwrap_or(0);
        let scb = b.get("score").and_then(Value::as_i64).unwrap_or(0);
        sb.cmp(&sa).then_with(|| scb.cmp(&sca))
    });

    let mut best: Option<Value> = None;
    for (idx, item) in results.iter_mut().enumerate() {
        let ok = item
            .get("success")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(obj) = item.as_object_mut() {
            if ok && idx == 0 {
                obj.insert("badge".into(), json!("Лучшее совпадение"));
                best = Some(Value::Object(obj.clone()));
            } else if ok && idx == 1 {
                obj.insert("badge".into(), json!("Резерв #2"));
            } else {
                obj.remove("badge");
            }
        }
    }
    best
}

fn append_history_entry(entry: Value) {
    let mut entries: Vec<Value> = std::fs::read_to_string(history_file())
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.get("entries").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    entries.insert(0, entry);
    entries.truncate(30);

    let mut best_by_key = Map::new();
    for e in &entries {
        let eng = e.get("engine").and_then(Value::as_str).unwrap_or("desync");
        let tgt = e
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or("youtube_suite");
        let key = format!("{eng}:{tgt}");
        if !best_by_key.contains_key(&key) && e.get("best_strategy").is_some_and(|b| !b.is_null()) {
            best_by_key.insert(key, e.clone());
        }
    }

    let payload = json!({
        "success": true,
        "entries": entries,
        "best_by_key": best_by_key
    });
    if cfg!(target_os = "linux") {
        let ui_dir = crate::store::runtime_state_dir().join("ui-state");
        let _ = std::fs::create_dir_all(&ui_dir);
        if let Ok(raw) = serde_json::to_string(&payload) {
            let _ = crypto_gen::write_file_if_changed(history_file(), raw.as_bytes());
        }
    }
}

pub fn get_history() -> Value {
    if let Ok(raw) = std::fs::read_to_string(history_file())
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && val.get("entries").is_some()
    {
        return val;
    }
    json!({
        "success": true,
        "entries": [],
        "best_by_key": {}
    })
}

pub fn clear_history() -> Value {
    let _ = std::fs::remove_file(history_file());
    json!({ "success": true })
}

pub async fn stop() -> Value {
    let _gate = start_gate().lock().await;
    stop_active_benchmark_locked().await;
    let mut cur = get_status();
    if let Some(obj) = cur.as_object_mut() {
        obj.insert("running".into(), json!(false));
        obj.insert("aborted".into(), json!(true));
        obj.insert("finished_at".into(), json!(unix_now_secs()));
        obj.insert("error".into(), json!("Остановлено пользователем"));
    }
    save_state(&cur);
    json!({ "success": true, "running": false })
}

pub fn synthesize_ai_strategies(target: &str, user_prompt: &str) -> Value {
    let prompt_lc = user_prompt.to_lowercase();
    let want_udp = target.contains("discord")
        || target.contains("cs2")
        || target.contains("gaming")
        || target.contains("quic")
        || prompt_lc.contains("udp")
        || prompt_lc.contains("голос")
        || prompt_lc.contains("discord");

    let mut strategies = vec![
        json!({
            "id": "ai_ds_hostfakesplit",
            "name": "AI HostFakeSplit + MD5/BadACK (seqovl=4)",
            "engine": "desync",
            "args": "mode=fake_disorder split_pos=sni,endhost-1 fooling=md5_badack fake_sni=rzd.ru seqovl=4 repeats=2",
            "description": "Двухточечная сегментация границ SNI с перекрытием последовательности"
        }),
        json!({
            "id": "ai_ds_midsld_autottl",
            "name": "AI AutoTTL Disorder @ MidSLD",
            "engine": "desync",
            "args": "mode=fake_disorder split_pos=midsld fooling=autottl fake_sni=ozon.ru repeats=3 split_delay_ms=2",
            "description": "Адаптивный расчёт дистанции хопов с разрезом посередине SLD"
        }),
        json!({
            "id": "ai_ds_tlsrec_wsize",
            "name": "AI TLS Record Split + Window Clamp",
            "engine": "desync",
            "args": "mode=tlsrec split_pos=sni tlsrec_first=true split_delay_ms=1",
            "description": "Чистая фрагментация TLS-записей без инжекции ложных сегментов"
        }),
    ];

    if want_udp {
        strategies.insert(
            0,
            json!({
                "id": "ai_ds_hybrid_udp",
                "name": "AI Hybrid TLS + UDP Burst (Voice/Gaming)",
                "engine": "desync",
                "args": "mode=fake_split split_pos=midsld fooling=autottl fake_sni=cloudflare.com repeats=2 udp_fake=true udp_repeats=6 udp_fake_ttl=6 udplen=64",
                "description": "Комбинированная десинхронизация TLS и стартовых UDP-пакетов"
            }),
        );
    }

    let ai_file = ai_strategies_file();
    if cfg!(target_os = "linux") {
        let _ = std::fs::create_dir_all(crate::store::runtime_state_dir());
        if let Ok(raw) = serde_json::to_string(&strategies) {
            let _ = std::fs::write(&ai_file, raw.as_bytes());
        }
    }

    json!({
        "success": true,
        "async": false,
        "running": false,
        "engine": "desync",
        "target": target,
        "count": strategies.len(),
        "custom_file": ai_file.to_string_lossy().into_owned(),
        "analysis": "Синтезирован набор профилей нативного движка десинхронизации tachyon-core с учётом целевых протоколов (TLS SNI / MidSLD + UDP).",
        "strategies": strategies
    })
}

pub fn parse_fuzzer_timeout_secs(raw: Option<&str>, fallback: u64) -> u64 {
    let Some(raw_val) = raw else {
        return fallback;
    };
    let s = raw_val.trim();
    if s.is_empty() {
        return fallback;
    }
    if s == "0" || s.eq_ignore_ascii_case("unlimited") || s.eq_ignore_ascii_case("none") {
        return 0;
    }
    match s.parse::<u64>() {
        Ok(n) if n > 0 => n,
        _ => fallback,
    }
}

fn resolve_fuzzer_max_duration(timeout_secs: u64) -> Option<Duration> {
    if timeout_secs == 0 {
        None
    } else {
        Some(Duration::from_secs(timeout_secs.clamp(30, 7200)))
    }
}

fn is_allowed_fuzzer_custom_file(path: &Path) -> bool {
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    let rt_dir = crate::store::runtime_state_dir();
    let allowed = path.starts_with("/tmp")
        || path.starts_with("/var/run/tachyon")
        || path.starts_with(&rt_dir)
        || path.starts_with("/etc/tachyon");
    #[cfg(test)]
    {
        allowed || path.starts_with(std::env::temp_dir())
    }
    #[cfg(not(test))]
    {
        allowed
    }
}

fn load_fuzzer_custom_file_text(raw_path: &str) -> Option<String> {
    let p = Path::new(raw_path.trim());
    if !is_allowed_fuzzer_custom_file(p) {
        return None;
    }
    std::fs::read_to_string(p).ok()
}

#[allow(clippy::too_many_arguments)]
pub async fn start_benchmark(
    bin_path: String,
    requested_engine: &str,
    target: &str,
    custom_url: &str,
    rule_section: &str,
    custom_file: &str,
    mode: &str,
    timeout_secs: u64,
) -> Value {
    start_benchmark_with_profile(
        bin_path,
        requested_engine,
        target,
        custom_url,
        rule_section,
        custom_file,
        mode,
        timeout_secs,
        "auto",
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn start_benchmark_with_profile(
    bin_path: String,
    requested_engine: &str,
    target: &str,
    custom_url: &str,
    rule_section: &str,
    custom_file: &str,
    mode: &str,
    timeout_secs: u64,
    device_profile: &str,
) -> Value {
    if let Err(err) = validate_engine_request(requested_engine, &bin_path) {
        return json!({
            "success": false,
            "error": err
        });
    }

    let target_trimmed = target.trim();
    let target_lc = target_trimmed.to_ascii_lowercase();
    if matches!(target_lc.as_str(), "all" | "global" | "default") {
        return json!({
            "success": false,
            "error": "Цели 'all'/'global'/'default' отключены; выберите конкретный сервис или список доменов"
        });
    }

    let rule_trimmed = rule_section.trim();
    if matches!(
        rule_trimmed.to_ascii_lowercase().as_str(),
        "global" | "default"
    ) {
        return json!({
            "success": false,
            "error": "Целевые правила 'global'/'default' отключены; выберите конкретную секцию или источник"
        });
    }

    let is_custom = !custom_url.trim().is_empty() || target_lc == "custom";
    let custom_url_owned = if is_custom {
        match validate_custom_targets_input(custom_url) {
            Ok(urls) => urls.join("\n"),
            Err(err) => {
                return json!({
                    "success": false,
                    "error": err
                });
            }
        }
    } else {
        String::new()
    };

    let patterns = get_patterns()
        .get("patterns")
        .cloned()
        .unwrap_or_else(default_patterns_config);

    let mode_norm = if mode.trim().is_empty() {
        "presets"
    } else {
        mode.trim()
    };

    let mut candidates: Vec<StrategySpec> = match mode_norm {
        "ai_custom" if !custom_file.trim().is_empty() => load_fuzzer_custom_file_text(custom_file)
            .and_then(|raw| serde_json::from_str::<Vec<Value>>(&raw).ok())
            .map(|arr| {
                arr.iter()
                    .enumerate()
                    .filter_map(|(i, v)| {
                        let args = v.get("args").and_then(Value::as_str)?;
                        Some(StrategySpec {
                            id: v
                                .get("id")
                                .and_then(Value::as_str)
                                .map(String::from)
                                .unwrap_or_else(|| format!("ai_ds_{}", i + 1)),
                            name: v
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("AI Desync Profile")
                                .to_string(),
                            args: args.to_string(),
                            description: v
                                .get("description")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            source: "ai".to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_else(builtin_desync_strategies),
        "custom_only" => {
            let c = load_custom_strategies(&patterns);
            if c.is_empty() {
                builtin_desync_strategies()
            } else {
                c
            }
        }
        "deep" | "combinatorial" => {
            let mut list = builtin_desync_strategies();
            list.extend(load_custom_strategies(&patterns));
            list.extend(generate_combinatorial_strategies(&patterns, 28));
            list
        }
        _ => {
            let mut list = builtin_desync_strategies();
            list.extend(load_custom_strategies(&patterns));
            list
        }
    };

    if candidates.is_empty() {
        candidates = builtin_desync_strategies();
    }

    let target_owned = if target_trimmed.is_empty() {
        if is_custom {
            "custom".to_string()
        } else {
            "youtube_suite".to_string()
        }
    } else {
        target_trimmed.to_string()
    };

    let profile_norm = normalize_device_profile(device_profile);
    candidates = filter_and_rank_strategies_for_device_profile(
        candidates,
        &target_owned,
        &custom_url_owned,
        profile_norm,
    );
    if candidates.is_empty() {
        candidates = filter_and_rank_strategies_for_device_profile(
            builtin_desync_strategies(),
            &target_owned,
            &custom_url_owned,
            profile_norm,
        );
    }

    let endpoints =
        resolve_target_endpoints_for_profile(&target_owned, &custom_url_owned, profile_norm);
    if endpoints.is_empty() {
        return json!({
            "success": false,
            "error": "Не найдено ни одного корректного адреса для проверки"
        });
    }
    let endpoint_labels: Vec<Value> = endpoints
        .iter()
        .map(|e| {
            json!({
                "target_name": e.target_name,
                "url": e.url,
                "probe_kind": e.probe_kind
            })
        })
        .collect();

    let _gate = start_gate().lock().await;
    let now = unix_now_secs();
    let seq = FUZZER_JOB_SEQ.fetch_add(1, Ordering::Relaxed);
    let job_id = format!("fuzzer-{now}-{seq}");
    let total = candidates.len();
    let rule_owned = rule_trimmed.to_string();
    let mode_owned = mode_norm.to_string();
    let max_duration = resolve_fuzzer_max_duration(timeout_secs);

    let initial_state = json!({
        "success": true,
        "job_id": job_id,
        "running": true,
        "completed": false,
        "aborted": false,
        "engine": "desync",
        "device_profile": profile_norm,
        "target": target_owned,
        "url": endpoints.first().map(|e| e.url.as_str()).unwrap_or("https://www.youtube.com"),
        "endpoints": endpoint_labels,
        "rule_section": rule_owned,
        "mode": mode_owned,
        "phase": "detecting_dpi",
        "stage": 1,
        "started_at": now,
        "finished_at": 0,
        "total_strategies": total,
        "current_index": 0,
        "current_strategy": null,
        "progress_pct": 2,
        "best_strategy": null,
        "dpi_detection": null,
        "results": []
    });

    let job_id_ret = job_id.clone();
    let target_ret = target_owned.clone();
    let total_endpoints_ret = endpoints.len();
    let endpoint_names_ret: Vec<String> = endpoints.iter().map(|e| e.target_name.clone()).collect();
    launch_serialized_fuzzer_task(Some(&initial_state), move |run_gen, run_abort| async move {
        let started_instant = Instant::now();
        let dns_cache = prewarm_dns_cache(&endpoints).await;
        if is_run_aborted(run_gen, &run_abort) {
            return;
        }
        let dpi_det =
            detect_wan_filtering_with_cache(&bin_path, &target_owned, &endpoints, &dns_cache).await;
        let mut filter_diag = dpi_det.get("filter_diagnosis").cloned().unwrap_or(Value::Null);

        let mut results: Vec<Value> = Vec::with_capacity(total);
        let mut best: Option<Value> = None;

        for (idx, strat) in candidates.iter().enumerate() {
            if is_run_aborted(run_gen, &run_abort)
                || max_duration.is_some_and(|d| started_instant.elapsed() >= d)
            {
                break;
            }

            let pct = 5 + ((idx * 80) / total.max(1));
            let in_progress = json!({
                "success": true,
                "job_id": job_id,
                "running": true,
                "completed": false,
                "aborted": false,
                "engine": "desync",
                "target": target_owned,
                "url": endpoints.first().map(|e| e.url.as_str()).unwrap_or("https://www.youtube.com"),
                "endpoints": endpoint_labels,
                "rule_section": rule_owned,
                "mode": mode_owned,
                "phase": "exploration",
                "stage": 1,
                "started_at": now,
                "finished_at": 0,
                "total_strategies": total,
                "current_index": idx + 1,
                "current_strategy": {
                    "id": strat.id,
                    "name": strat.name,
                    "engine": "desync",
                    "args": strat.args,
                    "description": strat.description
                },
                "progress_pct": pct,
                "best_strategy": best,
                "dpi_detection": dpi_det,
                "filter_diagnosis": filter_diag,
                "results": results
            });
            save_state_if_gen(run_gen, &in_progress);

            let outbound = parse_desync_args_to_outbound(&strat.args, "fuzzer-out", true);
            let sub =
                probe_outbound_in_sandbox(&bin_path, outbound, &endpoints, &dns_cache, is_custom)
                    .await;
            if is_run_aborted(run_gen, &run_abort) {
                break;
            }

            let (
                ok,
                http_code,
                handshake_ms,
                ttfb_ms,
                speed_kbps,
                data_bytes,
                data_verified,
                verdict,
                score,
                err_msg,
            ) = score_strategy_metrics(&sub, endpoints.len());

            let passed_endpoints = sub.iter().filter(|m| m.success).count();
            let sub_json: Vec<Value> = sub
                .iter()
                .map(|m| {
                    json!({
                        "target_name": m.target_name,
                        "url": m.url,
                        "success": m.success,
                        "http_code": m.http_code,
                        "handshake_ms": m.handshake_ms,
                        "ttfb_ms": m.ttfb_ms,
                        "speed_kbps": m.speed_kbps,
                        "data_bytes": m.data_bytes,
                        "error": m.error
                    })
                })
                .collect();

            let adjusted_score = if ok {
                adjust_strategy_score_for_suite(score, &strat.args, &sub)
            } else {
                0
            };
            results.push(json!({
                "id": strat.id,
                "index": idx + 1,
                "name": strat.name,
                "engine": "desync",
                "args": strat.args,
                "description": strat.description,
                "source": strat.source,
                "success": ok,
                "http_code": http_code,
                "time_ms": ttfb_ms,
                "handshake_ms": handshake_ms,
                "ttfb_ms": ttfb_ms,
                "speed_kbps": speed_kbps,
                "data_bytes": data_bytes,
                "data_verified": data_verified,
                "dpi_verdict": verdict,
                "score": adjusted_score,
                "error": err_msg,
                "passed_endpoints": passed_endpoints,
                "total_endpoints": endpoints.len(),
                "endpoints": endpoints.iter().map(|e| e.target_name.as_str()).collect::<Vec<_>>(),
                "sub_probes": sub_json
            }));

            best = rank_and_badge_results(&mut results);
        }

        // Stage 2: Stability & TLS 1.2 + TLS 1.3 verification on top 3 working candidates
        let top_ids: Vec<(String, String)> = results
            .iter()
            .filter(|r| r.get("success").and_then(Value::as_bool) == Some(true))
            .take(3)
            .filter_map(|r| {
                Some((
                    r.get("id")?.as_str()?.to_string(),
                    r.get("args")?.as_str()?.to_string(),
                ))
            })
            .collect();

        let primary_ep_idx = endpoints
            .iter()
            .position(|e| e.url.starts_with("https://"))
            .unwrap_or(0);
        let primary_slice = &endpoints[primary_ep_idx..=primary_ep_idx];
        let tls_verify_target = primary_slice
            .first()
            .filter(|e| e.url.starts_with("https://"))
            .and_then(|e| extract_host_port(&e.url));
        let tls12_server_unsupported = filter_diag
            .get("probes")
            .and_then(|p| p.get("tls12_server_unsupported"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let tls13_server_unsupported = filter_diag
            .get("probes")
            .and_then(|p| p.get("tls13_server_unsupported"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

        if !top_ids.is_empty() && !is_run_aborted(run_gen, &run_abort) {
            for (v_idx, (sid, sargs)) in top_ids.iter().enumerate() {
                if is_run_aborted(run_gen, &run_abort)
                    || max_duration.is_some_and(|d| started_instant.elapsed() >= d)
                {
                    break;
                }
                let v_pct = 88 + (((v_idx + 1) * 10) / top_ids.len().max(1));
                let verifying_state = json!({
                    "success": true,
                    "job_id": job_id,
                    "running": true,
                    "completed": false,
                    "aborted": false,
                    "engine": "desync",
                    "target": target_owned,
                    "url": endpoints.first().map(|e| e.url.as_str()).unwrap_or("https://www.youtube.com"),
                    "endpoints": endpoint_labels,
                    "rule_section": rule_owned,
                    "mode": mode_owned,
                    "phase": "verification",
                    "stage": 2,
                    "started_at": now,
                    "finished_at": 0,
                    "total_strategies": total,
                    "current_index": total,
                    "current_strategy": null,
                    "progress_pct": v_pct.min(98),
                    "best_strategy": best,
                    "dpi_detection": dpi_det,
                    "filter_diagnosis": filter_diag,
                    "results": results
                });
                save_state_if_gen(run_gen, &verifying_state);

                let mut ok_runs = 1u32; // Stage 1 already succeeded
                let mut ttfbs = Vec::with_capacity(3);
                if let Some(orig) = results
                    .iter()
                    .find(|r| r.get("id").and_then(Value::as_str) == Some(sid))
                    && let Some(t) = orig.get("ttfb_ms").and_then(Value::as_u64)
                {
                    ttfbs.push(t as u32);
                }

                let mut tls13_ok = false;
                let mut tls12_ok = false;
                let mut tls13_ms = 0u32;
                let mut tls12_ms = 0u32;

                let outb = parse_desync_args_to_outbound(sargs, "fuzzer-out", true);
                if let Ok(sb) = start_fuzzer_sandbox(&bin_path, outb).await {
                    for _ in 0..2 {
                        if is_run_aborted(run_gen, &run_abort) {
                            break;
                        }
                        let m =
                            probe_endpoints_with_port(sb.port, primary_slice, &dns_cache, false)
                                .await;
                        if let Some(first_m) = m.first()
                            && first_m.success
                        {
                            ok_runs += 1;
                            ttfbs.push(first_m.ttfb_ms);
                        }
                    }

                    if !is_run_aborted(run_gen, &run_abort)
                        && let Some((ref host, dst_port)) = tls_verify_target
                    {
                        let resolved_ip = dns_cache.get(&(host.clone(), dst_port)).copied();
                        let (p13, p12) = tokio::join!(
                            probe_tls_via_socks(
                                sb.port,
                                host,
                                resolved_ip,
                                dst_port,
                                host,
                                TlsProbeVersion::Tls13,
                                false,
                                2800,
                            ),
                            probe_tls_via_socks(
                                sb.port,
                                host,
                                resolved_ip,
                                dst_port,
                                host,
                                TlsProbeVersion::Tls12,
                                false,
                                2800,
                            ),
                        );
                        tls13_ok = p13.ok;
                        tls12_ok = p12.ok;
                        tls13_ms = p13.tls_ms.max(p13.tcp_ms);
                        tls12_ms = p12.tls_ms.max(p12.tcp_ms);
                    }
                    sb.shutdown().await;
                }

                let tls_support = match (tls13_ok, tls12_ok) {
                    (true, true) => "tls12+13",
                    (true, false) if tls12_server_unsupported => "tls13_only_srv",
                    (true, false) => "tls13_only",
                    (false, true) if tls13_server_unsupported => "tls12_only_srv",
                    (false, true) => "tls12_only",
                    (false, false) => "none",
                };

                let stability_pct = ((ok_runs * 100) / 3).min(100);
                let jitter_ms = if ttfbs.len() >= 2 {
                    let min_t = *ttfbs.iter().min().unwrap_or(&0);
                    let max_t = *ttfbs.iter().max().unwrap_or(&0);
                    (max_t - min_t) / 2
                } else {
                    0
                };
                let confidence = if stability_pct == 100 {
                    "high"
                } else if stability_pct >= 66 {
                    "medium"
                } else {
                    "low"
                };

                if let Some(entry) = results
                    .iter_mut()
                    .find(|r| r.get("id").and_then(Value::as_str) == Some(sid))
                    && let Some(obj) = entry.as_object_mut()
                {
                    let base_score = obj.get("score").and_then(Value::as_i64).unwrap_or(100);
                    let stab_bonus = if stability_pct == 100 {
                        80
                    } else if stability_pct >= 66 {
                        20
                    } else {
                        -80
                    };
                    let tls_bonus = match tls_support {
                        "tls12+13" | "tls13_only_srv" | "tls12_only_srv" => 40,
                        "tls13_only" => -25,
                        _ => 0,
                    };
                    obj.insert("verified".into(), json!(true));
                    obj.insert("stability_pct".into(), json!(stability_pct));
                    obj.insert("jitter_ms".into(), json!(jitter_ms));
                    obj.insert("confidence".into(), json!(confidence));
                    if tls_verify_target.is_some() {
                        obj.insert("tls13_ok".into(), json!(tls13_ok));
                        obj.insert("tls12_ok".into(), json!(tls12_ok));
                        obj.insert("tls13_ms".into(), json!(tls13_ms));
                        obj.insert("tls12_ms".into(), json!(tls12_ms));
                        obj.insert("tls_support".into(), json!(tls_support));
                    }
                    obj.insert(
                        "score".into(),
                        json!((base_score + stab_bonus + tls_bonus).max(10)),
                    );
                }
                best = rank_and_badge_results(&mut results);
            }
        }

        if !filter_diag.is_null() {
            filter_diag = refine_filter_diagnosis_from_results(&filter_diag, &results);
        }

        let aborted = is_run_aborted(run_gen, &run_abort);
        let finished_at = unix_now_secs();
        let working_count = results
            .iter()
            .filter(|r| r.get("success").and_then(Value::as_bool) == Some(true))
            .count();

        let final_state = json!({
            "success": true,
            "job_id": job_id,
            "running": false,
            "completed": !aborted,
            "aborted": aborted,
            "engine": "desync",
            "target": target_owned,
            "url": endpoints.first().map(|e| e.url.as_str()).unwrap_or("https://www.youtube.com"),
            "endpoints": endpoint_labels,
            "rule_section": rule_owned,
            "mode": mode_owned,
            "phase": "completed",
            "stage": 2,
            "started_at": now,
            "finished_at": finished_at,
            "total_strategies": total,
            "current_index": results.len(),
            "current_strategy": null,
            "progress_pct": if aborted { 99 } else { 100 },
            "best_strategy": best,
            "dpi_detection": dpi_det,
            "filter_diagnosis": filter_diag,
            "error": if aborted { Value::String("Остановлено пользователем".into()) } else { Value::Null },
            "results": results
        });
        if !save_state_if_gen(run_gen, &final_state) {
            return;
        }

        append_history_entry(json!({
            "timestamp": finished_at,
            "engine": "desync",
            "target": target_owned,
            "url": endpoints.first().map(|e| e.url.as_str()).unwrap_or("https://www.youtube.com"),
            "mode": mode_owned,
            "total_tested": results.len(),
            "working_count": working_count,
            "filter_diagnosis": filter_diag,
            "best_strategy": best
        }));
    })
    .await;

    json!({
        "success": true,
        "running": true,
        "job_id": job_id_ret,
        "engine": "desync",
        "target": target_ret,
        "total_strategies": total,
        "total_endpoints": total_endpoints_ret,
        "endpoints": endpoint_names_ret,
        "message": "Песочница подбора стратегий tachyon-core запущена"
    })
}

// ── Deep Network Path Inspector (`tachyon-core inspect`) ──────────────────────

static INSPECT_STATE: OnceLock<Mutex<Value>> = OnceLock::new();
static INSPECT_ABORT: AtomicBool = AtomicBool::new(false);
static INSPECT_ACTIVE_PID: AtomicU32 = AtomicU32::new(0);
static INSPECT_JOB_SEQ: PortableAtomicU64 = PortableAtomicU64::new(1);
static INSPECT_ACTIVE_GEN: PortableAtomicU64 = PortableAtomicU64::new(0);
static INSPECT_START_GATE: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static INSPECT_TASK_SLOT: OnceLock<tokio::sync::Mutex<FuzzerTaskSlot>> = OnceLock::new();

fn inspect_state_file() -> std::path::PathBuf {
    crate::store::runtime_state_dir().join("fuzzer-inspect-state.json")
}

fn inspect_start_gate() -> &'static tokio::sync::Mutex<()> {
    INSPECT_START_GATE.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn inspect_task_slot() -> &'static tokio::sync::Mutex<FuzzerTaskSlot> {
    INSPECT_TASK_SLOT.get_or_init(|| tokio::sync::Mutex::new(FuzzerTaskSlot::default()))
}

fn save_inspect_state(val: &Value) {
    let mtx = INSPECT_STATE.get_or_init(|| Mutex::new(Value::Null));
    if let Ok(mut g) = mtx.lock() {
        *g = val.clone();
    }
    let path = inspect_state_file();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(raw) = serde_json::to_string(val) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, raw.as_bytes()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn save_inspect_state_if_gen(run_gen: u64, val: &Value) -> bool {
    if INSPECT_ACTIVE_GEN.load(Ordering::Acquire) != run_gen {
        return false;
    }
    save_inspect_state(val);
    true
}

fn load_inspect_state() -> Value {
    let mtx = INSPECT_STATE.get_or_init(|| Mutex::new(Value::Null));
    if let Ok(g) = mtx.lock()
        && !g.is_null()
    {
        return g.clone();
    }
    let path = inspect_state_file();
    if let Ok(raw) = std::fs::read_to_string(&path)
        && let Ok(mut parsed) = serde_json::from_str::<Value>(&raw)
    {
        if parsed.get("running").and_then(Value::as_bool) == Some(true)
            && let Some(obj) = parsed.as_object_mut()
        {
            obj.insert("running".into(), json!(false));
            obj.insert("phase".into(), json!("interrupted"));
        }
        return parsed;
    }
    json!({
        "running": false,
        "phase": "idle",
        "job_id": null,
        "completed": 0,
        "total": 0,
        "progress_lines": [],
        "report": null,
        "error": null
    })
}

async fn kill_active_inspect_pid() {
    let pid = INSPECT_ACTIVE_PID.swap(0, Ordering::SeqCst);
    if pid > 1 && cfg!(target_os = "linux") {
        let mut cmd = Command::new("kill");
        cmd.args(["-9", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let _ = tokio::time::timeout(Duration::from_secs(2), cmd.status()).await;
    }
}

async fn stop_active_inspect_locked() {
    INSPECT_ABORT.store(true, Ordering::SeqCst);
    INSPECT_ACTIVE_GEN.fetch_add(1, Ordering::AcqRel);

    let (prev_abort, prev_handle) = {
        let mut slot = inspect_task_slot().lock().await;
        slot.active_gen = INSPECT_ACTIVE_GEN.load(Ordering::Acquire);
        (slot.abort_flag.take(), slot.task_handle.take())
    };
    if let Some(flag) = prev_abort {
        flag.store(true, Ordering::SeqCst);
    }

    kill_active_inspect_pid().await;

    if let Some(mut handle) = prev_handle
        && tokio::time::timeout(Duration::from_millis(300), &mut handle)
            .await
            .is_err()
    {
        handle.abort();
        let _ = handle.await;
    }
}

/// Convert a structured `tachyon_desync` JSON profile emitted by `tachyon-core inspect`
/// into the `key=value` strategy argument string accepted by `apply_desync_args_to_section_map`
/// and `fuzzer_apply`. Never applies anything automatically.
pub fn tachyon_desync_json_to_apply_args(profile: &Value) -> Option<String> {
    let obj = profile.as_object()?;
    let mode = obj
        .get("desync_mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "none")?;
    let preset = obj
        .get("desync_preset")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("custom");

    let mut parts: Vec<String> = Vec::with_capacity(12);
    if !preset.eq_ignore_ascii_case("custom") {
        parts.push(format!("preset={preset}"));
    }
    parts.push(format!("mode={mode}"));

    if let Some(fool) = obj
        .get("desync_fooling")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("fooling={fool}"));
    }
    if let Some(sp) = obj
        .get("desync_split_pos")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("split_pos={sp}"));
    }
    if let Some(ttl) = obj
        .get("desync_fake_ttl")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0 && n <= 128)
    {
        parts.push(format!("fake_ttl={ttl}"));
    }
    if let Some(sni) = obj
        .get("desync_fake_sni")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("fake_sni={sni}"));
    }
    if let Some(rep) = obj
        .get("desync_repeats")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0 && n <= 100)
    {
        parts.push(format!("repeats={rep}"));
    }
    if obj.get("desync_tlsrec_first").and_then(Value::as_bool) == Some(true) {
        parts.push("tlsrec_first=1".to_string());
    }
    if obj.get("desync_host_fake").and_then(Value::as_bool) == Some(true) {
        parts.push("host_fake=1".to_string());
    }
    if let Some(ovl) = obj
        .get("desync_seqovl")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0 && n <= 1400)
    {
        parts.push(format!("seqovl={ovl}"));
    }
    if let Some(ws) = obj
        .get("desync_wsize")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0)
    {
        parts.push(format!("wsize={ws}"));
    }
    if let Some(wsc) = obj
        .get("desync_wscale")
        .and_then(Value::as_u64)
        .filter(|&n| n <= 14)
    {
        parts.push(format!("wscale={wsc}"));
    }
    if obj.get("desync_ipfrag").and_then(Value::as_bool) == Some(true) {
        parts.push("ipfrag=1".to_string());
    }
    if let Some(fp) = obj
        .get("desync_fake_payload")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("fake_payload={fp}"));
    }
    Some(parts.join(" "))
}

pub fn enrich_inspect_report_with_apply_args(report: &mut Value) {
    if let Some(rec) = report
        .get_mut("recommendation")
        .and_then(Value::as_object_mut)
    {
        let primary_args = rec
            .get("tachyon_desync")
            .and_then(tachyon_desync_json_to_apply_args);
        let secondary_args = rec
            .get("secondary_tachyon_desync")
            .and_then(tachyon_desync_json_to_apply_args);
        rec.insert(
            "primary_apply_args".into(),
            primary_args.map_or(Value::Null, Value::String),
        );
        rec.insert(
            "secondary_apply_args".into(),
            secondary_args.map_or(Value::Null, Value::String),
        );
    }
    if let Some(items) = report.get_mut("failures").and_then(Value::as_array_mut) {
        for item in items {
            if let Some(obj) = item.as_object_mut() {
                let args = obj
                    .get("tachyon_desync")
                    .and_then(tachyon_desync_json_to_apply_args);
                obj.insert("apply_args".into(), args.map_or(Value::Null, Value::String));
            }
        }
    }
}

fn sanitize_inspect_host_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let authority = without_scheme.split('/').next().unwrap_or("").trim();
    let host_only = if authority.starts_with('[') {
        authority
            .strip_prefix('[')
            .and_then(|s| s.split(']').next())
            .unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let host = host_only
        .trim_start_matches("*.")
        .trim_start_matches('.')
        .trim()
        .to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 || host.starts_with('-') {
        return None;
    }
    let valid_chars = host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'));
    if !valid_chars || (!host.contains('.') && !host.contains(':')) {
        return None;
    }
    Some(host)
}

pub fn parse_inspect_progress_line(line: &str) -> Option<(usize, usize)> {
    let rest = line.trim().strip_prefix('[')?;
    let (head, _) = rest.split_once(']')?;
    let (done_s, total_s) = head.split_once('/')?;
    let done = done_s.trim().parse::<usize>().ok()?;
    let total = total_s.trim().parse::<usize>().ok()?;
    (total > 0).then_some((done, total))
}

fn resolve_community_ruleset_path(rulesets_dir: &Path, name: &str) -> Option<String> {
    let candidate = rulesets_dir.join(format!("community-{name}.trs"));
    if candidate.is_file() {
        return Some(candidate.to_string_lossy().into_owned());
    }
    None
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn build_inspect_audit_cli_args(
    target: &str,
    custom_targets: &str,
    brute: bool,
    verify_kb: u32,
    probe_protocols: bool,
    rulesets_dir: &Path,
) -> Result<Vec<String>, String> {
    build_inspect_audit_cli_args_with_mark(
        target,
        custom_targets,
        brute,
        verify_kb,
        probe_protocols,
        rulesets_dir,
        SANDBOX_ROUTING_MARK,
    )
}

pub fn build_inspect_audit_cli_args_with_mark(
    target: &str,
    custom_targets: &str,
    brute: bool,
    verify_kb: u32,
    probe_protocols: bool,
    rulesets_dir: &Path,
    routing_mark: u32,
) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = vec![
        "audit".to_string(),
        "--routing-mark".to_string(),
        format!("0x{routing_mark:x}"),
        "--format".to_string(),
        "json".to_string(),
        "--show-ok".to_string(),
        "--confirm-runs".to_string(),
        "2".to_string(),
        "--concurrency".to_string(),
        "4".to_string(),
        "--verify-kb".to_string(),
        verify_kb.clamp(33, 256).to_string(),
    ];

    if brute {
        args.push("--brute".to_string());
        args.push("--max-attempts".to_string());
        args.push("22".to_string());
    } else {
        args.push("--max-attempts".to_string());
        args.push("14".to_string());
    }

    if probe_protocols {
        args.push("--probe-protocols".to_string());
    } else {
        args.push("--no-proto-probe".to_string());
    }

    let target_key = target.trim().to_ascii_lowercase();
    let custom_hosts: Vec<String> = custom_targets
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
        .filter_map(sanitize_inspect_host_token)
        .take(32)
        .collect();

    if !custom_hosts.is_empty() && (target_key.is_empty() || target_key == "custom") {
        args.extend(custom_hosts);
        return Ok(args);
    }

    if let Some(file_name) = target.trim().strip_prefix("trs:") {
        let base = file_name.trim();
        let safe_name = !base.is_empty()
            && !base.contains("..")
            && !base.contains('/')
            && !base.contains('\\')
            && base
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
            && (base.ends_with(".trs") || base.ends_with(".srs"));
        if !safe_name {
            return Err("Некорректное имя файла ruleset для инспектора".to_string());
        }
        let full = rulesets_dir.join(base);
        if !full.is_file() {
            return Err(format!("Файл ruleset не найден: {}", full.display()));
        }
        if base.ends_with(".srs") {
            args.push("--srs".to_string());
        } else {
            args.push("--trs".to_string());
        }
        args.push(full.to_string_lossy().into_owned());
        args.push("--limit".to_string());
        args.push("12".to_string());
        return Ok(args);
    }

    let add_ruleset_or_domains =
        |args: &mut Vec<String>, rs_name: &str, limit: &str, fallback: &[&str]| {
            if let Some(p) = resolve_community_ruleset_path(rulesets_dir, rs_name) {
                args.push("--trs".to_string());
                args.push(p);
                args.push("--limit".to_string());
                args.push(limit.to_string());
            } else {
                for h in fallback {
                    args.push((*h).to_string());
                }
            }
        };

    match target_key.as_str() {
        "" | "youtube_suite" | "youtube" | "youtube_web" => {
            add_ruleset_or_domains(
                &mut args,
                "youtube",
                "10",
                &[
                    "youtube.com",
                    "youtu.be",
                    "googlevideo.com",
                    "youtubei.googleapis.com",
                ],
            );
        }
        "discord_suite" | "discord" => {
            add_ruleset_or_domains(
                &mut args,
                "discord",
                "16",
                &[
                    "discord.com",
                    "discord.gg",
                    "gateway.discord.gg",
                    "cdn.discordapp.com",
                    "discord.media",
                    "discordapp.com",
                ],
            );
        }
        "cloudfront" => {
            for h in [
                "aws.amazon.com",
                "soundcloud.com",
                "d1.awsstatic.com",
                "download.docker.com",
                "d1wqtxts1xzle7.cloudfront.net",
                "canva.com",
            ] {
                args.push(h.to_string());
            }
        }
        "cloudflare" => {
            for h in [
                "discord.com",
                "cloudflare.com",
                "patreon.com",
                "quora.com",
                "www.epicgames.com",
            ] {
                args.push(h.to_string());
            }
        }
        "meta" | "instagram" => {
            add_ruleset_or_domains(
                &mut args,
                "meta",
                "10",
                &["instagram.com", "facebook.com", "fbcdn.net"],
            );
        }
        "telegram" => {
            add_ruleset_or_domains(
                &mut args,
                "telegram",
                "10",
                &["web.telegram.org", "telegram.org", "t.me"],
            );
        }
        "twitter" | "x" => {
            add_ruleset_or_domains(
                &mut args,
                "twitter",
                "10",
                &["x.com", "twitter.com", "twimg.com"],
            );
        }
        "twitch" => {
            add_ruleset_or_domains(
                &mut args,
                "twitch",
                "10",
                &["twitch.tv", "static-cdn.jtvnw.net"],
            );
        }
        "roblox" => {
            add_ruleset_or_domains(&mut args, "roblox", "10", &["roblox.com", "www.roblox.com"]);
        }
        "ai_all" | "ai" => {
            add_ruleset_or_domains(
                &mut args,
                "ai_all",
                "12",
                &[
                    "chatgpt.com",
                    "api.openai.com",
                    "claude.ai",
                    "gemini.google.com",
                ],
            );
        }
        _ => {
            if !custom_hosts.is_empty() {
                args.extend(custom_hosts);
            } else if let Some(single) = sanitize_inspect_host_token(target) {
                args.push(single);
            } else {
                return Err("Укажите корректный пресет цели или список доменов".to_string());
            }
        }
    }

    Ok(args)
}

async fn resolve_inspect_invocation(
    bin_path: &str,
) -> Result<(String, Vec<String>, &'static str), String> {
    if !bin_path.trim().is_empty() && Path::new(bin_path).exists() {
        let mut cmd = Command::new(bin_path);
        cmd.args(["version", "--json"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(3), cmd.output()).await
            && out.status.success()
            && let Ok(parsed) = serde_json::from_slice::<Value>(&out.stdout)
            && parsed.get("inspect").and_then(Value::as_bool) == Some(true)
        {
            return Ok((
                bin_path.to_string(),
                vec!["inspect".to_string()],
                "embedded",
            ));
        }
    }

    for standalone in [
        "/usr/bin/tachyon-inspect",
        "/opt/bin/tachyon-inspect",
        "/tmp/tachyon-inspect",
    ] {
        if Path::new(standalone).is_file() {
            return Ok((standalone.to_string(), Vec::new(), "standalone"));
        }
    }

    Err(
        "Встроенный модуль inspect отсутствует в текущей сборке tachyon-core (нужна full-сборка с фичей inspect или standalone-бинарник /tmp/tachyon-inspect)"
            .to_string(),
    )
}

pub fn get_inspect_status() -> Value {
    load_inspect_state()
}

pub async fn stop_inspect() -> Value {
    let _gate = inspect_start_gate().lock().await;
    stop_active_inspect_locked().await;
    let mut cur = load_inspect_state();
    if let Some(obj) = cur.as_object_mut() {
        obj.insert("running".into(), json!(false));
        obj.insert("aborted".into(), json!(true));
        obj.insert("phase".into(), json!("aborted"));
        obj.insert("finished_at".into(), json!(unix_now_secs()));
    }
    save_inspect_state(&cur);
    json!({
        "success": true,
        "running": false,
        "aborted": true,
        "message": "Анализ инспектора остановлен"
    })
}

pub async fn start_inspect_audit(
    bin_path: String,
    target: &str,
    custom_targets: &str,
    brute: bool,
    verify_kb: u32,
    probe_protocols: bool,
    proxy_mode: &str,
) -> Value {
    let _gate = inspect_start_gate().lock().await;

    let (exec_bin, prefix_args, backend_kind) = match resolve_inspect_invocation(&bin_path).await {
        Ok(v) => v,
        Err(err) => {
            return json!({
                "success": false,
                "running": false,
                "error": err
            });
        }
    };

    let rulesets_dir = Path::new("/etc/tachyon/rulesets");
    let routing_mark = inspect_routing_mark_for_proxy_mode(proxy_mode);
    let audit_args = match build_inspect_audit_cli_args_with_mark(
        target,
        custom_targets,
        brute,
        verify_kb,
        probe_protocols,
        rulesets_dir,
        routing_mark,
    ) {
        Ok(v) => v,
        Err(err) => {
            return json!({
                "success": false,
                "running": false,
                "error": err
            });
        }
    };

    stop_active_inspect_locked().await;

    let run_gen = INSPECT_ACTIVE_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    let run_abort = Arc::new(AtomicBool::new(false));
    INSPECT_ABORT.store(false, Ordering::SeqCst);

    let job_id = format!(
        "inspect-{}-{}",
        unix_now_secs(),
        INSPECT_JOB_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let started_at = unix_now_secs();
    let target_owned = if target.trim().is_empty() {
        "custom".to_string()
    } else {
        target.trim().to_string()
    };
    let custom_owned = custom_targets.trim().to_string();

    let init_state = json!({
        "success": true,
        "running": true,
        "aborted": false,
        "phase": "probing",
        "job_id": job_id,
        "backend": backend_kind,
        "target": target_owned,
        "custom_targets": custom_owned,
        "brute": brute,
        "verify_kb": verify_kb.clamp(33, 256),
        "probe_protocols": probe_protocols,
        "started_at": started_at,
        "finished_at": null,
        "completed": 0,
        "total": 0,
        "current_line": "Запуск сетевого анализатора...",
        "progress_lines": [],
        "report": null,
        "error": null
    });
    save_inspect_state(&init_state);

    let job_id_ret = job_id.clone();
    let target_ret = target_owned.clone();
    let worker_abort = Arc::clone(&run_abort);

    let handle = tokio::spawn(async move {
        use tokio::io::AsyncBufReadExt as _;

        let mut cmd = Command::new(&exec_bin);
        cmd.args(&prefix_args)
            .args(&audit_args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let mut st = init_state;
                if let Some(o) = st.as_object_mut() {
                    o.insert("running".into(), json!(false));
                    o.insert("phase".into(), json!("error"));
                    o.insert("finished_at".into(), json!(unix_now_secs()));
                    o.insert(
                        "error".into(),
                        json!(format!("Не удалось запустить inspect: {err}")),
                    );
                }
                let _ = save_inspect_state_if_gen(run_gen, &st);
                return;
            }
        };

        if let Some(pid) = child.id() {
            INSPECT_ACTIVE_PID.store(pid, Ordering::SeqCst);
        }

        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();

        let stdout_task = tokio::spawn(async move {
            use tokio::io::AsyncReadExt as _;
            let mut buf = Vec::new();
            if let Some(out) = stdout_pipe {
                let mut limited = out.take(2 * 1024 * 1024);
                let _ = limited.read_to_end(&mut buf).await;
                let mut rest = limited.into_inner();
                let _ = tokio::io::copy(&mut rest, &mut tokio::io::sink()).await;
            }
            buf
        });

        let mut state = init_state;
        let mut progress_lines: Vec<String> = Vec::new();
        let timeout_secs: u64 = if brute { 360 } else { 180 };

        let run_res = tokio::time::timeout(Duration::from_secs(timeout_secs), async {
            if let Some(err_pipe) = stderr_pipe {
                let mut reader = tokio::io::BufReader::new(err_pipe).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if worker_abort.load(Ordering::Acquire)
                        || INSPECT_ABORT.load(Ordering::Acquire)
                        || INSPECT_ACTIVE_GEN.load(Ordering::Acquire) != run_gen
                    {
                        let _ = child.kill().await;
                        break;
                    }
                    let trimmed = line.trim().to_string();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Some((done, total)) = parse_inspect_progress_line(&trimmed)
                        && let Some(o) = state.as_object_mut()
                    {
                        o.insert("completed".into(), json!(done));
                        o.insert("total".into(), json!(total));
                    }
                    progress_lines.push(trimmed.clone());
                    if progress_lines.len() > 40 {
                        progress_lines.remove(0);
                    }
                    if let Some(o) = state.as_object_mut() {
                        o.insert("current_line".into(), json!(trimmed));
                        o.insert("progress_lines".into(), json!(progress_lines));
                    }
                    if !save_inspect_state_if_gen(run_gen, &state) {
                        let _ = child.kill().await;
                        break;
                    }
                }
            }
            child.wait().await
        })
        .await;

        let timed_out = run_res.is_err();
        let exit_status = match run_res {
            Ok(status) => status,
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "inspect timeout",
                ))
            }
        };
        INSPECT_ACTIVE_PID.store(0, Ordering::SeqCst);
        if timed_out {
            stdout_task.abort();
        }
        let stdout_bytes = if timed_out {
            Vec::new()
        } else {
            stdout_task.await.unwrap_or_default()
        };

        if worker_abort.load(Ordering::Acquire)
            || INSPECT_ABORT.load(Ordering::Acquire)
            || INSPECT_ACTIVE_GEN.load(Ordering::Acquire) != run_gen
        {
            return;
        }

        let stdout_str = String::from_utf8_lossy(&stdout_bytes).trim().to_string();
        let exit_ok = !timed_out && exit_status.as_ref().is_ok_and(|s| s.success());
        let parsed_report = if timed_out {
            None
        } else {
            serde_json::from_str::<Value>(&stdout_str)
                .ok()
                .map(|mut v| {
                    enrich_inspect_report_with_apply_args(&mut v);
                    v
                })
        };

        if let Some(o) = state.as_object_mut() {
            o.insert("running".into(), json!(false));
            o.insert("finished_at".into(), json!(unix_now_secs()));
            if let Some(rep) = parsed_report {
                if let Some(tot) = rep
                    .pointer("/summary/total_targets")
                    .and_then(Value::as_u64)
                {
                    o.insert("completed".into(), json!(tot));
                    o.insert("total".into(), json!(tot));
                }
                o.insert("phase".into(), json!("completed"));
                o.insert("report".into(), rep);
                o.insert("error".into(), Value::Null);
            } else {
                let err_msg = if timed_out {
                    format!("Превышено время ожидания анализа ({timeout_secs} с)")
                } else if !exit_ok {
                    let last_line = progress_lines.last().cloned().unwrap_or_default();
                    if last_line.is_empty() {
                        let code = exit_status
                            .ok()
                            .and_then(|s| s.code())
                            .map_or_else(|| "signal".to_string(), |c| c.to_string());
                        format!("inspect завершился с ошибкой ({code})")
                    } else {
                        last_line
                    }
                } else {
                    "Не удалось разобрать JSON-отчёт инспектора".to_string()
                };
                o.insert("phase".into(), json!("error"));
                o.insert("error".into(), json!(err_msg));
            }
        }
        let _ = save_inspect_state_if_gen(run_gen, &state);

        if INSPECT_ACTIVE_GEN.load(Ordering::Acquire) == run_gen
            && let Ok(mut slot) = inspect_task_slot().try_lock()
            && slot.active_gen == run_gen
        {
            slot.abort_flag = None;
            slot.task_handle = None;
        }
    });

    {
        let mut slot = inspect_task_slot().lock().await;
        slot.active_gen = run_gen;
        slot.abort_flag = Some(run_abort);
        slot.task_handle = Some(handle);
    }

    json!({
        "success": true,
        "running": true,
        "job_id": job_id_ret,
        "backend": backend_kind,
        "target": target_ret,
        "message": "Глубокий анализ инспектора запущен"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_temp_bin(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("tachyon_test_{name}_{}", std::process::id()));
        let _ = std::fs::write(&p, b"#!/bin/sh\nexit 0\n");
        p
    }

    #[test]
    fn parses_desync_args_to_tachyon_core_outbound() {
        let out = parse_desync_args_to_outbound(
            "mode=hostfakesplit split_pos=sni,endhost-1 fooling=md5_badack fake_ttl=96 fake_sni=rzd.ru sni_pool=www.google.com,ozon.ru fake_payload=tls fake_tls=max wscale=4 seqovl=4 repeats=2 auto_tune=true udp_fake=true udp_repeats=6",
            "desync-test",
            true,
        );
        assert_eq!(out["type"], "desync");
        assert_eq!(out["tag"], "desync-test");
        assert_eq!(out["mode"], "hostfakesplit");
        assert_eq!(out["host_fake"], true);
        assert_eq!(out["split_pos"], json!(["sni", "endhost-1"]));
        assert_eq!(out["fooling"], "md5_badack");
        assert_eq!(out["fake_ttl"], 96);
        assert_eq!(out["fake_sni"], "rzd.ru");
        assert_eq!(out["sni_pool"], json!(["www.google.com", "ozon.ru"]));
        assert_eq!(out["fake_payload"], "tls");
        assert_eq!(out["fake_tls"], "max");
        assert_eq!(out["wscale"], 4);
        assert_eq!(out["seqovl"], 4);
        assert_eq!(out["repeats"], 2);
        assert_eq!(out["auto_tune"], true);
        assert_eq!(out["udp_fake"], true);
        assert_eq!(out["udp_repeats"], 6);
        assert_eq!(out["routing_mark"], SANDBOX_ROUTING_MARK);
    }

    #[test]
    fn applies_desync_args_to_uci_section_map() {
        let mut sec = Map::new();
        apply_desync_args_to_section_map(
            &mut sec,
            "mode=hostfakesplit split_pos=midsld fooling=autottl fake_ttl=90 fake_sni=ozon.ru sni_pool=ya.ru,rzd.ru fake_payload=http fake_tls=google scale=6 repeats=3 auto_tune=1",
        );
        assert_eq!(sec["desync_preset"], "custom");
        assert_eq!(sec["desync_mode"], "hostfakesplit");
        assert_eq!(sec["desync_host_fake"], "1");
        assert_eq!(sec["desync_split_pos"], "midsld");
        assert_eq!(sec["desync_fooling"], "autottl");
        assert_eq!(sec["desync_fake_ttl"], "90");
        assert_eq!(sec["desync_fake_sni"], "ozon.ru");
        assert_eq!(sec["desync_sni_pool"], "ya.ru,rzd.ru");
        assert_eq!(sec["desync_fake_payload"], "http");
        assert_eq!(sec["desync_fake_tls"], "google");
        assert_eq!(sec["desync_wscale"], "6");
        assert_eq!(sec["desync_repeats"], "3");
        assert_eq!(sec["desync_auto_tune"], "1");
    }

    #[test]
    fn normalizes_and_validates_custom_multi_domain_targets() {
        assert_eq!(
            normalize_target_url("youtube.com"),
            Some("https://youtube.com".to_string())
        );
        assert_eq!(
            normalize_target_url("example.org:8443/probe"),
            Some("https://example.org:8443/probe".to_string())
        );
        assert_eq!(
            normalize_target_url("udp://stun.l.google.com:19302"),
            Some("udp://stun.l.google.com:19302".to_string())
        );
        assert_eq!(normalize_target_url("evil.com;id"), None);

        let list = validate_custom_targets_input(
            "youtube.com, discord.com\nexample.org:8443/path; youtube.com udp://stun.l.google.com:19302",
        )
        .expect("valid custom list");
        assert_eq!(
            list,
            vec![
                "https://youtube.com",
                "https://discord.com",
                "https://example.org:8443/path",
                "udp://stun.l.google.com:19302",
            ]
        );
        assert!(validate_custom_targets_input("youtube.com\nevil.com;id").is_err());

        let many = (1..=8)
            .map(|i| format!("host{i}.example.com"))
            .collect::<Vec<_>>()
            .join("\n");
        let resolved = resolve_suite_endpoints("custom", &many);
        assert_eq!(resolved.len(), 8);
        assert_eq!(resolved[0].target_name, "host1.example.com");
    }

    #[tokio::test]
    async fn rejects_all_and_uninstalled_engines_and_caps_state() {
        let bin = create_temp_bin("fuzzer_bin");
        let bin_str = bin.to_string_lossy().to_string();

        let bad_all = get_strategies_catalog("presets", "all", &bin_str);
        assert_eq!(bad_all["success"], false);

        let bad_z2 = get_strategies_catalog("presets", "zapret2", &bin_str);
        assert_eq!(bad_z2["success"], false);

        let missing_bin = get_strategies_catalog("presets", "desync", "/nonexistent/tachyon-core");
        assert_eq!(missing_bin["success"], false);
        assert_eq!(missing_bin["available_engines"]["desync"], false);

        let ok_ds = get_strategies_catalog("presets", "desync", &bin_str);
        assert_eq!(ok_ds["success"], true);
        assert_eq!(ok_ds["available_engines"]["desync"], true);
        assert!(!ok_ds["desync"].as_array().unwrap().is_empty());

        let start_all = start_benchmark(
            bin_str.clone(),
            "all",
            "youtube_suite",
            "",
            "",
            "",
            "presets",
            60,
        )
        .await;
        assert_eq!(start_all["success"], false);

        let start_global_target = start_benchmark(
            bin_str.clone(),
            "desync",
            "global",
            "",
            "",
            "",
            "presets",
            60,
        )
        .await;
        assert_eq!(start_global_target["success"], false);

        let start_default_sec = start_benchmark(
            bin_str,
            "desync",
            "youtube_suite",
            "",
            "default",
            "",
            "presets",
            60,
        )
        .await;
        assert_eq!(start_default_sec["success"], false);

        let huge_results: Vec<Value> = (0..120)
            .map(|i| {
                json!({
                    "id": format!("s_{i}"),
                    "name": format!("Strategy #{i} {}", "x".repeat(200)),
                    "args": "mode=fake_split split_pos=sni",
                    "success": false,
                    "sub_probes": [
                        { "target_name": "youtube.com", "url": "https://youtube.com", "success": false, "error": "timeout ".repeat(20) },
                        { "target_name": "discord.com", "url": "https://discord.com", "success": true, "ttfb_ms": 42, "http_code": 200 }
                    ]
                })
            })
            .collect();
        let capped = cap_state_json_under_limit(
            &json!({ "success": true, "results": huge_results }),
            MAX_FUZZER_STATE_BYTES,
        );
        let serialized = serde_json::to_string(&capped).unwrap();
        assert!(serialized.len() <= MAX_FUZZER_STATE_BYTES);

        let _ = std::fs::remove_file(bin);
    }

    #[test]
    fn filters_pure_udp_strategies_for_tcp_targets() {
        let tcp_spec = StrategySpec {
            id: "t1".into(),
            name: "TCP".into(),
            args: "mode=fake_split split_pos=sni udp_fake=true".into(),
            description: String::new(),
            source: "test".into(),
        };
        let udp_only = StrategySpec {
            id: "u1".into(),
            name: "UDP only".into(),
            args: "udp_fake=true udp_repeats=6 udp_fake_ttl=6".into(),
            description: String::new(),
            source: "test".into(),
        };
        let tcp_out = filter_strategies_for_target(
            vec![tcp_spec.clone(), udp_only.clone()],
            "youtube_suite",
            "",
        );
        assert_eq!(tcp_out.len(), 1);
        assert_eq!(tcp_out[0].id, "t1");

        let udp_out = filter_strategies_for_target(
            vec![tcp_spec, udp_only],
            "custom",
            "udp://stun.l.google.com:19302",
        );
        assert_eq!(udp_out.len(), 2);
    }

    #[test]
    fn test_streaming_curl_args_and_timeouts() {
        let ep_stream = ProbeEndpoint {
            url: "https://rr1.googlevideo.com/videoplayback".to_string(),
            target_name: "GoogleVideo Stream CDN".to_string(),
            probe_kind: "streaming".to_string(),
            allow_api_status: true,
            optional: false,
        };
        let ep_web = ProbeEndpoint {
            url: "https://www.youtube.com".to_string(),
            target_name: "www.youtube.com".to_string(),
            probe_kind: "tls_http".to_string(),
            allow_api_status: false,
            optional: false,
        };

        assert_eq!(curl_timeouts_for_endpoint(&ep_stream, 4), (3, 6));
        assert_eq!(curl_timeouts_for_endpoint(&ep_web, 4), (3, 4));
        assert_eq!(curl_timeouts_for_endpoint(&ep_web, 2), (3, 5));

        let args_stream = build_curl_args(&ep_stream, "socks5://127.0.0.1:11090", None, 3, 6);
        let r_idx_s = args_stream.iter().position(|a| a == "-r").expect("-r flag");
        assert_eq!(args_stream[r_idx_s + 1], "0-262143");
        let mto_idx_s = args_stream
            .iter()
            .position(|a| a == "--max-time")
            .expect("--max-time flag");
        assert_eq!(args_stream[mto_idx_s + 1], "6");

        let args_web = build_curl_args(&ep_web, "socks5://127.0.0.1:11090", None, 3, 4);
        let r_idx_w = args_web.iter().position(|a| a == "-r").expect("-r flag");
        assert_eq!(args_web[r_idx_w + 1], "0-65535");

        let custom_resolved =
            resolve_suite_endpoints("custom", "https://rr1.googlevideo.com/videoplayback");
        assert_eq!(custom_resolved.len(), 1);
        assert_eq!(custom_resolved[0].probe_kind, "streaming");
    }

    #[test]
    fn test_streaming_midstream_stalls_and_bw_shaping() {
        let ep_stream = ProbeEndpoint {
            url: "https://rr1.googlevideo.com/videoplayback".to_string(),
            target_name: "GoogleVideo Stream CDN".to_string(),
            probe_kind: "streaming".to_string(),
            allow_api_status: true,
            optional: false,
        };
        let ep_web = ProbeEndpoint {
            url: "https://www.youtube.com".to_string(),
            target_name: "www.youtube.com".to_string(),
            probe_kind: "tls_http".to_string(),
            allow_api_status: false,
            optional: false,
        };

        // 16 KiB stall keeps throttled_16k
        let stall_16k = classify_curl_output(&ep_stream, 28, "206|0.02|0.08|0.10|2.50|6500|16384");
        assert!(!stall_16k.success);
        assert!(!stall_16k.data_verified);
        assert_eq!(stall_16k.dpi_verdict, "throttled_16k");

        // 64 KiB / 96 KiB mid-stream timeout or RST fails as throttled_stream
        let stall_64k = classify_curl_output(&ep_stream, 28, "206|0.02|0.09|0.12|6.00|10900|65536");
        assert!(!stall_64k.success);
        assert!(!stall_64k.data_verified);
        assert_eq!(stall_64k.dpi_verdict, "throttled_stream");

        let stall_96k_rst =
            classify_curl_output(&ep_stream, 56, "200|0.02|0.08|0.11|2.10|46800|98304");
        assert!(!stall_96k_rst.success);
        assert!(!stall_96k_rst.data_verified);
        assert_eq!(stall_96k_rst.dpi_verdict, "throttled_stream");

        // Exit 18 below 128 KiB on streaming fails as throttled_stream
        let abort_110k =
            classify_curl_output(&ep_stream, 18, "206|0.02|0.08|0.11|1.20|91000|110000");
        assert!(!abort_110k.success);
        assert!(!abort_110k.data_verified);
        assert_eq!(abort_110k.dpi_verdict, "throttled_stream");

        // Bandwidth shaping: <40 KB/s, <200 KB downloaded, TTFB > 2500ms
        let bw_shaped =
            classify_curl_output(&ep_stream, 0, "206|0.02|0.09|2.850|5.200|15360|80000");
        assert!(!bw_shaped.success);
        assert!(!bw_shaped.data_verified);
        assert_eq!(bw_shaped.dpi_verdict, "throttled_stream");

        // Sustained 256 KiB download passes as verified_256k
        let full_256k =
            classify_curl_output(&ep_stream, 0, "206|0.02|0.09|0.16|0.48|546000|262144");
        assert!(full_256k.success);
        assert!(full_256k.data_verified);
        assert_eq!(full_256k.dpi_verdict, "verified_256k");

        // Non-streaming partial transfer above 16 KiB preserves compatibility
        let web_partial = classify_curl_output(&ep_web, 18, "200|0.02|0.08|0.12|0.30|109000|32768");
        assert!(web_partial.success);
        assert!(web_partial.data_verified);
        assert_eq!(web_partial.dpi_verdict, "verified_32k");
    }

    #[test]
    fn test_unauth_404_vs_206_streaming_scoring() {
        let ep_stream = ProbeEndpoint {
            url: "https://rr1.googlevideo.com/videoplayback".to_string(),
            target_name: "GoogleVideo Stream CDN".to_string(),
            probe_kind: "streaming".to_string(),
            allow_api_status: true,
            optional: false,
        };

        let m_404 = classify_curl_output(&ep_stream, 0, "404|0.02|0.06|0.07|0.07|0|0");
        assert!(m_404.success);
        assert!(!m_404.data_verified);
        assert_eq!(m_404.dpi_verdict, "ok");

        let m_32k = classify_curl_output(&ep_stream, 0, "206|0.02|0.08|0.10|0.35|187000|65536");
        assert!(m_32k.success);
        assert!(m_32k.data_verified);
        assert_eq!(m_32k.dpi_verdict, "verified_32k");

        let m_256k = classify_curl_output(&ep_stream, 0, "206|0.02|0.09|0.18|0.45|614400|262144");
        assert!(m_256k.success);
        assert!(m_256k.data_verified);
        assert_eq!(m_256k.dpi_verdict, "verified_256k");

        let (ok_404, _, _, _, _, _, dv_404, v_404, score_404, _) =
            score_strategy_metrics(std::slice::from_ref(&m_404), 1);
        let (ok_32k, _, _, _, _, _, dv_32k, v_32k, score_32k, _) =
            score_strategy_metrics(std::slice::from_ref(&m_32k), 1);
        let (ok_256k, _, _, _, _, _, dv_256k, v_256k, score_256k, _) =
            score_strategy_metrics(std::slice::from_ref(&m_256k), 1);

        assert!(ok_404 && !dv_404 && v_404 == "ok");
        assert!(ok_32k && dv_32k && v_32k == "verified_32k");
        assert!(ok_256k && dv_256k && v_256k == "verified_256k");
        assert!(
            score_256k > score_32k && score_32k > score_404,
            "expected verified_256k ({score_256k}) > verified_32k ({score_32k}) > 0-byte 404 ({score_404})"
        );

        let stalled = classify_curl_output(&ep_stream, 28, "206|0.02|0.08|0.12|6.00|12000|65536");
        let (ok_stall, _, _, _, _, _, dv_stall, v_stall, _, _) =
            score_strategy_metrics(&[stalled], 1);
        assert!(!ok_stall && !dv_stall && v_stall == "throttled_stream");
    }

    #[test]
    fn test_is_usable_wan_ip_and_isp_nameservers() {
        let usable = [
            "79.133.77.44",
            "142.251.142.238",
            "85.21.192.3",
            "100.63.255.254",
            "198.20.0.1",
            "2a00:1450:4010::200e",
            "::ffff:142.251.142.238",
        ];
        for s in usable {
            let ip: IpAddr = s.parse().unwrap();
            assert!(is_usable_wan_ip(ip), "expected usable WAN IP: {s}");
        }

        let rejected = [
            "127.0.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "100.127.255.254",
            "198.18.0.1",
            "198.19.255.254",
            "::1",
            "::",
            "ff02::1",
            "fe80::1",
            "fc00::1",
            "fc00:abcd::42",
            "fd12:3456::1",
            "::ffff:127.0.0.1",
            "::ffff:198.18.0.1",
            "::ffff:10.0.0.1",
        ];
        for s in rejected {
            let ip: IpAddr = s.parse().unwrap();
            assert!(!is_usable_wan_ip(ip), "expected rejected non-WAN IP: {s}");
        }

        let resolv = "\
# comment
nameserver 127.0.0.1
nameserver 192.168.1.1
nameserver 100.64.0.2
nameserver 198.18.0.5
nameserver 85.21.192.3 # primary ISP
nameserver 85.21.192.3
nameserver fc00::1
nameserver 213.180.193.3
";
        assert_eq!(
            parse_isp_nameservers(resolv),
            vec![
                "85.21.192.3".parse::<IpAddr>().unwrap(),
                "213.180.193.3".parse::<IpAddr>().unwrap(),
            ]
        );
    }

    #[test]
    fn test_youtube_suite_includes_streaming_googlevideo_endpoint() {
        for suite in ["youtube_suite", "youtube"] {
            let eps = resolve_suite_endpoints(suite, "");
            assert_eq!(eps.len(), 4, "suite {suite} should have 4 endpoints");
            let gv = eps
                .iter()
                .find(|ep| ep.target_name == "googlevideo.com")
                .expect("googlevideo.com endpoint present");
            assert_eq!(gv.url, "https://googlevideo.com/videoplayback");
            assert_eq!(gv.probe_kind, "streaming");
            assert!(gv.allow_api_status);
            let q = eps
                .iter()
                .find(|ep| ep.probe_kind == "udp_quic")
                .expect("youtube suite includes UDP QUIC probe");
            assert_eq!(q.url, "quic://www.youtube.com:443");
        }
    }

    #[test]
    fn test_quic_probe_datagram_and_reply_validation() {
        let dg = build_quic_probe_datagram();
        assert_eq!(dg.len(), 1200);
        assert_ne!(dg[0] & 0x80, 0);
        assert_eq!(&dg[1..5], &[0x0a, 0x0a, 0x0a, 0x0a]);
        assert_eq!(dg[5], 8);
        assert_eq!(dg[14], 8);

        assert_eq!(
            extract_host_port("quic://www.youtube.com:443"),
            Some(("www.youtube.com".to_string(), 443))
        );
        assert_eq!(
            extract_host_port("quic://cloudflare-quic.com"),
            Some(("cloudflare-quic.com".to_string(), 443))
        );

        let mut reply_pkt = vec![0u8; 10 + 11];
        reply_pkt[3] = 0x01; // IPv4 ATYP
        reply_pkt[10] = 0x80; // QUIC Long Header (Version Negotiation)
        assert!(is_valid_quic_probe_reply(&reply_pkt));

        let mut short_pkt = vec![0u8; 10 + 5];
        short_pkt[3] = 0x01;
        short_pkt[10] = 0x80;
        assert!(!is_valid_quic_probe_reply(&short_pkt));
    }

    #[test]
    fn test_quic_http3_target_uses_udp_quic_probe() {
        let eps = resolve_suite_endpoints("quic_http3", "");
        assert!(
            eps.iter()
                .any(|e| e.url == "quic://www.youtube.com:443" && e.probe_kind == "udp_quic")
        );
        assert!(
            eps.iter()
                .any(|e| e.url == "quic://cloudflare-quic.com:443" && e.probe_kind == "udp_quic")
        );
    }

    #[test]
    fn test_dns_a_parser_and_wan_probe_list() {
        let query = build_dns_a_query("googlevideo.com", 0x1a2b).expect("valid query");
        assert!(query.len() > 16);
        assert_eq!(&query[0..2], &[0x1a, 0x2b]);
        assert!(build_dns_a_query("", 1).is_none());

        // Header: txid=0x1a2b, QR=1 NOERROR, qd=1, an=2 (FakeIP first, usable WAN second)
        let mut pkt = vec![
            0x1a, 0x2b, 0x81, 0x80, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00,
        ];
        // Question: 1 "a" 0, QTYPE=A, QCLASS=IN
        pkt.extend_from_slice(&[1, b'a', 0, 0x00, 0x01, 0x00, 0x01]);
        // Answer 1: ptr 0x0c, A IN ttl=60 len=4, 198.18.0.9 (FakeIP -> skipped)
        pkt.extend_from_slice(&[
            0xc0, 0x0c, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x04, 198, 18, 0, 9,
        ]);
        // Answer 2: ptr 0x0c, A IN ttl=60 len=4, 79.133.77.44 (local GGC -> picked)
        pkt.extend_from_slice(&[
            0xc0, 0x0c, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x04, 79, 133, 77, 44,
        ]);

        assert_eq!(
            parse_dns_a_response(&pkt, Some(0x1a2b)),
            Some("79.133.77.44".parse().unwrap())
        );
        assert_eq!(parse_dns_a_response(&pkt, Some(0x9999)), None);
        assert_eq!(parse_dns_a_response(&pkt[..10], Some(0x1a2b)), None);

        let mut nxdomain = pkt.clone();
        nxdomain[3] = 0x83;
        assert_eq!(parse_dns_a_response(&nxdomain, Some(0x1a2b)), None);

        let eps = resolve_suite_endpoints("youtube_suite", "");
        let ok_web = classify_curl_output(&eps[0], 0, "200|0.01|0.03|0.04|0.05|50000|4096");
        let ok_img = classify_curl_output(&eps[1], 0, "204|0.01|0.03|0.04|0.05|0|0");
        let ok_stream = classify_curl_output(&eps[2], 0, "404|0.01|0.04|0.05|0.05|0|0");
        let stall_stream = classify_curl_output(&eps[2], 28, "206|0.01|0.04|0.08|6.00|10900|65536");

        let (url_none, dtype_none, _, _) =
            classify_wan_probe_list(&eps, &[ok_web.clone(), ok_img.clone(), ok_stream]);
        assert_eq!(dtype_none, "none");
        assert_eq!(url_none, "https://www.youtube.com");

        let (url_fail, dtype_fail, _, _) =
            classify_wan_probe_list(&eps, &[ok_web.clone(), ok_img, stall_stream]);
        assert_eq!(dtype_fail, "throttle");
        assert_eq!(url_fail, "https://googlevideo.com/videoplayback");

        // An IP-blocked thumbnail CDN (i.ytimg.com) must not mark a working YouTube suite as failed.
        let blocked_img = classify_curl_output(&eps[1], 28, "000|0.00|0.00|0.00|3.00|0|0");
        let ok_stream2 = classify_curl_output(&eps[2], 0, "404|0.01|0.04|0.05|0.05|0|0");
        let (ok_strat, ..) = score_strategy_metrics(&[ok_web, blocked_img, ok_stream2], 3);
        assert!(ok_strat);
    }

    #[tokio::test]
    async fn test_start_benchmark_serialization_prevents_fuzzer_abort_race() {
        static TEST_GUARD: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
        let _test_guard = TEST_GUARD
            .get_or_init(|| tokio::sync::Mutex::new(()))
            .lock()
            .await;

        let started_notify = Arc::new(tokio::sync::Notify::new());
        let task1_exited = Arc::new(AtomicBool::new(false));
        let task1_observed_clear_race = Arc::new(AtomicBool::new(false));
        let task1_stale_write_blocked = Arc::new(AtomicBool::new(false));

        let gen1 = {
            let _gate = start_gate().lock().await;
            let started_notify_w = Arc::clone(&started_notify);
            let task1_exited_w = Arc::clone(&task1_exited);
            let task1_race_w = Arc::clone(&task1_observed_clear_race);
            let task1_blocked_w = Arc::clone(&task1_stale_write_blocked);
            launch_serialized_fuzzer_task(None, move |run_gen, run_abort| async move {
                started_notify_w.notify_one();
                while !is_run_aborted(run_gen, &run_abort) {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                if !FUZZER_ABORT.load(Ordering::Acquire) {
                    task1_race_w.store(true, Ordering::Release);
                }
                if !save_state_if_gen(run_gen, &json!({ "job_id": "stale-task-1" })) {
                    task1_blocked_w.store(true, Ordering::Release);
                }
                task1_exited_w.store(true, Ordering::Release);
            })
            .await
        };

        started_notify.notified().await;

        let task2_saw_task1_exit = Arc::new(AtomicBool::new(false));
        let gen2 = {
            let _gate = start_gate().lock().await;
            let task1_exited_c = Arc::clone(&task1_exited);
            let task2_saw_exit_w = Arc::clone(&task2_saw_task1_exit);
            launch_serialized_fuzzer_task(None, move |run_gen, _run_abort| async move {
                task2_saw_exit_w.store(task1_exited_c.load(Ordering::Acquire), Ordering::Release);
                save_state_if_gen(run_gen, &json!({ "job_id": "active-task-2" }));
            })
            .await
        };
        assert_ne!(gen1, gen2);

        // Give Task 2 a moment to complete cleanly, then stop() to serialize teardown.
        tokio::time::sleep(Duration::from_millis(30)).await;
        let _ = stop().await;

        assert!(
            task1_exited.load(Ordering::Acquire),
            "Task 1 must finish before Task 2 begins"
        );
        assert!(
            !task1_observed_clear_race.load(Ordering::Acquire),
            "Task 1 must never observe FUZZER_ABORT cleared to false by Task 2"
        );
        assert!(
            task1_stale_write_blocked.load(Ordering::Acquire),
            "Task 1 stale state writes must be blocked once generation advances"
        );
        assert!(
            task2_saw_task1_exit.load(Ordering::Acquire),
            "Task 2 must only start after Task 1 has completely exited"
        );

        // Real start_benchmark back-to-back with dead loopback URL + stop() cleanly resets state.
        let bin = create_temp_bin("fuzzer_serial_bin");
        let bin_str = bin.to_string_lossy().to_string();
        let r1 = start_benchmark(
            bin_str.clone(),
            "desync",
            "custom",
            "https://127.0.0.1:1",
            "",
            "",
            "presets",
            30,
        )
        .await;
        let r2 = start_benchmark(
            bin_str,
            "desync",
            "custom",
            "https://127.0.0.1:1",
            "",
            "",
            "presets",
            30,
        )
        .await;
        assert_eq!(r1["success"], true);
        assert_eq!(r2["success"], true);
        assert_ne!(r1["job_id"], r2["job_id"]);
        let stopped = stop().await;
        assert_eq!(stopped["success"], true);
        assert_eq!(get_status()["running"], false);

        let _ = std::fs::remove_file(bin);
    }

    #[test]
    fn parse_fuzzer_timeout_and_unlimited_duration() {
        assert_eq!(parse_fuzzer_timeout_secs(None, 2700), 2700);
        assert_eq!(parse_fuzzer_timeout_secs(Some(""), 2700), 2700);
        assert_eq!(parse_fuzzer_timeout_secs(Some("0"), 2700), 0);
        assert_eq!(parse_fuzzer_timeout_secs(Some("unlimited"), 2700), 0);
        assert_eq!(parse_fuzzer_timeout_secs(Some("NONE"), 2700), 0);
        assert_eq!(parse_fuzzer_timeout_secs(Some("1800"), 2700), 1800);
        assert_eq!(parse_fuzzer_timeout_secs(Some("invalid"), 2700), 2700);

        assert_eq!(resolve_fuzzer_max_duration(0), None);
        assert_eq!(
            resolve_fuzzer_max_duration(10),
            Some(Duration::from_secs(30))
        );
        assert_eq!(
            resolve_fuzzer_max_duration(9000),
            Some(Duration::from_secs(7200))
        );
    }

    #[test]
    fn sandbox_uses_bypass_fwmark_and_reports_curl_97_as_proxy_error() {
        let bypass_val = u32::from_str_radix(
            crate::net_stack::BYPASS_FWMARK
                .trim()
                .trim_start_matches("0x"),
            16,
        )
        .expect("BYPASS_FWMARK hex");
        assert_eq!(SANDBOX_ROUTING_MARK, bypass_val);
        assert_eq!(SANDBOX_ROUTING_MARK, 0x4000_0000);

        let outbound = parse_desync_args_to_outbound("preset=auto", "fuzzer-out", true);
        let cfg = build_fuzzer_sandbox_config(19001, outbound);
        assert_eq!(cfg["route"]["default_mark"], SANDBOX_ROUTING_MARK);
        assert_eq!(cfg["outbounds"][1]["routing_mark"], SANDBOX_ROUTING_MARK);
        assert_eq!(cfg["dns"]["servers"][0]["tag"], "dns-direct");
        assert_eq!(cfg["dns"]["servers"][0]["server_port"], 443);
        assert_eq!(cfg["dns"]["servers"][0]["path"], "/dns-query");
        assert_eq!(cfg["dns"]["servers"][0]["tls"]["enabled"], true);

        let eps = resolve_suite_endpoints("discord", "");
        let probe = classify_curl_output_with_stderr(
            &eps[0],
            97,
            "000|0.000|0.000|0.000|0.010|0|0",
            "curl: (97) Can't complete SOCKS5 connection to discord.com:443. (Host unreachable)",
        );
        assert!(!probe.success);
        assert_eq!(probe.dpi_verdict, "proxy_error");
        assert!(probe.error.contains("SOCKS5-песочницы (код curl 97)"));
        assert!(probe.error.contains("Host unreachable"));

        let (_, dtype, conf, _) = classify_wan_probe_list(&eps, &[probe]);
        assert_eq!(dtype, "sandbox_error");
        assert_eq!(conf, 95);
    }

    #[test]
    fn custom_file_allowlist_blocks_arbitrary_paths_and_traversal() {
        assert!(is_allowed_fuzzer_custom_file(Path::new(
            "/var/run/tachyon/fuzzer_ai_strategies.json"
        )));
        assert!(is_allowed_fuzzer_custom_file(Path::new(
            "/tmp/custom-desync.json"
        )));
        assert!(!is_allowed_fuzzer_custom_file(Path::new("/etc/shadow")));
        assert!(!is_allowed_fuzzer_custom_file(Path::new(
            "/tmp/../etc/passwd"
        )));
        assert!(!is_allowed_fuzzer_custom_file(Path::new(
            "relative/secrets.json"
        )));
        assert!(load_fuzzer_custom_file_text("/etc/passwd").is_none());
    }

    #[test]
    fn parse_desync_args_wssize_and_seq_ack_deltas() {
        let out = parse_desync_args_to_outbound(
            "mode=fake_split wssize=1:6 badseq_increment=-10000 badack_increment=-66000",
            "desync-test",
            false,
        );
        assert_eq!(out["mode"], json!("fake_split"));
        assert_eq!(out["wsize"], json!(1));
        assert_eq!(out["wscale"], json!(6));
        assert_eq!(out["badseq_increment"], json!(-10000));
        assert_eq!(out["badack_increment"], json!(-66000));
    }

    #[test]
    fn desync_3_0_args_family_and_builtin_strategies() {
        let args = "mode=fakedsplit split_pos=midsld fooling=pastseq ip_id=seq ipfrag_pos_tcp=24 ipfrag_pos_udp=16 ts_delta=-600000 firstbyte_delay_ms=25 tls_minor=3 drop_sack=true rst_shield=true route_dna_probe=true http_mutations=hostcase,hostdot fallback_outbound=direct fallback_on=ip_block,exhausted repeats=20";
        let live = parse_desync_args_to_outbound(args, "desync-live", false);
        assert_eq!(live["mode"], json!("fakedsplit"));
        assert_eq!(live["fooling"], json!("pastseq"));
        assert_eq!(live["ip_id"], json!("seq"));
        assert_eq!(live["ipfrag_pos_tcp"], json!(24));
        assert_eq!(live["ipfrag_pos_udp"], json!(16));
        assert_eq!(live["ts_delta"], json!(-600000));
        assert_eq!(live["firstbyte_delay_ms"], json!(25));
        assert_eq!(live["tls_minor"], json!(3));
        assert_eq!(live["drop_sack"], json!(true));
        assert_eq!(live["rst_shield"], json!(true));
        assert_eq!(live["route_dna_probe"], json!(true));
        assert_eq!(live["http_mutations"], json!(["hostcase", "hostdot"]));
        assert_eq!(live["fallback_outbound"], json!("direct"));
        assert_eq!(live["fallback_on"], json!(["ip_block", "exhausted"]));
        assert_eq!(live["repeats"], json!(20));

        let sandbox = parse_desync_args_to_outbound(args, "desync-sb", true);
        assert!(sandbox.get("fallback_outbound").is_none());
        assert!(sandbox.get("fallback_on").is_none());

        assert_eq!(
            strategy_family("mode=fakedsplit seqovl=384").0,
            "fake_combo"
        );
        assert!(strategy_family("mode=fakeddisorder").1);
        assert_eq!(strategy_family("mode=firstbyte").0, "direct_split");
        assert_eq!(strategy_family("mode=disoob").0, "oob");

        let builtins = builtin_desync_strategies();
        assert!(builtins.iter().any(|s| s.id == "ds_fakedsplit_seqovl384"));
        assert!(builtins.iter().any(|s| s.id == "ds_tls12_cert_breaker"));
    }

    #[test]
    fn filter_diagnosis_classifies_all_five_modes_and_recommends_minimal_strategy() {
        let pass = classify_filter_diagnosis(true, true, true, true, "ok", 45, 0, json!({}));
        assert_eq!(pass.transport_class, "pass");
        assert_eq!(pass.filter_class, "pass");
        assert_eq!(pass.minimal_recommended_strategy, "none");

        let ipdrop =
            classify_filter_diagnosis(false, false, false, false, "drop", 0, 28, json!({}));
        assert_eq!(ipdrop.transport_class, "ipdrop");
        assert_eq!(ipdrop.minimal_recommended_strategy, "none");

        let sni_tls13 =
            classify_filter_diagnosis(true, false, true, false, "drop", 0, 28, json!({}));
        assert_eq!(sni_tls13.transport_class, "sni");
        assert_eq!(
            sni_tls13.minimal_recommended_strategy,
            "mode=tlsrec split_pos=sni tlsrec_first=true"
        );

        let sni_rst =
            classify_filter_diagnosis(true, false, false, false, "rst", 25, 35, json!({}));
        assert_eq!(sni_rst.transport_class, "sni");
        assert_eq!(
            sni_rst.minimal_recommended_strategy,
            "mode=fake_disorder split_pos=midsld fooling=autottl repeats=2"
        );

        let freeze =
            classify_filter_diagnosis(true, true, true, true, "throttled_16k", 40, 28, json!({}));
        assert_eq!(freeze.transport_class, "freeze");
        assert_eq!(
            freeze.minimal_recommended_strategy,
            "mode=fake_disorder split_pos=midsld fooling=autottl wsize=1 wscale=6 auto_tune=true"
        );

        let adaptive = classify_filter_diagnosis(true, true, true, false, "ok", 50, 0, json!({}));
        assert_eq!(adaptive.transport_class, "adaptive");
        assert_eq!(
            adaptive.minimal_recommended_strategy,
            "preset=auto mode=fake_split split_pos=midsld fooling=autottl auto_tune=true"
        );
    }

    #[test]
    fn filter_diagnosis_never_falls_through_to_pass_on_tls12_or_errors() {
        let tls12_only = classify_filter_diagnosis(true, true, false, true, "ok", 40, 0, json!({}));
        assert_eq!(tls12_only.transport_class, "sni");
        assert!(
            tls12_only
                .traits
                .contains(&"tls12_only_snifilter".to_string())
        );
        assert_ne!(tls12_only.minimal_recommended_strategy, "none");

        let tls12_srv_unsup = classify_filter_diagnosis_detailed(
            &FilterDiagnosisInput {
                control_ok: true,
                tls13_ok: true,
                tls12_ok: false,
                tls13_unsupported: false,
                tls12_unsupported: true,
                repeat_ok: true,
                main_verdict: "ok",
                main_handshake_ms: 40,
                main_exit_code: 0,
            },
            json!({}),
        );
        assert_eq!(tls12_srv_unsup.transport_class, "pass");
        assert!(
            tls12_srv_unsup
                .traits
                .contains(&"tls12_not_supported_by_server".to_string())
        );

        let http_drop =
            classify_filter_diagnosis(true, true, true, true, "drop", 35, 52, json!({}));
        assert_eq!(http_drop.transport_class, "freeze");
        assert!(
            http_drop
                .traits
                .contains(&"http_path_interference".to_string())
        );

        let sb_err = classify_filter_diagnosis(
            false,
            false,
            false,
            false,
            "sandbox_timeout",
            0,
            1,
            json!({}),
        );
        assert_eq!(sb_err.transport_class, "sandbox_error");

        let dns_err =
            classify_filter_diagnosis(false, false, false, false, "dns_error", 0, 6, json!({}));
        assert_eq!(dns_err.transport_class, "dns");
    }

    #[test]
    fn probe_client_hello_and_server_response_parse_tls12_tls13_and_alerts() {
        let ch13 = build_probe_client_hello("www.youtube.com", TlsProbeVersion::Tls13);
        let ch12 = build_probe_client_hello("www.youtube.com", TlsProbeVersion::Tls12);
        let ch_any = build_probe_client_hello("www.gosuslugi.ru", TlsProbeVersion::Any);
        assert_eq!(ch13[0], 0x16);
        assert_eq!(ch12[0], 0x16);
        assert_eq!(ch_any[0], 0x16);
        assert!(
            ch13.windows(b"www.youtube.com".len())
                .any(|w| w == b"www.youtube.com")
        );
        assert!(
            ch12.windows(b"www.youtube.com".len())
                .any(|w| w == b"www.youtube.com")
        );

        // TLS 1.2 ServerHello (legacy 0x0303 without supported_versions 0x0304)
        let mut sh12 = vec![
            0x16, 0x03, 0x03, 0x00, 0x2c, 0x02, 0x00, 0x00, 0x28, 0x03, 0x03,
        ];
        sh12.extend_from_slice(&[0xaa; 32]);
        sh12.extend_from_slice(&[0x00, 0xc0, 0x2f, 0x00, 0x00, 0x00]);
        assert_eq!(
            parse_tls_server_response(&sh12),
            ParsedTlsResponse::ServerHello {
                negotiated_version: "TLS 1.2"
            }
        );

        // TLS 1.3 ServerHello (ext 0x002b = 0x0304)
        let mut sh13 = vec![
            0x16, 0x03, 0x03, 0x00, 0x32, 0x02, 0x00, 0x00, 0x2e, 0x03, 0x03,
        ];
        sh13.extend_from_slice(&[0xbb; 32]);
        sh13.extend_from_slice(&[
            0x00, 0x13, 0x01, 0x00, 0x00, 0x06, 0x00, 0x2b, 0x00, 0x02, 0x03, 0x04,
        ]);
        assert_eq!(
            parse_tls_server_response(&sh13),
            ParsedTlsResponse::ServerHello {
                negotiated_version: "TLS 1.3"
            }
        );

        let alert_unrec = [0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 112];
        assert_eq!(
            parse_tls_server_response(&alert_unrec),
            ParsedTlsResponse::Alert {
                level: 2,
                desc: 112,
                name: "unrecognized_name"
            }
        );
    }

    #[tokio::test]
    async fn probe_tls_via_socks_loopback_handles_tls12_tls13_control_alert_and_unsupported() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tokio::net::TcpListener as TokioTcpListener;

        let listener = TokioTcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = tokio::spawn(async move {
            for mode in ["tls13", "tls12", "ctrl_alert", "proto_unsup"] {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut greet = [0u8; 3];
                sock.read_exact(&mut greet).await.unwrap();
                sock.write_all(&[0x05, 0x00]).await.unwrap();
                let mut hdr = [0u8; 4];
                sock.read_exact(&mut hdr).await.unwrap();
                let _ = socks5_read_reply_addr(&mut sock, hdr[3]).await;
                sock.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0x01, 0xbb])
                    .await
                    .unwrap();
                let mut hello_hdr = [0u8; 2048];
                let _ = sock.read(&mut hello_hdr).await;
                let resp: Vec<u8> = match mode {
                    "tls13" => {
                        let mut sh = vec![
                            0x16, 0x03, 0x03, 0x00, 0x32, 0x02, 0x00, 0x00, 0x2e, 0x03, 0x03,
                        ];
                        sh.extend_from_slice(&[0x11; 32]);
                        sh.extend_from_slice(&[
                            0x00, 0x13, 0x01, 0x00, 0x00, 0x06, 0x00, 0x2b, 0x00, 0x02, 0x03, 0x04,
                        ]);
                        sh
                    }
                    "tls12" => {
                        let mut sh = vec![
                            0x16, 0x03, 0x03, 0x00, 0x2c, 0x02, 0x00, 0x00, 0x28, 0x03, 0x03,
                        ];
                        sh.extend_from_slice(&[0x22; 32]);
                        sh.extend_from_slice(&[0x00, 0xc0, 0x2f, 0x00, 0x00, 0x00]);
                        sh
                    }
                    "ctrl_alert" => vec![0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 112],
                    _ => vec![0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 70],
                };
                sock.write_all(&resp).await.unwrap();
                let _ = sock.shutdown().await;
            }
        });

        let r13 = probe_tls_via_socks(
            port,
            "example.com",
            None,
            443,
            "example.com",
            TlsProbeVersion::Tls13,
            false,
            1500,
        )
        .await;
        assert!(r13.ok);
        assert_eq!(r13.tls_version, "TLS 1.3");

        let r12 = probe_tls_via_socks(
            port,
            "example.com",
            None,
            443,
            "example.com",
            TlsProbeVersion::Tls12,
            false,
            1500,
        )
        .await;
        assert!(r12.ok);
        assert_eq!(r12.tls_version, "TLS 1.2");

        let r_ctrl = probe_tls_via_socks(
            port,
            "example.com",
            None,
            443,
            "www.gosuslugi.ru",
            TlsProbeVersion::Any,
            true,
            1500,
        )
        .await;
        assert!(r_ctrl.ok);
        assert_eq!(r_ctrl.server_alert, Some(112));

        let r_unsup = probe_tls_via_socks(
            port,
            "example.com",
            None,
            443,
            "example.com",
            TlsProbeVersion::Tls12,
            false,
            1500,
        )
        .await;
        assert!(!r_unsup.ok);
        assert!(r_unsup.server_unsupported);
        assert_eq!(r_unsup.server_alert, Some(70));

        server.await.unwrap();
    }

    #[test]
    fn classify_wan_probe_list_ignores_optional_quic_failure_when_https_ok() {
        let eps = resolve_suite_endpoints("youtube_suite", "");
        let ok_web = classify_curl_output(&eps[0], 0, "200|0.01|0.03|0.04|0.05|50000|4096");
        let ok_img = classify_curl_output(&eps[1], 0, "204|0.01|0.03|0.04|0.05|0|0");
        let ok_stream = classify_curl_output(&eps[2], 0, "404|0.01|0.04|0.05|0.05|0|0");
        let fail_quic = SingleProbeMetrics {
            target_name: eps[3].target_name.clone(),
            url: eps[3].url.clone(),
            success: false,
            optional: true,
            http_code: 0,
            handshake_ms: 0,
            ttfb_ms: 0,
            speed_kbps: 0,
            data_bytes: 0,
            data_verified: false,
            dpi_verdict: "timeout",
            exit_code: 28,
            error: "Таймаут UDP QUIC ответа (3с)".to_string(),
        };
        let (_, dtype, _, details) =
            classify_wan_probe_list(&eps, &[ok_web, ok_img, ok_stream, fail_quic]);
        assert_eq!(dtype, "none");
        assert!(!details.contains("Таймаут TLS-рукопожатия"));
    }

    #[test]
    fn refine_filter_diagnosis_identifies_l0_minus_l0_seqovl_l2_and_window() {
        let base = json!({
            "transport_class": "sni",
            "filter_class": "sni",
            "class_label": "Фильтрация по SNI",
            "summary": "SNI",
            "traits": ["control_sni_ok"],
            "probes": {},
            "minimal_recommended_strategy": "preset=multi_split",
            "recommendation_reason": "..."
        });

        let r_l0_minus = refine_filter_diagnosis_from_results(
            &base,
            &[json!({
                "name": "TLS Record Split",
                "args": "mode=tlsrec split_pos=sni tlsrec_first=true",
                "success": true,
                "score": 400,
                "tls_support": "tls12+13"
            })],
        );
        assert_eq!(r_l0_minus["filter_class"], "L0-");

        let r_l0 = refine_filter_diagnosis_from_results(
            &base,
            &[json!({
                "name": "Pure Multi-Disorder",
                "args": "mode=multidisorder split_pos=1,sniext+1,midsld",
                "success": true,
                "score": 410,
                "tls_support": "tls12+13"
            })],
        );
        assert_eq!(r_l0["filter_class"], "L0");

        let r_seqovl = refine_filter_diagnosis_from_results(
            &base,
            &[json!({
                "name": "SeqOvl=5",
                "args": "mode=multidisorder split_pos=1,midsld seqovl=5",
                "success": true,
                "score": 420,
                "tls_support": "tls12+13"
            })],
        );
        assert_eq!(r_seqovl["filter_class"], "L0-seqovl");

        let r_window = refine_filter_diagnosis_from_results(
            &base,
            &[json!({
                "name": "Window Clamp",
                "args": "mode=disorder split_pos=1,midsld wsize=1 wscale=6",
                "success": true,
                "score": 380
            })],
        );
        assert_eq!(r_window["filter_class"], "window");

        let r_l2 = refine_filter_diagnosis_from_results(
            &base,
            &[json!({
                "name": "Fake Disorder",
                "args": "mode=fake_disorder split_pos=midsld fooling=autottl repeats=2",
                "success": true,
                "score": 450,
                "tls_support": "tls12+13"
            })],
        );
        assert_eq!(r_l2["filter_class"], "L2");
    }

    #[test]
    fn discover_live_video_nodes_filters_non_ggc_ips_and_groups_by_cluster() {
        let candidates: Vec<(&str, IpAddr)> = vec![
            (
                "rr1---sn-gvnuxaxjvh-n8me.googlevideo.com",
                "173.194.186.10".parse().unwrap(),
            ),
            (
                "rr2---sn-gvnuxaxjvh-n8me.googlevideo.com",
                "173.194.186.11".parse().unwrap(),
            ),
            (
                "rr3---sn-gvnuxaxjvh-n8me.googlevideo.com",
                "198.18.0.5".parse().unwrap(),
            ),
            (
                "rr4---sn-gvnuxaxjvh-n8me.googlevideo.com",
                "8.8.8.8".parse().unwrap(),
            ),
            (
                "rr1---sn-q4fl6ns7.googlevideo.com",
                "192.0.2.15".parse().unwrap(),
            ),
            ("example.com", "93.184.216.34".parse().unwrap()),
        ];
        let groups = discover_live_video_nodes(&candidates);
        assert_eq!(groups.len(), 1);
        let nodes = groups.get("sn-gvnuxaxjvh-n8me").expect("cluster key");
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].1, "173.194.186.10".parse::<IpAddr>().unwrap());
        assert_eq!(nodes[1].1, "173.194.186.11".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn test_builtin_desync_strategies_have_valid_split_pos() {
        fn is_valid_token(val: &Value) -> bool {
            if let Some(n) = val.as_i64() {
                return n > 0;
            }
            let Some(s) = val.as_str() else {
                return false;
            };
            matches!(
                s.to_ascii_lowercase().as_str(),
                "sni"
                    | "sniext"
                    | "sniext+1"
                    | "sni+1"
                    | "host+1"
                    | "midsld-2"
                    | "sld-2"
                    | "midsld"
                    | "sld"
                    | "host"
                    | "midsld+2"
                    | "sld+2"
                    | "endhost-1"
                    | "endsld-1"
                    | "endhost"
                    | "extlen"
            )
        }

        for spec in builtin_desync_strategies() {
            let outbound = parse_desync_args_to_outbound(&spec.args, "desync-test", false);
            if let Some(sp) = outbound.get("split_pos") {
                if let Some(arr) = sp.as_array() {
                    assert!(!arr.is_empty(), "{} has empty split_pos", spec.id);
                    for item in arr {
                        assert!(
                            is_valid_token(item),
                            "{} invalid split_pos item {:?}",
                            spec.id,
                            item
                        );
                    }
                } else {
                    assert!(is_valid_token(sp), "{} invalid split_pos {:?}", spec.id, sp);
                }
            }
        }
        // Legacy user-supplied sniext+4 normalizes cleanly to sniext+1
        let legacy =
            parse_desync_args_to_outbound("mode=fake_disorder split_pos=1,sniext+4", "t", false);
        assert_eq!(legacy["split_pos"], json!([1, "sniext+1"]));
    }

    #[test]
    fn test_score_strategy_metrics_optional_quic_does_not_fail_youtube_tcp() {
        let ok_tcp = SingleProbeMetrics {
            target_name: "www.youtube.com".to_string(),
            url: "https://www.youtube.com".to_string(),
            success: true,
            optional: false,
            http_code: 200,
            handshake_ms: 40,
            ttfb_ms: 90,
            speed_kbps: 1500,
            data_bytes: 65536,
            data_verified: true,
            dpi_verdict: "verified_32k",
            exit_code: 0,
            error: String::new(),
        };
        let fail_opt_quic = SingleProbeMetrics {
            target_name: "www.youtube.com (QUIC)".to_string(),
            url: "quic://www.youtube.com:443".to_string(),
            success: false,
            optional: true,
            http_code: 0,
            handshake_ms: 0,
            ttfb_ms: 0,
            speed_kbps: 0,
            data_bytes: 0,
            data_verified: false,
            dpi_verdict: "timeout",
            exit_code: 28,
            error: "Таймаут UDP QUIC ответа (3с)".to_string(),
        };
        let ok_opt_quic = SingleProbeMetrics {
            success: true,
            http_code: 200,
            handshake_ms: 25,
            ttfb_ms: 25,
            dpi_verdict: "ok",
            exit_code: 0,
            error: String::new(),
            ..fail_opt_quic.clone()
        };

        let (ok_tcp_only, _, _, _, _, _, _, _, score_tcp_only, _) =
            score_strategy_metrics(&[ok_tcp.clone(), fail_opt_quic], 2);
        assert!(
            ok_tcp_only,
            "optional QUIC failure must not fail working YouTube TCP strategy"
        );
        assert!(score_tcp_only > 0);

        let (ok_both, _, _, _, _, _, _, _, score_both, _) =
            score_strategy_metrics(&[ok_tcp.clone(), ok_opt_quic], 2);
        assert!(ok_both);
        assert!(
            score_both > score_tcp_only,
            "working QUIC should outrank TCP-only"
        );

        let mut fail_req_quic = ok_tcp;
        fail_req_quic.success = false;
        fail_req_quic.optional = false;
        fail_req_quic.dpi_verdict = "timeout";
        let (ok_req_fail, _, _, _, _, _, _, _, _, _) = score_strategy_metrics(&[fail_req_quic], 1);
        assert!(!ok_req_fail, "required endpoint failure must still fail");
    }

    #[test]
    fn test_reconcile_detection_with_filter_diagnosis_prevents_ip_block_on_phase0_pass() {
        let diag_sni = classify_filter_diagnosis_detailed(
            &FilterDiagnosisInput {
                control_ok: true,
                tls13_ok: false,
                tls12_ok: false,
                tls13_unsupported: false,
                tls12_unsupported: false,
                repeat_ok: false,
                main_verdict: "timeout",
                main_handshake_ms: 0,
                main_exit_code: 28,
            },
            json!({}),
        );
        assert_eq!(diag_sni.transport_class, "sni");
        let (dtype, conf, details) = reconcile_detection_with_filter_diagnosis(
            "ip_block",
            84,
            "raw ip_block".to_string(),
            &diag_sni,
        );
        assert_eq!(dtype, "throttle");
        assert_eq!(conf, 86);
        assert_eq!(details, diag_sni.summary);

        let diag_rst = classify_filter_diagnosis_detailed(
            &FilterDiagnosisInput {
                control_ok: true,
                tls13_ok: false,
                tls12_ok: false,
                tls13_unsupported: false,
                tls12_unsupported: false,
                repeat_ok: false,
                main_verdict: "rst",
                main_handshake_ms: 15,
                main_exit_code: 35,
            },
            json!({}),
        );
        let (dtype_rst, _, _) = reconcile_detection_with_filter_diagnosis(
            "ip_block",
            84,
            "raw ip_block".to_string(),
            &diag_rst,
        );
        assert_eq!(dtype_rst, "rst");

        let diag_ipdrop = classify_filter_diagnosis_detailed(
            &FilterDiagnosisInput {
                control_ok: false,
                tls13_ok: false,
                tls12_ok: false,
                tls13_unsupported: false,
                tls12_unsupported: false,
                repeat_ok: false,
                main_verdict: "timeout",
                main_handshake_ms: 0,
                main_exit_code: 28,
            },
            json!({}),
        );
        assert_eq!(diag_ipdrop.transport_class, "ipdrop");
        let (dtype_ip, _, _) = reconcile_detection_with_filter_diagnosis(
            "ip_block",
            84,
            "raw ip_block".to_string(),
            &diag_ipdrop,
        );
        assert_eq!(dtype_ip, "ip_block");

        // When TCP SYN-ACK succeeds (tcp_ms > 0) but foreign control SNI + target TLS both fail
        // with EOF/RST, diagnosis must NOT falsely declare IPDROP.
        let diag_tcp_ok_tls_eof = classify_filter_diagnosis_detailed(
            &FilterDiagnosisInput {
                control_ok: false,
                tls13_ok: false,
                tls12_ok: false,
                tls13_unsupported: false,
                tls12_unsupported: false,
                repeat_ok: false,
                main_verdict: "timeout",
                main_handshake_ms: 0,
                main_exit_code: 28,
            },
            json!({
                "host": "www.youtube.com",
                "control_probe": { "ok": false, "tcp_ms": 18, "tls_ms": 20, "error": "tls_eof" },
                "target_tls13": { "ok": false, "tcp_ms": 19, "tls_ms": 2800, "error": "tls_timeout" },
                "target_tls12": { "ok": false, "tcp_ms": 19, "tls_ms": 2800, "error": "tls_timeout" }
            }),
        );
        assert_eq!(diag_tcp_ok_tls_eof.transport_class, "sni");
        assert!(
            diag_tcp_ok_tls_eof
                .traits
                .iter()
                .any(|t| t == "tcp_syn_ok_tls_filtered")
        );

        let diag_pass = classify_filter_diagnosis_detailed(
            &FilterDiagnosisInput {
                control_ok: true,
                tls13_ok: true,
                tls12_ok: true,
                tls13_unsupported: false,
                tls12_unsupported: false,
                repeat_ok: true,
                main_verdict: "ok",
                main_handshake_ms: 25,
                main_exit_code: 0,
            },
            json!({}),
        );
        let (dtype_pass, _, _) = reconcile_detection_with_filter_diagnosis(
            "ip_block",
            84,
            "raw ip_block".to_string(),
            &diag_pass,
        );
        assert_eq!(dtype_pass, "none");
    }

    #[test]
    fn sandbox_outbound_disables_implicit_auto_tune_unless_requested() {
        let manual = parse_desync_args_to_outbound(
            "mode=oob split_pos=midsld split_delay_ms=1",
            "fuzzer-out",
            true,
        );
        assert_eq!(manual["mode"], "oob");
        assert_eq!(manual["auto_tune"], false);

        let auto_preset = parse_desync_args_to_outbound("preset=auto", "fuzzer-out", true);
        assert_eq!(auto_preset["preset"], "auto");
        assert!(auto_preset.get("auto_tune").is_none());

        let non_sandbox =
            parse_desync_args_to_outbound("mode=fake_split split_pos=midsld", "desync-prod", false);
        assert!(non_sandbox.get("auto_tune").is_none());
    }

    #[test]
    fn apply_desync_args_preserves_auto_tune_and_existing_udp_fake() {
        let mut sec = Map::new();
        sec.insert("desync_udp_fake".into(), json!("1"));
        apply_desync_args_to_section_map(&mut sec, "mode=oob split_pos=midsld split_delay_ms=1");
        assert_eq!(sec["desync_auto_tune"], "1");
        assert_eq!(sec["desync_udp_fake"], "1");
        assert_eq!(sec["desync_quic_fake"], "1");

        apply_desync_args_to_section_map(
            &mut sec,
            "mode=fake_split split_pos=sni auto_tune=false udp_fake=false",
        );
        assert_eq!(sec["desync_auto_tune"], "0");
        assert_eq!(sec["desync_udp_fake"], "0");
        assert_eq!(sec["desync_quic_fake"], "0");
    }

    #[test]
    fn youtube_suite_scoring_penalizes_unverified_oob_and_rewards_quic() {
        let web_ok = SingleProbeMetrics {
            target_name: "www.youtube.com".to_string(),
            url: "https://www.youtube.com".to_string(),
            success: true,
            optional: false,
            http_code: 200,
            handshake_ms: 40,
            ttfb_ms: 90,
            speed_kbps: 1500,
            data_bytes: 262_144,
            data_verified: true,
            dpi_verdict: "verified_256k",
            exit_code: 0,
            error: String::new(),
        };
        let gv_404 = SingleProbeMetrics {
            target_name: "googlevideo.com".to_string(),
            url: "https://googlevideo.com/videoplayback".to_string(),
            success: true,
            optional: true,
            http_code: 404,
            handshake_ms: 35,
            ttfb_ms: 70,
            speed_kbps: 20,
            data_bytes: 1574,
            data_verified: false,
            dpi_verdict: "ok",
            exit_code: 0,
            error: String::new(),
        };
        let quic_ok = SingleProbeMetrics {
            target_name: "www.youtube.com (QUIC)".to_string(),
            url: "quic://www.youtube.com:443".to_string(),
            success: true,
            optional: true,
            http_code: 200,
            handshake_ms: 25,
            ttfb_ms: 25,
            speed_kbps: 0,
            data_bytes: 0,
            data_verified: false,
            dpi_verdict: "ok",
            exit_code: 0,
            error: String::new(),
        };
        let other_opt_ok = SingleProbeMetrics {
            target_name: "alt.example.com".to_string(),
            url: "https://alt.example.com".to_string(),
            success: true,
            optional: true,
            http_code: 200,
            handshake_ms: 25,
            ttfb_ms: 25,
            speed_kbps: 0,
            data_bytes: 0,
            data_verified: false,
            dpi_verdict: "ok",
            exit_code: 0,
            error: String::new(),
        };
        let sub_no_quic = vec![web_ok.clone(), gv_404.clone()];
        let sub_with_alt_opt = vec![web_ok.clone(), gv_404.clone(), other_opt_ok];
        let sub_with_quic = vec![web_ok, gv_404, quic_ok];
        let (_, _, _, _, _, _, _, _, s_no_quic, _) =
            score_strategy_metrics(&sub_no_quic, sub_no_quic.len());
        let (_, _, _, _, _, _, _, _, s_with_alt_opt, _) =
            score_strategy_metrics(&sub_with_alt_opt, sub_with_alt_opt.len());
        let (_, _, _, _, _, _, _, _, s_with_quic, _) =
            score_strategy_metrics(&sub_with_quic, sub_with_quic.len());
        assert_eq!(s_with_quic - s_with_alt_opt, 80);
        assert!(s_with_quic >= s_no_quic + 160);

        let adj_oob = adjust_strategy_score_for_suite(
            s_no_quic,
            "mode=oob split_pos=midsld split_delay_ms=1",
            &sub_no_quic,
        );
        let adj_fs = adjust_strategy_score_for_suite(
            s_no_quic,
            "mode=fake_split split_pos=midsld fooling=md5_badack",
            &sub_no_quic,
        );
        assert!(adj_fs > adj_oob);
        assert_eq!(s_no_quic - adj_oob, 180);
    }

    #[test]
    fn test_device_profile_inference_endpoints_and_ranking() {
        assert_eq!(
            infer_device_profile_from_hint(
                "LG-WebOS-OLED55",
                "LG Electronics",
                "aa:bb:cc:dd:ee:ff"
            ),
            "smart_tv"
        );
        assert_eq!(
            infer_device_profile_from_hint("PS5-LivingRoom", "Sony Interactive", ""),
            "console"
        );
        assert_eq!(
            infer_device_profile_from_hint("iPhone-15-Pro", "Apple", ""),
            "mobile_ios"
        );
        assert_eq!(
            infer_device_profile_from_hint("Pixel-9", "Google", ""),
            "mobile_android"
        );
        assert_eq!(
            infer_device_profile_from_hint("Workstation-Win11", "ASUS", ""),
            "desktop"
        );
        assert_eq!(
            infer_device_profile_from_hint("UnknownDevice", "", ""),
            "auto"
        );

        // Smart TV excludes QUIC probe and OOB/SYN-Data strategies, prioritizes clean TLS splits
        let tv_eps = resolve_target_endpoints_for_profile("youtube_suite", "", "smart_tv");
        assert!(
            tv_eps
                .iter()
                .any(|e| e.url.contains("youtubei.googleapis.com"))
        );
        assert!(!tv_eps.iter().any(|e| e.url.starts_with("quic://")));

        let android_eps =
            resolve_target_endpoints_for_profile("youtube_suite", "", "mobile_android");
        let quic_ep = android_eps
            .iter()
            .find(|e| e.url.starts_with("quic://"))
            .expect("mobile_android must include QUIC endpoint");
        assert!(!quic_ep.optional);

        let tv_strats = filter_and_rank_strategies_for_device_profile(
            builtin_desync_strategies(),
            "youtube_suite",
            "",
            "smart_tv",
        );
        assert!(
            !tv_strats.iter().any(|s| s.args.contains("mode=oob")),
            "Smart TV strategies must exclude unstable OOB strategies"
        );
    }

    #[test]
    fn anycast_ip_overrides_plug_into_fuzzer_sandbox_dns_and_route_rules() {
        let mut sections = Map::new();
        sections.insert(
            "yt_desync".to_string(),
            json!({
                ".type": "section",
                ".name": "yt_desync",
                "enabled": "1",
                "anycast_ip_overrides": ["i.ytimg.com=142.250.178.78"]
            }),
        );
        sections.insert(
            "disabled_sec".to_string(),
            json!({
                ".type": "section",
                ".name": "disabled_sec",
                "enabled": "0",
                "anycast_ip_overrides": ["ignored.example=1.2.3.4"]
            }),
        );

        let overrides = collect_fuzzer_anycast_overrides_from_sections(&sections);
        assert_eq!(
            overrides.get("i.ytimg.com"),
            Some(&vec!["142.250.178.78".to_string()])
        );
        assert!(!overrides.contains_key("ignored.example"));

        let outbound = parse_desync_args_to_outbound("preset=auto", "fuzzer-out", true);
        let plain_cfg = build_fuzzer_sandbox_config(19002, outbound.clone());
        assert!(plain_cfg["dns"].get("rules").is_none());
        assert!(plain_cfg["route"].get("rules").is_none());

        let cfg = build_fuzzer_sandbox_config_with_hosts(19002, outbound, &overrides);
        let hosts_srv = cfg["dns"]["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s.get("tag").and_then(Value::as_str) == Some("dns-custom-hosts"))
            .expect("dns-custom-hosts in fuzzer sandbox");
        assert_eq!(
            hosts_srv["predefined"]["i.ytimg.com"],
            json!(["142.250.178.78"])
        );
        assert_eq!(
            cfg["dns"]["rules"][0],
            json!({
                "domain": ["i.ytimg.com"],
                "action": "route",
                "server": "dns-custom-hosts",
            })
        );
        assert_eq!(
            cfg["route"]["rules"][0],
            json!({
                "domain": ["i.ytimg.com"],
                "action": "resolve",
                "server": "dns-custom-hosts",
            })
        );
    }

    #[test]
    fn inspect_profile_converts_to_valid_fuzzer_apply_args() {
        let profile = json!({
            "desync_preset": "custom",
            "desync_mode": "multi_disorder",
            "desync_fooling": "badseq_badack_badsum",
            "desync_split_pos": "1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1",
            "desync_fake_ttl": 0,
            "desync_fake_sni": "ozon.ru",
            "desync_repeats": 0,
            "desync_tlsrec_first": true,
            "desync_host_fake": false,
            "desync_seqovl": 0,
            "desync_wsize": 1,
            "desync_wscale": 6,
            "desync_ipfrag": false,
            "desync_fake_payload": ""
        });
        let args = tachyon_desync_json_to_apply_args(&profile).expect("apply args");
        assert!(!args.contains("preset=custom"));
        assert!(args.contains("mode=multi_disorder"));
        assert!(args.contains("fooling=badseq_badack_badsum"));
        assert!(args.contains("split_pos=1,sniext+1,host+1,midsld-2,midsld,midsld+2,endhost-1"));
        assert!(args.contains("tlsrec_first=1"));
        assert!(args.contains("wsize=1"));
        assert!(args.contains("wscale=6"));

        let mut sec = Map::new();
        apply_desync_args_to_section_map(&mut sec, &args);
        assert_eq!(sec.get("desync_mode"), Some(&json!("multi_disorder")));
        assert_eq!(
            sec.get("desync_fooling"),
            Some(&json!("badseq_badack_badsum"))
        );
        assert_eq!(sec.get("desync_tlsrec_first"), Some(&json!("1")));
        assert_eq!(sec.get("desync_wscale"), Some(&json!("6")));
        assert_eq!(sec.get("desync_preset"), Some(&json!("custom")));
        let opts_str = sec
            .get("desync_opts")
            .and_then(Value::as_str)
            .expect("desync_opts");
        assert!(!opts_str.contains("preset=custom"));
    }

    #[test]
    fn inspect_cli_args_reject_path_traversal_and_parse_progress() {
        let dir = std::env::temp_dir();
        assert!(
            build_inspect_audit_cli_args("trs:../secret.trs", "", false, 64, true, &dir).is_err()
        );
        let ok = build_inspect_audit_cli_args(
            "custom",
            "https://youtube.com/watch?v=1, discord.com:443, --badflag",
            true,
            128,
            true,
            &dir,
        )
        .expect("custom inspect args");
        assert!(ok.contains(&"--brute".to_string()));
        assert!(ok.contains(&"--probe-protocols".to_string()));
        assert!(ok.contains(&"youtube.com".to_string()));
        assert!(ok.contains(&"discord.com".to_string()));
        assert!(!ok.contains(&"--badflag".to_string()));
        assert_eq!(
            parse_inspect_progress_line("[3/10] youtube.com -> solved_by_desync (5000 ms)"),
            Some((3, 10))
        );
        assert_eq!(parse_inspect_progress_line("sampled 10 targets"), None);
    }

    #[test]
    fn inspect_cli_args_select_tun_mark_for_tun_mode_and_bypass_mark_otherwise() {
        assert_eq!(
            inspect_routing_mark_for_proxy_mode("tun"),
            TUN_BYPASS_ROUTING_MARK
        );
        assert_eq!(
            inspect_routing_mark_for_proxy_mode("TUN"),
            TUN_BYPASS_ROUTING_MARK
        );
        assert_eq!(
            inspect_routing_mark_for_proxy_mode("tproxy"),
            SANDBOX_ROUTING_MARK
        );
        assert_eq!(
            inspect_routing_mark_for_proxy_mode("ebpf"),
            SANDBOX_ROUTING_MARK
        );
        assert_eq!(
            inspect_routing_mark_for_proxy_mode("socks"),
            SANDBOX_ROUTING_MARK
        );

        let dir = std::env::temp_dir();
        let tun_args = build_inspect_audit_cli_args_with_mark(
            "custom",
            "discord.com",
            false,
            64,
            true,
            &dir,
            inspect_routing_mark_for_proxy_mode("tun"),
        )
        .expect("tun inspect args");
        let mark_pos = tun_args
            .iter()
            .position(|a| a == "--routing-mark")
            .expect("--routing-mark flag");
        assert_eq!(tun_args[mark_pos + 1], "0x2022");

        let tproxy_args = build_inspect_audit_cli_args_with_mark(
            "custom",
            "discord.com",
            false,
            64,
            true,
            &dir,
            inspect_routing_mark_for_proxy_mode("tproxy"),
        )
        .expect("tproxy inspect args");
        let tproxy_mark_pos = tproxy_args
            .iter()
            .position(|a| a == "--routing-mark")
            .expect("--routing-mark flag");
        assert_eq!(tproxy_args[tproxy_mark_pos + 1], "0x40000000");
    }
}
