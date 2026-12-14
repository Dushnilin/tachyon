//! Optional lightweight SSDP discovery responder and UPnP ContentDirectory XML helpers.

use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::time::Duration;

use tokio::net::UdpSocket;

use crate::engine::StreamEngine;

const SSDP_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const SSDP_PORT: u16 = 1900;
const DLNA_UDN: &str = "uuid:74616368-796f-6e2d-7374-7265616d3031";
const SSDP_SERVER_HEADER: &str = "Linux/5.x UPnP/1.0 TachyonStream/0.1";

const SSDP_TARGETS: [(&str, Option<&str>); 4] = [
    ("upnp:rootdevice", Some("upnp:rootdevice")),
    (DLNA_UDN, None),
    (
        "urn:schemas-upnp-org:device:MediaServer:1",
        Some("urn:schemas-upnp-org:device:MediaServer:1"),
    ),
    (
        "urn:schemas-upnp-org:service:ContentDirectory:1",
        Some("urn:schemas-upnp-org:service:ContentDirectory:1"),
    ),
];

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn build_upnp_device_xml(base_url: &str) -> String {
    build_upnp_device_xml_with_name(base_url, "")
}

pub fn build_upnp_device_xml_with_name(base_url: &str, friendly_name: &str) -> String {
    let display_name = if friendly_name.trim().is_empty() {
        "Tachyon Stream"
    } else {
        friendly_name.trim()
    };
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <device>
    <deviceType>urn:schemas-upnp-org:device:MediaServer:1</deviceType>
    <friendlyName>{name}</friendlyName>
    <manufacturer>Tachyon</manufacturer>
    <modelName>tachyon-stream</modelName>
    <modelNumber>0.1.0</modelNumber>
    <UDN>{DLNA_UDN}</UDN>
    <URLBase>{base}</URLBase>
    <serviceList>
      <service>
        <serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType>
        <serviceId>urn:upnp-org:serviceId:ContentDirectory</serviceId>
        <controlURL>/dlna/ctl</controlURL>
        <eventSubURL>/dlna/evt</eventSubURL>
        <SCPDURL>/dlna/cds.xml</SCPDURL>
      </service>
    </serviceList>
  </device>
</root>"#,
        name = xml_escape(display_name),
        base = xml_escape(base_url)
    )
}

pub fn build_cds_scpd_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="utf-8"?>
<scpd xmlns="urn:schemas-upnp-org:service-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <actionList>
    <action><name>Browse</name></action>
  </actionList>
</scpd>"#
}

