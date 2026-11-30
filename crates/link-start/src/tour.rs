//! The Leaf guided tour: a checklist that ticks itself off from what this terminal perceives.
//!
//! Purely cosmetic and local. It reads perceptions and notices like the HUD does and never
//! touches the kernel.

use seed_core::{CellId, EntityId, Fixed, Perception, Shape, Vec3};
use std::collections::{BTreeMap, VecDeque};

/// The sealed room at the end of the leaf, behind the stone wall.
const TIP: CellId = CellId(4);

struct Step {
    text: &'static str,
    done: bool,
}

pub struct Tour {
    steps: Vec<Step>,
    networked: bool,
    start_eye: Option<Vec3>,
    start_cell: Option<CellId>,
    start_open: Option<usize>,
    first_seen: BTreeMap<EntityId, Vec3>,
}

fn far(a: Vec3, b: Vec3, mm: i64) -> bool {
    (a - b).length() > Fixed::from_milli(mm)
}

impl Tour {
    pub fn new(networked: bool) -> Self {
        let last = if networked {
            "Try to cheat: F1 force, F2 forged signature, F3 replay, F4 lying server"
        } else {
            "Save the session with F5, then replay it: link-start --replay session.motorlog"
        };
        let texts = [
            "Walk around: WASD to move, Shift to sprint, mouse to look",
            "Shove a crate: face it and hold the left mouse button",
            "Walk through the open doorway into the next room",
            "Walk into the wooden wall (it holds), back up, then sprint into it",
            "Knock over the crate tower in the heart (the widest room)",
            "Peek through the window in the far stone wall into the sealed tip",
            if networked {
                "Find the other player: you only see them once light can reach you"
            } else {
                "Find the battering ram in the base and shove it into a wall"
            },
            last,
        ];
        Tour {
            steps: texts
                .into_iter()
                .map(|text| Step { text, done: false })
                .collect(),
            networked,
            start_eye: None,
            start_cell: None,
            start_open: None,
            first_seen: BTreeMap::new(),
        }
    }

    pub fn observe(&mut self, p: &Perception, notices: &VecDeque<String>) {
        let open: usize = p.walls.iter().map(|w| w.open_rects().count()).sum();
        let start_eye = *self.start_eye.get_or_insert(p.eye);
        let start_cell = *self.start_cell.get_or_insert(p.cell);
        let start_open = *self.start_open.get_or_insert(open);

        let mut shoved = false;
        let mut toppled = false;
        let mut ram_moved = false;
        for b in p
            .bodies
            .iter()
            .filter(|b| Some(b.id) != p.me && b.shape == Shape::Prop)
        {
            let first = *self.first_seen.entry(b.id).or_insert(b.pos);
            let moved = far(first, b.pos, 400);
            shoved |= moved && b.cell == p.cell;
            toppled |= first.y > Fixed::from_milli(1_200) && b.pos.y < Fixed::from_milli(800);
            ram_moved |= moved && b.half.x > Fixed::from_milli(1_000);
        }
        let other_player = p
            .bodies
            .iter()
            .any(|b| b.shape == Shape::Avatar && Some(b.id) != p.me);
        let last_done = if self.networked {
            notices
                .iter()
                .any(|n| n.starts_with("REJECTED") || n.starts_with("FRAUD PROOF"))
        } else {
            notices.iter().any(|n| n.starts_with("saved"))
        };

        let now = [
            far(start_eye, p.eye, 1_500),
            shoved,
            p.cell != start_cell,
            open > start_open,
            toppled,
            p.bodies.iter().any(|b| b.cell == TIP) && p.cell != TIP,
            if self.networked {
                other_player
            } else {
                ram_moved
            },
            last_done,
        ];
        for (step, hit) in self.steps.iter_mut().zip(now) {
            step.done |= hit;
        }
    }

    pub fn render(&self) -> String {
        let done = self.steps.iter().filter(|s| s.done).count();
        let mut out = format!("LEAF TOUR  {done}/{}\n", self.steps.len());
        for s in &self.steps {
            out += &format!("  [{}] {}\n", if s.done { 'x' } else { ' ' }, s.text);
        }
        if done == self.steps.len() {
            out += "  You have seen everything the kernel does today.\n";
        }
        out
    }
}
