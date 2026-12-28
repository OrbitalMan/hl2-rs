//! What the people named by a map file do in what it builds: now and then one opens or closes a
//! window or switches a light, and whoever comes into a dark room or leaves a lit one empty sees
//! to its light. All of it is entities of the game: a `scripted_sequence` walks somebody near to
//! the spot and presses, timers and triggers begin it.

use crate::Catalog;
use crate::circuits;
use crate::format::Circuit;
use crate::geometry::Aabb;
use crate::placed::{WINDOW, coordinates, spawn_model};
use crate::plan::{Building, PlacedOpening};
use glam::Vec3;
use modkit_core::{Brush, Entity, Plane, World};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::SQRT_2;

/// Kept on a switch until `add`: where its user stands and looks, and the room it is in.
const MARK: &str = "_mark";
/// Kept on a relay until `wire`: the circuit it is about, and whether it acts while that is on.
const WHILE: &str = "_while";
/// How far from a switch its user stands.
const REACH: f32 = 28.;
/// How near somebody must be to be asked. Nobody there: nothing happens.
const NEAR: &str = "512";
/// From the start of the press to when the hand is there, as in the animation.
const TOUCH: &str = "0.6";
/// Whoever has not come by then gives up: the way may be shut.
const PATIENCE: &str = "30";
/// Whoever leaves a room so soon after the player goes with them, and does not turn back.
const TOGETHER: &str = "10";
/// Half a body's width with some room, and its height (HULL_HUMAN).
const HALF: f32 = 13.5;
const TALL: f32 = 72.;
/// How far to the side of a thing somebody still reaches it.
const ASIDE: u8 = 16;
/// What lies as much higher or lower is the same floor: a tile, not a step.
const LEVEL: f32 = 2.;
/// SF_SCRIPT_REPEATABLE.
const REPEATABLE: &str = "4";
/// What a `logic_case` holds.
const CASES: usize = 16;

/// Whose habits these are, by name; a name may end in `*`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Habits {
    /// They see to windows and lights at any time.
    #[serde(default)]
    pub residents: Vec<String>,
    /// They see to the light of a room as they come and go.
    #[serde(default)]
    pub visitors: Vec<String>,
    /// The seconds between two things that residents do, at least and at most.
    #[serde(default = "every")]
    pub every: [f32; 2],
}

fn every() -> [f32; 2] {
    [45., 120.]
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            residents: Vec::new(),
            visitors: Vec::new(),
            every: every(),
        }
    }
}

impl Habits {
    pub(crate) fn check(&self) -> Result<(), String> {
        let [least, most] = self.every;
        if !(least.is_finite() && most.is_finite() && least > 0. && most >= least) {
            return Err(format!("habits: every [{least}, {most}] is no span"));
        }
        let mut seen = BTreeSet::new();
        for name in self.everybody() {
            if name.is_empty() || name.contains([',', '!']) {
                return Err(format!("habits: \"{name}\" is no name"));
            }
            if !seen.insert(name) {
                return Err(format!("habits: {name} is there twice"));
            }
        }
        Ok(())
    }

    fn everybody(&self) -> impl Iterator<Item = &String> {
        self.residents.iter().chain(&self.visitors)
    }
}

/// Where somebody stands to use a thing, and the way they look.
#[derive(Clone, Copy)]
struct Spot {
    at: Vec3,
    yaw: f32,
}

/// Notes on the switch that was added last where it is on a wall: `at` it, `out` into `room`.
pub(crate) fn note(world: &mut World, (at, out): (Vec3, Vec3), room: Aabb) {
    if let Some(button) = world.entities.last_mut().filter(|_| out.z == 0.) {
        let numbers = [at + out * REACH, out, room.min, room.max];
        let numbers = numbers.iter().flat_map(|v| v.to_array());
        let numbers: Vec<String> = numbers.map(|n| n.to_string()).collect();
        button.properties.push((MARK.to_owned(), numbers.join(" ")));
    }
}