pub async fn build_cds_browse_response_xml(engine: &Arc<StreamEngine>, base_url: &str) -> String {
    let items = engine.list_torrents().await;
    let mut didl = String::from(
        r#"&lt;DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/"&gt;"#,
    );
    let mut count = 0usize;
    for t in &items {
        for f in &t.files {
            count += 1;
            let url = format!("{base_url}/play/{}/{}", t.hash, f.id);
            didl.push_str(&format!(
                r#"&lt;item id="{}_{}" parentID="0" restricted="1"&gt;&lt;dc:title&gt;{}&lt;/dc:title&gt;&lt;upnp:class&gt;object.item.videoItem&lt;/upnp:class&gt;&lt;res size="{}" protocolInfo="http-get:*:video/mp4:*"&gt;{}&lt;/res&gt;&lt;/item&gt;"#,
                xml_escape(&t.hash),
                f.id,
                xml_escape(&f.path),
                f.length,
                xml_escape(&url)
            ));
        }
    }
    didl.push_str("&lt;/DIDL-Lite&gt;");

    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <u:BrowseResponse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1">
      <Result>{didl}</Result>
      <NumberReturned>{count}</NumberReturned>
      <TotalMatches>{count}</TotalMatches>
      <UpdateID>1</UpdateID>
    </u:BrowseResponse>
  </s:Body>
</s:Envelope>"#
    )
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_excluded_ssdp_iface(iface: &str) -> bool {
    let base = iface
        .split('@')
        .next()
        .unwrap_or(iface)
        .trim()
        .to_ascii_lowercase();
    base == "lo"
        || base.starts_with("tun")
        || base.starts_with("tap")
        || base.starts_with("wg")
        || base.starts_with("awg")
        || base.starts_with("utun")
        || base.starts_with("tailscale")
        || base.starts_with("docker")
        || base.starts_with("veth")
        || base.starts_with("wan")
        || base.starts_with("pppoe")
        || base.starts_with("wwan")
        || base.starts_with("usb")
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn lan_iface_priority(iface: &str, ip: Ipv4Addr) -> u8 {
    let base = iface
        .split('@')
        .next()
        .unwrap_or(iface)
        .trim()
        .to_ascii_lowercase();
    if base == "br-lan" {
        0
    } else if base.starts_with("br-") || base.starts_with("lan") {
        1
    } else if ip.is_private() {
        2
    } else {
        3
    }
}

fn is_usable_lan_v4(ip: Ipv4Addr) -> bool {
    !ip.is_unspecified() && !ip.is_loopback() && !ip.is_link_local() && !ip.is_multicast()
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_ip_addr_output(output: &str) -> Vec<Ipv4Addr> {
    let mut current_iface = String::new();
    let mut ranked: Vec<(u8, usize, Ipv4Addr)> = Vec::new();

    for (idx, line) in output.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() >= 2
            && tokens[0].ends_with(':')
            && tokens[0].trim_end_matches(':').parse::<u32>().is_ok()
        {
            let name = tokens[1].trim_end_matches(':').to_string();
            current_iface = name.clone();
            if let Some(inet_pos) = tokens.iter().position(|&t| t == "inet")
                && let Some(cidr) = tokens.get(inet_pos + 1)
                && let Some(ip) = cidr
                    .split('/')
                    .next()
                    .and_then(|s| s.parse::<Ipv4Addr>().ok())
                && is_usable_lan_v4(ip)
                && !is_excluded_ssdp_iface(&name)
            {
                ranked.push((lan_iface_priority(&name, ip), idx, ip));
            }
            continue;
        }

        if let Some(inet_pos) = tokens.iter().position(|&t| t == "inet")
            && let Some(cidr) = tokens.get(inet_pos + 1)
            && !current_iface.is_empty()
            && !is_excluded_ssdp_iface(&current_iface)
            && let Some(ip) = cidr
                .split('/')
                .next()
                .and_then(|s| s.parse::<Ipv4Addr>().ok())
            && is_usable_lan_v4(ip)
        {
            ranked.push((lan_iface_priority(&current_iface, ip), idx, ip));
        }
    }

    ranked.sort_by_key(|&(prio, idx, _)| (prio, idx));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (_, _, ip) in ranked {
        if seen.insert(ip) {
            out.push(ip);
        }
    }
    out
}

fn discover_lan_ipv4s() -> Vec<Ipv4Addr> {
    #[cfg(target_os = "linux")]
    {
        for args in [
            &["-4", "-o", "addr", "show"][..],
            &["-4", "addr", "show"][..],
        ] {
            if let Ok(out) = std::process::Command::new("ip").args(args).output()
                && out.status.success()
            {
                let text = String::from_utf8_lossy(&out.stdout);
                let parsed = parse_ip_addr_output(&text);
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }
        Vec::new()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

fn resolve_location_ip(from: SocketAddr, lan_ips: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    if let SocketAddr::V4(v4) = from {
        if v4.ip().is_loopback() {
            return Some(Ipv4Addr::LOCALHOST);
        }
        if let Ok(probe) = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
            && probe.connect(from).is_ok()
            && let Ok(SocketAddr::V4(local)) = probe.local_addr()
            && is_usable_lan_v4(*local.ip())
        {
            return Some(*local.ip());
        }
    }
    lan_ips.first().copied()
}

pub(crate) fn extract_msearch_st(msg: &str) -> Option<String> {
    let mut lines = msg.lines();
    let first = lines.next()?.trim();
    if !first
        .get(.."M-SEARCH".len())
        .is_some_and(|p| p.eq_ignore_ascii_case("M-SEARCH"))
    {
        return None;
    }
    for line in lines {
        if let Some((name, val)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("ST")
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn format_usn(suffix: Option<&str>) -> String {
    match suffix {
        Some(s) => format!("{DLNA_UDN}::{s}"),
        None => DLNA_UDN.to_string(),
    }
}

pub(crate) fn build_msearch_responses(
    st: &str,
    location_ip: Ipv4Addr,
    http_port: u16,
) -> Vec<String> {
    let location = format!("http://{location_ip}:{http_port}/dlna/device.xml");
    let st_trimmed = st.trim();
    let is_all = st_trimmed.eq_ignore_ascii_case("ssdp:all");

    let mut out = Vec::new();
    for (target_st, usn_suffix) in SSDP_TARGETS {
        if is_all || st_trimmed.eq_ignore_ascii_case(target_st) {
            let usn = format_usn(usn_suffix);
            out.push(format!(
                "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nEXT:\r\nLOCATION: {location}\r\nSERVER: {SSDP_SERVER_HEADER}\r\nST: {target_st}\r\nUSN: {usn}\r\nBOOTID.UPNP.ORG: 1\r\n\r\n"
            ));
        }
    }
    out
}

pub(crate) fn build_ssdp_notify_packets(
    location_ip: Ipv4Addr,
    http_port: u16,
    alive: bool,
) -> Vec<String> {
    let location = format!("http://{location_ip}:{http_port}/dlna/device.xml");
    let nts = if alive { "ssdp:alive" } else { "ssdp:byebye" };
    SSDP_TARGETS
        .iter()
        .map(|(nt, usn_suffix)| {
            let usn = format_usn(*usn_suffix);
            if alive {
                format!(
                    "NOTIFY * HTTP/1.1\r\nHOST: {SSDP_MULTICAST_V4}:{SSDP_PORT}\r\nCACHE-CONTROL: max-age=1800\r\nLOCATION: {location}\r\nNT: {nt}\r\nNTS: {nts}\r\nSERVER: {SSDP_SERVER_HEADER}\r\nUSN: {usn}\r\nBOOTID.UPNP.ORG: 1\r\n\r\n"
                )
            } else {
                format!(
                    "NOTIFY * HTTP/1.1\r\nHOST: {SSDP_MULTICAST_V4}:{SSDP_PORT}\r\nNT: {nt}\r\nNTS: {nts}\r\nUSN: {usn}\r\nBOOTID.UPNP.ORG: 1\r\n\r\n"
                )
            }
        })
        .collect()
}

#[cfg(target_os = "linux")]
mod linux_ssdp {
    use super::*;
    use std::os::fd::FromRawFd;

    const AF_INET: i32 = 2;
    #[cfg(test)]
    const F_GETFD: i32 = 1;
    const F_SETFD: i32 = 2;
    const FD_CLOEXEC: i32 = 1;
    const SOCK_CLOEXEC: i32 = 0o2000000;
    const IPPROTO_IP: i32 = 0;
    const IP_MULTICAST_IF: i32 = 32;

    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    ))]
    const SOCK_DGRAM: i32 = 1;
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    )))]
    const SOCK_DGRAM: i32 = 2;

    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    ))]
    const SOL_SOCKET: i32 = 0xffff;
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    )))]
    const SOL_SOCKET: i32 = 1;

    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    ))]
    const SO_REUSEADDR: i32 = 0x0004;
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    )))]
    const SO_REUSEADDR: i32 = 2;

    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    ))]
    const SO_REUSEPORT: i32 = 0x0200;
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    )))]
    const SO_REUSEPORT: i32 = 15;

    #[repr(C)]
    struct SockAddrIn {
        sin_family: u16,
        sin_port: u16,
        sin_addr: u32,
        sin_zero: [u8; 8],
    }

    unsafe extern "C" {
        fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
        fn setsockopt(
            sockfd: i32,
            level: i32,
            optname: i32,
            optval: *const core::ffi::c_void,
            optlen: u32,
        ) -> i32;
        fn bind(fd: i32, addr: *const SockAddrIn, addrlen: u32) -> i32;
        fn close(fd: i32) -> i32;
    }

    pub(super) fn bind_ssdp_socket() -> std::io::Result<std::net::UdpSocket> {
        let mut fd = unsafe { socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0) };
        if fd < 0 {
            fd = unsafe { socket(AF_INET, SOCK_DGRAM, 0) };
        }
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        unsafe {
            if fcntl(fd, F_SETFD, FD_CLOEXEC) != 0 {
                let err = std::io::Error::last_os_error();
                close(fd);
                return Err(err);
            }
            let one: i32 = 1;
            let _ = setsockopt(
                fd,
                SOL_SOCKET,
                SO_REUSEADDR,
                (&raw const one).cast::<core::ffi::c_void>(),
                std::mem::size_of::<i32>() as u32,
            );
            let _ = setsockopt(
                fd,
                SOL_SOCKET,
                SO_REUSEPORT,
                (&raw const one).cast::<core::ffi::c_void>(),
                std::mem::size_of::<i32>() as u32,
            );
        }
        let addr = SockAddrIn {
            sin_family: AF_INET as u16,
            sin_port: SSDP_PORT.to_be(),
            sin_addr: 0,
            sin_zero: [0; 8],
        };
        let rc = unsafe {
            bind(
                fd,
                &addr as *const SockAddrIn,
                std::mem::size_of::<SockAddrIn>() as u32,
            )
        };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            unsafe { close(fd) };
            return Err(err);
        }
        let sock = unsafe { std::net::UdpSocket::from_raw_fd(fd) };
        sock.set_nonblocking(true)?;
        Ok(sock)
    }

    pub(super) fn set_multicast_if(sock: &std::net::UdpSocket, iface_ip: Ipv4Addr) {
        use std::os::fd::AsRawFd;
        let octets = iface_ip.octets();
        unsafe {
            let _ = setsockopt(
                sock.as_raw_fd(),
                IPPROTO_IP,
                IP_MULTICAST_IF,
                octets.as_ptr().cast::<core::ffi::c_void>(),
                octets.len() as u32,
            );
        }
    }

    #[cfg(test)]
    pub(super) fn has_fd_cloexec(sock: &std::net::UdpSocket) -> bool {
        use std::os::fd::AsRawFd;
        let flags = unsafe { fcntl(sock.as_raw_fd(), F_GETFD, 0) };
        flags >= 0 && (flags & FD_CLOEXEC) != 0
    }
}

