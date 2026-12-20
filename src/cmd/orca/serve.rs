//! `orca serve`: runs Orca on a free loopback port, with the reverse proxy in front of
//! it on `<--address>:<--port>` (default 127.0.0.1:6768), until Orca exits.

use std::ffi::OsStr;
use std::ffi::OsString;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::os::unix::process::CommandExt;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitStatus;
use std::sync::Arc;

use anyhow::Context;
use nix::sys::signal::Signal;
use nix::sys::signal::killpg;
use nix::unistd::Pid;
use tokio::signal::unix::SignalKind;
use tokio::signal::unix::signal;

use super::pairing;
use super::pairing::Pairer;
use super::proxy;
use super::proxy::Proxy;
use crate::platform::exec::exec;

const DEFAULT_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const DEFAULT_PORT: u16 = 6768;

const SERVE_USAGE: &str =
  "usage: orca serve [--address <ip>] [--port <port>] [orca serve options...]

Starts Orca on a private loopback port and serves it, with its web client, on
http://<address>:<port>. Its web client page comes with a shared pairing, so browsers
need no pairing step, and anything that can reach the port gets full access to Orca:
put your own authentication in front of it (e.g. nginx with SSO).

Options:
  --address <ip>  The address to listen on (default 127.0.0.1). 0.0.0.0 (or ::)
                  listens on every interface, with no authentication.
  --port <port>   The port to listen on (default 6768)

Other options go to Orca's serve (shown below), except --bind, --pairing-address
and --mobile-pairing: Orca stays on loopback, behind the proxy.
";

/// The signals passed on to Orca.
const SIGNALS: [(SignalKind, Signal); 4] = [
  (SignalKind::interrupt(), Signal::SIGINT),
  (SignalKind::terminate(), Signal::SIGTERM),
  (SignalKind::hangup(), Signal::SIGHUP),
  (SignalKind::quit(), Signal::SIGQUIT),
];

/// Serves the Orca install in `dir`. It exits with Orca's exit code.
pub fn serve(
  dir: &Path,
  args: &[OsString],
) -> anyhow::Result<()> {
  let app_run = dir.join("AppRun");
  let mut orca_args: Vec<OsString> = Vec::new();
  if nix::unistd::geteuid().is_root() && !has_no_sandbox(args) {
    // As root Chromium refuses to start without it
    orca_args.push("--no-sandbox".into());
  }
  orca_args.push("serve".into());

  // Subcommands (serve service ..., serve reset-identity) and help go straight to Orca
  let subcommand = args
    .first()
    .is_some_and(|arg| !arg.as_encoded_bytes().starts_with(b"-"));
  if subcommand {
    orca_args.extend_from_slice(args);
    return run_exec(&app_run, &orca_args);
  }
  if args.iter().any(|arg| arg == "--help" || arg == "-h") {
    println!("{SERVE_USAGE}");
    orca_args.push("--help".into());
    return run_exec(&app_run, &orca_args);
  }

  let (address, own_args) = serve_args(args)?;

  // Listen first, so a port that's taken fails before Orca starts
  let listener = TcpListener::bind(address).with_context(|| format!("listen on {address}"))?;
  listener.set_nonblocking(true)?;
  if !address.ip().is_loopback() {
    // Every client reaches Orca from the proxy on loopback, which Orca always accepts,
    // so its own checks on client addresses don't apply either
    eprintln!(
      "orca: warning: listening on {address} with no authentication. Anything that can reach it gets full access to Orca, including its terminals."
    );
  }
  let internal = free_loopback_port()?;
  let state_dir = pairing::state_dir()?;

  orca_args.extend(
    [
      "--bind",
      "127.0.0.1",
      "--port",
      &internal.port().to_string(),
      "--pairing-address",
      "127.0.0.1",
    ]
    .map(OsString::from),
  );
  orca_args.extend(own_args);

  let runtime = tokio::runtime::Builder::new_multi_thread()
    .enable_all()
    .build()?;
  let _guard = runtime.enter();

  // Catch signals before starting Orca, so none is missed in between
  let mut signals = Vec::new();
  for (kind, sig) in SIGNALS {
    signals.push((signal(kind)?, sig));
  }

  // Started from this (main) thread, which lives as long as the process: Orca's
  // parent-death signal follows the thread that started it
  let mut child = orca_command(&app_run, &orca_args)
    // Its own process group, so a terminal's Ctrl+C reaches it once, through us
    .process_group(0)
    .spawn()
    .with_context(|| format!("run {}", app_run.display()))?;
  let group = Pid::from_raw(i32::try_from(child.id())?);

  for (mut stream, sig) in signals {
    runtime.spawn(async move {
      while stream.recv().await.is_some() {
        // The whole group, as a terminal would
        let _ = killpg(group, sig);
      }
    });
  }

  let proxy = Arc::new(Proxy::new(internal));
  let pairer = Pairer {
    cli: dir.join("resources").join("bin").join("orca-ide"),
    state_dir,
    endpoint: format!("ws://{internal}"),
  };
  runtime.spawn(proxy::serve(
    tokio::net::TcpListener::from_std(listener)?,
    Arc::clone(&proxy),
  ));
  runtime.spawn(proxy::maintain(proxy, pairer, proxy::location(address)));

  let status = child.wait()?;
  std::process::exit(exit_code(status));
}

