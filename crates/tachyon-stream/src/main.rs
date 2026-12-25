//! `tachyon-stream` — Pure-Rust BitTorrent streaming daemon with bounded RAM cache and NAND protection.

#![recursion_limit = "256"]

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Result;
use tachyon_stream::dlna;
use tachyon_stream::engine::{StreamEngine, StreamSettings};
use tachyon_stream::http_api;
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
struct CliArgs {
    bind: String,
    port: u16,
    data_dir: Option<PathBuf>,
    cache_mb: Option<usize>,
    max_peers: Option<usize>,
    proxy_url: Option<String>,
    import_db: Option<PathBuf>,
    import_only: bool,
    read_only: bool,
    dlna: bool,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0".to_string(),
            port: 8090,
            data_dir: None,
            cache_mb: None,
            max_peers: None,
            proxy_url: None,
            import_db: None,
            import_only: false,
            read_only: false,
            dlna: false,
        }
    }
}

fn parse_cli_args(args: &[String]) -> Result<CliArgs> {
    let mut cfg = CliArgs::default();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--port" | "-p" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --port"))?;
                cfg.port = v.parse::<u16>()?;
                i += 2;
            }
            "--bind" | "-b" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --bind"))?;
                cfg.bind = v.clone();
                i += 2;
            }
            "--data-dir" | "-d" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --data-dir"))?;
                cfg.data_dir = Some(PathBuf::from(v));
                i += 2;
            }
            "--cache-mb" | "-c" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --cache-mb"))?;
                cfg.cache_mb = Some(v.parse::<usize>()?);
                i += 2;
            }
            "--max-peers" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --max-peers"))?;
                cfg.max_peers = Some(v.parse::<usize>()?);
                i += 2;
            }
            "--proxy-url" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --proxy-url"))?;
                cfg.proxy_url = Some(v.clone());
                i += 2;
            }
            "--import-db" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --import-db"))?;
                cfg.import_db = Some(PathBuf::from(v));
                i += 2;
            }
            "--import-only" => {
                cfg.import_only = true;
                i += 1;
            }
            "--read-only" | "-r" => {
                cfg.read_only = true;
                i += 1;
            }
            "--dlna" => {
                cfg.dlna = true;
                i += 1;
            }
            other => anyhow::bail!("unknown option: {other}"),
        }
    }
    Ok(cfg)
}

#[cfg(unix)]
fn detach_daemon_session() {
    unsafe extern "C" {
        fn setsid() -> i32;
    }
    let _ = unsafe { setsid() };
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args
        .iter()
        .any(|a| matches!(a.as_str(), "--version" | "-v" | "version"))
    {
        println!("tachyon-stream {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args
        .iter()
        .any(|a| matches!(a.as_str(), "--help" | "-h" | "help"))
    {
        println!(
            "tachyon-stream {}\nUsage: tachyon-stream [--bind 0.0.0.0] [--port 8090] [--data-dir DIR] [--cache-mb 32] [--max-peers 24] [--proxy-url URL] [--import-db FILE] [--import-only] [--read-only] [--dlna]",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }

    let cli = parse_cli_args(&args)?;

    #[cfg(unix)]
    if cli.data_dir.is_some() && !cli.import_only {
        detach_daemon_session();
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(512 * 1024)
        .enable_all()
        .build()?;

    rt.block_on(async move {
        #[cfg(unix)]
        {
            if let Ok(mut sighup) =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())
            {
                tokio::spawn(async move { while sighup.recv().await.is_some() {} });
            }
        }

        let mut initial = StreamSettings::default();
        if let Some(mb) = cli.cache_mb {
            initial.cache_size_mb = mb;
        }
        if let Some(mp) = cli.max_peers {
            initial.connections_limit = mp;
        }
        if let Some(proxy) = cli.proxy_url {
            initial.proxy_url = proxy;
        }
        if cli.dlna {
            initial.enable_dlna = true;
        }
        if cli.read_only {
            initial.read_only_db = true;
        }

        if cli.import_only {
            let Some(ref import_path) = cli.import_db else {
                anyhow::bail!("--import-only requires --import-db <FILE>");
            };
            let engine = StreamEngine::new(cli.port, cli.data_dir, cli.read_only, initial);
            let summary = engine.import_bbolt_file(import_path).await?;
            println!("{}", serde_json::to_string(&summary)?);
            engine.shutdown();
            return Ok(());
        }

        let bind_addr: SocketAddr = format!("{}:{}", cli.bind, cli.port).parse()?;
        let listener = TcpListener::bind(bind_addr).await?;
        let actual_port = listener.local_addr()?.port();

        let engine = StreamEngine::new(actual_port, cli.data_dir, cli.read_only, initial);
        if let Some(ref import_path) = cli.import_db {
            let summary = engine.import_bbolt_file(import_path).await?;
            eprintln!(
                "[tachyon-stream] imported db: torrents={} viewed={} settings_updated={} warnings={}",
                summary.imported_torrents,
                summary.imported_viewed,
                summary.settings_updated,
                summary.warnings.len()
            );
        }
        let settings = engine.get_settings().await;
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);

        if settings.enable_dlna {
            dlna::spawn_ssdp_responder(actual_port, stop_rx.clone());
        }

        let stop_tx_sig = stop_tx.clone();
        tokio::spawn(async move {
            let _ = tokio::signal::ctrl_c().await;
            let _ = stop_tx_sig.send(true);
        });

        eprintln!(
            "[tachyon-stream] listening on {}:{} (cache={} MiB)",
            cli.bind, actual_port, settings.cache_size_mb
        );

        let res = http_api::serve_http(listener, std::sync::Arc::clone(&engine), stop_rx).await;
        engine.shutdown();
        let _ = stop_tx.send(true);
        res
    })
}

#[cfg(test)]
mod tests {
    use super::parse_cli_args;

    #[test]
    fn cli_args_parse_expected_flags() {
        let args: Vec<String> = vec![
            "--bind",
            "127.0.0.1",
            "--port",
            "9099",
            "--cache-mb",
            "48",
            "--max-peers",
            "16",
            "--proxy-url",
            "socks5h://127.0.0.1:2080",
            "--import-db",
            "/tmp/config.db",
            "--import-only",
            "--read-only",
            "--dlna",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let parsed = parse_cli_args(&args).unwrap();
        assert_eq!(parsed.bind, "127.0.0.1");
        assert_eq!(parsed.port, 9099);
        assert_eq!(parsed.cache_mb, Some(48));
        assert_eq!(parsed.max_peers, Some(16));
        assert_eq!(
            parsed.proxy_url.as_deref(),
            Some("socks5h://127.0.0.1:2080")
        );
        assert_eq!(
            parsed.import_db,
            Some(std::path::PathBuf::from("/tmp/config.db"))
        );
        assert!(parsed.import_only);
        assert!(parsed.read_only);
        assert!(parsed.dlna);
    }
}
