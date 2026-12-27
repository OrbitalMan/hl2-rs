//! Uploads the textures of a new map together (O49). Bevy uploads one texture at a time, and wgpu
//! gives every mip level of every layer a staging buffer of its own: thousands for a map, while
//! the meshes wait for the same queue. `upload` runs just before Bevy prepares its images, writes
//! a large batch into a few staging buffers on all cores and hands Bevy the finished textures.
use bevy::{
    asset::AssetId,
    ecs::{
        schedule::IntoScheduleConfigs,
        system::{Res, ResMut},
    },
    image::{Image, ImageSampler},
    render::{
        Render, RenderApp, RenderSystems,
        render_asset::{ExtractedAssets, RenderAssets, prepare_assets},
        render_resource::{
            BufferDescriptor, BufferUsages, CommandEncoder, CommandEncoderDescriptor,
            DefaultImageSampler, Extent3d, Origin3d, TexelCopyBufferInfo, TexelCopyBufferLayout,
            TexelCopyTextureInfo, Texture, TextureAspect, TextureDataOrder, TextureDimension,
            TextureUsages,
        },
        renderer::{RenderDevice, RenderQueue},
        texture::GpuImage,
    },
    tasks::ComputeTaskPool,
};

/// Fewer new textures than this are left to Bevy: play adds a few at a time.
const MIN_IMAGES: usize = 32;
/// Bytes of one staging buffer, which one thread fills; a larger texture gets one to itself.
const BUFFER_BYTES: u64 = 16 * 1024 * 1024;
/// What wgpu wants the rows of a copy from a buffer aligned to.
const ROW_ALIGNMENT: u32 = 256;
/// Where a level starts: Direct3D 12 copies a level at any other offset once more.
const LEVEL_ALIGNMENT: u64 = 512;

/// One mip level of one layer: where its rows are in the image and in the staging buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Level {
    layer: u32,
    mip: u32,
    /// Whole blocks, as copies of compressed textures need.
    size: Extent3d,
    source: usize,
    row: usize,
    rows: u32,
    /// Offset in the staging buffer and the distance between its rows.
    staged: u64,
    stride: u32,
}

/// The levels of an image in the order of its data, and the staging bytes they take. `None` for
/// an image that is left to Bevy.
fn levels(image: &Image) -> Option<(Vec<Level>, u64)> {
    let data = image.data.as_ref()?;
    let descriptor = &image.texture_descriptor;
    let format = descriptor.format;
    let block = format.block_copy_size(None)?;
    if descriptor.dimension != TextureDimension::D2 || descriptor.sample_count != 1 {
        return None;
    }
    let (block_width, block_height) = format.block_dimensions();
    let (layers, mips) = (descriptor.array_layer_count(), descriptor.mip_level_count);
    let mut levels = Vec::with_capacity((layers * mips) as usize);
    let (mut source, mut staged) = (0, 0);
    for index in 0..layers * mips {
        let (layer, mip) = match image.data_order {
            TextureDataOrder::LayerMajor => (index / mips, index % mips),
            TextureDataOrder::MipMajor => (index % layers, index / layers),
        };
        let mut size = descriptor.mip_level_size(mip)?.physical_size(format);
        size.depth_or_array_layers = 1;
        let row = size.width / block_width * block;
        let rows = size.height / block_height;
        let stride = row.next_multiple_of(ROW_ALIGNMENT);
        levels.push(Level {
            layer,
            mip,
            size,
            source,
            row: row as usize,
            rows,
            staged,
            stride,
        });
        source += row as usize * rows as usize;
        staged += (u64::from(stride) * u64::from(rows)).next_multiple_of(LEVEL_ALIGNMENT);
    }
    (source == data.len()).then_some((levels, staged))
}

struct Pending {
    id: AssetId<Image>,
    image: Image,
    levels: Vec<Level>,
    bytes: u64,
}

/// Splits the textures into groups of about one staging buffer each.
fn groups(pending: Vec<Pending>) -> Vec<Vec<Pending>> {
    let mut groups: Vec<Vec<Pending>> = Vec::new();
    let mut filled = u64::MAX;
    for image in pending {
        if filled.saturating_add(image.bytes) > BUFFER_BYTES {
            groups.push(Vec::new());
            filled = 0;
        }
        filled += image.bytes;
        groups.last_mut().expect("a group was begun").push(image);
    }
    groups
}

