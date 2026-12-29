//! `drone`: a flying body for an agent, with its own name, colour and point of view. It is a
//! ghost: no entity of the map, so nothing hits it, sees it, saves it or is triggered by it.
//! An agent asks what is around it in tiers, cheapest first: numbers (`pos`, `map`, `npc`),
//! shapes (`geometry`), a rough picture (`picture low`) and a full one (`picture full`). This is
//! the portable part: the command, the roster and how a body flies. `crate::bevy::drones` puts
//! it in the game.
use crate::commands::{Host, Request};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use source_ui::console::command::{Arg, Outcome, Spec};

pub mod ability;
pub mod silhouette;
pub mod survey;

pub const COMMAND: &str = "drone";
/// How the lines of its answers start.
pub const PREFIX: &str = "drone";
/// Most drones at once.
pub const LIMIT: usize = 8;
/// How far `map`, `npc` and `geometry` look without a radius, in units.
const RADIUS: f32 = 512.;
/// Its field of view: 75 degrees across a 4:3 frame, as the player's.
pub const VERTICAL_FOV: f32 = 1.044_412_8;
const FARTHEST: f32 = 65536.;
const LONGEST_NAME: usize = 24;

/// Whose drone it is, which gives it its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Claude,
    Agy,
    Codex,
    Opencode,
}

impl Theme {
    const ALL: [(Self, &'static [&'static str]); 4] = [
        (Self::Claude, &["claude"]),
        (Self::Agy, &["agy", "antigravity"]),
        (Self::Codex, &["codex"]),
        (Self::Opencode, &["opencode"]),
    ];

    /// The theme a word names.
    fn named(word: &str) -> Option<Self> {
        let named = |names: &[&str]| names.iter().any(|n| n.eq_ignore_ascii_case(word));
        Self::ALL.iter().find(|(_, n)| named(n)).map(|t| t.0)
    }

    /// The theme of a drone called `name`: that of the agent the name starts with.
    fn of_name(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        let starts = |names: &[&str]| names.iter().any(|n| name.starts_with(n));
        Self::ALL.iter().find(|(_, n)| starts(n)).map(|t| t.0)
    }

    /// What its body's textures are multiplied by (linear).
    pub const fn tint(self) -> [f32; 3] {
        match self {
            Self::Claude => [2.8, 1.25, 0.3],
            Self::Agy => [0.22, 0.72, 3.0],
            Self::Codex => [2.8, 2.8, 2.8],
            Self::Opencode => [0.1, 0.1, 0.1],
        }
    }

    /// Its name tag's colour (sRGB).
    pub const fn label(self) -> [f32; 3] {
        match self {
            Self::Claude => [0.95, 0.52, 0.30],
            Self::Agy => [0.35, 0.65, 1.0],
            Self::Codex => [1.0, 1.0, 1.0],
            Self::Opencode => [0.62, 0.62, 0.62],
        }
    }

    /// Its signature glowing core eye colour (sRGB).
    pub const fn eye(self) -> [f32; 3] {
        match self {
            Self::Claude => [0.96, 0.96, 0.98],
            Self::Agy => [0.28, 0.64, 1.0],
            Self::Codex => [0.05, 0.06, 0.08],
            Self::Opencode => [0.96, 0.97, 1.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Low,
    Full,
}

impl Quality {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Full => "full",
        }
    }
}

/// The glowing eye on the front of a drone's scanner lens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Eye {
    #[default]
    Theme,
    /// sRGB `[r, g, b]` in `0..=1` plus brightness/intensity `a` in `0..=1`.
    Color([f32; 4]),
    Off,
}

impl Eye {
    /// The sRGB glow colour and brightness `[r, g, b, a]` for `theme`, or `None` when off.
    pub fn color(self, theme: Theme) -> Option<[f32; 4]> {
        match self {
            Self::Theme => {
                let [r, g, b] = theme.eye();
                Some([r, g, b, 1.])
            }
            Self::Color(rgba) => Some(rgba),
            Self::Off => None,
        }
    }
}

