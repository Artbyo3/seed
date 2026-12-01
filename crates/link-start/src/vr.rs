//! M5: the PC VR Nerve Terminal (Quest Link via SteamVR's OpenXR runtime).
//!
//! OpenXR comes from `bevy_mod_openxr` 0.3 / `bevy_mod_xr` 0.3, the releases that target Bevy
//! 0.16 (0.4 and later need Bevy 0.17+). On Windows its `openxr` dependency builds the OpenXR
//! loader from source, so the `vr` feature needs CMake and the MSVC C++ tools.
//!
//! Law 3 holds exactly as on the desktop: the headset shows only perceptions, and the only thing
//! it sends is a clamped `MotorIntent` through the same `Connection`. The tracking rig follows the
//! interpolated canonical avatar; the head and hands move freely at the headset's refresh rate
//! but never move the avatar.

use crate::link::Connection;
use crate::shell::{self, v, Terminal, WorldView};
use crate::vr_input::{self, SnapTurn, VrInput};
use crate::Options;
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::camera::RenderTarget;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy::time::Fixed as FixedClock;
use bevy_mod_openxr::action_binding::{OxrSendActionBindings, OxrSuggestActionBinding};
use bevy_mod_openxr::action_set_attaching::OxrAttachActionSet;
use bevy_mod_openxr::action_set_syncing::{OxrActionSetSyncSet, OxrSyncActionSet};
use bevy_mod_openxr::resources::OxrInstance;
use bevy_mod_openxr::session::OxrSession;
use bevy_mod_openxr::{add_xr_plugins, openxr_session_running};
use bevy_mod_xr::camera::XrCamera;
use bevy_mod_xr::session::{session_available, XrSessionCreated, XrTrackingRoot};
use bevy_mod_xr::spaces::XrSpaceLocationFlags;
use seed_fabric::Cheat;

const TOUCH: &str = "/interaction_profiles/oculus/touch_controller";
const SIMPLE: &str = "/interaction_profiles/khr/simple_controller";
/// The canonical eye sits this far below the top of the avatar's box (matches `perceive`).
const EYE_DROP: f32 = 0.15;
const CHEATS: [Cheat; 4] = [
    Cheat::OverLimitForce,
    Cheat::BadSignature,
    Cheat::ReplayFrame,
    Cheat::TamperFabric,
];

pub fn run(conn: Connection, opts: Options) {
    let terminal = Terminal::new(conn, opts);
    let mut app = App::new();
    app.add_plugins(add_xr_plugins(DefaultPlugins.set(shell::asset_plugin())));
    shell::add_world_view(&mut app, terminal);
    app.init_resource::<Rig>()
        .add_systems(Startup, create_actions.run_if(session_available))
        .add_systems(Startup, setup_vr)
        .add_systems(XrSessionCreated, (attach_actions, spawn_controller_spaces))
        .add_systems(OxrSendActionBindings, suggest_bindings)
        .add_systems(
            PreUpdate,
            sync_actions
                .before(OxrActionSetSyncSet)
                .run_if(openxr_session_running),
        )
        .add_systems(FixedUpdate, sample_and_tick)
        .add_systems(
            Update,
            (place_rig, place_hands, place_torch, update_wrist)
                .chain()
                .after(WorldView),
        )
        .run();
}

#[derive(Resource)]
struct Controls {
    set: openxr::ActionSet,
    walk: openxr::Action<openxr::Vector2f>,
    turn: openxr::Action<openxr::Vector2f>,
    sprint: openxr::Action<bool>,
    jump: openxr::Action<bool>,
    recenter: openxr::Action<bool>,
    cheat: openxr::Action<bool>,
    grip_left: openxr::Action<f32>,
    grip_right: openxr::Action<f32>,
    pose_left: openxr::Action<openxr::Posef>,
    pose_right: openxr::Action<openxr::Posef>,
}