/// Adds what `habits` need for the windows and the switches of `building`, whose entities are
/// those from `from` on and whose brushes those from `brushes` on, and points to walk to. A `turned`
/// building is not along the map's axes, as bodies are.
pub(crate) fn add(
    habits: &Habits,
    building: &Building,
    catalog: &Catalog,
    (world, from, brushes): (&mut World, usize, usize),
    turned: bool,
) {
    let half = if turned { HALF * SQRT_2 } else { HALF };
    let mut uses = Vec::new();
    let mut lit = BTreeSet::new();
    for id in from..world.entities.len() {
        let own = &mut world.entities[id].properties;
        let Some(n) = own.iter().position(|(k, _)| k == MARK) else {
            continue;
        };
        let noted = own.remove(n).1;
        if habits.everybody().next().is_none() {
            continue;
        }
        let button = &world.entities[id];
        let name = button.get("targetname").unwrap_or_default().to_owned();
        let circuit = crate::switches::first_controlled(button).to_owned();
        let n: Vec<f32> = noted.split(' ').filter_map(|n| n.parse().ok()).collect();
        let [at, out, min, max] = [0, 3, 6, 9].map(|i| Vec3::new(n[i], n[i + 1], n[i + 2]));
        let spot = spot(&Ground::of(world, brushes, half), at, out);
        world.nav.points.push(spot.at);
        let press = format!("{name},Press,,{TOUCH},-1");
        uses.extend(offer(&habits.residents, (&name, &press), spot, world));
        // One switch of a room's circuit is enough on the way in and out.
        let room = noted.splitn(7, ' ').last().unwrap_or_default().to_owned();
        if lit.insert((room, circuit.clone())) {
            light(habits, (&name, &circuit), (spot, Aabb { min, max }), world);
        }
    }
    for (name, slot) in windows(building, catalog) {
        let spot = beside(&Ground::of(world, brushes, half), slot);
        world.nav.points.push(spot.at);
        let toggle = format!("{name},Toggle,,{TOUCH},-1");
        uses.extend(offer(&habits.residents, (&name, &toggle), spot, world));
    }
    for (n, some) in uses.chunks(CASES).enumerate() {
        // Several timers together ask as often as one would, for each thing alike.
        let share = uses.len() as f32 / some.len() as f32;
        let every = habits.every.map(|seconds| seconds * share);
        now_and_then(&format!("{}_habits{n}", building.id), every, some, world);
    }
}

/// The windows in the outer walls that open.
fn windows<'a>(
    building: &'a Building,
    catalog: &'a Catalog,
) -> impl Iterator<Item = (String, &'a PlacedOpening)> {
    building.facades.iter().flat_map(move |facade| {
        let slots = facade.placed.iter().enumerate();
        let opens = |slot: &PlacedOpening| {
            let own = &slot.opening;
            own.leaf.is_some() && slot.to.is_some() && catalog.window(&own.id).is_some()
        };
        slots
            .filter(move |(_, slot)| opens(slot))
            .map(|(n, slot)| (crate::placed::name(facade, n), slot))
    })
}

/// In front of a window, in its room.
fn beside(ground: &Ground, slot: &PlacedOpening) -> Spot {
    let (at, out) = crate::placed::behind(slot, crate::nav::APPROACH);
    spot(ground, at, out)
}

/// On what is under `at`, a floor, a step or a tile, looking against `out`, or a little to the side
/// where a bench or a step is in the way: a script puts its actor exactly there, and one who stands
/// in something cannot walk on.
fn spot(ground: &Ground, at: Vec3, out: Vec3) -> Spot {
    let floor = |at: Vec3| {
        let tops = ground.brushes.iter().filter_map(|b| top_under(b, at));
        tops.max_by(f32::total_cmp).map(|z| at.with_z(z))
    };
    let straight = floor(at).unwrap_or(at);
    let side = out.cross(Vec3::Z);
    let aside = (0..=ASIDE).flat_map(|n| [n as f32, -(n as f32)]);
    let clear = aside
        .filter_map(|n| floor(at + side * n))
        .find(|p| (p.z - straight.z).abs() < LEVEL && ground.has_room(*p));
    Spot {
        at: clear.unwrap_or(straight),
        // Without a minus zero.
        yaw: (-out.y).atan2(-out.x).to_degrees() + 0.,
    }
}

