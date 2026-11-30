//! link-start: the Nerve Terminal. Muscle effort out, perceptions in, pixels on screen.
//!
//! Usage:
//!   link-start --leaf [--solo] [--vr]           the Leaf demo (also: `cargo leaf`, `cargo leaf-vr`)
//!   link-start [--seed seeds/twin_rooms_v0.json] [--record session.motorlog]
//!              [--autopilot TICKS --screenshot out.png] [--tour]        (local kernel)
//!   link-start --connect 127.0.0.1:4433 [--anchor room_b_spawn] [--autopilot TICKS [--hold]]
//!              [--tour] [--side left|right] [--title TEXT]               (Fabric over PQ-QUIC)
//!   link-start --replay session.motorlog        (headless: prints the replayed state root)
//!
//!   --vr renders in a PC VR headset through OpenXR (build with `--features vr`).

mod link;
mod shell;
mod tour;
#[cfg(feature = "vr")]
mod vr;
#[cfg(any(test, feature = "vr"))]
mod vr_input;

use std::path::PathBuf;

const LEAF_JSON: &str = include_str!("../../../seeds/leaf_v0.json");

pub struct Options {
    pub record: PathBuf,
    /// Drive a scripted sprint at the wall for this many ticks, then save and exit.
    pub autopilot: Option<u64>,
    pub screenshot: Option<PathBuf>,
    /// With --autopilot: stand still and watch instead of sprinting.
    pub hold: bool,
    /// Show the guided tour checklist.
    pub tour: bool,
    /// Place the window on the left or right half of the screen.
    pub side: Option<String>,
    pub title: String,
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn fresh_keypair() -> seed_crypto::Keypair {
    let mut key_seed = [0u8; 32];
    getrandom::fill(&mut key_seed).expect("OS randomness for a fresh identity");
    seed_crypto::Keypair::from_seed(&key_seed)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    if let Some(path) = arg_value(&args, "--replay") {
        std::process::exit(match replay(&path) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("replay failed: {e}");
                1
            }
        });
    }
    if flag("--leaf") {
        leaf(flag("--solo"), flag("--vr"));
        return;
    }
    let opts = Options {
        record: arg_value(&args, "--record")
            .unwrap_or("session.motorlog".into())
            .into(),
        autopilot: arg_value(&args, "--autopilot")
            .map(|t| t.parse().expect("--autopilot takes a tick count")),
        screenshot: arg_value(&args, "--screenshot").map(Into::into),
        hold: flag("--hold"),
        tour: flag("--tour"),
        side: arg_value(&args, "--side"),
        title: arg_value(&args, "--title").unwrap_or("The Seed - link-start".into()),
    };
    let link = match arg_value(&args, "--connect") {
        Some(addr) => {
            let addr = addr.parse().expect("--connect takes host:port");
            remote(addr, arg_value(&args, "--anchor"))
        }
        None => {
            let path = arg_value(&args, "--seed").unwrap_or("seeds/twin_rooms_v0.json".into());
            let seed_json =
                std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {path}: {e}"));
            local(&seed_json)
        }
    };
    run_terminal(link::Connection::new(link), opts, flag("--vr"));
}

/// Open the terminal: in the headset with `vr`, otherwise in a desktop window.
fn run_terminal(conn: link::Connection, opts: Options, vr: bool) {
    #[cfg(feature = "vr")]
    if vr {
        return vr::run(conn, opts);
    }
    if vr {
        eprintln!("this link-start was built without VR support: use `cargo leaf-vr`, or build with `--features vr`");
        std::process::exit(2);
    }
    shell::run(conn, opts);
}

fn local(seed_json: &str) -> link::Link {
    link::Link::Local(Box::new(
        link::LocalLink::new(seed_json, fresh_keypair()).unwrap_or_else(|e| panic!("{e}")),
    ))
}

fn remote(addr: std::net::SocketAddr, anchor: Option<String>) -> link::Link {
    link::Link::Remote(
        link::RemoteLink::connect(addr, fresh_keypair(), anchor)
            .unwrap_or_else(|e| panic!("connecting to {addr}: {e}")),
    )
}

/// The Leaf demo. Solo: one player on a local kernel. Otherwise: a Fabric node in this process,
/// Player A here, and Player B as a desktop window in a second process beside it. With `vr`,
/// Player A plays in the headset.
fn leaf(solo: bool, vr: bool) {
    let opts = |side: Option<&str>, title: &str| Options {
        record: "session.motorlog".into(),
        autopilot: None,
        screenshot: None,
        hold: false,
        tour: true,
        side: side.map(Into::into),
        title: title.into(),
    };
    if solo {
        run_terminal(
            link::Connection::new(local(LEAF_JSON)),
            opts(None, "The Seed - Leaf (solo)"),
            vr,
        );
        return;
    }

    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let mut key_seed = [0u8; 32];
    getrandom::fill(&mut key_seed).expect("OS randomness for the node key");
    let config = seed_fabric::FabricConfig {
        seed_json: LEAF_JSON.into(),
        key_seed,
        tick_hz: 60,
    };
    let fabric = runtime
        .block_on(seed_fabric::start(config, "127.0.0.1:0".parse().unwrap()))
        .unwrap_or_else(|e| panic!("starting the Fabric: {e}"));
    let addr = fabric.addr.to_string();
    println!("Leaf: Fabric node on {addr} (QUIC, X25519MLKEM768). Close Player A's window to end the demo.");

    let mut player_b = std::process::Command::new(std::env::current_exe().expect("own path"))
        .args([
            "--connect",
            &addr,
            "--anchor",
            "room_b_spawn",
            "--tour",
            "--side",
            "right",
        ])
        .args(["--title", "The Seed - Leaf - Player B (heart)"])
        .spawn()
        .expect("starting Player B's terminal");
    run_terminal(
        link::Connection::new(remote(fabric.addr, Some("room_a_spawn".into()))),
        opts(Some("left"), "The Seed - Leaf - Player A (stem)"),
        vr,
    );
    let _ = player_b.kill();
    let _ = player_b.wait();
    drop(runtime);
}

fn replay(path: &str) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let log = seed_chain::MotorLog::from_bytes(&bytes)?;
    let u = log.replay()?;
    println!("replayed {} ticks", log.inputs.len());
    println!("tick {} state_root {}", u.tick, u.state_root());
    Ok(())
}
