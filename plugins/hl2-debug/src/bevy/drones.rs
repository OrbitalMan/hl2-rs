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
use hl2_bevy::loose_models::{LooseModel, LooseModels, Playing, SurfaceFinish};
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
    /// The body's contour, once its model is read.
    silhouette: Option<Silhouette>,
    contours: BTreeMap<String, Contour>,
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
        let body = &drone.body;
        let playing = drone.sequence.as_ref().map(|(sequence, seconds)| Playing {
            sequence: sequence.clone(),
            seconds: *seconds,
        });
        let model = LooseModel {
            model: MODEL.to_owned(),
            origin: body.pose.origin + body.bob(),
            rotation: body.pose.rotation(),
            tint: drone
                .color
                .unwrap_or_else(|| drone.finish.default_tint(drone.theme)),
            // From inside it would cover the view.
            visible: state.veil == 0
                && watched.as_ref() != Some(&drone.name)
                && body.pose.origin.distance(eye) >= IN_THE_FACE
                && !sim.background_level,
            playing,
            hidden_bones: if drone.tail {
                Vec::new()
            } else {
                vec!["Scanner.Tail".to_owned()]
            },
            finish: surface_finish(drone.finish),
        };
        models.show(&model_name(&drone.name), model);
        if state.silhouette.is_none() {
            let triangles = models.triangles(&model_name(&drone.name));
            state.silhouette = triangles.map(|t| Silhouette::new(t));
        }
        state.shown.insert(drone.name.clone());
    }
    let told = state.use_abilities(&mut senses, (&sim, &console), &models);
    for line in state.pictures.step(&mut views).into_iter().chain(told) {
        console.source.log(line);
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

fn surface_finish(finish: drone::Finish) -> Option<SurfaceFinish> {
    use drone::Finish;
    Some(match finish {
        Finish::Scanner => return None,
        Finish::Enamel => SurfaceFinish {
            smooth_base: true,
            clear_normal: true,
            gloss: 0.35,
            fresnel: 0.85,
            material: None,
        },
        Finish::Chrome => SurfaceFinish {
            smooth_base: true,
            clear_normal: true,
            gloss: 1.1,
            fresnel: 0.15,
            material: None,
        },
        Finish::Metal => SurfaceFinish {
            smooth_base: true,
            clear_normal: false,
            gloss: 0.55,
            fresnel: 0.35,
            material: None,
        },
        Finish::Matte => SurfaceFinish {
            smooth_base: true,
            clear_normal: true,
            gloss: 0.0,
            fresnel: 0.0,
            material: None,
        },
        Finish::Wood => SurfaceFinish {
            smooth_base: false,
            clear_normal: true,
            gloss: 0.12,
            fresnel: 0.7,
            material: Some("wood/woodwall009a".to_owned()),
        },
    })
}

impl State {
    fn remove(&mut self, which: impl Fn(&drone::Drone) -> bool) -> Vec<String> {
        let gone = self.roster.remove(which);
        for name in &gone {
            self.pictures.forget(name);
            self.abilities.forget(name);
            self.contours.remove(name);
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
            Order::Color(color) => drone.color = color,
            Order::Finish(finish) => drone.finish = finish,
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
        if state.roster.drones.is_empty() || state.veil > 0 || context.simulation.background_level {
            return;
        }
        let (Some(ui), Some(view)) = (context.console.as_deref(), hud.world_view()) else {
            return;
        };
        let size = [hud.source.canvas.width(), hud.source.canvas.height()];
        let camera = geometry::camera(view, size.map(|v| v as u32));
        let painter = crate::painter(&ui.source);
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
            if !lost && let Some(eye_rgb) = drone.eye.color(drone.theme) {
                let forward = body.pose.rotation() * Vec3::X;
                let eye_pos = origin + forward * 12.5;
                let to_cam = (camera.origin - eye_pos).normalize_or_zero();
                if forward.dot(to_cam) > 0.15
                    && let Some(eye_at) = camera.project(eye_pos)
                {
                    let active = status.is_some() || state.abilities.speaking(&drone.name);
                    let pulse = if active {
                        1.0 + 0.18 * (state.clock * 8.0).sin() as f32
                    } else {
                        1.0
                    };
                    let radius = (280. / away).clamp(2.5, 16.) * painter.scale;
                    painter.draw_core_eye(eye_at, radius, eye_rgb, pulse);
                }
            }
            if let (true, Some(silhouette)) = (lost, &mut state.silhouette) {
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
        state.survey = Survey::default();
    }

    fn shutdown(&mut self) {
        // The folder of the pictures goes with them.
        self.hangar.state().pictures = pictures::Pictures::default();
    }
}
