//! Neutral Fabric node.
//!
//! Usage: seed-fabric [--listen 0.0.0.0:4433] [--seed seeds/twin_rooms_v0.json]

fn arg(args: &[String], flag: &str, default: &str) -> String {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or(default.into())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let listen = arg(&args, "--listen", "0.0.0.0:4433")
        .parse()
        .expect("--listen takes host:port");
    let seed_path = arg(&args, "--seed", "seeds/twin_rooms_v0.json");
    let seed_json =
        std::fs::read_to_string(&seed_path).unwrap_or_else(|e| panic!("reading {seed_path}: {e}"));
    let seed =
        seed_format::Seed::from_json(&seed_json).unwrap_or_else(|e| panic!("{seed_path}: {e}"));
    let world = seed_gen::grow(&seed).unwrap_or_else(|e| panic!("growing {seed_path}: {e}"));
    let mut key_seed = [0u8; 32];
    getrandom::fill(&mut key_seed).expect("OS randomness for the node key");
    let node = seed_fabric::start(
        seed_fabric::FabricConfig {
            world,
            key_seed,
            tick_hz: 60,
        },
        listen,
    )
    .await
    .unwrap_or_else(|e| panic!("starting fabric: {e}"));
    println!(
        "seed-fabric listening on {} (QUIC, TLS 1.3, X25519MLKEM768 only)",
        node.addr
    );
    println!(
        "node key: ML-DSA-65, fingerprint {}",
        seed_core::hash::hash_canonical("the-seed fabric key v0", &node.fabric_key).short()
    );
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        println!(
            "tick {} state_root {}",
            node.tick(),
            node.state_root().short()
        );
    }
}
