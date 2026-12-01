//! Bevy as a thin cosmetic shell: input becomes a `MotorIntent`, perceptions become meshes.
//!
//! No simulation state lives in the ECS. The kernel steps at 60 Hz in `FixedUpdate`; rendering
//! and head rotation run at the display rate, interpolating between the last two perceptions.
//!
//! The terminal core (`Terminal`, the palette, scene sync and interpolation in [`WorldView`]) is
//! shared with the VR terminal in `vr.rs`; this file adds the desktop window, mouse/keyboard and HUD.

use crate::link::Connection;
use crate::tour::Tour;
use crate::Options;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use bevy::scene::SceneInstanceReady;
use bevy::time::Fixed as FixedClock;
use bevy::window::{CursorGrabMode, PrimaryWindow};
use seed_core::{EntityId, Fixed as Fx, MotorIntent, PanelState, Perception, Shape};
use seed_fabric::Cheat;
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::TAU;

/// Cosmetic conversion. Floats exist only here, never on the way back into the kernel except
/// as the player's own (clamped) motor effort.
pub(crate) fn f(x: Fx) -> f32 {
    x.to_bits() as f32 / 4_294_967_296.0
}

pub(crate) fn v(p: seed_core::Vec3) -> Vec3 {
    Vec3::new(f(p.x), f(p.y), f(p.z))
}

pub(crate) fn fx(x: f32) -> Fx {
    Fx::from_bits((x as f64 * 4_294_967_296.0) as i64)
}

#[derive(Resource)]
pub(crate) struct Terminal {
    pub(crate) conn: Connection,
    pub(crate) opts: Options,
    pub(crate) prev: Option<Perception>,
    pub(crate) cur: Option<Perception>,
    fresh: bool,
    ticks: u64,
    done: bool,
    exit_in: u32,
    pub(crate) tour: Option<Tour>,
}

impl Terminal {
    pub(crate) fn new(conn: Connection, opts: Options) -> Self {
        let networked = matches!(conn.link, crate::link::Link::Remote(_));
        let tour = opts.tour.then(|| Tour::new(networked));
        Terminal {
            conn,
            opts,
            prev: None,
            cur: None,
            fresh: false,
            ticks: 0,
            done: false,
            exit_in: 45,
            tour,
        }
    }

    /// One 60 Hz tick: send `intent` and take in whatever perception came back.
    pub(crate) fn advance(&mut self, intent: MotorIntent) {
        if self.done {
            return;
        }
        if let Some(p) = self.conn.tick(intent) {
            if let Some(tour) = &mut self.tour {
                tour.observe(&p, &self.conn.notices);
            }
            self.prev = self.cur.take();
            self.cur = Some(p);
            self.fresh = true;
        }
        self.ticks += 1;
        if self.opts.autopilot.is_some_and(|n| self.ticks >= n) {
            self.done = true;
            let path = self.opts.record.clone();
            self.conn.save_log(&path);
        }
    }
}

#[derive(Resource, Default)]
struct Look {
    yaw: f32,
    pitch: f32,
}

#[derive(Resource)]
pub(crate) struct Palette {
    cube: Handle<Mesh>,
    mats: BTreeMap<(u16, u8), Handle<StandardMaterial>>,
    /// A character model drawn over other players' avatar bodies (`--skin`). Cosmetic only.
    skin: Option<Handle<Scene>>,
}

#[derive(Resource, Default)]
pub(crate) struct SceneSync {
    bodies: BTreeMap<EntityId, Entity>,
    geometry: Vec<Entity>,
    geometry_key: Option<(Vec<seed_core::StaticBox>, Vec<seed_core::Wall>)>,
}

#[derive(Component)]
struct Interp {
    prev: Vec3,
    cur: Vec3,
}

/// An avatar drawn with the `--skin` model. It turns to face the way it moves and walks with
/// its legs: a guess made from the body's velocity alone, drawn by this terminal only.
#[derive(Component, Default)]
struct Skinned {
    /// Horizontal speed the kernel last reported, in m/s.
    target_speed: f32,
    /// `target_speed` eased, so the gait never snaps.
    speed: f32,
    /// Where in the stride the legs are; one turn is two steps.
    phase: f32,
    /// Seconds alive, for breathing. Starts at a per-avatar offset so idlers do not sync.
    clock: f32,
    rig: Option<Rig>,
}

