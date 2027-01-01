//! `drone` in the game (`crate::drone`). The console's side answers at once; a system flies the
//! bodies, hands the renderer what pictures were asked for and prints them when they are
//! written. Without a drone neither runs.
use super::{geometry, map_dump, messages::Messages, prompt};
use crate::commands::{MapDumpQuery, NpcDumpQuery, Request};
use crate::drone::silhouette::{Contour, Silhouette};
use crate::drone::survey::{self, Kinds, Solid};
use crate::drone::{self, Command, Order, PREFIX, Pose, Roster};
use crate::geometry::Survey;
use bevy::prelude::{App, IntoScheduleConfigs, Real, Res, ResMut, Resource, Time, Update};
use glam::{Vec2, Vec3};
use hl2_bevy::canvas_renderer::Hud;
use hl2_bevy::extensions::{Context, Input, RuntimeExtension};
use hl2_bevy::loose_models::{LooseModel, LooseModels, Playing};
use hl2_bevy::point_view::PointViews;
use hl2_bevy::{gameplay::Gameplay, simulation::Simulation, ui_host::Console};
use hl2_simulation::view_control::View;
use serde_json::{Value, json};
use source_assets::captions::Captions;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

mod abilities;
mod beams;
mod fingerprint;
mod pictures;
mod sound_log;
mod voices;

const MODEL: &str = "models/combine_scanner.mdl";
/// Farther than this the body is a speck, and its outline shows also where nothing hides it.
const PLAIN_SIGHT: f32 = 1500.;
/// A body nearer than this to the eye on the screen is not drawn: the player walks through it
/// and would see nothing else.
const IN_THE_FACE: f32 = 48.;
/// How far above the body its name stands, in units.
const TAG_HEIGHT: f32 = 20.;

#[derive(Default)]
struct State {
    roster: Roster,
    survey: Survey,
    pictures: pictures::Pictures,
    abilities: abilities::Abilities,
    /// The last answer of each drone to a question, and whether it was said to be unchanged.
    answers: BTreeMap<(String, String), (u64, bool)>,
    /// The body's contour (full and tailless), once its model is read.
    silhouette: Option<Silhouette>,
    silhouette_core: Option<Silhouette>,
    contours: BTreeMap<String, Contour>,
    /// Live animated `"eyes"` attachment (front lens) pose in model space.
    eye_poses: BTreeMap<String, (Vec3, glam::Quat)>,
    /// Live animated `"light"` attachment (top lamp) pose in model space, for flashlight cone/glare.
    light_poses: BTreeMap<String, (Vec3, glam::Quat)>,
    /// Pinned `drone debug_light` ray probe, cleared with `drone debug_light clear` or map change.
    light_probe: Option<crate::geometry::light::LightProbe>,
    /// Frames the drones have been out of sight for a picture of the player's view.
    veil: u8,
    /// Seconds the drones have been there, for what moves on the screen.
    clock: f64,
    /// The bodies on show.
    shown: BTreeSet<String>,
}

/// The drones of this game, shared by the console's side and the systems.
#[derive(Resource, Clone, Default)]
pub(super) struct Hangar(Arc<Mutex<State>>);