/// What one drone is asked. Angles are in degrees as `setang` takes them: pitch down, yaw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    Go {
        to: [f32; 3],
        angles: Option<[f32; 2]>,
    },
    Look([f32; 3]),
    Turn([f32; 2]),
    /// Stays at the player's side, looking where they look.
    Follow,
    Stay,
    /// Keeps the drone clear of solid world brushes when moved.
    Clear(bool),
    /// Keeps the drone alive after the current prompt request ends.
    Keep(bool),
    /// Shows (`true`) or hides (`false`, default Portal-core look) the scanner's rear tail.
    Tail(bool),
    /// Sets the front lens glow colour/brightness, resets it to the agent's theme, or turns it off.
    Eye(Eye),
    /// Scales the front lens glow radius (default `1.0`).
    EyeSize(f32),
    /// Overrides the shell tint (`None` resets to the agent's theme).
    Color(Option<[f32; 3]>),
    /// Overrides the `$selfillum`-masked glow elements (`None` uses the stock scanner glow).
    GlowColor(Option<[f32; 3]>),
    /// Traces sky leaks, direct lights, shadow casters and cubemap from the drone's aim.
    DebugLight,
    Pos,
    Map(f32),
    Npc(f32),
    Geometry(f32, survey::Kinds),
    Picture {
        quality: Quality,
        force: bool,
    },
    Watch,
    /// What its agent is doing, shown under its name; empty for nothing.
    Status(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    List,
    Spawn {
        name: String,
        theme: Theme,
        at: Option<[f32; 3]>,
    },
    Remove(String),
    RemoveAll,
    WatchOff,
    DebugLightClear,
    Order(String, Order),
    /// An empty name is the only drone's.
    Ability(String, ability::Ability),
}

/// In place of a drone's name: the player's own view, for a picture without the drones.
pub const PLAYER: &str = "player";

const VERBS: &[&str] = &[
    "spawn",
    "remove",
    "go",
    "look",
    "turn",
    "follow",
    "stay",
    "clear",
    "keep",
    "tail",
    "eye",
    "eye_size",
    "color",
    "glow_color",
    "glow",
    "debug_light",
    "pos",
    "map",
    "npc",
    "geometry",
    "picture",
    "watch",
    "status",
    "listen",
    "say",
    "anim",
    "flashlight",
];

pub const fn spec<C: Host>() -> Spec<C> {
    Spec {
        name: COMMAND,
        help: "drone [spawn <name> [claude|agy|codex|opencode] [x y z] | remove <name|all> | go <name> x y z [pitch yaw] | look <name> x y z | turn <name> pitch yaw | follow <name> | stay <name> | clear <name> <0|1> | keep <name> <0|1> | tail <name> <0|1> | eye <name> <r g b [a]|size <scale>|theme|off> | eye_size <name> <scale|default> | color <name> <r g b [a]|theme|off> | glow_color <name> <r g b [a]|off> | debug_light <name|clear> | pos <name> | map <name> [radius] | npc <name> [radius] | geometry <name> [radius] [brushes|props|colliders|decals] | picture <name|player> [low|full] [force] | watch <name|off> | status <name> [text] | listen [name|player] [radius] [seconds] | listen [name|player] recent [radius] | say <name> <sound> [sound ...] | anim <name> [sequence|off] | flashlight [name] <0|1>]: an agent's flying point of view; alone, list them",
        args: &[
            Arg::Values(VERBS),
            Arg::Free,
            Arg::Free,
            Arg::Free,
            Arg::Free,
            Arg::Free,
            Arg::Free,
        ],
        run: run::<C>,
        value: None,
        setting: None,
    }
}

fn run<C: Host>(console: &mut C, _spec: &Spec<C>, args: &[String]) -> Outcome<C::Effect> {
    match parse(args) {
        Ok(command) => Ok(Some(C::effect(Request::Drone(command)))),
        Err(error) => {
            console.log(format!("{PREFIX}: {error}"));
            Ok(None)
        }
    }
}