/// What people stand on and between in one building.
struct Ground<'a> {
    brushes: &'a [Brush],
    /// From the middle of a body to its side, as the building is turned.
    half: f32,
}

impl<'a> Ground<'a> {
    fn of(world: &'a World, from: usize, half: f32) -> Self {
        let brushes = &world.brushes[from..];
        Self { brushes, half }
    }

    /// Whether a body with its feet at `at` is clear of every brush.
    fn has_room(&self, at: Vec3) -> bool {
        let half = Vec3::new(self.half, self.half, TALL / 2.);
        let middle = at + Vec3::Z * (TALL / 2. + 0.1);
        self.brushes.iter().all(|brush| {
            let apart = |p: &Plane| p.normal.dot(middle) - p.distance >= p.normal.abs().dot(half);
            brush.planes.iter().any(apart)
        })
    }
}

/// Where a line straight down from `at` comes upon the brush; none if it starts in it.
fn top_under(brush: &Brush, at: Vec3) -> Option<f32> {
    let (mut enter, mut leave) = (f32::NEG_INFINITY, f32::INFINITY);
    for p in &brush.planes {
        let over = p.normal.dot(at) - p.distance;
        match p.normal.z {
            z if z > 1e-4 => enter = enter.max(over / z),
            z if z < -1e-4 => leave = leave.min(over / z),
            _ if over > 0. => return None,
            _ => {}
        }
    }
    (enter >= 0. && enter < leave).then_some(at.z - enter)
}

/// Lets each of `who` do `act` to `thing` when asked; returns what to ask.
fn offer(who: &[String], (thing, act): (&str, &str), spot: Spot, world: &mut World) -> Vec<String> {
    let each = who.iter().enumerate();
    each.map(|(n, who)| {
        let name = format!("{thing}_use{n}");
        errand(&name, (who, act), spot, None, world)
    })
    .collect()
}

/// A walk of `who` to `spot` for a press that sends `act`; returns the relay that begins it,
/// which does nothing while the last one lasts. One `about` a circuit works in one state of it.
fn errand(
    name: &str,
    (who, act): (&str, &str),
    spot: Spot,
    about: Option<&str>,
    world: &mut World,
) -> String {
    let go = format!("{name}_go");
    let at = coordinates(spot.at.to_array());
    let stop = format!("{name},CancelSequence,,0,-1");
    let over = format!("{go},CancelPending,,0,-1");
    world.entities.push(entity(&[
        ("classname", "scripted_sequence"),
        ("targetname", name),
        ("origin", &at),
        ("angles", &format!("0 {} 0", spot.yaw)),
        ("spawnflags", REPEATABLE),
        ("m_iszEntity", who),
        ("m_iszPlay", crate::press::PRESS),
        ("m_fMoveTo", "1"),
        ("m_flRadius", NEAR),
        ("OnBeginSequence", act),
        // It would look for somebody again and again.
        ("OnCancelFailedSequence", &stop),
        ("OnCancelSequence", &over),
        ("OnEndSequence", &over),
    ]));
    let mut relay = entity(&[
        ("classname", "logic_relay"),
        ("targetname", &go),
        ("origin", &at),
        ("spawnflags", "0"),
        ("OnTrigger", &format!("{name},BeginSequence,,0,-1")),
        (
            "OnTrigger",
            &format!("{name},CancelSequence,,{PATIENCE},-1"),
        ),
    ]);
    let about = about.map(|about| (WHILE.to_owned(), about.to_owned()));
    relay.properties.extend(about);
    world.entities.push(relay);
    go
}

