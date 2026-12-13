//! Pure-Rust HTTP/1.1 streaming server, player-compatible REST API, M3U generator, and embedded Web UI.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STD};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::dlna::{build_cds_browse_response_xml, build_cds_scpd_xml, build_upnp_device_xml};
use crate::engine::{StreamEngine, StreamSettings, TorrentExtra};
use crate::metainfo::{mime_for_filename, parse_magnet_uri, percent_decode};

const EMBEDDED_WEB_UI_HTML: &str = r#"<!doctype html>
<html lang="ru">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Tachyon Stream</title>
<style>
:root{--bg:#121316;--surf:#1a1c20;--elev:#22252b;--bd:rgba(255,255,255,.1);--tx:#eceef2;--mut:#9aa0ad;--acc:#3b82f6;--ok:#22c55e;--err:#ef4444}
*{box-sizing:border-box}
body{margin:0;padding:16px;font:14px/1.45 -apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif;background:var(--bg);color:var(--tx)}
.wrap{max-width:1040px;margin:0 auto;display:flex;flex-direction:column;gap:16px}
.head{display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap;padding:12px 16px;background:var(--surf);border:1px solid var(--bd);border-radius:10px}
.title{font-size:16px;font-weight:600;letter-spacing:-.01em}
.sub{font-size:12px;color:var(--mut)}
.row{display:flex;gap:8px;flex-wrap:wrap;align-items:center}
.card{background:var(--surf);border:1px solid var(--bd);border-radius:10px;padding:14px 16px;display:flex;flex-direction:column;gap:12px}
input,select{background:var(--elev);color:var(--tx);border:1px solid var(--bd);border-radius:8px;padding:8px 10px;font:inherit;min-width:0}
input.grow{flex:1 1 280px}
button{background:var(--elev);color:var(--tx);border:1px solid var(--bd);border-radius:8px;padding:8px 12px;font:inherit;font-weight:500;cursor:pointer}
button.prim{background:var(--acc);border-color:var(--acc);color:#fff}
button.dan{color:#fca5a5;border-color:rgba(239,68,68,.35)}
button:hover{filter:brightness(1.08)}
.item{border:1px solid var(--bd);border-radius:8px;padding:12px;display:flex;flex-direction:column;gap:8px;background:rgba(255,255,255,.02)}
.num{font-variant-numeric:tabular-nums}
.badge{display:inline-block;padding:2px 8px;border-radius:999px;font-size:11.5px;border:1px solid var(--bd);color:var(--mut)}
.badge.ok{color:#86efac;border-color:rgba(34,197,94,.4)}
.files{display:flex;flex-direction:column;gap:6px;margin-top:4px;border-top:1px solid var(--bd);padding-top:8px}
.frow{display:flex;align-items:center;justify-content:space-between;gap:8px;flex-wrap:wrap;font-size:13px}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(190px,1fr));gap:10px}
.field{display:flex;flex-direction:column;gap:4px;font-size:12px;color:var(--mut)}
a{color:#93c5fd;text-decoration:none}
</style>
</head>
<body>
<div class="wrap">
  <div class="head">
    <div>
      <div class="title">Tachyon Stream</div>
      <div class="sub" id="statusLine">—</div>
    </div>
    <div class="row">
      <a href="/playlistall/all.m3u" target="_blank"><button type="button" data-i18n="allM3u">Плейлист M3U</button></a>
      <button type="button" id="langBtn">EN</button>
    </div>
  </div>
  <div class="card">
    <div class="row">
      <input class="grow" id="linkInput" placeholder="magnet:?xt=urn:btih:... или http://.../file.torrent">
      <input id="titleInput" placeholder="Название (необязательно)">
      <button class="prim" id="addBtn" data-i18n="add">Добавить</button>
      <label><button type="button" id="fileBtn" data-i18n="upload">.torrent файл</button><input type="file" id="fileInput" accept=".torrent" hidden></label>
    </div>
  </div>
  <div class="card">
    <div class="row" style="justify-content:space-between">
      <strong data-i18n="torrents">Торренты</strong>
      <div class="row">
        <button type="button" id="dropAllBtn" data-i18n="dropAll">Сбросить весь кэш</button>
        <button class="dan" id="wipeBtn" data-i18n="wipe">Очистить всё</button>
      </div>
    </div>
    <div id="listBox"></div>
  </div>
  <div class="card">
    <strong data-i18n="settings">Настройки кэша и соединений</strong>
    <div class="grid">
      <label class="field"><span data-i18n="cacheMb">RAM-кэш (MiB)</span><input type="number" id="sCacheMb" min="4" max="512"></label>
      <label class="field"><span data-i18n="readahead">Предзагрузка (куски)</span><input type="number" id="sReadahead" min="2" max="64"></label>
      <label class="field"><span data-i18n="maxPeers">Пиров на торрент</span><input type="number" id="sPeers" min="2" max="128"></label>
      <label class="field"><span data-i18n="totalPeers">Макс. соединений (conntrack)</span><input type="number" id="sTotalPeers" min="4" max="256"></label>
      <label class="field"><span data-i18n="diskPath">Путь USB-кэша (без NAND)</span><input type="text" id="sDisk" placeholder="/mnt/sda1/stream-cache"></label>
      <label class="field"><span data-i18n="dht">DHT / DLNA</span><div class="row"><label><input type="checkbox" id="sDht"> DHT</label><label><input type="checkbox" id="sDlna"> DLNA</label></div></label>
    </div>
    <div class="row"><button class="prim" id="saveSetBtn" data-i18n="save">Сохранить</button><span class="sub" id="setMsg"></span></div>
  </div>
</div>
<script>
const I18N={
  ru:{allM3u:"Плейлист M3U",add:"Добавить",upload:".torrent файл",torrents:"Торренты",dropAll:"Сбросить весь кэш",wipe:"Очистить всё",settings:"Настройки кэша и соединений",cacheMb:"Общий RAM-кэш (MiB)",readahead:"Предзагрузка (куски)",maxPeers:"Пиров на торрент",totalPeers:"Макс. соединений (conntrack)",diskPath:"Путь USB-кэша (без NAND)",dht:"DHT / DLNA",save:"Сохранить",empty:"Список пуст",drop:"Сброс кэша",del:"Удалить",open:"Поток",m3u:"M3U",peers:"пиров",saved:"Сохранено"},
  en:{allM3u:"M3U Playlist",add:"Add",upload:".torrent file",torrents:"Torrents",dropAll:"Drop All Cache",wipe:"Wipe All",settings:"Cache & Connection Settings",cacheMb:"Global RAM Cache (MiB)",readahead:"Readahead (pieces)",maxPeers:"Peers per Torrent",totalPeers:"Max Total Peers (conntrack)",diskPath:"USB Cache Path (no NAND)",dht:"DHT / DLNA",save:"Save",empty:"No torrents",drop:"Drop Cache",del:"Remove",open:"Stream",m3u:"M3U",peers:"peers",saved:"Saved"}
};
let lang=(localStorage.getItem("ts_lang")||"ru");
function tr(k){return (I18N[lang]||I18N.ru)[k]||k}
function applyLang(){
  document.getElementById("langBtn").textContent=lang==="ru"?"EN":"RU";
  document.querySelectorAll("[data-i18n]").forEach(el=>{el.textContent=tr(el.dataset.i18n)});
}
function fmtBytes(b){if(!b)return"0 B";const u=["B","KiB","MiB","GiB"];let i=0;let v=b;while(v>=1024&&i<u.length-1){v/=1024;i++}return v.toFixed(i?1:0)+" "+u[i]}
async function api(url,body){const res=await fetch(url,body?{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify(body)}:{});return res.json()}
async function refresh(){
  const list=await api("/torrents",{action:"list"});
  const arr=Array.isArray(list)?list:[];
  const totalCache=arr.reduce((s,t)=>s+(t.cached_bytes||0),0);
  const totalPeers=arr.reduce((s,t)=>s+(t.active_peers||0),0);
  document.getElementById("statusLine").textContent=`${arr.length} • ${fmtBytes(totalCache)} • ${totalPeers} ${tr("peers")}`;
  const box=document.getElementById("listBox");
  if(!arr.length){box.innerHTML=`<div class="sub">${tr("empty")}</div>`;return}
  box.innerHTML=arr.map(t=>{
    const files=(t.files||[]).map(f=>`<div class="frow"><span>${f.id}. ${f.path} <span class="num sub">(${fmtBytes(f.length)})</span></span><span class="row"><a href="/play/${t.hash}/${f.id}" target="_blank"><button type="button">${tr("open")}</button></a></span></div>`).join("");
    return `<div class="item">
      <div class="row" style="justify-content:space-between">
        <div><strong>${t.title||t.name||t.hash}</strong> <span class="badge ${t.stat===3?'ok':''}">${t.stat_string}</span></div>
        <div class="row">
          <a href="/playlist?hash=${t.hash}" target="_blank"><button type="button">${tr("m3u")}</button></a>
          <button type="button" onclick="dropT('${t.hash}')">${tr("drop")}</button>
          <button type="button" class="dan" onclick="remT('${t.hash}')">${tr("del")}</button>
        </div>
      </div>
      <div class="sub num">${t.hash} • ${fmtBytes(t.torrent_size)} • RAM: ${fmtBytes(t.cached_bytes)} • ${t.active_peers}/${t.total_peers} ${tr("peers")} • ${fmtBytes(t.download_speed)}/s</div>
      ${files?`<div class="files">${files}</div>`:""}
    </div>`;
  }).join("");
}
async function loadSettings(){
  const s=await api("/settings",{action:"get"});
  document.getElementById("sCacheMb").value=s.cache_size_mb||32;
  document.getElementById("sReadahead").value=s.readahead_pieces||8;
  document.getElementById("sPeers").value=s.connections_limit||24;
  document.getElementById("sTotalPeers").value=s.max_total_peers||64;
  document.getElementById("sDisk").value=s.disk_cache_path||"";
  document.getElementById("sDht").checked=Boolean(s.enable_dht);
  document.getElementById("sDlna").checked=Boolean(s.enable_dlna);
}
window.dropT=async h=>{await api("/torrents",{action:"drop",hash:h});refresh()};
window.remT=async h=>{await api("/torrents",{action:"rem",hash:h});refresh()};
document.getElementById("langBtn").onclick=()=>{lang=lang==="ru"?"en":"ru";localStorage.setItem("ts_lang",lang);applyLang();refresh()};
document.getElementById("addBtn").onclick=async()=>{
  const link=document.getElementById("linkInput").value.trim();if(!link)return;
  const title=document.getElementById("titleInput").value.trim();
  await api("/torrents",{action:"add",link,title,save_to_db:true});
  document.getElementById("linkInput").value="";refresh();
};
document.getElementById("fileBtn").onclick=()=>document.getElementById("fileInput").click();
document.getElementById("fileInput").onchange=async ev=>{
  const f=ev.target.files[0];if(!f)return;
  const buf=new Uint8Array(await f.arrayBuffer());
  let bin="";for(let i=0;i<buf.length;i++)bin+=String.fromCharCode(buf[i]);
  await api("/torrents",{action:"add",torrent_base64:btoa(bin),title:f.name.replace(/\.torrent$/i,""),save_to_db:true});
  ev.target.value="";refresh();
};
document.getElementById("dropAllBtn").onclick=async()=>{await api("/torrents",{action:"drop_all"});refresh()};
document.getElementById("wipeBtn").onclick=async()=>{await api("/torrents",{action:"wipe"});refresh()};
document.getElementById("saveSetBtn").onclick=async()=>{
  const msg=document.getElementById("setMsg");
  const cur=await api("/settings",{action:"get"});
  const next={...cur,cache_size_mb:Number(document.getElementById("sCacheMb").value)||32,readahead_pieces:Number(document.getElementById("sReadahead").value)||8,connections_limit:Number(document.getElementById("sPeers").value)||24,max_total_peers:Number(document.getElementById("sTotalPeers").value)||64,disk_cache_path:document.getElementById("sDisk").value.trim(),enable_dht:document.getElementById("sDht").checked,enable_dlna:document.getElementById("sDlna").checked};
  const r=await api("/settings",{action:"set",settings:next});
  msg.textContent=r.error?r.error:tr("saved");
  setTimeout(()=>{msg.textContent=""},3000);
};
applyLang();loadSettings();refresh();setInterval(refresh,3000);
</script>
</body>
</html>"#;

#[derive(Debug)]
struct ParsedHttpRequest {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl ParsedHttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn query_param(&self, key: &str) -> Option<String> {
        for pair in self.query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if k == key {
                return Some(percent_decode(v));
            }
        }
        None
    }

    fn has_query_flag(&self, key: &str) -> bool {
        for pair in self.query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let k = pair.split_once('=').map(|(k, _)| k).unwrap_or(pair);
            if k == key {
                return true;
            }
        }
        false
    }
}

async fn read_http_request(stream: &mut TcpStream) -> Result<Option<ParsedHttpRequest>> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = vec![0u8; 4096];
    let head_end;
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            head_end = pos;
            break;
        }
        if buf.len() > 64 * 1024 {
            bail!("HTTP header too large");
        }
        let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp)).await??;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&tmp[..n]);
    }

    let head_str = String::from_utf8_lossy(&buf[..head_end]);
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_ascii_uppercase();
    let target = parts.next().unwrap_or("/");
    let (raw_path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q.to_string()),
        None => (target, String::new()),
    };
    let path = normalize_http_path(raw_path);

    let mut headers = Vec::new();
    let mut content_len = 0usize;
    let mut is_chunked = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kt = k.trim().to_string();
            let vt = v.trim().to_string();
            if kt.eq_ignore_ascii_case("content-length") {
                content_len = vt.parse::<usize>().unwrap_or(0);
            } else if kt.eq_ignore_ascii_case("transfer-encoding")
                && vt.to_ascii_lowercase().contains("chunked")
            {
                is_chunked = true;
            }
            headers.push((kt, vt));
        }
    }

    if content_len > 32 * 1024 * 1024 {
        bail!("HTTP body too large");
    }

    let tail = &buf[head_end + 4..];
    let body = if is_chunked {
        read_chunked_body(stream, tail).await?
    } else {
        let mut body = tail.to_vec();
        while body.len() < content_len {
            let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp)).await??;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&tmp[..n]);
        }
        body.truncate(content_len);
        body
    };

    Ok(Some(ParsedHttpRequest {
        method,
        path,
        query,
        headers,
        body,
    }))
}

