//! Per-cell chains: two cells sequenced apart, trading hits and crossings, each block re-run by
//! a witness that holds only that cell.

use seed_chain::{
    apply_tick, CellBlock, CellRejection, CellRun, CellWitness, Crossing, Mismatch, MotorSigner,
    TickInput,
};
use seed_core::{CellId, Fixed, Hash32, MotorIntent, PanelHits, Universe, Vec2};
use seed_crypto::Keypair;
use std::collections::BTreeMap;

const LEAF: &str = include_str!("../../../seeds/leaf_v0.json");

/// Run one tick of both cells as their sequencers would, trading hits and crossings.
fn sequence(
    witnesses: &BTreeMap<CellId, CellWitness>,
    inputs: BTreeMap<CellId, TickInput>,
    key: &Keypair,
) -> BTreeMap<CellId, (CellBlock, CellRun)> {
    let mut runs: BTreeMap<CellId, CellRun> = inputs
        .into_iter()
        .map(|(c, input)| {
            let w = &witnesses[&c];
            (c, CellRun::start(c, &w.shard, &w.sessions, input).unwrap())
        })
        .collect();
    let hits: BTreeMap<CellId, PanelHits> =
        runs.iter().map(|(&c, r)| (c, r.hits().clone())).collect();
    let mut outgoing: BTreeMap<CellId, Vec<Crossing>> = BTreeMap::new();
    let mut neighbor_hits = BTreeMap::new();
    for (&c, run) in runs.iter_mut() {
        let walls = &run.shard.walls;
        let theirs: BTreeMap<CellId, PanelHits> = hits
            .iter()
            .filter(|(&o, _)| o != c)
            .map(|(&o, h)| {
                let shared: PanelHits = h
                    .iter()
                    .filter(|((w, _), _)| walls.get(w).is_some_and(|w| w.touches(o)))
                    .map(|(k, v)| (*k, *v))
                    .collect();
                (o, shared)
            })
            .filter(|(_, h)| !h.is_empty())
            .collect();
        outgoing.insert(c, run.settle(&theirs).unwrap());
        neighbor_hits.insert(c, theirs);
    }
    runs.into_iter()
        .map(|(c, mut run)| {
            let incoming: Vec<Crossing> = outgoing
                .values()
                .flatten()
                .filter(|x| x.transfer.to_cell == c)
                .cloned()
                .collect();
            let root = run.finish(&incoming).unwrap();
            let mut block = CellBlock {
                cell: c,
                tick: run.input.tick,
                epoch: 0,
                prev_block_hash: witnesses[&c].tip,
                input: run.input.clone(),
                neighbor_hits: neighbor_hits[&c].clone(),
                incoming,
                hits: run.hits().clone(),
                outgoing: outgoing[&c].clone(),
                cell_state_root: root,
                sequencer: Hash32::default(),
                sig: None,
            };
            block.seal(key);
            (c, (block, run))
        })
        .collect()
}