fn numbers<const N: usize>(words: &[String]) -> Option<[f32; N]> {
    let words: &[String; N] = words.try_into().ok()?;
    let mut out = [0.; N];
    for (out, word) in out.iter_mut().zip(words) {
        *out = word
            .parse()
            .ok()
            .filter(|v: &f32| v.is_finite() && v.abs() < FARTHEST)?;
    }
    Some(out)
}

/// The command in the words after `drone`, or what is wrong with them.
pub fn parse(args: &[String]) -> Result<Command, String> {
    let Some((verb, rest)) = args.split_first() else {
        return Ok(Command::List);
    };
    let verb = verb.to_ascii_lowercase();
    if let Some(command) = ability::parse(&verb, rest) {
        return command;
    }
    let Some((name, rest)) = rest.split_first() else {
        if verb == "list" {
            return Ok(Command::List);
        }
        return Err(match VERBS.contains(&verb.as_str()) {
            true => format!("{verb} needs a drone's name"),
            false => format!("unknown word {verb}; one of {}", VERBS.join(", ")),
        });
    };
    let name = name.to_ascii_lowercase();
    match (verb.as_str(), name.as_str(), rest) {
        ("spawn", ..) => return spawn(name, rest),
        ("remove", "all", []) => return Ok(Command::RemoveAll),
        ("remove", _, []) => return Ok(Command::Remove(name)),
        ("watch", "off", []) => return Ok(Command::WatchOff),
        ("debug_light", "clear" | "off", []) => return Ok(Command::DebugLightClear),
        _ => {}
    }
    let order = order(&verb, rest).ok_or_else(|| usage(&verb))?;
    Ok(Command::Order(name, order))
}

fn usage(verb: &str) -> String {
    let form = match verb {
        "go" => "go <name> <x> <y> <z> [<pitch> <yaw>]",
        "look" => "look <name> <x> <y> <z>",
        "turn" => "turn <name> <pitch> <yaw>",
        "map" | "npc" => return format!("usage: drone {verb} <name> [radius]"),
        "geometry" => "geometry <name> [radius] [brushes|props|colliders|decals ...]",
        "picture" => "picture <name|player> [low|full] [force]",
        "watch" => "watch <name|off>",
        "clear" => "clear <name> <0|1>",
        "keep" => "keep <name> <0|1>",
        "tail" => "tail <name> <0|1>",
        "eye" => "eye <name> <r g b [a] | size <scale|default> | theme | off>",
        "eye_size" => "eye_size <name> <scale|default>",
        "color" => "color <name> <r g b [a] | theme | off>",
        "glow_color" | "glow" => "glow_color <name> <r g b [a] | off>",
        "debug_light" => "debug_light <name|clear>",
        "status" => "status <name> [text]",
        "listen" => {
            "listen [name|player] [radius] [seconds], or listen [name|player] recent [radius]"
        }
        "say" => "say <name> <sound> [sound ...]",
        "anim" => "anim <name> [sequence|off]",
        "flashlight" => "flashlight [name] <0|1>",
        _ if VERBS.contains(&verb) => return format!("usage: drone {verb} <name>"),
        _ => return format!("unknown word {verb}; one of {}", VERBS.join(", ")),
    };
    format!("usage: drone {form}")
}

fn spawn(name: String, rest: &[String]) -> Result<Command, String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if name.len() > LONGEST_NAME
        || !name.chars().all(plain)
        || matches!(&*name, "all" | "off" | PLAYER)
    {
        return Err(format!(
            "a name has up to {LONGEST_NAME} letters, digits, - and _"
        ));
    }
    let (theme, rest) = match rest.split_first() {
        Some((word, after)) if word.parse::<f32>().is_err() => (
            Some(Theme::named(word).ok_or_else(|| format!("unknown agent {word}"))?),
            after,
        ),
        _ => (None, rest),
    };
    let theme = theme.or_else(|| Theme::of_name(&name)).ok_or(
        "whose drone is it? drone spawn <name> <claude|agy|codex|opencode>, or start the name with one",
    )?;
    let at = match rest {
        [] => None,
        rest => Some(numbers(rest).ok_or("spawn takes a point as x y z")?),
    };
    Ok(Command::Spawn { name, theme, at })
}

