//! Geometry in the game: `<shot>.json` beside every `screenshot` (`crate::geometry::dump`,
//! written on a thread), `debug_pick` from the last shot's camera, and the `debug_geometry`
//! mode.

use crate::commands::Host as _;
use crate::geometry::light::{self, LightProbe};
use crate::geometry::movement::{Ink, Mover, Scene};
use crate::geometry::{Camera, Details, Survey, dump, pick};
use glam::{Vec2, Vec3};
use hl2_bevy::extensions::{Context, Shot, WorldView};
use hl2_bevy::gameplay::Gameplay;
use hl2_bevy::ui_host::Console;
use hl2_map_edit::geometry::Aabb;
use hl2_simulation::physics::{Physics, hitboxes::NpcBoxes};
use std::path::PathBuf;
use std::time::Instant;

/// The mode that shows what NPCs move by.
const MOVEMENT: u8 = 3;
/// `debug_light 1` asks again this long after the last time, in seconds, if the view has changed,
/// and if not, as a map edit may have: each asking goes through all brushes of the map.
const LIGHT_AGAIN: [f32; 2] = [0.25, 2.];
/// What ended an NPC's move is shown this long, in seconds: a blocked walk tries again within it.
const STOP_SHOWN: f64 = 2.;

#[derive(Default)]
pub struct Geometry {
    /// The camera of the last screenshot, for `debug_pick`.
    last: Option<(PathBuf, Camera)>,
    /// `debug_geometry`: 0 off, 1 what is under the crosshair, 2 also the rest of the screen,
    /// 3 instead what NPCs move by.
    mode: u8,
    survey: Survey,
    /// What `debug_light` found, drawn until `debug_light 0` or a map change.
    light_probe: Option<LightProbe>,
    /// When `debug_light 1` last asked, and from which eye along which way; none for a probe made once.
    light_asked: Option<(Instant, [Vec3; 2])>,
}

impl Geometry {
    /// Writes the dump beside a shot the `screenshot` command is taking.
    pub fn screenshot(&mut self, context: &mut Context<'_>, shot: &Shot<'_>) {
        let (Some(game), Some(view)) = (context.gameplay.as_deref(), shot.camera) else {
            return;
        };
        let camera = camera(view, shot.size);
        let mut value = dump(&game.world, &camera, context.simulation.feet());
        value.image = shot
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        let path = shot.path.with_extension("json");
        self.last = Some((shot.path.to_path_buf(), camera));
        let write = move || {
            let text = value.to_text();
            let done = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, text));
            if let Err(error) = done {
                bevy::log::warn!("screenshot geometry {}: {error}", path.display());
            }
        };
        if let Err(error) = std::thread::Builder::new()
            .name("hl2-shot-geometry".into())
            .spawn(write)
        {
            bevy::log::warn!("screenshot geometry thread: {error}");
        }
    }

    /// `debug_pick <x> <y>`: the brush a pixel of the last shot shows.
    pub fn pick(&self, game: Option<&Gameplay>, ui: &mut Console, [x, y]: [f32; 2]) {
        let Some((path, camera)) = &self.last else {
            ui.source.log("debug_pick: take a screenshot first");
            return;
        };
        let Some(game) = game else {
            ui.source.log("debug_pick: no gameplay map");
            return;
        };
        let [w, h] = camera.size.map(|v| v as f32);
        if x >= w || y >= h {
            ui.source
                .log(format!("debug_pick: the last shot is {w} x {h}"));
            return;
        }
        ui.source.log(format!(
            "debug_pick {x} {y} on {}:",
            path.file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        ));
        for line in pick(&game.world, camera, Vec2::new(x, y)) {
            ui.source.log(line);
        }
    }

    /// `debug_geometry`: outlines over the frame, from its world camera. Returns what is under
    /// the crosshair, for the panel (`OverlayPainter::draw_details`).
    pub fn draw(
        &mut self,
        (game, physics): (&Gameplay, &Physics),
        ui: &hl2_ui::console::Console,
        view: Option<WorldView>,
        [width, height]: [f32; 2],
    ) -> Option<Details> {
        // The console's word: `mat_fullbright` typed by hand ends the following too.
        let follows = ui.debug_light() == 1;
        if !follows && self.light_asked.is_some() {
            self.clear_light_probe();
        }
        let lights = follows || self.light_probe.is_some();
        let view = view.filter(|_| self.mode > 0 || lights)?;
        let camera = camera(view, [width as u32, height as u32]);
        let painter = crate::painter(ui);
        if follows {
            self.follow_light(game, &camera);
        }
        if let Some(probe) = &self.light_probe {
            let (lines, labels) = light::project(probe, &camera);
            painter.draw_light_probe(&lines, &labels);
        }
        let lit = (self.light_probe.as_ref()).filter(|_| follows);
        let lit = lit.map(LightProbe::details);
        if self.mode == 0 {
            return lit;
        }
        let pose = |id: usize| pose(game, id);
        let boxes = physics.npc_boxes();
        let movers = match self.mode {
            MOVEMENT => movers(game, physics, &boxes),
            _ => Vec::new(),
        };
        self.survey.set_npcs(boxes);
        let (outlines, details) = self.survey.look(&game.world, &camera, &pose, self.mode);
        // First, so that a brush under the crosshair keeps the colour of an NPC's contact.
        painter.draw_outlines(&outlines);
        if self.mode == MOVEMENT {
            let scene = Scene {
                world: &game.world,
                network: game.npcs.network(),
                link_state: &|link| game.npcs.link_state(link),
                movers: &movers,
                pose: &|id| solid_pose(game, id),
                clear: &|from, to| !physics.sight_blocked(from, to, &[]),
            };
            let (lines, labels) = self.survey.movement(&scene, &camera);
            painter.draw_movement(lines, labels);
        }
        match (details, lit) {
            (Some(mut seen), Some(lit)) => {
                seen.lines.extend(lit.lines);
                Some(seen)
            }
            (seen, lit) => seen.or(lit),
        }
    }

    /// `debug_geometry <mode>`.
    pub fn set_mode(&mut self, mode: u8) {
        self.mode = mode;
    }

    /// `debug_light 1`: asks anew a few times a second at most.
    fn follow_light(&mut self, game: &Gameplay, camera: &Camera) {
        let view = [camera.origin, camera.forward];
        let due = self.light_asked.is_none_or(|(when, from)| {
            when.elapsed().as_secs_f32() >= LIGHT_AGAIN[usize::from(from == view)]
        });
        if due {
            self.light_asked = Some((Instant::now(), view));
            self.light_probe = light::probe(&game.world, &|id| alive(game, id), view[0], view[1]);
        }
    }

    /// `debug_light`: probes sky leaks, direct lights and upwind shadow casters once.
    pub fn probe_light(
        &mut self,
        game: Option<&Gameplay>,
        sim: &hl2_bevy::simulation::Simulation,
        ui: &mut Console,
    ) {
        let Some(game) = game else {
            ui.source.log("debug_light: no gameplay map");
            return;
        };
        let eye = glam::Vec3::from_array(sim.view_origin().to_array());
        let (yaw, pitch) = sim.view_angles();
        let forward = glam::Vec3::new(
            pitch.cos() * yaw.cos(),
            pitch.cos() * yaw.sin(),
            pitch.sin(),
        );
        match light::probe(&game.world, &|id| alive(game, id), eye, forward) {
            Some(probe) => {
                for line in &probe.lines {
                    ui.source.log(line.clone());
                }
                self.light_probe = Some(probe);
            }
            None => ui.source.log("debug_light: no solid brush under crosshair"),
        }
    }

    pub fn clear_light_probe(&mut self) {
        self.light_probe = None;
        self.light_asked = None;
    }
}

