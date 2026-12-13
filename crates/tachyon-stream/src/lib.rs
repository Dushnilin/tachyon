//! `tachyon-stream` — Pure-Rust BitTorrent streaming daemon library with bounded RAM cache and NAND protection.

#![recursion_limit = "256"]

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

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub use engine::{StreamEngine, StreamSettings};
pub use net_mark::{BYPASS_FWMARK_U32, TUN_BYPASS_FWMARK_U32, bypass_fwmark, set_bypass_fwmark};
pub use storage::is_safe_disk_cache_path_with_mounts;

pub(crate) mod net_mark {
    use std::net::SocketAddr;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use anyhow::Result;
    use tokio::net::{TcpSocket, TcpStream, UdpSocket, lookup_host};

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

    pub fn bind_udp_marked(bind_addr: &str, bypass: bool) -> Result<UdpSocket> {
        let std_sock = std::net::UdpSocket::bind(bind_addr)?;
        if bypass {
            let _ = apply_bypass_fwmark(&std_sock);
        }
        std_sock.set_nonblocking(true)?;
        Ok(UdpSocket::from_std(std_sock)?)
    }
}
