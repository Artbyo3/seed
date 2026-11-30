//! M4 acceptance, over real post-quantum QUIC on localhost: one neutral Fabric node, Player A in
//! cell 0 and Player B in cell 1 behind intact concrete.

use seed_core::{Fixed, MotorIntent, Perception, Shape, Vec2};
use seed_crypto::Keypair;
use seed_fabric::{connect, start, Cheat, ClientEvent, ClientHandle, FabricConfig};
use std::time::Duration;

const TWIN: &str = include_str!("../../../seeds/twin_rooms_v0.json");

/// Pull events until `pred` matches one (returning it) or `ticks` perceptions go by.
async fn wait_for(
    c: &mut ClientHandle,
    ticks: u64,
    mut pred: impl FnMut(&ClientEvent) -> bool,
) -> (Option<ClientEvent>, Vec<Perception>) {
    let mut seen = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while (seen.len() as u64) < ticks {
        let ev = tokio::time::timeout_at(deadline, c.events.recv())
            .await
            .expect("timed out")
            .expect("client closed");
        if pred(&ev) {
            return (Some(ev), seen);
        }
        match ev {
            ClientEvent::Tick { perception, .. } => seen.push(perception),
            ClientEvent::Closed(why) => panic!("connection closed: {why}"),
            _ => {}
        }
    }
    (None, seen)
}

/// Discard events that queued up while we were watching the other client.
fn drain(c: &mut ClientHandle) {
    while c.events.try_recv().is_ok() {}
}

