//! Prints every determinism scenario's report. Diff this output across machines.
use seed_determinism::*;

fn main() {
    for (name, u) in [
        ("m0_stacked_boxes", run(stacked_boxes(), 10_000)),
        ("m1_twin_rooms_grown", twin_rooms()),
        ("m1_twin_rooms_smash", run(twin_rooms_smash(), 1_200)),
        ("leaf_grown", leaf().universe),
        ("leaf_tour", leaf_tour(900, |_| {})),
    ] {
        println!("== {name}");
        print!("{}", report(&u));
    }
}