impl Hangar {
    /// Whether the console waits for something a drone still has to tell.
    pub fn busy(&self) -> bool {
        self.state().abilities.busy()
    }
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Drones {
    hangar: Hangar,
    prompt: prompt::Control,
    captions: Option<Arc<Captions>>,
    /// The view last put before the player.
    view: Option<View>,
}

pub(super) fn install(app: &mut App, prompt: prompt::Control) {
    let hangar = Hangar::default();
    let Some(mut simulation) = app.world_mut().get_resource_mut::<Simulation>() else {
        return;
    };
    simulation.extensions.push(Box::new(Drones {
        hangar: hangar.clone(),
        prompt,
        captions: None,
        view: None,
    }));
    let busy = |hangar: Res<Hangar>| {
        let state = hangar.state();
        !state.roster.drones.is_empty()
            || !state.shown.is_empty()
            || state.pictures.busy()
            || state.abilities.listening()
    };
    sound_log::install(app);
    app.insert_resource(hangar)
        .add_systems(Update, fly.run_if(busy).after(prompt::drive));
}

/// The player's own eye and look, whatever camera is on the screen.
fn player(sim: &Simulation) -> Pose {
    let angles = [-sim.pitch.to_degrees(), sim.yaw.to_degrees()];
    Pose::new(sim.eye().to_array().into(), angles)
}

/// A drone's place beside the player: in the room with them, not behind a wall.
fn beside(sim: &Simulation, index: usize) -> Pose {
    const CLEARANCE: f32 = 20.;
    let player = player(sim);
    player.beside(index, &|along, length| {
        let wall = (sim.physics).impact_ray(player.origin, along, length + CLEARANCE);
        wall.map_or(length, |hit| {
            hit.position.distance(player.origin) - CLEARANCE
        })
    })
}

fn fly(
    hangar: Res<Hangar>,
    (prompt, messages): (Res<prompt::Control>, Option<Res<Messages>>),
    time: Res<Time<Real>>,
    sim: Res<Simulation>,
    mut models: ResMut<LooseModels>,
    mut views: ResMut<PointViews>,
    (mut console, mut senses): (ResMut<Console>, abilities::Senses),
) {
    let mut state = hangar.state();
    let state = &mut *state;
    if !prompt.active() {
        let speaking: BTreeSet<String> = state
            .roster
            .drones
            .iter()
            .filter(|d| state.abilities.speaking(&d.name))
            .map(|d| d.name.clone())
            .collect();
        state.remove(|d| d.temporary && !speaking.contains(&d.name));
    }
    state.clock += time.delta_secs_f64();
    state.veil = match messages.is_some_and(|m| m.waiting()) {
        true => (state.veil + 1).min(VEILED),
        false => 0,
    };
    let place = |index: usize| beside(&sim, index);
    if !sim.loading {
        state.roster.arrive(&place);
    }
    state.roster.fly(&place, time.delta_secs());
    let watched = state.roster.watched().map(|d| d.name.clone());
    let there = |name: &String| state.roster.drones.iter().any(|d| d.name == *name);
    state.shown.retain(|name| {
        let there = there(name);
        if !there {
            models.remove(&model_name(name));
        }
        there
    });
    let eye = Vec3::from_array(sim.view_origin().to_array());
    for drone in &state.roster.drones {
        let visible = state.veil == 0
            && watched.as_ref() != Some(&drone.name)
            && drone.body.pose.origin.distance(eye) >= IN_THE_FACE
            && !sim.background_level;
        let key = model_name(&drone.name);
        models.show(&key, loose_model(drone, visible, state.clock));
        if let Some(eye_pose) = models
            .attachment_pose(&key, "eyes")
            .or_else(|| models.bone_pose(&key, "Scanner.Eye"))
        {
            state.eye_poses.insert(drone.name.clone(), eye_pose);
        }
        if let Some(light_pose) = models.attachment_pose(&key, "light") {
            state.light_poses.insert(drone.name.clone(), light_pose);
        }
        if state.silhouette.is_none() {
            let triangles = models.triangles(&key);
            state.silhouette = triangles.map(|t| Silhouette::new(t));
        }
        if state.silhouette_core.is_none() {
            let tail = ["Scanner.Tail".to_owned()];
            let triangles = models.triangles_without(&key, &tail);
            state.silhouette_core = triangles.as_ref().map(|t| Silhouette::new(t));
        }
        state.shown.insert(drone.name.clone());
    }
    let told = state.use_abilities(&mut senses, (&sim, &console), &models);
    for line in state.pictures.step(&mut views).into_iter().chain(told) {
        console.source.log(line);
    }
}

fn loose_model(drone: &drone::Drone, visible: bool, clock: f64) -> LooseModel {
    let body = &drone.body;
    let playing = drone
        .sequence
        .as_ref()
        .map(|(sequence, seconds)| Playing {
            sequence: sequence.clone(),
            seconds: *seconds,
        })
        .or_else(|| {
            let seq = if drone.flashlight { "inspect1" } else { "idle" };
            Some(Playing {
                sequence: seq.to_owned(),
                seconds: clock as f32,
            })
        });
    LooseModel {
        model: MODEL.to_owned(),
        origin: body.pose.origin + body.bob(),
        rotation: body.pose.rotation(),
        tint: drone.color.unwrap_or_else(|| drone.theme.tint()),
        glow_tint: drone.glow_color,
        visible,
        playing,
        hidden_bones: if drone.tail {
            Vec::new()
        } else {
            vec!["Scanner.Tail".to_owned()]
        },
    }
}

/// A picture of the player's view is taken once no drone is in it: neither the bodies, which
/// `fly` hides, nor what was drawn on the canvas, which may be a frame older.
const VEILED: u8 = 2;

/// Whether the player's view shows no drone.
pub(super) fn out_of_view(hangar: Option<Res<Hangar>>) -> bool {
    hangar.is_none_or(|hangar| {
        let state = hangar.state();
        state.roster.drones.is_empty() || state.veil >= VEILED
    })
}

fn model_name(drone: &str) -> String {
    format!("{PREFIX} {drone}")
}

impl State {
    fn remove(&mut self, which: impl Fn(&drone::Drone) -> bool) -> Vec<String> {
        let gone = self.roster.remove(which);
        for name in &gone {
            self.pictures.forget(name);
            self.abilities.forget(name);
            self.contours.remove(name);
            self.eye_poses.remove(name);
            self.light_poses.remove(name);
            self.answers.retain(|(drone, _), _| drone != name);
        }
        gone
    }

