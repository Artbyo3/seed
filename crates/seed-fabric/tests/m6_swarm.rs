//! Stress: 30 bots roam, shove and smash walls across the twelve-room hall on an 8-node mesh
//! while a human terminal joins live over post-quantum QUIC. A sequencer crashes mid-tick and
//! another signs a dishonest block; the world keeps going. Prints p50/p95/max tick times.
//!
//! Timing is asserted against the 60 Hz budget only in release builds:
//! `cargo test --release -p seed-fabric --test m6_swarm -- --nocapture`.

use seed_core::{Fixed, MotorIntent, Vec2};
use seed_crypto::Keypair;
use seed_fabric::swarm::TICK_BUDGET;
use seed_fabric::{connect, ClientEvent, Swarm, SwarmConfig, SwarmStats};
use std::time::Duration;

const HALL: &str = include_str!("../../../seeds/hall_v0.json");
const TICKS: u64 = 900;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn thirty_bots_and_a_live_human_on_an_eight_node_mesh() {
    let hall = seed_format::Seed::from_json(HALL).unwrap();
    let mut swarm = Swarm::new(SwarmConfig {
        world: seed_gen::grow(&hall).unwrap(),
        nodes: 8,
        bots: seed_gen::spread(&hall, 30),
        epoch_ticks: 600,
        key_seed: [5; 32],
        chaos: Some((300, 600)),
    })
    .unwrap();
    let addr = swarm.listen("127.0.0.1:0".parse().unwrap()).unwrap();

    let mut world = tokio::task::spawn_blocking(move || {
        let mut log = Vec::new();
        swarm.run(0, |s, lines| {
            log.extend(lines.iter().cloned());
            s.with_mesh(|m| m.tick_count()) < TICKS
        });
        (swarm, log)
    });

    // The human joins once the world is already running.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut human = connect(
        addr,
        Keypair::from_seed(&[77; 32]),
        Some("hall_middle".into()),
        false,
    )
    .await
    .expect("a terminal joins the running swarm");
    human.set_intent(MotorIntent {
        locomotion_dir: Vec2::new(Fixed::from_milli(500), Fixed::ZERO),
        ..Default::default()
    });

    let (mut seen, mut frauds, mut refused) = (Vec::new(), Vec::new(), Vec::new());
    let (swarm, log) = loop {
        tokio::select! {
            finished = &mut world => break finished.unwrap(),
            ev = human.events.recv() => match ev {
                Some(ClientEvent::Tick { perception, .. }) => seen.push(perception),
                Some(ClientEvent::Fraud { tick, verified, .. }) => frauds.push((tick, verified)),
                Some(ClientEvent::Rejected { tick, reason }) => refused.push((tick, reason)),
                Some(ClientEvent::Closed(why)) => panic!("the swarm dropped the human: {why}"),
                None => panic!("the human terminal closed"),
            },
        }
    };
    for line in &log {
        println!("{line}");
    }
    let s: &SwarmStats = &swarm.stats;
    println!("{}", swarm.census());
    println!("{}", s.activity());
    println!("{}", s.timing());
    println!(
        "human: {} perceptions while the world ran, {} fraud notices",
        seen.len(),
        frauds.len()
    );

    assert_eq!(s.fabric.len() as u64, TICKS);
    assert!(
        s.crossings > 0 && s.cross_node > 0,
        "bodies crossed between nodes"
    );
    assert!(s.fractures > 0, "bots broke walls");
    assert_eq!(s.rejected_frames, 0, "every honest bot frame was admitted");
    assert!(
        s.failovers >= 1,
        "a witness took over from the crashed sequencer"
    );
    assert_eq!(
        (s.frauds, s.ejected),
        (1, 1),
        "the dishonest node was proven and ejected"
    );
    assert!(
        s.rotations >= 1,
        "committees rotated at the epoch checkpoint"
    );
    swarm.with_mesh(|m| {
        assert_eq!(m.players(), 31);
        for c in m.cells() {
            let roots = m.replica_roots(c);
            assert_eq!(roots.len(), 3);
            assert!(roots.iter().all(|(_, r)| *r == roots[0].1));
        }
    });

    assert!(seen.len() > 100, "the human perceived the live world");
    assert!(
        refused.is_empty(),
        "the human's frames were refused: {refused:?}"
    );
    let walked = (seen.first().unwrap().eye - seen.last().unwrap().eye).length();
    assert!(walked > Fixed::ONE, "the human walked, moved {walked}");
    assert!(
        frauds.iter().any(|&(_, verified)| verified),
        "the human was told about the proven fraud"
    );

    if cfg!(not(debug_assertions)) {
        let p95 = SwarmStats::quantile(&s.fabric, 0.95);
        assert!(
            p95 < TICK_BUDGET,
            "p95 Fabric tick {p95:?} over the 60 Hz budget"
        );
    }
}
