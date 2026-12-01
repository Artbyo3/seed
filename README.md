<p align="center">
  <img src="docs/the-seed-expanding-egg.svg" alt="The Seed: an expanding hollow egg shell" width="300">
</p>

# The Seed

> **The Seed is not a game engine. It is a Universe Kernel.**
> A world is **conserved matter + deterministic laws + local causal history**.
> Your device is a **Nerve Terminal** (sensory in, muscle effort out) — never a copy of the whole universe.

## Architecture

The Seed provides one coherent, deterministic, post-quantum physical and causal substrate built on three unified laws:

1. **Conserved Matter & Muscle Forces** — Fixed-point physics (`I32F32` + `i128` intermediates, zero floats), bounded motor effort, and conserved mass.
2. **Local Spacetime (Causal Cells & Portals)** — Space is partitioned into deterministic cells connected only by physical portals; solid walls are closed information boundaries.
3. **The Nerve Boundary** — Clients (`link-start`) act strictly as sensory/motor terminals connected to the distributed **Seed Fabric**, never holding hidden cells in local RAM.

## Specification

Read the full engineering specification before contributing or building:
- [docs/THE_SEED_MVP.md](docs/THE_SEED_MVP.md)
- [docs/KERNEL.md](docs/KERNEL.md): the kernel interface (what goes in, what comes out, what is guaranteed)

## Status

- [x] **M0** — Workspace & cross-platform determinism foundation (`x86_64` ↔ `aarch64`)
- [x] **M1** — Float-free Seed v0, Laws v0 & twin-room cell generator
- [x] **M2** — Desktop Nerve Terminal & muscle-force fracture
- [x] **M3** — Per-cell event chain, checkpoints & Merkle desync forensics
- [x] **M4** — The Nerve Boundary proof (2 players + neutral Fabric witness)
- [ ] **M5** — PC VR Nerve Terminal (OpenXR, Quest Link via SteamVR): code complete and compiling; awaiting the on-headset checklist below
- [ ] **M6** — Meta Quest standalone
- [x] **M7** — `seed-forge` offline AI seed recipe CLI (`cargo run -p seed-forge -- "a torchlit watchtower split by a cracked wall" --out seeds/forged.json`; needs `ANTHROPIC_API_KEY` or `ant auth login`)
- [x] **M8** — Multi-node Fabric: 3-node committees per cell, cross-node portal handoffs, failover, fraud-proof ejection, epoch rotation, and the 30-bot swarm (`cargo swarm`)

## The swarm

```sh
cargo swarm              # 8 Fabric nodes + 30 bots in the twelve-room hall, you in a desktop window
cargo swarm --vr         # the same, you in the headset (rebuilds with the vr feature)
cargo swarm --headless   # bots only for 60 s, then the tick-time report
```

Every cell of `seeds/hall_v0.json` is kept by a committee of three nodes: one sequences, two
re-run every block it signs. Bots are ordinary players with their own keys and perceptions; they
sprint into walls, roam and shove crates, so bodies keep crossing between cells held by different
nodes. At 20 s the sequencer of the busiest cell crashes mid-tick and a witness takes over; at 40 s
another node signs dishonest blocks, a witness proves it, and the node is ejected (your terminal
shows the fraud notice). Committees re-rank every 10 s. Every 5 s the console prints Fabric tick
p50 / p95 / max against the 16.7 ms budget of a 60 Hz tick. Options: `--nodes`, `--bots`,
`--seconds`, `--seed`, `--listen 0.0.0.0:4433` (let terminals on other machines join with
`link-start --connect`), `--no-chaos`.

The nodes are independent (own ML-DSA keys, own replicas, signed blocks) but share one process;
peering them over QUIC is next.

## The Leaf demo

One command shows everything the kernel does today:

```sh
cargo leaf          # Fabric node + two players side by side (A in the stem, B in the heart)
cargo leaf --solo   # one player on a local kernel
```

Leaf (`seeds/leaf_v0.json`, generator `gen/leaf/0`) is five rooms in a row, shaped like a leaf:
stem, base, heart, upper, tip. Each wall shows a different law at work:

| Wall | Material | What it shows |
|---|---|---|
| stem / base | concrete, open doorway | walk through and your body is handed to the next cell; see through the doorway |
| base / heart | wood | walking into it stops you; a sprint (or the battering ram) breaks it, and only then can the players see each other |
| heart / upper | concrete | breakable, but tougher |
| upper / tip | stone, one window | beyond any muscle; you see into the sealed tip only along sightlines through the window |

A checklist in the corner (`LEAF TOUR`) ticks itself off as you walk, shove, break walls, knock
over the crate tower, peek into the tip, find the other player and try to cheat (F1-F4).

