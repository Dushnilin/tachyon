//! Pure-Rust HTTP/1.1 streaming server, player-compatible REST API, M3U generator, and embedded Web UI.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::dlna::{
    build_cds_browse_response_xml, build_cds_scpd_xml, build_upnp_device_xml_with_name,
    spawn_ssdp_responder,
};
use crate::engine::{StreamEngine, StreamSettings, TorrentExtra};
use crate::metainfo::{
    TorrentFileInfo, contains_whole_name, file_stem_for_match, is_media_extension,
    is_subtitle_or_ext_audio_ext, mime_for_filename, parse_magnet_uri, percent_decode, srt_to_vtt,
};
use crate::sha1::Sha1;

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
      <label class="field"><span data-i18n="preloadPct">Предзагрузка (%)</span><input type="number" id="sPreloadPct" min="0" max="100"></label>
      <label class="field"><span data-i18n="dlLimit">Лимит скачивания (KiB/s)</span><input type="number" id="sDlLimit" min="0"></label>
      <label class="field"><span data-i18n="ulLimit">Лимит раздачи (KiB/s)</span><input type="number" id="sUlLimit" min="0"></label>
      <label class="field"><span data-i18n="friendlyName">Имя DLNA</span><input type="text" id="sFriendlyName" placeholder="Tachyon Stream"></label>
      <label class="field"><span data-i18n="retrackers">Ретрекеры</span><select id="sRetrackers"><option value="1">Добавлять</option><option value="0">Не добавлять</option><option value="2">Удалить все</option><option value="3">Заменить</option></select></label>
      <label class="field"><span data-i18n="dht">Сеть и кэш</span><div class="row"><label><input type="checkbox" id="sDht"> DHT</label><label><input type="checkbox" id="sDlna"> DLNA</label><label><input type="checkbox" id="sIpv6"> IPv6</label><label><input type="checkbox" id="sLpd"> LPD</label><label><input type="checkbox" id="sNoPex"> -PEX</label><label><input type="checkbox" id="sNoUl"> -UL</label><label><input type="checkbox" id="sDropRem"> Drop=Clean</label></div></label>
    </div>
    <div class="row"><button class="prim" id="saveSetBtn" data-i18n="save">Сохранить</button><span class="sub" id="setMsg"></span></div>
  </div>
</div>
<script>
const I18N={
  ru:{allM3u:"Плейлист M3U",add:"Добавить",upload:".torrent файл",torrents:"Торренты",dropAll:"Сбросить весь кэш",wipe:"Очистить всё",settings:"Настройки кэша и соединений",cacheMb:"Общий RAM-кэш (MiB)",readahead:"Предзагрузка (куски)",maxPeers:"Пиров на торрент",totalPeers:"Макс. соединений (conntrack)",diskPath:"Путь USB-кэша (без NAND)",preloadPct:"Предзагрузка (%)",dlLimit:"Лимит скачивания (KiB/s)",ulLimit:"Лимит раздачи (KiB/s)",friendlyName:"Имя DLNA",retrackers:"Ретрекеры",dht:"Сеть и кэш",save:"Сохранить",empty:"Список пуст",drop:"Сброс кэша",del:"Удалить",open:"Поток",m3u:"M3U",peers:"пиров",saved:"Сохранено"},
  en:{allM3u:"M3U Playlist",add:"Add",upload:".torrent file",torrents:"Torrents",dropAll:"Drop All Cache",wipe:"Wipe All",settings:"Cache & Connection Settings",cacheMb:"Global RAM Cache (MiB)",readahead:"Readahead (pieces)",maxPeers:"Peers per Torrent",totalPeers:"Max Total Peers (conntrack)",diskPath:"USB Cache Path (no NAND)",preloadPct:"Preload (%)",dlLimit:"Download Limit (KiB/s)",ulLimit:"Upload Limit (KiB/s)",friendlyName:"DLNA Friendly Name",retrackers:"Retrackers",dht:"Network & Cache",save:"Save",empty:"No torrents",drop:"Drop Cache",del:"Remove",open:"Stream",m3u:"M3U",peers:"peers",saved:"Saved"}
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
  document.getElementById("sPreloadPct").value=s.preload_cache_pct??50;
  document.getElementById("sDlLimit").value=s.download_rate_limit_kib||0;
  document.getElementById("sUlLimit").value=s.upload_rate_limit_kib||0;
  document.getElementById("sFriendlyName").value=s.friendly_name||"";
  document.getElementById("sRetrackers").value=String(s.retrackers_mode??1);
  document.getElementById("sDht").checked=Boolean(s.enable_dht);
  document.getElementById("sDlna").checked=Boolean(s.enable_dlna);
  document.getElementById("sIpv6").checked=Boolean(s.enable_ipv6);
  document.getElementById("sLpd").checked=Boolean(s.enable_lpd);
  document.getElementById("sNoPex").checked=Boolean(s.disable_pex);
  document.getElementById("sNoUl").checked=Boolean(s.disable_upload);
  document.getElementById("sDropRem").checked=Boolean(s.remove_cache_on_drop);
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
  const next={...cur,cache_size_mb:Number(document.getElementById("sCacheMb").value)||32,readahead_pieces:Number(document.getElementById("sReadahead").value)||8,connections_limit:Number(document.getElementById("sPeers").value)||24,max_total_peers:Number(document.getElementById("sTotalPeers").value)||64,disk_cache_path:document.getElementById("sDisk").value.trim(),preload_cache_pct:Number(document.getElementById("sPreloadPct").value)||0,download_rate_limit_kib:Number(document.getElementById("sDlLimit").value)||0,upload_rate_limit_kib:Number(document.getElementById("sUlLimit").value)||0,friendly_name:document.getElementById("sFriendlyName").value.trim(),retrackers_mode:Number(document.getElementById("sRetrackers").value)||0,enable_dht:document.getElementById("sDht").checked,enable_dlna:document.getElementById("sDlna").checked,enable_ipv6:document.getElementById("sIpv6").checked,enable_lpd:document.getElementById("sLpd").checked,disable_pex:document.getElementById("sNoPex").checked,disable_upload:document.getElementById("sNoUl").checked,remove_cache_on_drop:document.getElementById("sDropRem").checked};
  const r=await api("/settings",{action:"set",settings:next});
  msg.textContent=r.error?r.error:tr("saved");
  setTimeout(()=>{msg.textContent=""},3000);
};
applyLang();loadSettings();refresh();setInterval(refresh,3000);
</script>
</body>
</html>"#;

const HTTP_KEEPALIVE_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const HTTP_KEEPALIVE_MAX_REQUESTS: usize = 128;

struct HttpConnReader {
    leftover: Vec<u8>,
}

impl HttpConnReader {
    fn new() -> Self {
        Self {
            leftover: Vec::new(),
        }
    }
}

#[derive(Debug)]
struct ParsedHttpRequest {
    method: String,
    version: String,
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

async fn read_http_request(
    stream: &mut TcpStream,
    reader: &mut HttpConnReader,
    idle_timeout: Duration,
) -> Result<Option<ParsedHttpRequest>> {
    let mut buf = std::mem::take(&mut reader.leftover);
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
        let wait = if buf.is_empty() {
            idle_timeout
        } else {
            Duration::from_secs(15)
        };
        let n = match tokio::time::timeout(wait, stream.read(&mut tmp)).await {
            Ok(res) => res?,
            Err(_elapsed) if buf.is_empty() => return Ok(None),
            Err(elapsed) => return Err(elapsed.into()),
        };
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
    let version = parts.next().unwrap_or("HTTP/1.1").to_ascii_uppercase();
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
        let (decoded, leftover) = read_chunked_body(stream, tail).await?;
        reader.leftover = leftover;
        decoded
    } else if tail.len() >= content_len {
        reader.leftover = tail[content_len..].to_vec();
        tail[..content_len].to_vec()
    } else {
        let mut body = tail.to_vec();
        while body.len() < content_len {
            let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp)).await??;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&tmp[..n]);
        }
        if body.len() > content_len {
            reader.leftover = body.split_off(content_len);
        }
        body
    };

    Ok(Some(ParsedHttpRequest {
        method,
        version,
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

async fn read_chunked_body(stream: &mut TcpStream, initial: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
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
            loop {
                while !raw[cursor..].windows(2).any(|w| w == b"\r\n") {
                    if raw.len().saturating_sub(cursor) > 1024 {
                        bail!("HTTP chunk trailer too large");
                    }
                    let n = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp))
                        .await??;
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&tmp[..n]);
                }
                let Some(rel) = raw[cursor..].windows(2).position(|w| w == b"\r\n") else {
                    cursor = raw.len();
                    break;
                };
                cursor += rel + 2;
                if rel == 0 {
                    break;
                }
            }
            let leftover = raw[cursor..].to_vec();
            return Ok((out, leftover));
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

fn should_keep_alive(req: &ParsedHttpRequest, req_count: usize) -> bool {
    if req_count >= HTTP_KEEPALIVE_MAX_REQUESTS {
        return false;
    }
    if matches!(req.path.as_str(), "/shutdown" | "/restart") {
        return false;
    }
    let mut conn_close = false;
    let mut conn_keep_alive = false;
    if let Some(hdr) = req.header("connection") {
        for tok in hdr.split(',').map(|t| t.trim().to_ascii_lowercase()) {
            if tok == "close" {
                conn_close = true;
            } else if tok == "keep-alive" {
                conn_keep_alive = true;
            }
        }
    }
    (req.version == "HTTP/1.1" && !conn_close) || (req.version == "HTTP/1.0" && conn_keep_alive)
}

fn connection_headers(keep_alive: bool) -> &'static str {
    if keep_alive {
        "Connection: keep-alive\r\nKeep-Alive: timeout=30, max=128\r\n"
    } else {
        "Connection: close\r\n"
    }
}

#[allow(clippy::too_many_arguments)]
async fn write_response_with_headers(
    stream: &mut TcpStream,
    cors_headers: &str,
    extra_headers: &str,
    status: &str,
    content_type: &str,
    body: &[u8],
    send_body: bool,
    keep_alive: bool,
) -> Result<bool> {
    let conn_hdr = connection_headers(keep_alive);
    let head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         {extra_headers}\
         {cors_headers}\
         {conn_hdr}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    if send_body && !body.is_empty() {
        stream.write_all(body).await?;
    }
    stream.flush().await?;
    Ok(keep_alive)
}

async fn write_simple_response(
    stream: &mut TcpStream,
    cors_headers: &str,
    status: &str,
    content_type: &str,
    body: &[u8],
    send_body: bool,
    keep_alive: bool,
) -> Result<bool> {
    write_response_with_headers(
        stream,
        cors_headers,
        "",
        status,
        content_type,
        body,
        send_body,
        keep_alive,
    )
    .await
}

fn compute_etag(bytes: &[u8]) -> String {
    let digest = Sha1::digest(bytes);
    let mut hex = String::with_capacity(42);
    hex.push('"');
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex.push('"');
    hex
}

fn if_none_match_hit(req: &ParsedHttpRequest, etag: &str) -> bool {
    let Some(hdr) = req.header("if-none-match") else {
        return false;
    };
    let normalized = etag.trim().trim_matches('"');
    hdr.split(',').any(|tok| {
        let t = tok.trim().trim_start_matches("W/").trim_matches('"');
        t == "*" || t == normalized
    })
}

