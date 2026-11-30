//! seed-forge: offline, creation-time AI. A prompt becomes a validated `seed/0` recipe.
//!
//! The model only proposes. Its output goes through the same strict validator every seed goes
//! through, then is grown and simulated briefly. Anything invalid is rejected with the reasons;
//! nothing is auto-fixed. None of this runs inside the 60 Hz kernel loop.

use seed_format::{Seed, SeedError};
use serde_json::{json, Value};

pub const MODEL: &str = "claude-opus-5-5";
pub const API_URL: &str = "https://api.anthropic.com/v1/messages";
pub const API_VERSION: &str = "2026-10-21";
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

const SYSTEM: &str = "You design world recipes for The Seed, a deterministic physics kernel. \
Reply with one seed/0 recipe for the generator gen/twin-rooms/0: two rooms along the x axis, \
cell 0 at negative x and cell 1 at positive x, split by a destructible concrete wall on x = 0.\n\
Rules the validator enforces (a recipe that breaks any of them is rejected, not repaired):\n\
- format \"seed/0\", laws \"laws/0\", generator \"gen/twin-rooms/0\".\n\
- All lengths are integer millimetres. room_width_mm and room_depth_mm 2000..=50000, \
room_height_mm 2000..=20000, wall_thickness_mm 350..=2000.\n\
- wall_grid is [columns, rows] of breakable panels, each 1..=8.\n\
- beams_per_room 0..=6, crates_per_room 0..=12.\n\
- materials only from: concrete, stone, wood, iron.\n\
- style_hint is cosmetic text, at most 256 bytes; name 1..=128 bytes.\n\
- Give exactly two anchors with unique ids: one in cell 0 with -wall_thickness_mm/2 - room_width_mm < x < -wall_thickness_mm/2, \
one in cell 1 with wall_thickness_mm/2 < x < wall_thickness_mm/2 + room_width_mm; for both, 0 <= y < room_height_mm \
(use about 1000) and |z| < room_depth_mm/2. Name them room_a_spawn and room_b_spawn.\n\
- rng_seed is any non-negative integer.\n\
Translate the user's description into these parameters; put the look and mood into style_hint.";

/// JSON schema for structured outputs. Integer-only, so the model cannot emit a float.
pub fn schema() -> Value {
    let int = json!({"type": "integer"});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["format", "name", "rng_seed", "laws", "generator", "params", "materials", "anchors"],
        "properties": {
            "format": {"type": "string"},
            "name": {"type": "string"},
            "rng_seed": int,
            "laws": {"type": "string"},
            "generator": {"type": "string"},
            "params": {
                "type": "object",
                "additionalProperties": false,
                "required": ["room_width_mm", "room_depth_mm", "room_height_mm", "wall_thickness_mm", "wall_grid", "style_hint", "beams_per_room", "crates_per_room"],
                "properties": {
                    "room_width_mm": int, "room_depth_mm": int, "room_height_mm": int, "wall_thickness_mm": int,
                    "wall_grid": {"type": "array", "items": int},
                    "style_hint": {"type": "string"},
                    "beams_per_room": int, "crates_per_room": int
                }
            },
            "materials": {"type": "array", "items": {"type": "string"}},
            "anchors": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["id", "cell", "pos_mm"],
                    "properties": {"id": {"type": "string"}, "cell": int, "pos_mm": {"type": "array", "items": int}}
                }
            }
        }
    })
}

/// The Messages API request body. `fallback` opts into server-side refusal fallback.
pub fn request_body(prompt: &str, fallback: bool) -> Value {
    let mut body = json!({
        "model": MODEL,
        "max_tokens": 16000,
        "system": SYSTEM,
        "output_config": {"effort": "medium", "format": {"type": "json_schema", "schema": schema()}},
        "messages": [{"role": "user", "content": prompt}],
    });
    if fallback {
        body["fallbacks"] = json!("default");
    }
    body
}

#[derive(Debug)]
pub enum ForgeError {
    Api(String),
    Refused(String),
    Truncated,
    NoText,
    Invalid(SeedError),
    DoesNotGrow(String),
}

impl std::fmt::Display for ForgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ForgeError::Api(e) => write!(f, "API error: {e}"),
            ForgeError::Refused(why) => write!(f, "the model declined: {why}"),
            ForgeError::Truncated => write!(
                f,
                "the model ran out of output tokens before finishing the recipe"
            ),
            ForgeError::NoText => write!(f, "the response held no text block"),
            ForgeError::Invalid(e) => write!(f, "rejected model output, {e}"),
            ForgeError::DoesNotGrow(e) => write!(f, "the recipe validated but failed to grow: {e}"),
        }
    }
}

/// Turn a Messages API response into a seed that validates, grows, and simulates.
pub fn seed_from_response(resp: &Value) -> Result<Seed, ForgeError> {
    match resp["stop_reason"].as_str() {
        Some("refusal") => {
            let why = resp["stop_details"]["explanation"]
                .as_str()
                .or(resp["stop_details"]["category"].as_str())
                .unwrap_or("no reason given");
            return Err(ForgeError::Refused(why.to_string()));
        }
        Some("max_tokens") => return Err(ForgeError::Truncated),
        _ => {}
    }
    let text: String = resp["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    if text.trim().is_empty() {
        return Err(ForgeError::NoText);
    }
    let seed = Seed::from_json(&text).map_err(ForgeError::Invalid)?;
    prove_it_runs(&seed)?;
    Ok(seed)
}

/// Grow the seed and run two seconds of physics, so "valid" also means "loads in a terminal".
pub fn prove_it_runs(seed: &Seed) -> Result<(), ForgeError> {
    let grown = seed_gen::grow(seed).map_err(|e| ForgeError::DoesNotGrow(e.to_string()))?;
    let mut u = grown.universe;
    for _ in 0..120 {
        let _ = u.step(&Default::default());
    }
    Ok(())
}