async fn bind_ssdp_tokio_socket() -> std::io::Result<UdpSocket> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(std_sock) = linux_ssdp::bind_ssdp_socket() {
            return UdpSocket::from_std(std_sock);
        }
    }
    UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, SSDP_PORT)).await
}

fn join_ssdp_multicast_interfaces(
    sock: &UdpSocket,
    lan_ips: &[Ipv4Addr],
    joined: &mut HashSet<Ipv4Addr>,
) {
    for &ip in lan_ips {
        if joined.contains(&ip) {
            continue;
        }
        if sock.join_multicast_v4(SSDP_MULTICAST_V4, ip).is_ok() {
            joined.insert(ip);
        }
    }
    if joined.is_empty() {
        let _ = sock.join_multicast_v4(SSDP_MULTICAST_V4, Ipv4Addr::UNSPECIFIED);
    }
}

async fn send_ssdp_notify(lan_ips: Vec<Ipv4Addr>, http_port: u16, alive: bool) {
    let _ = tokio::task::spawn_blocking(move || {
        let mcast_dest = SocketAddrV4::new(SSDP_MULTICAST_V4, SSDP_PORT);
        for ip in lan_ips {
            let Ok(sock) = std::net::UdpSocket::bind((ip, 0)) else {
                continue;
            };
            let _ = sock.set_multicast_ttl_v4(4);
            #[cfg(target_os = "linux")]
            linux_ssdp::set_multicast_if(&sock, ip);
            for pkt in build_ssdp_notify_packets(ip, http_port, alive) {
                let _ = sock.send_to(pkt.as_bytes(), mcast_dest);
            }
        }
    })
    .await;
}