/// The bones the walk moves. Rigs roll their bones every which way, so each bone keeps the
/// model-space rotation of its parent at rest: a swing about the model's own axes is turned
/// into the bone's frame with it.
struct Rig {
    /// The scene root under the avatar, bobbed up and down with the stride.
    root: Entity,
    root_y: f32,
    bones: [Option<Bone>; JOINTS.len()],
}

struct Bone {
    entity: Entity,
    rest: Quat,
    parent: Quat,
}

/// Humanoid bone names as Unity and VRM rigs spell them. A model missing one just holds
/// that bone still.
const JOINTS: [&str; 11] = [
    "Hips",
    "Spine",
    "Chest",
    "UpperLeg_L",
    "UpperLeg_R",
    "LowerLeg_L",
    "LowerLeg_R",
    "UpperArm_L",
    "UpperArm_R",
    "LowerArm_L",
    "LowerArm_R",
];

#[derive(Component)]
struct Hud;

#[derive(Component)]
struct Eye;

const VARIANT_STATIC: u8 = 0;
const VARIANT_PROP: u8 = 1;
const VARIANT_DEBRIS: u8 = 2;
const VARIANT_AVATAR: u8 = 3;

/// The window: titled, and placed on one half of the screen when `--side` is given so two
/// players fit side by side.
fn window(opts: &Options) -> Window {
    let mut w = Window {
        title: opts.title.clone(),
        ..default()
    };
    if let Some(side) = opts.side.as_deref() {
        let x = if side == "right" { 960 } else { 0 };
        w.position = WindowPosition::At(IVec2::new(x, 40));
        w.resolution = bevy::window::WindowResolution::new(950.0, 760.0);
    }
    w
}

/// Systems that turn perceptions into meshes. Shared by the desktop and VR terminals.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct WorldView;

/// Asset loading for both terminals. Files outside the asset folder are refused unless loaded
/// on purpose with `load_override`, which only the `--skin` file is.
pub(crate) fn asset_plugin() -> AssetPlugin {
    AssetPlugin {
        unapproved_path_mode: bevy::asset::UnapprovedPathMode::Deny,
        ..default()
    }
}

/// Everything both terminals need: the 60 Hz clock, the terminal, lighting, the palette, and
/// perception-to-mesh sync with interpolation.
pub(crate) fn add_world_view(app: &mut App, terminal: Terminal) {
    app.insert_resource(Time::<FixedClock>::from_hz(60.0))
        .insert_resource(terminal)
        .init_resource::<SceneSync>()
        .insert_resource(AmbientLight {
            color: Color::srgb(1.0, 0.9, 0.75),
            brightness: 60.0,
            ..default()
        })
        .insert_resource(ClearColor(Color::srgb(0.03, 0.03, 0.05)))
        .add_systems(Startup, setup_world)
        .add_observer(find_rig)
        .add_systems(
            Update,
            (sync_scene, interpolate, walk).chain().in_set(WorldView),
        );
}

pub fn run(conn: Connection, opts: Options) {
    let terminal = Terminal::new(conn, opts);
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(window(&terminal.opts)),
                ..default()
            })
            .set(asset_plugin()),
    );
    add_world_view(&mut app, terminal);
    app.init_resource::<Look>()
        .add_systems(Startup, setup_desktop)
        .add_systems(FixedUpdate, tick_kernel)
        .add_systems(
            Update,
            (capture_cursor, mouse_look, debug_keys)
                .chain()
                .before(WorldView),
        )
        .add_systems(
            Update,
            (place_camera, update_hud, autopilot_finish)
                .chain()
                .after(WorldView),
        )
        .run();
}

