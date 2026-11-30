//! link-start: the Nerve Terminal. Muscle effort out, perceptions in, pixels on screen.
//!
//! Usage:
//!   link-start [--seed seeds/twin_rooms_v0.json] [--record session.motorlog]
//!              [--autopilot TICKS --screenshot out.png]
//!   link-start --replay session.motorlog        (headless: prints the replayed state root)

mod link;
mod shell;

use std::path::PathBuf;

pub struct Options {
    pub seed_path: PathBuf,
    pub record: PathBuf,
    /// Drive a scripted sprint at the wall for this many ticks, then save and exit.
    pub autopilot: Option<u64>,
    pub screenshot: Option<PathBuf>,
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(path) = arg_value(&args, "--replay") {
        std::process::exit(match replay(&path) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("replay failed: {e}");
                1
            }
        });
    }
    let opts = Options {
        seed_path: arg_value(&args, "--seed")
            .unwrap_or("seeds/twin_rooms_v0.json".into())
            .into(),
        record: arg_value(&args, "--record")
            .unwrap_or("session.motorlog".into())
            .into(),
        autopilot: arg_value(&args, "--autopilot")
            .map(|t| t.parse().expect("--autopilot takes a tick count")),
        screenshot: arg_value(&args, "--screenshot").map(Into::into),
    };
    let seed_json = std::fs::read_to_string(&opts.seed_path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", opts.seed_path.display()));
    let mut key_seed = [0u8; 32];
    getrandom::fill(&mut key_seed).expect("OS randomness for a fresh identity");
    let link = link::LocalLink::new(&seed_json, seed_crypto::Keypair::from_seed(&key_seed))
        .unwrap_or_else(|e| panic!("{e}"));
    shell::run(link, opts);
}

fn replay(path: &str) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let log = seed_chain::MotorLog::from_bytes(&bytes)?;
    let u = log.replay()?;
    println!("replayed {} ticks", log.inputs.len());
    println!("tick {} state_root {}", u.tick, u.state_root());
    Ok(())
}
