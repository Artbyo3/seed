# The Seed Kernel Interface

The Seed is a kernel, the way Linux is a kernel. It provides the mechanisms every world needs (time,
space, matter, input, perception, identity, persistence, distribution) and nothing that belongs to
one world. Worlds, game rules, world directors, editors and clients are userspace: they are built on
top of the kernel and never inside it.

This document is the kernel's contract. Everything in it is a promise to userspace; anything not in
it may change.

## Principles

1. **Mechanism, not policy.** The kernel provides gravity, contact, fracture and conservation. It
   never decides that a player has 100 HP, what a sword does, or what a world looks like.
2. **Never break userspace.** A world that runs today runs identically forever. Laws are versioned
   (`laws/0`, `laws/1`, ...), a published version never changes, and golden state roots enforce it.
3. **A small trusted core.** Whatever can live outside the kernel does. The smaller the kernel, the
   easier it is to verify and to trust.

## What goes in

| Input | Who sends it | Today |
|---|---|---|
| **World image**: the starting state of a world | the world's creator | `seed_format::WorldImage`, made today by growing a `seed/0` recipe with `seed-gen` |
| **Motor frame**: the only way a player acts | the player, signed with their key | `seed_chain::MotorFrame`: walk, jump, hands, grip, clamped to muscle limits |
| **Spawn**: a player's body enters the world | the host, at the player's request | `seed_chain::Spawn`, opening the player's motor session |
| **Rule module**: a world's own rules | the world's creator | not built yet (`LawModule`) |

There is no `set_position`, `deal_damage` or `spawn_item`. A player changes the world only through
their body.

## What comes out

| Output | Who receives it | Today |
|---|---|---|
| **Perception**: what one player's body senses | that player only | `seed_core::Perception`: their cell, bodies seen through open portals, boundary stress |
| **Block**: one signed step of a cell's history | anyone | `seed_chain::Block` (one node), `seed_chain::CellBlock` (per cell, M8 mesh) |
| **Fraud proof**: evidence that a block is wrong | anyone | `FraudProof`, `CellFraudProof`, verifiable from the prior state alone |
| **State root**: a 32-byte fingerprint of the world | anyone | per-cell roots composed by `seed_core::state_root_of` |

## What the kernel guarantees

1. **Determinism.** The same world image, laws and inputs give the same state root on every machine
   and architecture.
2. **Conservation.** Matter is never created; fracture splits mass exactly into fragments, dust and
   settled debris.
3. **Bounded input.** A motor frame outside the muscle law, with a bad signature, or replayed is
   refused.
4. **Perception limits.** A player receives nothing from behind a closed boundary.
5. **One owner per body.** Every body is in exactly one cell; crossing a portal moves it atomically.
6. **Verifiability.** Anyone holding a cell's previous state can re-run its block and prove a lie.
7. **Stable laws.** A published law version never changes.

## Kernel and userspace today

| Crate | Side | Role |
|---|---|---|
| `seed-core` | kernel | time, space, matter, laws, perception, shards |
| `seed-format` | kernel | the world image and checkpoint formats |
| `seed-crypto` | kernel | identity: versioned keys and signatures |
| `seed-chain` | kernel | input sessions, blocks, witnesses, fraud proofs, persistence |
| `seed-fabric` | kernel | distribution: nodes, committees, failover, the terminal protocol |
| `seed-gen` | userspace | `seed/0` recipes and world generators (Twin Rooms, Leaf, Hall) |
| `link-start` | userspace | a client: renderer and input shell, desktop or VR |
| `seed-forge` | userspace | a tool that writes world recipes |

## Moving out of the kernel

Done:

- **Generators.** The kernel boots a `WorldImage` and never calls a generator;
  `kernel_crates_never_call_a_generator` in `tests/determinism` keeps it that way. The
  `seed-fabric` binary, which grows a recipe file before booting it, is userspace glue behind the
  crate's default `node` feature.
- **Recipes.** The `seed/0` recipe format, its generator names, room layouts and checks live in
  `seed-gen`. `seed-format` holds only kernel formats. A motor log keeps its recipe as opaque
  provenance; the caller boots the matching world.

Kept in `laws/0` on purpose: **the avatar body and the five materials.** Its 80 kg box avatar
and its concrete, stone, wood, iron and flesh are part of what `laws/0` means, and `laws/0` is
frozen. Turning them into data would rewire frozen physics code for no gain, since every
`laws/0` world uses exactly these values. `laws/1` takes bodies and materials as world data from
the start instead.

## Mechanisms still to build

- **Rule modules (`LawModule`).** Deterministic, compute-metered WebAssembly that lets a world
  define its own rules, acting only through kernel mechanisms.
- **General space.** Boundaries of any shape and direction, and regions that nest (floors, zones,
  rooms, open fields).
- **General matter (`laws/1`).** Rotation, joints, terrain, and bodies (skeletons, sizes,
  strengths) and materials defined by each world rather than built into the laws.
- **Networked nodes.** Nodes in separate processes and machines, with committee seating that keeps
  at least one honest witness per cell.
