# The Seed — Universe Kernel Specification (MVP)

> **The Seed is not a game engine. It is a Universe Kernel.**
> A world is **conserved matter + deterministic laws + local causal history**.
> Your device is a **Nerve Terminal** (sensory in, muscle effort out) — never a copy of the whole universe.
> Storage is a **cache**; only seeds, checkpoints, and causal events are real.

This document is the authoritative engineering brief for building The Seed MVP. It is written to be read end-to-end before writing code.

---

## 1. Vision & Philosophy (The Singularity)

Traditional platforms (VRChat, Unity, Unreal, Roblox) are built on two broken assumptions:
1. Clients send **teleporting coordinates and outcomes** ("I moved here", "I dealt 50 damage"), forcing bolted-on anti-cheat systems to police every action after the fact.
2. Every player's computer **loads the entire world into local RAM**, making modified-client wallhacks structurally unavoidable.

**The Seed rejects both assumptions from first principles.** Like the real physical universe, there is **no separate "anti-cheat" system** — the laws of physics and locality *are* the system:

- You cannot walk through a concrete wall not because a guard checks a flag, but because **concrete is solid matter** and your body only applies **muscle forces** against matter it touches.
- You cannot levitate off the ground because **gravity acts on mass** and pushing against empty air produces zero lift.
- You cannot duplicate an iron bar because **mass is conserved** in the kernel's state transition laws.
- You cannot steal a hidden player's location from RAM behind a concrete wall because **your device is not the universe** — it is strictly a **Nerve Terminal** that only receives physical signals (light, sound, contact forces) that actually cross open space to reach your body.

The Seed does not know what a "game", "RPG", "health bar", "weapon", or "anti-cheat" is. It provides **one coherent underlying physical and causal substrate** (a true kernel) on which any future world, game, tool, or social experience is built later and automatically makes sense of itself. Everything visual or scenario-specific in this MVP (like the Twin Stone Rooms seed) is strictly a **minimal reference experience built on top of the kernel** to prove the kernel works.

---

## 2. The Three Unified Laws (The Kernel)

Every design decision must derive from these three laws. Never bolt on an ad-hoc rule if a physical law handles it naturally.

### Law 1 — Conserved Matter & Muscle Forces
- Everything in space is made of matter with canonical physical properties (mass/density, stiffness, fracture threshold, friction, opacity).
- There is **no `set_position`**, **no `deal_damage`**, and **no `spawn_item`** in the player interface.
- A player's only input into the universe is **bounded motor/muscle effort** applied to a physical body with mass, joints, and reach.
- Mass and resource budgets are strictly conserved (fracturing a 10 kg stone yields fragments whose total mass is ≤ 10 kg; tiny dust dissolves deterministically instead of causing physics DoS).

### Law 2 — Local Spacetime (Causal Cells & Physical Portals)
- Space is partitioned into deterministic **Causal Cells** (rooms, volumes, and even closed containers like chests/backpacks) connected only by **Portals** (doorways, windows, or physical holes fractured through walls).
- A solid concrete wall is a **closed portal**: zero internal entity data crosses it. Only physical boundary effects cross solid boundaries (attenuated acoustic impulses, structural impact stress).
- When a wall fractures under real physical impulse, a **geometric portal opens** at that exact tick — and light/visibility immediately flows through the new opening.
- A closed chest is a nested Causal Cell: outside the chest, only its exterior geometry and total mass are exposed until the lid physically opens.

### Law 3 — The Nerve Boundary (Brain ≠ Universe)
- **The Seed Fabric** (the distributed network of deterministic simulation nodes) computes Space, Matter, Laws, and Portal Emissions.
- **The Client (`link-start`)** is strictly a **Nerve Terminal**: it sends signed **muscle effort** into the Fabric and receives only **perceived boundary emissions** (visible entities inside unobstructed sightlines, sound impulses, contact forces).
- A player's device **never simulates or holds RAM for hidden cells** behind solid walls.
- To prevent VR motion sickness without breaking the Nerve Boundary, the Nerve Terminal renders *already-received visible light* locally at 90+ FPS (instant head rotation) while muscle inputs step the Fabric at 60 Hz with physical weight/inertia.