async fn run_ssdp_responder(http_port: u16, mut shutdown_rx: tokio::sync::watch::Receiver<bool>) {
    let Ok(sock) = bind_ssdp_tokio_socket().await else {
        return;
    };
    let mut lan_ips = tokio::task::spawn_blocking(discover_lan_ipv4s)
        .await
        .unwrap_or_default();
    let mut joined_ips = HashSet::new();
    join_ssdp_multicast_interfaces(&sock, &lan_ips, &mut joined_ips);

    if !lan_ips.is_empty() {
        send_ssdp_notify(lan_ips.clone(), http_port, true).await;
    }

    let mut notify_interval = tokio::time::interval(Duration::from_secs(60));
    notify_interval.tick().await;
    let mut buf = [0u8; 2048];
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if !lan_ips.is_empty() {
                    send_ssdp_notify(lan_ips.clone(), http_port, false).await;
                }
                break;
            }
            _ = notify_interval.tick() => {
                if let Ok(fresh) = tokio::task::spawn_blocking(discover_lan_ipv4s).await
                    && !fresh.is_empty()
                {
                    lan_ips = fresh;
                    join_ssdp_multicast_interfaces(&sock, &lan_ips, &mut joined_ips);
                    send_ssdp_notify(lan_ips.clone(), http_port, true).await;
                }
            }
            res = sock.recv_from(&mut buf) => {
                let Ok((n, from)) = res else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let msg = String::from_utf8_lossy(&buf[..n]);
                let Some(st) = extract_msearch_st(&msg) else {
                    continue;
                };
                if !from.ip().is_loopback()
                    && lan_ips.is_empty()
                    && let Ok(fresh) = tokio::task::spawn_blocking(discover_lan_ipv4s).await
                    && !fresh.is_empty()
                {
                    lan_ips = fresh;
                    join_ssdp_multicast_interfaces(&sock, &lan_ips, &mut joined_ips);
                }
                let Some(location_ip) = resolve_location_ip(from, &lan_ips) else {
                    continue;
                };
                for resp in build_msearch_responses(&st, location_ip, http_port) {
                    let _ = sock.send_to(resp.as_bytes(), from).await;
                }
            }
        }
    }
}