#[test]
fn avatar_crosses_between_cell_chains_and_witnesses_check_every_block() {
    let seed = seed_format::Seed::from_json(LEAF).unwrap();
    let mut whole: Universe = seed_gen::grow(&seed).unwrap().universe;
    let key = Keypair::from_seed(&[9; 32]);
    let mut a = MotorSigner::new(Keypair::from_seed(&[1; 32]), 77);
    let cells: Vec<CellId> = whole.cells.keys().copied().collect();
    let mut witnesses: BTreeMap<CellId, CellWitness> = cells
        .iter()
        .map(|&c| {
            (
                c,
                CellWitness {
                    cell: c,
                    shard: whole.shard(c),
                    sessions: Default::default(),
                    tip: Hash32::default(),
                },
            )
        })
        .collect();
    let spawn = a.spawn(CellId(0), seed_core::Vec3::from_mm(2_000, 1_000, 0));

    let mut where_a = CellId(0);
    let mut crossed_at = None;
    for tick in 1..=900u64 {
        let sprint = MotorIntent {
            locomotion_dir: Vec2::new(Fixed::ONE, Fixed::ZERO),
            ..Default::default()
        };
        let mut inputs: BTreeMap<CellId, TickInput> = cells
            .iter()
            .map(|&c| {
                (
                    c,
                    TickInput {
                        tick,
                        ..Default::default()
                    },
                )
            })
            .collect();
        if tick == 1 {
            inputs
                .get_mut(&CellId(0))
                .unwrap()
                .spawns
                .push(spawn.clone());
        } else {
            inputs
                .get_mut(&where_a)
                .unwrap()
                .frames
                .push(a.frame(tick, sprint));
        }
        let whole_input = TickInput {
            tick,
            spawns: inputs.values().flat_map(|i| i.spawns.clone()).collect(),
            frames: inputs.values().flat_map(|i| i.frames.clone()).collect(),
        };
        apply_tick(&mut whole, &whole_input);

        let sealed = sequence(&witnesses, inputs, &key);
        for (&c, (block, run)) in &sealed {
            let checked = witnesses[&c].check(block, key.public()).unwrap();
            assert_eq!(checked.shard, run.shard, "witness re-run of cell {c:?}");
            for (&o, (other, _)) in &sealed {
                if o != c {
                    assert!(block.exchange_matches(other, &witnesses[&c].shard));
                }
            }
        }
        for (c, (block, run)) in sealed {
            if block
                .incoming
                .iter()
                .any(|x| x.session.as_ref().is_some_and(|(p, _)| *p == a.player()))
            {
                where_a = c;
                crossed_at.get_or_insert(tick);
            }
            witnesses.get_mut(&c).unwrap().commit(run, &block);
        }
        let composed =
            seed_core::state_root_of(tick, witnesses.iter().map(|(&c, w)| w.shard.cell_root(c)));
        assert_eq!(composed, whole.state_root(), "tick {tick}");
    }
    let crossed_at = crossed_at.expect("A sprinted out of the stem through its doorway");
    assert_eq!(Some(where_a), whole.avatar_of(a.player()).map(|(c, _)| c));
    assert_ne!(where_a, CellId(0));
    for (c, w) in &witnesses {
        assert_eq!(w.sessions.0.contains_key(&a.player()), *c == where_a);
    }
    println!(
        "A left the stem at tick {crossed_at} and ends in {where_a:?}; its frames kept chaining"
    );

    // A dishonest root is caught, and the proof verifies for anyone holding the prior state.
    let tick = whole.tick + 1;
    let inputs = cells
        .iter()
        .map(|&c| {
            (
                c,
                TickInput {
                    tick,
                    ..Default::default()
                },
            )
        })
        .collect();
    let sealed = sequence(&witnesses, inputs, &key);
    let mut lie = sealed[&CellId(0)].0.clone();
    lie.cell_state_root = Hash32([7; 32]);
    lie.seal(&key);
    let w0 = &witnesses[&CellId(0)];
    let Err(CellRejection::Fraud(proof)) = w0.check(&lie, key.public()) else {
        panic!("the witness must catch a wrong root")
    };
    assert_eq!(proof.mismatch, Mismatch::StateRoot);
    assert!(proof.verify(&w0.shard, &w0.sessions, key.public()));
    assert!(!proof.verify(
        &w0.shard,
        &w0.sessions,
        Keypair::from_seed(&[8; 32]).public()
    ));

    // A body that no neighbour sent cannot be slipped in, even under a valid signature.
    let mut dup = sealed[&CellId(1)].0.clone();
    let body = witnesses[&CellId(1)].shard.cells[&CellId(1)].bodies[0].clone();
    dup.incoming.push(Crossing {
        transfer: seed_core::Transfer {
            entity: body,
            from_cell: CellId(0),
            to_cell: CellId(1),
            arrival_tick: tick,
        },
        session: None,
    });
    dup.seal(&key);
    assert!(!dup.exchange_matches(&sealed[&CellId(0)].0, &witnesses[&CellId(1)].shard));
    assert!(matches!(
        witnesses[&CellId(1)].check(&dup, key.public()),
        Err(CellRejection::BadExchange(_))
    ));
}