fn radius(word: &str) -> Option<f32> {
    word.parse().ok().filter(|r| (1. ..=FARTHEST).contains(r))
}

fn order(verb: &str, rest: &[String]) -> Option<Order> {
    let around = || match rest {
        [] => Some(RADIUS),
        [word] => radius(word),
        _ => None,
    };
    Some(match (verb, rest) {
        ("go", [_, _, _]) => Order::Go {
            to: numbers(rest)?,
            angles: None,
        },
        ("go", [to @ .., _, _]) => Order::Go {
            to: numbers(to)?,
            angles: Some(numbers(&rest[to.len()..])?),
        },
        ("look", _) => Order::Look(numbers(rest)?),
        ("turn", _) => Order::Turn(numbers(rest)?),
        ("follow", []) => Order::Follow,
        ("stay", []) => Order::Stay,
        ("clear", [flag]) => Order::Clear(parse_toggle(flag)?),
        ("keep", [flag]) => Order::Keep(parse_toggle(flag)?),
        ("tail", [flag]) => Order::Tail(parse_toggle(flag)?),
        ("eye", [word]) if word.eq_ignore_ascii_case("theme") => Order::Eye(Eye::Theme),
        ("eye", [word]) if word.eq_ignore_ascii_case("off") || word == "0" => Order::Eye(Eye::Off),
        ("eye", [tag, value]) if tag.eq_ignore_ascii_case("size") => {
            Order::EyeSize(parse_eye_size(value)?)
        }
        ("eye", [_, _, _]) | ("eye", [_, _, _, _]) => {
            Order::Eye(Eye::Color(parse_rgba_srgb(rest)?))
        }
        ("eye_size", [value]) => Order::EyeSize(parse_eye_size(value)?),
        ("color", [word]) if word.eq_ignore_ascii_case("theme") => Order::Color(None),
        ("color", [word])
            if word.eq_ignore_ascii_case("off") || word.eq_ignore_ascii_case("none") =>
        {
            Order::Color(Some([1., 1., 1.]))
        }
        ("color", [_, _, _]) | ("color", [_, _, _, _]) => {
            Order::Color(Some(parse_rgba_tint(rest)?))
        }
        ("glow_color" | "glow", [word])
            if word.eq_ignore_ascii_case("off")
                || word.eq_ignore_ascii_case("none")
                || word.eq_ignore_ascii_case("theme") =>
        {
            Order::GlowColor(None)
        }
        ("glow_color" | "glow", [_, _, _]) | ("glow_color" | "glow", [_, _, _, _]) => {
            Order::GlowColor(Some(parse_glow_linear(rest)?))
        }
        ("debug_light", []) => Order::DebugLight,
        ("pos", []) => Order::Pos,
        ("watch", []) => Order::Watch,
        ("status", words) => Order::Status(short_status(&words.join(" "))),
        ("map", _) => Order::Map(around()?),
        ("npc", _) => Order::Npc(around()?),
        ("geometry", _) => {
            let first = rest.first().and_then(|word| radius(word));
            let words = &rest[usize::from(first.is_some())..];
            Order::Geometry(first.unwrap_or(RADIUS), survey::Kinds::named(words)?)
        }
        ("picture", _) => {
            let (mut quality, mut force) = (Quality::Low, false);
            for word in rest {
                match word.to_ascii_lowercase().as_str() {
                    "low" => quality = Quality::Low,
                    "full" => quality = Quality::Full,
                    "force" => force = true,
                    _ => return None,
                }
            }
            Order::Picture { quality, force }
        }
        _ => return None,
    })
}

/// A status on one line, cut to what fits under a name.
fn short_status(text: &str) -> String {
    let plain = text
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c });
    plain.take(48).collect()
}

/// A point and a direction, in degrees as `setang` has them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub origin: Vec3,
    pub pitch: f32,
    pub yaw: f32,
}