    /// Carries a command out and returns the lines that answer it, none if they come later.
    fn command(
        &mut self,
        command: Command,
        (sim, game): (&Simulation, &Gameplay),
        temporary: bool,
    ) -> Result<Vec<String>, String> {
        let line = match command {
            Command::List => {
                let drones: Vec<Value> = self.roster.drones.iter().map(drone::place).collect();
                let watched = self.roster.watched().map(|d| &d.name);
                let told = json!({"drones": drones, "watched": watched});
                drone::told("list", told)
            }
            Command::Spawn { name, theme, at } => {
                let at = at.map(Vec3::from_array);
                (self.roster).spawn((&name, theme), at, &|i| beside(sim, i), temporary)?;
                self.told_in("spawn", &name, &game.world, false)
            }
            Command::Remove(name) => {
                self.roster.get(&name)?;
                removed(&self.remove(|d| d.name == name))
            }
            Command::RemoveAll => removed(&self.remove(|_| true)),
            Command::WatchOff => {
                self.roster.watch(None);
                format!("{PREFIX} watch off")
            }
            Command::DebugLightClear => {
                self.light_probe = None;
                format!("{PREFIX} debug_light cleared")
            }
            Command::Order(name, Order::Picture { quality, force }) if name == drone::PLAYER => {
                self.picture((&name, quality), (sim, game), player(sim), force)?
            }
            Command::Order(name, order) => self.order(name, order, (sim, game))?,
            Command::Ability(name, ability) => {
                return self.ability((name, ability), (sim, game), temporary);
            }
        };
        Ok(vec![line])
    }

