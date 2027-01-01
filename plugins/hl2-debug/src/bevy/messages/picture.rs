//! The pictures of a message. The console and the menus are drawn on the HUD's canvas straight
//! onto the game frame, so for the one frame of a message the HUD camera runs [`PicturedHud`]
//! instead of the `Hud2d` schedule: it copies the frame, runs `Hud2d`, and copies it again, as
//! asked. What reaches the screen is the same. Between messages nothing of this runs.
use crate::messages::store::{UI_VIEW, VIEW};
use bevy::core_pipeline::blit::{BlitPipeline, BlitPipelineKey, init_blit_pipeline};
use bevy::ecs::schedule::{Schedule, ScheduleLabel};
use bevy::ecs::system::SystemParam;
use bevy::prelude::{
    App, Assets, Commands, Component, Entity, First, Handle, Image, IntoScheduleConfigs, On, Query,
    Res, ResMut, Resource, UVec2, With, World, any_with_component,
};
use bevy::render::camera::CameraRenderGraph;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::gpu_readback::{ReadbackComplete, ReadbackOnce};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    CachedRenderPipelineId, CommandEncoderDescriptor, LoadOp, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, SpecializedRenderPipelines, StoreOp,
    TextureFormat, TextureUsages,
};
use bevy::render::renderer::{CurrentView, PendingCommandBuffers, RenderDevice};
use bevy::render::texture::GpuImage;
use bevy::render::view::ViewTarget;
use bevy::render::{RenderApp, RenderStartup, init_gpu_resource};
use hl2_bevy::canvas_renderer::hud_pass::Hud2d;
use hl2_bevy::video::{GameFrame, HudCamera};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;
/// How long a message waits for its pictures; frames may stop while the window is resized.
const PATIENCE: Duration = Duration::from_secs(2);

/// `Hud2d` with a copy of the frame before and after it.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct PicturedHud;

/// On the HUD camera for the frame that is copied.
#[derive(Component, Clone, ExtractComponent)]
#[extract_app(RenderApp)]
struct FrameCopy {
    before: Option<Copy>,
    after: Option<Copy>,
}

#[derive(Clone)]
struct Copy {
    image: Handle<Image>,
    /// Set once it is drawn: an image that was not looks like a black picture.
    drawn: Arc<AtomicBool>,
}

pub(super) struct Wanted {
    /// The frame without HUD, console and menus.
    pub world: bool,
    /// The frame as it is shown.
    pub screen: bool,
}

/// A picture read back, its rows padded as the graphics card wants them.
struct Pixels {
    name: &'static str,
    data: Vec<u8>,
}

/// Most pixels a file has: an agent's service takes up to 5 MB of base64 a picture, and every
/// message keeps one.
const PIXELS: f32 = 1_250_000.;
/// No picture is shrunk below this height, whatever its shape: details would be lost.
const LOWEST: f32 = 720.;

/// The size of the file made from a picture of `size`.
fn file_size(size: [u32; 2]) -> [u32; 2] {
    let [width, height] = size.map(|side| side.max(1) as f32);
    let scale = (PIXELS / (width * height)).sqrt().max(LOWEST / height);
    if scale >= 1. {
        return size;
    }
    size.map(|side| ((side as f32 * scale).round() as u32).max(1))
}

/// The pictures of one message, on their way.
pub(super) struct Pictures {
    size: [u32; 2],
    count: usize,
    pixels: Receiver<Pixels>,
}

impl Pictures {
    /// The size the files will have.
    pub fn file_size(&self) -> [u32; 2] {
        file_size(self.size)
    }

    /// Waits for them; one that does not come is left out. PNG files with their names.
    pub fn receive(self) -> impl Iterator<Item = (&'static str, Vec<u8>)> {
        let until = Instant::now() + PATIENCE;
        (0..self.count).filter_map(move |_| {
            let left = until.saturating_duration_since(Instant::now());
            let Pixels { name, data } = self.pixels.recv_timeout(left).ok()?;
            let png = rgb(&data, self.size)
                .ok_or_else(|| "unexpected size".to_owned())
                .and_then(|rgb| {
                    let size = file_size(self.size);
                    let rgb = shrunk(rgb, self.size, size);
                    source_assets::png::encode_rgb(size[0], size[1], &rgb)
                });
            png.inspect_err(|error| bevy::log::warn!("agent message {name}: {error}"))
                .ok()
                .map(|png| (name, png))
        })
    }
}