impl Pose {
    pub fn new(origin: Vec3, [pitch, yaw]: [f32; 2]) -> Self {
        Self {
            origin,
            // Adding zero turns a negative zero into a plain one.
            pitch: pitch.clamp(-89., 89.) + 0.,
            yaw: (yaw + 180.).rem_euclid(360.) - 180.,
        }
    }

    /// From the same place toward a point.
    pub fn facing(self, point: Vec3) -> Self {
        let d = point - self.origin;
        if d.length_squared() < 1e-4 {
            return self;
        }
        let pitch = -d.z.atan2(d.truncate().length()).to_degrees();
        // Straight up and down keep the heading.
        let yaw = match d.truncate().length_squared() < 1e-4 {
            true => self.yaw,
            false => d.y.atan2(d.x).to_degrees(),
        };
        Self::new(self.origin, [pitch, yaw])
    }

    pub fn rotation(self) -> Quat {
        Quat::from_rotation_z(self.yaw.to_radians())
            * Quat::from_rotation_y(self.pitch.to_radians())
    }

    pub fn forward(self) -> Vec3 {
        self.rotation() * Vec3::X
    }

    /// Where the `index`th drone hovers around a player with this view. `room` tells how far it
    /// can go from the player's eye along a way (its direction, how far it wants to go): where
    /// that is not far enough to stay out of their face it takes the other side, or else hangs
    /// behind their shoulder.
    pub fn beside(self, index: usize, room: &dyn Fn(Vec3, f32) -> f32) -> Self {
        let level = Self::new(self.origin, [0., self.yaw]).rotation();
        // Alternately right and left, each pair farther out.
        let side = if index.is_multiple_of(2) { -1. } else { 1. };
        let out = 44. + 34. * (index / 2) as f32;
        let places = [
            Vec3::new(100., side * out, 6.),
            Vec3::new(100., -side * (out + 12.), 22.),
            Vec3::new(-70., side * out, 24.),
            // A passage no wider than the player.
            Vec3::new(-84. - 30. * (index / 2) as f32, side * 8., 26.),
        ];
        let mut best = (0., Vec3::ZERO);
        for way in places {
            let (along, length) = (level * way.normalize(), way.length());
            let far = room(along, length).clamp(0., length);
            if far > best.0 {
                best = (far, along);
            }
            if far >= ELBOW_ROOM {
                break;
            }
        }
        Self::new(self.origin + best.1 * best.0, [self.pitch, self.yaw])
    }
}

/// Nearer to the player's eye than this a body is in the way.
const ELBOW_ROOM: f32 = 70.;

/// How long the body takes to close most of the way to where it was sent, in seconds.
const LAG: f32 = 0.22;
/// Farther than this it appears there, trailing in over the last stretch.
const TRAIL: f32 = 700.;

/// Where the body is drawn. An order counts at once for what the drone sees; its body flies there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub pose: Pose,
    age: f32,
}

impl Body {
    fn new(pose: Pose) -> Self {
        Self { pose, age: 0. }
    }

    fn fly(&mut self, to: Pose, seconds: f32) {
        self.age = (self.age + seconds) % 600.;
        let share = 1. - (-seconds.max(0.) / LAG).exp();
        let away = (self.pose.origin - to.origin).clamp_length_max(TRAIL);
        let origin = to.origin + away * (1. - share);
        let turn = (to.yaw - self.pose.yaw + 180.).rem_euclid(360.) - 180.;
        let angles = [
            self.pose.pitch + (to.pitch - self.pose.pitch) * share,
            self.pose.yaw + turn * share,
        ];
        self.pose = Pose::new(origin, angles);
    }

    /// Its hovering, for the drawn body only.
    pub fn bob(&self) -> Vec3 {
        Vec3::Z * (self.age * 1.9).sin() * 2.5
    }
}