    fn order(
        &mut self,
        name: String,
        order: Order,
        (sim, game): (&Simulation, &Gameplay),
    ) -> Result<String, String> {
        let drone = self.roster.get_mut(&name)?;
        if drone.follow {
            // The last frame's place would be behind the player.
            let index = self.roster.drones.iter().position(|d| d.name == name);
            let pose = beside(sim, index.unwrap_or_default());
            self.roster.get_mut(&name)?.pose = pose;
        }
        let drone = self.roster.get_mut(&name)?;
        let pose = drone.pose;
        let mut adjusted = false;
        match order {
            Order::Go { to, angles } => {
                let mut target: Vec3 = to.into();
                if drone.keep_clear
                    && let Some(clear) =
                        drone::clear_of_brushes(&game.world, target, drone::BODY_RADIUS)
                {
                    target = clear;
                    adjusted = true;
                }
                let angles = angles.unwrap_or([pose.pitch, pose.yaw]);
                (drone.pose, drone.follow) = (Pose::new(target, angles), false);
            }
            Order::Look(point) => {
                (drone.pose, drone.follow) = (pose.facing(point.into()), false);
            }
            Order::Turn(angles) => {
                (drone.pose, drone.follow) = (Pose::new(pose.origin, angles), false);
            }
            Order::Follow => drone.follow = true,
            Order::Stay => drone.follow = false,
            Order::Clear(on) => drone.keep_clear = on,
            Order::Keep(keep) => drone.temporary = !keep,
            Order::Tail(tail) => drone.tail = tail,
            Order::Eye(eye) => drone.eye = eye,
            Order::EyeSize(size) => drone.eye_size = size,
            Order::Color(color) => drone.color = color,
            Order::GlowColor(glow) => drone.glow_color = glow,
            Order::DebugLight => {
                let Some(probe) = crate::geometry::light::probe(
                    &game.world,
                    &|id| super::geometry::alive(game, id),
                    pose.origin,
                    pose.forward(),
                ) else {
                    return Ok(drone::told(
                        "debug_light",
                        json!({"name": name, "hit": false}),
                    ));
                };
                let told = json!({
                    "name": name,
                    "hit": true,
                    "point": probe.hit.to_array(),
                    "lines": probe.lines,
                });
                self.light_probe = Some(probe);
                return Ok(drone::told("debug_light", told));
            }
            Order::Pos => {}
            Order::Watch => {
                self.roster.watch(Some(&name));
                return Ok(format!("{PREFIX} watch {name}; drone watch off returns"));
            }
            Order::Map(radius) => {
                let point = pose.origin.to_array();
                let near = MapDumpQuery::Near { point, radius };
                return Ok(self.answer(&name, "map", radius, map_dump::value(sim, game, near)));
            }
            Order::Npc(radius) => {
                let near = NpcDumpQuery::Nearby(radius);
                let found = super::agent::npc_value_from(pose.origin, game, near);
                return Ok(self.answer(&name, "npc", radius, found));
            }
            Order::Geometry(radius, kinds) => {
                let found = self.geometry((sim, game), (pose, radius, kinds));
                return Ok(self.answer(&name, "geometry", (radius, kinds), found));
            }
            Order::Picture { quality, force } => {
                return self.picture((&name, quality), (sim, game), pose, force);
            }
            Order::Status(status) => drone.status = status,
        }
        Ok(self.told_in("pos", &name, &game.world, adjusted))
    }

    fn picture(
        &mut self,
        (name, quality): (&str, drone::Quality),
        now: (&Simulation, &Gameplay),
        pose: Pose,
        force: bool,
    ) -> Result<String, String> {
        let print = fingerprint::picture(now, pose, quality, &abilities::lights(&self.roster));
        self.pictures.ask((name, quality), pose, print, force)
    }

    fn told_in(
        &self,
        what: &str,
        name: &str,
        world: &modkit_core::World,
        adjusted: bool,
    ) -> String {
        let mut place = self.roster.get(name).map(drone::place).unwrap_or_default();
        if let (Ok(drone), Some(fields)) = (self.roster.get(name), place.as_object_mut()) {
            if adjusted {
                fields.insert("adjusted".into(), json!(true));
            }
            if let Some(clear) =
                drone::clear_of_brushes(world, drone.pose.origin, drone::BODY_RADIUS)
            {
                let tenth = crate::geometry::tenth;
                fields.insert("inside_brush".into(), json!(true));
                fields.insert("clear_origin".into(), json!(clear.to_array().map(tenth)));
            }
        }
        drone::told(what, place)
    }