/// The colors of a picture without its alpha and row padding.
pub(in crate::bevy) fn rgb(data: &[u8], [width, height]: [u32; 2]) -> Option<Vec<u8>> {
    let row = width as usize * 4;
    let stride = data.len().checked_div(height as usize)?;
    if stride < row || row == 0 {
        return None;
    }
    let mut out = Vec::with_capacity(width as usize * height as usize * 3);
    for line in data.chunks_exact(stride) {
        let pixels = line[..row].as_chunks::<4>().0;
        out.extend(pixels.iter().flat_map(|&[r, g, b, _]| [r, g, b]));
    }
    Some(out)
}

/// For each pixel of a side of `to`, the first one of `from` it covers and how much of it is
/// made of that and the following ones.
fn coverage(from: u32, to: u32) -> Vec<(usize, Vec<f32>)> {
    let step = from as f32 / to as f32;
    let covered = |index: u32| {
        let (start, end) = (index as f32 * step, (index + 1) as f32 * step);
        let first = start as u32;
        let last = (end.ceil() as u32).clamp(first + 1, from);
        let part = |pixel: u32| (end.min(pixel as f32 + 1.) - start.max(pixel as f32)).max(0.);
        let parts: Vec<f32> = (first..last).map(part).collect();
        let whole: f32 = parts.iter().sum();
        (first as usize, parts.iter().map(|p| p / whole).collect())
    };
    (0..to).map(covered).collect()
}

/// A smaller picture, each pixel the average of what it covers.
fn shrunk(rgb: Vec<u8>, from: [u32; 2], to: [u32; 2]) -> Vec<u8> {
    if from == to {
        return rgb;
    }
    let columns = coverage(from[0], to[0]);
    let narrow = |row: &[u8]| -> Vec<f32> {
        let pixel = |(first, parts): &(usize, Vec<f32>)| {
            let mut sum = [0.; 3];
            for (pixel, part) in row[first * 3..].as_chunks::<3>().0.iter().zip(parts) {
                for color in 0..3 {
                    sum[color] += f32::from(pixel[color]) * part;
                }
            }
            sum
        };
        columns.iter().flat_map(pixel).collect()
    };
    let rows: Vec<Vec<f32>> = rgb.chunks_exact(from[0] as usize * 3).map(narrow).collect();
    let mut out = Vec::with_capacity(to[0] as usize * to[1] as usize * 3);
    let mut sums = vec![0.; to[0] as usize * 3];
    for (first, parts) in coverage(from[1], to[1]) {
        sums.fill(0.);
        for (row, part) in rows[first..].iter().zip(parts) {
            for (sum, value) in sums.iter_mut().zip(row) {
                *sum += value * part;
            }
        }
        out.extend(sums.iter().map(|sum| sum.round() as u8));
    }
    out
}

