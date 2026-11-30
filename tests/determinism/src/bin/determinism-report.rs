//! Prints the M0 determinism report. Diff this output across machines.
fn main() {
    let u = seed_determinism::run(seed_determinism::stacked_boxes(), 10_000);
    print!("{}", seed_determinism::report(&u));
}