#[derive(Clone, Debug)]
pub struct Drone {
    pub name: String,
    pub theme: Theme,
    /// What it sees from.
    pub pose: Pose,
    pub body: Body,
    pub follow: bool,
    /// Set by its agent; empty for none.
    pub status: String,
    pub flashlight: bool,
    /// The sequence its model is in and for how long, in seconds.
    pub sequence: Option<(String, f32)>,
    /// Whether the drone pushes its target clear of solid world brushes.
    pub keep_clear: bool,
    /// Whether the city scanner's rear tail is shown (false = Portal-core look).
    pub tail: bool,
    /// Glowing eye mode on the front lens.
    pub eye: Eye,
    /// Radius scale for the front lens glow (default `1.0`).
    pub eye_size: f32,
    /// Optional custom linear shell tint (`None` uses `theme.tint()`).
    pub color: Option<[f32; 3]>,
    /// Optional custom linear tint for `$selfillum`-masked glow elements.
    pub glow_color: Option<[f32; 3]>,
    /// Made for one request: it goes when that ends.
    pub temporary: bool,
}

/// The place beside the player of a drone by its number.
pub type Place<'a> = &'a dyn Fn(usize) -> Pose;

/// The drones of this game, in the order they came.
#[derive(Default)]
pub struct Roster {
    pub drones: Vec<Drone>,
    /// The one whose view the player has.
    watched: Option<String>,
    /// The map changed under these drones, and they have not come to the player yet.
    away: bool,
}

impl Roster {
    pub fn get(&self, name: &str) -> Result<&Drone, String> {
        let found = self.drones.iter().find(|d| d.name == name);
        found.ok_or_else(|| self.absent(name))
    }

    pub fn get_mut(&mut self, name: &str) -> Result<&mut Drone, String> {
        let absent = self.absent(name);
        let found = self.drones.iter_mut().find(|d| d.name == name);
        found.ok_or(absent)
    }

    /// The drone an order without a name is for.
    pub fn only(&self) -> Result<&Drone, String> {
        match &self.drones[..] {
            [only] => Ok(only),
            [] => Err("no drone; drone spawn <name>".to_owned()),
            several => {
                let names: Vec<&str> = several.iter().map(|d| d.name.as_str()).collect();
                Err(format!("whose? there are {}", names.join(", ")))
            }
        }
    }

    fn absent(&self, name: &str) -> String {
        let names: Vec<&str> = self.drones.iter().map(|d| d.name.as_str()).collect();
        match names.is_empty() {
            true => format!("no drone {name}; drone spawn {name}"),
            false => format!("no drone {name}; there are {}", names.join(", ")),
        }
    }

    /// A new drone, at `at`, or else following the player; one of that name is sent there
    /// instead. `place` gives the place of a drone by its number.
    pub fn spawn(
        &mut self,
        (name, theme): (&str, Theme),
        at: Option<Vec3>,
        place: Place,
        temporary: bool,
    ) -> Result<Pose, String> {
        let index = self.drones.iter().position(|d| d.name == name);
        if index.is_none() && self.drones.len() >= LIMIT {
            return Err(format!("{LIMIT} drones is the most; drone remove <name>"));
        }
        let beside = place(index.unwrap_or(self.drones.len()));
        let pose = Pose {
            origin: at.unwrap_or(beside.origin),
            ..beside
        };
        match index {
            Some(i) => {
                let drone = &mut self.drones[i];
                (drone.theme, drone.pose, drone.follow) = (theme, pose, at.is_none());
            }
            None => self.drones.push(Drone {
                name: name.to_owned(),
                theme,
                pose,
                // It comes in from above.
                body: Body::new(Pose {
                    origin: pose.origin + Vec3::Z * 90.,
                    ..pose
                }),
                follow: at.is_none(),
                status: String::new(),
                flashlight: false,
                sequence: None,
                keep_clear: false,
                tail: false,
                eye: Eye::Theme,
                eye_size: 1.,
                color: None,
                glow_color: None,
                temporary,
            }),
        }
        Ok(pose)
    }

