//! `tachyon-stream` — Pure-Rust BitTorrent streaming daemon library with bounded RAM cache and NAND protection.

#![recursion_limit = "256"]

pub mod bbolt_import;
pub mod bencode;
pub mod dht;
pub mod dlna;
pub mod engine;
pub mod http_api;
pub mod metainfo;
pub mod peer;
pub mod sha1;
pub mod storage;
pub mod tracker;
pub mod utp;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub use engine::{StreamEngine, StreamSettings};
pub use net_mark::{
    BYPASS_FWMARK_U32, TUN_BYPASS_FWMARK_U32, bypass_fwmark, connect_tcp_via_proxy,
    set_bypass_fwmark,
};
pub use storage::is_safe_disk_cache_path_with_mounts;

pub(crate) mod net_mark {
    use std::net::{IpAddr, SocketAddr};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use anyhow::{Result, bail};
    use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STD};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpSocket, TcpStream, UdpSocket, lookup_host};

    use crate::metainfo::percent_decode;

    pub const BYPASS_FWMARK_U32: u32 = 0x4000_0000;
    pub const TUN_BYPASS_FWMARK_U32: u32 = 0x2022;

    static ACTIVE_BYPASS_FWMARK: AtomicU32 = AtomicU32::new(BYPASS_FWMARK_U32);

    pub fn set_bypass_fwmark(mark: u32) {
        let effective = if mark == 0 { BYPASS_FWMARK_U32 } else { mark };
        ACTIVE_BYPASS_FWMARK.store(effective, Ordering::Relaxed);
    }

    pub fn bypass_fwmark() -> u32 {
        ACTIVE_BYPASS_FWMARK.load(Ordering::Relaxed)
    }

    #[cfg(target_os = "linux")]
    pub fn apply_bypass_fwmark<F: std::os::fd::AsRawFd>(fd: &F) -> std::io::Result<()> {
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
        const SO_MARK: i32 = 36;

        unsafe extern "C" {
            fn setsockopt(
                sockfd: i32,
                level: i32,
                optname: i32,
                optval: *const core::ffi::c_void,
                optlen: u32,
            ) -> i32;
        }

        let mark: u32 = bypass_fwmark();
        let rc = unsafe {
            setsockopt(
                fd.as_raw_fd(),
                SOL_SOCKET,
                SO_MARK,
                (&raw const mark).cast::<core::ffi::c_void>(),
                core::mem::size_of::<u32>() as u32,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn apply_bypass_fwmark<F>(_fd: &F) -> std::io::Result<()> {
        Ok(())
    }

    pub async fn connect_tcp_marked(
        addr: SocketAddr,
        bypass: bool,
        timeout: Duration,
    ) -> Result<TcpStream> {
        let socket = if addr.is_ipv4() {
            TcpSocket::new_v4()?
        } else {
            TcpSocket::new_v6()?
        };
        if bypass {
            let _ = apply_bypass_fwmark(&socket);
        }
        Ok(tokio::time::timeout(timeout, socket.connect(addr)).await??)
    }

    pub async fn connect_tcp_host_marked(
        host_port: &str,
        bypass: bool,
        timeout: Duration,
    ) -> Result<TcpStream> {
        if let Ok(addr) = host_port.parse::<SocketAddr>() {
            return connect_tcp_marked(addr, bypass, timeout).await;
        }
        let addrs: Vec<SocketAddr> = tokio::time::timeout(timeout, lookup_host(host_port))
            .await??
            .collect();
        let mut last_err = None;
        for addr in addrs {
            match connect_tcp_marked(addr, bypass, timeout).await {
                Ok(stream) => return Ok(stream),
                Err(err) => last_err = Some(err),
            }
        }
        Err(last_err
            .unwrap_or_else(|| anyhow::anyhow!("DNS returned no addresses for {host_port}")))
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum ProxyScheme {
        Socks5,
        Socks5h,
        HttpConnect,
    }

    struct ParsedProxyUrl {
        scheme: ProxyScheme,
        host_port: String,
        auth: Option<(String, String)>,
    }

    fn split_host_and_port(host_port: &str, default_port: Option<u16>) -> Result<(String, u16)> {
        let trimmed = host_port.trim();
        if trimmed.is_empty() {
            bail!("empty host");
        }
        if let Some(after_bracket) = trimmed.strip_prefix('[') {
            let Some((ipv6_host, tail)) = after_bracket.split_once(']') else {
                bail!("invalid IPv6 host: {trimmed}");
            };
            if ipv6_host.is_empty() {
                bail!("empty IPv6 host");
            }
            let port = if let Some(p_str) = tail.strip_prefix(':') {
                p_str
                    .parse::<u16>()
                    .map_err(|_| anyhow::anyhow!("invalid port in {trimmed}"))?
            } else if tail.is_empty() {
                default_port.ok_or_else(|| anyhow::anyhow!("missing port in {trimmed}"))?
            } else {
                bail!("invalid host suffix in {trimmed}");
            };
            if port == 0 {
                bail!("port must be > 0");
            }
            return Ok((ipv6_host.to_string(), port));
        }
        if let Some((host, p_str)) = trimmed.rsplit_once(':')
            && !host.contains(':')
        {
            if host.is_empty() {
                bail!("empty host in {trimmed}");
            }
            let port = p_str
                .parse::<u16>()
                .map_err(|_| anyhow::anyhow!("invalid port in {trimmed}"))?;
            if port == 0 {
                bail!("port must be > 0");
            }
            return Ok((host.to_string(), port));
        }
        let port = default_port.ok_or_else(|| anyhow::anyhow!("missing port in {trimmed}"))?;
        if port == 0 {
            bail!("port must be > 0");
        }
        Ok((trimmed.to_string(), port))
    }

    fn parse_proxy_url(proxy_url: &str) -> Result<ParsedProxyUrl> {
        let trimmed = proxy_url.trim();
        let (scheme, default_port, rest) = if let Some(r) = trimmed.strip_prefix("socks5h://") {
            (ProxyScheme::Socks5h, 1080u16, r)
        } else if let Some(r) = trimmed.strip_prefix("socks5://") {
            (ProxyScheme::Socks5, 1080u16, r)
        } else if let Some(r) = trimmed.strip_prefix("http://") {
            (ProxyScheme::HttpConnect, 8080u16, r)
        } else {
            bail!("unsupported proxy scheme (expected socks5://, socks5h://, or http://)");
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
        if authority.is_empty() {
            bail!("proxy URL host is empty");
        }
        let (auth, hp_raw) = match authority.rsplit_once('@') {
            Some((creds, hp)) => {
                let (u, p) = match creds.split_once(':') {
                    Some((u, p)) => (percent_decode(u), percent_decode(p)),
                    None => (percent_decode(creds), String::new()),
                };
                (Some((u, p)), hp)
            }
            None => (None, authority),
        };
        let (host, port) = split_host_and_port(hp_raw, Some(default_port))?;
        let host_port = if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        Ok(ParsedProxyUrl {
            scheme,
            host_port,
            auth,
        })
    }

    async fn socks5_handshake(
        mut stream: TcpStream,
        target: &str,
        auth: Option<&(String, String)>,
    ) -> Result<TcpStream> {
        let _ = stream.set_nodelay(true);
        if let Some((user, pass)) = auth {
            if user.len() > 255 || pass.len() > 255 {
                bail!("SOCKS5 username/password exceeds 255 bytes");
            }
            stream.write_all(&[0x05, 0x02, 0x00, 0x02]).await?;
        } else {
            stream.write_all(&[0x05, 0x01, 0x00]).await?;
        }
        let mut sel = [0u8; 2];
        stream.read_exact(&mut sel).await?;
        if sel[0] != 0x05 {
            bail!("invalid SOCKS5 version in method reply: {}", sel[0]);
        }
        match sel[1] {
            0x00 => {}
            0x02 => {
                let Some((user, pass)) = auth else {
                    bail!("SOCKS5 proxy requires username/password authentication");
                };
                let mut auth_req = Vec::with_capacity(3 + user.len() + pass.len());
                auth_req.push(0x01);
                auth_req.push(user.len() as u8);
                auth_req.extend_from_slice(user.as_bytes());
                auth_req.push(pass.len() as u8);
                auth_req.extend_from_slice(pass.as_bytes());
                stream.write_all(&auth_req).await?;
                let mut auth_rep = [0u8; 2];
                stream.read_exact(&mut auth_rep).await?;
                if auth_rep[0] != 0x01 || auth_rep[1] != 0x00 {
                    bail!("SOCKS5 authentication failed (status={})", auth_rep[1]);
                }
            }
            0xFF => bail!("SOCKS5 proxy rejected all authentication methods"),
            other => bail!("unsupported SOCKS5 auth method selected: 0x{other:02x}"),
        }

        let (host, port) = split_host_and_port(target, None)?;
        let mut req = Vec::with_capacity(7 + host.len());
        req.extend_from_slice(&[0x05, 0x01, 0x00]);
        if let Ok(ip) = host.parse::<IpAddr>() {
            match ip {
                IpAddr::V4(v4) => {
                    req.push(0x01);
                    req.extend_from_slice(&v4.octets());
                }
                IpAddr::V6(v6) => {
                    req.push(0x04);
                    req.extend_from_slice(&v6.octets());
                }
            }
        } else {
            let host_bytes = host.as_bytes();
            if host_bytes.len() > 255 {
                bail!("SOCKS5 target domain exceeds 255 bytes");
            }
            req.push(0x03);
            req.push(host_bytes.len() as u8);
            req.extend_from_slice(host_bytes);
        }
        req.extend_from_slice(&port.to_be_bytes());
        stream.write_all(&req).await?;
        stream.flush().await?;

        let mut rep_hdr = [0u8; 4];
        stream.read_exact(&mut rep_hdr).await?;
        if rep_hdr[0] != 0x05 {
            bail!("invalid SOCKS5 version in CONNECT reply: {}", rep_hdr[0]);
        }
        if rep_hdr[1] != 0x00 {
            bail!("SOCKS5 CONNECT failed with reply code 0x{:02x}", rep_hdr[1]);
        }
        match rep_hdr[3] {
            0x01 => {
                let mut skip = [0u8; 6];
                stream.read_exact(&mut skip).await?;
            }
            0x04 => {
                let mut skip = [0u8; 18];
                stream.read_exact(&mut skip).await?;
            }
            0x03 => {
                let mut len_b = [0u8; 1];
                stream.read_exact(&mut len_b).await?;
                let mut skip = vec![0u8; len_b[0] as usize + 2];
                stream.read_exact(&mut skip).await?;
            }
            atyp => bail!("invalid SOCKS5 reply ATYP: 0x{atyp:02x}"),
        }
        Ok(stream)
    }

    async fn http_connect_handshake(
        mut stream: TcpStream,
        target: &str,
        auth: Option<&(String, String)>,
    ) -> Result<TcpStream> {
        let _ = stream.set_nodelay(true);
        let (host, port) = split_host_and_port(target, None)?;
        let authority = if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        if authority.bytes().any(|b| b.is_ascii_control()) {
            bail!("invalid target characters for HTTP CONNECT");
        }
        let mut req = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
        if let Some((user, pass)) = auth {
            let token = BASE64_STD.encode(format!("{user}:{pass}").as_bytes());
            req.push_str(&format!("Proxy-Authorization: Basic {token}\r\n"));
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).await?;
        stream.flush().await?;

        let mut resp = Vec::with_capacity(256);
        let mut byte = [0u8; 1];
        loop {
            if resp.len() >= 8192 {
                bail!("HTTP CONNECT response header exceeds 8 KiB");
            }
            let n = stream.read(&mut byte).await?;
            if n == 0 {
                bail!("EOF while reading HTTP CONNECT proxy response");
            }
            resp.push(byte[0]);
            if resp.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let head = String::from_utf8_lossy(&resp);
        let status_line = head.lines().next().unwrap_or("");
        let status_code = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        if !(200..300).contains(&status_code) {
            bail!("HTTP CONNECT proxy rejected tunnel ({status_line})");
        }
        Ok(stream)
    }

    pub async fn connect_tcp_via_proxy(
        target: &str,
        proxy_url: &str,
        bypass: bool,
        timeout: Duration,
    ) -> Result<TcpStream> {
        let parsed = parse_proxy_url(proxy_url)?;
        let deadline = tokio::time::Instant::now() + timeout;
        let stream = connect_tcp_host_marked(&parsed.host_port, bypass, timeout).await?;
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            bail!("proxy handshake timed out");
        }
        let handshake = async {
            match parsed.scheme {
                ProxyScheme::Socks5 | ProxyScheme::Socks5h => {
                    socks5_handshake(stream, target, parsed.auth.as_ref()).await
                }
                ProxyScheme::HttpConnect => {
                    http_connect_handshake(stream, target, parsed.auth.as_ref()).await
                }
            }
        };
        tokio::time::timeout(remaining, handshake).await?
    }

    pub fn bind_udp_marked(bind_addr: &str, bypass: bool) -> Result<UdpSocket> {
        let std_sock = std::net::UdpSocket::bind(bind_addr)?;
        if bypass {
            let _ = apply_bypass_fwmark(&std_sock);
        }
        std_sock.set_nonblocking(true)?;
        Ok(UdpSocket::from_std(std_sock)?)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::connect_tcp_via_proxy;

    async fn spawn_echo_server() -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    while let Ok(n) = s.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        let mut out = b"ECHO:".to_vec();
                        out.extend_from_slice(&buf[..n]);
                        if s.write_all(&out).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        addr
    }

    #[tokio::test]
    async fn socks5_proxy_dialer_tunnels_tcp_and_rejects_bad_auth() {
        let echo_addr = spawn_echo_server().await;

        let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = proxy_listener.local_addr().unwrap();
        let expected_echo = echo_addr;
        tokio::spawn(async move {
            while let Ok((mut s, _)) = proxy_listener.accept().await {
                tokio::spawn(async move {
                    let mut hdr = [0u8; 2];
                    if s.read_exact(&mut hdr).await.is_err() || hdr[0] != 0x05 {
                        return;
                    }
                    let mut methods = vec![0u8; hdr[1] as usize];
                    if s.read_exact(&mut methods).await.is_err() {
                        return;
                    }
                    if methods.contains(&0x02) {
                        let _ = s.write_all(&[0x05, 0x02]).await;
                        let mut ver_ulen = [0u8; 2];
                        if s.read_exact(&mut ver_ulen).await.is_err() || ver_ulen[0] != 0x01 {
                            return;
                        }
                        let mut user = vec![0u8; ver_ulen[1] as usize];
                        if s.read_exact(&mut user).await.is_err() {
                            return;
                        }
                        let mut plen = [0u8; 1];
                        if s.read_exact(&mut plen).await.is_err() {
                            return;
                        }
                        let mut pass = vec![0u8; plen[0] as usize];
                        if s.read_exact(&mut pass).await.is_err() {
                            return;
                        }
                        if user != b"u1" || pass != b"p1" {
                            let _ = s.write_all(&[0x01, 0x01]).await;
                            return;
                        }
                        let _ = s.write_all(&[0x01, 0x00]).await;
                    } else if methods.contains(&0x00) {
                        let _ = s.write_all(&[0x05, 0x00]).await;
                    } else {
                        let _ = s.write_all(&[0x05, 0xFF]).await;
                        return;
                    }

                    let mut req = [0u8; 4];
                    if s.read_exact(&mut req).await.is_err() || req[0] != 0x05 || req[1] != 0x01 {
                        return;
                    }
                    let mut reject = false;
                    match req[3] {
                        0x01 => {
                            let mut ip_port = [0u8; 6];
                            let _ = s.read_exact(&mut ip_port).await;
                        }
                        0x03 => {
                            let mut dlen = [0u8; 1];
                            let _ = s.read_exact(&mut dlen).await;
                            let mut dom_port = vec![0u8; dlen[0] as usize + 2];
                            let _ = s.read_exact(&mut dom_port).await;
                            if &dom_port[..dlen[0] as usize] == b"reject.invalid" {
                                reject = true;
                            }
                        }
                        0x04 => {
                            let mut ip_port = [0u8; 18];
                            let _ = s.read_exact(&mut ip_port).await;
                        }
                        _ => return,
                    }

                    if reject {
                        let _ = s
                            .write_all(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                            .await;
                        return;
                    }

                    let Ok(mut upstream) = tokio::net::TcpStream::connect(expected_echo).await
                    else {
                        let _ = s
                            .write_all(&[0x05, 0x04, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                            .await;
                        return;
                    };
                    let _ = s
                        .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 80])
                        .await;
                    let _ = tokio::io::copy_bidirectional(&mut s, &mut upstream).await;
                });
            }
        });

        // 1. No-auth IPv4 tunnel
        let mut s1 = connect_tcp_via_proxy(
            &echo_addr.to_string(),
            &format!("socks5://{proxy_addr}"),
            false,
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        s1.write_all(b"ping1").await.unwrap();
        let mut buf1 = [0u8; 16];
        let n1 = s1.read(&mut buf1).await.unwrap();
        assert_eq!(&buf1[..n1], b"ECHO:ping1");

        // 2. Auth + socks5h domain tunnel (no local DNS)
        let mut s2 = connect_tcp_via_proxy(
            "mock.target.local:8080",
            &format!("socks5h://u1:p1@{proxy_addr}"),
            false,
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        s2.write_all(b"ping2").await.unwrap();
        let mut buf2 = [0u8; 16];
        let n2 = s2.read(&mut buf2).await.unwrap();
        assert_eq!(&buf2[..n2], b"ECHO:ping2");

        // 3. Bad auth rejected
        let bad_auth = connect_tcp_via_proxy(
            &echo_addr.to_string(),
            &format!("socks5://u1:wrong@{proxy_addr}"),
            false,
            Duration::from_secs(2),
        )
        .await;
        assert!(bad_auth.is_err());

        // 4. Non-zero SOCKS5 reply rejected
        let bad_rep = connect_tcp_via_proxy(
            "reject.invalid:80",
            &format!("socks5h://{proxy_addr}"),
            false,
            Duration::from_secs(2),
        )
        .await;
        assert!(bad_rep.is_err());
    }

    #[tokio::test]
    async fn http_connect_proxy_dialer_tunnels_tcp() {
        let echo_addr = spawn_echo_server().await;

        let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = proxy_listener.local_addr().unwrap();
        let expected_echo = echo_addr;
        tokio::spawn(async move {
            while let Ok((mut s, _)) = proxy_listener.accept().await {
                tokio::spawn(async move {
                    let mut req = Vec::new();
                    let mut tmp = [0u8; 512];
                    loop {
                        let Ok(n) = s.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        req.extend_from_slice(&tmp[..n]);
                        if req.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let req_str = String::from_utf8_lossy(&req);
                    if req_str.contains("forbidden.invalid") {
                        let _ = s
                            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                            .await;
                        return;
                    }
                    if !req_str.contains("Proxy-Authorization: Basic dTE6cDE=") {
                        let _ = s
                            .write_all(
                                b"HTTP/1.1 407 Proxy Auth Required\r\nContent-Length: 0\r\n\r\n",
                            )
                            .await;
                        return;
                    }
                    let Ok(mut upstream) = tokio::net::TcpStream::connect(expected_echo).await
                    else {
                        return;
                    };
                    let _ = s
                        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                        .await;
                    let _ = tokio::io::copy_bidirectional(&mut s, &mut upstream).await;
                });
            }
        });

        let mut s = connect_tcp_via_proxy(
            &echo_addr.to_string(),
            &format!("http://u1:p1@{proxy_addr}"),
            false,
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        s.write_all(b"hello-http").await.unwrap();
        let mut buf = [0u8; 32];
        let n = s.read(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"ECHO:hello-http");

        let denied = connect_tcp_via_proxy(
            "forbidden.invalid:443",
            &format!("http://u1:p1@{proxy_addr}"),
            false,
            Duration::from_secs(2),
        )
        .await;
        assert!(denied.is_err());
    }
}