---

## 3. Axioms & Honest Boundaries

### Core Axioms
1. **Bit-identical determinism everywhere.** Zero `f32`/`f64`, zero `HashMap` iteration order, zero system-clock or thread-order dependence in simulation. Same seed + same laws + same events = identical BLAKE3 state root on x86_64 and aarch64.
2. **Laws & generators are immutable once versioned.** Never silently change the math of `laws/0` or `gen/.../0`; breaking changes bump the version (`laws/1`), like a protocol hard fork.
3. **Objective fraud proofs over naive voting.** Because laws are deterministic, **one single honest witness** holding a signed invalid block can mathematically prove a node lied — no matter how many dishonest nodes vote otherwise. Committee seating must therefore guarantee at least one honest witness per cell; seats ranked by node keys alone can be ground by a Sybil, so seating needs a permissioned node list, stake, or a VRF over an unbiasable seed.
4. **Everything is a recipe, storage is a cache.** Worlds grow locally from compact seeds + checkpoints. Cosmetics scale to device capability; collision, matter, portals, and physics are canonical.
5. **AI creates offline, never in the frame loop.** AI writes world seeds, parametric recipes, and generators at creation time — never inside the 60 Hz kernel loop.
6. **Post-quantum by default + crypto agility.** The kernel ships post-quantum from Day 1 (`ML-DSA-65` NIST FIPS 204 signatures, `BLAKE3` 256-bit hashes, and PQ-hybrid QUIC transport), while still tagging every hash and signature with a versioned `scheme_id` so future algorithms (e.g., `SLH-DSA`) can swap in cleanly.
7. **Git-style offline persistence.** Checkpoints are small, content-addressed, and cached on every participant's device (and optionally pinned on lightweight community/home anchor nodes). No central company owns or can shut down a world.

### Honest Technical Boundaries (Designed With Eyes Open)
- **Rule-breaking cheats** (flying, noclip, speedhacks, teleporting, item duping, fake damage): **impossible by design** via Law 1 + deterministic witness verification.
- **Client-side wallhacks behind solid boundaries:** **impossible in client RAM** via Laws 2 & 3. At the Fabric layer, v0.x relies on **neutral / anonymized rotating witnesses** (who are not playing inside the cell they simulate), behind a swappable `VisibilityLayer` trait so future fast ZK / commit-reveal proofs can drop in without rewriting the kernel.
- **Physically legal synthetic inputs (external aimbots / macros):** outside pure physics; addressed post-MVP via behavioral / motion-fingerprint layers.
- **Sequencer/host packet censorship:** since M8 each cell is kept by a 3-node committee (one sequencer, two witnesses that re-run every block) ranked per epoch by a hash of `(seed, epoch, cell, node)`. VRF-anonymized selection and censorship proofs from peer-gossip intent receipts remain `// FUTURE:` comments on the `WitnessCommittee` and `SequencerPolicy` traits.
- **Cosmetic modding of already-visible data:** once light reaches a player's eyes, a modified open-source renderer can style those visible pixels differently; true hiding only comes from never sending occluded data in the first place.

---

## 4. MVP Scope (Two Focused Phases)

### Phase 1 — MVP v0.1 (M0–M4 + M7): The Universe Kernel Proof
Goal: Deliver the **60-second magic moment** on Desktop before fighting VR/Android toolchains.
1. Load a tiny (~2 KB) seed → machine grows two stone/concrete rooms separated by a breakable wall, with wooden support beams and movable physical props.
2. Push/hit a wooden beam or wall with a muscle-driven body → real structural impulse fractures the concrete deterministically into conserved-mass debris, opening a physical **Portal**.
3. Player B on the other side of the wall **literally had 0 bytes of Player A in network traffic or RAM** while the wall stood; the instant the wall fractures, Player A becomes visible through the hole.
4. Built-in debug **"Try to Cheat"** buttons (illegal muscle force, fake signature, tampered Fabric state hash) are rejected automatically by the protocol with objective error/fraud proofs.
5. Delete all local caches and reload the small checkpoint seed → every fallen stone and splintered plank sits in the exact same position.

