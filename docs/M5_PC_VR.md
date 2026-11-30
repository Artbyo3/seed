# M5 — PC VR Nerve Terminal (Quest Link via SteamVR OpenXR)

> **Build brief for M5** — read `docs/THE_SEED_MVP.md` (Sections 2, 7.4, 8 M5, 9) and `crates/link-start/` before writing code.

## Target Environment
- **OS:** Windows 10/11 (`x86_64`)
- **Headset & Runtime:** Meta Quest connected via **Quest Link** running through **SteamVR** (SteamVR set as active OpenXR runtime).
- **Controller profile:** `/interaction_profiles/oculus/touch_controller` (plus `/interaction_profiles/khr/simple_controller` fallback).

---

## Hard Constraints (Non-Negotiable)

1. **Zero changes to pure kernel determinism or `laws/0` golden roots.**
   - Do **not** alter `seed-core`, `seed-format`, `seed-gen`, `seed-chain`, or `seed-crypto` physics math or `tests/determinism/golden.txt`.
   - `cargo test --workspace --exclude link-start` must remain 100% green and bit-identical.
2. **Feature-gated so desktop never breaks.**
   - Gate all OpenXR / VR dependencies and code behind an optional Cargo feature `vr` in `crates/link-start/Cargo.toml` (disabled by default).
   - `cargo leaf`, `cargo leaf --solo`, and `cargo run -p link-start` must continue compiling and running identically with zero OpenXR runtime installed.
3. **Pure Nerve Terminal (Law 3).**
   - Zero simulation state in Bevy ECS.
   - All VR inputs convert strictly into `seed_core::MotorIntent::clamped()` sent through the existing `link::Connection` (supporting both local kernel and PQ-QUIC Fabric multiplayer).
   - Never send raw VR coordinates to override avatar position; never read hidden cells.

---

## Architecture & Implementation Plan

### 1. OpenXR Integration (`crates/link-start`)
- `link-start` currently uses **Bevy `0.16`**.
- Check crates.io for a Bevy `0.16`-compatible OpenXR integration first (prefer `bevy_mod_openxr` / `bevy_mod_xr` if a `0.16`-compatible release exists; otherwise evaluate the cleanest minimal `openxr` + Bevy `0.16` path or note exact version constraints in a short doc comment — do not downgrade or destabilize desktop `link-start`).
- Keep VR code cleanly isolated in `crates/link-start/src/vr.rs` (compiled under `#[cfg(feature = "vr")]`), reusing `link::Connection`, `SceneSync`, `Palette`, `Tour`, and `Terminal` from `shell.rs`.
- Add convenient Cargo aliases in `.cargo/config.toml`:
  - `cargo leaf-vr` → launches the Fabric node + VR Player A (`--features vr`) + optional desktop spectator/Player B window so you can test the Nerve Boundary live (Player B on monitor, Player A in Quest headset!).
  - `cargo leaf-vr --solo` → solo VR in `seeds/leaf_v0.json` on the local kernel.

### 2. Zero-Nausea Rendering vs. 60 Hz Fabric Loop
- **Display rate (72 / 90 / 120 Hz via OpenXR):**
  - The XR tracking rig's world origin follows the interpolated canonical avatar body position (`prev..cur` from `Terminal` perceptions, feet on floor).
  - HMD head position/rotation drives the stereo cameras **locally at full headset refresh rate** with zero network wait.
  - **Wall-clip visual comfort:** Keep the avatar's canonical collider obeying concrete walls; if the user leans their real head into a solid wall, softly fade/vignette or clamp the view cleanly without ever leaking hidden-cell entities (hidden cells are not in RAM anyway).
- **Fixed 60 Hz (`FixedUpdate`):**
  - Sample VR controller poses, thumbsticks, and triggers, convert to `seed_core::MotorIntent` using `fx(...)`, clamp via `.clamped()`, and send to `Terminal.conn`.

### 3. Quest Touch Controller Mapping (`MotorIntent`)
Map OpenXR actions for Oculus Touch controllers into `seed_core::MotorIntent`:
- **Left thumbstick (X, Y):** Horizontal `locomotion_dir` rotated by HMD horizontal yaw (partial tilt walks `~0.5`, full tilt or thumbstick click sprints `1.0`).
- **Right thumbstick X:** Smooth or 30° comfort snap-turn of the XR rig yaw offset (default: 30° snap-turn so Quest Link users don't get motion-sick).
- **Right `A` button:** `jump_effort` (`1.0` when pressed).
- **Left / Right hand poses:** Controller position relative to the avatar body center (transformed by XR rig yaw), converted to fixed-point `left_hand_target` / `right_hand_target` (clamped to `laws::ARM_REACH`).
- **Left / Right grip analog trigger (`0.0..=1.0`):** `left_grip_effort` / `right_grip_effort` (`0.0` = shove on contact, `> 0.0` = spring-grab physical props like wooden beams, crates, and the battering ram!).
- **Left `X` / `Y` buttons (optional debug):** Trigger recenter (`X`) or cycle Try-to-Cheat test (`Y`) so cheats can be tested inside the headset too.

### 4. Physical Hand Rendering (Visible Law 1 Feedback)
- Render two clear physical hand meshes (`left` and `right`) in `link-start`:
  - Compute the rendered physical hand position clamped to `laws::ARM_REACH` and **stopped against solid `Perception.statics` and opaque `Perception.walls`**, so when you push your real controller into concrete, you **visibly see your physical hand stop flat against the wall**.
  - Optionally render a subtle translucent ghost outline at the raw controller pose *only* when blocked by concrete so the player immediately feels physical resistance.
- Verify that grabbing a wooden beam / battering ram / crate with grip trigger and swinging it into the wood or concrete wall accelerates the prop via `apply_intent` and fractures the wall cleanly under `laws/0`!

### 5. VR-Safe HUD (`LEAF TOUR`)
- Screen-space Bevy UI (`Hud`) does not render cleanly in stereo XR.
- In VR mode, display a compact **world-space / left-wrist diegetic status board** (or floating panel anchored gently beside the left hand when looking at your wrist) showing:
  - Current cell ID, state root prefix, connection/cheat rejection alerts, and `LEAF TOUR` progress.

---

## Verification & Acceptance Criteria

1. **Zero regressions on headless & desktop:**
   - `cargo test --workspace --exclude link-start` → all tests pass, golden roots unchanged.
   - `cargo check -p link-start` (default desktop, no `vr` feature) → compiles with zero errors.
2. **VR build verification:**
   - `cargo check -p link-start --features vr` → compiles cleanly on Windows `x86_64`.
   - Unit tests for VR input-to-`MotorIntent` conversion (thumbstick yaw rotation, reach clamping, grip clamping, snap-turn) pass headlessly.
3. **Manual Quest Link + SteamVR test checklist** (document in `README.md` under a short `## VR (Quest Link + SteamVR)` section):
   - Connect Quest via Quest Link → open **SteamVR** → SteamVR Settings → **OpenXR** → confirm **SteamVR** is the active OpenXR runtime.
   - Run `cargo leaf-vr --solo` (solo) or `cargo leaf-vr` (VR Player A + desktop Player B side by side).
   - Confirm: smooth stereo rendering (target 90 FPS on RTX 3060+ class GPU), left-stick walking + right-stick snap-turn, physical hands stop against concrete walls, grabbing and swinging a beam/crate breaks the wood wall into deterministic debris, and Player B on desktop sees Player A appear only after the wall breaks.