/// The light of a room: on as somebody comes into the dark, off as the last one leaves.
fn light(
    habits: &Habits,
    (switch, circuit): (&str, &str),
    (spot, room): (Spot, Aabb),
    world: &mut World,
) {
    for (n, who) in habits.everybody().enumerate() {
        let mut walk = |to: &str, lit: bool| {
            let act = format!("{switch}_{to}_press,Trigger,,{TOUCH},-1");
            let about = format!("{circuit} {lit}");
            let name = format!("{switch}_{to}{n}");
            errand(&name, (who, &act), spot, Some(&about), world)
        };
        let lights = format!("{},Trigger,,0,-1", walk("lights", false));
        let darkens = format!("{},Trigger,,0,-1", walk("darkens", true));
        let filter = format!("{switch}_who{n}");
        world.entities.push(entity(&[
            ("classname", "filter_activator_name"),
            ("targetname", &filter),
            ("origin", "0 0 0"),
            ("filtername", who),
            ("Negated", "0"),
        ]));
        // The first works while the room is empty: only who left last turns back. The second does
        // not just after the player was there.
        let [left, alone] = ["left", "alone"].map(|gate| format!("{switch}_{gate}{n}"));
        let on = format!("{alone},Trigger,,0,-1");
        for (gate, disabled, then) in [(&left, "1", on), (&alone, "0", darkens)] {
            world.entities.push(entity(&[
                ("classname", "logic_relay"),
                ("targetname", gate),
                ("origin", "0 0 0"),
                ("spawnflags", "0"),
                ("StartDisabled", disabled),
                ("OnTrigger", &then),
            ]));
        }
        let passes = [
            ("OnStartTouch", lights),
            ("OnEndTouch", format!("{left},Trigger,,0.1,-1")),
        ];
        let name = format!("{switch}_passes{n}");
        trigger((&name, "2"), room, Some(&filter), &passes, world);
    }
    // By then somebody else may have done it.
    for (to, lit) in [("lights", false), ("darkens", true)] {
        world.entities.push(entity(&[
            ("classname", "logic_relay"),
            ("targetname", &format!("{switch}_{to}_press")),
            ("origin", "0 0 0"),
            ("spawnflags", "0"),
            ("OnTrigger", &format!("{switch},Press,,0,-1")),
            (WHILE, &format!("{circuit} {lit}")),
        ]));
    }
    // The player counts: nobody puts out the light over them.
    let vacant = [("OnStartTouchAll", "Disable"), ("OnEndTouchAll", "Enable")];
    let vacant = vacant.map(|(k, input)| (k, format!("{switch}_left*,{input},,0,-1")));
    trigger(
        (&format!("{switch}_vacant"), "3"),
        room,
        None,
        &vacant,
        world,
    );
    let each = 0..habits.everybody().count();
    let stay = each.map(|n| format!("{switch}_darkens{n},CancelSequence,,0,-1"));
    let mut stay: Vec<_> = stay.map(|stop| ("OnStartTouch", stop)).collect();
    stay.push(("OnStartTouch", format!("{switch}_alone*,Disable,,0,-1")));
    stay.push((
        "OnEndTouch",
        format!("{switch}_alone*,Enable,,{TOGETHER},-1"),
    ));
    trigger((&format!("{switch}_player"), "1"), room, None, &stay, world);
}

/// A trigger that fills `room`.
fn trigger(
    (name, flags): (&str, &str),
    room: Aabb,
    filter: Option<&str>,
    outputs: &[(&str, String)],
    world: &mut World,
) {
    let origin = (room.min + room.max) / 2.;
    let local = Aabb {
        min: room.min - origin,
        max: room.max - origin,
    };
    let shape = (Vec::new(), vec![local.brush(WINDOW)], local);
    let mut keys = BTreeMap::from([("spawnflags".to_owned(), flags.to_owned())]);
    keys.extend(filter.map(|f| ("filtername".to_owned(), f.to_owned())));
    spawn_model(world, ("trigger_multiple", name, origin), shape, &keys);
    if let Some(own) = world.entities.last_mut() {
        let outputs = outputs.iter().map(|(k, v)| ((*k).to_owned(), v.clone()));
        own.properties.extend(outputs);
    }
}