/// The command that starts Orca. Through `setpriv --pdeathsig` when it is installed,
/// so Orca is stopped even if this process is killed outright (Rust's safe API can't
/// set a parent-death signal itself).
fn orca_command(
  app_run: &Path,
  args: &[OsString],
) -> Command {
  let mut cmd = match find_in_path("setpriv") {
    Some(setpriv) => {
      let mut cmd = Command::new(setpriv);
      cmd.args(["--pdeathsig", "SIGTERM", "--"]).arg(app_run);
      cmd
    }
    None => Command::new(app_run),
  };
  cmd.args(args);
  cmd
}

fn find_in_path(name: &str) -> Option<PathBuf> {
  std::env::split_paths(&std::env::var_os("PATH")?)
    .map(|dir| dir.join(name))
    .find(|path| path.is_file())
}

fn run_exec(
  bin: &Path,
  args: &[OsString],
) -> anyhow::Result<()> {
  match exec(Command::new(bin).args(args)).with_context(|| format!("run {}", bin.display()))? {}
}

/// Splits serve's arguments into the proxy's own address (`--address`, `--port`) and
/// Orca's.
fn serve_args(args: &[OsString]) -> anyhow::Result<(SocketAddr, Vec<OsString>)> {
  let mut address = DEFAULT_ADDRESS;
  let mut port = DEFAULT_PORT;
  let mut orca = Vec::new();

  let mut args = args.iter();
  while let Some(arg) = args.next() {
    let (name, value) = match arg.to_str().and_then(|arg| arg.split_once('=')) {
      Some((name, value)) => (name, Some(value)),
      None => (arg.to_str().unwrap_or_default(), None),
    };
    match name {
      "--address" | "--port" => {
        let value = match value {
          Some(value) => value,
          None => args
            .next()
            .and_then(|value| value.to_str())
            .with_context(|| format!("{name} needs a value"))?,
        };
        if name == "--address" {
          // A literal IP, like Orca's --bind: a host name may stand for several
          address = value.parse().map_err(|_| {
            anyhow::anyhow!(
              "invalid --address {value:?}: use an IP address such as 127.0.0.1 or 0.0.0.0"
            )
          })?;
        } else {
          port = value
            .parse()
            .ok()
            .filter(|port| *port != 0)
            .with_context(|| format!("invalid --port {value:?}"))?;
        }
      }
      "--bind" | "--pairing-address" | "--mobile-pairing" => anyhow::bail!(
        "{name} isn't supported: Orca stays on loopback, behind the proxy on --address and --port"
      ),
      _ => orca.push(arg.clone()),
    }
  }
  Ok((SocketAddr::new(address, port), orca))
}

fn has_no_sandbox(args: &[OsString]) -> bool {
  args
    .iter()
    .any(|arg| arg == OsStr::new("--no-sandbox") || arg == OsStr::new("-no-sandbox"))
}

fn free_loopback_port() -> anyhow::Result<SocketAddr> {
  let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("find a free port")?;
  Ok(listener.local_addr()?)
}

/// Orca's exit code, or 128+signal when a signal ended it, as a shell reports it.
fn exit_code(status: ExitStatus) -> i32 {
  status
    .code()
    .or_else(|| status.signal().map(|sig| 128 + sig))
    .unwrap_or(1)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
  }

  #[test]
  fn splits_serve_args() -> anyhow::Result<()> {
    let (address, orca) = serve_args(&args(&["--supervise", "--port", "8080", "--json"]))?;
    assert_eq!(address, "127.0.0.1:8080".parse()?);
    assert_eq!(orca, args(&["--supervise", "--json"]));

    let (address, orca) = serve_args(&args(&["--address=::", "--port=1"]))?;
    assert_eq!(address, "[::]:1".parse()?);
    assert_eq!(orca, Vec::<OsString>::new());

    assert!(serve_args(&args(&["--port", "0"])).is_err());
    assert!(serve_args(&args(&["--port"])).is_err());
    assert!(serve_args(&args(&["--address", "localhost"])).is_err());
    assert!(serve_args(&args(&["--bind=0.0.0.0"])).is_err());
    Ok(())
  }
}