/// Creates a group's textures and records their copies from one staging buffer.
fn stage(
    device: &RenderDevice,
    default_sampler: &DefaultImageSampler,
    group: Vec<Pending>,
) -> (Vec<(AssetId<Image>, GpuImage)>, CommandEncoder) {
    let staging = device.create_buffer(&BufferDescriptor {
        label: Some("map_textures"),
        size: group.iter().map(|p| p.bytes).sum(),
        // Mappable, or wgpu fills a second buffer and copies that into this one.
        usage: BufferUsages::MAP_WRITE | BufferUsages::COPY_SRC,
        mapped_at_creation: true,
    });
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("map_textures"),
    });
    let mut ready = Vec::with_capacity(group.len());
    let mut mapped = (staging.slice(..).get_mapped_range_mut()).expect("mapped at creation");
    let mut base = 0;
    for pending in group {
        let mut descriptor = pending.image.texture_descriptor.clone();
        descriptor.usage |= TextureUsages::COPY_DST;
        let texture = device.create_texture(&descriptor);
        let data = pending.image.data.as_deref().unwrap_or_default();
        for level in &pending.levels {
            let offset = base + level.staged;
            let source = &data[level.source..][..level.row * level.rows as usize];
            for (row, bytes) in source.chunks_exact(level.row).enumerate() {
                let start = offset as usize + row * level.stride as usize;
                (mapped.slice(start..start + level.row)).copy_from_slice(bytes);
            }
            encoder.copy_buffer_to_texture(
                TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: TexelCopyBufferLayout {
                        offset,
                        bytes_per_row: Some(level.stride),
                        rows_per_image: Some(level.rows),
                    },
                },
                TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level.mip,
                    origin: Origin3d {
                        x: 0,
                        y: 0,
                        z: level.layer,
                    },
                    aspect: TextureAspect::All,
                },
                level.size,
            );
        }
        base += pending.bytes;
        let image = gpu_image(device, default_sampler, pending.image, texture);
        ready.push((pending.id, image));
    }
    drop(mapped);
    staging.unmap();
    (ready, encoder)
}

/// The texture with its view and sampler, as Bevy makes them.
fn gpu_image(
    device: &RenderDevice,
    default_sampler: &DefaultImageSampler,
    image: Image,
    texture: Texture,
) -> GpuImage {
    let view = image.texture_view_descriptor.clone().unwrap_or_default();
    GpuImage {
        texture_view: texture.create_view(&view),
        texture,
        sampler: match image.sampler {
            ImageSampler::Default => (**default_sampler).clone(),
            ImageSampler::Descriptor(descriptor) => device.create_sampler(&descriptor.as_wgpu()),
        },
        texture_descriptor: image.texture_descriptor,
        texture_view_descriptor: image.texture_view_descriptor,
        had_data: true,
    }
}

/// Takes the new textures of a large batch out of what Bevy is about to prepare. What it would
/// treat otherwise stays: changed or removed images, those without data, other dimensions.
fn take_new(
    extracted: &mut ExtractedAssets<GpuImage>,
    known: &RenderAssets<GpuImage>,
    largest: u64,
) -> Vec<Pending> {
    let mut pending = Vec::new();
    let ExtractedAssets {
        extracted, removed, ..
    } = extracted;
    let all = std::mem::take(extracted);
    for (id, image) in all {
        let new = known.get(id).is_none() && !removed.contains(&id);
        let plan = new
            .then_some(&image)
            .and_then(levels)
            .filter(|(_, bytes)| (1..=largest).contains(bytes));
        match plan {
            Some((levels, bytes)) => pending.push(Pending {
                id,
                image,
                levels,
                bytes,
            }),
            None => extracted.push((id, image)),
        }
    }
    pending
}

fn upload(
    mut extracted: ResMut<ExtractedAssets<GpuImage>>,
    mut images: ResMut<RenderAssets<GpuImage>>,
    (device, queue): (Res<RenderDevice>, Res<RenderQueue>),
    default_sampler: Res<DefaultImageSampler>,
) {
    if extracted.extracted.len() < MIN_IMAGES {
        return;
    }
    let largest = device.limits().max_buffer_size;
    let groups = groups(take_new(&mut extracted, &images, largest));
    let (device, default_sampler) = (&*device, &*default_sampler);
    let staged = ComputeTaskPool::get().scope(|scope| {
        for group in groups {
            scope.spawn(async move {
                let (ready, encoder) = stage(device, default_sampler, group);
                (ready, encoder.finish())
            });
        }
    });
    let mut copies = Vec::with_capacity(staged.len());
    for (ready, commands) in staged {
        copies.push(commands);
        for (id, image) in ready {
            images.insert(id, image);
        }
    }
    queue.submit(copies);
}