fn setup_world(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    assets: Res<AssetServer>,
    term: Res<Terminal>,
) {
    let colors: [(f32, f32, f32); 5] = [
        (0.62, 0.62, 0.6),
        (0.42, 0.39, 0.35),
        (0.55, 0.36, 0.2),
        (0.3, 0.32, 0.36),
        (0.2, 0.5, 0.95),
    ];
    let mut mats = BTreeMap::new();
    for (id, (r, g, b)) in colors.into_iter().enumerate() {
        for variant in [VARIANT_STATIC, VARIANT_PROP, VARIANT_DEBRIS, VARIANT_AVATAR] {
            let shade = if variant == VARIANT_DEBRIS { 0.8 } else { 1.0 };
            let color = if variant == VARIANT_AVATAR {
                Color::srgb(0.2, 0.5, 0.95)
            } else {
                Color::srgb(r * shade, g * shade, b * shade)
            };
            mats.insert(
                (id as u16, variant),
                materials.add(StandardMaterial {
                    base_color: color,
                    perceptual_roughness: 0.92,
                    ..default()
                }),
            );
        }
    }
    // Bevy resolves relative paths against its own asset folder, so pin the file down first.
    let skin = term.opts.skin.as_ref().map(|path| {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        let path = path.to_string_lossy().replace('\\', "/");
        assets.load_override(GltfAssetLabel::Scene(0).from_asset(path))
    });
    commands.insert_resource(Palette {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        mats,
        skin,
    });
    commands.spawn((
        DirectionalLight {
            illuminance: 2_500.0,
            shadows_enabled: false,
            ..default()
        },
        Transform::from_xyz(2.0, 6.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

fn setup_desktop(mut commands: Commands) {
    // The player carries a torch: a warm point light at the eye.
    let lens = Projection::Perspective(PerspectiveProjection {
        fov: 75f32.to_radians(),
        near: 0.05,
        ..default()
    });
    commands
        .spawn((
            Camera3d::default(),
            lens,
            Transform::from_xyz(-3.0, 1.6, 0.0),
            Eye,
        ))
        .with_child((
            PointLight {
                color: Color::srgb(1.0, 0.75, 0.45),
                intensity: 250_000.0,
                range: 30.0,
                shadows_enabled: false,
                ..default()
            },
            Transform::from_xyz(0.25, 0.3, 0.0),
        ));
    commands.spawn((
        Text::new(""),
        TextFont {
            font_size: 15.0,
            ..default()
        },
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(10.0),
            left: Val::Px(12.0),
            ..default()
        },
        Hud,
    ));
}

fn look_dir(look: &Look) -> Vec3 {
    Quat::from_euler(EulerRot::YXZ, look.yaw, look.pitch, 0.0) * Vec3::NEG_Z
}

fn intent_from_input(
    keys: &ButtonInput<KeyCode>,
    buttons: &ButtonInput<MouseButton>,
    look: &Look,
) -> MotorIntent {
    let fwd = Vec3::new(-look.yaw.sin(), 0.0, -look.yaw.cos());
    let right = Vec3::new(look.yaw.cos(), 0.0, -look.yaw.sin());
    let axis = |pos: KeyCode, neg: KeyCode| {
        keys.pressed(pos) as i32 as f32 - keys.pressed(neg) as i32 as f32
    };
    let mut dir =
        fwd * axis(KeyCode::KeyW, KeyCode::KeyS) + right * axis(KeyCode::KeyD, KeyCode::KeyA);
    dir = dir.normalize_or_zero()
        * if keys.pressed(KeyCode::ShiftLeft) {
            1.0
        } else {
            0.5
        };

    let reaching = buttons.pressed(MouseButton::Left) || buttons.pressed(MouseButton::Right);
    let hand = if reaching {
        Vec3::new(0.0, 0.6, 0.0) + look_dir(look) * 0.85
    } else {
        Vec3::ZERO
    };
    MotorIntent {
        locomotion_dir: seed_core::Vec2::new(fx(dir.x), fx(dir.z)),
        jump_effort: if keys.pressed(KeyCode::Space) {
            Fx::ONE
        } else {
            Fx::ZERO
        },
        right_hand_target: seed_core::Vec3::new(fx(hand.x), fx(hand.y), fx(hand.z)),
        right_grip_effort: if buttons.pressed(MouseButton::Right) {
            Fx::ONE
        } else {
            Fx::ZERO
        },
        ..default()
    }
}

/// +1 or -1: the x direction of the closest breakable wall this terminal can see.
fn toward_nearest_wall(p: &Perception) -> f32 {
    let nearest = p.walls.iter().min_by_key(|w| (w.plane_x() - p.eye.x).abs());
    match nearest {
        Some(w) if w.plane_x() < p.eye.x => -1.0,
        _ => 1.0,
    }
}

fn tick_kernel(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut look: ResMut<Look>,
    mut term: ResMut<Terminal>,
) {
    let toward_wall = term.cur.as_ref().map_or(1.0, toward_nearest_wall);
    let intent = match term.opts.autopilot {
        // Stand still for a second, then sprint straight at the wall (unless holding).
        Some(_) if term.ticks < 60 || term.opts.hold => MotorIntent::default(),
        Some(_) => MotorIntent {
            locomotion_dir: seed_core::Vec2::new(fx(toward_wall), Fx::ZERO),
            ..default()
        },
        None => intent_from_input(&keys, &buttons, &look),
    };
    let first = term.cur.is_none();
    term.advance(intent);
    if let (true, Some(p)) = (first, &term.cur) {
        // First perception: face the dividing wall. A sprinting autopilot looks off to the
        // side so the screenshot shows the room.
        let face = -toward_nearest_wall(p) * std::f32::consts::FRAC_PI_2;
        let side = if term.opts.autopilot.is_some() && !term.opts.hold {
            0.55
        } else {
            0.0
        };
        *look = Look {
            yaw: face + side,
            pitch: -0.15,
        };
    }
}

fn capture_cursor(
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    let Ok(mut w) = windows.single_mut() else {
        return;
    };
    if buttons.just_pressed(MouseButton::Left) {
        w.cursor_options.grab_mode = CursorGrabMode::Locked;
        w.cursor_options.visible = false;
    }
    if keys.just_pressed(KeyCode::Escape) {
        w.cursor_options.grab_mode = CursorGrabMode::None;
        w.cursor_options.visible = true;
    }
}

fn mouse_look(
    motion: Res<AccumulatedMouseMotion>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut look: ResMut<Look>,
) {
    let Ok(w) = windows.single() else { return };
    if w.cursor_options.grab_mode == CursorGrabMode::None {
        return;
    }
    look.yaw -= motion.delta.x * 0.0025;
    look.pitch = (look.pitch - motion.delta.y * 0.0025).clamp(-1.5, 1.5);
}

/// F1-F4: the "Try to Cheat" buttons. F5: save the motor log.
fn debug_keys(keys: Res<ButtonInput<KeyCode>>, mut term: ResMut<Terminal>) {
    for (key, cheat) in [
        (KeyCode::F1, Cheat::OverLimitForce),
        (KeyCode::F2, Cheat::BadSignature),
        (KeyCode::F3, Cheat::ReplayFrame),
        (KeyCode::F4, Cheat::TamperFabric),
    ] {
        if keys.just_pressed(key) {
            term.conn.cheat(cheat);
        }
    }
    if keys.just_pressed(KeyCode::F5) {
        let path = term.opts.record.clone();
        term.conn.save_log(&path);
    }
}

fn variant(shape: Shape) -> u8 {
    match shape {
        Shape::Prop => VARIANT_PROP,
        Shape::Debris => VARIANT_DEBRIS,
        Shape::Avatar => VARIANT_AVATAR,
    }
}

fn sync_scene(
    mut commands: Commands,
    mut term: ResMut<Terminal>,
    mut sync: ResMut<SceneSync>,
    palette: Res<Palette>,
    mut interps: Query<&mut Interp>,
    mut skinned: Query<(&mut Transform, &mut Skinned)>,
) {
    if !term.fresh {
        return;
    }
    term.fresh = false;
    let Some(p) = term.cur.as_ref() else { return };
    let cube = palette.cube.clone();
    let mat =
        |m: seed_core::MaterialId, variant: u8| palette.mats[&(u16::from(m), variant)].clone();

    let same_geometry = sync
        .geometry_key
        .as_ref()
        .is_some_and(|(s, w)| *s == p.statics && *w == p.walls);
    if !same_geometry {
        for e in sync.geometry.drain(..) {
            commands.entity(e).despawn();
        }
        // Panels are drawn 2 cm smaller than their canonical box so the breakable grid shows.
        let mut boxes: Vec<(seed_core::Aabb, seed_core::MaterialId, f32)> = p
            .statics
            .iter()
            .map(|s| (s.aabb, s.material, 0.0))
            .collect();
        for w in &p.walls {
            boxes.extend(
                (0..w.panels.len())
                    .filter(|&i| w.panels[i] == PanelState::Opaque)
                    .map(|i| (w.panel_aabb(i), w.material, 0.01)),
            );
        }
        for (aabb, m, inset) in boxes {
            let (min, max) = (
                v(aabb.min) + Vec3::splat(inset),
                v(aabb.max) - Vec3::splat(inset),
            );
            let e = commands
                .spawn((
                    Mesh3d(cube.clone()),
                    MeshMaterial3d(mat(m, VARIANT_STATIC)),
                    Transform::from_translation((min + max) / 2.0).with_scale(max - min),
                ))
                .id();
            sync.geometry.push(e);
        }
        sync.geometry_key = Some((p.statics.clone(), p.walls.clone()));
    }

    let mut present = BTreeSet::new();
    for b in p.bodies.iter().filter(|b| Some(b.id) != p.me) {
        present.insert(b.id);
        let pos = v(b.pos);
        match sync
            .bodies
            .get(&b.id)
            .and_then(|&e| interps.get_mut(e).ok())
        {
            Some(mut i) => {
                i.prev = i.cur;
                i.cur = pos;
                // A skinned avatar turns toward where it is moving. The model faces +Z.
                let e = sync.bodies[&b.id];
                let vel = v(b.vel);
                if let Ok((mut t, mut skin)) = skinned.get_mut(e) {
                    skin.target_speed = vel.xz().length();
                    if skin.target_speed > 0.3 {
                        let facing = Quat::from_rotation_y(vel.x.atan2(vel.z));
                        t.rotation = t.rotation.slerp(facing, 0.25);
                    }
                }
            }
            None if b.shape == Shape::Avatar && palette.skin.is_some() => {
                // The model stands on its feet at its origin; the body's position is its center.
                let model = palette.skin.clone().unwrap();
                let e = commands
                    .spawn((
                        Transform::from_translation(pos),
                        Visibility::default(),
                        Skinned {
                            clock: (b.id.0 % 97) as f32 * 0.37,
                            ..default()
                        },
                        Interp {
                            prev: pos,
                            cur: pos,
                        },
                    ))
                    .with_child((
                        SceneRoot(model),
                        Transform::from_xyz(0.0, -v(b.half).y, 0.0),
                    ))
                    .id();
                sync.bodies.insert(b.id, e);
            }
            None => {
                let e = commands
                    .spawn((
                        Mesh3d(cube.clone()),
                        MeshMaterial3d(mat(b.material, variant(b.shape))),
                        Transform::from_translation(pos).with_scale(v(b.half) * 2.0),
                        Interp {
                            prev: pos,
                            cur: pos,
                        },
                    ))
                    .id();
                sync.bodies.insert(b.id, e);
            }
        }
    }
    let gone: Vec<EntityId> = sync
        .bodies
        .keys()
        .filter(|id| !present.contains(id))
        .copied()
        .collect();
    for id in gone {
        if let Some(e) = sync.bodies.remove(&id) {
            commands.entity(e).despawn();
        }
    }
}

fn interpolate(clock: Res<Time<FixedClock>>, mut q: Query<(&Interp, &mut Transform)>) {
    let a = clock.overstep_fraction();
    for (i, mut t) in &mut q {
        t.translation = i.prev.lerp(i.cur, a);
    }
}

/// Once a skin's scene has spawned under an avatar, finds the bones the walk moves.
fn find_rig(
    ready: Trigger<SceneInstanceReady>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    names: Query<&Name>,
    transforms: Query<&Transform>,
    mut skins: Query<&mut Skinned>,
) {
    let root = ready.target();
    let Ok(avatar) = parents.get(root).map(ChildOf::parent) else {
        return;
    };
    let Ok(mut skin) = skins.get_mut(avatar) else {
        return;
    };
    let rest = |e: Entity| transforms.get(e).map_or(Quat::IDENTITY, |t| t.rotation);
    let mut bones = [const { None }; JOINTS.len()];
    for e in children.iter_descendants(root) {
        let Some(joint) = names
            .get(e)
            .ok()
            .and_then(|name| JOINTS.iter().position(|&j| j == name.as_str()))
        else {
            continue;
        };
        let mut parent = Quat::IDENTITY;
        let mut up = parents.get(e).map(ChildOf::parent).ok();
        while let Some(p) = up.filter(|&p| p != root) {
            parent = rest(p) * parent;
            up = parents.get(p).map(ChildOf::parent).ok();
        }
        bones[joint] = Some(Bone {
            entity: e,
            rest: rest(e),
            parent,
        });
    }
    skin.rig = Some(Rig {
        root,
        root_y: transforms.get(root).map_or(0.0, |t| t.translation.y),
        bones,
    });
}

/// Swings legs and arms with the stride, leans into a sprint, and breathes when standing.
/// Turns are about the model's axes: +X tips a hanging limb back and a rising one forward,
/// +Y turns the left side (+X) back.
fn walk(time: Res<Time>, mut skins: Query<&mut Skinned>, mut transforms: Query<&mut Transform>) {
    let dt = time.delta_secs().min(0.1);
    for mut skin in &mut skins {
        let skin = &mut *skin;
        skin.speed += (skin.target_speed - skin.speed) * (1.0 - (-8.0 * dt).exp());
        skin.clock += dt;
        // A stride (two steps) covers more ground the faster the legs go.
        let speed = skin.speed;
        skin.phase = (skin.phase + dt * TAU * speed / (1.1 + 0.2 * speed)) % TAU;
        let Some(rig) = &skin.rig else { continue };

        let walk = (speed / 3.0).min(1.0);
        let run = ((speed - 3.0) / 3.0).clamp(0.0, 1.0);
        let breath = (1.0 - walk) * (skin.clock * 1.6).sin();
        let (s, c) = skin.phase.sin_cos();
        let swing = walk * (0.45 + 0.25 * run);
        // Each knee bends while its foot swings forward, the other leg's half of the cycle.
        let knee = |forward: f32| walk * (0.15 + (0.9 + 0.5 * run) * forward.max(0.0));
        let elbow = -(0.12 + 0.35 * walk + 0.45 * run);
        let x = Quat::from_rotation_x;
        let pose: [Quat; JOINTS.len()] = [
            Quat::from_rotation_y(-0.1 * walk * s),
            x(0.05 * walk + 0.12 * run),
            Quat::from_rotation_y(0.12 * walk * s) * x(0.02 * breath),
            x(-swing * s),
            x(swing * s),
            x(knee(c)),
            x(knee(-c)),
            x(0.8 * swing * s + 0.03 * breath),
            x(-0.8 * swing * s + 0.03 * breath),
            x(elbow),
            x(elbow),
        ];
        for (bone, turn) in rig.bones.iter().zip(pose) {
            let Some(b) = bone else { continue };
            if let Ok(mut t) = transforms.get_mut(b.entity) {
                t.rotation = b.parent.inverse() * turn * b.parent * b.rest;
            }
        }
        if let Ok(mut t) = transforms.get_mut(rig.root) {
            t.translation.y = rig.root_y - (0.03 + 0.03 * run) * walk * s.abs();
        }
    }
}

fn place_camera(
    clock: Res<Time<FixedClock>>,
    term: Res<Terminal>,
    look: Res<Look>,
    mut cam: Query<&mut Transform, With<Eye>>,
) {
    let Ok(mut t) = cam.single_mut() else { return };
    if let Some(cur) = &term.cur {
        let cur_eye = v(cur.eye);
        let prev_eye = term.prev.as_ref().map(|p| v(p.eye)).unwrap_or(cur_eye);
        t.translation = prev_eye.lerp(cur_eye, clock.overstep_fraction());
    }
    t.rotation = Quat::from_euler(EulerRot::YXZ, look.yaw, look.pitch, 0.0);
}

fn update_hud(term: Res<Terminal>, mut hud: Query<&mut Text, With<Hud>>) {
    let Ok(mut text) = hud.single_mut() else {
        return;
    };
    let Some(p) = &term.cur else { return };
    let open: usize = p.walls.iter().map(|w| w.open_rects().count()).sum();
    let others = p.bodies.iter().filter(|b| b.cell != p.cell).count();
    let notices: Vec<&str> = term.conn.notices.iter().map(String::as_str).collect();
    text.0 = format!(
        "THE SEED  link-start ({})\n\
         tick {}   cell {}   state_root {}\n\
         bodies in view {}   from other cells {}   open portals {}   emissions {}\n\
         WASD walk  Shift sprint  Space jump  LMB shove  RMB grip  click: capture mouse  Esc: release\n\
         Try to Cheat: F1 over-limit force  F2 forged signature  F3 replay frame  F4 tamper Fabric  |  F5 save log\n\n{}",
        term.conn.mode(),
        p.tick,
        p.cell.0,
        term.conn.state_root().short(),
        p.bodies.len().saturating_sub(1),
        others,
        open,
        p.emissions.len(),
        notices.join("\n")
    );
    if let Some(tour) = &term.tour {
        text.0 = format!("{}\n{}", tour.render(), text.0);
    }
}

fn autopilot_finish(
    mut commands: Commands,
    mut term: ResMut<Terminal>,
    mut exit: EventWriter<AppExit>,
) {
    if !term.done || term.opts.autopilot.is_none() {
        return;
    }
    term.exit_in = term.exit_in.saturating_sub(1);
    if term.exit_in == 30 {
        if let Some(path) = term.opts.screenshot.clone() {
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(path));
        }
    }
    if term.exit_in == 0 {
        exit.write(AppExit::Success);
    }
}