fn normalize_http_path(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().max(1));
    let mut prev_slash = false;
    for ch in raw.chars() {
        if ch == '/' {
            if !prev_slash {
                out.push('/');
                prev_slash = true;
            }
        } else {
            out.push(ch);
            prev_slash = false;
        }
    }
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    if out.is_empty() {
        out.push('/');
    }
    out
}

async fn read_chunked_body(stream: &mut TcpStream, initial: &[u8]) -> Result<Vec<u8>> {
    const MAX_BODY: usize = 32 * 1024 * 1024;
    let mut raw = initial.to_vec();
    let mut tmp = vec![0u8; 4096];
    let mut out = Vec::new();
    let mut cursor = 0usize;

    loop {
        while !raw[cursor..].windows(2).any(|w| w == b"\r\n") {
            if raw.len().saturating_sub(cursor) > 1024 {
                bail!("HTTP chunk header too large");
            }
            let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp)).await??;
            if n == 0 {
                bail!("Unexpected EOF reading chunked body");
            }
            raw.extend_from_slice(&tmp[..n]);
        }
        let line_rel = raw[cursor..]
            .windows(2)
            .position(|w| w == b"\r\n")
            .unwrap_or(0);
        let size_line = String::from_utf8_lossy(&raw[cursor..cursor + line_rel]);
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| anyhow::anyhow!("Invalid HTTP chunk size"))?;
        cursor += line_rel + 2;

        if chunk_size == 0 {
            break;
        }
        if out.len().saturating_add(chunk_size) > MAX_BODY {
            bail!("HTTP body too large");
        }
        let needed = cursor + chunk_size + 2;
        while raw.len() < needed {
            let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp)).await??;
            if n == 0 {
                bail!("Unexpected EOF reading chunk payload");
            }
            raw.extend_from_slice(&tmp[..n]);
        }
        out.extend_from_slice(&raw[cursor..cursor + chunk_size]);
        cursor += chunk_size + 2;
        if cursor > 64 * 1024 {
            raw.drain(..cursor);
            cursor = 0;
        }
    }
    Ok(out)
}

