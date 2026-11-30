//! M3 acceptance: signed per-tick blocks, checkpoint rebase through a file, and forensics that
//! pinpoint a one-bit corruption.

use seed_chain::forensics::{diff_states, first_divergence};
use seed_chain::{apply_tick, Block, MotorSigner, Producer, TickInput};
use seed_core::{
    BodyKind, CellId, Fixed, Hash32, MotorIntent, PanelState, Universe, Vec2, Vec3, WallId,
};
use seed_crypto::Keypair;
use seed_format::Checkpoint;
use seed_gen::Seed;

const TWIN: &str = include_str!("../../../seeds/twin_rooms_v0.json");

fn dir(x: i64, z: i64) -> Vec2 {
    Vec2::new(Fixed::from_milli(x), Fixed::from_milli(z))
}

/// Five minutes of scripted play: sprint at the wall, back off, shove props, sprint again.
fn script(t: u64) -> MotorIntent {
    let phase = (t / 300) % 8;
    let shove = Vec3::from_mm(800, 300, 0);
    match phase {
        0 | 4 => MotorIntent {
            locomotion_dir: dir(1_000, 0),
            ..Default::default()
        },
        1 => MotorIntent {
            locomotion_dir: dir(-500, 300),
            right_hand_target: shove,
            ..Default::default()
        },
        2 => MotorIntent {
            locomotion_dir: dir(700, -700),
            ..Default::default()
        },
        3 => MotorIntent {
            locomotion_dir: dir(-600, -400),
            right_hand_target: Vec3::from_mm(0, 300, 800),
            ..Default::default()
        },
        5 => MotorIntent {
            locomotion_dir: dir(0, 1_000),
            jump_effort: Fixed::from_milli(t as i64 % 2 * 1_000),
            ..Default::default()
        },
        6 => MotorIntent {
            locomotion_dir: dir(1_000, 200),
            right_hand_target: shove,
            right_grip_effort: Fixed::ONE,
            ..Default::default()
        },
        _ => MotorIntent {
            locomotion_dir: dir(-1_000, -200),
            ..Default::default()
        },
    }
}

struct Session {
    blocks: Vec<Block>,
    checkpoint: Option<Vec<u8>>,
    final_state: Universe,
}

fn play(ticks: u64, checkpoint_at: u64) -> Session {
    let seed = Seed::from_json(TWIN).unwrap();
    let grown = seed_gen::grow(&seed).unwrap();
    let mut u = grown.universe;
    let mut producer = Producer::new(Keypair::from_seed(&[9; 32]), seed.hash());
    let mut signer = MotorSigner::new(Keypair::from_seed(&[1; 32]), 7);
    let mut blocks = Vec::new();
    let mut checkpoint = None;
    for t in 1..=ticks {
        let mut input = TickInput {
            tick: t,
            ..Default::default()
        };
        if t == 1 {
            input
                .spawns
                .push(signer.spawn(CellId(0), grown.anchors["room_a_spawn"].1));
        } else {
            input.frames.push(signer.frame(t, script(t)));
        }
        let (block, _) = producer.produce(&mut u, input);
        blocks.push(block);
        if t == checkpoint_at {
            checkpoint = Some(Checkpoint::new(seed.hash(), u.clone()).to_bytes());
        }
    }
    Session {
        blocks,
        checkpoint,
        final_state: u,
    }
}

#[test]
fn checkpoint_reload_replays_bit_identical_to_continuous_play() {
    const T: u64 = 18_000; // 5 minutes at 60 Hz
    let s = play(T + 3_000, T);
    let opened = s.final_state.walls[&WallId(0)]
        .panels
        .iter()
        .filter(|p| **p == PanelState::Open)
        .count();
    let debris = s
        .final_state
        .cells
        .values()
        .flat_map(|c| &c.bodies)
        .filter(|b| matches!(b.kind, BodyKind::Debris { .. }))
        .count();
    assert!(
        opened > 0 && debris > 0,
        "the session must break walls (opened {opened}, debris {debris})"
    );

    // Write the checkpoint to disk, forget everything in memory, reload it from the file.
    let path = std::env::temp_dir().join(format!("the-seed-m3-{}.seedchk", std::process::id()));
    std::fs::write(&path, s.checkpoint.as_ref().unwrap()).unwrap();
    let continuous_root = s.final_state.state_root();
    let blocks = s.blocks;
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let restored = Checkpoint::from_bytes(&bytes).unwrap();
    assert_eq!(
        restored.base_seed_hash,
        Seed::from_json(TWIN).unwrap().hash()
    );
    assert_eq!(restored.universe.tick, T);
    println!(
        "checkpoint {} bytes, address {}",
        bytes.len(),
        restored.address()
    );

    let mut u = restored.universe;
    assert_eq!(
        u.state_root(),
        blocks[T as usize - 1].state_root,
        "checkpoint matches the block at T"
    );
    for block in &blocks[T as usize..] {
        apply_tick(&mut u, &block.input);
        assert_eq!(u.state_root(), block.state_root, "tick {}", block.tick);
    }
    assert_eq!(u.tick, T + 3_000);
    assert_eq!(
        u.state_root(),
        continuous_root,
        "bit-identical to un-checkpointed play"
    );
}

#[test]
fn blocks_chain_and_stay_under_the_size_limit() {
    let s = play(240, 0);
    for pair in s.blocks.windows(2) {
        assert_eq!(pair[1].prev_block_hash, pair[0].hash());
    }
    let largest = s.blocks.iter().map(Block::byte_len).max().unwrap();
    assert!(largest <= seed_core::laws::MAX_BLOCK_BYTES, "{largest}");
    // Anchor ticks carry one ML-DSA-65 signature (3,309 bytes); other frames carry none.
    assert!(s.blocks[59].input.frames[0].epoch_signature.is_some());
    assert!(s.blocks[60].input.frames[0].epoch_signature.is_none());
}

#[test]
fn one_flipped_bit_is_pinpointed_to_tick_entity_and_field() {
    let s = play(600, 0);
    let seed = Seed::from_json(TWIN).unwrap();
    let genesis = seed_gen::grow(&seed).unwrap().universe;
    let inputs: Vec<TickInput> = s.blocks.iter().map(|b| b.input.clone()).collect();

    // Node B: same inputs, but a cosmic ray flips one bit of a crate's x position after tick 400.
    let mut b = genesis.clone();
    let mut b_roots: Vec<Hash32> = Vec::new();
    let mut b_at_400 = None;
    let victim = b.cells[&CellId(1)].bodies[2].id;
    for input in &inputs {
        apply_tick(&mut b, input);
        if b.tick == 400 {
            let body = b
                .cells
                .get_mut(&CellId(1))
                .unwrap()
                .body_mut(victim)
                .unwrap();
            body.pos.x = Fixed::from_bits(body.pos.x.to_bits() ^ (1 << 20));
            b_at_400 = Some(b.clone());
        }
        b_roots.push(b.state_root());
    }

    let (tick, honest) = first_divergence(genesis, &inputs, &b_roots).expect("B diverged");
    assert_eq!(tick, 400);
    let diffs = diff_states(&honest, b_at_400.as_ref().unwrap());
    assert_eq!(diffs.len(), 1, "{diffs:#?}");
    let d = &diffs[0];
    assert_eq!(
        (d.tick, d.cell, d.entity, d.field.as_str()),
        (400, Some(CellId(1)), Some(victim), "pos.x")
    );
    println!(
        "desync at tick {} cell {:?} entity {:?} field {}: expected {} got {}",
        d.tick, d.cell, d.entity, d.field, d.expected, d.claimed
    );
}