**In scope for v0.1:**
- Pure fixed-point deterministic kernel (`I32F32` + `i128` intermediates, no floats, no Rapier).
- Seed format v0 + Checkpoint Delta format (float-free, canonical `postcard` hashing).
- Procedural cell-and-wall generator (`seed-gen`) with voxelized/sub-panel destructible walls → exact integer rectangle portals.
- Per-cell event chain, batched signed `MotorFrame`s, per-entity Merkle state root (for instant desync forensics), and checkpoint rebasing.
- Neutral Fabric node (`seed-fabric`) + Desktop Nerve Terminal (`link-start`, Bevy strictly as thin renderer/input shell).
- Atomic `TransferOut`/`TransferIn` entity handoff across open portals + portal frustum visibility filtering.
- Offline AI seed generator CLI (`seed-forge`, optional/parallel after M2).

### Phase 2 — MVP v0.2 (M5–M6): VR Nerve Terminal
- **M5:** PC VR via OpenXR (`link-start`): 90 Hz local rendering of visible room + 60 Hz muscle-coupled VR hands (latency feels like physical weight, zero motion sickness).
- **M6:** Meta Quest standalone Android build: lower cosmetic fidelity, bit-identical canonical state root across x86_64 ↔ aarch64, capacity-scaled witness role so mobile headsets don't overheat.

### Out of Scope (Stub Traits Only — Do NOT Implement Yet)
- Zero-knowledge / MPC / FHE visibility (`// FUTURE: VisibilityLayer`).
- VRF-anonymized ("blind") witness selection & economic slashing (`// FUTURE:` on `WitnessCommittee`; the committees themselves ship in M8).
- Host/sequencer censorship proofs (`// FUTURE:` on `SequencerPolicy`).
- Deterministic fuel-metered integer WASM creator laws (`// FUTURE: LawModule`).
- Sovereign cross-world federation ("Seed Nexus"), avatar restyling, voice chat, NAT traversal, Apple Vision Pro, motion-fingerprint identity, shadow universes.

---

## 5. Locked Tech Stack

| Area | Locked Choice | Rationale |
|---|---|---|
| Language | Rust (stable, pinned `rust-toolchain.toml`) | Deterministic, memory-safe, compiles to x86_64 + aarch64 |
| Fixed-point math | `fixed` (`I32F32` base + `i128` intermediates) | **Zero floats in simulation.** Checked/saturating ops prevent overflow panics & consensus forks |
| Physics | Custom minimal fixed-point rigid-body + fracture kernel | **Rapier explicitly rejected** (uses `f32`/`f64`, incompatible with strict cross-CPU consensus). Simple primitives: boxes, spheres, capsules, voxelized breakable panels |
| PRNG | Pinned BLAKE3-XOF deterministic stream | Never `rand::StdRng` (unstable across crate versions) |
| Simulation loop | Pure standalone Rust structs/loop in `seed-core` | Never inside Bevy ECS (avoids parallel schedule & float `Transform` nondeterminism) |
| Client Renderer | Bevy (`wgpu`) strictly as thin cosmetic shell in `link-start` | Fast desktop + OpenXR + Vulkan rendering decoupled from sim |
| Networking | `quinn` (QUIC over UDP + `rustls` PQ hybrid `X25519MLKEM768`) | Post-quantum encrypted transport, multiplexed streams; LAN + direct IP for MVP |
| Canonical bytes | `serde` + `postcard` (binary) | Deterministic byte layout for hashing & wire; JSON/RON for human-readable seed authoring only |
| Hashing & Merkle | BLAKE3 | Content addressing, PRNG stream, per-entity state Merkle root |
| Signatures | `ML-DSA-65` (NIST FIPS 204, `scheme_id = 1`) behind versioned traits | Post-quantum by default (NIST Level 3); pure Rust (`ml-dsa` / `fips204`), swappable via `scheme_id` |
| Identity | Self-sovereign `PlayerId = blake3(scheme_id \|\| pubkey)` | Zero central accounts; session nonce handshake blocks replays |
| Creation CLI | Rust or Python CLI (`seed-forge`) calling an LLM | Strictly offline creation-time; strict schema validation |

