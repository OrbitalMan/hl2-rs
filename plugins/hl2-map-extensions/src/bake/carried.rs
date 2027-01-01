//! The draft of a file after an edit: all its last finished light where that still holds, with
//! what the edit changes straight away (`edit`), and light of its own for the faces that are new.

use super::doors::{New, Numbers, Open, Solved};
use super::edit::{Change, Grid, Held, changes};
use super::keep::{Baked, Faces, Handing, Past};
use super::layers::{Circuit, Key, Layer};
use super::page::{Normals, Slot, Texel};
use super::relight::{self, Edits, Was};
use super::scene;
use super::supply::Place;
use super::work::{Gathered, Work};
use super::{Gather, LOOKS, Lit, handed, in_parallel, inputs, looks, packed, settle};
use glam::{Vec2, Vec3};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

mod models;
pub(super) use models::Stays;

/// The number and the texels that a new face had in the last bake, if it was there.
type Had = Option<(usize, Range<usize>)>;

/// So many new texels are soon lit with all their looks; more get few.
const FEW: usize = 2048;
const COARSE_LOOKS: usize = 32;

/// The styles that the layers of the last bake have now.
#[derive(Default)]
pub(super) struct Styles(BTreeMap<u16, u16>);

impl Styles {
    fn new(last: Option<&Past>, numbers: &mut Numbers) -> Self {
        let given = last.map(|last| {
            let light = &last.light;
            light
                .faces
                .record
                .numbers()
                .iter()
                .chain(&light.models.numbers)
        });
        let given = given.into_iter().flatten();
        Self(
            given
                .map(|(key, style)| (*style, numbers.style(*key)))
                .collect(),
        )
    }

    pub(super) fn now(&self, style: u16) -> u16 {
        self.0.get(&style).copied().unwrap_or(style)
    }
}

/// A new face's texels.
struct On<'a>(&'a Slot);

impl Grid for On<'_> {
    fn size(&self) -> (usize, usize) {
        self.0.luxels
    }
    fn place(&self, texel: usize, by: Vec2) -> Vec3 {
        let across = self.0.luxels.0;
        self.0.point((texel % across, texel / across), by)
    }
    fn normals(&self, _: usize) -> Normals {
        self.0.normals
    }
}

/// The new faces that the last bake had too, with their light after the edit.
struct Carried {
    /// What each face has; `None`: it is new.
    held: Vec<Option<Held>>,
    /// The texels' numbers in the last bake, and what changes of each.
    from: Vec<Option<usize>>,
    changes: Vec<Change>,
    handing: Handing,
}

impl Carried {
    /// What a texel now hands on of the light of a layer, of which it handed on what `last` says.
    fn handed(&self, n: usize, key: Key, last: &[Vec3]) -> Option<Vec3> {
        let light = last.get(self.from[n]?).copied().unwrap_or_default();
        Some(self.changes[n].of(key, [light; 4])[0])
    }

    /// Has the faces that were there hand on with doors open what they did.
    fn open(&self, now: &mut Solved, last: &Solved, of: u16) {
        // Two doors that only these have light through.
        for (open, _) in &last.open {
            if !now.open.iter().any(|(own, _)| own == open) {
                now.open.push((*open, Vec::new()));
            }
        }
        for (open, light) in &mut now.open {
            let had = last.open.iter().find(|(own, _)| own == open);
            let had = had.map_or(&[][..], |(_, light)| light);
            let key = Key { of, open: *open };
            for n in 0..self.from.len() {
                let Some(handed) = self.handed(n, key, had) else {
                    continue;
                };
                if light.is_empty() && handed != Vec3::ZERO {
                    light.resize(self.from.len(), Vec3::ZERO);
                }
                if let Some(light) = light.get_mut(n) {
                    *light = handed;
                }
            }
        }
    }
}

impl Carried {
    /// What the faces hand on when none is new, still without what comes through doors.
    fn as_they_were(&self) -> Handed {
        let closed = |solved: &Solved, of: u16| Solved {
            shut: (0..self.from.len())
                .map(|n| {
                    let key = Key { of, open: Open::NO };
                    self.handed(n, key, &solved.shut).unwrap_or_default()
                })
                .collect(),
            open: (solved.open.iter().map(|(open, _)| (*open, Vec::new()))).collect(),
            faint: solved.faint.clone(),
        };
        let bounced = in_parallel(&self.handing.bounced, |circuit| Circuit {
            light: Arc::new(closed(&circuit.light, circuit.style)),
            ..*circuit
        });
        Handed {
            plain: Vec::new(),
            solved: closed(&self.handing.solved, 0),
            bounced,
        }
    }
}

