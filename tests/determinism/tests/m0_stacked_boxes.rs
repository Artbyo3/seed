use seed_determinism::*;

#[test]
fn stacked_boxes_10k_ticks_match_golden_root() {
    let u = run(stacked_boxes(), 10_000);
    let root = u.state_root().to_hex();
    println!("{}", report(&u));
    assert_eq!(
        Some(root),
        golden("m0_stacked_boxes"),
        "state root drifted from golden.txt"
    );
}

#[test]
fn boxes_come_to_rest_on_the_floor() {
    let u = run(stacked_boxes(), 10_000);
    for b in &u.cells.values().next().unwrap().bodies {
        assert!(b.sleeping, "{} still awake at {:?}", b.id, b.pos);
        assert!(
            b.aabb().min.y >= seed_core::Fixed::from_milli(-5),
            "{} sank into the floor",
            b.id
        );
    }
}

#[test]
fn replay_is_bit_identical() {
    assert_eq!(run(stacked_boxes(), 2_000), run(stacked_boxes(), 2_000));
}