---

## 6. Repository Layout (Cargo Workspace)

```text
seed/
├── Cargo.toml                  # workspace root
├── rust-toolchain.toml         # pinned stable toolchain
├── README.md
├── docs/
│   └── THE_SEED_MVP.md         # this specification
├── crates/
│   ├── seed-core/              # pure fixed-point math, PRNG, conserved matter, muscle bodies,
│   │                           # rigid-body & fracture solver, Causal Cells, Portals, gas limits
│   ├── seed-format/            # kernel formats: the WorldImage a world boots from, checkpoints
│   ├── seed-gen/               # userspace: float-free Seed v0 recipes and generators -> WorldImage
│   ├── seed-chain/             # per-cell blocks, batched MotorFrames, Merkle state roots,
│   │                           # fraud proofs, checkpoint rebase
│   ├── seed-crypto/            # versioned Signer/Verifier traits, ML-DSA-65 (FIPS 204), self-sovereign PlayerId
│   ├── seed-fabric/            # neutral Fabric node + witness verifier, portal frustum filter,
│   │                           # continuous 60 Hz clock, atomic portal handoff, QUIC networking
│   └── link-start/             # Nerve Terminal client: Bevy renderer + desktop/OpenXR input -> muscle effort
├── tools/
│   └── seed-forge/             # offline AI prompt -> validated Seed v0 CLI
├── seeds/                      # example seed recipes (e.g. twin_rooms_v0.json)
└── tests/
    └── determinism/            # x86_64 <-> aarch64 cross-platform determinism & desync forensics suite
```

**Hard Dependency Rule:** `seed-core`, `seed-format`, `seed-gen`, `seed-chain`, and `seed-crypto` must have **zero dependency on Bevy, wgpu, OpenXR, OS clocks, or networking**. They are pure, headless, deterministic libraries.

---

## 7. Core Technical Specifications

### 7.1 Fixed-Point & Units (`seed-core`)
- Base scalar: `Fixed = I32F32` (units: meters, kilograms, seconds, newtons).
- Multiplies, dot products, cross products, and squared distances widen to `i128` intermediates before rescaling with **checked/saturating arithmetic** (attacker-crafted extreme values must never panic a Fabric node).
- Deterministic integer `isqrt` and fixed-point lookup/polynomial `sin`/`cos` implemented in `seed-core` (no `libm` float calls).
- Deterministic `EntityId(u64)` allocated monotonically per cell (`CellId(u32)` + local counter) — never UUIDs or Bevy `Entity` handles.
- Ordered collections only (`BTreeMap`, `BTreeSet`, sorted `Vec`) — **never `HashMap` / `HashSet`** inside deterministic state.

### 7.2 Seed Format v0 & Checkpoint Delta (`seed-format`)
Human-readable JSON/RON for authoring; hashed exclusively via canonical `postcard` bytes of the parsed struct. **Zero floats** — fractional values use integer milli-units (`_mm`, `_bps`, `_milli`) or exact fixed-point decimal strings.

```json
{
  "format": "seed/0",
  "name": "Twin Stone Rooms",
  "rng_seed": 8829137741,
  "laws": "laws/0",
  "generator": "gen/twin-rooms/0",
  "params": {
    "room_width_mm": 8000,
    "room_depth_mm": 8000,
    "room_height_mm": 4000,
    "wall_thickness_mm": 400,
    "wall_grid": [4, 4],
    "style_hint": "torchlit weathered stone watchtower"
  },
  "materials": ["concrete", "stone", "wood", "iron"],
  "anchors": [
    { "id": "room_a_spawn", "cell": 0, "pos_mm": [-3000, 1000, 0] },
    { "id": "room_b_spawn", "cell": 1, "pos_mm": [3000, 1000, 0] }
  ],
  "parent": null,
  "checkpoint": null
}
```

