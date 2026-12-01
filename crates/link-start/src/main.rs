//! link-start: the Nerve Terminal. Muscle effort out, perceptions in, pixels on screen.
//!
//! Usage:
//!   link-start --leaf [--solo] [--vr]           the Leaf demo (also: `cargo leaf`, `cargo leaf-vr`)
//!   link-start --swarm [--vr | --headless] [--nodes 8] [--bots 30] [--seconds S] [--seed PATH]
//!              [--listen ADDR] [--no-chaos]     a Fabric mesh full of bots (also: `cargo swarm`)
//!
//!   --skin model.glb draws other players' avatars as that character model (cosmetic only).
//!   link-start [--seed seeds/twin_rooms_v0.json] [--record session.motorlog]
//!              [--autopilot TICKS --screenshot out.png] [--tour]        (local kernel)
//!   link-start --connect 127.0.0.1:4433 [--anchor room_b_spawn] [--autopilot TICKS [--hold]]
//!              [--tour] [--side left|right] [--title TEXT]               (Fabric over PQ-QUIC)
//!   link-start --replay session.motorlog        (headless: prints the replayed state root)
//!
//!   --vr renders in a PC VR headset through OpenXR. A build without the `vr` feature that cargo
//!   started rebuilds itself with it.

mod link;
mod shell;
mod tour;
#[cfg(feature = "vr")]
mod vr;
#[cfg(any(test, feature = "vr"))]
mod vr_input;

use std::path::PathBuf;

const LEAF_JSON: &str = include_str!("../../../seeds/leaf_v0.json");
const HALL_JSON: &str = include_str!("../../../seeds/hall_v0.json");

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
    /// A `.glb` character model drawn over other players' avatars. Purely cosmetic.
    pub skin: Option<PathBuf>,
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
    if flag("--vr") && cfg!(not(feature = "vr")) {
        std::process::exit(relaunch_with_vr());
    }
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
    if flag("--swarm") {
        swarm(&args, flag("--vr"), flag("--headless"));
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
        skin: arg_value(&args, "--skin").map(Into::into),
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
    assert!(!vr, "main relaunches a VR request in a build with VR");
    shell::run(conn, opts);
}

