//! Multi-node Fabric acceptance: six nodes share the twelve-room hall, three per cell. Through
//! cross-node handoffs, a sequencer crash, a dishonest block and two committee rotations, the
//! mesh stays bit-identical to one universe stepped with the same inputs.

use seed_chain::{apply_tick, MotorSigner, TickInput};
use seed_core::{CellId, Fixed, MotorIntent, PlayerId, Universe, Vec2, Vec3};
use seed_crypto::Keypair;
use seed_fabric::{Mesh, MeshConfig, MeshEvent, NodeFault};
use std::collections::{BTreeMap, BTreeSet};

const HALL: &str = include_str!("../../../seeds/hall_v0.json");

struct Player {
    signer: MotorSigner,
    east: bool,
}

/// One whole-universe input from every cell's committed block.
fn merged_input(mesh: &Mesh) -> TickInput {
    let blocks = mesh.blocks();
    let mut input = TickInput {
        tick: mesh.tick_count(),
        spawns: blocks
            .values()
            .flat_map(|b| b.input.spawns.clone())
            .collect(),
        frames: blocks
            .values()
            .flat_map(|b| b.input.frames.clone())
            .collect(),
    };
    input.frames.sort_by_key(|f| f.player);
    input
}

#[test]
fn mesh_hands_off_fails_over_ejects_and_rotates_without_losing_a_bit() {
    let mut mesh = Mesh::new(MeshConfig {
        world: seed_gen::grow(&seed_format::Seed::from_json(HALL).unwrap()).unwrap(),
        nodes: 6,
        epoch_ticks: 300,
        key_seed: [42; 32],
    })
    .unwrap();
    let seed = seed_format::Seed::from_json(HALL).unwrap();
    let mut reference: Universe = seed_gen::grow(&seed).unwrap().universe;
    let spans = seed.cell_spans();

    let mut players: Vec<Player> = (0..12u8)
        .map(|i| {
            let signer = MotorSigner::new(Keypair::from_seed(&[i + 100; 32]), 1_000 + i as u64);
            let cell = (i as usize * 5) % spans.len();
            let x = spans[cell].x0 + 2_000 + (i as i64 % 3) * 1_500;
            let z = if i % 2 == 0 { -600 } else { 600 };
            mesh.join(
                signer.keypair().public().clone(),
                signer.session_nonce(),
                CellId(cell as u32),
                Vec3::from_mm(x, 1_000, z),
            )
            .unwrap();
            Player {
                signer,
                east: i % 2 == 0,
            }
        })
        .collect();

    let mut events: Vec<MeshEvent> = Vec::new();
    let (mut cross_node, mut crossings, mut fractures, mut redone) = (0, 0, 0, 0);
    let mut avatar_handoffs = 0;
    let mut crashed = None;
    let mut dishonest = None;
    for tick in 1..=900u64 {
        if tick == 150 {
            // Crash the sequencer of the busiest cell in the middle of its next tick.
            let busiest = *mesh
                .cells()
                .iter()
                .max_by_key(|&&c| {
                    players
                        .iter()
                        .filter(|p| mesh.cell_of(p.signer.player()) == Some(c))
                        .count()
                })
                .unwrap();
            let node = mesh.sequencer(busiest).unwrap();
            mesh.set_fault(node, NodeFault::CrashMidTick);
            crashed = Some((busiest, node));
        }
        if tick == 450 {
            let node = mesh.sequencer(CellId(4)).unwrap();
            mesh.set_fault(node, NodeFault::SignDishonestBlock);
            dishonest = Some(node);
        }

        let before: Vec<(CellId, _)> = players
            .iter()
            .filter_map(|p| mesh.cell_of(p.signer.player()))
            .map(|c| (c, mesh.sequencer(c)))
            .collect();
        let report = mesh.tick();
        assert_eq!(report.tick, tick);
        cross_node += report.cross_node;
        crossings += report.crossings;
        fractures += report.fractures;
        redone += report.attempts - 1;
        events.extend(report.events);

        for (p, (cell, seq)) in players.iter().zip(&before) {
            let now = mesh.cell_of(p.signer.player()).unwrap();
            if now != *cell && mesh.sequencer(now) != *seq {
                avatar_handoffs += 1;
            }
        }
        apply_tick(&mut reference, &merged_input(&mesh));
        assert_eq!(
            mesh.state_root(),
            reference.state_root(),
            "tick {tick}: mesh diverged from one universe"
        );
        for cell in mesh.cells() {
            let roots = mesh.replica_roots(cell);
            assert_eq!(
                roots.len(),
                3,
                "tick {tick}: cell {} has a full committee",
                cell.0
            );
            assert!(
                roots.iter().all(|(_, r)| *r == roots[0].1),
                "tick {tick}: replicas of cell {} disagree",
                cell.0
            );
        }
        let world = mesh.assemble();
        let ids: Vec<_> = world
            .cells
            .values()
            .flat_map(|c| c.bodies.iter().map(|b| b.id))
            .collect();
        assert_eq!(
            ids.len(),
            ids.iter().collect::<BTreeSet<_>>().len(),
            "tick {tick}: an entity is in two cells"
        );
        for node in mesh.node_ids() {
            for cell in mesh.held_by(node) {
                assert!(
                    mesh.committee(cell).contains(&node),
                    "tick {tick}: {node} holds cell {} without a seat",
                    cell.0
                );
            }
        }

        for p in &mut players {
            let me = p.signer.player();
            let here = mesh
                .perception(me)
                .expect("every player perceives every tick");
            // Turn around at either end of the hall.
            if here.eye.x < Fixed::from_int(3) {
                p.east = true;
            } else if here.eye.x > Fixed::from_int(97) {
                p.east = false;
            }
            let dir = if p.east { Fixed::ONE } else { -Fixed::ONE };
            let intent = MotorIntent {
                locomotion_dir: Vec2::new(dir, Fixed::ZERO),
                right_hand_target: Vec3::from_mm(0, 300, 700),
                ..Default::default()
            };
            mesh.submit(p.signer.frame(tick + 1, intent.clamped()))
                .unwrap();
        }
    }

    let rejected: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, MeshEvent::Rejected { .. }))
        .collect();
    assert!(
        rejected.is_empty(),
        "honest frames were refused: {rejected:?}"
    );

    let (busiest, crashed) = crashed.unwrap();
    assert!(events
        .iter()
        .any(|e| matches!(e, MeshEvent::Down { node, .. } if *node == crashed)));
    assert!(
        events.iter().any(|e| matches!(e, MeshEvent::Failover { cell, from, .. } if *cell == busiest && *from == crashed)),
        "a witness took over cell {} from the crashed sequencer: {events:?}",
        busiest.0
    );
    let dishonest = dishonest.unwrap();
    let proven = events.iter().find_map(|e| match e {
        MeshEvent::FraudProven {
            accused,
            by,
            verified_by,
            cell,
            ..
        } if *accused == dishonest => Some((*by, *verified_by, *cell)),
        _ => None,
    });
    let (by, verified_by, cell) = proven.expect("a witness proved the dishonest block");
    assert_ne!(by, dishonest);
    assert_ne!(verified_by, dishonest);
    assert_eq!(cell, CellId(4));
    assert!(events.contains(&MeshEvent::Ejected {
        node: dishonest,
        tick: 450
    }));
    assert!(!mesh.is_eligible(dishonest) && !mesh.is_eligible(crashed));
    assert!(mesh
        .node_ids()
        .iter()
        .all(|&n| mesh.is_eligible(n) || mesh.held_by(n).is_empty()));
    let rotations: Vec<u64> = events
        .iter()
        .filter_map(|e| match e {
            MeshEvent::Rotated { epoch, .. } => Some(*epoch),
            _ => None,
        })
        .collect();
    assert_eq!(rotations, vec![1, 2]);

    let avatar_cells: BTreeMap<PlayerId, CellId> = players
        .iter()
        .map(|p| (p.signer.player(), mesh.cell_of(p.signer.player()).unwrap()))
        .collect();
    println!(
        "900 ticks on 6 nodes: {crossings} crossings ({cross_node} between nodes, {avatar_handoffs} avatars), {fractures} fractures, \
         {redone} ticks re-run, rotations {rotations:?}; players now in cells {:?}",
        avatar_cells.values().map(|c| c.0).collect::<Vec<_>>()
    );
    assert!(
        avatar_handoffs > 0,
        "an avatar and its motor session must cross between nodes"
    );
    assert!(
        cross_node > 0,
        "bodies must cross between cells sequenced by different nodes"
    );
    assert!(fractures > 0, "players must break walls");
    assert_eq!(redone, 2, "the crash and the fraud each re-ran one tick");
}