pub fn spawn_ssdp_responder(http_port: u16, shutdown_rx: tokio::sync::watch::Receiver<bool>) {
    tokio::spawn(run_ssdp_responder(http_port, shutdown_rx));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ip_addr_output_prioritizes_br_lan_and_filters_wan_tunnels() {
        let sample = "\
1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever preferred_lft forever
2: eth0    inet 203.0.113.10/24 brd 203.0.113.255 scope global eth0\\       valid_lft forever
3: br-guest    inet 192.168.10.1/24 brd 192.168.10.255 scope global br-guest\\       valid_lft forever
4: br-lan    inet 192.168.1.1/24 brd 192.168.1.255 scope global br-lan\\       valid_lft forever
5: wg0    inet 10.8.0.1/24 scope global wg0\\       valid_lft forever
6: wan    inet 100.64.1.2/24 scope global wan\\       valid_lft forever
";
        let ips = parse_ip_addr_output(sample);
        assert_eq!(
            ips,
            vec![
                Ipv4Addr::new(192, 168, 1, 1),
                Ipv4Addr::new(192, 168, 10, 1),
                Ipv4Addr::new(203, 0, 113, 10),
            ]
        );
    }

    #[test]
    fn test_extract_msearch_st_and_responses_use_lan_ip_never_loopback() {
        let req = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 3\r\nst: urn:schemas-upnp-org:device:MediaServer:1\r\n\r\n";
        let st = extract_msearch_st(req).expect("ST parsed case-insensitively");
        assert_eq!(st, "urn:schemas-upnp-org:device:MediaServer:1");

        let lan_ip = Ipv4Addr::new(192, 168, 1, 1);
        let one = build_msearch_responses(&st, lan_ip, 8090);
        assert_eq!(one.len(), 1);
        assert!(one[0].contains("LOCATION: http://192.168.1.1:8090/dlna/device.xml\r\n"));
        assert!(!one[0].contains("127.0.0.1"));
        assert!(one[0].contains("ST: urn:schemas-upnp-org:device:MediaServer:1\r\n"));

        let all = build_msearch_responses("ssdp:all", lan_ip, 8090);
        assert_eq!(all.len(), 4);
        assert!(all.iter().any(|r| r.contains("ST: upnp:rootdevice\r\n")));
        assert!(all.iter().any(|r| r.contains("ContentDirectory:1")));

        assert!(extract_msearch_st("NOTIFY * HTTP/1.1\r\nST: ssdp:all\r\n\r\n").is_none());
    }

    #[test]
    fn test_build_ssdp_notify_packets_alive_and_byebye() {
        let lan_ip = Ipv4Addr::new(192, 168, 1, 1);
        let alive = build_ssdp_notify_packets(lan_ip, 8090, true);
        assert_eq!(alive.len(), 4);
        assert!(alive[0].contains("NTS: ssdp:alive\r\n"));
        assert!(alive[0].contains("LOCATION: http://192.168.1.1:8090/dlna/device.xml\r\n"));

        let byebye = build_ssdp_notify_packets(lan_ip, 8090, false);
        assert_eq!(byebye.len(), 4);
        assert!(byebye[0].contains("NTS: ssdp:byebye\r\n"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn test_bind_ssdp_socket_sets_fd_cloexec() {
        let sock = linux_ssdp::bind_ssdp_socket().expect("bind SSDP socket with SO_REUSEPORT");
        assert!(
            linux_ssdp::has_fd_cloexec(&sock),
            "SSDP UDP socket must always carry FD_CLOEXEC"
        );
    }
}