/// `--vr` on a build without the `vr` feature: if cargo started us, run the same command again
/// through cargo with the feature on, so `cargo swarm --vr` just works. Returns the exit code.
fn relaunch_with_vr() -> i32 {
    let Some(cargo) = std::env::var_os("CARGO") else {
        eprintln!("this link-start was built without VR support: build it with `--features vr`");
        return 2;
    };
    eprintln!("this link-start was built without VR support; rebuilding with `--features vr`...");
    // Cargo is about to write the VR build where this running program lives. Windows refuses to
    // replace a running program's file but lets it be renamed, so step aside first.
    if let Ok(me) = std::env::current_exe() {
        let aside = me.with_extension("desktop.old");
        let _ = std::fs::remove_file(&aside);
        if let Err(e) = std::fs::rename(&me, &aside) {
            eprintln!("could not move {} aside for the rebuild: {e}", me.display());
        }
    }
    let status = std::process::Command::new(cargo)
        .args([
            "run",
            "--release",
            "-p",
            "link-start",
            "--features",
            "vr",
            "--",
        ])
        .args(std::env::args().skip(1))
        .status();
    match status {
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => {
            eprintln!("could not run cargo: {e}");
            2
        }
    }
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
        skin: None,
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
    let leaf = seed_gen::Seed::from_json(LEAF_JSON).expect("the Leaf recipe is valid");
    let config = seed_fabric::FabricConfig {
        world: seed_gen::grow(&leaf).expect("the Leaf recipe grows"),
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

/// The swarm: a mesh of Fabric nodes keeping the twelve-room hall, bot players roaming, shoving
/// and smashing walls, and you joining live in a window or the headset. `--headless` runs the
/// bots alone. Prints each failover, fraud proof and committee rotation as it happens, and the
/// tick times every five seconds.
fn swarm(args: &[String], vr: bool, headless: bool) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    let flag = |f: &str| args.iter().any(|a| a == f);
    let num = |name: &str, default: u64| {
        arg_value(args, name).map_or(default, |v| {
            v.parse()
                .unwrap_or_else(|_| panic!("{name} takes a number"))
        })
    };
    let seed_json = match arg_value(args, "--seed") {
        Some(path) => {
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {path}: {e}"))
        }
        None => HALL_JSON.into(),
    };
    let seed = seed_gen::Seed::from_json(&seed_json).unwrap_or_else(|e| panic!("{e}"));
    let mut key_seed = [0u8; 32];
    getrandom::fill(&mut key_seed).expect("OS randomness for the node keys");
    let chaos = !flag("--no-chaos");
    let config = seed_fabric::SwarmConfig {
        world: seed_gen::grow(&seed).unwrap_or_else(|e| panic!("{e}")),
        nodes: num("--nodes", 8) as usize,
        bots: seed_gen::spread(&seed, num("--bots", 30) as usize),
        epoch_ticks: 600,
        key_seed,
        chaos: chaos.then_some((20 * 60, 40 * 60)),
    };
    let nodes = config.nodes;
    let mut swarm =
        seed_fabric::Swarm::new(config).unwrap_or_else(|e| panic!("starting the swarm: {e}"));
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let listen: std::net::SocketAddr = arg_value(args, "--listen")
        .unwrap_or("127.0.0.1:0".into())
        .parse()
        .expect("--listen takes host:port");
    let addr = {
        let _inside = runtime.enter();
        swarm
            .listen(listen)
            .unwrap_or_else(|e| panic!("listening on {listen}: {e}"))
    };
    println!(
        "Swarm: {nodes} Fabric nodes, {} bots. Terminals join at {addr} (QUIC, X25519MLKEM768 only):",
        swarm.bots()
    );
    println!("  cargo run --release -p link-start -- --connect {addr} --anchor hall_east");
    if chaos {
        println!(
            "Chaos: at 20 s a sequencer crashes mid-tick; at 40 s another signs dishonest blocks."
        );
    }

    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let seconds = num("--seconds", if headless { 60 } else { 0 });
    let stopped = stop.clone();
    let world = std::thread::spawn(move || {
        let mut shown = Instant::now();
        swarm.run(60, |s, lines| {
            for line in lines {
                println!("{line}");
            }
            if shown.elapsed() >= Duration::from_secs(5) {
                shown = Instant::now();
                println!("{}", s.census());
                println!("  {}", s.stats.activity());
                println!("  {}", s.stats.timing());
            }
            let tick = s.with_mesh(|m| m.tick_count());
            !stopped.load(Ordering::Relaxed) && (seconds == 0 || tick < seconds * 60)
        });
        swarm
    });

    if !headless {
        let mut at = addr;
        if at.ip().is_unspecified() {
            at.set_ip([127, 0, 0, 1].into());
        }
        let opts = Options {
            record: "session.motorlog".into(),
            autopilot: None,
            screenshot: None,
            hold: false,
            tour: false,
            side: None,
            title: "The Seed - Swarm".into(),
            skin: arg_value(args, "--skin").map(Into::into),
        };
        run_terminal(
            link::Connection::new(remote(at, Some("hall_middle".into()))),
            opts,
            vr,
        );
        stop.store(true, Ordering::Relaxed);
    }
    let swarm = world.join().expect("the swarm thread");
    let p95 = seed_fabric::SwarmStats::quantile(&swarm.stats.fabric, 0.95);
    println!("Swarm finished. {}", swarm.census());
    println!("  {}", swarm.stats.activity());
    println!("  {}", swarm.stats.timing());
    println!(
        "  p95 Fabric tick is {} the 60 Hz budget",
        if p95 < seed_fabric::swarm::TICK_BUDGET {
            "within"
        } else {
            "OVER"
        }
    );
    drop(runtime);
}

fn replay(path: &str) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let log = seed_chain::MotorLog::from_bytes(&bytes)?;
    let seed = seed_gen::Seed::from_json(&log.seed_json).map_err(|e| e.to_string())?;
    let world = seed_gen::grow(&seed).map_err(|e| e.to_string())?;
    let u = log.replay(&world)?;
    println!("replayed {} ticks", log.inputs.len());
    println!("tick {} state_root {}", u.tick, u.state_root());
    Ok(())
}