    pub fn remove(&mut self, which: impl Fn(&Drone) -> bool) -> Vec<String> {
        let gone: Vec<String> = (self.drones.iter().filter(|d| which(d)))
            .map(|d| d.name.clone())
            .collect();
        self.drones.retain(|d| !gone.contains(&d.name));
        self.watched.take_if(|name| gone.contains(name));
        gone
    }

    /// A frame of flight.
    pub fn fly(&mut self, place: Place, seconds: f32) {
        for (index, drone) in self.drones.iter_mut().enumerate() {
            if drone.follow {
                drone.pose = place(index);
            }
            drone.body.fly(drone.pose, seconds);
            if let Some((_, played)) = &mut drone.sequence {
                *played += seconds;
            }
        }
    }

    /// What the agent of `drone` is doing: its own status, or else the console's status line
    /// (`Claude: Thinking...`) if that speaks for it. Of several drones of an agent the one with
    /// just its name has the line, or the first.
    pub fn status<'a>(&'a self, drone: &'a Drone, line: Option<&'a str>) -> Option<String> {
        if !drone.status.is_empty() {
            return Some(drone.status.clone());
        }
        let (speaker, text) = line?.split_once(": ")?;
        let named = |d: &&Drone| d.name.eq_ignore_ascii_case(speaker);
        let theme = Theme::named(speaker);
        let of_agent = |d: &&Drone| Some(d.theme) == theme;
        let mut drones = self.drones.iter();
        let whose = drones
            .clone()
            .find(named)
            .or_else(|| drones.find(of_agent))?;
        (whose.name == drone.name).then(|| short_status(text))
    }

    /// The map changes. The drones of a running request go, the others will [`Self::arrive`].
    pub fn leave(&mut self) {
        self.remove(|d| d.temporary);
        self.watched = None;
        self.away = !self.drones.is_empty();
    }

    /// Once the new map runs, the drones come to the player there.
    pub fn arrive(&mut self, place: Place) {
        if !std::mem::take(&mut self.away) {
            return;
        }
        for (index, drone) in self.drones.iter_mut().enumerate() {
            drone.pose = place(index);
            drone.body = Body::new(drone.pose);
        }
    }

    pub fn watch(&mut self, name: Option<&str>) {
        self.watched = name.map(str::to_owned);
    }

    pub fn watched(&self) -> Option<&Drone> {
        let name = self.watched.as_deref()?;
        self.drones.iter().find(|d| d.name == name)
    }
}

/// The line that answers a command. Lengths and angles are told to a thousandth: a `f32` taken
/// into JSON grows ten digits that say nothing.
pub fn told(what: &str, value: serde_json::Value) -> String {
    format!("{PREFIX} {what} {}", short(value))
}

fn short(value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Number(n) if n.is_f64() => {
            let n = n.as_f64().unwrap_or_default();
            ((n * 1000.).round() / 1000.).into()
        }
        Value::Array(all) => all.into_iter().map(short).collect(),
        Value::Object(all) => all.into_iter().map(|(k, v)| (k, short(v))).collect(),
        other => other,
    }
}

/// The picture that is there, in what the console printed for `drone picture`; else what it said.
pub fn picture_file(printed: &str) -> Result<std::path::PathBuf, String> {
    let mut told = printed.lines().filter_map(|line| {
        let (_, value) = line.split_once(" picture ")?;
        serde_json::from_str::<serde_json::Value>(value).ok()
    });
    let there = |told: &serde_json::Value| told["done"] == true || told["unchanged"] == true;
    let path = told.rfind(there);
    let path = path.and_then(|told| told["path"].as_str().map(Into::into));
    path.ok_or_else(|| printed.trim().to_owned())
}

/// Half-size of the drone's scanner body for solid-brush clearance checks.
pub const BODY_RADIUS: f32 = 12.;

fn parse_toggle(word: &str) -> Option<bool> {
    match word.to_ascii_lowercase().as_str() {
        "1" | "on" | "true" => Some(true),
        "0" | "off" | "false" => Some(false),
        _ => None,
    }
}