pub(crate) fn install(app: &mut bevy::app::App) {
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(
            Render,
            upload
                .in_set(RenderSystems::PrepareAssets)
                .before(prepare_assets::<GpuImage>),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{asset::RenderAssetUsages, render::render_resource::TextureFormat};

    fn texture(
        format: TextureFormat,
        (width, height, layers): (u32, u32, u32),
        mips: u32,
        bytes: usize,
    ) -> Image {
        let size = Extent3d {
            width,
            height,
            depth_or_array_layers: layers,
        };
        let usage = RenderAssetUsages::RENDER_WORLD;
        let mut image = Image::new_uninit(size, TextureDimension::D2, format, usage);
        image.texture_descriptor.mip_level_count = mips;
        image.data = Some(vec![0; bytes]);
        image
    }

    #[test]
    fn small_levels_of_a_compressed_texture_are_whole_blocks() {
        // 8x8, 4x4, 2x2 and 1x1: 4, 1, 1 and 1 blocks of 8 bytes.
        let image = texture(TextureFormat::Bc1RgbaUnormSrgb, (8, 8, 1), 4, 56);
        let (levels, staged) = levels(&image).unwrap();
        let sizes: Vec<_> = levels.iter().map(|l| (l.size.width, l.rows)).collect();
        assert_eq!(sizes, [(8, 2), (4, 1), (4, 1), (4, 1)]);
        let sources: Vec<_> = levels.iter().map(|l| l.source).collect();
        assert_eq!(sources, [0, 32, 40, 48]);
        let offsets: Vec<_> = levels.iter().map(|l| l.staged).collect();
        assert_eq!((offsets, staged), (vec![0, 512, 1024, 1536], 2048));
    }

    #[test]
    fn layers_follow_the_order_of_the_data() {
        // A cube of 2x2 and 1x1 half-float faces: 32 and 8 bytes each.
        let mut cube = texture(TextureFormat::Rgba16Float, (2, 2, 6), 2, 6 * 40);
        let places = |image: &Image| -> Vec<_> {
            let (levels, _) = levels(image).unwrap();
            (levels.iter().map(|l| (l.layer, l.mip, l.source))).collect()
        };
        cube.data_order = TextureDataOrder::LayerMajor;
        assert_eq!(places(&cube)[..3], [(0, 0, 0), (0, 1, 32), (1, 0, 40)]);
        assert_eq!(places(&cube)[11], (5, 1, 232));
        cube.data_order = TextureDataOrder::MipMajor;
        assert_eq!(places(&cube)[..2], [(0, 0, 0), (1, 0, 32)]);
        assert_eq!(places(&cube)[6..8], [(0, 1, 192), (1, 1, 200)]);
    }

    #[test]
    fn rows_are_aligned_for_the_copy() {
        let page = texture(TextureFormat::Rgba16Float, (100, 3, 3), 1, 100 * 3 * 3 * 8);
        let (levels, staged) = levels(&page).unwrap();
        assert!(levels.iter().all(|l| (l.row, l.stride) == (800, 1024)));
        assert_eq!((levels[2].staged, staged), (2 * 3 * 1024, 3 * 3 * 1024));
    }

    #[test]
    fn bevy_keeps_what_the_batch_cannot_copy() {
        let format = TextureFormat::Rgba8Unorm;
        assert!(levels(&texture(format, (4, 4, 1), 1, 64)).is_some());
        assert!(levels(&texture(format, (4, 4, 1), 1, 60)).is_none());
        let mut target = texture(format, (4, 4, 1), 1, 64);
        target.data = None;
        assert!(levels(&target).is_none());
        let mut volume = texture(format, (4, 4, 4), 1, 256);
        volume.texture_descriptor.dimension = TextureDimension::D3;
        assert!(levels(&volume).is_none());
    }

    #[test]
    fn only_new_textures_are_taken_from_bevy() {
        let id = |n: u128| AssetId::<Image>::from(bevy::asset::uuid::Uuid::from_u128(n));
        let image = || texture(TextureFormat::Rgba8Unorm, (4, 4, 1), 1, 64);
        let mut extracted = ExtractedAssets::<GpuImage> {
            extracted: vec![(id(1), image()), (id(2), image())],
            ..Default::default()
        };
        extracted.removed.insert(id(2));
        let taken = take_new(&mut extracted, &RenderAssets::default(), 1 << 20);
        assert_eq!(taken.iter().map(|p| p.id).collect::<Vec<_>>(), [id(1)]);
        // Bevy removes the old texture of this name first, then adds the new one.
        assert_eq!(extracted.extracted[0].0, id(2));
        extracted.removed.clear();
        assert!(take_new(&mut extracted, &RenderAssets::default(), 1023).is_empty());
        assert_eq!(extracted.extracted.len(), 1);
    }

    #[test]
    fn a_group_is_one_staging_buffer_and_a_larger_texture_has_its_own() {
        let pending = |bytes| Pending {
            id: AssetId::default(),
            image: Image::default(),
            levels: Vec::new(),
            bytes,
        };
        let half = BUFFER_BYTES / 2;
        let sizes = [half, half, 1, BUFFER_BYTES + 1, 1];
        let counts: Vec<_> = groups(sizes.map(pending).into())
            .iter()
            .map(Vec::len)
            .collect();
        assert_eq!(counts, [2, 1, 1, 1]);
    }
}