#[test]
fn a_replayed_frame_is_refused_once_and_the_chain_goes_on() {
    let mut mesh = Mesh::new(MeshConfig {
        world: seed_gen::grow(&seed_format::Seed::from_json(HALL).unwrap()).unwrap(),
        nodes: 4,
        epoch_ticks: 600,
        key_seed: [9; 32],
    })
    .unwrap();
    let mut signer = MotorSigner::new(Keypair::from_seed(&[3; 32]), 7);
    let (cell, pos) = mesh.anchor("hall_west").unwrap();
    mesh.join(
        signer.keypair().public().clone(),
        signer.session_nonce(),
        cell,
        pos,
    )
    .unwrap();
    let walk = MotorIntent {
        locomotion_dir: Vec2::new(Fixed::from_milli(500), Fixed::ZERO),
        ..Default::default()
    };
    let mut refused = Vec::new();
    let mut sent: Vec<seed_chain::MotorFrame> = Vec::new();
    for tick in 1..=40u64 {
        if tick == 20 {
            refused.push(mesh.submit(sent[10].clone()).unwrap_err());
        }
        for e in mesh.tick().events {
            if let MeshEvent::Rejected { reason, .. } = e {
                refused.push(reason);
            }
        }
        let f = signer.frame(tick + 1, walk);
        sent.push(f.clone());
        mesh.submit(f).unwrap();
    }
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].contains("ReplayedOrStaleTick"), "{refused:?}");
    let latest = mesh.blocks()[&mesh.cell_of(signer.player()).unwrap()]
        .input
        .frames
        .clone();
    assert_eq!(
        latest.len(),
        1,
        "the honest chain is still admitted after the replay"
    );
}