fn sanitize_header_value(raw: &str) -> String {
    raw.chars()
        .filter(|c| *c != '\r' && *c != '\n' && *c != '\0')
        .collect::<String>()
        .trim()
        .to_string()
}

fn build_cors_headers(req: &ParsedHttpRequest) -> String {
    let origin = req
        .header("origin")
        .map(sanitize_header_value)
        .filter(|o| !o.is_empty() && !o.eq_ignore_ascii_case("null"));

    let mut allow_headers = String::from(
        "Authorization, Content-Type, Range, Accept, Origin, X-Requested-With, Cache-Control, Pragma",
    );
    if let Some(req_hdrs) = req
        .header("access-control-request-headers")
        .map(sanitize_header_value)
        .filter(|s| !s.is_empty())
    {
        for tok in req_hdrs.split(',').map(str::trim).filter(|t| !t.is_empty()) {
            if !allow_headers
                .split(',')
                .any(|h| h.trim().eq_ignore_ascii_case(tok))
            {
                allow_headers.push_str(", ");
                allow_headers.push_str(tok);
            }
        }
    }

    let origin_lines = match origin {
        Some(o) => format!(
            "Access-Control-Allow-Origin: {o}\r\n\
             Access-Control-Allow-Credentials: true\r\n\
             Vary: Origin\r\n"
        ),
        None => "Access-Control-Allow-Origin: *\r\n".to_string(),
    };

    format!(
        "{origin_lines}\
         Access-Control-Allow-Methods: GET, POST, PUT, DELETE, HEAD, OPTIONS\r\n\
         Access-Control-Allow-Headers: {allow_headers}\r\n\
         Access-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges, Content-Type, WWW-Authenticate, X-Tachyon-Stream\r\n\
         Access-Control-Allow-Private-Network: true\r\n\
         Access-Control-Max-Age: 86400\r\n\
         Server: tachyon-stream/{}\r\n\
         X-Tachyon-Stream: {}\r\n",
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_VERSION")
    )
}

async fn write_simple_response(
    stream: &mut TcpStream,
    cors_headers: &str,
    status: &str,
    content_type: &str,
    body: &[u8],
    send_body: bool,
) -> Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         {cors_headers}\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    if send_body && !body.is_empty() {
        stream.write_all(body).await?;
    }
    stream.flush().await?;
    Ok(())
}

async fn write_json_response(
    stream: &mut TcpStream,
    cors_headers: &str,
    status: &str,
    val: &Value,
    send_body: bool,
) -> Result<()> {
    let bytes = serde_json::to_vec(val)?;
    write_simple_response(
        stream,
        cors_headers,
        status,
        "application/json; charset=utf-8",
        &bytes,
        send_body,
    )
    .await
}

pub fn parse_http_range_header(raw: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = raw.trim().strip_prefix("bytes=")?;
    let first_range = spec.split(',').next()?.trim();
    let (start_s, end_s) = first_range.split_once('-')?;
    if start_s.is_empty() {
        // Suffix range: bytes=-500
        let suffix = end_s.trim().parse::<u64>().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }
    let start = start_s.trim().parse::<u64>().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_s.trim().is_empty() {
        total_len - 1
    } else {
        end_s.trim().parse::<u64>().ok()?.min(total_len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn check_basic_auth(req: &ParsedHttpRequest, settings: &StreamSettings) -> bool {
    if settings.username.is_empty() && settings.password.is_empty() {
        return true;
    }
    let Some(auth) = req.header("authorization") else {
        return false;
    };
    let Some(b64) = auth.strip_prefix("Basic ").map(str::trim) else {
        return false;
    };
    let Ok(decoded) = BASE64_STD.decode(b64) else {
        return false;
    };
    let expected = format!("{}:{}", settings.username, settings.password);
    decoded.as_slice() == expected.as_bytes()
}

fn resolve_hash_from_link(link: &str) -> Option<String> {
    let t = link.trim();
    if t.len() == 40 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(t.to_ascii_lowercase());
    }
    if t.starts_with("magnet:?") {
        return parse_magnet_uri(t).ok().map(|m| m.hash_hex);
    }
    None
}

async fn handle_m3u_for_hash(engine: &Arc<StreamEngine>, hash: &str, host_header: &str) -> String {
    let mut m3u = String::from("#EXTM3U\n");
    if let Ok((_rt, st)) = engine.wait_for_storage(hash, Duration::from_secs(10)).await {
        for f in &st.meta.files {
            m3u.push_str(&format!("#EXTINF:-1,{}\n", f.path));
            m3u.push_str(&format!("http://{host_header}/play/{hash}/{}\n", f.id));
        }
    }
    m3u
}

async fn handle_stream_request(
    stream: &mut TcpStream,
    req: &ParsedHttpRequest,
    cors_headers: &str,
    engine: &Arc<StreamEngine>,
    hash_override: Option<String>,
    file_id_override: Option<usize>,
    host_header: &str,
) -> Result<()> {
    let send_body = req.method != "HEAD";
    let link_param = req.query_param("link").unwrap_or_default();
    let hash = if let Some(h) = hash_override {
        h.to_ascii_lowercase()
    } else if let Some(h) = resolve_hash_from_link(&link_param) {
        if engine.get_torrent(&h).await.is_none() {
            let _ = engine
                .add_torrent(&link_param, TorrentExtra::default(), None, false)
                .await;
        }
        h
    } else if !link_param.is_empty() {
        let added = engine
            .add_torrent(&link_param, TorrentExtra::default(), None, false)
            .await?;
        added.hash
    } else {
        write_json_response(
            stream,
            cors_headers,
            "400 Bad Request",
            &json!({"error": "missing link or hash"}),
            send_body,
        )
        .await?;
        return Ok(());
    };

    if req.has_query_flag("stat") {
        let Some(st) = engine
            .get_torrent_for_api(&hash, Duration::from_secs(10))
            .await
        else {
            write_json_response(
                stream,
                cors_headers,
                "404 Not Found",
                &json!({"error": "not found"}),
                send_body,
            )
            .await?;
            return Ok(());
        };
        return write_json_response(
            stream,
            cors_headers,
            "200 OK",
            &serde_json::to_value(st)?,
            send_body,
        )
        .await;
    }

    if req.has_query_flag("m3u") {
        let m3u = handle_m3u_for_hash(engine, &hash, host_header).await;
        return write_simple_response(
            stream,
            cors_headers,
            "200 OK",
            "audio/x-mpegurl; charset=utf-8",
            m3u.as_bytes(),
            send_body,
        )
        .await;
    }

    let (rt, st) = match engine
        .wait_for_storage(&hash, Duration::from_secs(30))
        .await
    {
        Ok(pair) => pair,
        Err(e) => {
            return write_json_response(
                stream,
                cors_headers,
                "504 Gateway Timeout",
                &json!({"error": e.to_string()}),
                send_body,
            )
            .await;
        }
    };

    let req_idx = file_id_override.or_else(|| {
        req.query_param("index")
            .and_then(|s| s.parse::<usize>().ok())
    });
    let Some(file) = st.meta.select_file(req_idx).cloned() else {
        return write_json_response(
            stream,
            cors_headers,
            "404 Not Found",
            &json!({"error": "file not found in torrent"}),
            send_body,
        )
        .await;
    };
    st.pin_file_head_and_tail(Some(file.id));

    if req.has_query_flag("preload") {
        let (first_piece, _) = st.meta.file_piece_range(&file);
        let lease = st.register_reader(first_piece);
        let _ = StreamEngine::stream_file_chunk(
            &rt,
            &st,
            &lease,
            &file,
            0,
            (file.length as usize).min(1024),
            Duration::from_secs(5),
        )
        .await;
        let status = engine.get_torrent(&hash).await;
        return write_json_response(
            stream,
            cors_headers,
            "200 OK",
            &serde_json::to_value(status)?,
            send_body,
        )
        .await;
    }

    let total_len = file.length;
    if total_len == 0 {
        return write_simple_response(
            stream,
            cors_headers,
            "200 OK",
            mime_for_filename(&file.path),
            &[],
            send_body,
        )
        .await;
    }

    let (start, end, is_partial) = if let Some(range_hdr) = req.header("range") {
        match parse_http_range_header(range_hdr, total_len) {
            Some((s, e)) => (s, e, true),
            None => {
                let head = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_len}\r\n{cors_headers}Connection: close\r\n\r\n"
                );
                stream.write_all(head.as_bytes()).await?;
                return Ok(());
            }
        }
    } else {
        (0, total_len - 1, false)
    };

    let content_len = end - start + 1;
    let mime = mime_for_filename(&file.path);
    let head = if is_partial {
        format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total_len}\r\nContent-Length: {content_len}\r\n{cors_headers}Connection: close\r\n\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {content_len}\r\n{cors_headers}Connection: close\r\n\r\n"
        )
    };
    stream.write_all(head.as_bytes()).await?;

    if !send_body {
        stream.flush().await?;
        return Ok(());
    }

    let start_piece =
        ((file.offset.saturating_add(start)) / (st.meta.piece_length as u64)) as usize;
    let lease = st.register_reader(start_piece);

    let mut pos = start;
    while pos <= end {
        let to_read = ((end - pos + 1).min(64 * 1024)) as usize;
        let chunk = StreamEngine::stream_file_chunk(
            &rt,
            &st,
            &lease,
            &file,
            pos,
            to_read,
            Duration::from_secs(20),
        )
        .await?;
        if chunk.is_empty() {
            break;
        }
        if stream.write_all(&chunk).await.is_err() {
            break;
        }
        pos = pos.saturating_add(chunk.len() as u64);
    }
    let _ = stream.flush().await;
    Ok(())
}

