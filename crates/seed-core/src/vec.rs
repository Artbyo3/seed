//! Fixed-point vectors and axis-aligned boxes.

use crate::Fixed;
use core::ops::{Add, AddAssign, Neg, Sub, SubAssign};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: Fixed,
    pub y: Fixed,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    };

    pub const fn new(x: Fixed, y: Fixed) -> Self {
        Vec2 { x, y }
    }

    pub fn length(self) -> Fixed {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    /// Scale down to length <= 1. Shorter vectors pass through unchanged.
    pub fn clamp_unit(self) -> Vec2 {
        let len = self.length();
        if len <= Fixed::ONE {
            return self;
        }
        Vec2::new(self.x / len, self.y / len)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        z: Fixed::ZERO,
    };

    pub const fn new(x: Fixed, y: Fixed, z: Fixed) -> Self {
        Vec3 { x, y, z }
    }

    pub const fn from_mm(x: i64, y: i64, z: i64) -> Self {
        Vec3::new(
            Fixed::from_milli(x),
            Fixed::from_milli(y),
            Fixed::from_milli(z),
        )
    }

    pub fn get(self, a: Axis) -> Fixed {
        match a {
            Axis::X => self.x,
            Axis::Y => self.y,
            Axis::Z => self.z,
        }
    }

    pub fn set(&mut self, a: Axis, v: Fixed) {
        match a {
            Axis::X => self.x = v,
            Axis::Y => self.y = v,
            Axis::Z => self.z = v,
        }
    }

    pub fn scale(self, s: Fixed) -> Vec3 {
        Vec3::new(self.x * s, self.y * s, self.z * s)
    }

    pub fn dot(self, o: Vec3) -> Fixed {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    pub fn length_sq(self) -> Fixed {
        self.dot(self)
    }

    pub fn length(self) -> Fixed {
        self.length_sq().sqrt()
    }

    /// Clamp each component into `[-limit, limit]`.
    pub fn clamp_each(self, limit: Fixed) -> Vec3 {
        Vec3::new(
            self.x.clamp(-limit, limit),
            self.y.clamp(-limit, limit),
            self.z.clamp(-limit, limit),
        )
    }

    /// Scale down to length <= `max`.
    pub fn clamp_length(self, max: Fixed) -> Vec3 {
        let len = self.length();
        if len <= max || len == Fixed::ZERO {
            return self;
        }
        self.scale(max / len)
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        Vec3::new(-self.x, -self.y, -self.z)
    }
}

impl AddAssign for Vec3 {
    fn add_assign(&mut self, o: Vec3) {
        *self = *self + o;
    }
}

impl SubAssign for Vec3 {
    fn sub_assign(&mut self, o: Vec3) {
        *self = *self - o;
    }
}

/// Axis-aligned box given by min/max corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn from_center_half(c: Vec3, h: Vec3) -> Aabb {
        Aabb {
            min: c - h,
            max: c + h,
        }
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max).scale(Fixed::HALF)
    }

    /// Penetration depth per axis. All three positive means the boxes overlap.
    pub fn overlap(&self, o: &Aabb) -> Vec3 {
        Vec3::new(
            self.max.x.min(o.max.x) - self.min.x.max(o.min.x),
            self.max.y.min(o.max.y) - self.min.y.max(o.min.y),
            self.max.z.min(o.max.z) - self.min.z.max(o.min.z),
        )
    }

    pub fn contains(&self, p: Vec3) -> bool {
        Axis::ALL
            .iter()
            .all(|&a| p.get(a) >= self.min.get(a) && p.get(a) <= self.max.get(a))
    }
}
