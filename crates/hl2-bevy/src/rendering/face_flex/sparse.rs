//! Morph targets that hold only the deltas that exist. Bevy lays them out as a row of 48 bytes
//! for every vertex in every channel; of a face's rows about one in six moves anything, and
//! those only the position. The rows of a mesh carry a table instead, which Bevy uploads and
//! places like any other, and `source_morph.wesl` reads it in place of Bevy's vertex stage.
//!
//! The table counts in fours of 32-bit words from its start. First comes one word for every
//! vertex, where its entries begin, and one more for the end of the last; then the entries, by
//! vertex and channel: the delta and the channel's index. All zeros is a table without entries.
use bevy::{
    asset::{AssetId, Assets, Handle, uuid::Uuid},
    math::Vec3,
    mesh::morph::MorphAttributes,
    render::render_resource::RenderPipelineDescriptor,
    shader::{Shader, ShaderDefVal},
};

/// `specialize` cannot ask for an asset, so the vertex stage has a name of its own.
pub(crate) const MORPH_VERTEX: Uuid = Uuid::from_u128(0x5b0c_7e19_2f64_4d3a_9a86_c1d7_30e2_4f58);
const WORDS_IN_A_ROW: usize = size_of::<MorphAttributes>() / size_of::<u32>();

pub(super) struct Delta {
    pub(super) vertex: u32,
    pub(super) channel: u32,
    pub(super) position: Vec3,
}

/// The table of a mesh's deltas; those of one vertex and channel add up in the order given.
pub(super) fn table(vertex_count: usize, mut deltas: Vec<Delta>) -> Vec<MorphAttributes> {
    let place = |d: &Delta| (d.vertex, d.channel);
    deltas.sort_by_key(place);
    let header = (vertex_count + 1).next_multiple_of(4);
    let mut words =
        Vec::with_capacity((header + deltas.len() * 4).next_multiple_of(WORDS_IN_A_ROW));
    words.resize(header, 0);
    let mut started = 0;
    for same in deltas.chunk_by(|a, b| place(a) == place(b)) {
        let sum = same.iter().fold(Vec3::ZERO, |sum, d| sum + d.position);
        if sum == Vec3::ZERO {
            continue;
        }
        let here = (words.len() / 4) as u32;
        let vertex = same[0].vertex as usize;
        if started <= vertex {
            words[started..=vertex].fill(here);
            started = vertex + 1;
        }
        words.extend(sum.to_array().map(f32::to_bits));
        words.push(same[0].channel);
    }
    let end = (words.len() / 4) as u32;
    words[started..=vertex_count].fill(end);
    words.resize(words.len().next_multiple_of(WORDS_IN_A_ROW), 0);
    words.as_chunks().0.iter().map(row).collect()
}

fn row(words: &[u32; WORDS_IN_A_ROW]) -> MorphAttributes {
    let at = |i: usize| f32::from_bits(words[i]);
    let three = |i| Vec3::new(at(i), at(i + 1), at(i + 2));
    MorphAttributes {
        position: three(0),
        pad_a: at(3),
        normal: three(4),
        pad_b: at(7),
        tangent: three(8),
        pad_c: at(11),
    }
}

/// Adds the vertex stage to the app's shaders.
pub(crate) fn add_vertex_stage(app: &mut bevy::app::App) {
    let text = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/shaders/source_morph.wesl"
    ));
    let shader = Shader::from_wesl(text, "shaders/source_morph.wesl");
    app.world_mut()
        .resource_mut::<Assets<Shader>>()
        .insert(AssetId::Uuid { uuid: MORPH_VERTEX }, shader)
        .expect("a UUID always has a place");
}

/// The last step of a pipeline that may draw a face: its vertex stage, then the variant names.
pub(crate) fn finish_pipeline(descriptor: &mut RenderPipelineDescriptor) {
    let morphs = |def: &ShaderDefVal| matches!(def, ShaderDefVal::Bool(name, true) if name == "MORPH_TARGETS");
    if descriptor.vertex.shader_defs.iter().any(morphs) {
        descriptor.vertex.shader = Handle::Uuid(MORPH_VERTEX, Default::default());
    }
    crate::rendering::shader_variants::tag(descriptor);
}

/// The deltas of a vertex by channel, read as the vertex stage does.
#[cfg(test)]
pub(super) fn entries(table: &[MorphAttributes], vertex: usize) -> Vec<(usize, Vec3)> {
    let words: Vec<u32> = table
        .iter()
        .flat_map(|r| {
            let (p, n, t) = (r.position, r.normal, r.tangent);
            [
                p.x, p.y, p.z, r.pad_a, n.x, n.y, n.z, r.pad_b, t.x, t.y, t.z, r.pad_c,
            ]
        })
        .map(f32::to_bits)
        .collect();
    (words[vertex]..words[vertex + 1])
        .map(|four| {
            let entry = &words[four as usize * 4..][..4];
            let delta = [entry[0], entry[1], entry[2]].map(f32::from_bits);
            (entry[3] as usize, Vec3::from_array(delta))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delta(vertex: u32, channel: u32, x: f32) -> Delta {
        let position = Vec3::new(x, 0., -x);
        Delta {
            vertex,
            channel,
            position,
        }
    }

    #[test]
    fn a_table_gives_each_vertex_its_own_deltas_by_channel() {
        for vertex_count in 1..14usize {
            let last = vertex_count as u32 - 1;
            let deltas = vec![
                delta(last, 7, 1.),
                delta(last, 300, 2.),
                delta(last, 7, 0.5),
                delta(0, 1, 3.),
                delta(0, 0, 4.),
                delta(0, 5, 6.),
                delta(0, 5, -6.),
            ];
            let table = table(vertex_count, deltas);
            let found = |v| -> Vec<_> {
                let all = entries(&table, v).into_iter();
                all.map(|(channel, d)| (channel, d.x, d.z)).collect()
            };
            let first = [(0, 4., -4.), (1, 3., -3.)];
            let of_last = [(7, 1.5, -1.5), (300, 2., -2.)];
            if last == 0 {
                assert_eq!(found(0), [first, of_last].concat());
                continue;
            }
            assert_eq!(found(0), first);
            assert_eq!(found(last as usize), of_last);
            assert!((1..last as usize).all(|v| found(v).is_empty()));
        }
    }

    #[test]
    fn a_table_without_deltas_and_one_of_zeros_move_nothing() {
        for table in [table(5, Vec::new()), vec![MorphAttributes::default(); 5]] {
            assert!((0..5).all(|v| entries(&table, v).is_empty()));
        }
        assert_eq!(table(5, vec![delta(2, 0, 0.)]).len(), 1);
    }

    #[test]
    fn only_a_morphed_draw_gets_the_vertex_stage() {
        for morphed in [false, true] {
            let mut descriptor = RenderPipelineDescriptor::default();
            let before = descriptor.vertex.shader.clone();
            let def = ShaderDefVal::Bool("MORPH_TARGETS".into(), morphed);
            descriptor.vertex.shader_defs = vec!["SKINNED".into(), def];
            finish_pipeline(&mut descriptor);
            assert_eq!(descriptor.vertex.shader != before, morphed);
        }
    }
}