- **Checkpoint Rebase (`checkpoint` field or companion `.seedchk` binary blob):** Contains `base_seed_hash`, `tick`, and the **complete canonical state** of every modified cell: all active bodies (positions, orientations, linear/angular velocities, masses, material IDs, sleeping flags), active joints/grabs, fractured wall panel bitmasks, open portals, per-cell PRNG cursors, and next `EntityId` counters.
- **Invariant:** Running from tick 0 to tick 1000 continuously MUST yield the **exact same `cell_state_root`** as checkpointing at tick 500, deleting all caches, reloading the checkpoint, and running ticks 500 → 1000.

### 7.3 Canonical Geometry, Materials & Physics "Gas Limits" (`laws/0`)
- **Canonical geometry contract** (shared by `seed-core` and every cosmetic renderer):
  - Static floors/walls (axis-aligned planes/boxes).
  - Dynamic rigid bodies (`Box`, `Sphere`, `Capsule`) with conserved mass and `MaterialId`.
  - **Destructible wall panels:** A wall separating two cells is canonically a deterministic `M x N` grid of solid panels (e.g., `4 x 4`). Each intact panel is `Opaque`. When net impulse exceeds `material.fracture_threshold`, that panel deterministically transitions to `OpenPortal(IntRect)` and spawns conserved-mass box debris (seeded by `(cell_id, panel_id, impact_point, impulse)`).
- **Physics Gas Limits** (baked into `laws/0` to prevent compute/memory DoS):
  - `MAX_FRACTURE_DEPTH = 2`
  - `MIN_FRAGMENT_MASS_GRAMS = 500` (smaller splinters become cosmetic dust, never physics bodies)
  - `MAX_DYNAMIC_BODIES_PER_CELL = 256` (oldest sleeping small debris merges/settles deterministically if exceeded)
  - `MAX_MOTOR_FRAMES_PER_PLAYER_PER_TICK = 1`
  - `MAX_BLOCK_BYTES = 65_536`

### 7.4 Motor Inputs (Law 1 — Never `set_position`, PQ-Friendly Batching)
Because an `ML-DSA-65` signature is 3,309 bytes, signing every individual 60 Hz frame would consume ~200 KB/s per player. Instead, each player maintains a **BLAKE3 hash chain** over their 60 Hz `MotorFrame`s and attaches **one `ML-DSA-65` anchor signature per epoch batch** (every 60 ticks = 1 Hz, or immediately on session handshake / portal crossing / checkpoint), keeping signature overhead to ~3.3 KB/s per player while preserving 100% post-quantum, publicly verifiable non-repudiation:

```rust
struct MotorFrame {
    tick: u64,
    session_nonce: u64,
    player: PlayerId,
    /// Running BLAKE3 hash chaining this frame to the player's previous frame
    prev_frame_hash: [u8; 32],
    /// Desired horizontal walk direction (unit-clamped fixed vector) + jump effort
    locomotion_dir: FixedVec2,
    jump_effort: Fixed,
    /// Target relative offsets for hands within physical arm-reach sphere;
    /// kernel applies bounded muscle force/torque toward targets against collisions.
    left_hand_target: RelativeHandTarget,
    right_hand_target: RelativeHandTarget,
    left_grip_effort: Fixed,   // 0..1
    right_grip_effort: Fixed,  // 0..1
    /// Present on epoch anchor ticks (every 60 ticks) and handshake/transfer boundaries
    epoch_signature: Option<VersionedSignature>,
}
```

- Every force, torque, speed, reach radius, and grip strength is **clamped and physically integrated by `laws/0`**. Pushing a hand target into concrete hits the concrete and stops — zero special-case anti-noclip checks.
- Cosmetic head look direction (for local camera & avatar gaze) is bounded and never clips the physical head/torso collider through solid walls.