/// Comfort state of the tracking rig. Cosmetic: none of it reaches the kernel.
#[derive(Resource, Default)]
struct Rig {
    /// Snap-turn yaw offset (radians).
    yaw: f32,
    /// The head's play-space position (x, z) that sits over the avatar. `None` recenters on the
    /// next frame.
    center: Option<Vec3>,
    snap: SnapTurn,
    next_cheat: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hand {
    Left,
    Right,
}

/// A controller's tracked pose (an OpenXR action space).
#[derive(Component)]
struct Controller(Hand);

/// A rendered hand: the physical one, or the ghost shown at the controller when matter stops it.
#[derive(Component)]
struct HandVisual {
    hand: Hand,
    ghost: bool,
}

#[derive(Component)]
struct Torch;

#[derive(Component)]
struct WristBoard;

#[derive(Component)]
struct WristText;

fn create_actions(instance: Res<OxrInstance>, mut commands: Commands) {
    let made = (|| -> openxr::Result<Controls> {
        let set = instance.create_action_set("seed", "The Seed", 0)?;
        Ok(Controls {
            walk: set.create_action("walk", "Walk", &[])?,
            turn: set.create_action("turn", "Snap turn", &[])?,
            sprint: set.create_action("sprint", "Sprint", &[])?,
            jump: set.create_action("jump", "Jump", &[])?,
            recenter: set.create_action("recenter", "Recenter", &[])?,
            cheat: set.create_action("cheat", "Try to cheat", &[])?,
            grip_left: set.create_action("grip_left", "Left grip", &[])?,
            grip_right: set.create_action("grip_right", "Right grip", &[])?,
            pose_left: set.create_action("pose_left", "Left hand", &[])?,
            pose_right: set.create_action("pose_right", "Right hand", &[])?,
            set,
        })
    })();
    match made {
        Ok(c) => commands.insert_resource(c),
        Err(e) => error!("could not create OpenXR actions: {e}"),
    }
}

fn suggest_bindings(
    controls: Option<Res<Controls>>,
    mut out: EventWriter<OxrSuggestActionBinding>,
) {
    let Some(c) = controls else { return };
    let mut bind = |action: openxr::sys::Action, profile: &'static str, path: &'static str| {
        out.write(OxrSuggestActionBinding {
            action,
            interaction_profile: profile.into(),
            bindings: vec![path.into()],
        });
    };
    bind(c.walk.as_raw(), TOUCH, "/user/hand/left/input/thumbstick");
    bind(
        c.sprint.as_raw(),
        TOUCH,
        "/user/hand/left/input/thumbstick/click",
    );
    bind(c.turn.as_raw(), TOUCH, "/user/hand/right/input/thumbstick");
    bind(c.jump.as_raw(), TOUCH, "/user/hand/right/input/a/click");
    bind(c.recenter.as_raw(), TOUCH, "/user/hand/left/input/x/click");
    bind(c.cheat.as_raw(), TOUCH, "/user/hand/left/input/y/click");
    bind(
        c.grip_left.as_raw(),
        TOUCH,
        "/user/hand/left/input/squeeze/value",
    );
    bind(
        c.grip_right.as_raw(),
        TOUCH,
        "/user/hand/right/input/squeeze/value",
    );
    bind(
        c.pose_left.as_raw(),
        TOUCH,
        "/user/hand/left/input/grip/pose",
    );
    bind(
        c.pose_right.as_raw(),
        TOUCH,
        "/user/hand/right/input/grip/pose",
    );
    // Fallback: hands and grabbing (select) on any controller the runtime maps to the simple profile.
    bind(
        c.grip_left.as_raw(),
        SIMPLE,
        "/user/hand/left/input/select/click",
    );
    bind(
        c.grip_right.as_raw(),
        SIMPLE,
        "/user/hand/right/input/select/click",
    );
    bind(
        c.recenter.as_raw(),
        SIMPLE,
        "/user/hand/left/input/menu/click",
    );
    bind(
        c.pose_left.as_raw(),
        SIMPLE,
        "/user/hand/left/input/grip/pose",
    );
    bind(
        c.pose_right.as_raw(),
        SIMPLE,
        "/user/hand/right/input/grip/pose",
    );
}

fn attach_actions(controls: Option<Res<Controls>>, mut attach: EventWriter<OxrAttachActionSet>) {
    if let Some(c) = controls {
        attach.write(OxrAttachActionSet(c.set.clone()));
    }
}

fn sync_actions(controls: Option<Res<Controls>>, mut sync: EventWriter<OxrSyncActionSet>) {
    if let Some(c) = controls {
        sync.write(OxrSyncActionSet(c.set.clone()));
    }
}

fn spawn_controller_spaces(
    controls: Option<Res<Controls>>,
    session: Res<OxrSession>,
    mut commands: Commands,
) {
    let Some(c) = controls else { return };
    for (hand, action) in [(Hand::Left, &c.pose_left), (Hand::Right, &c.pose_right)] {
        match session.create_action_space(action, openxr::Path::NULL, Isometry3d::IDENTITY) {
            Ok(space) => {
                commands.spawn((space, Controller(hand)));
            }
            Err(e) => error!("could not create the {hand:?} controller space: {e}"),
        }
    }
}

/// The avatar's interpolated center and half extents, from this terminal's perceptions.
fn my_body(term: &Terminal, alpha: f32) -> Option<(Vec3, Vec3)> {
    let find = |p: &seed_core::Perception| {
        p.bodies
            .iter()
            .find(|b| Some(b.id) == p.me)
            .map(|b| (v(b.pos), v(b.half)))
    };
    let (cur, half) = find(term.cur.as_ref()?)?;
    let prev = term.prev.as_ref().and_then(find).map_or(cur, |(p, _)| p);
    Some((prev.lerp(cur, alpha), half))
}

/// World pose of the head: the midpoint of the two eye cameras.
fn head_pose(cams: &Query<&GlobalTransform, With<XrCamera>>) -> Option<(Vec3, Quat)> {
    let poses: Vec<(Vec3, Quat)> = cams
        .iter()
        .map(|g| (g.translation(), g.rotation()))
        .collect();
    let (first, _) = poses.first()?;
    let center = poses.iter().fold(Vec3::ZERO, |a, (p, _)| a + *p) / poses.len() as f32;
    Some((if center.is_finite() { center } else { *first }, poses[0].1))
}

fn tracked(
    controllers: &Query<(&GlobalTransform, &XrSpaceLocationFlags, &Controller)>,
    hand: Hand,
) -> Option<(Vec3, Quat)> {
    controllers
        .iter()
        .find(|(_, flags, c)| c.0 == hand && flags.position_tracked)
        .map(|(g, _, _)| (g.translation(), g.rotation()))
}

/// 60 Hz: sample the controllers, turn them into one clamped `MotorIntent`, and tick the link.
#[allow(clippy::too_many_arguments)]
fn sample_and_tick(
    controls: Option<Res<Controls>>,
    session: Option<Res<OxrSession>>,
    cams: Query<&GlobalTransform, With<XrCamera>>,
    controllers: Query<(&GlobalTransform, &XrSpaceLocationFlags, &Controller)>,
    mut rig: ResMut<Rig>,
    mut term: ResMut<Terminal>,
) {
    let body = my_body(&term, 1.0).map(|(c, _)| c);
    let (Some(c), Some(session), Some(body)) = (controls, session, body) else {
        // No headset session yet (or no avatar yet): keep the link ticking with no effort.
        term.advance(seed_core::MotorIntent::default());
        return;
    };
    let s: &openxr::Session<openxr::AnyGraphics> = &session;
    let path = openxr::Path::NULL;
    let stick = |a: &openxr::Action<openxr::Vector2f>| {
        a.state(s, path).map_or(Vec2::ZERO, |st| {
            Vec2::new(st.current_state.x, st.current_state.y)
        })
    };
    let held = |a: &openxr::Action<bool>| a.state(s, path).is_ok_and(|st| st.current_state);
    let pressed = |a: &openxr::Action<bool>| {
        a.state(s, path)
            .is_ok_and(|st| st.current_state && st.changed_since_last_sync)
    };
    let value = |a: &openxr::Action<f32>| a.state(s, path).map_or(0.0, |st| st.current_state);

    let turn = rig.snap.update(stick(&c.turn).x);
    rig.yaw += turn;
    if pressed(&c.recenter) {
        rig.center = None;
    }
    if pressed(&c.cheat) {
        let cheat = CHEATS[rig.next_cheat % CHEATS.len()];
        rig.next_cheat += 1;
        term.conn.cheat(cheat);
    }

    let head_forward =
        head_pose(&cams).map_or(Quat::from_rotation_y(rig.yaw), |(_, r)| r) * Vec3::NEG_Z;
    let input = VrInput {
        move_stick: stick(&c.walk),
        move_click: held(&c.sprint),
        jump: held(&c.jump),
        left_hand: tracked(&controllers, Hand::Left).map(|(p, _)| p),
        right_hand: tracked(&controllers, Hand::Right).map(|(p, _)| p),
        left_grip: value(&c.grip_left),
        right_grip: value(&c.grip_right),
    };
    term.advance(vr_input::intent(&input, head_forward, body));
}

/// Display rate: put the tracking rig's floor under the interpolated canonical avatar, turned by
/// the snap-turn yaw. If the real head leans into solid matter, the rig shifts back so the view
/// stops short of the surface; the avatar itself never moves.
fn place_rig(
    clock: Res<Time<FixedClock>>,
    term: Res<Terminal>,
    mut rig: ResMut<Rig>,
    mut root: Query<&mut Transform, With<XrTrackingRoot>>,
    cams: Query<&Transform, (With<XrCamera>, Without<XrTrackingRoot>)>,
) {
    let (Some((body, half)), Ok(mut root)) =
        (my_body(&term, clock.overstep_fraction()), root.single_mut())
    else {
        return;
    };
    let local: Vec<Vec3> = cams.iter().map(|t| t.translation).collect();
    let head_local = if local.is_empty() {
        Vec3::new(0.0, 1.6, 0.0)
    } else {
        local.iter().sum::<Vec3>() / local.len() as f32
    };
    let center = *rig
        .center
        .get_or_insert(Vec3::new(head_local.x, 0.0, head_local.z));
    let rotation = Quat::from_rotation_y(rig.yaw);
    let feet = body - Vec3::Y * half.y;
    let mut translation = feet - rotation * center;

    if let Some(p) = &term.cur {
        let head = translation + rotation * head_local;
        let eye = body + Vec3::Y * (half.y - EYE_DROP);
        let (safe, blocked) = vr_input::stop_at_matter(eye, head, &vr_input::solid_boxes(p), 0.12);
        if blocked {
            translation += safe - head;
        }
    }
    root.translation = translation;
    root.rotation = rotation;
}

/// Physical hands: at the controller, held within arm's reach and stopped flat against solid
/// matter. A faint ghost marks where the real controller went when matter stopped the hand.
fn place_hands(
    clock: Res<Time<FixedClock>>,
    term: Res<Terminal>,
    controllers: Query<(&GlobalTransform, &XrSpaceLocationFlags, &Controller)>,
    mut visuals: Query<(&mut Transform, &mut Visibility, &HandVisual)>,
) {
    let body = my_body(&term, clock.overstep_fraction()).map(|(c, _)| c);
    let boxes = term
        .cur
        .as_ref()
        .map(vr_input::solid_boxes)
        .unwrap_or_default();
    for (mut t, mut vis, hv) in &mut visuals {
        let (Some(body), Some((pos, rot))) = (body, tracked(&controllers, hv.hand)) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let (hand, blocked) = vr_input::physical_hand(body, pos, &boxes);
        t.rotation = rot;
        if hv.ghost {
            t.translation = pos;
            *vis = if blocked {
                Visibility::Visible
            } else {
                Visibility::Hidden
            };
        } else {
            t.translation = hand;
            *vis = Visibility::Visible;
        }
    }
}

/// The player's torch rides at the head.
fn place_torch(
    cams: Query<&GlobalTransform, With<XrCamera>>,
    mut torch: Query<&mut Transform, With<Torch>>,
) {
    if let (Some((head, _)), Ok(mut t)) = (head_pose(&cams), torch.single_mut()) {
        t.translation = head + Vec3::Y * 0.25;
    }
}

/// The wrist board: cell, state root, alerts and tour progress, on a panel above the left hand.
fn update_wrist(
    term: Res<Terminal>,
    controllers: Query<(&GlobalTransform, &XrSpaceLocationFlags, &Controller)>,
    mut board: Query<(&mut Transform, &mut Visibility), With<WristBoard>>,
    mut text: Query<&mut Text, With<WristText>>,
) {
    if let Ok((mut t, mut vis)) = board.single_mut() {
        match tracked(&controllers, Hand::Left) {
            Some((pos, rot)) => {
                // Face up off the back of the hand, a little toward the wrist.
                *t = Transform::from_translation(pos + rot * Vec3::new(0.0, 0.05, 0.11))
                    .with_rotation(rot * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2));
                *vis = Visibility::Visible;
            }
            None => *vis = Visibility::Hidden,
        }
    }
    let (Ok(mut text), Some(p)) = (text.single_mut(), &term.cur) else {
        return;
    };
    let alerts: Vec<&str> = term
        .conn
        .notices
        .iter()
        .take(2)
        .map(String::as_str)
        .collect();
    let tour = term.tour.as_ref().map(|t| t.render()).unwrap_or_default();
    text.0 = format!(
        "THE SEED  {}   cell {}   root {}\n{}\n{}\nY: try to cheat   X: recenter   A: jump",
        term.conn.mode(),
        p.cell.0,
        term.conn.state_root().short(),
        alerts.join("\n"),
        tour
    );
}