    /// The line of an answer, or that it is still the last one. Asked again it is told in full,
    /// as who asks may not have seen it.
    fn answer(
        &mut self,
        name: &str,
        what: &str,
        question: impl std::fmt::Debug,
        found: Value,
    ) -> String {
        let mut still = found.clone();
        if let Some(fields) = still.as_object_mut() {
            fields.remove("time");
        }
        let print = fingerprint::text(&still);
        let key = (name.to_owned(), format!("{what} {question:?}"));
        let last = self.answers.get(&key);
        let unchanged = last == Some(&(print, false));
        self.answers.insert(key, (print, unchanged));
        match unchanged {
            true => {
                let told = json!({"unchanged": true, "repeat": "ask once more for all of it"});
                drone::told(what, told)
            }
            false => drone::told(what, found),
        }
    }

    fn geometry(
        &mut self,
        (sim, game): (&Simulation, &Gameplay),
        asked: (Pose, f32, Kinds),
    ) -> Value {
        let entity_pose = |id: usize| geometry::pose(game, id);
        let solids = match asked.2.colliders {
            true => colliders(sim, game),
            false => Vec::new(),
        };
        let marks = game.impacts.marks.iter().filter_map(|mark| {
            let points = mark.vertices.iter().map(|v| v.position);
            Some(Solid {
                what: json!({"material": mark.material, "from": "impact", "on": mark.entity}),
                bounds: survey::bounds(points)?,
            })
        });
        let marks = marks.collect();
        survey::around(
            &mut self.survey,
            &game.world,
            asked,
            &entity_pose,
            (solids, marks),
        )
    }
}

fn removed(names: &[String]) -> String {
    format!("{PREFIX} remove {}", json!(names))
}

/// The box around the colliders of every entity that has some.
fn colliders(sim: &Simulation, game: &Gameplay) -> Vec<Solid> {
    let entities = game.world.entities.iter().enumerate();
    entities
        .filter_map(|(id, entity)| {
            let bounds = sim.physics.entity_world_bounds(id)?;
            let what = json!({"id": id, "class": entity.class(), "name": entity.get("targetname")});
            Some(Solid { what, bounds })
        })
        .collect()
}

impl RuntimeExtension for Drones {
    fn effect(&mut self, context: &mut Context<'_>, event: &Value) -> bool {
        let Ok(Request::Drone(command)) = serde_json::from_value(event.clone()) else {
            return false;
        };
        let Some(ui) = context.console.as_deref_mut() else {
            return false;
        };
        let sim = &*context.simulation;
        let game = context.gameplay.as_deref();
        let answer = match game.filter(|_| !sim.background_level && !sim.loading) {
            Some(game) => {
                let temporary = self.prompt.serving();
                let mut state = self.hangar.state();
                state.abilities.read(&self.captions);
                state.command(command, (sim, game), temporary)
            }
            None => Err("a drone needs a loaded map".to_owned()),
        };
        for line in answer.unwrap_or_else(|error| vec![format!("{PREFIX}: {error}")]) {
            ui.source.log(line);
        }
        true
    }

    fn gameplay_captions(&mut self, hud: &hl2_ui::closecaption::CaptionHud) {
        let known = |known: &Arc<Captions>| Arc::ptr_eq(known, &hud.captions);
        if !self.captions.as_ref().is_some_and(known) {
            self.captions = Some(hud.captions.clone());
        }
    }

    /// Each frame, so that the view also changes and moves while the game is paused.
    fn input(&mut self, context: &mut Context<'_>, _input: &Input<'_>) {
        let view = self.view();
        if view.is_none() && self.view.is_none() {
            return;
        }
        let shown = &mut context.simulation.view_control;
        if shown.is_none() || *shown == self.view {
            *shown = view;
        }
        self.view = view;
    }

    fn view(&self) -> Option<View> {
        let state = self.hangar.state();
        let pose = state.roster.watched()?.body.pose;
        Some(View {
            origin: pose.origin,
            pitch: pose.pitch,
            yaw: pose.yaw,
            roll: 0.,
            freeze_player: true,
        })
    }