/// The NPCs with a collider, as they move, with what each is in contact with.
fn movers(game: &Gameplay, physics: &Physics, boxes: &[NpcBoxes]) -> Vec<Mover> {
    let mover = |npc: &NpcBoxes| {
        let id = npc.entity;
        // One that walks is traced with its own hull; the others move the box physics has.
        let walks = (game.npcs.actor_hull(id)).zip(game.scene.states.get(id));
        let bounds = walks.map_or((npc.mins, npc.maxs), |(hull, state)| {
            (state.origin + hull.mins, state.origin + hull.maxs)
        });
        let stop = physics.npc_stop(id, physics.time - STOP_SHOWN);
        let footing = walks.and_then(|(hull, s)| physics.npc_footing(id, s.origin, hull));
        let mut contacts: Vec<_> = stop.map(|s| (Ink::Stopped, s.solid)).into_iter().collect();
        contacts.extend(physics.npc_touching(id).map(|solid| (Ink::Touching, solid)));
        contacts.extend(footing.map(|solid| (Ink::Footing, solid)));
        Mover {
            bounds: Aabb {
                min: bounds.0,
                max: bounds.1,
            },
            contacts,
        }
    };
    boxes.iter().map(mover).collect()
}

/// Where an entity is, for the light probe; `None` once it is gone.
pub(super) fn alive(game: &Gameplay, id: usize) -> Option<glam::Vec3> {
    let state = game.scene.states.get(id).filter(|s| !s.killed)?;
    Some(state.origin)
}

/// Where an entity stands in the way, drawn or not.
fn solid_pose(game: &Gameplay, id: usize) -> Option<(glam::Vec3, glam::Quat)> {
    let state = game.scene.states.get(id).filter(|s| !s.killed)?;
    Some((state.origin, state.rotation))
}

/// Where an entity is seen; `None` while it is hidden, gone or worn by another.
pub(super) fn pose(game: &Gameplay, id: usize) -> Option<(glam::Vec3, glam::Quat)> {
    let state = game.scene.states.get(id).filter(|s| s.is_visible())?;
    let worn = (state.parent.as_ref()).is_some_and(|p| p.attachment.is_some());
    (!worn).then_some((state.origin, state.rotation))
}

pub(super) fn camera(view: WorldView, size: [u32; 2]) -> Camera {
    Camera {
        origin: view.origin,
        forward: view.forward,
        right: view.right,
        up: view.up,
        vertical_fov: view.vertical_fov,
        size,
    }
}