/// What all new faces hand on, for models and rooms' samples.
struct Handed {
    plain: Vec<Vec3>,
    solved: Solved,
    bounced: Vec<Circuit>,
}

impl Work<'_> {
    /// The draft of a file whose `last` bake is known, or that adds only a little to the map.
    /// `None`: too much is another.
    pub(super) fn edited(&self, place: Place, last: Option<&Past>) -> Option<Baked> {
        if last.is_none() && place.new.1 > FEW {
            return None;
        }
        let (world, before) = (self.world, self.before);
        let (was, mut gather) = std::thread::scope(|scope| {
            let was = scope.spawn(|| Was::new(world, before, self.props()));
            let gather = self.gather(&self.shape(), LOOKS);
            (was.join().expect("as the other"), gather)
        });
        let of = last.map(|last| &*last.light.faces);
        let had = self.known(&gather, of);
        let new = self.slots.iter().zip(&had).filter(|(_, had)| had.is_none());
        if new.map(|(slot, _)| slot.texels()).sum::<usize>() > FEW {
            gather.looks = looks(COARSE_LOOKS);
        }
        let rest = inputs::rest(world, before, gather.sky);
        let edits = relight::edits(world, (before, was), &gather, (of, rest))?;
        let mut numbers = Numbers::of(world);
        let styles = Styles::new(last, &mut numbers);
        let carried = self.carried((&gather, &edits), (of, had), (&styles, &mut numbers));
        let (new, layers, hands) = self.with_new(&gather, carried, &mut numbers);
        let old = relight::edited(world, (&gather, &edits), (of, &styles), &mut numbers);
        let stays = last.map(|last| self.models_that_stay(last, &edits, &styles));
        let stays = stays.unwrap_or_default();
        let what = edits.since.map(|edit| edit.what);
        let another = |room| what.as_ref().is_some_and(|what| what.hands_on(room));
        let since = of.filter(|_| what.is_some());
        let since = since.map(|last| (&last.samples, &another as handed::Another));
        let samples = gather.of_lamps(before, |lamps| lamps.handed_to_samples(world, since));
        let from = (&hands.plain[..], &hands.solved, &hands.bounced[..]);
        let models = self.lit_models(&mut gather, (from, &stays), numbers);
        let faces = Faces {
            new: packed::Texels(new),
            layers,
            old,
            samples: samples.unwrap_or_default(),
            faint: hands.solved.faint,
            ..Faces::default()
        };
        Some(Baked {
            place,
            faces: Arc::new(faces),
            models: Arc::new(models),
        })
    }

    /// What each new face had.
    fn known(&self, gather: &Gather, last: Option<&Faces>) -> Vec<Had> {
        let known: HashMap<_, _> = last.map(|last| last.record.new_faces()).unwrap_or_default();
        let had = |slot: &Slot| {
            let had = known.get(&slot.sum(self.world, &gather.scene)).cloned();
            had.filter(|(_, texels)| texels.len() == slot.texels())
        };
        self.slots.iter().map(had).collect()
    }

    fn carried(
        &self,
        (gather, edits): (&Gather, &Edits),
        (last, had): (Option<&Faces>, Vec<Had>),
        (styles, numbers): (&Styles, &mut Numbers),
    ) -> Carried {
        let faces: Vec<On> = self.slots.iter().map(On).collect();
        let all: Vec<_> = self.slots.iter().zip(&had).collect();
        let reached = gather.crew.each(&all, |(slot, had)| {
            let edit = edits.since.as_ref().filter(|_| had.is_some())?;
            edit.reached(&slot.extent(&self.world.surfaces[slot.surface]), |_| true)
        });
        let changes = changes(&faces, &reached, gather);
        let mut carried = Carried {
            held: Vec::new(),
            from: Vec::new(),
            changes: Vec::new(),
            handing: last.map_or_else(Handing::default, |last| {
                packed::whole(&last.handing).expect("packed by `faces`")
            }),
        };
        for ((slot, had), mut changes) in all.into_iter().zip(changes) {
            let held = last.zip(had.as_ref()).map(|(last, (face, texels))| {
                let layers = last.layers[*face].iter().map(|layer| Layer {
                    style: styles.now(layer.style),
                    light: layer.light.clone(),
                });
                let mut held = Held {
                    plain: last.new.0[texels.clone()].to_vec(),
                    layers: layers.collect(),
                };
                if !changes.is_empty() {
                    held.take(&changes, (slot.luxels, true), numbers);
                }
                held
            });
            carried.held.push(held);
            let from = |n: usize| had.as_ref().map(|(_, texels)| texels.start + n);
            carried.from.extend((0..slot.texels()).map(from));
            changes.resize_with(slot.texels(), Change::default);
            carried.changes.extend(changes);
        }
        carried
    }

    /// All new faces' light and layers, and what they hand on: of those that were not there, lit
    /// now, and of the others as it is `carried`.
    fn with_new(
        &self,
        gather: &Gather,
        mut carried: Carried,
        numbers: &mut Numbers,
    ) -> (Vec<Texel>, Vec<Vec<Layer>>, Handed) {
        let held = std::mem::take(&mut carried.held);
        let (mut light, mut layers) = (Vec::new(), Vec::new());
        let (lit, mut hands) = match held.iter().all(Option::is_some) {
            true => (Vec::new(), carried.as_they_were()),
            false => self.passed_on(gather, (&held, &carried)),
        };
        carried.open(&mut hands.solved, &carried.handing.solved, 0);
        hands.bounced = in_parallel(&hands.bounced, |circuit| {
            let mut circuit = circuit.clone();
            let mut had = carried.handing.bounced.iter();
            if let Some(had) = had.find(|had| had.style == circuit.style) {
                let light = Arc::make_mut(&mut circuit.light);
                carried.open(light, &had.light, circuit.style);
            }
            circuit
        });
        for (slot, held) in self.slots.iter().zip(held) {
            let held = held.unwrap_or_else(|| {
                let own = &lit[slot.first..][..slot.texels()];
                self.lit_face((gather, slot), own, &hands, numbers)
            });
            let shines = scene::shines(&self.world.surfaces[slot.surface]);
            let shown = held
                .plain
                .iter()
                .map(|light| scene::shown(light[0], shines));
            hands.plain.extend(shown);
            light.extend(held.plain);
            layers.push(held.layers);
        }
        (light, layers, hands)
    }

    /// What comes to the texels of the faces that are new, and what all hand on then. Those with
    /// light that is `held` hand on that.
    fn passed_on(
        &self,
        gather: &Gather,
        (held, carried): (&[Option<Held>], &Carried),
    ) -> (Vec<Lit>, Handed) {
        let given = |n: usize, at: usize| {
            let (held, slot) = (held[n].as_ref()?, &self.slots[n]);
            let shines = scene::shines(&self.world.surfaces[slot.surface]);
            let circuits = carried.handing.bounced.iter().filter_map(|circuit| {
                let key = Key {
                    of: circuit.style,
                    open: Open::NO,
                };
                let light = carried.handed(slot.first + at, key, &circuit.light.shut)?;
                (light != Vec3::ZERO).then_some((key, [light; 4]))
            });
            Some(Lit {
                settled: [scene::shown(held.plain[at][0], shines); 4],
                switched: circuits.collect(),
                ..Lit::default()
            })
        };
        let Gathered {
            lit, mut shines, ..
        } = self.gathered_but(gather, None, &given);
        // What is known is what they show already.
        let known = shines.iter_mut().zip(&carried.from);
        known.for_each(|(own, from)| *own = own.filter(|_| from.is_none()));
        let plain = settle(&lit, &shines, gather);
        let new = New::of(&lit, &shines, gather.scene.doors());
        let hands = Handed {
            plain: Vec::new(),
            solved: gather.solved_of(&new, plain, 0),
            bounced: gather.circuits(&new, None),
        };
        (lit, hands)
    }

    /// The whole light of a new face, from what the others hand on.
    fn lit_face(
        &self,
        (gather, slot): (&Gather, &Slot),
        lit: &[Lit],
        Handed {
            solved, bounced, ..
        }: &Handed,
        numbers: &mut Numbers,
    ) -> Held {
        let all = gather.crew.each(lit, |lit| {
            let parts = gather.layers_of(lit, &slot.normals, solved, bounced);
            (gather.finish(lit, &slot.normals, &solved.shut), parts)
        });
        let (mut plain, parts): (Vec<Texel>, Vec<_>) = all.into_iter().unzip();
        slot.uncovered(lit, &mut plain);
        let layers = slot.layered((lit, &plain, &parts), numbers);
        Held { plain, layers }
    }
}