fn parse_rgb_srgb(words: &[String]) -> Option<[f32; 3]> {
    let [r, g, b]: [u8; 3] = [
        words.first()?.parse().ok()?,
        words.get(1)?.parse().ok()?,
        words.get(2)?.parse().ok()?,
    ];
    Some([
        f32::from(r) / 255.,
        f32::from(g) / 255.,
        f32::from(b) / 255.,
    ])
}

fn parse_alpha(word: &str) -> Option<f32> {
    if let Ok(byte) = word.parse::<u8>() {
        return Some(f32::from(byte) / 255.);
    }
    word.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && (0. ..=1.).contains(v))
}

fn parse_rgba_srgb(words: &[String]) -> Option<[f32; 4]> {
    let [r, g, b] = parse_rgb_srgb(words)?;
    let a = match words.get(3) {
        Some(word) => parse_alpha(word)?,
        None => 1.,
    };
    Some([r, g, b, a])
}

fn parse_eye_size(word: &str) -> Option<f32> {
    if word.eq_ignore_ascii_case("default") || word.eq_ignore_ascii_case("theme") {
        return Some(1.);
    }
    word.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && (0.1..=4.).contains(v))
}

fn parse_rgba_tint(words: &[String]) -> Option<[f32; 3]> {
    let [r, g, b] = parse_rgb_srgb(words)?;
    let alpha = match words.get(3) {
        Some(word) => parse_alpha(word)?,
        None => 1.,
    };
    // Blend from untinted [1, 1, 1] at a = 0 to linear RGB at a = 255.
    let blend = |c: f32| 1. + (c.powf(2.2) - 1.) * alpha;
    Some([blend(r), blend(g), blend(b)])
}

fn parse_glow_linear(words: &[String]) -> Option<[f32; 3]> {
    let [r, g, b] = parse_rgb_srgb(words)?;
    let intensity = match words.get(3) {
        Some(word) => parse_alpha(word)?,
        None => 1.,
    };
    Some([
        r.powf(2.2) * intensity,
        g.powf(2.2) * intensity,
        b.powf(2.2) * intensity,
    ])
}

/// If `origin` (expanded by `radius`) overlaps any solid world brush, returns the nearest point
/// pushed clear of it (iterating up to 4 planes for corners, ceilings, and floors).
pub fn clear_of_brushes(world: &modkit_core::World, origin: Vec3, radius: f32) -> Option<Vec3> {
    const CONTENTS_SOLID: u32 = 1;
    let mut point = origin;
    let mut overlapped = false;
    for _ in 0..4 {
        let mut best_push = Vec3::ZERO;
        let mut best_depth = 0.0_f32;
        for brush in &world.brushes {
            if (brush.contents & CONTENTS_SOLID) == 0 || brush.planes.is_empty() {
                continue;
            }
            let mut shallowest = f32::NEG_INFINITY;
            let mut push_normal = Vec3::ZERO;
            let mut outside = false;
            for plane in &brush.planes {
                let d = plane.normal.dot(point) - plane.distance;
                if d >= radius {
                    outside = true;
                    break;
                }
                if d > shallowest {
                    shallowest = d;
                    push_normal = plane.normal;
                }
            }
            if !outside {
                let depth = radius - shallowest;
                if depth > best_depth {
                    best_depth = depth;
                    best_push = push_normal * (depth + 0.5);
                }
            }
        }
        if best_depth <= 0.0 {
            break;
        }
        overlapped = true;
        point += best_push;
    }
    overlapped.then_some(point)
}

/// The part of a drone's answers that says where it is.
pub fn place(drone: &Drone) -> serde_json::Value {
    let Pose { origin, pitch, yaw } = drone.pose;
    let tenth = crate::geometry::tenth;
    serde_json::json!({
        "name": drone.name, "agent": drone.theme, "origin": origin.to_array().map(tenth),
        "pitch": tenth(pitch), "yaw": tenth(yaw), "following": drone.follow,
        "keep_clear": drone.keep_clear, "tail": drone.tail, "temporary": drone.temporary,
        "flashlight": drone.flashlight,
    })
}

#[cfg(test)]
mod tests;
