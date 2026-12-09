//! Thin CLI entrypoint for the `notatree-uo` Ultima Online shard server.
//!
//! Usage:
//! `uo-server [--bind <ip:port>] [--name <shard-name>]`

use std::env;
use std::net::SocketAddr;
use std::process::ExitCode;

use tracing::{error, info};
use tracing_subscriber::EnvFilter;
use uo_net::NetConfig;
use uo_types::ClientVersion;
use uo_world::{ShardConfig, spawn_shard};

const DEFAULT_BIND_ADDR: &str = "127.0.0.1:2593";

struct CliOptions {
    bind_addr: SocketAddr,
    shard_name: String,
    show_help: bool,
}

fn parse_args<I>(args: I) -> Result<CliOptions, String>
where
    I: IntoIterator<Item = String>,
{
    let mut bind_raw = DEFAULT_BIND_ADDR.to_string();
    let mut shard_name = "NotATree UO".to_string();
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                return Ok(CliOptions {
                    bind_addr: SocketAddr::from(([127, 0, 0, 1], 2593)),
                    shard_name,
                    show_help: true,
                });
            }
            "-b" | "--bind" => {
                bind_raw = iter
                    .next()
                    .ok_or_else(|| "missing value for --bind <ip:port>".to_string())?;
            }
            "--name" => {
                shard_name = iter
                    .next()
                    .ok_or_else(|| "missing value for --name <shard-name>".to_string())?;
            }
            other if other.starts_with("--bind=") => {
                bind_raw = other.trim_start_matches("--bind=").to_string();
            }
            other if other.starts_with("--name=") => {
                shard_name = other.trim_start_matches("--name=").to_string();
            }
            other => {
                return Err(format!(
                    "unknown argument '{other}'. Run with --help for usage."
                ));
            }
        }
    }

    let bind_addr: SocketAddr = bind_raw
        .parse()
        .map_err(|e| format!("invalid --bind address '{bind_raw}': {e}"))?;

    Ok(CliOptions {
        bind_addr,
        shard_name,
        show_help: false,
    })
}

fn print_usage() {
    println!("notatree-uo shard server");
    println!();
    println!("USAGE:");
    println!("    uo-server [--bind <ip:port>] [--name <shard-name>]");
    println!();
    println!("OPTIONS:");
    println!("    -b, --bind <ip:port>      TCP address to bind (default: {DEFAULT_BIND_ADDR})");
    println!("        --name <shard-name>   Shard display name (default: NotATree UO)");
    println!("    -h, --help                Print help information");
}

#[tokio::main]
async fn main() -> ExitCode {
    let opts = match parse_args(env::args().skip(1)) {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    if opts.show_help {
        print_usage();
        return ExitCode::SUCCESS;
    }

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let mut config = ShardConfig {
        shard_name: opts.shard_name,
        net: NetConfig::default(),
        ..ShardConfig::default()
    };
    config.net.bind_addr = opts.bind_addr;

    let shard = match spawn_shard(config).await {
        Ok(handle) => handle,
        Err(err) => {
            error!(bind = %opts.bind_addr, %err, "failed to boot uo-world shard");
            return ExitCode::FAILURE;
        }
    };

    info!(
        local_addr = %shard.local_addr,
        baseline_client = %ClientVersion::DEFAULT_CLASSIC_UO,
        "uo-server ready; press Ctrl-C to shut down"
    );

    if let Err(err) = tokio::signal::ctrl_c().await {
        error!(%err, "failed waiting for Ctrl-C signal");
        shard.shutdown_and_wait().await;
        return ExitCode::FAILURE;
    }

    info!("Ctrl-C received; shutting down shard gracefully");
    shard.shutdown_and_wait().await;
    info!("uo-server stopped cleanly");
    ExitCode::SUCCESS
}
