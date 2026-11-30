//! seed-format: the float-free `seed/0` recipe and the `seedchk/0` checkpoint.
//!
//! JSON is for authoring only. Identity is the BLAKE3 hash of the parsed struct's canonical
//! `postcard` bytes, so whitespace and key order never change a seed's hash.

use seed_core::hash::{canonical_bytes, hash_bytes, hash_canonical};
use seed_core::{laws, Hash32, MaterialId, Universe};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const SEED_FORMAT: &str = "seed/0";
pub const CHECKPOINT_FORMAT: &str = "seedchk/0";
pub const GEN_TWIN_ROOMS: &str = "gen/twin-rooms/0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seed {
    pub format: String,
    pub name: String,
    pub rng_seed: u64,
    pub laws: String,
    pub generator: String,
    pub params: TwinRoomsParams,
    pub materials: Vec<String>,
    pub anchors: Vec<Anchor>,
    /// Hex hash of the seed this one was derived from.
    pub parent: Option<String>,
    /// Hex content address of a `seedchk/0` checkpoint to resume from.
    pub checkpoint: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TwinRoomsParams {
    pub room_width_mm: i64,
    pub room_depth_mm: i64,
    pub room_height_mm: i64,
    pub wall_thickness_mm: i64,
    /// `[columns, rows]` of destructible panels in the dividing wall.
    pub wall_grid: [u16; 2],
    /// Cosmetic only. Renderers may use it; the kernel never reads it.
    pub style_hint: String,
    #[serde(default = "default_beams")]
    pub beams_per_room: u8,
    #[serde(default = "default_crates")]
    pub crates_per_room: u8,
}

fn default_beams() -> u8 {
    2
}

fn default_crates() -> u8 {
    3
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub id: String,
    pub cell: u32,
    pub pos_mm: [i64; 3],
}

/// Why a seed was rejected. Never auto-fixed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedError(pub Vec<String>);

impl fmt::Display for SeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "invalid seed:")?;
        for e in &self.0 {
            writeln!(f, "  - {e}")?;
        }
        Ok(())
    }
}

impl std::error::Error for SeedError {}

impl Seed {
    /// Parse and validate authoring JSON. Floats fail to parse into the integer fields.
    pub fn from_json(text: &str) -> Result<Seed, SeedError> {
        let seed: Seed =
            serde_json::from_str(text).map_err(|e| SeedError(vec![format!("parse: {e}")]))?;
        seed.validate()?;
        Ok(seed)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("seed serializes")
    }

    pub fn hash(&self) -> Hash32 {
        hash_canonical("the-seed seed v0", self)
    }

