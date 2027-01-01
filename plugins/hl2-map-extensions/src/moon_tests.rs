//! The installed Station 02 under a style with a sun of its own.

use crate::bake::page::sample;
use crate::bake::{Missing, Name, Supply, from_nothing};
use crate::night_tests::build;
use crate::station_tests::{installed_files, installed_station};
use crate::{DESCRIPTORS, Library, MAPS, MapExtensions, styles::DEFAULT};
use glam::{Vec2, Vec3};
use modkit_core::World;
use std::fmt::Write;
use std::hash::{DefaultHasher, Hasher};
use std::sync::Arc;

/// Everything of a world as one number.
struct Whole(DefaultHasher);

impl Write for Whole {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0.write(text.as_bytes());
        Ok(())
    }
}

#[test]
#[ignore = "needs the owned installation; prints a number to compare two builds by"]
fn owned_station_default_as_a_number() {
    let extensions = MapExtensions::of(Library::parse(DESCRIPTORS, MAPS).unwrap());
    let world = build(&extensions, MAPS[0], DEFAULT);
    let mut whole = Whole(DefaultHasher::new());
    write!(whole, "{world:?}").unwrap();
    eprintln!("default: {:016x}", whole.0.finish());
}

/// The installed station with its light made from nothing under its own sun.
fn anew() -> World {
    let mut world = installed_station().clone();
    let lighting = Arc::make_mut(world.lighting.as_mut().unwrap());
    for sample in &mut lighting.ambient {
        sample.cube = [Vec3::ZERO; 6];
    }
    let (bakes, none) = Default::default();
    let mut supply = Supply::new(&bakes, &none, Missing::Bake);
    let start = std::time::Instant::now();
    from_nothing(
        &mut world,
        installed_files(),
        (&mut supply, &Name::default()),
    );
    eprintln!("from nothing: {} ms", start.elapsed().as_millis());
    world
}

/// The middle of each lit triangle with the light there in two worlds.
fn lit(a: &World, b: &World) -> Vec<(Vec3, String, [f32; 2])> {
    let mut all = Vec::new();
    for s in a.surfaces.iter().filter(|s| !s.background) {
        let Some(page) = s.lightmap else { continue };
        for t in s.indices.as_chunks::<3>().0 {
            let v = t.map(|i| &s.vertices[i as usize]);
            for w in [
                [1. / 3.; 3],
                [0.6, 0.2, 0.2],
                [0.2, 0.6, 0.2],
                [0.2, 0.2, 0.6],
            ] {
                let p = (0..3).map(|i| v[i].position * w[i]).sum::<Vec3>();
                let uv = (0..3).map(|i| v[i].light_uv * w[i]).sum::<Vec2>();
                let of = |w: &World| sample(&w.lightmaps[page], uv).max_element();
                all.push((p, s.material.clone(), [of(a), of(b)]));
            }
        }
    }
    all
}

const PLACES: [(&str, [f32; 3], [f32; 3]); 4] = [
    ("lobby", [-3520., -2300., -20.], [-3160., -1800., 400.]),
    ("hall", [-4100., -2600., -20.], [-3530., -1500., 520.]),
    ("plaza", [-3100., -2700., -30.], [-1000., -700., 200.]),
    ("streets", [-6000., -5600., -60.], [-1000., -2800., 200.]),
];

#[test]
#[ignore = "needs the owned installation; prints how near the light from nothing comes to the compiled"]
fn owned_station_by_its_own_sun() {
    let (was, now) = (installed_station(), anew());
    let all = lit(was, &now);
    for (name, lo, hi) in PLACES {
        let inside = |p: Vec3| p.cmpge(lo.into()).all() && p.cmple(hi.into()).all();
        let here = all.iter().filter(|(p, _, l)| inside(*p) && l[0] > 0.01);
        let mut here: Vec<_> = here.map(|(p, m, l)| (l[1] / l[0], *p, m, *l)).collect();
        here.sort_by(|a, b| a.0.total_cmp(&b.0));
        let at = |part: f32| here[((here.len() - 1) as f32 * part) as usize].0;
        eprintln!(
            "{name}: {} points, ratio {:.2} {:.2} {:.2} {:.2} {:.2}",
            here.len(),
            at(0.1),
            at(0.25),
            at(0.5),
            at(0.75),
            at(0.9)
        );
        if name == "lobby" {
            for (ratio, p, m, l) in here.iter().step_by((here.len() / 30).max(1)) {
                eprintln!(
                    "  {ratio:.2} at {} {m} {:.3} -> {:.3}",
                    p.round(),
                    l[0],
                    l[1]
                );
            }
        }
    }
    let samples = |w: &World| w.lighting.as_ref().unwrap().ambient.clone();
    let sum = |c: &[Vec3; 6]| c.iter().map(|f| f.element_sum()).sum::<f32>();
    let (a, b) = (samples(was), samples(&now));
    let mut ratios: Vec<f32> = a
        .iter()
        .zip(&b)
        .filter(|(a, _)| sum(&a.cube) > 0.05)
        .map(|(a, b)| sum(&b.cube) / sum(&a.cube))
        .collect();
    ratios.sort_by(f32::total_cmp);
    let at = |part: f32| ratios[((ratios.len() - 1) as f32 * part) as usize];
    eprintln!(
        "samples {}: {:.2} {:.2} {:.2} {:.2} {:.2}",
        ratios.len(),
        at(0.1),
        at(0.25),
        at(0.5),
        at(0.75),
        at(0.9)
    );
}

#[test]
#[ignore = "needs the owned installation; prints how long the light of the night takes"]
fn owned_station_night_times() {
    for missing in [Missing::Draft, Missing::Bake] {
        let files = installed_files();
        let library = crate::Library::parse(crate::DESCRIPTORS, crate::MAPS).unwrap();
        let library = library.using("night").unwrap();
        let (bakes, none) = Default::default();
        let mut supply = Supply::new(&bakes, &none, missing);
        let mut world = installed_station().clone();
        let start = std::time::Instant::now();
        library.apply(
            ("hl2", "d1_trainstation_02"),
            &mut world,
            (&mut supply, files),
        );
        eprintln!("night, {missing:?}: {} ms", start.elapsed().as_millis());
    }
}