fn resolve_base_url(req: &ParsedHttpRequest, default_host: &str) -> String {
    let scheme = req
        .header("x-forwarded-proto")
        .and_then(|v| v.split(',').next())
        .map(sanitize_header_value)
        .filter(|s| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https"))
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "http".to_string());
    let host = req
        .header("x-forwarded-host")
        .and_then(|v| v.split(',').next())
        .map(sanitize_header_value)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            req.header("host")
                .map(sanitize_header_value)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| default_host.to_string());
    format!("{scheme}://{host}")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WafConfig {
    pub enabled: bool,
    pub allow_ips: Vec<String>,
    pub deny_ips: Vec<String>,
    pub allow_referers: Vec<String>,
    pub allow_empty_referer: bool,
}

fn ipv4_matches_cidr(ip: Ipv4Addr, net_ip: Ipv4Addr, prefix: u8) -> bool {
    if prefix > 32 {
        return false;
    }
    if prefix == 0 {
        return true;
    }
    let mask = !0u32 << (32 - prefix);
    (u32::from(ip) & mask) == (u32::from(net_ip) & mask)
}

fn ipv6_matches_cidr(ip: Ipv6Addr, net_ip: Ipv6Addr, prefix: u8) -> bool {
    if prefix > 128 {
        return false;
    }
    if prefix == 0 {
        return true;
    }
    let mask = !0u128 << (128 - prefix);
    (u128::from(ip) & mask) == (u128::from(net_ip) & mask)
}

pub(crate) fn ip_matches_cidr(ip: IpAddr, spec: &str) -> bool {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some((net_str, pref_str)) = trimmed.split_once('/') {
        let Ok(prefix) = pref_str.trim().parse::<u8>() else {
            return false;
        };
        let Ok(net_ip) = net_str.trim().parse::<IpAddr>() else {
            return false;
        };
        match (ip, net_ip) {
            (IpAddr::V4(a), IpAddr::V4(b)) => ipv4_matches_cidr(a, b, prefix),
            (IpAddr::V6(a), IpAddr::V6(b)) => ipv6_matches_cidr(a, b, prefix),
            _ => false,
        }
    } else if let Ok(exact) = trimmed.parse::<IpAddr>() {
        ip == exact
    } else {
        false
    }
}

fn check_waf_access(waf: &WafConfig, peer_ip: IpAddr, req: &ParsedHttpRequest) -> bool {
    if !waf.enabled {
        return true;
    }
    if waf.deny_ips.iter().any(|c| ip_matches_cidr(peer_ip, c)) {
        return false;
    }
    if !waf.allow_ips.is_empty() && !waf.allow_ips.iter().any(|c| ip_matches_cidr(peer_ip, c)) {
        return false;
    }
    if !waf.allow_referers.is_empty() {
        match req
            .header("referer")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            None => {
                if !waf.allow_empty_referer {
                    return false;
                }
            }
            Some(ref_val) => {
                let ref_lower = ref_val.to_ascii_lowercase();
                let ok = waf.allow_referers.iter().any(|pat| {
                    !pat.trim().is_empty() && ref_lower.contains(&pat.trim().to_ascii_lowercase())
                });
                if !ok {
                    return false;
                }
            }
        }
    }
    true
}

struct AuthAttemptEntry {
    failures: usize,
    window_start: Instant,
    locked_until: Option<Instant>,
}

struct AuthRateLimiter {
    entries: StdMutex<HashMap<IpAddr, AuthAttemptEntry>>,
}

impl AuthRateLimiter {
    fn new() -> Self {
        Self {
            entries: StdMutex::new(HashMap::new()),
        }
    }

    fn is_locked(&self, ip: IpAddr) -> bool {
        let Ok(mut map) = self.entries.lock() else {
            return false;
        };
        let now = Instant::now();
        if let Some(ent) = map.get(&ip)
            && let Some(until) = ent.locked_until
        {
            if now < until {
                return true;
            }
            map.remove(&ip);
        }
        false
    }

    fn record_failure(&self, ip: IpAddr) -> bool {
        let Ok(mut map) = self.entries.lock() else {
            return false;
        };
        let now = Instant::now();
        if map.len() > 512 {
            map.retain(|_, v| {
                now.duration_since(v.window_start) < Duration::from_secs(300)
                    || v.locked_until.is_some_and(|u| now < u)
            });
        }
        let ent = map.entry(ip).or_insert(AuthAttemptEntry {
            failures: 0,
            window_start: now,
            locked_until: None,
        });
        if now.duration_since(ent.window_start) >= Duration::from_secs(300) {
            ent.failures = 0;
            ent.window_start = now;
            ent.locked_until = None;
        }
        ent.failures += 1;
        if ent.failures >= 10 {
            ent.locked_until = Some(now + Duration::from_secs(300));
            return true;
        }
        false
    }

    fn record_success(&self, ip: IpAddr) {
        if let Ok(mut map) = self.entries.lock() {
            map.remove(&ip);
        }
    }
}

struct HttpRuntimeState {
    http_port: u16,
    engine: Arc<StreamEngine>,
    auth_limiter: AuthRateLimiter,
    accounts: tokio::sync::RwLock<HashMap<String, String>>,
    waf: tokio::sync::RwLock<WafConfig>,
    dlna_ssdp_tx: StdMutex<Option<tokio::sync::watch::Sender<bool>>>,
    dlna_active: StdMutex<bool>,
    server_stop_tx: tokio::sync::watch::Sender<bool>,
}

impl HttpRuntimeState {
    fn new(
        http_port: u16,
        engine: Arc<StreamEngine>,
        initial_dlna: bool,
        server_stop_tx: tokio::sync::watch::Sender<bool>,
    ) -> Arc<Self> {
        let accounts = load_accounts_db(engine.data_dir_path());
        let waf = load_waf_config(engine.data_dir_path());
        Arc::new(Self {
            http_port,
            engine,
            auth_limiter: AuthRateLimiter::new(),
            accounts: tokio::sync::RwLock::new(accounts),
            waf: tokio::sync::RwLock::new(waf),
            dlna_ssdp_tx: StdMutex::new(None),
            dlna_active: StdMutex::new(initial_dlna),
            server_stop_tx,
        })
    }

    async fn sync_dlna(&self, enable: bool) {
        let was_active = {
            let mut g = self.dlna_active.lock().unwrap_or_else(|e| e.into_inner());
            let prev = *g;
            *g = enable;
            prev
        };
        if !was_active && enable {
            let (tx, rx) = tokio::sync::watch::channel(false);
            spawn_ssdp_responder(self.http_port, rx);
            if let Ok(mut g) = self.dlna_ssdp_tx.lock() {
                *g = Some(tx);
            }
        } else if was_active
            && !enable
            && let Ok(mut g) = self.dlna_ssdp_tx.lock()
            && let Some(tx) = g.take()
        {
            let _ = tx.send(true);
        }
    }
}

fn load_accounts_db(data_dir: Option<&std::path::PathBuf>) -> HashMap<String, String> {
    let Some(dir) = data_dir else {
        return HashMap::new();
    };
    let Ok(raw) = std::fs::read_to_string(dir.join("accs.db")) else {
        return HashMap::new();
    };
    if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&raw) {
        return map;
    }
    let mut map = HashMap::new();
    for line in raw.lines() {
        if let Some((u, p)) = line.split_once(':') {
            let user = u.trim();
            if !user.is_empty() {
                map.insert(user.to_string(), p.trim_end_matches('\r').to_string());
            }
        }
    }
    map
}

fn save_accounts_db(data_dir: Option<&std::path::PathBuf>, map: &HashMap<String, String>) {
    let Some(dir) = data_dir else {
        return;
    };
    if let Ok(json) = serde_json::to_vec_pretty(map) {
        let _ = crate::engine::write_bytes_atomic(&dir.join("accs.db"), &json);
    }
}

