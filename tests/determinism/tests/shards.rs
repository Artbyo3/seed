//! A world split into one-cell shards, each stepped on its own and trading only panel hits and
//! portal transfers with its neighbours, stays bit-identical to the whole universe stepped at once.

use seed_core::{
    state_root_of, CellId, Fixed, Impacts, MotorIntent, PlayerId, Transfer, Universe, Vec2, Vec3,
};
use std::collections::BTreeMap;

const LEAF_JSON: &str = include_str!("../../../seeds/leaf_v0.json");

/// Every player sprints along x, turning around every few seconds, so walls break and bodies
/// cross portals in both directions.
fn intents(tick: u64, players: &[PlayerId]) -> BTreeMap<PlayerId, MotorIntent> {
    players
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let leg = (tick / (180 + 40 * i as u64)).is_multiple_of(2);
            let x = if leg == (i % 2 == 0) {
                Fixed::ONE
            } else {
                -Fixed::ONE
            };
            let z = Fixed::from_milli(((tick as i64 / 50 + i as i64) % 5 - 2) * 150);
            let intent = MotorIntent {
                locomotion_dir: Vec2::new(x, z),
                jump_effort: Fixed::from_milli(if tick.is_multiple_of(97) { 1000 } else { 0 }),
                right_hand_target: Vec3::from_mm(0, 300, 600),
                ..Default::default()
            };
            (p, intent.clamped())
        })
        .collect()
}

fn step_shards(
    shards: &mut BTreeMap<CellId, Universe>,
    intents: &BTreeMap<PlayerId, MotorIntent>,
) -> usize {
    let mut impacts: BTreeMap<CellId, Impacts> = shards
        .iter_mut()
        .map(|(&id, s)| (id, s.step_contacts(intents)))
        .collect();
    let hits: BTreeMap<CellId, _> = impacts
        .iter()
        .map(|(&id, i)| (id, i.panel_hits.clone()))
        .collect();
    let mut outgoing: Vec<Transfer> = Vec::new();
    for (id, shard) in shards.iter_mut() {
        let mine = impacts.get_mut(id).unwrap();
        for (other, theirs) in hits.iter().filter(|(o, _)| *o != id) {
            mine.merge_panel_hits(
                theirs
                    .iter()
                    .filter(|((w, _), _)| shard.walls.get(w).is_some_and(|w| w.touches(*other))),
            );
        }
        let report = shard.settle(std::mem::take(mine));
        outgoing.extend(report.transfers.into_iter().filter(|t| t.to_cell != *id));
    }
    for t in &outgoing {
        shards
            .get_mut(&t.to_cell)
            .unwrap()
            .receive(std::slice::from_ref(t));
    }
    outgoing.len()
}

#[test]
fn sharded_leaf_matches_the_whole_universe_every_tick() {
    let seed = seed_format::Seed::from_json(LEAF_JSON).unwrap();
    let mut whole = seed_gen::grow(&seed).unwrap().universe;
    let spans = seed.cell_spans();
    let players: Vec<PlayerId> = (0..8u8).map(|i| PlayerId([i + 1; 32])).collect();
    for (i, &p) in players.iter().enumerate() {
        let cell = [0usize, 1, 1, 2, 2, 3, 3, 4][i];
        let x = (spans[cell].x0 + spans[cell].x1) / 2 + (i as i64 % 2) * 600;
        whole.spawn_avatar(p, CellId(cell as u32), Vec3::from_mm(x, 1_000, 0));
    }
    let mut shards: BTreeMap<CellId, Universe> = whole
        .cells
        .keys()
        .map(|&id| (id, whole.shard(id)))
        .collect();

    let (mut crossings, mut fractures) = (0, 0);
    for _ in 0..2_400 {
        let tick = whole.tick + 1;
        let intents = intents(tick, &players);
        let report = whole.step(&intents);
        fractures += report.fractures.len();
        crossings += step_shards(&mut shards, &intents);

        let composed = state_root_of(tick, shards.iter().map(|(&id, s)| s.cell_root(id)));
        assert_eq!(composed, whole.state_root(), "tick {tick}: shards diverged");
        for (id, shard) in &shards {
            for (wid, w) in &shard.walls {
                assert_eq!(
                    w, &whole.walls[wid],
                    "tick {tick}: cell {id:?} sees wall {wid:?} differently"
                );
            }
        }
    }
    let opened: usize = whole.walls.values().map(|w| w.open_rects().count()).sum();
    println!("2400 ticks: {fractures} fractures, {crossings} cross-shard transfers, {opened} open panels");
    assert!(fractures > 0, "the scenario must break walls");
    assert!(
        crossings > 0,
        "the scenario must move bodies between shards"
    );
}