    fn present_under_ui(&mut self, context: &mut Context<'_>, hud: &mut Hud) {
        let mut state = self.hangar.state();
        let state = &mut *state;
        if (state.roster.drones.is_empty() && state.light_probe.is_none())
            || state.veil > 0
            || context.simulation.background_level
        {
            return;
        }
        let (Some(ui), Some(view)) = (context.console.as_deref(), hud.world_view()) else {
            return;
        };
        let size = [hud.source.canvas.width(), hud.source.canvas.height()];
        let camera = geometry::camera(view, size.map(|v| v as u32));
        let painter = crate::painter(&ui.source);
        if let Some(probe) = &state.light_probe {
            let (lines, labels) = crate::geometry::light::project(probe, &camera);
            painter.draw_light_probe(&lines, &labels);
        }
        // A camera of the map goes before a drone's.
        let shown = self.view.is_some() && context.simulation.view_control == self.view;
        let watched = (state.roster.watched().filter(|_| shown)).map(|d| d.name.as_str());
        for drone in &state.roster.drones {
            let colour = drone.theme.label();
            let status = state.roster.status(drone, ui.source.snapshot());
            let tag = |name: &str, at: Vec2| {
                painter.draw_tag(name, at, colour);
                if let Some(status) = &status {
                    painter.draw_status(status, at, colour, state.clock);
                }
            };
            if watched == Some(drone.name.as_str()) {
                // Whose eyes these are.
                let at = Vec2::new(size[0] / 2., size[1] - 40. * painter.scale);
                tag(&drone.name, at);
                continue;
            }
            let body = &drone.body;
            let origin = body.pose.origin + body.bob();
            let way = origin - camera.origin;
            let (along, away) = (way.normalize_or_zero(), way.length());
            if away < IN_THE_FACE {
                continue;
            }
            let wall = || (context.simulation.physics).impact_ray(camera.origin, along, away);
            let lost = away > PLAIN_SIGHT || wall().is_some();
            if !lost && let Some(eye_rgba) = drone.eye.color(drone.theme) {
                let (eye_pos, eye_forward) = match state.eye_poses.get(&drone.name) {
                    Some(&(local_pos, local_rot)) => {
                        let rot = body.pose.rotation() * local_rot;
                        let fwd = rot * Vec3::X;
                        let up = rot * Vec3::Z;
                        (
                            origin + body.pose.rotation() * local_pos + fwd * 1.5 - up * 2.0,
                            fwd,
                        )
                    }
                    None => {
                        let fwd = body.pose.rotation() * Vec3::X;
                        (origin + fwd * 12.5, fwd)
                    }
                };
                let to_cam = (camera.origin - eye_pos).normalize_or_zero();
                if eye_forward.dot(to_cam) > 0.15
                    && let Some(eye_at) = camera.project(eye_pos)
                {
                    let active = status.is_some() || state.abilities.speaking(&drone.name);
                    let pulse = if active {
                        1.0 + 0.18 * (state.clock * 8.0).sin() as f32
                    } else {
                        1.0
                    };
                    let radius = (280. / away).clamp(2.5, 16.) * drone.eye_size * painter.scale;
                    painter.draw_core_eye(eye_at, radius, eye_rgba, pulse);
                }
            }
            let silhouette = match drone.tail {
                true => &mut state.silhouette,
                false => &mut state.silhouette_core,
            };
            if let (true, Some(silhouette)) = (lost, silhouette) {
                let known = state.contours.entry(drone.name.clone()).or_default();
                let place = (origin, body.pose.rotation());
                let contour = silhouette.seen(&camera, place, known);
                painter.draw_contour(&contour, colour);
            }
            if let Some(at) = camera.project(origin + Vec3::Z * TAG_HEIGHT) {
                let name = match lost {
                    true => format!("{}  {away:.0}", drone.name),
                    false => drone.name.clone(),
                };
                tag(&name, at - Vec2::Y * 22. * painter.scale);
            }
        }
    }

    fn map_changed(&mut self, _simulation: &mut Simulation) {
        let mut state = self.hangar.state();
        state.roster.leave();
        state.answers.clear();
        state.pictures.forget_all();
        state.abilities.map_changed();
        state.light_probe = None;
        state.survey = Survey::default();
    }

    fn shutdown(&mut self) {
        // The folder of the pictures goes with them.
        self.hangar.state().pictures = pictures::Pictures::default();
    }
}