### 7.5 Causal Cells, Portals & Atomic Handoff (`seed-core` + `seed-fabric`)
- Each `Cell` maintains its own deterministic tick loop, entity table, portal list, and `cell_state_root`.
- **Visibility Filtering (Law 2 & 3):**
  - A Nerve Terminal subscribed to `Cell A` receives **only**:
    1. Canonical visible entities inside `Cell A`,
    2. Signed **Boundary Emissions** onto `Cell A`'s walls (`AcousticImpulse`, `StructuralStress`), and
    3. Through any **`OpenPortal(rect)`** connecting `Cell A` ↔ `Cell B`, **only entities inside the fixed-point frustum** of that portal (plus a 2-tick causal lookahead margin for open doorways so turning a corner doesn't pop in).
  - If all panels between `Cell A` and `Cell B` are `Opaque`, **zero entity records from `Cell B` are ever serialized or sent to clients in `Cell A`**.
- **Atomic Portal Handoff (No Doorway Duping):**
  - When a body's center of mass crosses an `OpenPortal` from `Cell A` to `Cell B`, `Cell A` removes the entity and emits a signed `TransferOut { entity_snapshot, from_cell, to_cell, arrival_tick }`.
  - `Cell B` verifies the signature/proof and inserts the entity deterministically at `arrival_tick`. Single-cell ownership prevents duplication and split-brain physics.

### 7.6 Per-Cell Chain, Merkle Forensics & Fraud Proofs (`seed-chain`)
- Every cell tick produces a `CellBlock`:
  - `cell_id`, `tick`, `prev_block_hash`, `motor_frames` (sorted canonically by `PlayerId`), `incoming_transfers`, `outgoing_transfers`, `cell_state_root`, `producer_sig`.
- **Desync Forensics:** `cell_state_root` is a **deterministic Merkle root** (or sorted `[EntityId -> entity_hash]` commitment) over all canonical entities + portal states + RNG cursor. On any mismatch, two nodes diff entity hashes and print the exact diverging `(tick, cell_id, entity_id, field)` immediately.
- **Witness Verification & Fraud Proofs:**
  - Any witness holding `(prev_state, CellBlock)` verifies: (a) every `MotorFrame` hash-chain link, replay nonce, and `ML-DSA-65` epoch anchor signature is valid, (b) every incoming portal transfer `ML-DSA-65` proof is valid, (c) re-running `laws/0` produces the exact `cell_state_root`.
  - On mismatch, the witness emits a self-contained **`FraudProof`** (signed bad block + prev state root + expected root) that *any* node can verify objectively.

### 7.7 Continuous 60 Hz Clock & VR Comfort (`seed-fabric` + `link-start`)
- Fabric runs a **continuous 60 Hz tick clock** (never stalls the world waiting on one slow peer; late valid `MotorFrame`s are stamped into the next open tick).
- `link-start` interpolates visible cell snapshots smoothly at 90+ FPS on the GPU; local head orientation updates at native 90+ FPS with zero network wait.

---

## 8. Milestones & Acceptance Criteria

Build strictly in order. Do not start the next milestone until the current acceptance test passes.

### M0 — Workspace & Cross-Platform Determinism Foundation
- Cargo workspace with all crates stubbed and `rust-toolchain.toml` pinned.
- `seed-core` fixed-point math (`I32F32` + `i128` checked ops), BLAKE3-XOF PRNG, minimal rigid-body step, and per-entity Merkle state root.
- **Accept:** Headless test simulates 10,000 ticks of stacked boxes under gravity and prints `cell_state_root` + per-entity hashes. Root is bit-identical on Windows/Linux `x86_64` and `aarch64` (verified via GitHub Actions ARM64 runner or QEMU `aarch64-unknown-linux-gnu` / ARM device).

### M1 — Seed v0, Laws v0 & Twin-Room Cell Generator (Headless)
- Float-free `seed-format` parser/validator + canonical `postcard` hashing.
- `seed-gen` compiles `seeds/twin_rooms_v0.json` into two Causal Cells (`Cell 0`, `Cell 1`) separated by a `4 x 4` destructible concrete wall + wooden beams + movable props.
- Physics gas limits and mass-conserving sub-panel fracture implemented in `seed-core`.
- **Accept:** Same seed produces identical `CellGraph` Merkle roots on all platforms; fracturing a 10 kg concrete panel opens an exact `OpenPortal(IntRect)` and spawns debris with total mass ≤ 10 kg; repeated impacts respect `MAX_FRACTURE_DEPTH` and `MAX_DYNAMIC_BODIES_PER_CELL`.

### M2 — Desktop Nerve Terminal & Muscle-Force Interaction
- `link-start` renders visible cells using Bevy strictly as a thin cosmetic shell (flat screen, mouse/keyboard).
- Player moves and pushes/hits via `MotorFrame` muscle forces (trying to walk or push through intact concrete physically stops against the wall).
- Hitting the concrete wall above its fracture threshold breaks a panel open into a Portal + deterministic debris.
- **Accept:** Open `twin_rooms_v0.json` → push/smash through the wall → record `MotorFrame` log → replaying the log headlessly reproduces the exact same debris positions and `cell_state_root`.

### M3 — Per-Cell Event Chain, Checkpoints & Desync Forensics
- `seed-chain` records `CellBlock`s, builds per-entity Merkle roots, and rebases checkpoints into compact content-addressed snapshots.
- **Accept:** Play for 5+ minutes breaking walls and moving props → checkpoint at tick `T`, delete all caches, reload from checkpoint, replay remaining blocks to tick `T + 3000` → final `cell_state_root` is **bit-identical** to continuous un-checkpointed play. Deliberately flipping 1 bit in an entity triggers the forensics tool to pinpoint the exact `(tick, entity_id)`.

### M4 — The Nerve Boundary Proof (2 Players + Neutral Fabric Witness)
- `seed-fabric` runs the continuous 60 Hz simulation for `Cell 0` and `Cell 1` with QUIC networking, self-sovereign `PlayerId` handshake, portal frustum filtering, and atomic `TransferOut`/`TransferIn` doorway handoff.
- **Accept (The Signature MVP Proof):**
  1. Start 1 neutral `seed-fabric` node + 2 `link-start` terminals (Player A in `Cell 0`, Player B in `Cell 1` behind intact concrete).
  2. **Zero-RAM-Leak Test:** Inspect Player B's received network stream and client state while the wall is intact → **0 bytes** of Player A's entity or coordinates exist on Player B's machine.
  3. **Portal Emergence Test:** Player A fractures a concrete panel → portal opens → Player B sees the debris and Player A through the hole; walking/throwing an object through the hole executes an atomic handoff without duplication.
  4. **Impossible-to-Cheat Test:** Debug flags triggering (a) tampered client (`MotorFrame` bad sig / replay / over-limit force) and (b) tampered Fabric node (fudged physics / altered `cell_state_root`) are both caught and rejected with verifiable `FraudProof`s.

### M7 — Seed Forge (Offline Creation-Time AI CLI — Can Run Any Time After M2)
- CLI: `seed-forge "a torchlit stone watchtower split by a cracked wall with wooden crates"` → outputs a float-free `seed/0` recipe.
- Strict schema validation; invalid LLM output is rejected with clear errors, never silently auto-fixed.
- **Accept:** Generated seed loads directly in M2/M4 without manual edits.

---

### Phase 2 — MVP v0.2 (After v0.1 Passes)

### M5 — PC VR Nerve Terminal (OpenXR)
- OpenXR head + hand tracking in `link-start`: 90 FPS local visual rendering of visible cells, 60 Hz muscle-coupled VR hands (grabbing, pushing, swinging with physical weight/inertia).
- **Accept:** Stable 90 FPS on mid-range PC VR (RTX 3060 class) via SteamVR or Quest Link; physical hands stop naturally against concrete walls.

### M6 — Meta Quest Standalone & Cross-Arch Consensus
- Android/Vulkan build for Quest with lighter cosmetic meshes/shaders and identical canonical geometry/laws.
- Capacity-scaled witness role (mobile device verifies/witnesses lightweight load without thermal throttling).
- **Accept:** A Quest player (aarch64) and a PC player (x86_64) share `twin_rooms_v0.json`; witness `cell_state_root` hashes match identically across architectures.

### M8 — Multi-Node Fabric & Swarm Stress Test
- **Shards (`seed-core`):** `Universe::step` is two phases, `step_contacts` then `settle`, and a `Universe` may hold one cell plus its bounding walls (`Universe::shard`). Neighbouring shards trade only panel hits on shared walls and portal transfers; `state_root_of` composes per-cell roots into the world root. laws/0 math and golden roots are unchanged.
- **Per-cell chains (`seed-chain`):** a `CellBlock` records the sequencer's input, the neighbours' hits and the arrivals it took in, so a `CellWitness` holding only that cell re-runs it alone. A wrong hit list, crossing or root is a `CellFraudProof` anyone with the prior cell state verifies. Avatars cross with their motor session.
- **Committees (`seed-fabric`):** `WitnessCommittee` (`RankedCommittees`) seats 3 nodes per cell per epoch; `SequencerPolicy` (`FirstLive`) lets the best-ranked live member sequence. Terminals never simulate any cell. A tick commits only when every block is witnessed: a sequencer that crashes mid-tick or is proven dishonest leaves every committee, the next-ranked witness takes over from its identical replica, a fresh node syncs in, and the tick re-runs. Committees re-rank at every epoch checkpoint (600 ticks).
- **Swarm:** `cargo swarm` runs 8 nodes and 30 bot players in `seeds/hall_v0.json` (`gen/hall/0`, twelve rooms) with a live desktop terminal; `cargo swarm --vr` puts you in the headset; `cargo swarm --headless` reports tick times.
- **Honest boundary:** the nodes are independent (own keys, own replicas, signed messages only) but run in one process; the per-tick exchange between them is in memory. Node-to-node QUIC peering, VRF seat proofs and censorship proofs are next.
- **Accept:** `m6_mesh` stays bit-identical to one universe stepped with the same inputs through cross-node handoffs, a mid-tick crash, a fraud ejection and two rotations; `m6_swarm` runs 30 bots and a live PQ-QUIC human on 8 nodes with p95 Fabric tick under 16.6 ms in release.

---

## 9. Rules for AI Coding Agents

1. **Determinism is sacred.** Zero `f32`/`f64`, `HashMap`, `SystemTime`, or thread-order dependence in `seed-core`, `seed-format`, `seed-gen`, or `seed-chain`.
2. **Never bolt on "anti-cheat" patches.** If a cheat seems possible (e.g., clipping or duping), fix the underlying physical law or Nerve Boundary — do not add an `if is_cheating()` band-aid.
3. **Headless core always compiles and tests without a GPU.**
4. **Pure sim loop, dumb Bevy shell.** Never move simulation state into Bevy ECS systems.
5. **Tests before features.** Every milestone ships with automated acceptance tests matching Section 8.
6. **Immutability of versioned laws/generators.** Once `laws/0` or `gen/.../0` is committed and tested, breaking changes require a new version ID.
7. **Stub future layers cleanly.** Leave trait definitions with `// FUTURE:` comments for out-of-scope features (`VisibilityLayer`, `LawModule`, and the VRF and censorship-proof parts of `WitnessCommittee` / `SequencerPolicy`) — never implement them prematurely.
8. **Stop and ask if a practical constraint conflicts with any of the Three Unified Laws** — never silently compromise a law.

---

## 10. Post-MVP Roadmap (Context Only — Do Not Build in MVP)

- **Distributed Blind Fabric:** VRF-assigned, anonymized, epoch-rotating witness committees so no Fabric node knows which social match/players belong to an opaque `CellId`, plus multi-node sequencer resilience against censorship.
- **Zero-Knowledge / Cryptographic Visibility Plug-In:** Swap in fast ZK / commit-reveal visibility behind `VisibilityLayer` as proving hardware matures.
- **Universal World Rules (`LawModule`):** Deterministic, fuel-metered, float-free WebAssembly (Wasmtime) modules so creators can define arbitrary genres (magic, vehicles, ballistics, economies) on the same kernel.
- **Expressive Procedural Craft:** Composable parametric/SDF recipes and procedural PBR shaders so worlds have true artistic soul while remaining compact DNA.
- **Sovereign Cross-World Federation ("Seed Nexus"):** Opt-in trust policies between sovereign worlds for carrying avatars and provenance-verified items across borders.
- **Behavioral Layer & World Director:** Motion-fingerprint identity, shadow-universe isolation for physically-legal bots, and slow-timescale AI world direction ("Cardinal").