fn setup_vr(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    commands.spawn((
        PointLight {
            color: Color::srgb(1.0, 0.75, 0.45),
            intensity: 250_000.0,
            range: 30.0,
            shadows_enabled: false,
            ..default()
        },
        Transform::default(),
        Torch,
    ));

    let hand_mesh = meshes.add(Cuboid::new(0.08, 0.05, 0.12));
    let solid = materials.add(StandardMaterial {
        base_color: Color::srgb(0.85, 0.62, 0.48),
        perceptual_roughness: 0.8,
        ..default()
    });
    let ghost = materials.add(StandardMaterial {
        base_color: Color::srgba(0.85, 0.62, 0.48, 0.22),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });
    for hand in [Hand::Left, Hand::Right] {
        for (is_ghost, material) in [(false, solid.clone()), (true, ghost.clone())] {
            commands.spawn((
                Mesh3d(hand_mesh.clone()),
                MeshMaterial3d(material),
                Transform::default(),
                Visibility::Hidden,
                HandVisual {
                    hand,
                    ghost: is_ghost,
                },
            ));
        }
    }

    // The wrist board is screen-space UI rendered into a texture shown on a small quad: Bevy's
    // UI cannot draw into the stereo XR views directly.
    let size = Extent3d {
        width: 768,
        height: 480,
        depth_or_array_layers: 1,
    };
    let mut image = Image::new_fill(
        size,
        TextureDimension::D2,
        &[0, 0, 0, 0],
        TextureFormat::Bgra8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
    let image = images.add(image);
    let ui_camera = commands
        .spawn((
            Camera2d,
            Camera {
                target: RenderTarget::Image(image.clone().into()),
                clear_color: ClearColorConfig::Custom(Color::srgba(0.03, 0.04, 0.06, 0.9)),
                order: -1,
                ..default()
            },
        ))
        .id();
    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                padding: UiRect::all(Val::Px(14.0)),
                ..default()
            },
            UiTargetCamera(ui_camera),
        ))
        .with_child((
            Text::new(""),
            TextFont {
                font_size: 17.0,
                ..default()
            },
            WristText,
        ));
    commands.spawn((
        Mesh3d(meshes.add(Rectangle::new(0.18, 0.1125))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color_texture: Some(image),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            double_sided: true,
            cull_mode: None,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        WristBoard,
    ));
}