type HudGraph<'w, 's> = Query<'w, 's, (Entity, &'static mut CameraRenderGraph), With<HudCamera>>;

/// What asking for pictures needs.
#[derive(SystemParam)]
pub(super) struct HudView<'w, 's> {
    commands: Commands<'w, 's>,
    cameras: HudGraph<'w, 's>,
    frame: Option<Res<'w, GameFrame>>,
    images: ResMut<'w, Assets<Image>>,
}

impl HudView<'_, '_> {
    /// Asks for pictures of the frame being made.
    pub fn take(&mut self, wanted: Wanted) -> Pictures {
        let (sender, pixels) = channel();
        let mut pictures = Pictures {
            size: [0; 2],
            count: 0,
            pixels,
        };
        let Some(size) = (self.frame.as_ref())
            .filter(|frame| frame.suspended == 0)
            .and_then(|frame| self.images.get(&frame.image))
            .map(|image| image.size())
        else {
            return pictures;
        };
        pictures.size = size.to_array();
        let Ok((camera, mut graph)) = self.cameras.single_mut() else {
            return pictures;
        };
        graph.set(PicturedHud);
        let screen = if wanted.world { UI_VIEW } else { VIEW };
        let mut copy = |wanted: bool, name| {
            wanted.then(|| {
                pictures.count += 1;
                ask(&mut self.commands, &mut self.images, size, (name, &sender))
            })
        };
        let (before, after) = (copy(wanted.world, VIEW), copy(wanted.screen, screen));
        (self.commands.entity(camera)).insert(FrameCopy { before, after });
        pictures
    }
}

/// An image for a copy, read back in the same frame and sent off when it is there.
fn ask(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    size: UVec2,
    (name, sender): (&'static str, &Sender<Pixels>),
) -> Copy {
    let mut image = Image::new_target_texture(size.x, size.y, FORMAT, None);
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let image = images.add(image);
    let drawn = Arc::new(AtomicBool::new(false));
    let (was_drawn, sender) = (drawn.clone(), sender.clone());
    commands
        .spawn(ReadbackOnce::texture(image.clone()))
        .observe(
            move |mut event: On<ReadbackComplete>, mut commands: Commands| {
                if was_drawn.load(Relaxed) {
                    let data = std::mem::take(&mut event.data);
                    let _ = sender.send(Pixels { name, data });
                }
                commands.entity(event.entity).despawn();
            },
        );
    Copy { image, drawn }
}

pub(super) fn install(app: &mut App) {
    app.add_plugins(ExtractComponentPlugin::<FrameCopy>::default())
        .add_systems(First, restore_hud.run_if(any_with_component::<FrameCopy>));
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    // Bevy leaves the creation of the pipelines unordered in this schedule, so without the second
    // `after` any other startup system (`--profile` adds some) may put `prepare_blit` before it.
    render
        .add_systems(
            RenderStartup,
            prepare_blit
                .after(init_blit_pipeline)
                .after(init_gpu_resource::<SpecializedRenderPipelines<BlitPipeline>>),
        )
        .add_schedule(Schedule::new(PicturedHud))
        .add_systems(PicturedHud, draw_and_copy);
}

/// The frame after a copied one draws its HUD the usual way.
fn restore_hud(
    mut commands: Commands,
    mut cameras: Query<(Entity, &mut CameraRenderGraph), With<FrameCopy>>,
) {
    for (camera, mut graph) in &mut cameras {
        graph.set(Hud2d);
        commands.entity(camera).remove::<FrameCopy>();
    }
}

/// Prepared with the game, as a pipeline takes some frames to be ready.
#[derive(Resource)]
struct Blit(CachedRenderPipelineId);

fn prepare_blit(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    blit: Res<BlitPipeline>,
    mut pipelines: ResMut<SpecializedRenderPipelines<BlitPipeline>>,
) {
    let key = BlitPipelineKey {
        target_format: FORMAT,
        blend_state: None,
        samples: 1,
        source_space: None,
    };
    commands.insert_resource(Blit(pipelines.specialize(&cache, &blit, key)));
}

fn draw_and_copy(world: &mut World) {
    let view = world.resource::<CurrentView>().0;
    let copies = world.get::<FrameCopy>(view).cloned();
    let (before, after) = copies.map_or((None, None), |c| (c.before, c.after));
    if let Some(copy) = before {
        copy_frame(world, view, &copy);
    }
    world.run_schedule(Hud2d);
    if let Some(copy) = after {
        copy_frame(world, view, &copy);
    }
}

/// Draws the frame as it is so far into the copy; its own image cannot be copied from.
fn copy_frame(world: &mut World, view: Entity, copy: &Copy) {
    let parts = || {
        let source = world.get::<ViewTarget>(view)?.out_texture()?;
        let target = world
            .resource::<RenderAssets<GpuImage>>()
            .get(&copy.image)?;
        let cache = world.resource::<PipelineCache>();
        let pipeline = cache.get_render_pipeline(world.resource::<Blit>().0)?;
        Some((source, target, cache, pipeline))
    };
    let Some((source, target, cache, pipeline)) = parts() else {
        return;
    };
    let device = world.resource::<RenderDevice>();
    let group = (world.resource::<BlitPipeline>()).create_bind_group(device, source, cache);
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("agent_message_picture"),
    });
    {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("agent_message_picture"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &target.texture_view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Default::default()),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
    copy.drawn.store(true, Relaxed);
    (world.resource_mut::<PendingCommandBuffers>()).push_encoder(encoder, "agent_message_picture");
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::app::SubApp;
    use bevy::ecs::schedule::{LogLevel, ScheduleBuildSettings, Schedules};

    /// Needs no graphics card: the schedule is built, not run. The build fails when the order of
    /// two systems that share data is left to chance.
    #[test]
    fn the_blit_is_prepared_after_everything_it_reads() {
        let mut app = App::new();
        app.insert_sub_app(RenderApp, SubApp::new());
        install(&mut app);
        let render = app.sub_app_mut(RenderApp);
        // What Bevy's `BlitPlugin` adds, the pipelines last as nothing there prevents.
        let pipelines = init_gpu_resource::<SpecializedRenderPipelines<BlitPipeline>>;
        render.add_systems(RenderStartup, (init_blit_pipeline, pipelines).chain());
        let world = render.world_mut();
        let mut startup = (world.resource_mut::<Schedules>())
            .remove(RenderStartup)
            .expect("render startup");
        startup.set_build_settings(ScheduleBuildSettings {
            ambiguity_detection: LogLevel::Error,
            ..Default::default()
        });
        if let Err(error) = startup.initialize(world) {
            panic!("the order of the render startup is left to chance: {error:?}");
        }
    }

    #[test]
    fn padding_and_alpha_are_left_out() {
        let row = |n: u8| [n, 1, 2, 255, n, 3, 4, 255, 9, 9, 9, 9];
        let data = [row(10), row(20)].concat();
        assert_eq!(
            rgb(&data, [2, 2]).unwrap(),
            [10, 1, 2, 10, 3, 4, 20, 1, 2, 20, 3, 4]
        );
        assert!(rgb(&data, [4, 2]).is_none());
        assert!(rgb(&data, [2, 0]).is_none());
    }
}

#[cfg(test)]
mod shrunk_tests {
    use super::{file_size, shrunk};

    #[test]
    fn pixels_become_the_average_of_what_they_cover() {
        let rgb = [[0, 0, 0], [8, 8, 8], [4, 4, 4], [4, 4, 4]].concat();
        assert_eq!(shrunk(rgb.clone(), [2, 2], [1, 1]), vec![4; 3]);
        assert_eq!(shrunk(rgb.clone(), [2, 2], [2, 2]), rgb);
        // Three columns into two: each takes one and half of the middle one.
        let row = [[0, 30, 90], [60, 30, 0], [90, 30, 30]].concat();
        assert_eq!(shrunk(row, [3, 1], [2, 1]), [20, 30, 60, 80, 30, 20]);
        let large = vec![7; 3456 * 2168 * 3];
        let small = file_size([3456, 2168]);
        let out = shrunk(large, [3456, 2168], small);
        assert_eq!(out.len(), (small[0] * small[1] * 3) as usize);
        assert!(out.iter().all(|&value| value == 7));
    }

    #[test]
    fn a_picture_keeps_at_least_720_lines() {
        assert_eq!(file_size([1280, 720]), [1280, 720]);
        assert_eq!(file_size([1920, 1080]), [1491, 839]);
        assert_eq!(file_size([3456, 2168]), [1412, 886]);
        assert_eq!(file_size([5120, 1440]), [2560, 720]);
        assert_eq!(file_size([800, 600]), [800, 600]);
        assert_eq!(file_size([0, 0]), [0, 0]);
    }
}
