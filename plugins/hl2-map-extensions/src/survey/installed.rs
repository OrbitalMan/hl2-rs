//! Surveys of installed maps: read when asked for, and kept in a file (`store`) until the map or
//! the generator changes.

use super::{Looks, Picture, Survey, VERSION, store, survey, windows};
use glam::Vec3;
use source_assets::{bsp::Bsp, models, vpk::Vfs, vtf};
use std::path::Path;

/// Glass is where a texture's alpha is below this.
const GLASS: u8 = 128;
/// Cells a texture is looked at in for something drawn on it, and how much one differs from the
/// others of its row.
const CELLS: usize = 32;
const DIFFERS: f32 = 26.;

pub(super) struct Installed<'a>(pub &'a Vfs);

impl Installed<'_> {
    fn read(&self, material: &str) -> Option<Picture> {
        let value = |key| self.0.material_value(material, key).ok().flatten();
        let on = |key| value(key).is_some_and(|v| v.trim() != "0");
        let base = self.0.base_texture(material).ok()??;
        let base = base
            .trim_start_matches("materials/")
            .trim_end_matches(".vtf");
        let masked = on("$basealphaenvmapmask");
        // The walls whose pictures hold whole storeys; anything else is a plain surface.
        let templated = material.contains("template");
        if !masked && !templated {
            return None;
        }
        let data = self.0.read(&format!("materials/{base}.vtf")).ok()??;
        let image = vtf::decode(&data, 1024).ok()?;
        let size = [image.width, image.height].map(usize::from);
        let texels = image.rgba.as_chunks::<4>().0;
        let glass: Vec<bool> = texels.iter().map(|t| t[3] < GLASS).collect();
        let windows = match masked {
            true => windows(size, &glass),
            false => Vec::new(),
        };
        let unsure = windows.is_empty() && templated && busy(size, texels);
        Some(Picture { windows, unsure })
    }
}

/// Whether a picture has a dark or bright patch in it: a wall looks the same all along a row.
fn busy([width, height]: [usize; 2], texels: &[[u8; 4]]) -> bool {
    let (w, h) = ((width / CELLS).max(1), (height / CELLS).max(1));
    let light = |x: usize, y: usize| {
        let cell = (0..h).flat_map(|v| (0..w).map(move |u| (y * h + v) * width + x * w + u));
        let sum: u32 = { cell }
            .map(|i| texels[i][..3].iter().map(|c| u32::from(*c)).sum::<u32>())
            .sum();
        sum as f32 / (3 * w * h) as f32
    };
    let (across, down) = (width / w, height / h);
    let mut odd = 0;
    for y in 0..down {
        let row: Vec<f32> = (0..across).map(|x| light(x, y)).collect();
        let mut sorted = row.clone();
        sorted.sort_by(f32::total_cmp);
        let usual = sorted[across / 2];
        odd += row.iter().filter(|v| (*v - usual).abs() > DIFFERS).count();
    }
    odd * 25 >= across * down
}

impl Looks for Installed<'_> {
    fn picture(&self, material: &str) -> Picture {
        self.read(material).unwrap_or_default()
    }
    fn model(&self, model: &str) -> Option<(Vec3, Vec3)> {
        models::read_hull(self.0, model).ok()
    }
}

/// A survey as JSON with a building to a line, so that a search finds it whole.
fn text(survey: &Survey) -> serde_json::Result<String> {
    let head = Survey {
        buildings: Vec::new(),
        ..survey.clone()
    };
    let head = serde_json::to_string(&head)?;
    let buildings = format!("\"buildings\":{}", store::lines(&survey.buildings)?);
    Ok(head.replace("\"buildings\":[]", &buildings) + "\n")
}

/// Tells one map file from another, the same way on every machine (FNV-1a over its words).
fn known_by(data: &[u8]) -> String {
    let (words, rest) = data.as_chunks::<8>();
    let words = words.iter().map(|w| u64::from_le_bytes(*w));
    let all = words.chain(rest.iter().map(|b| u64::from(*b)));
    let hash = all.fold(0xcbf2_9ce4_8422_2325_u64, |hash, word| {
        (hash ^ word).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// The survey of an installed map with what was measured besides. The one kept in `folder`, or
/// built in, is used if it is of this map file and generator. Else the map is measured: that is
/// kept if there was none or `anew` asks for it, and else only used now, as others may share the
/// file.
pub fn of(
    vfs: &Vfs,
    folder: &Path,
    (game, map): (&str, &str),
    anew: bool,
) -> Result<Survey, String> {
    let map = map.to_ascii_lowercase();
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if map.is_empty() || !map.chars().all(plain) {
        return Err(format!("{map} is no name of a map"));
    }
    let data = vfs.read(&format!("maps/{map}.bsp"));
    let data = data.map_err(|e| e.to_string())?;
    let data = data.ok_or_else(|| format!("{map} is not installed"))?;
    let source = known_by(&data);
    let own = store::Measured::of(folder, game, &map)?;
    let kept = store::generated(folder, game, &map)?;
    let there = kept.is_some();
    let same = |s: &Survey| s.version == VERSION && s.source == source;
    if let Some(kept) = kept.filter(|s| !anew && same(s)) {
        return Ok(kept.with(own));
    }
    let bsp = Bsp::parse(&data).map_err(|e| format!("{map}: {e:#}"))?;
    let world = bsp.world(&map).map_err(|e| format!("{map}: {e:#}"))?;
    let mut survey = Survey {
        game: game.to_owned(),
        source,
        ..survey(&world, &Installed(vfs))
    };
    if anew || !there {
        let text = text(&survey).map_err(|e| e.to_string())?;
        store::write(&store::file(folder, game, &map), &text)?;
    } else {
        let note = "the kept template is of another map file or generator, so this was measured now and not kept: map_template <map> anew keeps it";
        survey.notes.push(note.into());
    }
    Ok(survey.with(own))
}
