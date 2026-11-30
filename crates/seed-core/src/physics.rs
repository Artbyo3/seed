//! laws/0 rigid-body step: gravity, integration, contact resolution, sleep.
//!
//! Contacts are resolved along the axis of least penetration and are perfectly inelastic along
//! that axis, which conserves momentum. Every loop runs in `EntityId` order.

use crate::laws::{self, MaterialId};
use crate::world::{Body, StaticBox};
use crate::{Aabb, Axis, EntityId, Fixed, Vec3, WallId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColliderSource {
    Static,
    Panel { wall: WallId, panel: usize },
}

#[derive(Clone, Copy, Debug)]
pub struct Collider {
    pub aabb: Aabb,
    pub material: MaterialId,
    pub source: ColliderSource,
}

impl From<&StaticBox> for Collider {
    fn from(s: &StaticBox) -> Self {
        Collider {
            aabb: s.aabb,
            material: s.material,
            source: ColliderSource::Static,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Other {
    Collider(ColliderSource),
    Body(EntityId),
}

/// One contact that changed a body's velocity this tick.
#[derive(Clone, Copy, Debug)]
pub struct Impact {
    pub body: EntityId,
    pub other: Other,
    /// Momentum transferred (N·s).
    pub impulse: Fixed,
    /// Speed the body lost along the contact normal (m/s).
    pub dv: Fixed,
    /// Body velocity just before the contact.
    pub vel_before: Vec3,
    /// Contact point on the body's surface.
    pub point: Vec3,
}

fn min_axis(ov: Vec3) -> Axis {
    let mut best = Axis::X;
    for a in [Axis::Y, Axis::Z] {
        if ov.get(a) < ov.get(best) {
            best = a;
        }
    }
    best
}

fn overlapping(ov: Vec3) -> bool {
    ov.x.is_positive() && ov.y.is_positive() && ov.z.is_positive()
}

fn sign_of(b: bool) -> Fixed {
    if b {
        Fixed::ONE
    } else {
        -Fixed::ONE
    }
}

fn contact_point(body: &Body, axis: Axis, normal_sign: Fixed) -> Vec3 {
    let mut p = body.pos;
    p.set(axis, body.pos.get(axis) - body.half.get(axis) * normal_sign);
    p
}

fn friction_keep(a: MaterialId, b: MaterialId) -> Fixed {
    let bps = (a.props().friction_bps + b.props().friction_bps) / 2;
    Fixed::from_ratio(10_000 - bps, 10_000)
}

/// Push `b` out of static matter. `start` is where the body was at the start of the tick: the
/// body leaves along an axis it was separated on and back toward the side it came from, so
/// a fast body cannot be pushed out the far side of a wall.
fn resolve_static(
    b: &mut Body,
    start: Vec3,
    c: &Collider,
    first_pass: bool,
    impacts: &mut Vec<Impact>,
) {
    let ov = b.aabb().overlap(&c.aabb);
    if !overlapping(ov) {
        return;
    }
    let was = Aabb::from_center_half(start, b.half).overlap(&c.aabb);
    let separated: Vec<Axis> = Axis::ALL
        .into_iter()
        .filter(|&a| !was.get(a).is_positive())
        .collect();
    let (axis, side_ref) = match separated.into_iter().min_by_key(|&a| ov.get(a)) {
        Some(a) => (a, start),
        None => (min_axis(ov), b.pos),
    };
    let n = sign_of(side_ref.get(axis) >= c.aabb.center().get(axis));
    let exit = if n.is_positive() {
        c.aabb.max.get(axis) - b.aabb().min.get(axis)
    } else {
        b.aabb().max.get(axis) - c.aabb.min.get(axis)
    };
    b.pos.set(axis, b.pos.get(axis) + exit * n);
    let vn = b.vel.get(axis) * n;
    if vn.is_negative() {
        let vel_before = b.vel;
        b.vel.set(axis, Fixed::ZERO);
        impacts.push(Impact {
            body: b.id,
            other: Other::Collider(c.source),
            impulse: b.mass_kg() * -vn,
            dv: -vn,
            vel_before,
            point: contact_point(b, axis, n),
        });
    }
    if axis == Axis::Y && n.is_positive() {
        b.supported = true;
        // Avatars brake with their legs (motor law) instead of sliding friction.
        if first_pass && !b.is_avatar() {
            let keep = friction_keep(b.material, c.material);
            b.vel.x = b.vel.x * keep;
            b.vel.z = b.vel.z * keep;
        }
    }
}

fn resolve_pair(a: &mut Body, b: &mut Body, impacts: &mut Vec<Impact>) {
    if a.sleeping && b.sleeping {
        return;
    }
    let ov = a.aabb().overlap(&b.aabb());
    if !overlapping(ov) {
        return;
    }
    let axis = min_axis(ov);
    let n = sign_of(b.pos.get(axis) >= a.pos.get(axis)); // normal from a to b
    let (va, vb) = (a.vel.get(axis), b.vel.get(axis));
    let approach = (va - vb) * n;
    if approach > laws::WAKE_SPEED {
        a.wake();
        b.wake();
    }
    // A sleeping body is immovable until something hits it hard enough to wake it.
    let (ma, mb) = (a.mass_kg(), b.mass_kg());
    let (wa, wb) = match (a.sleeping, b.sleeping) {
        (true, _) => (Fixed::ZERO, Fixed::ONE),
        (_, true) => (Fixed::ONE, Fixed::ZERO),
        _ => (mb / (ma + mb), ma / (ma + mb)),
    };
    let depth = ov.get(axis);
    a.pos.set(axis, a.pos.get(axis) - depth * wa * n);
    b.pos.set(axis, b.pos.get(axis) + depth * wb * n);

    if approach.is_positive() {
        let common = if a.sleeping || b.sleeping {
            Fixed::ZERO
        } else {
            (va * ma + vb * mb) / (ma + mb)
        };
        let (before_a, before_b) = (a.vel, b.vel);
        a.vel.set(axis, common);
        b.vel.set(axis, common);
        let (dva, dvb) = ((common - va).abs(), (common - vb).abs());
        impacts.push(Impact {
            body: a.id,
            other: Other::Body(b.id),
            impulse: ma * dva,
            dv: dva,
            vel_before: before_a,
            point: contact_point(a, axis, -n),
        });
        impacts.push(Impact {
            body: b.id,
            other: Other::Body(a.id),
            impulse: mb * dvb,
            dv: dvb,
            vel_before: before_b,
            point: contact_point(b, axis, n),
        });
    }
    if axis == Axis::Y {
        if n.is_positive() {
            b.supported = true;
        } else {
            a.supported = true;
        }
    }
}

fn pair_mut(v: &mut [Body], i: usize, j: usize) -> (&mut Body, &mut Body) {
    if i < j {
        let (l, r) = v.split_at_mut(j);
        (&mut l[i], &mut r[0])
    } else {
        let (l, r) = v.split_at_mut(i);
        (&mut r[0], &mut l[j])
    }
}

/// A sleeping body wakes when nothing is under it any more (1 mm probe).
fn wake_unsupported(bodies: &mut [Body], colliders: &[Collider]) {
    let probe = Vec3::new(Fixed::ZERO, Fixed::from_milli(1), Fixed::ZERO);
    for i in 0..bodies.len() {
        if !bodies[i].sleeping {
            continue;
        }
        let mut below = bodies[i].aabb();
        below.min -= probe;
        below.max -= probe;
        let on_collider = colliders
            .iter()
            .any(|c| overlapping(below.overlap(&c.aabb)));
        let on_body = || {
            bodies.iter().enumerate().any(|(j, o)| {
                j != i && o.pos.y < bodies[i].pos.y && overlapping(below.overlap(&o.aabb()))
            })
        };
        if !on_collider && !on_body() {
            bodies[i].wake();
        }
    }
}

/// Advance `bodies` (sorted by id) one tick against fixed `colliders`. Returns every impact.
pub fn step_bodies(bodies: &mut [Body], colliders: &[Collider]) -> Vec<Impact> {
    wake_unsupported(bodies, colliders);

    let start: Vec<Vec3> = bodies.iter().map(|b| b.pos).collect();
    let gravity_dv = laws::GRAVITY * laws::DT;
    for b in bodies.iter_mut().filter(|b| !b.sleeping) {
        b.vel.y -= gravity_dv;
        b.vel = b.vel.clamp_each(laws::MAX_SPEED);
        b.pos += b.vel.scale(laws::DT);
        b.supported = false;
    }

    let mut impacts = Vec::new();
    let mut order: Vec<usize> = (0..bodies.len()).collect();
    for pass in 0..laws::SOLVER_ITERATIONS {
        for (b, &s) in bodies.iter_mut().zip(&start).filter(|(b, _)| !b.sleeping) {
            for c in colliders {
                resolve_static(b, s, c, pass == 0, &mut impacts);
            }
        }
        // Sweep and prune along x.
        order.sort_by_key(|&i| (bodies[i].aabb().min.x, bodies[i].id));
        for oi in 0..order.len() {
            let i = order[oi];
            for &j in &order[oi + 1..] {
                if bodies[j].aabb().min.x > bodies[i].aabb().max.x {
                    break;
                }
                let (a, b) = pair_mut(bodies, i, j);
                if a.id < b.id {
                    resolve_pair(a, b, &mut impacts);
                } else {
                    resolve_pair(b, a, &mut impacts);
                }
            }
        }
    }

    for (b, start) in bodies.iter_mut().zip(start) {
        if b.sleeping || b.is_avatar() {
            continue;
        }
        if b.supported && (b.pos - start).length_sq() < laws::SLEEP_DISPLACEMENT_SQ {
            b.rest_ticks += 1;
            if b.rest_ticks >= laws::SLEEP_TICKS {
                b.sleeping = true;
                b.vel = Vec3::ZERO;
            }
        } else {
            b.rest_ticks = 0;
        }
    }
    impacts
}