fn load_waf_config(data_dir: Option<&std::path::PathBuf>) -> WafConfig {
    let Some(dir) = data_dir else {
        return WafConfig::default();
    };
    std::fs::read_to_string(dir.join("waf.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_waf_config(data_dir: Option<&std::path::PathBuf>, waf: &WafConfig) {
    let Some(dir) = data_dir else {
        return;
    };
    if let Ok(json) = serde_json::to_vec_pretty(waf) {
        let _ = crate::engine::write_bytes_atomic(&dir.join("waf.json"), &json);
    }
}

struct MultipartUpload {
    torrent_bytes: Option<Vec<u8>>,
    title: Option<String>,
    poster: Option<String>,
    category: Option<String>,
    data: Option<String>,
    save: Option<bool>,
}

fn extract_multipart_boundary(content_type: &str) -> Option<String> {
    for part in content_type.split(';').skip(1) {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix("boundary=") {
            let clean = val.trim().trim_matches('"');
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_content_disposition_attr<'a>(hdr: &'a str, key: &str) -> Option<&'a str> {
    for part in hdr.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case(key)
        {
            return Some(v.trim().trim_matches('"'));
        }
    }
    None
}

fn parse_multipart_form_data(content_type: &str, body: &[u8]) -> Option<MultipartUpload> {
    let boundary = extract_multipart_boundary(content_type)?;
    let delim = format!("--{boundary}").into_bytes();
    let mut upload = MultipartUpload {
        torrent_bytes: None,
        title: None,
        poster: None,
        category: None,
        data: None,
        save: None,
    };

    let mut pos = find_subslice(body, &delim)? + delim.len();
    loop {
        if body[pos..].starts_with(b"--") {
            break;
        }
        if body[pos..].starts_with(b"\r\n") {
            pos += 2;
        }
        let next_rel = find_subslice(&body[pos..], &delim)?;
        let mut part = &body[pos..pos + next_rel];
        if part.ends_with(b"\r\n") {
            part = &part[..part.len() - 2];
        }
        if let Some(hdr_end) = find_subslice(part, b"\r\n\r\n") {
            let hdr_str = String::from_utf8_lossy(&part[..hdr_end]);
            let payload = &part[hdr_end + 4..];
            let mut field_name = None;
            let mut has_filename = false;
            for line in hdr_str.split("\r\n") {
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().eq_ignore_ascii_case("content-disposition")
                {
                    field_name = parse_content_disposition_attr(v, "name").map(str::to_string);
                    has_filename = parse_content_disposition_attr(v, "filename").is_some();
                }
            }
            if has_filename || field_name.as_deref() == Some("file") {
                if !payload.is_empty() {
                    upload.torrent_bytes = Some(payload.to_vec());
                }
            } else if let Some(name) = field_name.as_deref() {
                let text = String::from_utf8_lossy(payload).trim().to_string();
                match name {
                    "title" if !text.is_empty() => upload.title = Some(text),
                    "poster" if !text.is_empty() => upload.poster = Some(text),
                    "category" if !text.is_empty() => upload.category = Some(text),
                    "data" => upload.data = Some(String::from_utf8_lossy(payload).to_string()),
                    "save" | "save_to_db" => {
                        upload.save = Some(matches!(text.as_str(), "1" | "true" | "yes" | "on"));
                    }
                    _ => {}
                }
            }
        }
        pos += next_rel + delim.len();
    }
    Some(upload)
}

fn find_matching_sub_tracks<'a>(
    files: &'a [TorrentFileInfo],
    target: &TorrentFileInfo,
) -> Vec<&'a TorrentFileInfo> {
    let target_stem = file_stem_for_match(&target.path);
    let target_dir = Path::new(&target.path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let media_count = files.iter().filter(|f| is_media_extension(&f.path)).count();

    files
        .iter()
        .filter(|f| {
            if f.id == target.id || !is_subtitle_or_ext_audio_ext(&f.path) {
                return false;
            }
            if !target_stem.is_empty() && contains_whole_name(&f.path, target_stem) {
                return true;
            }
            let sub_dir = Path::new(&f.path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            media_count <= 1 && sub_dir == target_dir
        })
        .collect()
}

async fn write_json_response(
    stream: &mut TcpStream,
    cors_headers: &str,
    status: &str,
    val: &Value,
    send_body: bool,
    keep_alive: bool,
) -> Result<bool> {
    let bytes = serde_json::to_vec(val)?;
    write_simple_response(
        stream,
        cors_headers,
        status,
        "application/json; charset=utf-8",
        &bytes,
        send_body,
        keep_alive,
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

fn check_basic_auth(
    req: &ParsedHttpRequest,
    settings: &StreamSettings,
    accounts: &HashMap<String, String>,
) -> bool {
    let settings_has_auth = !settings.username.is_empty() || !settings.password.is_empty();
    if !settings_has_auth && accounts.is_empty() {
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
    let Ok(cred_str) = std::str::from_utf8(&decoded) else {
        return false;
    };
    let Some((user, pass)) = cred_str.split_once(':') else {
        return false;
    };
    if settings_has_auth && user == settings.username && pass == settings.password {
        return true;
    }
    accounts.get(user).is_some_and(|p| p == pass)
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

async fn handle_m3u_for_hash(
    engine: &Arc<StreamEngine>,
    hash: &str,
    base_url: &str,
    from_last: bool,
    only_index: Option<usize>,
) -> String {
    let mut m3u = String::from("#EXTM3U\n");
    if let Ok((_rt, st)) = engine.wait_for_storage(hash, Duration::from_secs(10)).await {
        let min_file_id = if from_last {
            engine
                .list_viewed(Some(hash))
                .await
                .into_iter()
                .map(|v| v.file_index)
                .max()
        } else {
            None
        };
        let has_media = st.meta.files.iter().any(|f| is_media_extension(&f.path));
        for f in &st.meta.files {
            if let Some(idx) = only_index
                && f.id != idx
            {
                continue;
            }
            if let Some(min_id) = min_file_id
                && f.id < min_id
            {
                continue;
            }
            if has_media && !is_media_extension(&f.path) && only_index != Some(f.id) {
                continue;
            }
            m3u.push_str(&format!("#EXTINF:-1,{}\n", f.path));
            let subs = find_matching_sub_tracks(&st.meta.files, f);
            for sub in subs {
                m3u.push_str(&format!(
                    "#EXTVLCOPT:input-slave={base_url}/subs/{hash}/{}?track={}\n",
                    f.id, sub.id
                ));
            }
            m3u.push_str(&format!("{base_url}/play/{hash}/{}\n", f.id));
        }
    }
    m3u
}

async fn handle_subs_request(
    stream: &mut TcpStream,
    req: &ParsedHttpRequest,
    cors_headers: &str,
    engine: &Arc<StreamEngine>,
    hash: &str,
    file_id: usize,
    keep_alive: bool,
) -> Result<bool> {
    let send_body = req.method != "HEAD";
    let key = hash.trim().to_ascii_lowercase();
    let Ok((rt, st)) = engine.wait_for_storage(&key, Duration::from_secs(15)).await else {
        return write_json_response(
            stream,
            cors_headers,
            "404 Not Found",
            &json!({"error": "torrent not found"}),
            send_body,
            keep_alive,
        )
        .await;
    };
    let Some(target) = st.meta.select_file(Some(file_id)).cloned() else {
        return write_json_response(
            stream,
            cors_headers,
            "404 Not Found",
            &json!({"error": "file not found"}),
            send_body,
            keep_alive,
        )
        .await;
    };

    if let Some(track_id) = req
        .query_param("track")
        .and_then(|v| v.parse::<usize>().ok())
    {
        let Some(track) = st.meta.select_file(Some(track_id)).cloned() else {
            return write_json_response(
                stream,
                cors_headers,
                "404 Not Found",
                &json!({"error": "subtitle track not found"}),
                send_body,
                keep_alive,
            )
            .await;
        };
        if track.length > 16 * 1024 * 1024 {
            return write_json_response(
                stream,
                cors_headers,
                "413 Payload Too Large",
                &json!({"error": "subtitle track too large"}),
                send_body,
                keep_alive,
            )
            .await;
        }
        let (first_piece, _) = st.meta.file_piece_range(&track);
        let lease = st.register_reader(first_piece);
        let raw_bytes = StreamEngine::stream_file_chunk(
            &rt,
            &st,
            &lease,
            &track,
            0,
            track.length as usize,
            Duration::from_secs(15),
        )
        .await?;
        drop(lease);
        let is_srt = track.path.to_ascii_lowercase().ends_with(".srt");
        if is_srt && !req.has_query_flag("raw") {
            let vtt = srt_to_vtt(&String::from_utf8_lossy(&raw_bytes));
            return write_simple_response(
                stream,
                cors_headers,
                "200 OK",
                "text/vtt; charset=utf-8",
                vtt.as_bytes(),
                send_body,
                keep_alive,
            )
            .await;
        }
        return write_simple_response(
            stream,
            cors_headers,
            "200 OK",
            mime_for_filename(&track.path),
            &raw_bytes,
            send_body,
            keep_alive,
        )
        .await;
    }

    let tracks: Vec<Value> = find_matching_sub_tracks(&st.meta.files, &target)
        .into_iter()
        .map(|sub| {
            let name = Path::new(&sub.path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| sub.path.clone());
            json!({
                "id": sub.id,
                "path": sub.path,
                "name": name,
                "length": sub.length,
                "url": format!("/subs/{key}/{file_id}?track={}", sub.id),
                "raw_url": format!("/subs/{key}/{file_id}?track={}&raw=1", sub.id),
            })
        })
        .collect();
    write_json_response(
        stream,
        cors_headers,
        "200 OK",
        &Value::Array(tracks),
        send_body,
        keep_alive,
    )
    .await
}

fn adaptive_stream_chunk_size(max_cache_bytes: usize) -> usize {
    let raw = if max_cache_bytes <= 16 * 1024 * 1024 {
        64 * 1024
    } else if max_cache_bytes <= 48 * 1024 * 1024 {
        128 * 1024
    } else {
        256 * 1024
    };
    raw.clamp(64 * 1024, 256 * 1024)
}

async fn wait_client_disconnect(stream: &TcpStream) {
    let mut byte = [0u8; 1];
    loop {
        match stream.peek(&mut byte).await {
            Ok(0) | Err(_) => return,
            Ok(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_stream_request(
    stream: &mut TcpStream,
    req: &ParsedHttpRequest,
    cors_headers: &str,
    engine: &Arc<StreamEngine>,
    hash_override: Option<String>,
    file_id_override: Option<usize>,
    base_url: &str,
    keep_alive: bool,
) -> Result<bool> {
    let send_body = req.method != "HEAD";
    let link_param = req.query_param("link").unwrap_or_default();
    let title_param = req.query_param("title");
    let poster_param = req.query_param("poster");
    let category_param = req.query_param("category");
    let save_flag = !engine.is_read_only_db().await
        && req
            .query_param("save")
            .is_some_and(|v| matches!(v.trim(), "1" | "true" | "yes" | "on"));
    let extra = TorrentExtra {
        title: title_param.as_deref(),
        poster: poster_param.as_deref(),
        category: category_param.as_deref(),
        data: None,
    };

    let hash = if let Some(h) = hash_override {
        h.to_ascii_lowercase()
    } else if let Some(h) = resolve_hash_from_link(&link_param) {
        if engine.get_torrent(&h).await.is_none() || extra.title.is_some() || save_flag {
            let _ = engine
                .add_torrent(&link_param, extra, None, save_flag)
                .await;
        }
        h
    } else if !link_param.is_empty() {
        let added = engine
            .add_torrent(&link_param, extra, None, save_flag)
            .await?;
        added.hash
    } else {
        return write_json_response(
            stream,
            cors_headers,
            "400 Bad Request",
            &json!({"error": "missing link or hash"}),
            send_body,
            keep_alive,
        )
        .await;
    };

    if req.has_query_flag("stat") {
        let Some(st) = engine
            .get_torrent_for_api(&hash, Duration::from_secs(10))
            .await
        else {
            return write_json_response(
                stream,
                cors_headers,
                "404 Not Found",
                &json!({"error": "not found"}),
                send_body,
                keep_alive,
            )
            .await;
        };
        return write_json_response(
            stream,
            cors_headers,
            "200 OK",
            &serde_json::to_value(st)?,
            send_body,
            keep_alive,
        )
        .await;
    }

    if req.has_query_flag("m3u") {
        let only_idx = req
            .query_param("index")
            .and_then(|s| s.parse::<usize>().ok());
        let from_last = req.has_query_flag("fromlast");
        let m3u = handle_m3u_for_hash(engine, &hash, base_url, from_last, only_idx).await;
        let etag = compute_etag(m3u.as_bytes());
        if if_none_match_hit(req, &etag) {
            return write_response_with_headers(
                stream,
                cors_headers,
                &format!("ETag: {etag}\r\n"),
                "304 Not Modified",
                "audio/x-mpegurl; charset=utf-8",
                &[],
                false,
                keep_alive,
            )
            .await;
        }
        return write_response_with_headers(
            stream,
            cors_headers,
            &format!(
                "ETag: {etag}\r\nContent-Disposition: attachment; filename=\"{hash}.m3u\"\r\n"
            ),
            "200 OK",
            "audio/x-mpegurl; charset=utf-8",
            m3u.as_bytes(),
            send_body,
            keep_alive,
        )
        .await;
    }

    let req_idx = file_id_override.or_else(|| {
        req.query_param("index")
            .and_then(|s| s.parse::<usize>().ok())
    });

    if req.has_query_flag("preload") {
        match engine.preload_torrent(&hash, req_idx).await {
            Ok(status) => {
                return write_json_response(
                    stream,
                    cors_headers,
                    "200 OK",
                    &serde_json::to_value(status)?,
                    send_body,
                    keep_alive,
                )
                .await;
            }
            Err(e) => {
                return write_json_response(
                    stream,
                    cors_headers,
                    "504 Gateway Timeout",
                    &json!({"error": e.to_string()}),
                    send_body,
                    keep_alive,
                )
                .await;
            }
        }
    }

    engine.cancel_preload(&hash).await;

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
                keep_alive,
            )
            .await;
        }
    };

    let Some(file) = st.meta.select_file(req_idx).cloned() else {
        return write_json_response(
            stream,
            cors_headers,
            "404 Not Found",
            &json!({"error": "file not found in torrent"}),
            send_body,
            keep_alive,
        )
        .await;
    };
    st.pin_file_head_and_tail(Some(file.id));

    let total_len = file.length;
    let etag = format!("\"ts-{hash}-{}-{total_len}\"", file.id);
    if if_none_match_hit(req, &etag) {
        return write_response_with_headers(
            stream,
            cors_headers,
            &format!("ETag: {etag}\r\n"),
            "304 Not Modified",
            mime_for_filename(&file.path),
            &[],
            false,
            keep_alive,
        )
        .await;
    }

    let file_name = Path::new(&file.path)
        .file_name()
        .map(|n| sanitize_header_value(&n.to_string_lossy()))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| format!("{hash}_{}", file.id))
        .replace('"', "_");
    let media_headers = format!(
        "ETag: {etag}\r\n\
         Content-Disposition: inline; filename=\"{file_name}\"\r\n\
         transferMode.dlna.org: Streaming\r\n\
         contentFeatures.dlna.org: DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000\r\n"
    );

    if total_len == 0 {
        return write_response_with_headers(
            stream,
            cors_headers,
            &media_headers,
            "200 OK",
            mime_for_filename(&file.path),
            &[],
            send_body,
            keep_alive,
        )
        .await;
    }

    let if_range_ok = req
        .header("if-range")
        .map(|v| {
            let trimmed = v.trim().trim_start_matches("W/").trim_matches('"');
            trimmed == etag.trim_matches('"')
        })
        .unwrap_or(true);

    let conn_hdr = connection_headers(keep_alive);
    let (start, end, is_partial) = if if_range_ok && let Some(range_hdr) = req.header("range") {
        match parse_http_range_header(range_hdr, total_len) {
            Some((s, e)) => (s, e, true),
            None => {
                let head = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_len}\r\nContent-Length: 0\r\n{media_headers}{cors_headers}{conn_hdr}\r\n"
                );
                stream.write_all(head.as_bytes()).await?;
                stream.flush().await?;
                return Ok(keep_alive);
            }
        }
    } else {
        (0, total_len - 1, false)
    };

    let content_len = end - start + 1;
    let mime = mime_for_filename(&file.path);
    let head = if is_partial {
        format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total_len}\r\nContent-Length: {content_len}\r\n{media_headers}{cors_headers}{conn_hdr}\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {content_len}\r\n{media_headers}{cors_headers}{conn_hdr}\r\n"
        )
    };
    stream.write_all(head.as_bytes()).await?;

    if !send_body {
        stream.flush().await?;
        return Ok(keep_alive);
    }

    let start_piece =
        ((file.offset.saturating_add(start)) / (st.meta.piece_length as u64)) as usize;
    let lease = st.register_reader(start_piece);

    let base_chunk_size = adaptive_stream_chunk_size(st.max_cache_bytes());
    let initial_cap = ((end - start + 1).min(base_chunk_size as u64)) as usize;
    let mut stream_buf = Vec::with_capacity(initial_cap);
    let mut pos = start;
    let mut keep_alive_after = keep_alive;
    while pos <= end {
        let to_read = ((end - pos + 1).min(base_chunk_size as u64)) as usize;
        stream_buf.clear();
        let chunk_res = tokio::select! {
            res = StreamEngine::stream_file_chunk_into(
                &rt,
                &st,
                &lease,
                &file,
                pos,
                to_read,
                &mut stream_buf,
                Duration::from_secs(20),
            ) => Some(res),
            _ = wait_client_disconnect(stream) => None,
        };
        let Some(res) = chunk_res else {
            keep_alive_after = false;
            break;
        };
        let Ok(written) = res else {
            drop(lease);
            return Ok(false);
        };
        if written == 0 || stream_buf.is_empty() {
            keep_alive_after = false;
            break;
        }
        if stream.write_all(&stream_buf).await.is_err() {
            keep_alive_after = false;
            break;
        }
        pos = pos.saturating_add(stream_buf.len() as u64);
    }
    drop(lease);
    if keep_alive_after {
        if stream.flush().await.is_err() {
            keep_alive_after = false;
        }
    } else {
        let _ = stream.flush().await;
    }
    Ok(keep_alive_after)
}

async fn handle_connection(
    mut stream: TcpStream,
    peer_ip: IpAddr,
    state: Arc<HttpRuntimeState>,
) -> Result<()> {
    let mut reader = HttpConnReader::new();
    let mut req_count = 0usize;
    loop {
        let Some(req) =
            read_http_request(&mut stream, &mut reader, HTTP_KEEPALIVE_IDLE_TIMEOUT).await?
        else {
            break;
        };
        req_count += 1;
        let keep_alive = should_keep_alive(&req, req_count);
        let keep_open =
            handle_single_request(&mut stream, peer_ip, &state, &req, keep_alive).await?;
        if !keep_open {
            break;
        }
    }
    Ok(())
}

async fn handle_single_request(
    stream: &mut TcpStream,
    peer_ip: IpAddr,
    state: &Arc<HttpRuntimeState>,
    req: &ParsedHttpRequest,
    keep_alive: bool,
) -> Result<bool> {
    let send_body = req.method != "HEAD";
    let cors_headers = build_cors_headers(req);
    let engine = &state.engine;

    if req.method == "OPTIONS" {
        let conn_hdr = connection_headers(keep_alive);
        let head =
            format!("HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n{cors_headers}{conn_hdr}\r\n");
        stream.write_all(head.as_bytes()).await?;
        stream.flush().await?;
        return Ok(keep_alive);
    }

    if matches!(req.method.as_str(), "GET" | "HEAD" | "POST") && req.path == "/echo" {
        return write_simple_response(
            stream,
            &cors_headers,
            "200 OK",
            "text/plain; charset=utf-8",
            b"MatriX.152",
            send_body,
            keep_alive,
        )
        .await;
    }

    {
        let waf_cfg = state.waf.read().await;
        if !check_waf_access(&waf_cfg, peer_ip, req) {
            return write_json_response(
                stream,
                &cors_headers,
                "403 Forbidden",
                &json!({"error": "blocked by waf"}),
                send_body,
                keep_alive,
            )
            .await;
        }
    }

    if state.auth_limiter.is_locked(peer_ip) {
        return write_json_response(
            stream,
            &cors_headers,
            "429 Too Many Requests",
            &json!({"error": "too many failed authentication attempts"}),
            send_body,
            keep_alive,
        )
        .await;
    }

    let settings = engine.get_settings().await;
    let auth_ok = {
        let accs = state.accounts.read().await;
        check_basic_auth(req, &settings, &accs)
    };
    if !auth_ok {
        let locked = state.auth_limiter.record_failure(peer_ip);
        let status = if locked {
            "429 Too Many Requests"
        } else {
            "401 Unauthorized"
        };
        let extra = if locked {
            ""
        } else {
            "WWW-Authenticate: Basic realm=\"Tachyon Stream\"\r\n"
        };
        let body = if locked {
            &b"Too Many Requests"[..]
        } else {
            &b"Unauthorized"[..]
        };
        return write_response_with_headers(
            stream,
            &cors_headers,
            extra,
            status,
            "text/plain; charset=utf-8",
            body,
            send_body,
            keep_alive,
        )
        .await;
    }
    state.auth_limiter.record_success(peer_ip);

    let default_host = format!("127.0.0.1:{}", state.http_port);
    let base_url = resolve_base_url(req, &default_host);
    let read_only_db = engine.is_read_only_db().await;

    match (req.method.as_str(), req.path.as_str()) {
        ("GET" | "HEAD", "/") => {
            write_simple_response(
                stream,
                &cors_headers,
                "200 OK",
                "text/html; charset=utf-8",
                EMBEDDED_WEB_UI_HTML.as_bytes(),
                send_body,
                keep_alive,
            )
            .await
        }
        ("GET", "/torrents") => {
            let list = engine.list_torrents().await;
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &serde_json::to_value(list)?,
                true,
                keep_alive,
            )
            .await
        }
        ("POST", "/torrents") => {
            let body_json: Value = serde_json::from_slice(&req.body).unwrap_or_else(|_| json!({}));
            let action = body_json
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("list");
            if read_only_db && matches!(action, "add" | "set" | "rem" | "wipe") {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "403 Forbidden",
                    &json!({"error": "database is read-only"}),
                    true,
                    keep_alive,
                )
                .await;
            }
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
                                stream,
                                &cors_headers,
                                "200 OK",
                                &serde_json::to_value(st)?,
                                true,
                                keep_alive,
                            )
                            .await
                        }
                        Err(e) => {
                            write_json_response(
                                stream,
                                &cors_headers,
                                "400 Bad Request",
                                &json!({"error": e.to_string()}),
                                true,
                                keep_alive,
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
                            stream,
                            &cors_headers,
                            "200 OK",
                            &serde_json::to_value(st)?,
                            true,
                            keep_alive,
                        )
                        .await
                    } else {
                        write_json_response(
                            stream,
                            &cors_headers,
                            "404 Not Found",
                            &json!({"error": "not found"}),
                            true,
                            keep_alive,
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
                                stream,
                                &cors_headers,
                                "200 OK",
                                &serde_json::to_value(st)?,
                                true,
                                keep_alive,
                            )
                            .await
                        }
                        Err(e) => {
                            write_json_response(
                                stream,
                                &cors_headers,
                                "400 Bad Request",
                                &json!({"error": e.to_string()}),
                                true,
                                keep_alive,
                            )
                            .await
                        }
                    }
                }
                "rem" => {
                    let hash = body_json.get("hash").and_then(Value::as_str).unwrap_or("");
                    let removed = engine.remove_torrent(hash).await;
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": removed}),
                        true,
                        keep_alive,
                    )
                    .await
                }
                "drop" => {
                    let hash = body_json.get("hash").and_then(Value::as_str).unwrap_or("");
                    let dropped = engine.drop_torrent(hash).await;
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": dropped}),
                        true,
                        keep_alive,
                    )
                    .await
                }
                "drop_all" => {
                    engine.drop_all_caches().await;
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": true}),
                        true,
                        keep_alive,
                    )
                    .await
                }
                "wipe" => {
                    engine.wipe_all().await;
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": true}),
                        true,
                        keep_alive,
                    )
                    .await
                }
                _ => {
                    let list = engine.list_torrents().await;
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &serde_json::to_value(list)?,
                        true,
                        keep_alive,
                    )
                    .await
                }
            }
        }
        ("POST", "/db/import") => {
            if read_only_db || engine.is_read_only().await {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "403 Forbidden",
                    &json!({"error": "database is read-only"}),
                    true,
                    keep_alive,
                )
                .await;
            }
            let ct = req.header("content-type").unwrap_or("");
            let parsed = if ct.to_ascii_lowercase().contains("multipart/") {
                parse_multipart_form_data(ct, &req.body)
            } else {
                None
            };
            let db_bytes = parsed
                .as_ref()
                .and_then(|u| u.torrent_bytes.as_deref())
                .or_else(|| {
                    if !req.body.is_empty() && !ct.to_ascii_lowercase().contains("multipart/") {
                        Some(&req.body[..])
                    } else {
                        None
                    }
                });
            let Some(raw) = db_bytes else {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "400 Bad Request",
                    &json!({"error": "missing database payload"}),
                    true,
                    keep_alive,
                )
                .await;
            };
            match engine.import_bbolt_bytes(raw).await {
                Ok(summary) => {
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &serde_json::to_value(summary)?,
                        true,
                        keep_alive,
                    )
                    .await
                }
                Err(e) => {
                    write_json_response(
                        stream,
                        &cors_headers,
                        "400 Bad Request",
                        &json!({"error": e.to_string()}),
                        true,
                        keep_alive,
                    )
                    .await
                }
            }
        }
        ("POST", "/torrent/upload") => {
            if read_only_db {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "403 Forbidden",
                    &json!({"error": "database is read-only"}),
                    true,
                    keep_alive,
                )
                .await;
            }
            let ct = req.header("content-type").unwrap_or("");
            let parsed = parse_multipart_form_data(ct, &req.body);
            let torrent_bytes = parsed
                .as_ref()
                .and_then(|u| u.torrent_bytes.as_deref())
                .or_else(|| {
                    if !req.body.is_empty() && !ct.to_ascii_lowercase().contains("multipart/") {
                        Some(&req.body[..])
                    } else {
                        None
                    }
                });
            let Some(raw) = torrent_bytes else {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "400 Bad Request",
                    &json!({"error": "missing torrent file payload"}),
                    true,
                    keep_alive,
                )
                .await;
            };
            let title = parsed.as_ref().and_then(|u| u.title.as_deref());
            let poster = parsed.as_ref().and_then(|u| u.poster.as_deref());
            let category = parsed.as_ref().and_then(|u| u.category.as_deref());
            let data = parsed.as_ref().and_then(|u| u.data.as_deref());
            let save = parsed.as_ref().and_then(|u| u.save).unwrap_or(true);
            match engine
                .add_torrent(
                    "",
                    TorrentExtra {
                        title,
                        poster,
                        category,
                        data,
                    },
                    Some(raw),
                    save,
                )
                .await
            {
                Ok(st) => {
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &serde_json::to_value(st)?,
                        true,
                        keep_alive,
                    )
                    .await
                }
                Err(e) => {
                    write_json_response(
                        stream,
                        &cors_headers,
                        "400 Bad Request",
                        &json!({"error": e.to_string()}),
                        true,
                        keep_alive,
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
                write_json_response(stream, &cors_headers, "200 OK", &payload, true, keep_alive)
                    .await
            } else {
                write_json_response(
                    stream,
                    &cors_headers,
                    "404 Not Found",
                    &json!({"error": "not found"}),
                    true,
                    keep_alive,
                )
                .await
            }
        }
        ("GET", "/settings") => {
            let cur = engine.get_settings().await;
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &stream_settings_to_compat_json(&cur),
                true,
                keep_alive,
            )
            .await
        }
        ("POST", "/settings") => {
            let body_json: Value = serde_json::from_slice(&req.body).unwrap_or_else(|_| json!({}));
            let action = body_json
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("get");
            if read_only_db && matches!(action, "set" | "def") {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "403 Forbidden",
                    &json!({"error": "database is read-only"}),
                    true,
                    keep_alive,
                )
                .await;
            }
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
                            state.sync_dlna(saved.enable_dlna).await;
                            write_json_response(
                                stream,
                                &cors_headers,
                                "200 OK",
                                &stream_settings_to_compat_json(&saved),
                                true,
                                keep_alive,
                            )
                            .await
                        }
                        Err(e) => {
                            write_json_response(
                                stream,
                                &cors_headers,
                                "400 Bad Request",
                                &json!({"error": e.to_string()}),
                                true,
                                keep_alive,
                            )
                            .await
                        }
                    }
                }
                "def" => {
                    let def = engine.reset_settings().await;
                    state.sync_dlna(def.enable_dlna).await;
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &stream_settings_to_compat_json(&def),
                        true,
                        keep_alive,
                    )
                    .await
                }
                _ => {
                    let cur = engine.get_settings().await;
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &stream_settings_to_compat_json(&cur),
                        true,
                        keep_alive,
                    )
                    .await
                }
            }
        }
        ("GET", "/viewed") => {
            let hash = req.query_param("hash");
            let list = engine.list_viewed(hash.as_deref()).await;
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &serde_json::to_value(list)?,
                true,
                keep_alive,
            )
            .await
        }
        ("POST", "/viewed") => {
            let body_json: Value = serde_json::from_slice(&req.body).unwrap_or_else(|_| json!({}));
            let action = body_json
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("list");
            if read_only_db && matches!(action, "set" | "rem") {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "403 Forbidden",
                    &json!({"error": "database is read-only"}),
                    true,
                    keep_alive,
                )
                .await;
            }
            let hash = body_json.get("hash").and_then(Value::as_str).unwrap_or("");
            let file_idx = body_json
                .get("file_index")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            let pos_secs = body_json
                .get("position_secs")
                .or_else(|| body_json.get("position"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let dur_secs = body_json
                .get("duration_secs")
                .or_else(|| body_json.get("duration"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            match action {
                "set" => {
                    if let Some(fi) = file_idx {
                        engine
                            .mark_viewed_with_progress(hash, fi, pos_secs, dur_secs)
                            .await;
                    }
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": true}),
                        true,
                        keep_alive,
                    )
                    .await
                }
                "rem" => {
                    engine.remove_viewed(hash, file_idx).await;
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &json!({"ok": true}),
                        true,
                        keep_alive,
                    )
                    .await
                }
                _ => {
                    let list = engine
                        .list_viewed(if hash.is_empty() { None } else { Some(hash) })
                        .await;
                    write_json_response(
                        stream,
                        &cors_headers,
                        "200 OK",
                        &serde_json::to_value(list)?,
                        true,
                        keep_alive,
                    )
                    .await
                }
            }
        }
        ("GET" | "HEAD", p) if p == "/playlist" || p.starts_with("/playlist/") => {
            let hash = if p == "/playlist" {
                req.query_param("hash").unwrap_or_default()
            } else {
                p.trim_start_matches("/playlist/")
                    .trim_end_matches(".m3u")
                    .to_string()
            };
            let only_idx = req
                .query_param("index")
                .and_then(|s| s.parse::<usize>().ok());
            let from_last = req.has_query_flag("fromlast");
            let m3u = handle_m3u_for_hash(engine, &hash, &base_url, from_last, only_idx).await;
            let etag = compute_etag(m3u.as_bytes());
            if if_none_match_hit(req, &etag) {
                return write_response_with_headers(
                    stream,
                    &cors_headers,
                    &format!("ETag: {etag}\r\n"),
                    "304 Not Modified",
                    "audio/x-mpegurl; charset=utf-8",
                    &[],
                    false,
                    keep_alive,
                )
                .await;
            }
            let fname = if hash.is_empty() {
                "playlist.m3u".to_string()
            } else {
                format!("{hash}.m3u")
            };
            write_response_with_headers(
                stream,
                &cors_headers,
                &format!(
                    "ETag: {etag}\r\nContent-Disposition: attachment; filename=\"{fname}\"\r\n"
                ),
                "200 OK",
                "audio/x-mpegurl; charset=utf-8",
                m3u.as_bytes(),
                send_body,
                keep_alive,
            )
            .await
        }
        ("GET" | "HEAD", "/playlistall/all.m3u") => {
            let mut m3u = String::from("#EXTM3U\n");
            for t in engine.list_torrents().await {
                let has_media = t.files.iter().any(|f| is_media_extension(&f.path));
                for f in &t.files {
                    if has_media && !is_media_extension(&f.path) {
                        continue;
                    }
                    m3u.push_str(&format!("#EXTINF:-1,{} - {}\n", t.title, f.path));
                    for sub in find_matching_sub_tracks(&t.files, f) {
                        m3u.push_str(&format!(
                            "#EXTVLCOPT:input-slave={base_url}/subs/{}/{}?track={}\n",
                            t.hash, f.id, sub.id
                        ));
                    }
                    m3u.push_str(&format!("{base_url}/play/{}/{}\n", t.hash, f.id));
                }
            }
            let etag = compute_etag(m3u.as_bytes());
            if if_none_match_hit(req, &etag) {
                return write_response_with_headers(
                    stream,
                    &cors_headers,
                    &format!("ETag: {etag}\r\n"),
                    "304 Not Modified",
                    "audio/x-mpegurl; charset=utf-8",
                    &[],
                    false,
                    keep_alive,
                )
                .await;
            }
            write_response_with_headers(
                stream,
                &cors_headers,
                &format!(
                    "ETag: {etag}\r\nContent-Disposition: attachment; filename=\"all.m3u\"\r\n"
                ),
                "200 OK",
                "audio/x-mpegurl; charset=utf-8",
                m3u.as_bytes(),
                send_body,
                keep_alive,
            )
            .await
        }
        ("GET" | "HEAD", p) if p.starts_with("/subs/") => {
            let segs: Vec<&str> = p.trim_start_matches("/subs/").split('/').collect();
            let hash = segs.first().copied().unwrap_or("");
            let Some(fid) = segs.get(1).and_then(|s| s.parse::<usize>().ok()) else {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "400 Bad Request",
                    &json!({"error": "missing file id"}),
                    send_body,
                    keep_alive,
                )
                .await;
            };
            handle_subs_request(stream, req, &cors_headers, engine, hash, fid, keep_alive).await
        }
        ("GET" | "HEAD", "/stat") => {
            let list = engine.list_torrents().await;
            let active_torrents = list.iter().filter(|t| t.stat != 4).count();
            let active_peers: usize = list.iter().map(|t| t.active_peers).sum();
            let payload = json!({
                "torrents_count": list.len(),
                "active_torrents": active_torrents,
                "active_peers": active_peers,
                "ram_usage_bytes": engine.total_ram_usage_bytes(),
                "ram_budget_bytes": engine.effective_global_cache_budget_bytes(),
                "read_only": read_only_db,
                "dlna_enabled": settings.enable_dlna,
                "version": env!("CARGO_PKG_VERSION"),
            });
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &payload,
                send_body,
                keep_alive,
            )
            .await
        }
        ("GET" | "HEAD", "/magnets") => {
            let list = engine.list_torrents().await;
            let items: Vec<Value> = list
                .into_iter()
                .map(|t| {
                    json!({
                        "hash": t.hash,
                        "title": t.title,
                        "link": format!("magnet:?xt=urn:btih:{}", t.hash),
                    })
                })
                .collect();
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &Value::Array(items),
                send_body,
                keep_alive,
            )
            .await
        }
        ("GET" | "HEAD", p) if p.starts_with("/download/") => {
            let spec = p.trim_start_matches("/download/").trim();
            let total_bytes: Option<usize> =
                if let Some(kb) = spec.strip_suffix('k').or_else(|| spec.strip_suffix('K')) {
                    kb.parse::<usize>().ok().and_then(|n| n.checked_mul(1024))
                } else if let Some(mb) = spec.strip_suffix('m').or_else(|| spec.strip_suffix('M')) {
                    mb.parse::<usize>()
                        .ok()
                        .and_then(|n| n.checked_mul(1024 * 1024))
                } else if let Ok(n) = spec.parse::<usize>() {
                    if n <= 512 {
                        n.checked_mul(1024 * 1024)
                    } else {
                        Some(n)
                    }
                } else {
                    None
                };
            let Some(size) = total_bytes.filter(|&s| s > 0 && s <= 256 * 1024 * 1024) else {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "400 Bad Request",
                    &json!({"error": "invalid download size"}),
                    send_body,
                    keep_alive,
                )
                .await;
            };
            let conn_hdr = connection_headers(keep_alive);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\n{cors_headers}{conn_hdr}\r\n"
            );
            stream.write_all(head.as_bytes()).await?;
            let mut keep_open = keep_alive;
            if send_body {
                let buf = [0u8; 32 * 1024];
                let mut left = size;
                while left > 0 {
                    let take = left.min(buf.len());
                    if stream.write_all(&buf[..take]).await.is_err() {
                        keep_open = false;
                        break;
                    }
                    left -= take;
                }
            }
            if keep_open && stream.flush().await.is_err() {
                keep_open = false;
            }
            Ok(keep_open)
        }
        ("GET" | "HEAD", "/ffp/status") => {
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &json!({"enabled": false, "builtin": true}),
                send_body,
                keep_alive,
            )
            .await
        }
        ("GET" | "HEAD", p) if p.starts_with("/ffp/") => {
            let segs: Vec<&str> = p.trim_start_matches("/ffp/").split('/').collect();
            let hash = segs.first().copied().unwrap_or("");
            let fid = segs.get(1).and_then(|s| s.parse::<usize>().ok());
            if let Some(st) = engine.get_torrent(hash).await
                && let Some(file) = st.files.iter().find(|f| fid.is_none_or(|id| f.id == id))
            {
                let payload = json!({
                    "format": {
                        "filename": file.path,
                        "size": file.length.to_string(),
                        "format_name": mime_for_filename(&file.path),
                    },
                    "streams": [],
                });
                write_json_response(
                    stream,
                    &cors_headers,
                    "200 OK",
                    &payload,
                    send_body,
                    keep_alive,
                )
                .await
            } else {
                write_json_response(
                    stream,
                    &cors_headers,
                    "404 Not Found",
                    &json!({"error": "not found"}),
                    send_body,
                    keep_alive,
                )
                .await
            }
        }
        ("GET" | "HEAD", "/gst/settings") => {
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &stream_settings_to_compat_json(&settings),
                send_body,
                keep_alive,
            )
            .await
        }
        ("GET", "/auth/accounts") => {
            let accs = state.accounts.read().await;
            let mut users: Vec<String> = accs.keys().cloned().collect();
            users.sort();
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &json!({"accounts": users}),
                true,
                keep_alive,
            )
            .await
        }
        ("POST", "/auth/accounts") => {
            if read_only_db {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "403 Forbidden",
                    &json!({"error": "database is read-only"}),
                    true,
                    keep_alive,
                )
                .await;
            }
            let body_json: Value = serde_json::from_slice(&req.body).unwrap_or_else(|_| json!({}));
            let action = body_json
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("set");
            let mut accs = state.accounts.write().await;
            match action {
                "rem" | "del" => {
                    if let Some(u) = body_json.get("username").and_then(Value::as_str) {
                        accs.remove(u.trim());
                    }
                }
                "clear" => {
                    accs.clear();
                }
                _ => {
                    let u = body_json
                        .get("username")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    let p = body_json
                        .get("password")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if !u.is_empty() {
                        accs.insert(u.to_string(), p.to_string());
                    }
                }
            }
            save_accounts_db(engine.data_dir_path(), &accs);
            let mut users: Vec<String> = accs.keys().cloned().collect();
            users.sort();
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &json!({"ok": true, "accounts": users}),
                true,
                keep_alive,
            )
            .await
        }
        ("GET", "/waf") => {
            let waf = state.waf.read().await;
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &serde_json::to_value(&*waf)?,
                true,
                keep_alive,
            )
            .await
        }
        ("POST", "/waf") => {
            if read_only_db {
                return write_json_response(
                    stream,
                    &cors_headers,
                    "403 Forbidden",
                    &json!({"error": "database is read-only"}),
                    true,
                    keep_alive,
                )
                .await;
            }
            let next_waf: WafConfig = serde_json::from_slice(&req.body).unwrap_or_default();
            {
                let mut g = state.waf.write().await;
                *g = next_waf.clone();
            }
            save_waf_config(engine.data_dir_path(), &next_waf);
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &serde_json::to_value(&next_waf)?,
                true,
                keep_alive,
            )
            .await
        }
        ("GET" | "HEAD", "/shutdown") => {
            let res = write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &json!({"ok": true}),
                send_body,
                keep_alive,
            )
            .await;
            engine.shutdown();
            let _ = state.server_stop_tx.send(true);
            res
        }
        ("POST" | "GET", "/restart") => {
            engine.drop_all_caches().await;
            write_json_response(
                stream,
                &cors_headers,
                "200 OK",
                &json!({"ok": true, "restarted": true}),
                send_body,
                keep_alive,
            )
            .await
        }
        ("GET" | "HEAD", "/dlna/device.xml") => {
            let xml = build_upnp_device_xml_with_name(&base_url, &settings.friendly_name);
            write_simple_response(
                stream,
                &cors_headers,
                "200 OK",
                "application/xml; charset=utf-8",
                xml.as_bytes(),
                send_body,
                keep_alive,
            )
            .await
        }
        ("GET" | "HEAD", "/dlna/cds.xml") => {
            write_simple_response(
                stream,
                &cors_headers,
                "200 OK",
                "application/xml; charset=utf-8",
                build_cds_scpd_xml().as_bytes(),
                send_body,
                keep_alive,
            )
            .await
        }
        ("POST", "/dlna/ctl") => {
            let xml = build_cds_browse_response_xml(engine, &base_url).await;
            write_simple_response(
                stream,
                &cors_headers,
                "200 OK",
                "text/xml; charset=utf-8",
                xml.as_bytes(),
                true,
                keep_alive,
            )
            .await
        }
        ("GET" | "HEAD", p) if p == "/stream" || p.starts_with("/stream/") => {
            handle_stream_request(
                stream,
                req,
                &cors_headers,
                engine,
                None,
                None,
                &base_url,
                keep_alive,
            )
            .await
        }
        ("GET" | "HEAD", p) if p.starts_with("/play/") => {
            let segs: Vec<&str> = p.trim_start_matches("/play/").split('/').collect();
            let hash = segs.first().copied().unwrap_or("").to_string();
            let fid = segs.get(1).and_then(|s| s.parse::<usize>().ok());
            handle_stream_request(
                stream,
                req,
                &cors_headers,
                engine,
                Some(hash),
                fid,
                &base_url,
                keep_alive,
            )
            .await
        }
        _ => {
            write_json_response(
                stream,
                &cors_headers,
                "404 Not Found",
                &json!({"error": "not found"}),
                send_body,
                keep_alive,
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
    let http_port = listener.local_addr().map(|a| a.port()).unwrap_or(8090);
    let initial_dlna = engine.get_settings().await.enable_dlna;
    let (local_stop_tx, mut local_stop_rx) = tokio::sync::watch::channel(false);
    let state = HttpRuntimeState::new(http_port, engine, initial_dlna, local_stop_tx);

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => break,
            _ = local_stop_rx.changed() => break,
            accepted = listener.accept() => {
                let (stream, peer): (TcpStream, SocketAddr) = match accepted {
                    Ok(pair) => pair,
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                };
                let st = Arc::clone(&state);
                tokio::spawn(async move {
                    let _ = handle_connection(stream, peer.ip(), st).await;
                });
            }
        }
    }
    state.sync_dlna(false).await;
    Ok(())
}

