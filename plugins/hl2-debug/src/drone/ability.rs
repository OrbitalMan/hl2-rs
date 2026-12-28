//! What a drone can do besides flying and looking: listen, speak, move its model, light the way.
//! The words of those commands and how their answers read; `crate::bevy::drones` does them.
use super::{Command, PLAYER, numbers, usage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How far `listen` hears without a radius, in units.
const EARSHOT: f32 = 1024.;
/// How long it listens without a number of seconds, and at most.
const SECONDS: f32 = 10.;
const LONGEST: f32 = 600.;
/// An agent's console waits 30 seconds for an answer; the last line has to come before that.
pub const AGENT_SECONDS: f32 = 25.;
/// Most recent sounds told, and most live ones: an agent's answer is cut at 12 KB.
pub const RECENT: usize = 15;
pub const LIVE: usize = 200;
pub const AGENT_LIVE: usize = 30;
/// Most sounds offered for one that is not there.
const CLOSE: usize = 15;
/// Most sounds one `say` strings together.
const LINE: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ability {
    /// The sounds within `radius` of its point of view; without `seconds` only the recent ones.
    Listen {
        radius: f32,
        seconds: Option<f32>,
    },
    /// Installed sounds, one after another.
    Say(Vec<String>),
    /// A sequence of its model; `None` lists them.
    Anim(Option<String>),
    Flashlight(bool),
}

/// The word that ends a sequence.
pub const REST: &str = "off";

fn within(word: &str, most: f32) -> Option<f32> {
    word.parse().ok().filter(|v| (1. ..=most).contains(v))
}

fn listen(words: &[&str]) -> Option<Ability> {
    let radius = |word: &str| within(word, super::FARTHEST);
    let (radius, seconds) = match words {
        ["recent"] => (EARSHOT, None),
        ["recent", far] => (radius(far)?, None),
        [] => (EARSHOT, Some(SECONDS)),
        [far] => (radius(far)?, Some(SECONDS)),
        [far, long] => (radius(far)?, Some(within(long, LONGEST)?)),
        _ => return None,
    };
    Some(Ability::Listen { radius, seconds })
}

/// The command, if `verb` is one of these. `listen` and `flashlight` need no name (an empty one
/// here) while there is one drone.
pub fn parse(verb: &str, words: &[String]) -> Option<Result<Command, String>> {
    let lower: Vec<String> = words.iter().map(|w| w.to_ascii_lowercase()).collect();
    let lower: Vec<&str> = lower.iter().map(String::as_str).collect();
    let is_number = |word: &str| word.parse::<f32>().is_ok();
    let (name, ability) = match (verb, &lower[..]) {
        ("listen", [name, rest @ ..]) if !is_number(name) && *name != "recent" => {
            (*name, listen(rest))
        }
        ("listen", rest) => ("", listen(rest)),
        ("flashlight", [name, on]) => (*name, switch(on)),
        ("flashlight", [on]) => ("", switch(on)),
        ("say", [name, _, ..]) if words.len() <= LINE + 1 => {
            (*name, Some(Ability::Say(words[1..].to_vec())))
        }
        ("anim", [name]) => (*name, Some(Ability::Anim(None))),
        ("anim", [name, sequence]) => (*name, Some(Ability::Anim(Some((*sequence).to_owned())))),
        ("flashlight" | "say" | "anim", _) => ("", None),
        _ => return None,
    };
    let ears = matches!(ability, Some(Ability::Listen { .. }));
    Some(match ability {
        Some(_) if name == PLAYER && !ears => Err(format!("{verb} needs a drone")),
        Some(ability) => Ok(Command::Ability(name.to_owned(), ability)),
        None => Err(usage(verb)),
    })
}

fn switch(word: &str) -> Option<Ability> {
    let [on] = numbers::<1>(&[word.to_owned()])?;
    (on == 0. || on == 1.).then_some(Ability::Flashlight(on == 1.))
}

/// A caption without its marks (`<clr:...>`, `<sfx>`, `<cr>`).
pub fn plain(caption: &str) -> String {
    let mut out = String::new();
    let mut rest = caption;
    while let Some((text, after)) = rest.split_once('<') {
        out.push_str(text);
        let Some((mark, after)) = after.split_once('>') else {
            rest = "";
            break;
        };
        if mark.eq_ignore_ascii_case("cr") {
            out.push(' ');
        }
        rest = after;
    }
    out.push_str(rest);
    out.trim().to_owned()
}

/// Texts of the installed captions by sound name.
pub type Captions<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The sounds closest to `asked`, by words of their names and of what is said in them.
pub fn close<'a>(
    asked: &str,
    names: impl Iterator<Item = &'a str>,
    captions: Captions,
) -> Vec<Value> {
    let asked = asked.to_lowercase();
    let word = |c: char| !c.is_alphanumeric();
    let words: Vec<&str> = asked.split(word).filter(|w| !w.is_empty()).collect();
    let mut found: Vec<_> = names
        .filter_map(|name| {
            let caption = captions(name).unwrap_or_default();
            let said = caption.to_lowercase();
            let hits = |text: &str| words.iter().filter(|w| text.contains(**w)).count();
            let (named, said) = (hits(name), hits(&said));
            let best = named.max(said);
            (best > 0).then(|| {
                (
                    words.len() - best,
                    name.len() + caption.len(),
                    name,
                    caption,
                )
            })
        })
        .collect();
    found.sort_unstable();
    // Fewer words than the best ones have is noise.
    let best = found.first().map(|f| f.0);
    let found = found.into_iter().take_while(|f| Some(f.0) == best);
    let told = found.take(CLOSE).map(|(_, _, name, caption)| {
        let mut told = json!({"sound": name});
        if !caption.is_empty() {
            told["caption"] = caption.into();
        }
        told
    });
    told.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(line: &str) -> Result<(String, Ability), String> {
        let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        match super::super::parse(&words)? {
            Command::Ability(name, ability) => Ok((name, ability)),
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn every_ability_reads_its_arguments_and_refuses_others() {
        let listen = |name: &str, radius, seconds| {
            Ok((name.to_owned(), Ability::Listen { radius, seconds }))
        };
        assert_eq!(of("listen"), listen("", EARSHOT, Some(SECONDS)));
        assert_eq!(
            of("listen Claude"),
            listen("claude", EARSHOT, Some(SECONDS))
        );
        assert_eq!(of("listen 300 5"), listen("", 300., Some(5.)));
        assert_eq!(
            of("listen player 300"),
            listen("player", 300., Some(SECONDS))
        );
        assert_eq!(of("listen recent"), listen("", EARSHOT, None));
        assert_eq!(of("listen claude recent 90"), listen("claude", 90., None));
        let say = Ability::Say(vec!["NPC_CScanner.Shoot".into(), "vo/a.wav".into()]);
        let said = of("say claude NPC_CScanner.Shoot vo/a.wav");
        assert_eq!(said, Ok(("claude".into(), say)));
        assert_eq!(
            of("anim claude"),
            Ok(("claude".into(), Ability::Anim(None)))
        );
        let flare = Ability::Anim(Some("flare".into()));
        assert_eq!(of("anim claude Flare"), Ok(("claude".into(), flare)));
        assert_eq!(
            of("flashlight 1"),
            Ok((String::new(), Ability::Flashlight(true)))
        );
        let off = Ability::Flashlight(false);
        assert_eq!(of("flashlight claude 0"), Ok(("claude".into(), off)));
        for wrong in [
            "listen claude 0",
            "listen claude 100 9999",
            "listen claude 100 5 5",
            "say",
            "say claude",
            "say player NPC_CScanner.Shoot",
            "anim",
            "anim claude flare retract",
            "flashlight",
            "flashlight claude",
            "flashlight claude 2",
            "flashlight player 1",
        ] {
            assert!(of(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn captions_are_told_without_their_marks() {
        let marked = "<clr:255,1,2><I>Overwatch:<I><cr>Hold <sfx>it";
        assert_eq!(plain(marked), "Overwatch: Hold it");
        assert_eq!(plain("no end <clr"), "no end");
    }

    #[test]
    fn a_wrong_sound_offers_those_named_or_saying_so() {
        let names = [
            "door.move",
            "npc_citizen.hi01",
            "npc_citizen.startle02",
            "npc_scanner.hi",
        ];
        let captions = |name: &str| (name == "npc_citizen.startle02").then(|| "Oh, hi!".to_owned());
        let sounds = |asked: &str| -> Vec<String> {
            let close = close(asked, names.into_iter(), &captions);
            let name = |told: &Value| told["sound"].as_str().unwrap().to_owned();
            close.iter().map(name).collect()
        };
        assert_eq!(sounds("oh hi"), ["npc_citizen.startle02"]);
        assert_eq!(sounds("NPC_Scanner.Hello"), ["npc_scanner.hi"]);
        assert_eq!(sounds("scanner door").len(), 2);
        assert!(sounds("zebra").is_empty());
    }
}