    pub fn validate(&self) -> Result<(), SeedError> {
        let mut errs = Vec::new();
        let mut check = |ok: bool, msg: String| {
            if !ok {
                errs.push(msg);
            }
        };
        check(
            self.format == SEED_FORMAT,
            format!("format must be \"{SEED_FORMAT}\", got \"{}\"", self.format),
        );
        check(
            self.laws == laws::LAWS_ID,
            format!("laws must be \"{}\", got \"{}\"", laws::LAWS_ID, self.laws),
        );
        check(
            self.generator == GEN_TWIN_ROOMS,
            format!(
                "unknown generator \"{}\" (known: {GEN_TWIN_ROOMS})",
                self.generator
            ),
        );
        check(
            !self.name.trim().is_empty() && self.name.len() <= 128,
            "name must be 1..=128 bytes".into(),
        );

        let p = &self.params;
        let range = |v: i64, lo: i64, hi: i64, field: &str| {
            (lo..=hi)
                .contains(&v)
                .then_some(())
                .ok_or(format!("params.{field} = {v} must be within {lo}..={hi}"))
        };
        for r in [
            range(p.room_width_mm, 2_000, 50_000, "room_width_mm"),
            range(p.room_depth_mm, 2_000, 50_000, "room_depth_mm"),
            range(p.room_height_mm, 2_000, 20_000, "room_height_mm"),
            range(
                p.wall_thickness_mm,
                laws::MIN_WALL_THICKNESS_MM,
                2_000,
                "wall_thickness_mm",
            ),
        ] {
            if let Err(e) = r {
                check(false, e);
            }
        }
        check(
            (1..=8).contains(&p.wall_grid[0]) && (1..=8).contains(&p.wall_grid[1]),
            format!(
                "params.wall_grid = {:?} must be [1..=8, 1..=8]",
                p.wall_grid
            ),
        );
        check(
            p.style_hint.len() <= 256,
            "params.style_hint must be <= 256 bytes".into(),
        );
        check(
            p.beams_per_room <= 6,
            format!("params.beams_per_room = {} must be <= 6", p.beams_per_room),
        );
        check(
            p.crates_per_room <= 12,
            format!(
                "params.crates_per_room = {} must be <= 12",
                p.crates_per_room
            ),
        );

        for m in &self.materials {
            check(
                MaterialId::by_name(m).is_some(),
                format!("unknown material \"{m}\" (known: concrete, stone, wood, iron)"),
            );
        }
        let mut ids = std::collections::BTreeSet::new();
        for a in &self.anchors {
            check(
                ids.insert(a.id.clone()),
                format!("duplicate anchor id \"{}\"", a.id),
            );
            check(
                a.cell <= 1,
                format!(
                    "anchor \"{}\": cell {} does not exist (twin rooms has cells 0 and 1)",
                    a.id, a.cell
                ),
            );
            let half_t = p.wall_thickness_mm / 2;
            let (x0, x1) = if a.cell == 0 {
                (-half_t - p.room_width_mm, -half_t)
            } else {
                (half_t, half_t + p.room_width_mm)
            };
            let [x, y, z] = a.pos_mm;
            check(
                x > x0 && x < x1 && y >= 0 && y < p.room_height_mm && z.abs() < p.room_depth_mm / 2,
                format!(
                    "anchor \"{}\" at {:?} lies outside cell {}",
                    a.id, a.pos_mm, a.cell
                ),
            );
        }
        for (field, v) in [("parent", &self.parent), ("checkpoint", &self.checkpoint)] {
            if let Some(h) = v {
                check(
                    h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()),
                    format!("{field} must be a 64-char hex hash"),
                );
            }
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(SeedError(errs))
        }
    }
}

/// Complete canonical state at `tick`, rebased on `base_seed_hash`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub format: String,
    pub base_seed_hash: Hash32,
    pub universe: Universe,
}

impl Checkpoint {
    pub fn new(base_seed_hash: Hash32, universe: Universe) -> Self {
        Checkpoint {
            format: CHECKPOINT_FORMAT.into(),
            base_seed_hash,
            universe,
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        canonical_bytes(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Checkpoint, String> {
        let c: Checkpoint =
            postcard::from_bytes(bytes).map_err(|e| format!("checkpoint decode: {e}"))?;
        if c.format != CHECKPOINT_FORMAT {
            return Err(format!(
                "checkpoint format \"{}\" is not {CHECKPOINT_FORMAT}",
                c.format
            ));
        }
        Ok(c)
    }

    /// Content address: hash of the canonical bytes.
    pub fn address(&self) -> Hash32 {
        hash_bytes("the-seed checkpoint v0", &self.to_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWIN: &str = include_str!("../../../seeds/twin_rooms_v0.json");

    #[test]
    fn example_seed_parses_and_hash_ignores_formatting() {
        let a = Seed::from_json(TWIN).unwrap();
        let reformatted = a.to_json();
        assert_ne!(reformatted, TWIN);
        assert_eq!(Seed::from_json(&reformatted).unwrap().hash(), a.hash());
    }

    #[test]
    fn floats_and_bad_values_are_rejected_with_reasons() {
        let float = TWIN.replace("\"room_width_mm\": 8000", "\"room_width_mm\": 8000.5");
        assert!(Seed::from_json(&float)
            .unwrap_err()
            .to_string()
            .contains("parse"));

        let mut s = Seed::from_json(TWIN).unwrap();
        s.generator = "gen/castle/9".into();
        s.params.wall_grid = [0, 4];
        s.materials.push("unobtainium".into());
        s.anchors[0].pos_mm = [5_000, 0, 0];
        let errs = s.validate().unwrap_err().0;
        assert_eq!(errs.len(), 4, "{errs:#?}");
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let extra = TWIN.replace("\"rng_seed\"", "\"cheat_mode\": true, \"rng_seed\"");
        assert!(Seed::from_json(&extra).is_err());
    }
}