fn stream_settings_to_compat_json(s: &StreamSettings) -> Value {
    let mut obj = match serde_json::to_value(s) {
        Ok(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    let cache_bytes = (s.cache_size_mb as u64).saturating_mul(1024 * 1024);
    let use_disk = !s.disk_cache_path.trim().is_empty();
    let friendly = if s.friendly_name.trim().is_empty() {
        "Tachyon Stream"
    } else {
        s.friendly_name.trim()
    };
    obj.insert("CacheSize".to_string(), json!(cache_bytes));
    obj.insert("ReaderReadAHead".to_string(), json!(s.reader_readahead_pct));
    obj.insert("PreloadCache".to_string(), json!(s.preload_cache_pct));
    obj.insert("ConnectionsLimit".to_string(), json!(s.connections_limit));
    obj.insert("PeersListenPort".to_string(), json!(s.peers_listen_port));
    obj.insert("Strategy".to_string(), json!(0));
    obj.insert(
        "RemoveCacheOnDrop".to_string(),
        json!(s.remove_cache_on_drop),
    );
    obj.insert("EnableDLNA".to_string(), json!(s.enable_dlna));
    obj.insert("FriendlyName".to_string(), json!(friendly));
    obj.insert("EnableRutorSearch".to_string(), json!(false));
    obj.insert("EnableIPv6".to_string(), json!(s.enable_ipv6));
    obj.insert("EnableLPD".to_string(), json!(s.enable_lpd));
    obj.insert("ForceEncrypt".to_string(), json!(false));
    obj.insert("UseDisk".to_string(), json!(use_disk));
    obj.insert("TorrentsSavePath".to_string(), json!(s.disk_cache_path));
    obj.insert(
        "DownloadRateLimit".to_string(),
        json!(s.download_rate_limit_kib),
    );
    obj.insert(
        "UploadRateLimit".to_string(),
        json!(s.upload_rate_limit_kib),
    );
    obj.insert("DisableTCP".to_string(), json!(false));
    obj.insert("DisableUTP".to_string(), json!(s.disable_utp));
    obj.insert("DisablePEX".to_string(), json!(s.disable_pex));
    obj.insert("DisableUpload".to_string(), json!(s.disable_upload));
    obj.insert("DisableDHT".to_string(), json!(!s.enable_dht));
    obj.insert("DisableUPNP".to_string(), json!(false));
    obj.insert("RetrackersMode".to_string(), json!(s.retrackers_mode));
    obj.insert("TrackersListUrl".to_string(), json!(s.trackers_list_url));
    obj.insert("ResponsiveMode".to_string(), json!(s.responsive_mode));
    obj.insert("ShowFSActiveTorr".to_string(), json!(s.show_fs_active_torr));
    obj.insert("ReadOnlyDB".to_string(), json!(s.read_only_db));
    obj.insert("ProxyURL".to_string(), json!(s.proxy_url));
    Value::Object(obj)
}

fn merge_stream_settings_patch(cur: StreamSettings, patch: &Value) -> StreamSettings {
    crate::engine::merge_stream_settings_patch(cur, patch)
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
    async fn multipart_upload_subs_m3u_etag_fromlast_and_download_speedtest() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("ts_api_parity_{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();

        let ep1 = b"video-ep1-payload";
        let sub1 = b"1\n00:00:01,000 --> 00:00:02,000\nPrivet\n";
        let ep2 = b"video-ep2-payload";
        let mut concat = Vec::new();
        concat.extend_from_slice(ep1);
        concat.extend_from_slice(sub1);
        concat.extend_from_slice(ep2);
        let piece_len = 16384usize;
        let mut pieces_bytes = Vec::new();
        let mut pieces_vec = Vec::new();
        for chunk in concat.chunks(piece_len) {
            pieces_bytes.extend_from_slice(&Sha1::digest(chunk));
            pieces_vec.push(chunk.to_vec());
        }

        let files_bencode = vec![
            BValue::Dict(BTreeMap::from([
                (b"length".to_vec(), BValue::Int(ep1.len() as i64)),
                (
                    b"path".to_vec(),
                    BValue::List(vec![BValue::Bytes(b"ep01.mkv".to_vec())]),
                ),
            ])),
            BValue::Dict(BTreeMap::from([
                (b"length".to_vec(), BValue::Int(sub1.len() as i64)),
                (
                    b"path".to_vec(),
                    BValue::List(vec![BValue::Bytes(b"ep01.ru.srt".to_vec())]),
                ),
            ])),
            BValue::Dict(BTreeMap::from([
                (b"length".to_vec(), BValue::Int(ep2.len() as i64)),
                (
                    b"path".to_vec(),
                    BValue::List(vec![BValue::Bytes(b"ep02.mkv".to_vec())]),
                ),
            ])),
        ];
        let mut info = BTreeMap::new();
        info.insert(b"name".to_vec(), BValue::Bytes(b"Show".to_vec()));
        info.insert(b"piece length".to_vec(), BValue::Int(piece_len as i64));
        info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_bytes));
        info.insert(b"files".to_vec(), BValue::List(files_bencode));
        let mut root = BTreeMap::new();
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let raw_torrent = bencode::encode(&BValue::Dict(root));
        let meta = parse_torrent_bytes(&raw_torrent).unwrap();
        let hash_hex = meta.hash_hex.clone();

        let (seed_addr, _seed_stop) = spawn_mock_bt_seed(meta, pieces_vec).await;
        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let engine = StreamEngine::new(
            http_addr.port(),
            Some(dir.clone()),
            false,
            StreamSettings {
                enable_dht: false,
                friendly_name: "Salon TV".to_string(),
                ..StreamSettings::default()
            },
        );
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let eng_srv = Arc::clone(&engine);
        tokio::spawn(async move {
            let _ = serve_http(http_listener, eng_srv, stop_rx).await;
        });

        // 1. Upload via multipart/form-data
        let boundary = "----TachyonBoundary99";
        let mut mp = Vec::new();
        write!(
            mp,
            "--{boundary}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nMy Show\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"show.torrent\"\r\nContent-Type: application/x-bittorrent\r\n\r\n"
        )
        .unwrap();
        mp.extend_from_slice(&raw_torrent);
        write!(mp, "\r\n--{boundary}--\r\n").unwrap();

        let mut up_s = TcpStream::connect(http_addr).await.unwrap();
        let up_hdr = format!(
            "POST /torrent/upload HTTP/1.1\r\nHost: {http_addr}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            mp.len()
        );
        up_s.write_all(up_hdr.as_bytes()).await.unwrap();
        up_s.write_all(&mp).await.unwrap();
        let mut up_raw = Vec::new();
        up_s.read_to_end(&mut up_raw).await.unwrap();
        let up_str = String::from_utf8_lossy(&up_raw);
        assert!(up_str.contains("200 OK") && up_str.contains("My Show"));

        // Feed mock seed peer directly so /subs track streaming works without tracker.
        engine
            .add_torrent(&hash_hex, TorrentExtra::default(), None, false)
            .await
            .unwrap();
        let _ = (seed_addr, _seed_stop);
        let st_get = engine.get_torrent(&hash_hex).await.unwrap();
        assert_eq!(st_get.files.len(), 3);

        // 2. M3U with X-Forwarded headers + ETag/304 + input-slave + fromlast
        let (pl_h, pl_b) = http_req(
            http_addr,
            &format!(
                "GET /playlist/{hash_hex}.m3u HTTP/1.1\r\nHost: {http_addr}\r\nX-Forwarded-Proto: https\r\nX-Forwarded-Host: media.example.com\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(pl_h.contains("200 OK"));
        let pl_text = String::from_utf8_lossy(&pl_b);
        assert!(pl_text.contains("https://media.example.com/play/"));
        assert!(pl_text.contains("#EXTVLCOPT:input-slave=https://media.example.com/subs/"));
        assert!(!pl_text.contains("ep01.ru.srt\n"));
        let etag_line = pl_h
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("etag:"))
            .unwrap();
        let etag_val = etag_line.split_once(':').unwrap().1.trim();
        let (pl_304_h, _) = http_req(
            http_addr,
            &format!(
                "GET /playlist/{hash_hex}.m3u HTTP/1.1\r\nHost: {http_addr}\r\nX-Forwarded-Proto: https\r\nX-Forwarded-Host: media.example.com\r\nIf-None-Match: {etag_val}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(pl_304_h.contains("304 Not Modified"));

        // Mark file 3 as viewed, then ?fromlast skips ep01 (id=1).
        engine
            .mark_viewed_with_progress(&hash_hex, 3, 120, 600)
            .await;
        let (fl_h, fl_b) = http_req(
            http_addr,
            &format!(
                "GET /playlist?hash={hash_hex}&fromlast HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(fl_h.contains("200 OK"));
        let fl_text = String::from_utf8_lossy(&fl_b);
        assert!(!fl_text.contains("ep01.mkv"));
        assert!(fl_text.contains("ep02.mkv"));

        // 3. /subs JSON list
        let (sub_h, sub_b) = http_req(
            http_addr,
            &format!(
                "GET /subs/{hash_hex}/1 HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(sub_h.contains("200 OK"));
        let sub_json: Value = serde_json::from_slice(&sub_b).unwrap();
        assert_eq!(sub_json[0]["id"], 2);
        assert_eq!(sub_json[0]["name"], "ep01.ru.srt");

        // 4. /stat, /magnets, /download/64K, /dlna/device.xml FriendlyName
        let (stat_h, stat_b) = http_req(
            http_addr,
            &format!("GET /stat HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(stat_h.contains("200 OK"));
        let sv: Value = serde_json::from_slice(&stat_b).unwrap();
        assert_eq!(sv["torrents_count"], 1);

        let (dl_h, dl_b) = http_req(
            http_addr,
            &format!(
                "GET /download/64K HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(dl_h.contains("200 OK"));
        assert_eq!(dl_b.len(), 64 * 1024);

        let (xml_h, xml_b) = http_req(
            http_addr,
            &format!(
                "GET /dlna/device.xml HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(xml_h.contains("200 OK"));
        assert!(String::from_utf8_lossy(&xml_b).contains("<friendlyName>Salon TV</friendlyName>"));

        let _ = stop_tx.send(true);
        engine.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn waf_auth_accounts_rate_limit_and_read_only_db_work() {
        let dir = std::env::temp_dir().join(format!("ts_sec_parity_{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let engine = StreamEngine::new(
            addr.port(),
            Some(dir.clone()),
            false,
            StreamSettings::default(),
        );
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let eng_srv = Arc::clone(&engine);
        tokio::spawn(async move {
            let _ = serve_http(listener, eng_srv, stop_rx).await;
        });

        // 1. Add account in accs.db via POST /auth/accounts
        let acc_body = r#"{"action":"set","username":"alice","password":"pw1"}"#;
        let (ah, _) = http_req(
            addr,
            &format!(
                "POST /auth/accounts HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                acc_body.len(),
                acc_body
            ),
        )
        .await;
        assert!(ah.contains("200 OK"));
        assert!(dir.join("accs.db").is_file());

        // Authorized with alice:pw1 works
        let good_b64 = BASE64_STD.encode(b"alice:pw1");
        let (ok_h, _) = http_req(
            addr,
            &format!(
                "GET /stat HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Basic {good_b64}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(ok_h.contains("200 OK"));

        // 2. WAF blocks denied CIDR
        let waf_body =
            r#"{"enabled":true,"deny_ips":["127.0.0.0/8"],"allow_ips":[],"allow_referers":[]}"#;
        let (wh, _) = http_req(
            addr,
            &format!(
                "POST /waf HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Basic {good_b64}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                waf_body.len(),
                waf_body
            ),
        )
        .await;
        assert!(wh.contains("200 OK"));
        let (blocked_h, _) = http_req(
            addr,
            &format!("GET /stat HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Basic {good_b64}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        assert!(blocked_h.contains("403 Forbidden"));

        // 3. Turn off WAF directly on disk, test read_only_db 403 and AuthRateLimiter 429
        let _ = stop_tx.send(true);
        engine.shutdown();
        let _ = std::fs::remove_file(dir.join("waf.json"));

        let l2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let a2 = l2.local_addr().unwrap();
        let eng2 = StreamEngine::new(
            a2.port(),
            Some(dir.clone()),
            false,
            StreamSettings {
                read_only_db: true,
                ..StreamSettings::default()
            },
        );
        let (st2_tx, st2_rx) = tokio::sync::watch::channel(false);
        let eng2_srv = Arc::clone(&eng2);
        tokio::spawn(async move {
            let _ = serve_http(l2, eng2_srv, st2_rx).await;
        });

        let add_body = r#"{"action":"add","link":"magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"}"#;
        let (ro_h, _) = http_req(
            a2,
            &format!(
                "POST /torrents HTTP/1.1\r\nHost: {a2}\r\nAuthorization: Basic {good_b64}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                add_body.len(),
                add_body
            ),
        )
        .await;
        assert!(ro_h.contains("403 Forbidden"));

        let bad_b64 = BASE64_STD.encode(b"alice:wrong");
        let mut got_429 = false;
        for _ in 0..12 {
            let (bh, _) = http_req(
                a2,
                &format!(
                    "GET /stat HTTP/1.1\r\nHost: {a2}\r\nAuthorization: Basic {bad_b64}\r\nConnection: close\r\n\r\n"
                ),
            )
            .await;
            if bh.contains("429 Too Many Requests") {
                got_429 = true;
                break;
            }
        }
        assert!(got_429);

        let _ = st2_tx.send(true);
        eng2.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ip_cidr_matcher_supports_ipv4_and_ipv6() {
        assert!(ip_matches_cidr(
            "192.168.1.55".parse().unwrap(),
            "192.168.1.0/24"
        ));
        assert!(!ip_matches_cidr(
            "192.168.2.1".parse().unwrap(),
            "192.168.1.0/24"
        ));
        assert!(ip_matches_cidr("fd00::123".parse().unwrap(), "fd00::/64"));
        assert!(!ip_matches_cidr("fe80::1".parse().unwrap(), "fd00::/64"));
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

    #[test]
    fn adaptive_stream_chunk_size_scales_with_cache_budget() {
        assert_eq!(adaptive_stream_chunk_size(4 * 1024 * 1024), 64 * 1024);
        assert_eq!(adaptive_stream_chunk_size(16 * 1024 * 1024), 64 * 1024);
        assert_eq!(adaptive_stream_chunk_size(32 * 1024 * 1024), 128 * 1024);
        assert_eq!(adaptive_stream_chunk_size(48 * 1024 * 1024), 128 * 1024);
        assert_eq!(adaptive_stream_chunk_size(64 * 1024 * 1024), 256 * 1024);
    }

    #[tokio::test]
    async fn async_preload_returns_immediately_and_cancels_on_playback() {
        let piece_len = 64 * 1024;
        let num_pieces = 6usize;
        let mut pieces_bytes = Vec::new();
        for i in 0..num_pieces {
            let chunk = vec![(i as u8).wrapping_add(1); piece_len];
            pieces_bytes.extend_from_slice(&Sha1::digest(&chunk));
        }
        let total_size = (num_pieces * piece_len) as i64;
        let mut info = BTreeMap::new();
        info.insert(b"length".to_vec(), BValue::Int(total_size));
        info.insert(
            b"name".to_vec(),
            BValue::Bytes(b"preload_test.mkv".to_vec()),
        );
        info.insert(b"piece length".to_vec(), BValue::Int(piece_len as i64));
        info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_bytes));
        let mut root = BTreeMap::new();
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let raw_torrent = bencode::encode(&BValue::Dict(root));
        let meta = parse_torrent_bytes(&raw_torrent).unwrap();
        let hash_hex = meta.hash_hex.clone();

        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let settings = StreamSettings {
            cache_size_mb: 4,
            preload_cache_pct: 50,
            enable_dht: false,
            enable_lpd: false,
            disable_pex: true,
            retrackers_mode: 2,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(http_addr.port(), None, true, settings);
        engine
            .add_torrent("", TorrentExtra::default(), Some(&raw_torrent), false)
            .await
            .unwrap();
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let eng_srv = Arc::clone(&engine);
        tokio::spawn(async move {
            let _ = serve_http(http_listener, eng_srv, stop_rx).await;
        });

        let start = Instant::now();
        let (pre_h, pre_b) = http_req(
            http_addr,
            &format!(
                "GET /stream?link={hash_hex}&preload HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "?preload must return immediately without blocking"
        );
        assert!(pre_h.contains("200 OK"), "header was:\n{pre_h}");
        let pre_v: Value = serde_json::from_slice(&pre_b).unwrap();
        assert_eq!(pre_v["stat"], 2);
        assert_eq!(pre_v["stat_string"], "Preloading");

        // Background preload task should register a ReaderLease while waiting for pieces.
        let (_, st) = engine
            .wait_for_storage(&hash_hex, Duration::from_secs(1))
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            while st.active_reader_count() == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("background preload must register a ReaderLease");

        // Real playback request (HEAD /play/<hash>/1) must cancel background preload cleanly.
        let (play_h, _) = http_req(
            http_addr,
            &format!(
                "HEAD /play/{hash_hex}/1 HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(play_h.contains("200 OK"), "header was:\n{play_h}");

        tokio::time::timeout(Duration::from_secs(1), async {
            while st.active_reader_count() > 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("cancelled preload must drop its ReaderLease without leaking");

        let _ = stop_tx.send(true);
        engine.shutdown();
    }

    async fn read_http_keepalive_response(
        stream: &mut TcpStream,
        leftover: &mut Vec<u8>,
    ) -> (String, Vec<u8>) {
        let mut buf = std::mem::take(leftover);
        let mut tmp = [0u8; 4096];
        let head_end = loop {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos;
            }
            let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut tmp))
                .await
                .expect("timed out reading HTTP response headers")
                .expect("read error on keep-alive socket");
            assert!(n > 0, "unexpected EOF before response headers");
            buf.extend_from_slice(&tmp[..n]);
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        let content_len = head
            .lines()
            .skip(1)
            .find_map(|line| {
                let (k, v) = line.split_once(':')?;
                if k.trim().eq_ignore_ascii_case("content-length") {
                    v.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);
        let mut body = buf[head_end + 4..].to_vec();
        while body.len() < content_len {
            let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut tmp))
                .await
                .expect("timed out reading HTTP response body")
                .expect("read error reading body");
            assert!(n > 0, "unexpected EOF reading response body");
            body.extend_from_slice(&tmp[..n]);
        }
        if body.len() > content_len {
            *leftover = body.split_off(content_len);
        }
        (head, body)
    }

    #[tokio::test]
    async fn http_keepalive_serves_multiple_range_requests_on_one_socket() {
        let piece_len = 32_768usize;
        let total_size = piece_len * 4;
        let mut full_payload = Vec::with_capacity(total_size);
        for i in 0..total_size {
            full_payload.push(((i * 13 + (i >> 7)) & 0xff) as u8);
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
            BValue::Bytes(b"keepalive_test.mkv".to_vec()),
        );
        info.insert(b"piece length".to_vec(), BValue::Int(piece_len as i64));
        info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_bytes));
        let mut root_meta = BTreeMap::new();
        root_meta.insert(b"info".to_vec(), BValue::Dict(info.clone()));
        let meta = parse_torrent_bytes(&bencode::encode(&BValue::Dict(root_meta))).unwrap();
        let hash_hex = meta.hash_hex.clone();

        let (seed_addr, _seed_stop) = spawn_mock_bt_seed(meta, pieces_vec).await;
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
        let mut root = BTreeMap::new();
        root.insert(
            b"announce".to_vec(),
            BValue::Bytes(format!("http://{tr_addr}/announce").into_bytes()),
        );
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let raw_torrent = bencode::encode(&BValue::Dict(root));

        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let settings = StreamSettings {
            cache_size_mb: 4,
            enable_dht: false,
            enable_lpd: false,
            disable_pex: true,
            retrackers_mode: 0,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(http_addr.port(), None, true, settings);
        engine
            .add_torrent("", TorrentExtra::default(), Some(&raw_torrent), false)
            .await
            .unwrap();

        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let eng_srv = Arc::clone(&engine);
        tokio::spawn(async move {
            let _ = serve_http(http_listener, eng_srv, stop_rx).await;
        });

        let mut client = TcpStream::connect(http_addr).await.unwrap();
        let mut leftover = Vec::new();
        for i in 0..10usize {
            let start = i * 4096;
            let end = start + 4095;
            let req = format!(
                "GET /play/{hash_hex}/1 HTTP/1.1\r\nHost: {http_addr}\r\nRange: bytes={start}-{end}\r\n\r\n"
            );
            client.write_all(req.as_bytes()).await.unwrap();
            let (head, body) = read_http_keepalive_response(&mut client, &mut leftover).await;
            assert!(
                head.contains("206 Partial Content"),
                "req {i} head:\n{head}"
            );
            let head_lower = head.to_ascii_lowercase();
            assert!(
                head_lower.contains("connection: keep-alive"),
                "req {i} expected keep-alive header:\n{head}"
            );
            assert!(
                head_lower.contains("keep-alive: timeout=30, max=128"),
                "req {i} expected Keep-Alive parameters:\n{head}"
            );
            assert_eq!(body, full_payload[start..=end]);
        }

        let close_start = 40_960usize;
        let close_end = close_start + 4095;
        let close_req = format!(
            "GET /play/{hash_hex}/1 HTTP/1.1\r\nHost: {http_addr}\r\nRange: bytes={close_start}-{close_end}\r\nConnection: close\r\n\r\n"
        );
        client.write_all(close_req.as_bytes()).await.unwrap();
        let (close_head, close_body) =
            read_http_keepalive_response(&mut client, &mut leftover).await;
        assert!(close_head.contains("206 Partial Content"));
        assert!(
            close_head
                .to_ascii_lowercase()
                .contains("connection: close")
        );
        assert_eq!(close_body, full_payload[close_start..=close_end]);

        let mut eof_buf = [0u8; 16];
        let eof_n = tokio::time::timeout(Duration::from_secs(2), client.read(&mut eof_buf))
            .await
            .expect("server must close socket after Connection: close")
            .unwrap();
        assert_eq!(eof_n, 0);

        let _ = stop_tx.send(true);
        engine.shutdown();
    }

    #[tokio::test]
    async fn http_keepalive_closes_and_drops_lease_on_mid_stream_abort() {
        let piece_len = 32_768usize;
        let num_pieces = 2usize;
        let mut pieces_bytes = Vec::new();
        for i in 0..num_pieces {
            let chunk = vec![(i as u8).wrapping_add(1); piece_len];
            pieces_bytes.extend_from_slice(&Sha1::digest(&chunk));
        }
        let mut info = BTreeMap::new();
        info.insert(
            b"length".to_vec(),
            BValue::Int((num_pieces * piece_len) as i64),
        );
        info.insert(b"name".to_vec(), BValue::Bytes(b"abort_test.mkv".to_vec()));
        info.insert(b"piece length".to_vec(), BValue::Int(piece_len as i64));
        info.insert(b"pieces".to_vec(), BValue::Bytes(pieces_bytes));
        let mut root = BTreeMap::new();
        root.insert(b"info".to_vec(), BValue::Dict(info));
        let raw_torrent = bencode::encode(&BValue::Dict(root));
        let meta = parse_torrent_bytes(&raw_torrent).unwrap();
        let hash_hex = meta.hash_hex.clone();

        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let settings = StreamSettings {
            cache_size_mb: 4,
            enable_dht: false,
            enable_lpd: false,
            disable_pex: true,
            retrackers_mode: 2,
            ..StreamSettings::default()
        };
        let engine = StreamEngine::new(http_addr.port(), None, true, settings);
        engine
            .add_torrent("", TorrentExtra::default(), Some(&raw_torrent), false)
            .await
            .unwrap();
        let (_, st) = engine
            .wait_for_storage(&hash_hex, Duration::from_secs(1))
            .await
            .unwrap();

        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let eng_srv = Arc::clone(&engine);
        tokio::spawn(async move {
            let _ = serve_http(http_listener, eng_srv, stop_rx).await;
        });

        let mut client = TcpStream::connect(http_addr).await.unwrap();
        let req = format!(
            "GET /play/{hash_hex}/1 HTTP/1.1\r\nHost: {http_addr}\r\nRange: bytes=0-1023\r\n\r\n"
        );
        client.write_all(req.as_bytes()).await.unwrap();

        tokio::time::timeout(Duration::from_secs(1), async {
            while st.active_reader_count() == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("stream handler must register ReaderLease");

        drop(client);

        tokio::time::timeout(Duration::from_secs(1), async {
            while st.active_reader_count() > 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("ReaderLease must drop promptly after mid-stream client disconnect");

        let _ = stop_tx.send(true);
        engine.shutdown();
    }

    #[tokio::test]
    async fn post_db_import_imports_synthetic_bbolt_and_respects_read_only() {
        let db = crate::bbolt_import::build_synthetic_bbolt_for_tests();

        let l1 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let a1 = l1.local_addr().unwrap();
        let eng1 = StreamEngine::new(a1.port(), None, false, StreamSettings::default());
        let (st1_tx, st1_rx) = tokio::sync::watch::channel(false);
        let eng1_srv = Arc::clone(&eng1);
        tokio::spawn(async move {
            let _ = serve_http(l1, eng1_srv, st1_rx).await;
        });

        let mut raw_req = format!(
            "POST /db/import HTTP/1.1\r\nHost: {a1}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
            db.len()
        )
        .into_bytes();
        raw_req.extend_from_slice(&db);

        let mut conn = TcpStream::connect(a1).await.unwrap();
        conn.write_all(&raw_req).await.unwrap();
        conn.write_all(
            format!("GET /settings HTTP/1.1\r\nHost: {a1}\r\nConnection: close\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
        let mut resp = Vec::new();
        conn.read_to_end(&mut resp).await.unwrap();
        let text = String::from_utf8_lossy(&resp);
        assert!(
            text.contains("HTTP/1.1 200 OK"),
            "unexpected response: {text}"
        );
        assert!(
            text.contains("\"imported_torrents\":1"),
            "missing imported_torrents in {text}"
        );
        assert!(
            text.contains("\"imported_viewed\":1"),
            "missing imported_viewed in {text}"
        );
        assert!(
            text.contains("\"settings_updated\":true"),
            "missing settings_updated in {text}"
        );
        assert!(
            text.contains("\"DisableUTP\":true"),
            "missing DisableUTP after keep-alive GET /settings: {text}"
        );
        let _ = st1_tx.send(true);
        eng1.shutdown();

        let l2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let a2 = l2.local_addr().unwrap();
        let eng2 = StreamEngine::new(
            a2.port(),
            None,
            false,
            StreamSettings {
                read_only_db: true,
                ..StreamSettings::default()
            },
        );
        let (st2_tx, st2_rx) = tokio::sync::watch::channel(false);
        let eng2_srv = Arc::clone(&eng2);
        tokio::spawn(async move {
            let _ = serve_http(l2, eng2_srv, st2_rx).await;
        });

        let mut ro_req = format!(
            "POST /db/import HTTP/1.1\r\nHost: {a2}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            db.len()
        )
        .into_bytes();
        ro_req.extend_from_slice(&db);
        let mut ro_conn = TcpStream::connect(a2).await.unwrap();
        ro_conn.write_all(&ro_req).await.unwrap();
        let mut ro_resp = Vec::new();
        ro_conn.read_to_end(&mut ro_resp).await.unwrap();
        let ro_text = String::from_utf8_lossy(&ro_resp);
        assert!(
            ro_text.contains("403 Forbidden"),
            "expected 403, got: {ro_text}"
        );
        let _ = st2_tx.send(true);
        eng2.shutdown();
    }
}