## VR (Quest Link + SteamVR)

M5 adds a PC VR Nerve Terminal behind the `vr` feature (desktop builds never need an OpenXR
runtime). It uses `bevy_mod_openxr` 0.3, the release for Bevy 0.16. Building it compiles the
OpenXR loader, so it needs CMake and the MSVC C++ tools; if CMake reports it cannot create the
"Visual Studio 18 2026" generator, install CMake 4.2+ or set `CMAKE_GENERATOR="Visual Studio 17 2022"`.

```sh
cargo leaf-vr          # Fabric node + Player A in the headset + Player B in a desktop window
cargo leaf-vr --solo   # VR on a local kernel
```

Controls (Oculus Touch): left stick walks relative to where you look (full tilt or stick click
sprints), right stick snap-turns 30°, A jumps, grip triggers grab (released = shove on contact),
X recenters, Y cycles the Try-to-Cheat messages. The wrist board above your left hand shows the
cell, state root, alerts and the Leaf tour. Your hands are where your controllers are, held to arm's
reach and stopped flat by walls; a faint ghost shows where the real controller went.

Manual checklist:

- [ ] Connect the Quest with Quest Link, open SteamVR, and in SteamVR Settings > OpenXR confirm
      SteamVR is the active OpenXR runtime.
- [ ] Run `cargo leaf-vr --solo` (solo) or `cargo leaf-vr` (VR Player A + desktop Player B).
- [ ] Stereo view is smooth (target 90 FPS on an RTX 3060-class GPU).
- [ ] Left stick walks, right stick snap-turns.
- [ ] Pushing a hand into a concrete wall: the hand stops flat against it.
- [ ] Grabbing and swinging a beam or crate into the wooden wall breaks it into debris.
- [ ] Player B on the desktop sees Player A only after the wall breaks.

## Running it

Requires the pinned Rust toolchain (`rust-toolchain.toml`, installed automatically by rustup).

```sh
# Single player, local kernel. Sprint (Shift+W) into the concrete wall to break it.
cargo run --release -p link-start

# The Nerve Boundary demo: one neutral Fabric node, two terminals.
cargo run --release -p seed-fabric -- --listen 127.0.0.1:4433
cargo run --release -p link-start -- --connect 127.0.0.1:4433 --anchor room_a_spawn
cargo run --release -p link-start -- --connect 127.0.0.1:4433 --anchor room_b_spawn
```

Terminal controls: WASD walk, Shift sprint, Space jump, LMB shove, RMB grip, mouse look (click to
capture, Esc to release). Try to Cheat: F1 over-limit force, F2 forged signature, F3 replayed frame,
F4 ask the Fabric to sign a dishonest block. F5 saves the local motor log.

`--skin model.glb` (desktop, VR, `--connect` and `--swarm`) draws other players' avatars as that
character model instead of boxes: feet on the floor, facing where they move, legs and arms swinging
with their speed and breathing when they stand. The walk is this terminal's guess from each body's
velocity, so it is cosmetic only; the physics body stays the same. Keep licensed models in the git-ignored `private/` folder.

```sh
# Replay a recorded local session headlessly; prints the same state root the live session showed.
cargo run --release -p link-start -- --replay session.motorlog

# Acceptance suites (headless, no GPU).
cargo test --workspace --exclude link-start

# Cross-architecture determinism check (Linux/WSL; runs the aarch64 build under QEMU user-mode).
scripts/cross-arch-check.sh
```

## Workspace

| Crate | Role |
|---|---|
| `seed-core` | Fixed-point math, BLAKE3 PRNG, laws/0 physics, fracture, portals, muscle law, perception |
| `seed-format` | Kernel file formats: the `WorldImage` a world boots from, `seedchk/0` checkpoints |
| `seed-gen` | `seed/0` recipes and the `gen/twin-rooms/0`, `gen/leaf/0`, `gen/hall/0` generators |
| `seed-crypto` | Versioned ML-DSA-65 keys and signatures, self-sovereign `PlayerId` |
| `seed-chain` | Motor frame chains, tick transition, signed blocks, witness, fraud proofs, forensics |
| `seed-fabric` | Neutral Fabric node and terminal client over PQ-hybrid QUIC |
| `link-start` | Nerve Terminal: Bevy as a thin renderer and input shell |
| `seed-forge` | Offline seed recipe CLI |
| `tests/determinism` | Golden state roots compared across platforms |

## License

Licensed under the **Mozilla Public License 2.0** ([LICENSE](LICENSE)). Modifications to The Seed kernel files stay open under `MPL-2.0`; worlds, experiences, and applications built on top remain free to choose any license.