/// A timer that begins one of `uses`, up to [`CASES`].
fn now_and_then(name: &str, [least, most]: [f32; 2], uses: &[String], world: &mut World) {
    let pick = format!("{name}_pick");
    world.entities.push(entity(&[
        ("classname", "logic_timer"),
        ("targetname", name),
        ("origin", "0 0 0"),
        ("UseRandomTime", "1"),
        ("LowerRandomBound", &least.to_string()),
        ("UpperRandomBound", &most.to_string()),
        ("StartDisabled", "0"),
        ("OnTimer", &format!("{pick},PickRandom,,0,-1")),
    ]));
    let mut case = entity(&[
        ("classname", "logic_case"),
        ("targetname", &pick),
        ("origin", "0 0 0"),
    ]);
    let cases = uses.iter().zip(1..);
    let cases =
        cases.map(|(go, n): (_, usize)| (format!("OnCase{n:02}"), format!("{go},Trigger,,0,-1")));
    case.properties.extend(cases);
    world.entities.push(case);
}

/// Has the relays of each circuit turn on and off the ones that act in one state of it, of the
/// entities from `from` on.
pub(crate) fn wire(circuits: &BTreeMap<String, Circuit>, world: &mut World, from: usize) {
    let mut switched = Vec::new();
    for e in &mut world.entities[from..] {
        let Some(n) = e.properties.iter().position(|(k, _)| k == WHILE) else {
            continue;
        };
        let about = e.properties.remove(n).1;
        let Some((circuit, lit)) = about.split_once(' ') else {
            continue;
        };
        let lit = lit == "true";
        let starts = circuits.get(circuit).is_none_or(|c| c.on);
        let disabled = if starts == lit { "0" } else { "1" };
        let own = ("StartDisabled".to_owned(), disabled.to_owned());
        e.properties.push(own);
        let name = e.get("targetname").unwrap_or_default().to_owned();
        switched.push((circuit.to_owned(), lit, name));
    }
    for (circuit, lit, name) in switched {
        for on in [true, false] {
            let relay = circuits::relay_name(&circuit, on);
            let mut own = world.entities[from..].iter_mut();
            if let Some(relay) = own.find(|e| e.get("targetname") == Some(&relay)) {
                let input = if on == lit { "Enable" } else { "Disable" };
                let output = format!("{name},{input},,0,-1");
                relay.properties.push(("OnTrigger".to_owned(), output));
            }
        }
    }
}

/// Keeps residents who sit on the furniture among the entities from `from` on out of errands: a
/// script would take them off their seat as they are, and they would sit on wherever it leaves
/// them. Once they have stood up they are asked again.
pub(crate) fn spare_the_seated(habits: &Habits, world: &mut World, from: usize) {
    let own = world.entities[from..].iter();
    let relays = own.filter(|e| e.class() == "logic_relay");
    let relays = relays.filter_map(|e| e.get("targetname").map(str::to_owned));
    let relays: Vec<String> = relays.collect();
    for (n, who) in habits.residents.iter().enumerate() {
        let errands = relays
            .iter()
            .filter(|r| r.ends_with(&format!("_use{n}_go")));
        for (moment, input) in [("sits", "Disable"), ("rises", "Enable")] {
            let mut filter = entity(&[
                ("classname", "filter_activator_name"),
                ("targetname", &format!("habits_{moment}{n}")),
                ("origin", "0 0 0"),
                ("filtername", who),
                ("Negated", "0"),
            ]);
            let sends = errands.clone().map(|go| format!("{go},{input},,0,-1"));
            let sends = sends.map(|send| ("OnPass".to_owned(), send));
            filter.properties.extend(sends);
            world.entities.push(filter);
        }
    }
    if habits.residents.is_empty() {
        return;
    }
    let own = world.entities[from..].iter_mut();
    for seat in own.filter(|e| e.class() == "info_node_hint") {
        for (output, moment) in [
            ("OnNPCStartedUsing", "sits"),
            ("OnNPCStoppedUsing", "rises"),
        ] {
            let asks = format!("habits_{moment}*,TestActivator,,0,-1");
            seat.properties.push((output.to_owned(), asks));
        }
    }
}

fn entity(pairs: &[(&str, &str)]) -> Entity {
    let own = pairs.iter();
    Entity {
        properties: own
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}