fn sees_other_avatar(p: &Perception) -> bool {
    p.bodies
        .iter()
        .any(|b| b.shape == Shape::Avatar && Some(b.id) != p.me)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nerve_boundary_proof() {
    let fabric = start(
        FabricConfig {
            world: seed_gen::grow(&seed_format::Seed::from_json(TWIN).unwrap()).unwrap(),
            key_seed: [3; 32],
            tick_hz: 120,
        },
        "127.0.0.1:0".parse().unwrap(),
    )
    .await
    .unwrap();
    let mut a = connect(
        fabric.addr,
        Keypair::from_seed(&[1; 32]),
        Some("room_a_spawn".into()),
        true,
    )
    .await
    .unwrap();
    let mut b = connect(
        fabric.addr,
        Keypair::from_seed(&[2; 32]),
        Some("room_b_spawn".into()),
        true,
    )
    .await
    .unwrap();
    assert_eq!(
        a.fabric_key_hash, b.fabric_key_hash,
        "both terminals talk to the same Fabric identity"
    );

    // 1. Zero-RAM-leak: A walks around its room while the wall stands.
    a.set_intent(MotorIntent {
        locomotion_dir: Vec2::new(Fixed::ZERO, Fixed::from_milli(500)),
        ..Default::default()
    });
    let (_, intact) = wait_for(&mut b, 180, |_| false).await;
    assert_eq!(intact.len(), 180);
    for p in &intact {
        assert_eq!(p.cell.0, 1);
        assert!(
            p.bodies.iter().all(|x| x.cell.0 == 1),
            "tick {}: a cell-0 body reached B",
            p.tick
        );
        assert!(
            !sees_other_avatar(p),
            "tick {}: B saw an avatar through concrete",
            p.tick
        );
    }
    let leaked = {
        let raw = b.received.lock().unwrap();
        raw.windows(32).any(|w| w == a.player.0)
    };
    assert!(!leaked, "A's identity bytes appeared in B's network stream");
    println!(
        "intact wall: B received {} bytes, 0 bytes of Player A",
        b.received.lock().unwrap().len()
    );

    // 2. Portal emergence: A sprints through the wall; B sees A through the hole.
    a.set_intent(MotorIntent {
        locomotion_dir: Vec2::new(Fixed::ONE, Fixed::ZERO),
        ..Default::default()
    });
    let (hit, before) = wait_for(
        &mut b,
        1_200,
        |e| matches!(e, ClientEvent::Tick { perception, .. } if sees_other_avatar(perception)),
    )
    .await;
    let Some(ClientEvent::Tick { perception, .. }) = hit else {
        panic!("B never saw A through the broken wall")
    };
    let opened = perception.walls[0].open_rects().count();
    let from_a_side = perception.bodies.iter().filter(|x| x.cell.0 == 0).count();
    assert!(opened >= 1 && from_a_side >= 1);
    println!("portal: B sees A at tick {} after {} ticks ({opened} open panel(s), {from_a_side} cell-0 bodies in view)", perception.tick, before.len());
    a.set_intent(MotorIntent::default());

    // Debris pushed through the hole is handed off into B's own cell: one owner, no duplicate.
    let (handoff, _) = wait_for(&mut b, 240, |e| {
        matches!(e, ClientEvent::Tick { perception, .. }
            if perception.bodies.iter().any(|x| x.shape == Shape::Debris && x.cell.0 == 1))
    })
    .await;
    let Some(ClientEvent::Tick { perception, .. }) = handoff else {
        panic!("no debris crossed into cell 1")
    };
    let mut ids: Vec<_> = perception.bodies.iter().map(|x| x.id).collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n, "an entity appeared twice in one perception");

    // 3. An honest player reaching beyond arm's length (a shove while looking up, as a mouse
    //    click does) is clamped by the client, never refused, and keeps moving afterwards.
    drain(&mut a);
    a.set_intent(MotorIntent {
        locomotion_dir: Vec2::new(Fixed::from_milli(-500), Fixed::ZERO),
        right_hand_target: seed_core::Vec3::from_mm(0, 1_450, 850),
        jump_effort: Fixed::from_int(3),
        ..Default::default()
    });
    let (refused, reaching) =
        wait_for(&mut a, 90, |e| matches!(e, ClientEvent::Rejected { .. })).await;
    assert!(
        refused.is_none(),
        "an honest over-reach was refused: {refused:?}"
    );
    let moved = (reaching.first().unwrap().eye - reaching.last().unwrap().eye).length();
    assert!(
        moved > Fixed::from_milli(500),
        "A must keep moving after over-reaching, moved {moved}"
    );
    a.set_intent(MotorIntent::default());

    // 3a. Tampered client: each forged frame is refused with the reason, and the honest chain goes on.
    for (cheat, reason) in [
        (Cheat::OverLimitForce, "EffortOutOfBounds"),
        (Cheat::BadSignature, "BadSignature"),
        (Cheat::ReplayFrame, "ReplayedOrStaleTick"),
    ] {
        drain(&mut a);
        a.cheat(cheat);
        let (ev, _) = wait_for(&mut a, 120, |e| matches!(e, ClientEvent::Rejected { .. })).await;
        let Some(ClientEvent::Rejected { reason: got, .. }) = ev else {
            panic!("{cheat:?} was not rejected")
        };
        assert!(got.contains(reason), "{cheat:?}: {got}");
        println!("{cheat:?} rejected: {got}");
    }
    let (stray, _) = wait_for(&mut a, 60, |e| matches!(e, ClientEvent::Rejected { .. })).await;
    assert!(
        stray.is_none(),
        "honest frames after the cheats must be accepted: {stray:?}"
    );

    // 3b. Tampered Fabric: the node signs a block with fudged physics; the witness proves it.
    drain(&mut a);
    drain(&mut b);
    b.cheat(Cheat::TamperFabric);
    for c in [&mut a, &mut b] {
        let (ev, _) = wait_for(c, 120, |e| matches!(e, ClientEvent::Fraud { .. })).await;
        let Some(ClientEvent::Fraud {
            verified,
            diverging_cells,
            tick,
        }) = ev
        else {
            panic!("no fraud proof broadcast")
        };
        assert!(verified, "the fraud proof must verify objectively");
        assert_eq!(
            diverging_cells.iter().map(|c| c.0).collect::<Vec<_>>(),
            vec![0]
        );
        println!("fraud proof at tick {tick}: verified, diverging cells {diverging_cells:?}");
    }
    let t = fabric.tick();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(fabric.tick() > t, "the clock keeps running");
}
