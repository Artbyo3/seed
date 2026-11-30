//! seed-format: the `WorldImage` the kernel boots, the float-free `seed/0` recipe, and the
//! `seedchk/0` checkpoint.
//!
//! JSON is for authoring only. Identity is the BLAKE3 hash of the parsed struct's canonical
//! `postcard` bytes, so whitespace and key order never change a seed's hash.

use seed_core::hash::{canonical_bytes, hash_bytes, hash_canonical};
use seed_core::{laws, CellId, Hash32, MaterialId, Universe, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// The starting state of a world: what the kernel boots. A generator, an editor or an importer
/// (all userspace) makes it; the kernel never knows how.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldImage {
    pub name: String,
    /// The law version the world runs under, e.g. `laws/0`.
    pub laws: String,
    /// What the world was made from, e.g. its recipe's hash. Every chain in the world starts
    /// from it, so two worlds with the same state but different origins never share a chain.
    pub origin: Hash32,
    pub universe: Universe,
    /// Named places players can enter at.
    pub anchors: BTreeMap<String, (CellId, Vec3)>,
}

impl WorldImage {
    /// Refuse a world written for laws this kernel does not have.
    pub fn check_laws(&self) -> Result<(), String> {
        if self.laws == laws::LAWS_ID {
            Ok(())
        } else {
            Err(format!(
                "world \"{}\" needs {}, this kernel runs {}",
                self.name,
                self.laws,
                laws::LAWS_ID
            ))
        }
    }
}

pub const SEED_FORMAT: &str = "seed/0";
pub const CHECKPOINT_FORMAT: &str = "seedchk/0";
pub const GEN_TWIN_ROOMS: &str = "gen/twin-rooms/0";
pub const GEN_LEAF: &str = "gen/leaf/0";
pub const GEN_HALL: &str = "gen/hall/0";
pub const GENERATORS: [&str; 3] = [GEN_TWIN_ROOMS, GEN_LEAF, GEN_HALL];

/// `gen/hall/0` lays this many equal rooms in a row.
pub const HALL_ROOMS: usize = 12;

/// Leaf rooms from stem to tip: width and depth as thousandths of the room params.
pub const LEAF_ROOMS: [(&str, i64, i64); 5] = [
    ("stem", 750, 300),
    ("base", 1000, 700),
    ("heart", 1000, 1000),
    ("upper", 1000, 700),
    ("tip", 600, 350),
];

/// Interior extent of one cell along x (mm), and its depth along z centered on z = 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellSpan {
    pub x0: i64,
    pub x1: i64,
    pub depth: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seed {
    pub format: String,
    pub name: String,
    pub rng_seed: u64,
    pub laws: String,
    pub generator: String,
    pub params: RoomParams,
    pub materials: Vec<String>,
    pub anchors: Vec<Anchor>,
    /// Hex hash of the seed this one was derived from.
    pub parent: Option<String>,
    /// Hex content address of a `seedchk/0` checkpoint to resume from.
    pub checkpoint: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomParams {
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

    /// Interior span of every cell this seed's generator lays out, in `CellId` order. Both the
    /// validator and the generator read the layout from here.
    pub fn cell_spans(&self) -> Vec<CellSpan> {
        let p = &self.params;
        let (w, d, t) = (p.room_width_mm, p.room_depth_mm, p.wall_thickness_mm);
        match self.generator.as_str() {
            GEN_TWIN_ROOMS => vec![
                CellSpan {
                    x0: -t / 2 - w,
                    x1: -t / 2,
                    depth: d,
                },
                CellSpan {
                    x0: t / 2,
                    x1: t / 2 + w,
                    depth: d,
                },
            ],
            GEN_LEAF => {
                let mut x = 0;
                LEAF_ROOMS
                    .iter()
                    .map(|&(_, wm, dm)| {
                        let span = CellSpan {
                            x0: x,
                            x1: x + w * wm / 1000,
                            depth: d * dm / 1000,
                        };
                        x = span.x1 + t;
                        span
                    })
                    .collect()
            }
            GEN_HALL => (0..HALL_ROOMS as i64)
                .map(|i| CellSpan {
                    x0: i * (w + t),
                    x1: i * (w + t) + w,
                    depth: d,
                })
                .collect(),
            _ => Vec::new(),
        }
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
            GENERATORS.contains(&self.generator.as_str()),
            format!(
                "unknown generator \"{}\" (known: {})",
                self.generator,
                GENERATORS.join(", ")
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

        if self.generator == GEN_HALL {
            check(
                p.wall_grid[1] >= 2,
                "gen/hall/0 needs at least 2 panel rows (its doorways are the bottom half)".into(),
            );
        }
        if self.generator == GEN_LEAF {
            check(
                p.room_depth_mm >= 8_000 && p.room_height_mm >= 4_000 && p.wall_grid[1] >= 2,
                "gen/leaf/0 needs room_depth_mm >= 8000, room_height_mm >= 4000 and at least 2 \
                 panel rows (its narrow stem must still fit a doorway)"
                    .into(),
            );
        }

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
            let spans = self.cell_spans();
            if spans.is_empty() {
                continue; // unknown generator, already reported
            }
            let Some(span) = spans.get(a.cell as usize) else {
                check(
                    false,
                    format!(
                        "anchor \"{}\": cell {} does not exist ({} has cells 0..={})",
                        a.id,
                        a.cell,
                        self.generator,
                        spans.len().saturating_sub(1)
                    ),
                );
                continue;
            };
            let [x, y, z] = a.pos_mm;
            check(
                x > span.x0
                    && x < span.x1
                    && y >= 0
                    && y < p.room_height_mm
                    && z.abs() < span.depth / 2,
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
        s.params.wall_grid = [0, 4];
        s.materials.push("unobtainium".into());
        s.anchors[0].pos_mm = [5_000, 0, 0];
        s.anchors[1].cell = 7;
        let errs = s.validate().unwrap_err().0;
        assert_eq!(errs.len(), 4, "{errs:#?}");

        // An unknown generator has no layout, so only the generator itself is reported.
        let mut s = Seed::from_json(TWIN).unwrap();
        s.generator = "gen/castle/9".into();
        assert_eq!(s.validate().unwrap_err().0.len(), 1);
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let extra = TWIN.replace("\"rng_seed\"", "\"cheat_mode\": true, \"rng_seed\"");
        assert!(Seed::from_json(&extra).is_err());
    }
}