async fn handle_connection(mut stream: TcpStream, engine: Arc<StreamEngine>) -> Result<()> {
    let Some(req) = read_http_request(&mut stream).await? else {
        return Ok(());
    };
    let send_body = req.method != "HEAD";
    let cors_headers = build_cors_headers(&req);

    if req.method == "OPTIONS" {
        let head = format!("HTTP/1.1 204 No Content\r\n{cors_headers}Connection: close\r\n\r\n");
        stream.write_all(head.as_bytes()).await?;
        stream.flush().await?;
        return Ok(());
    }

    if matches!(req.method.as_str(), "GET" | "HEAD" | "POST") && req.path == "/echo" {
        return write_simple_response(
            &mut stream,
            &cors_headers,
            "200 OK",
            "text/plain; charset=utf-8",
            b"MatriX.152",
            send_body,
        )
        .await;
    }

    let settings = engine.get_settings().await;
    if !check_basic_auth(&req, &settings) {
        let head = format!(
            "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"Tachyon Stream\"\r\n{cors_headers}Content-Length: 12\r\nConnection: close\r\n\r\nUnauthorized"
        );
        stream.write_all(head.as_bytes()).await?;
        stream.flush().await?;
        return Ok(());
    }

    let host_header = req.header("host").unwrap_or("127.0.0.1:8090").to_string();

    match (req.method.as_str(), req.path.as_str()) {
        ("GET" | "HEAD", "/") => {
            write_simple_response(
                &mut stream,
                &cors_headers,
                "200 OK",
                "text/html; charset=utf-8",
                EMBEDDED_WEB_UI_HTML.as_bytes(),
                send_body,
            )
            .await
        }
        ("GET", "/torrents") => {
            let list = engine.list_torrents().await;
            write_json_response(
                &mut stream,
                &cors_headers,
                "200 OK",
                &serde_json::to_value(list)?,
                true,
            )
            .await
        }
        ("POST", "/torrents") => {
            let body_json: Value = serde_json::from_slice(&req.body).unwrap_or_else(|_| json!({}));
            let action = body_json
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("list");
            match action {
                "add" => {
                    let link = body_json.get("link").and_then(Value::as_str).unwrap_or("");
                    let title = body_json.get("title").and_then(Value::as_str);
                    let poster = body_json.get("poster").and_then(Value::as_str);
                    let category = body_json.get("category").and_then(Value::as_str);
                    let data = body_json.get("data").and_then(Value::as_str);
                    let save = body_json
                        .get("save_to_db")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    let raw_bytes = body_json
                        .get("torrent_base64")
                        .and_then(Value::as_str)
                        .and_then(|s| BASE64_STD.decode(s.trim()).ok());
                    match engine
                        .add_torrent(
                            link,
                            TorrentExtra {
                                title,
                                poster,
                                category,
                                data,
                            },
                            raw_bytes.as_deref(),
                            save,
                        )
                        .await
                    {
                        Ok(st) => {
                            write_json_response(
                                &mut stream,
                                &cors_headers,
                                "200 OK",
                                &serde_json::to_value(st)?,
                                true,
                            )
                            .await
                        }
                        Err(e) => {
                            write_json_response(
                                &mut stream,
                                &cors_headers,
                                "400 Bad Request",
                                &json!({"error": e.to_string()}),
                                true,
                            )
                            .await
                        }
                    }
                }
                "get" => {
                    let hash = body_json.get("hash").and_then(Value::as_str).unwrap_or("");
                    if let Some(st) = engine
                        .get_torrent_for_api(hash, Duration::from_secs(25))
                        .await
                    {
                        write_json_response(
                            &mut stream,
                            &cors_headers,
                            "200 OK",
                            &serde_json::to_value(st)?,
                            true,
                        )
                        .await
                    } else {
                        write_json_response(
                            &mut stream,
                            &cors_headers,
                            "404 Not Found",
                            &json!({"error": "not found"}),
                            true,
                        )
                        .await
                    }
                }
                "set" => {
                    let hash = body_json.get("hash").and_then(Value::as_str).unwrap_or("");
                    let title = body_json.get("title").and_then(Value::as_str);
                    let poster = body_json.get("poster").and_then(Value::as_str);
                    let category = body_json.get("category").and_then(Value::as_str);
                    let data = body_json.get("data").and_then(Value::as_str);
                    match engine
                        .add_torrent(
                            hash,
                            TorrentExtra {
                                title,
                                poster,
                                category,
                                data,
                            },
                            None,
                            true,
                        )
                        .await
                    {
                        Ok(st) => {
                            write_json_response(
                                &mut stream,
                                &cors_headers,
                                "200 OK",
                                &serde_json::to_value(st)?,
                                true,
                            )
                            .await
                        }
                        Err(e) => {
                            write_json_response(
                                &mut stream,
                                &cors_headers,
                                "400 Bad Request",
                                &json!({"error": e.to_string()}),
                                true,
                            )
                            .await
                        }
                    }
                }
                "rem" => {
                    let hash = body_json.get("hash").and_then(Value::as_str).unwrap_or("");
                    let removed = engine.remove_torrent(hash).await;
                    write_json_response(
                        &mut stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": removed}),
                        true,
                    )
                    .await
                }
                "drop" => {
                    let hash = body_json.get("hash").and_then(Value::as_str).unwrap_or("");
                    let dropped = engine.drop_torrent(hash).await;
                    write_json_response(
                        &mut stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": dropped}),
                        true,
                    )
                    .await
                }
                "drop_all" => {
                    engine.drop_all_caches().await;
                    write_json_response(
                        &mut stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": true}),
                        true,
                    )
                    .await
                }
                "wipe" => {
                    engine.wipe_all().await;
                    write_json_response(
                        &mut stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": true}),
                        true,
                    )
                    .await
                }
                _ => {
                    let list = engine.list_torrents().await;
                    write_json_response(
                        &mut stream,
                        &cors_headers,
                        "200 OK",
                        &serde_json::to_value(list)?,
                        true,
                    )
                    .await
                }
            }
        }
        ("POST", "/cache") => {
            let body_json: Value = serde_json::from_slice(&req.body).unwrap_or_else(|_| json!({}));
            let hash = body_json.get("hash").and_then(Value::as_str).unwrap_or("");
            if let Some((used, max_b, total_p, pieces, st)) = engine.cache_snapshot(hash).await {
                let payload = json!({
                    "Hash": st.hash,
                    "Capacity": max_b,
                    "Filled": used,
                    "PiecesLength": st.piece_length,
                    "PiecesCount": total_p,
                    "Pieces": pieces,
                    "Torrent": st,
                });
                write_json_response(&mut stream, &cors_headers, "200 OK", &payload, true).await
            } else {
                write_json_response(
                    &mut stream,
                    &cors_headers,
                    "404 Not Found",
                    &json!({"error": "not found"}),
                    true,
                )
                .await
            }
        }
        ("GET", "/settings") => {
            let cur = engine.get_settings().await;
            write_json_response(
                &mut stream,
                &cors_headers,
                "200 OK",
                &stream_settings_to_compat_json(&cur),
                true,
            )
            .await
        }
        ("POST", "/settings") => {
            let body_json: Value = serde_json::from_slice(&req.body).unwrap_or_else(|_| json!({}));
            let action = body_json
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("get");
            match action {
                "set" => {
                    let next_val = body_json
                        .get("settings")
                        .or_else(|| body_json.get("sets"))
                        .cloned()
                        .unwrap_or(body_json);
                    let cur = engine.get_settings().await;
                    let merged = merge_stream_settings_patch(cur, &next_val);
                    match engine.update_settings(merged).await {
                        Ok(saved) => {
                            write_json_response(
                                &mut stream,
                                &cors_headers,
                                "200 OK",
                                &stream_settings_to_compat_json(&saved),
                                true,
                            )
                            .await
                        }
                        Err(e) => {
                            write_json_response(
                                &mut stream,
                                &cors_headers,
                                "400 Bad Request",
                                &json!({"error": e.to_string()}),
                                true,
                            )
                            .await
                        }
                    }
                }
                "def" => {
                    let def = engine.reset_settings().await;
                    write_json_response(
                        &mut stream,
                        &cors_headers,
                        "200 OK",
                        &stream_settings_to_compat_json(&def),
                        true,
                    )
                    .await
                }
                _ => {
                    let cur = engine.get_settings().await;
                    write_json_response(
                        &mut stream,
                        &cors_headers,
                        "200 OK",
                        &stream_settings_to_compat_json(&cur),
                        true,
                    )
                    .await
                }
            }
        }
        ("GET", "/viewed") => {
            let hash = req.query_param("hash");
            let list = engine.list_viewed(hash.as_deref()).await;
            write_json_response(
                &mut stream,
                &cors_headers,
                "200 OK",
                &serde_json::to_value(list)?,
                true,
            )
            .await
        }
        ("POST", "/viewed") => {
            let body_json: Value = serde_json::from_slice(&req.body).unwrap_or_else(|_| json!({}));
            let action = body_json
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("list");
            let hash = body_json.get("hash").and_then(Value::as_str).unwrap_or("");
            let file_idx = body_json
                .get("file_index")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            match action {
                "set" => {
                    if let Some(fi) = file_idx {
                        engine.mark_viewed(hash, fi).await;
                    }
                    write_json_response(
                        &mut stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": true}),
                        true,
                    )
                    .await
                }
                "rem" => {
                    engine.remove_viewed(hash, file_idx).await;
                    write_json_response(
                        &mut stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": true}),
                        true,
                    )
                    .await
                }
                _ => {
                    let list = engine
                        .list_viewed(if hash.is_empty() { None } else { Some(hash) })
                        .await;
                    write_json_response(
                        &mut stream,
                        &cors_headers,
                        "200 OK",
                        &serde_json::to_value(list)?,
                        true,
                    )
                    .await
                }
            }
        }
        ("GET" | "HEAD", "/playlist") => {
            let hash = req.query_param("hash").unwrap_or_default();
            let m3u = handle_m3u_for_hash(&engine, &hash, &host_header).await;
            write_simple_response(
                &mut stream,
                &cors_headers,
                "200 OK",
                "audio/x-mpegurl; charset=utf-8",
                m3u.as_bytes(),
                send_body,
            )
            .await
        }
        ("GET" | "HEAD", "/playlistall/all.m3u") => {
            let mut m3u = String::from("#EXTM3U\n");
            for t in engine.list_torrents().await {
                for f in &t.files {
                    m3u.push_str(&format!("#EXTINF:-1,{} - {}\n", t.title, f.path));
                    m3u.push_str(&format!("http://{host_header}/play/{}/{}\n", t.hash, f.id));
                }
            }
            write_simple_response(
                &mut stream,
                &cors_headers,
                "200 OK",
                "audio/x-mpegurl; charset=utf-8",
                m3u.as_bytes(),
                send_body,
            )
            .await
        }
        ("GET" | "HEAD", "/dlna/device.xml") => {
            let xml = build_upnp_device_xml(&format!("http://{host_header}"));
            write_simple_response(
                &mut stream,
                &cors_headers,
                "200 OK",
                "application/xml; charset=utf-8",
                xml.as_bytes(),
                send_body,
            )
            .await
        }
        ("GET" | "HEAD", "/dlna/cds.xml") => {
            write_simple_response(
                &mut stream,
                &cors_headers,
                "200 OK",
                "application/xml; charset=utf-8",
                build_cds_scpd_xml().as_bytes(),
                send_body,
            )
            .await
        }
        ("POST", "/dlna/ctl") => {
            let xml =
                build_cds_browse_response_xml(&engine, &format!("http://{host_header}")).await;
            write_simple_response(
                &mut stream,
                &cors_headers,
                "200 OK",
                "text/xml; charset=utf-8",
                xml.as_bytes(),
                true,
            )
            .await
        }
        ("GET" | "HEAD", p) if p == "/stream" || p.starts_with("/stream/") => {
            handle_stream_request(
                &mut stream,
                &req,
                &cors_headers,
                &engine,
                None,
                None,
                &host_header,
            )
            .await
        }
        ("GET" | "HEAD", p) if p.starts_with("/play/") => {
            let segs: Vec<&str> = p.trim_start_matches("/play/").split('/').collect();
            let hash = segs.first().copied().unwrap_or("").to_string();
            let fid = segs.get(1).and_then(|s| s.parse::<usize>().ok());
            handle_stream_request(
                &mut stream,
                &req,
                &cors_headers,
                &engine,
                Some(hash),
                fid,
                &host_header,
            )
            .await
        }
        _ => {
            write_json_response(
                &mut stream,
                &cors_headers,
                "404 Not Found",
                &json!({"error": "not found"}),
                send_body,
            )
            .await
        }
    }
}

