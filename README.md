<p align="center">
  <img src="docs/the-seed-expanding-egg.svg" alt="The Seed: an expanding hollow egg shell" width="300">
</p>

# The Seed

A deterministic multiplayer prototype in Rust. The world runs on servers ("Fabric nodes"), split
into rooms ("cells"). Players send only bounded muscle effort and receive only what they can
actually see. Each room's simulation can be re-run and checked by other nodes.

It is an early prototype: a few days old, written largely with an AI coding agent, and small. Read
it as a working experiment in verifiable, server-culled multiplayer, not as a finished engine.

## What it does

Each claim below is backed by a test in `cargo test --workspace --exclude link-start`.

- **Deterministic physics.** Fixed-point math (`I32F32`, no floats) steps rigid boxes with gravity,
  contacts, fracture and conserved mass. The same seed and inputs give the same BLAKE3 state root
  on x86_64 and aarch64 (golden roots in `tests/determinism`).
- **Effort, not positions.** A player's only input is a signed motor frame: walk direction, jump,
  hand targets and grip, clamped to muscle limits. The server rejects anything out of range, with
  a forged signature, or replayed.
- **Server-side visibility culling.** A player receives their own room plus whatever is visible
  through an open doorway, window or broken wall. While a wall is intact, zero bytes about the other
  side reach them. This is the server-authoritative model with fog-of-war that competitive games
  already use, applied per room.
- **Checkable rooms.** Each room has a chain of signed blocks. Witness nodes re-run every block, and
  a wrong result yields a fraud proof that anyone holding the room's previous state can verify.
  Since M8, each room is kept by 3 nodes (one sequences, two witness). A node that crashes or signs
  a dishonest block is replaced without losing state. Bodies cross between rooms on different nodes
  with no duplication.
- **Measured at 60 Hz.** 30 bots plus a human on 8 nodes (12 rooms): Fabric tick p50 about 3–4.5 ms
  and p95 about 4–6.5 ms on a 20-core PC, against a 16.7 ms budget. One run's worst tick (25.9 ms)
  was a fraud tick, which runs twice.

## Limits

- **Physics is boxes only.** Bodies are axis-aligned boxes that never rotate. There are no other
  shapes and no joints.
- **The worlds are small.** Twin Rooms (2 rooms), Leaf (5) and the Hall (12), with walls only along
  one axis.
- **"Distributed" means one process today.** The nodes have their own keys, replicas and signed
  blocks, but they run in one program and exchange data in memory. Node-to-node networking is
  not built yet.
- **Committee seats can be gamed.** Seats are ranked by a hash that includes the node's own key, so
  someone generating many keys can win seats. Fraud proofs only help while at least one honest
  witness is seated. Sybil resistance (stake, a permissioned node list, or a VRF over an unbiasable
  seed) is not built yet.
- **Not "cheat-proof".** It stops clients from claiming positions or outcomes, and from seeing
  through walls. It does nothing against aimbots or macros that send legal effort. And it assumes
  at least one honest witness per room.
- **Post-quantum signatures (ML-DSA-65) are the most expensive part of a tick.** They are there for
  forward-looking identity, not because this prototype needs them.

## Specification

The design brief and milestone history: [docs/THE_SEED_MVP.md](docs/THE_SEED_MVP.md).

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

One command shows the physics, the culling and the cheat rejection side by side:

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
| `seed-core` | Fixed-point math, BLAKE3 PRNG, laws/0 box physics, fracture, portals, muscle law, perception, per-cell shards |
| `seed-format` | `seed/0` recipe parser/validator, `seedchk/0` checkpoints |
| `seed-gen` | `gen/twin-rooms/0`, `gen/leaf/0` and `gen/hall/0` generators |
| `seed-crypto` | Versioned ML-DSA-65 keys and signatures, `PlayerId` derived from the key |
| `seed-chain` | Motor frame chains, whole-world and per-cell blocks, witnesses, fraud proofs, forensics |
| `seed-fabric` | Single Fabric node, the multi-node mesh and swarm, and the terminal client over PQ-hybrid QUIC |
| `link-start` | The player client ("Nerve Terminal"): Bevy as a thin renderer and input shell, desktop or VR |
| `seed-forge` | Offline seed recipe CLI |
| `tests/determinism` | Golden state roots compared across platforms |

## License

Licensed under the **Mozilla Public License 2.0** ([LICENSE](LICENSE)). Changes to The Seed's own files stay open under `MPL-2.0`; worlds, experiences, and applications built on top are free to choose any license.