pub async fn serve_http(
    listener: TcpListener,
    engine: Arc<StreamEngine>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => break,
            accepted = listener.accept() => {
                let (stream, _peer): (TcpStream, SocketAddr) = match accepted {
                    Ok(pair) => pair,
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                };
                let eng = Arc::clone(&engine);
                tokio::spawn(async move {
                    let _ = handle_connection(stream, eng).await;
                });
            }
        }
    }
    Ok(())
}

fn stream_settings_to_compat_json(s: &StreamSettings) -> Value {
    let mut obj = match serde_json::to_value(s) {
        Ok(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    let cache_bytes = (s.cache_size_mb as u64).saturating_mul(1024 * 1024);
    let use_disk = !s.disk_cache_path.trim().is_empty();
    obj.insert("CacheSize".to_string(), json!(cache_bytes));
    obj.insert("ReaderReadAHead".to_string(), json!(95));
    obj.insert("PreloadCache".to_string(), json!(50));
    obj.insert("ConnectionsLimit".to_string(), json!(s.connections_limit));
    obj.insert("PeersListenPort".to_string(), json!(0));
    obj.insert("Strategy".to_string(), json!(0));
    obj.insert("RemoveCacheOnDrop".to_string(), json!(false));
    obj.insert("EnableDLNA".to_string(), json!(s.enable_dlna));
    obj.insert("FriendlyName".to_string(), json!("Tachyon Stream"));
    obj.insert("EnableRutorSearch".to_string(), json!(false));
    obj.insert("EnableIPv6".to_string(), json!(false));
    obj.insert("ForceEncrypt".to_string(), json!(false));
    obj.insert("UseDisk".to_string(), json!(use_disk));
    obj.insert("TorrentsSavePath".to_string(), json!(s.disk_cache_path));
    obj.insert("DownloadRateLimit".to_string(), json!(0));
    obj.insert("UploadRateLimit".to_string(), json!(0));
    obj.insert("DisableTCP".to_string(), json!(false));
    obj.insert("DisableUTP".to_string(), json!(false));
    obj.insert("DisablePEX".to_string(), json!(false));
    obj.insert("DisableUpload".to_string(), json!(false));
    obj.insert("DisableDHT".to_string(), json!(!s.enable_dht));
    obj.insert("DisableUPNP".to_string(), json!(false));
    obj.insert("RetrackersMode".to_string(), json!(1));
    obj.insert("ResponsiveMode".to_string(), json!(true));
    obj.insert("ShowFSActiveTorr".to_string(), json!(true));
    Value::Object(obj)
}

fn merge_stream_settings_patch(mut cur: StreamSettings, patch: &Value) -> StreamSettings {
    if let Some(mb) = patch.get("cache_size_mb").and_then(Value::as_u64) {
        cur.cache_size_mb = mb as usize;
    } else if let Some(bytes) = patch.get("CacheSize").and_then(Value::as_u64) {
        cur.cache_size_mb = bytes.div_ceil(1024 * 1024).max(1) as usize;
    }
    if let Some(v) = patch.get("readahead_pieces").and_then(Value::as_u64) {
        cur.readahead_pieces = v as usize;
    }
    if let Some(v) = patch
        .get("connections_limit")
        .or_else(|| patch.get("ConnectionsLimit"))
        .and_then(Value::as_u64)
    {
        cur.connections_limit = v as usize;
    }
    if let Some(v) = patch.get("max_total_peers").and_then(Value::as_u64) {
        cur.max_total_peers = v as usize;
    }
    if let Some(v) = patch.get("enable_dht").and_then(Value::as_bool) {
        cur.enable_dht = v;
    } else if let Some(v) = patch.get("DisableDHT").and_then(Value::as_bool) {
        cur.enable_dht = !v;
    }
    if let Some(v) = patch
        .get("enable_dlna")
        .or_else(|| patch.get("EnableDLNA"))
        .and_then(Value::as_bool)
    {
        cur.enable_dlna = v;
    }
    if let Some(v) = patch
        .get("disk_cache_path")
        .or_else(|| patch.get("TorrentsSavePath"))
        .and_then(Value::as_str)
    {
        cur.disk_cache_path = v.trim().to_string();
    } else if patch.get("UseDisk").and_then(Value::as_bool) == Some(false) {
        cur.disk_cache_path.clear();
    }
    if let Some(v) = patch.get("disconnect_timeout_secs").and_then(Value::as_u64) {
        cur.disconnect_timeout_secs = v as usize;
    }
    if let Some(v) = patch.get("direct_bypass").and_then(Value::as_bool) {
        cur.direct_bypass = v;
    }
    if let Some(v) = patch.get("username").and_then(Value::as_str) {
        cur.username = v.to_string();
    }
    if let Some(v) = patch.get("password").and_then(Value::as_str) {
        cur.password = v.to_string();
    }
    cur.normalized()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bencode::{self, BValue};
    use crate::metainfo::parse_torrent_bytes;
    use crate::peer::spawn_mock_bt_seed;
    use crate::sha1::Sha1;
    use std::collections::BTreeMap;

    async fn http_req(addr: SocketAddr, req_raw: &str) -> (String, Vec<u8>) {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(req_raw.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        let sep = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (
            String::from_utf8_lossy(&raw[..sep]).into_owned(),
            raw[sep + 4..].to_vec(),
        )
    }

    #[test]
    fn range_header_parser_supports_bounds_and_suffix() {
        assert_eq!(
            parse_http_range_header("bytes=0-1023", 5000),
            Some((0, 1023))
        );
        assert_eq!(
            parse_http_range_header("bytes=4500-", 5000),
            Some((4500, 4999))
        );
        assert_eq!(
            parse_http_range_header("bytes=-500", 5000),
            Some((4500, 4999))
        );
        assert_eq!(parse_http_range_header("bytes=6000-7000", 5000), None);
    }

    #[tokio::test]
    async fn e2e_magnet_ut_metadata_http_tracker_and_range_streaming() {
        // 1. Construct 200 KiB deterministic payload (7 x 32 KiB pieces)
        let total_size = 200_000usize;
        let piece_len = 32_768usize;
        let mut full_payload = Vec::with_capacity(total_size);
        for i in 0..total_size {
            full_payload.push(((i * 7 + (i >> 8)) & 0xff) as u8);
        }

        let mut pieces_bytes = Vec::new();
        let mut pieces_vec = Vec::new();
        for chunk in full_payload.chunks(piece_len) {
            pieces_bytes.extend_from_slice(&Sha1::digest(chunk));
            pieces_vec.push(chunk.to_vec());
        }

        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BValue::Int(total_size as i64));
        info.insert(
            b"name".to_vec(),
            BValue::Bytes(b"sample_movie.mkv".to_vec()),
        );
        info.insert(b"piece length".to_vec(), BValue::Int(piece_len as i64));
        info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_bytes));
        let mut root = BTreeMap::new();
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let torrent_raw = bencode::encode(&BValue::Dict(root));
        let meta = parse_torrent_bytes(&torrent_raw).unwrap();
        let hash_hex = meta.hash_hex.clone();

        // 2. Spawn mock BitTorrent seed (BEP-3 + BEP-9 ut_metadata + BEP-10)
        let (seed_addr, _seed_stop) = spawn_mock_bt_seed(meta, pieces_vec).await;

        // 3. Spawn mock HTTP tracker advertising the local seed IP:port
        let tr_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tr_addr = tr_listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = tr_listener.accept().await {
                let mut buf = vec![0u8; 1024];
                let _ = s.read(&mut buf).await;
                let mut compact = Vec::new();
                if let SocketAddr::V4(v4) = seed_addr {
                    compact.extend_from_slice(&v4.ip().octets());
                    compact.extend_from_slice(&v4.port().to_be_bytes());
                }
                let mut d = BTreeMap::new();
                d.insert(b"interval".to_vec(), BValue::Int(60));
                d.insert(b"peers".to_vec(), BValue::Bytes(compact));
                let body = bencode::encode(&BValue::Dict(d));
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(&body).await;
            }
        });

        // 4. Start tachyon-stream HTTP server with small 4 MiB cache cap
        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let settings = StreamSettings {
            cache_size_mb: 4,
            enable_dht: false,
            connections_limit: 4,
            max_total_peers: 8,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(http_addr.port(), None, true, settings);
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let eng_srv = Arc::clone(&engine);
        tokio::spawn(async move {
            let _ = serve_http(http_listener, eng_srv, stop_rx).await;
        });

        // 5. Verify /echo
        let (echo_h, echo_b) = http_req(
            http_addr,
            &format!("GET /echo HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(echo_h.contains("200 OK"));
        assert_eq!(String::from_utf8_lossy(&echo_b), "MatriX.152");
        assert!(echo_h.contains("Server: tachyon-stream/"));

        // 6. Add pure magnet link (no .torrent file!) via POST /torrents
        let magnet = format!(
            "magnet:?xt=urn:btih:{hash_hex}&dn=sample_movie.mkv&tr=http%3A%2F%2F{tr_addr}%2Fannounce"
        );
        let add_body = serde_json::json!({
            "action": "add",
            "link": magnet,
            "save_to_db": false
        })
        .to_string();
        let add_req = format!(
            "POST /torrents HTTP/1.1\r\nHost: {http_addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            add_body.len(),
            add_body
        );
        let (add_h, _) = http_req(http_addr, &add_req).await;
        assert!(add_h.contains("200 OK"));

        // 7. Stream head Range: bytes=0-4095 via ut_metadata -> BEP-3 pieces
        let (h1, b1) = http_req(
            http_addr,
            &format!(
                "GET /stream?link={hash_hex}&index=1&play HTTP/1.1\r\nHost: {http_addr}\r\nRange: bytes=0-4095\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(h1.contains("206 Partial Content"), "header was:\n{h1}");
        assert!(h1.contains(&format!("Content-Range: bytes 0-4095/{total_size}")));
        assert_eq!(b1, &full_payload[0..4096]);

        // 8. Seek to tail across multiple pieces (140000..200000) and verify exact bytes
        let (h2, b2) = http_req(
            http_addr,
            &format!(
                "GET /play/{hash_hex}/1 HTTP/1.1\r\nHost: {http_addr}\r\nRange: bytes=140000-199999\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(h2.contains("206 Partial Content"), "header was:\n{h2}");
        assert_eq!(b2.len(), 60_000);
        assert_eq!(b2, &full_payload[140_000..200_000]);

        // 9. Verify /cache, /playlistall/all.m3u, /viewed, and /torrents rem
        let cache_body = serde_json::json!({"action":"get","hash":hash_hex}).to_string();
        let (ch, cb) = http_req(
            http_addr,
            &format!(
                "POST /cache HTTP/1.1\r\nHost: {http_addr}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                cache_body.len(),
                cache_body
            ),
        )
        .await;
        assert!(ch.contains("200 OK"));
        let cval: Value = serde_json::from_slice(&cb).unwrap();
        assert!(cval["Filled"].as_u64().unwrap() > 0);
        assert!(cval["Filled"].as_u64().unwrap() <= cval["Capacity"].as_u64().unwrap());

        let (mh, mb) = http_req(
            http_addr,
            &format!("GET /playlistall/all.m3u HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(mh.contains("200 OK"));
        let m3u_text = String::from_utf8_lossy(&mb);
        assert!(m3u_text.contains("#EXTM3U"));
        assert!(m3u_text.contains(&format!("/play/{hash_hex}/1")));

        let rem_body = serde_json::json!({"action":"rem","hash":hash_hex}).to_string();
        let (rh, _) = http_req(
            http_addr,
            &format!(
                "POST /torrents HTTP/1.1\r\nHost: {http_addr}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                rem_body.len(),
                rem_body
            ),
        )
        .await;
        assert!(rh.contains("200 OK"));

        let _ = stop_tx.send(true);
        engine.shutdown();
    }

    #[tokio::test]
    async fn settings_endpoint_exposes_matrix_and_snake_case_compat_for_lampa() {
        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let engine = StreamEngine::new(http_addr.port(), None, true, StreamSettings::default());
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let eng_srv = Arc::clone(&engine);
        tokio::spawn(async move {
            let _ = serve_http(http_listener, eng_srv, stop_rx).await;
        });

        let get_body = r#"{"action":"get"}"#;
        let (gh, gb) = http_req(
            http_addr,
            &format!(
                "POST /settings HTTP/1.1\r\nHost: {http_addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                get_body.len(),
                get_body
            ),
        )
        .await;
        assert!(gh.contains("200 OK"));
        let v: Value = serde_json::from_slice(&gb).unwrap();
        assert_eq!(v["cache_size_mb"], 32);
        assert_eq!(v["CacheSize"], 32 * 1024 * 1024);
        assert_eq!(v["ConnectionsLimit"], 24);
        assert_eq!(v["DisableDHT"], false);
        assert_eq!(v["ReaderReadAHead"], 95);

        let set_body = serde_json::json!({
            "action": "set",
            "sets": {
                "CacheSize": 64 * 1024 * 1024,
                "ConnectionsLimit": 40,
                "DisableDHT": true,
                "EnableDLNA": true
            }
        })
        .to_string();
        let (sh, sb) = http_req(
            http_addr,
            &format!(
                "POST /settings HTTP/1.1\r\nHost: {http_addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                set_body.len(),
                set_body
            ),
        )
        .await;
        assert!(sh.contains("200 OK"));
        let sv: Value = serde_json::from_slice(&sb).unwrap();
        assert_eq!(sv["cache_size_mb"], 64);
        assert_eq!(sv["CacheSize"], 64 * 1024 * 1024);
        assert_eq!(sv["connections_limit"], 40);
        assert_eq!(sv["enable_dht"], false);
        assert_eq!(sv["DisableDHT"], true);
        assert_eq!(sv["enable_dlna"], true);
        assert_eq!(sv["EnableDLNA"], true);

        // Snake-case web UI save carries UseDisk: false from GET /settings; disk_cache_path must win.
        let tmp_cache_dir = std::env::temp_dir().join(format!(
            "tachyon-stream-settings-test-{}",
            std::process::id()
        ));
        let tmp_cache_str = tmp_cache_dir.to_string_lossy().into_owned();
        let ui_set = serde_json::json!({
            "action": "set",
            "settings": {
                "cache_size_mb": 32,
                "disk_cache_path": tmp_cache_str,
                "UseDisk": false
            }
        })
        .to_string();
        let (uh, ub) = http_req(
            http_addr,
            &format!(
                "POST /settings HTTP/1.1\r\nHost: {http_addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                ui_set.len(),
                ui_set
            ),
        )
        .await;
        assert!(
            uh.contains("200 OK"),
            "unexpected response: {uh} {}",
            String::from_utf8_lossy(&ub)
        );
        let uv: Value = serde_json::from_slice(&ub).unwrap();
        assert_eq!(uv["disk_cache_path"], tmp_cache_str);
        assert_eq!(uv["UseDisk"], true);

        let _ = stop_tx.send(true);
        engine.shutdown();
        let _ = std::fs::remove_dir_all(&tmp_cache_dir);
    }

    #[tokio::test]
    async fn echo_and_options_expose_matrix_banner_and_pna_cors_headers() {
        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let engine = StreamEngine::new(http_addr.port(), None, true, StreamSettings::default());
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let eng_srv = Arc::clone(&engine);
        tokio::spawn(async move {
            let _ = serve_http(http_listener, eng_srv, stop_rx).await;
        });

        let (echo_h, echo_b) = http_req(
            http_addr,
            &format!("GET /echo HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(echo_h.contains("200 OK"));
        assert!(echo_h.contains("Access-Control-Allow-Origin: *"));
        assert!(echo_h.contains("Access-Control-Allow-Private-Network: true"));
        assert!(
            echo_h.contains("Access-Control-Allow-Headers:") && echo_h.contains("Authorization")
        );
        let echo_text = String::from_utf8_lossy(&echo_b);
        assert_eq!(echo_text, "MatriX.152");
        assert!(echo_h.contains("Server: tachyon-stream/"));

        // Lampa with normalized paths and Origin + credentials expectations
        let (echo_sl_h, echo_sl_b) = http_req(
            http_addr,
            &format!(
                "GET //echo/ HTTP/1.1\r\nHost: {http_addr}\r\nOrigin: http://lampa.mx\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(echo_sl_h.contains("200 OK"));
        assert!(echo_sl_h.contains("Access-Control-Allow-Origin: http://lampa.mx"));
        assert!(echo_sl_h.contains("Access-Control-Allow-Credentials: true"));
        assert!(echo_sl_h.contains("Vary: Origin"));
        assert_eq!(String::from_utf8_lossy(&echo_sl_b), "MatriX.152");

        let (get_tor_h, get_tor_b) = http_req(
            http_addr,
            &format!("GET /torrents/ HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(get_tor_h.contains("200 OK"));
        assert_eq!(
            serde_json::from_slice::<Value>(&get_tor_b).unwrap(),
            json!([])
        );

        let (opt_h, opt_b) = http_req(
            http_addr,
            &format!(
                "OPTIONS /torrents HTTP/1.1\r\nHost: {http_addr}\r\nOrigin: https://lampa.mx\r\nAccess-Control-Request-Private-Network: true\r\nAccess-Control-Request-Headers: authorization, x-custom-lampa\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(opt_h.contains("204 No Content"));
        assert!(opt_h.contains("Access-Control-Allow-Origin: https://lampa.mx"));
        assert!(opt_h.contains("Access-Control-Allow-Credentials: true"));
        assert!(opt_h.contains("Access-Control-Allow-Private-Network: true"));
        assert!(opt_h.contains("x-custom-lampa"));
        assert!(opt_b.is_empty());

        let chunked_body = r#"{"action":"get"}"#;
        let chunked_req = format!(
            "POST /settings HTTP/1.1\r\nHost: {http_addr}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            chunked_body.len(),
            chunked_body
        );
        let (chk_h, chk_b) = http_req(http_addr, &chunked_req).await;
        assert!(chk_h.contains("200 OK"));
        let chk_v: Value = serde_json::from_slice(&chk_b).unwrap();
        assert_eq!(chk_v["cache_size_mb"], 32);

        let _ = stop_tx.send(true);
        engine.shutdown();

        // /echo stays public even when Basic Auth is configured, while /settings and /torrents enforce 401 + CORS.
        let auth_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let auth_addr = auth_listener.local_addr().unwrap();
        let auth_settings = StreamSettings {
            username: "lampa".to_string(),
            password: "secret".to_string(),
            ..StreamSettings::default()
        };
        let auth_engine = StreamEngine::new(auth_addr.port(), None, true, auth_settings);
        let (auth_stop_tx, auth_stop_rx) = tokio::sync::watch::channel(false);
        let auth_eng_srv = Arc::clone(&auth_engine);
        tokio::spawn(async move {
            let _ = serve_http(auth_listener, auth_eng_srv, auth_stop_rx).await;
        });

        let (pub_echo_h, pub_echo_b) = http_req(
            auth_addr,
            &format!(
                "GET /echo HTTP/1.1\r\nHost: {auth_addr}\r\nOrigin: http://lampa.mx\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(pub_echo_h.contains("200 OK"));
        assert!(pub_echo_h.contains("Access-Control-Allow-Origin: http://lampa.mx"));
        assert_eq!(String::from_utf8_lossy(&pub_echo_b), "MatriX.152");

        let (unauth_h, _) = http_req(
            auth_addr,
            &format!(
                "GET /settings HTTP/1.1\r\nHost: {auth_addr}\r\nOrigin: http://lampa.mx\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(unauth_h.contains("401 Unauthorized"));
        assert!(unauth_h.contains("Access-Control-Allow-Origin: http://lampa.mx"));
        assert!(unauth_h.contains("Access-Control-Allow-Credentials: true"));

        let _ = auth_stop_tx.send(true);
        auth_engine.shutdown();
    }

    #[tokio::test]
    async fn lampa_magnet_add_then_get_resolves_file_stats_without_stream() {
        let payload = vec![0xABu8; 32 * 1024];
        let mut pieces_bytes = Vec::new();
        pieces_bytes.extend_from_slice(&crate::sha1::Sha1::digest(&payload));

        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BValue::Int(payload.len() as i64));
        info.insert(b"name".to_vec(), BValue::Bytes(b"lampa_movie.mkv".to_vec()));
        info.insert(b"piece length".to_vec(), BValue::Int(payload.len() as i64));
        info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_bytes));
        let mut root = BTreeMap::new();
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let meta = parse_torrent_bytes(&bencode::encode(&BValue::Dict(root))).unwrap();
        let hash_hex = meta.hash_hex.clone();

        let (seed_addr, _seed_stop) = spawn_mock_bt_seed(meta, vec![payload]).await;

        let tr_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tr_addr = tr_listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = tr_listener.accept().await {
                let mut buf = vec![0u8; 1024];
                let _ = s.read(&mut buf).await;
                let mut compact = Vec::new();
                if let SocketAddr::V4(v4) = seed_addr {
                    compact.extend_from_slice(&v4.ip().octets());
                    compact.extend_from_slice(&v4.port().to_be_bytes());
                }
                let mut d = BTreeMap::new();
                d.insert(b"interval".to_vec(), BValue::Int(60));
                d.insert(b"peers".to_vec(), BValue::Bytes(compact));
                let body = bencode::encode(&BValue::Dict(d));
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes()).await;
                let _ = s.write_all(&body).await;
            }
        });

        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let settings = StreamSettings {
            cache_size_mb: 4,
            enable_dht: false,
            connections_limit: 4,
            max_total_peers: 8,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(http_addr.port(), None, true, settings);
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let eng_srv = Arc::clone(&engine);
        tokio::spawn(async move {
            let _ = serve_http(http_listener, eng_srv, stop_rx).await;
        });

        let magnet = format!(
            "magnet:?xt=urn:btih:{hash_hex}&dn=lampa_movie.mkv&tr=http%3A%2F%2F{tr_addr}%2Fannounce"
        );
        let add_body = serde_json::json!({
            "action": "add",
            "link": magnet,
            "save_to_db": false
        })
        .to_string();
        let (add_h, add_b) = http_req(
            http_addr,
            &format!(
                "POST /torrents HTTP/1.1\r\nHost: {http_addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                add_body.len(),
                add_body
            ),
        )
        .await;
        assert!(add_h.contains("200 OK"));
        let add_v: Value = serde_json::from_slice(&add_b).unwrap();
        assert_ne!(add_v["stat"], 4, "magnet add must activate swarm: {add_v}");

        let get_body = serde_json::json!({
            "action": "get",
            "hash": hash_hex
        })
        .to_string();
        let (get_h, get_b) = http_req(
            http_addr,
            &format!(
                "POST /torrents HTTP/1.1\r\nHost: {http_addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                get_body.len(),
                get_body
            ),
        )
        .await;
        assert!(get_h.contains("200 OK"));
        let get_v: Value = serde_json::from_slice(&get_b).unwrap();
        assert_ne!(get_v["stat"], 4);
        assert_eq!(get_v["file_stats"][0]["path"], "lampa_movie.mkv");
        assert_eq!(get_v["files"][0]["path"], "lampa_movie.mkv");

        let _ = stop_tx.send(true);
        engine.shutdown();
    }
}
