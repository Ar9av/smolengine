//! Draws a world. It only reads the world, so looking at a game cannot change how it goes.
//! Everything is drawn into a picture first, and the window shows that same picture: an agent sees what a player sees.

use crate::bounce::{BOXES, Bounce, MIRROR, SHARP};
use crate::land::Maps;
use crate::picture::{CELLS, FACES_WIDE, Globals, LAMP_SIZE, Picture, SHADOW_SIZE, Shapes};
pub use crate::picture::{Extra, button_at, camera};
use crate::sim::World;
use crate::texture::{Layers, Masks};
use crate::world::Game;
use wgpu::*;

const LIGHT: TextureFormat = TextureFormat::Rgba16Float;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const PICTURE: TextureFormat = TextureFormat::Rgba8Unorm;
const SAMPLES: u32 = 4;
/// Bloom is worked out in a picture of this height, so it looks the same at every size.
const BLOOM_HEIGHT: u32 = 180;
// SAFETY: only 32-bit numbers, so there are no gaps and every value is valid.
unsafe impl bytemuck::Zeroable for Globals {}
unsafe impl bytemuck::Pod for Globals {}

/// Textures that depend on the size of the picture.
struct Canvas {
    size: (u32, u32),
    light_many: TextureView,
    light: TextureView,
    depth: TextureView,
    deep: TextureView,
    seen: TextureView,
    noisy: TextureView,
    corners: TextureView,
    to_noisy: BindGroup,
    to_sky: BindGroup,
    to_corners: BindGroup,
    to_puffs: BindGroup,
    thing_groups: [BindGroup; 3],
    to_leaves: BindGroup,
    to_seen: BindGroup,
    bright: TextureView,
    bloom: TextureView,
    /// Two more, much smaller, for the wide halo of the real style.
    wide: [TextureView; 2],
    to_wide: [BindGroup; 2],
    to_film: BindGroup,
    picture: Texture,
    to_bright: BindGroup,
    to_bloom: BindGroup,
    to_final: BindGroup,
    to_copy: BindGroup,
}

/// Mixes nothing into the picture.
const NOTHING: BlendState = BlendState::REPLACE;

pub struct Renderer {
    pub device: Device,
    pub queue: Queue,
    globals: Buffer,
    shadow: TextureView,
    sampler: Sampler,
    compare: Sampler,
    tile_sampler: Sampler,
    /// The textures of the game: their colors, and their reliefs.
    layers: [TextureView; 2],
    /// The light that bounces, in which level, and how often that changed. Then what mirrors see.
    bounces: (Option<(usize, u32)>, TextureView),
    around: TextureView,
    shadow_pipe: RenderPipeline,
    shadow_far_pipe: RenderPipeline,
    shadow_lamp_pipe: RenderPipeline,
    seen_pipe: RenderPipeline,
    corner_pipe: RenderPipeline,
    smooth_pipe: RenderPipeline,
    thing_pipe: RenderPipeline,
    hide_pipe: RenderPipeline,
    clear_pipe: RenderPipeline,
    leaf_pipe: RenderPipeline,
    /// The shadows of leaves: near, far, and from lamps.
    cut_pipes: [RenderPipeline; 3],
    sky_pipe: RenderPipeline,
    puff_pipe: RenderPipeline,
    bright_pipe: RenderPipeline,
    blur_pipe: RenderPipeline,
    final_pipe: RenderPipeline,
    film_pipe: RenderPipeline,
    rect_pipe: RenderPipeline,
    /// The letters, and the pictures of the HUD.
    flat: BindGroup,
    copy_pipe: RenderPipeline,
    shadow_groups: [BindGroup; 6],
    leaves: TextureView,
    shapes: Shapes,
    corners: Buffer,
    holds: Buffer,
    /// How the bones of all figures stand in this picture.
    bones: Texture,
    faces: TextureView,
    /// Which lights reach each part of the world.
    cells: Texture,
    /// The heights and the slopes of all hills.
    ground: [TextureView; 2],
    masks: TextureView,
    indices: Buffer,
    things: Buffer,
    rects: Buffer,
    canvas: Option<Canvas>,
    /// Drawn in the last picture, counted as in `run`: one draw for each kind.
    pub draws: usize,
    pub triangles: usize,
}

pub fn instance() -> Instance {
    Instance::new(InstanceDescriptor::new_without_display_handle())
}

/// A graphics card, or why there is none. `surface` is what it must be able to draw to.
pub async fn open(instance: &Instance, surface: Option<&Surface<'_>>) -> Result<(Adapter, Device, Queue), String> {
    let wish = RequestAdapterOptions { compatible_surface: surface, ..Default::default() };
    let adapter = instance.request_adapter(&wish).await.map_err(|_| "this computer has no graphics card that can be used")?;
    let limits = Limits::default().using_resolution(adapter.limits());
    let wish = DeviceDescriptor { required_limits: limits, ..Default::default() };
    let (device, queue) = adapter.request_device(&wish).await.map_err(|e| format!("the graphics card does not work: {e}"))?;
    Ok((adapter, device, queue))
}

fn texture(d: &Device, (width, height): (u32, u32), format: TextureFormat, samples: u32, usage: TextureUsages) -> Texture {
    d.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: samples,
        dimension: TextureDimension::D2,
        format,
        usage: usage | TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Puts textures on the graphics card: their colors, and their reliefs.
fn layers(d: &Device, queue: &Queue, all: &Layers) -> [TextureView; 2] {
    [(&all.color, TextureFormat::Rgba8UnormSrgb), (&all.relief, TextureFormat::Rgba8Unorm)]
        .map(|(bytes, format)| layer(d, queue, [all.side.max(1), all.count.max(1)], bytes, format))
}

/// So many squares of this size, first all at their full size, and then half as large, down to one pixel.
fn layer(d: &Device, queue: &Queue, [side, count]: [usize; 2], bytes: &[u8], format: TextureFormat) -> TextureView {
    let of = |side: usize| Extent3d { width: side as u32, height: side as u32, depth_or_array_layers: count as u32 };
    let t = d.create_texture(&TextureDescriptor {
        label: None,
        size: of(side),
        mip_level_count: side.ilog2() + 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let mut rest = bytes;
    for level in 0..t.mip_level_count() {
        let side = side >> level;
        let Some((now, after)) = rest.split_at_checked(side * side * 4 * count) else { break };
        let row = Some(side as u32);
        let layout = TexelCopyBufferLayout { offset: 0, bytes_per_row: row.map(|r| r * 4), rows_per_image: row };
        queue.write_texture(TexelCopyTextureInfo { mip_level: level, ..t.as_image_copy() }, now, layout, of(side));
        rest = after;
    }
    t.create_view(&TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..Default::default() })
}

/// What `rect_fs` needs: the letters, and the pictures of the HUD.
fn flat(d: &Device, queue: &Queue, pipe: &RenderPipeline, game: &Game) -> BindGroup {
    let (font, icons) = (game.letters(), Layers::icons(&game.icons));
    let wide = font.texels.len() / font.high;
    let letters = texture(
        d,
        (wide as u32, font.high as u32),
        TextureFormat::R8Unorm,
        1,
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
    );
    let layout = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(wide as u32), rows_per_image: None };
    queue.write_texture(letters.as_image_copy(), &font.texels, layout, letters.size());
    let linear = FilterMode::Linear;
    let soft = SamplerDescriptor {
        mag_filter: linear,
        min_filter: linear,
        mipmap_filter: MipmapFilterMode::Linear,
        ..Default::default()
    };
    let pictures = layer(d, queue, [icons.side, icons.count], &icons.color, TextureFormat::Rgba8Unorm);
    group(
        d,
        pipe,
        &[
            (0, BindingResource::TextureView(&letters.create_view(&Default::default()))),
            (1, BindingResource::Sampler(&d.create_sampler(&soft))),
            (7, BindingResource::TextureView(&pictures)),
        ],
    )
}

/// Puts the pictures of leaves on the graphics card.
fn leaves(d: &Device, queue: &Queue, (bytes, count): &(Vec<u8>, usize)) -> TextureView {
    let side = if *count > 0 { crate::tree::SIDE } else { 1 };
    let [_, all] = layers(d, queue, &Layers { side, count: *count, relief: bytes.clone(), ..Default::default() });
    all
}

/// Room for the light that bounces, and for what mirrors see.
fn bounces(d: &Device, all: Option<&Bounce>) -> [TextureView; 2] {
    let [width, height, deep] = all.map_or([1; 3], |b| b.points.map(|n| n as u32));
    let places = all.map_or(0, |b| b.mirrors.len() as u32);
    let [wide, high] = if places > 0 { MIRROR.map(|n| n as u32) } else { [1; 2] };
    let make = |width, height, deep, levels, dimension| {
        d.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d { width, height, depth_or_array_layers: deep },
            mip_level_count: levels,
            sample_count: 1,
            dimension,
            format: LIGHT,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    };
    let around = make(wide, high, places.max(1), if places > 0 { SHARP as u32 } else { 1 }, TextureDimension::D2);
    let many = TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..Default::default() };
    let points = make(width, height * BOXES as u32, deep, 1, TextureDimension::D3);
    [points.create_view(&Default::default()), around.create_view(&many)]
}

/// Puts the heights and slopes of all hills on the graphics card.
fn ground(d: &Device, queue: &Queue, all: &Maps) -> [TextureView; 2] {
    let [wide, deep, count] = all.size.map(|n| n.max(1) as u32);
    let make = |width: u32, height: u32, format, levels| {
        d.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d { width, height, depth_or_array_layers: count },
            mip_level_count: levels,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    };
    let maps = [
        make(wide + 1, deep + 1, TextureFormat::R32Float, 1),
        make(wide, deep, TextureFormat::Rgba8Unorm, all.levels.max(1) as u32),
    ];
    let mut slopes = &all.slopes[..];
    let heights = bytemuck::cast_slice(&all.heights);
    for (t, level) in std::iter::once((&maps[0], 0)).chain((0..all.levels as u32).map(|l| (&maps[1], l))) {
        let size = Extent3d { width: t.width() >> level, height: t.height() >> level, depth_or_array_layers: count };
        let now = if t.format() == TextureFormat::R32Float {
            heights
        } else {
            let (now, rest) = slopes.split_at((size.width * size.height * count * 4) as usize);
            slopes = rest;
            now
        };
        if !now.is_empty() {
            let layout =
                TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.width * 4), rows_per_image: Some(size.height) };
            queue.write_texture(TexelCopyTextureInfo { mip_level: level, ..t.as_image_copy() }, now, layout, size);
        }
    }
    let wide = TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..Default::default() };
    maps.map(|t| t.create_view(&wide))
}

/// Puts the pictures that say where something is on hills on the graphics card.
fn masks(d: &Device, queue: &Queue, all: &Masks) -> TextureView {
    let side = all.side.max(1) as u32;
    let size = Extent3d { width: side, height: side, depth_or_array_layers: all.count.max(1) as u32 };
    let t = d.create_texture(&TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    if all.count > 0 {
        let layout = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side * 4), rows_per_image: Some(side) };
        queue.write_texture(t.as_image_copy(), &all.texels, layout, size);
    }
    t.create_view(&TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..Default::default() })
}

/// Puts how faces move their corners on the graphics card, in lines of `FACES_WIDE`.
fn faces(d: &Device, queue: &Queue, all: &[[f32; 8]]) -> TextureView {
    let mut all = all.as_flattened().to_vec();
    all.resize(all.len().max(1).next_multiple_of(FACES_WIDE as usize * 4), 0.0);
    let high = (all.len() / 4) as u32 / FACES_WIDE;
    let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    let t = texture(d, (FACES_WIDE, high), TextureFormat::Rgba32Float, 1, usage);
    let layout = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(FACES_WIDE * 16), rows_per_image: None };
    queue.write_texture(t.as_image_copy(), bytemuck::cast_slice(&all), layout, t.size());
    t.create_view(&Default::default())
}

/// Room for how the bones stand.
fn bones(d: &Device, [wide, high]: [usize; 2]) -> Texture {
    let size = (wide.max(1) as u32 * 3, high.max(1) as u32);
    let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    d.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba32Float,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn shadow_groups(
    d: &Device,
    pipes: [&RenderPipeline; 6],
    globals: &Buffer,
    bones: &Texture,
    faces: &TextureView,
    heights: &TextureView,
    leaves: [BindingResource; 2],
) -> [BindGroup; 6] {
    let bones = bones.create_view(&Default::default());
    let [pictures, sampler] = leaves;
    let all = [
        (16, pictures),
        (7, sampler),
        (0, globals.as_entire_binding()),
        (10, BindingResource::TextureView(&bones)),
        (15, BindingResource::TextureView(faces)),
        (11, BindingResource::TextureView(heights)),
    ];
    // No lamp asks for the shadow of hills, and only leaves have holes.
    [0, 1, 2, 3, 4, 5].map(|i| group(d, pipes[i], &all[if i < 3 { 2 } else { 0 }..if i % 3 == 2 { 5 } else { 6 }]))
}

/// Hills have a second shadow map beside the first, for what is further away. Then come those of the lamps.
fn shadow(d: &Device, game: &Game) -> TextureView {
    let suns = if game.kinds.iter().any(|k| k.land.is_some()) { 2 } else { 1 };
    let lamps = if game.kinds.iter().any(|k| k.shadows) { 6 } else { 0 };
    texture(d, (SHADOW_SIZE * suns + LAMP_SIZE * lamps, SHADOW_SIZE), DEPTH, 1, TextureUsages::TEXTURE_BINDING)
        .create_view(&Default::default())
}

fn buffer(d: &Device, size: usize, usage: BufferUsages) -> Buffer {
    let size = size.max(64).next_multiple_of(4) as u64;
    d.create_buffer(&BufferDescriptor { label: None, size, usage: usage | BufferUsages::COPY_DST, mapped_at_creation: false })
}

fn group(d: &Device, pipe: &RenderPipeline, parts: &[(u32, BindingResource)]) -> BindGroup {
    let entries: Vec<_> = parts.iter().map(|(binding, r)| BindGroupEntry { binding: *binding, resource: r.clone() }).collect();
    d.create_bind_group(&BindGroupDescriptor { label: None, layout: &pipe.get_bind_group_layout(0), entries: &entries })
}

fn attachment<'a>(view: &'a TextureView, resolve: Option<&'a TextureView>, load: LoadOp<Color>) -> RenderPassColorAttachment<'a> {
    let store = if resolve.is_some() { StoreOp::Discard } else { StoreOp::Store };
    RenderPassColorAttachment { view, depth_slice: None, resolve_target: resolve, ops: Operations { load, store } }
}

fn depth(view: &TextureView, store: StoreOp) -> Option<RenderPassDepthStencilAttachment<'_>> {
    let ops = Operations { load: LoadOp::Clear(1.0), store };
    Some(RenderPassDepthStencilAttachment { view, depth_ops: Some(ops), stencil_ops: None })
}

impl Renderer {
    /// Builds every pipeline. `screen` is the format of the window, if there is one.
    pub fn new(device: Device, queue: Queue, screen: TextureFormat, game: &Game) -> Self {
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(crate::pack::text(crate::packed!("shader.wgsl")).into()),
        });
        let corner = VertexBufferLayout {
            array_stride: 64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0 => Float32x3, 1 => Float32x3, 6 => Float32x4, 7 => Float32x4, 8 => Float32x2],
        };
        let thing = VertexBufferLayout {
            array_stride: 64,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4],
        };
        let hold = VertexBufferLayout {
            array_stride: 8,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![9 => Uint8x4, 10 => Unorm8x4],
        };
        let rect = VertexBufferLayout {
            array_stride: 80,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4],
        };
        let solid = [Some(corner), Some(thing), Some(hold)];
        let boxes = [Some(rect)];
        let make = |vs: &str,
                    fs: Option<&str>,
                    format: TextureFormat,
                    buffers: &[Option<VertexBufferLayout>],
                    deep: Option<CompareFunction>,
                    blend: Option<BlendState>| {
            // What gives nothing to the picture only hides what is behind it.
            // The last number of a leaf says how much of a pixel it hides, and not how much it glows.
            let leaf = fs == Some("leaf_fs");
            let usual = if leaf { ColorWrites::COLOR } else { ColorWrites::ALL };
            let write_mask = if blend == Some(NOTHING) { ColorWrites::empty() } else { usual };
            let cut = fs == Some("cut_fs");
            let target = [Some(ColorTargetState { blend, write_mask, ..format.into() })];
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(fs.unwrap_or(vs)),
                layout: None,
                vertex: VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: PrimitiveState {
                    topology: if vs == "rect_vs" { PrimitiveTopology::TriangleStrip } else { PrimitiveTopology::TriangleList },
                    cull_mode: (blend.is_some() && deep.is_some() && vs != "puff_vs").then_some(Face::Back),
                    ..Default::default()
                },
                depth_stencil: deep.map(|compare| DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(!["screen_vs", "puff_vs"].contains(&vs)),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: DepthBiasState { slope_scale: if fs.is_none() || cut { 2.0 } else { 0.0 }, ..Default::default() },
                }),
                multisample: MultisampleState {
                    count: if deep.is_some() && fs.is_some_and(|fs| fs != "seen_fs" && !cut) { SAMPLES } else { 1 },
                    alpha_to_coverage_enabled: leaf,
                    ..Default::default()
                },
                fragment: fs.map(|fs| FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: if cut { &[] } else { &target },
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let shadow_pipe = make("shadow_vs", None, LIGHT, &solid, Some(CompareFunction::Less), None);
        let shadow_far_pipe = make("shadow_far_vs", None, LIGHT, &solid, Some(CompareFunction::Less), None);
        let shadow_lamp_pipe = make("shadow_lamp_vs", None, LIGHT, &solid, Some(CompareFunction::Less), None);
        let cut_pipes = ["cut_vs", "cut_far_vs", "cut_lamp_vs"]
            .map(|vs| make(vs, Some("cut_fs"), LIGHT, &solid, Some(CompareFunction::Less), None));
        let leaf_pipe = make("thing_vs", Some("leaf_fs"), LIGHT, &solid, Some(CompareFunction::Less), None);
        let seen_pipe = make("thing_vs", Some("seen_fs"), LIGHT, &solid, Some(CompareFunction::Less), None);
        let corner_pipe = make("screen_vs", Some("corner_fs"), LIGHT, &[], None, None);
        let smooth_pipe = make("screen_vs", Some("smooth_fs"), LIGHT, &[], None, None);
        let thing_pipe = make("thing_vs", Some("thing_fs"), LIGHT, &solid, Some(CompareFunction::Less), None);
        // The opacity mixes the colors. How much belongs in the bloom comes from the blend constant, set for each thing.
        let clear = BlendState {
            alpha: BlendComponent { src_factor: BlendFactor::Constant, ..BlendState::ALPHA_BLENDING.alpha },
            ..BlendState::ALPHA_BLENDING
        };
        // Only the front of a thing is seen through. Its other parts must not show inside it, so the front is found first.
        let hide_pipe = make("thing_vs", Some("thing_fs"), LIGHT, &solid, Some(CompareFunction::Less), Some(NOTHING));
        let clear_pipe = make("thing_vs", Some("thing_fs"), LIGHT, &solid, Some(CompareFunction::LessEqual), Some(clear));
        let puff_pipe = make("puff_vs", Some("puff_fs"), LIGHT, &solid, Some(CompareFunction::LessEqual), Some(clear));
        let sky_pipe = make("screen_vs", Some("sky_fs"), LIGHT, &[], Some(CompareFunction::LessEqual), None);
        let bright_pipe = make("screen_vs", Some("bright_fs"), LIGHT, &[], None, None);
        let blur_pipe = make("screen_vs", Some("blur_fs"), LIGHT, &[], None, None);
        let final_pipe = make("screen_vs", Some("final_fs"), PICTURE, &[], None, None);
        let film_pipe = make("screen_vs", Some("film_fs"), PICTURE, &[], None, None);
        let rect_pipe = make("rect_vs", Some("rect_fs"), PICTURE, &boxes, None, Some(BlendState::ALPHA_BLENDING));
        let copy_pipe = make("screen_vs", Some("copy_fs"), screen, &[], None, None);

        let globals = buffer(&device, size_of::<Globals>(), BufferUsages::UNIFORM);
        let shadow = shadow(&device, game);
        let linear = SamplerDescriptor { mag_filter: FilterMode::Linear, min_filter: FilterMode::Linear, ..Default::default() };
        let sampler = device.create_sampler(&linear);
        let compare = device.create_sampler(&SamplerDescriptor { compare: Some(CompareFunction::LessEqual), ..linear });
        // Textures repeat, and stay sharp on a floor that goes far away.
        let repeat = AddressMode::Repeat;
        let tile_sampler = device.create_sampler(&SamplerDescriptor {
            address_mode_u: repeat,
            address_mode_v: repeat,
            mipmap_filter: MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..linear
        });
        let bones = bones(&device, [0; 2]);
        let faces = faces(&device, &queue, &[]);
        let cells =
            texture(&device, CELLS, TextureFormat::Rgba8Uint, 1, TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST);
        let ground = ground(&device, &queue, &Maps::default());
        let masks = masks(&device, &queue, &Masks::default());
        let flat = flat(&device, &queue, &rect_pipe, game);
        let [a, b, c] = &cut_pipes;
        let pipes = [&shadow_pipe, &shadow_far_pipe, &shadow_lamp_pipe, a, b, c];
        let leaves = leaves(&device, &queue, &Default::default());
        let all = [BindingResource::TextureView(&leaves), BindingResource::Sampler(&tile_sampler)];
        let shadow_groups = shadow_groups(&device, pipes, &globals, &bones, &faces, &ground[0], all);
        let empty = |usage| buffer(&device, 0, usage);
        let empty_layers = layers(&device, &queue, &Default::default());
        let [no_bounces, around] = bounces(&device, None);
        let mut r = Self {
            corners: empty(BufferUsages::VERTEX),
            holds: empty(BufferUsages::VERTEX),
            bones,
            faces,
            cells,
            ground,
            masks,
            indices: empty(BufferUsages::INDEX),
            things: empty(BufferUsages::VERTEX),
            rects: empty(BufferUsages::VERTEX),
            shapes: Shapes::default(),
            canvas: None,
            draws: 0,
            triangles: 0,
            device,
            queue,
            globals,
            shadow,
            sampler,
            compare,
            tile_sampler,
            layers: empty_layers,
            bounces: (None, no_bounces),
            around,
            shadow_pipe,
            shadow_far_pipe,
            shadow_lamp_pipe,
            seen_pipe,
            corner_pipe,
            smooth_pipe,
            thing_pipe,
            hide_pipe,
            clear_pipe,
            sky_pipe,
            puff_pipe,
            bright_pipe,
            blur_pipe,
            final_pipe,
            film_pipe,
            rect_pipe,
            copy_pipe,
            flat,
            shadow_groups,
            leaves,
            leaf_pipe,
            cut_pipes,
        };
        r.load(game);
        r
    }

    /// Without a window.
    pub async fn offscreen(game: &Game) -> Result<Self, String> {
        let (_, device, queue) = open(&instance(), None).await?;
        Ok(Self::new(device, queue, PICTURE, game))
    }

    /// Things of the same kinds stand elsewhere now, so light bounces in another way.
    pub fn moved(&mut self) {
        (self.shapes.bounce, self.bounces.0) = (None, None);
    }

    /// Takes over the shapes of a game. Call it again when the game's files change.
    pub fn load(&mut self, game: &Game) {
        self.shapes = Shapes::new(game);
        // They are on the graphics card then, and need no more room here.
        self.layers = layers(&self.device, &self.queue, &std::mem::take(&mut self.shapes.layers));
        self.flat = flat(&self.device, &self.queue, &self.rect_pipe, game);
        self.canvas = None;
        self.shadow = shadow(&self.device, game);
        // The same level can look different now.
        self.bounces.0 = None;
        let (corners, indices) = (&self.shapes.corners, &self.shapes.indices);
        self.corners = buffer(&self.device, corners.len() * 4, BufferUsages::VERTEX);
        self.holds = buffer(&self.device, self.shapes.holds.len() * 8, BufferUsages::VERTEX);
        self.queue.write_buffer(&self.holds, 0, self.shapes.holds.as_flattened());
        self.bones = bones(&self.device, self.shapes.bones);
        self.faces = faces(&self.device, &self.queue, &std::mem::take(&mut self.shapes.faces));
        self.ground = ground(&self.device, &self.queue, &self.shapes.ground);
        self.masks = masks(&self.device, &self.queue, &std::mem::take(&mut self.shapes.masks));
        // They are only needed there too, unless they move.
        if self.shapes.ground.clip.is_none() {
            self.shapes.ground = Maps::default();
        }
        self.leaves = leaves(&self.device, &self.queue, &std::mem::take(&mut self.shapes.leaves));
        let [a, b, c] = &self.cut_pipes;
        let pipes = [&self.shadow_pipe, &self.shadow_far_pipe, &self.shadow_lamp_pipe, a, b, c];
        let all = [BindingResource::TextureView(&self.leaves), BindingResource::Sampler(&self.tile_sampler)];
        self.shadow_groups = shadow_groups(&self.device, pipes, &self.globals, &self.bones, &self.faces, &self.ground[0], all);
        self.indices = buffer(&self.device, indices.len() * 4, BufferUsages::INDEX);
        self.queue.write_buffer(&self.corners, 0, bytemuck::cast_slice(corners));
        self.queue.write_buffer(&self.indices, 0, bytemuck::cast_slice(indices));
    }

    fn resize(&mut self, size: (u32, u32)) {
        if self.canvas.as_ref().is_some_and(|c| c.size == size) {
            return;
        }
        let d = &self.device;
        let make = |size, format, samples, usage| texture(d, size, format, samples, usage).create_view(&Default::default());
        let (read, small) = (TextureUsages::TEXTURE_BINDING, ((BLOOM_HEIGHT * size.0 / size.1).max(1), BLOOM_HEIGHT));
        let light = make(size, LIGHT, 1, read);
        // Corners are soft, so half as many pixels do.
        let less = ((size.0 / 2).max(1), (size.1 / 2).max(1));
        let deep = make(less, DEPTH, 1, read);
        let [seen, noisy, corners] = [(); 3].map(|_| make(less, LIGHT, 1, read));
        let bright = make(small, LIGHT, 1, read);
        let bloom = make(small, LIGHT, 1, read);
        let wide = [(); 2].map(|_| make(((small.0 / 4).max(1), small.1 / 4), LIGHT, 1, read));
        let picture = texture(d, size, PICTURE, 1, read | TextureUsages::COPY_SRC);
        let view = picture.create_view(&Default::default());
        let from = |pipe, source| {
            group(d, pipe, &[(0, BindingResource::TextureView(source)), (1, BindingResource::Sampler(&self.sampler))])
        };
        let last = [
            (0, BindingResource::TextureView(&light)),
            (1, BindingResource::Sampler(&self.sampler)),
            (2, BindingResource::TextureView(&bloom)),
            (3, self.globals.as_entire_binding()),
            (4, BindingResource::TextureView(&wide[1])),
            (6, BindingResource::TextureView(&deep)),
        ];
        // What all surfaces need for their light.
        let [color, relief] = self.layers.each_ref().map(BindingResource::TextureView);
        let bones = self.bones.create_view(&Default::default());
        let cells = self.cells.create_view(&Default::default());
        let [heights, slopes] = self.ground.each_ref().map(BindingResource::TextureView);
        let leaves = BindingResource::TextureView(&self.leaves);
        let lit = [
            (16, leaves),
            (11, heights),
            (12, slopes),
            (14, BindingResource::TextureView(&self.masks)),
            (13, BindingResource::TextureView(&cells)),
            (0, self.globals.as_entire_binding()),
            (10, BindingResource::TextureView(&bones)),
            (15, BindingResource::TextureView(&self.faces)),
            (1, BindingResource::TextureView(&self.shadow)),
            (2, BindingResource::Sampler(&self.compare)),
            (5, color),
            (7, BindingResource::Sampler(&self.tile_sampler)),
            (8, BindingResource::TextureView(&self.bounces.1)),
            (6, relief),
        ];
        self.canvas = Some(Canvas {
            size,
            light_many: make(size, LIGHT, SAMPLES, TextureUsages::empty()),
            depth: make(size, DEPTH, SAMPLES, TextureUsages::empty()),
            to_noisy: group(
                d,
                &self.corner_pipe,
                &[
                    (0, self.globals.as_entire_binding()),
                    (1, BindingResource::TextureView(&self.shadow)),
                    (2, BindingResource::Sampler(&self.compare)),
                    (4, BindingResource::TextureView(&deep)),
                ],
            ),
            to_sky: group(
                d,
                &self.sky_pipe,
                &[(0, self.globals.as_entire_binding()), (3, BindingResource::TextureView(&corners))],
            ),
            to_puffs: group(
                d,
                &self.puff_pipe,
                &[
                    (0, self.globals.as_entire_binding()),
                    (4, BindingResource::TextureView(&deep)),
                    (13, BindingResource::TextureView(&cells)),
                ],
            ),
            to_corners: group(d, &self.smooth_pipe, &[(3, BindingResource::TextureView(&noisy))]),
            thing_groups: [&self.thing_pipe, &self.hide_pipe, &self.clear_pipe].map(|pipe| {
                let pictures = [(3, &corners), (4, &deep), (9, &seen), (17, &self.around)]
                    .map(|(i, view)| (i, BindingResource::TextureView(view)));
                group(d, pipe, &[&lit[..], &pictures].concat())
            }),
            to_leaves: {
                // What only the ground, textures and mirrors need is not among it.
                let mut all: Vec<_> = lit.iter().filter(|l| ![5, 6, 12, 14].contains(&l.0)).cloned().collect();
                all.push((3, BindingResource::TextureView(&corners)));
                group(d, &self.leaf_pipe, &all)
            },
            to_seen: group(d, &self.seen_pipe, &lit),
            to_bright: from(&self.bright_pipe, &light),
            to_bloom: from(&self.blur_pipe, &bright),
            to_copy: from(&self.copy_pipe, &view),
            to_final: group(d, &self.final_pipe, &last[..4]),
            to_film: group(d, &self.film_pipe, &last),
            to_wide: [from(&self.bright_pipe, &bloom), from(&self.blur_pipe, &wide[0])],
            light,
            deep,
            seen,
            noisy,
            corners,
            bright,
            bloom,
            wide,
            picture,
        });
    }

    /// Draws the world into the picture, which `pixels` reads and `show` copies to a window.
    pub fn draw(&mut self, game: &Game, w: &World, size: (u32, u32), extra: &Extra) {
        let size = (size.0.max(1), size.1.max(1));
        let p = Picture::new(game, &mut self.shapes, w, size, extra);
        let now = self.shapes.bounce.as_ref().map(|b| (b.level, b.version));
        if self.bounces.0.map(|b| b.0) != now.map(|b| b.0) {
            [self.bounces.1, self.around] = bounces(&self.device, self.shapes.bounce.as_ref());
            (self.bounces.0, self.canvas) = (None, None);
        }
        if let Some(b) = self.shapes.bounce.as_mut() {
            let put = |to: TexelCopyTextureInfo, texels: &[u16], size: Extent3d| {
                let (row, rows) = (Some(size.width * 8), Some(size.height));
                let layout = TexelCopyBufferLayout { offset: 0, bytes_per_row: row, rows_per_image: rows };
                self.queue.write_texture(to, bytemuck::cast_slice(texels), layout, size);
            };
            if self.bounces.0 != now {
                let t = self.bounces.1.texture();
                put(t.as_image_copy(), &b.texels, t.size());
                self.bounces.0 = now;
            }
            for (i, m) in b.mirrors.iter_mut().enumerate().filter(|m| m.1.new) {
                let mut rest = &m.texels[..];
                for mip_level in 0..SHARP as u32 {
                    let [width, height] = MIRROR.map(|n| n as u32 >> mip_level);
                    let (now, after) = rest.split_at((width * height * 4) as usize);
                    let origin = Origin3d { z: i as u32, ..Origin3d::ZERO };
                    let to = TexelCopyTextureInfo { mip_level, origin, ..self.around.texture().as_image_copy() };
                    put(to, now, Extent3d { width, height, depth_or_array_layers: 1 });
                    rest = after;
                }
                m.new = false;
            }
        }
        self.resize(size);
        (self.draws, self.triangles) = p.count(&self.shapes);
        if self.things.size() < p.things.len() as u64 * 4 {
            self.things = buffer(&self.device, p.things.len() * 8, BufferUsages::VERTEX);
        }
        self.queue.write_buffer(&self.things, 0, bytemuck::cast_slice(&p.things));
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&p.globals));
        let new = std::mem::take(&mut self.shapes.new);
        let corners = &self.shapes.corners[new.start * 16..new.end * 16];
        self.queue.write_buffer(&self.corners, new.start as u64 * 64, bytemuck::cast_slice(corners));
        let maps = &mut self.shapes.ground;
        for map in maps.clip.iter_mut().flat_map(|c| std::mem::take(&mut c.changed)) {
            for (i, view) in self.ground.iter().enumerate() {
                let side = view.texture().width();
                let all: &[u8] = if i == 0 { bytemuck::cast_slice(&maps.heights) } else { &maps.slopes };
                let bytes = (side * side * 4) as usize;
                let to = Origin3d { z: map as u32, ..Origin3d::ZERO };
                let layout = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side * 4), rows_per_image: None };
                let size = Extent3d { width: side, height: side, depth_or_array_layers: 1 };
                let to = TexelCopyTextureInfo { origin: to, ..view.texture().as_image_copy() };
                self.queue.write_texture(to, &all[map * bytes..][..bytes], layout, size);
            }
        }
        if !p.bones.is_empty() {
            let wide = self.shapes.bones[0] as u32;
            let layout = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(wide * 48), rows_per_image: None };
            let size = Extent3d { width: wide * 3, height: p.bones.len() as u32 / (wide * 12), depth_or_array_layers: 1 };
            self.queue.write_texture(self.bones.as_image_copy(), bytemuck::cast_slice(&p.bones), layout, size);
        }
        if !p.cells.is_empty() {
            let layout = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(CELLS.0 * 4), rows_per_image: None };
            let size = Extent3d { width: CELLS.0, height: p.cells.len() as u32 / CELLS.0, depth_or_array_layers: 1 };
            self.queue.write_texture(self.cells.as_image_copy(), p.cells.as_flattened(), layout, size);
        }
        if self.rects.size() < p.rects.len() as u64 * 80 {
            self.rects = buffer(&self.device, p.rects.len() * 160, BufferUsages::VERTEX);
        }
        self.queue.write_buffer(&self.rects, 0, bytemuck::cast_slice(&p.rects));

        let Some(c) = &self.canvas else { return };
        let mut work = self.device.create_command_encoder(&Default::default());
        let solid = p.draws.len() - p.grass;
        // Each pass draws only its part of everything: 0 and 1 are the shadows, 2 is what is in view.
        // `leaves`: only the cards of leaves, or all but these.
        let some = |pass: &mut RenderPass, many: usize, part: usize, leaves: Option<bool>| {
            pass.set_vertex_buffer(0, self.corners.slice(..));
            pass.set_vertex_buffer(1, self.things.slice(..));
            pass.set_vertex_buffer(2, self.holds.slice(..));
            pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
            for ((kind, _), parts) in p.draws.iter().zip(&p.parts).take(many).filter(|d| !d.1[part].is_empty()) {
                let all = &self.shapes.meshes[*kind];
                let (wood, cards) = (all.start..self.shapes.cards[*kind], self.shapes.cards[*kind]..all.end);
                let which = match leaves {
                    None => all.clone(),
                    Some(true) => cards,
                    Some(false) => wood,
                };
                if !which.is_empty() {
                    pass.draw_indexed(which, 0, parts[part].clone());
                }
            }
        };
        let leafy = self.shapes.cards.iter().zip(&self.shapes.meshes).any(|(c, m)| *c < m.end);
        {
            let mut pass = work.begin_render_pass(&RenderPassDescriptor {
                depth_stencil_attachment: depth(&self.shadow, StoreOp::Store),
                ..Default::default()
            });
            let maps = if p.globals.look[2] > 0.0 { 2 } else { 1 };
            for (i, pipe) in [&self.shadow_pipe, &self.shadow_far_pipe].into_iter().enumerate().take(maps) {
                let side = SHADOW_SIZE as f32;
                pass.set_viewport(i as f32 * side, 0.0, side, side, 0.0, 1.0);
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, &self.shadow_groups[i], &[]);
                some(&mut pass, solid, i, Some(false));
                if leafy {
                    pass.set_pipeline(&self.cut_pipes[i]);
                    pass.set_bind_group(0, &self.shadow_groups[3 + i], &[]);
                    some(&mut pass, solid, i, Some(true));
                }
            }
            if !p.lamps.is_empty() {
                pass.set_pipeline(&self.shadow_lamp_pipe);
                pass.set_bind_group(0, &self.shadow_groups[2], &[]);
            }
            for (side, kind, which) in &p.lamps {
                let (x, y) = (SHADOW_SIZE * maps as u32 + side % 6 * LAMP_SIZE, side / 6 * LAMP_SIZE);
                pass.set_viewport(x as f32, y as f32, LAMP_SIZE as f32, LAMP_SIZE as f32, 0.0, 1.0);
                let (all, cards) = (&self.shapes.meshes[*kind], self.shapes.cards[*kind]);
                pass.draw_indexed(all.start..cards, 0, which.clone());
                if cards < all.end {
                    pass.set_pipeline(&self.cut_pipes[2]);
                    pass.set_bind_group(0, &self.shadow_groups[5], &[]);
                    pass.draw_indexed(cards..all.end, 0, which.clone());
                    pass.set_pipeline(&self.shadow_lamp_pipe);
                    pass.set_bind_group(0, &self.shadow_groups[2], &[]);
                }
            }
        }
        // Only the real style has mirrors and darkens corners.
        if game.look.real {
            let mut pass = work.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(attachment(&c.seen, None, LoadOp::Clear(Color::BLACK)))],
                depth_stencil_attachment: depth(&c.deep, StoreOp::Store),
                ..Default::default()
            });
            pass.set_pipeline(&self.seen_pipe);
            pass.set_bind_group(0, &c.to_seen, &[]);
            some(&mut pass, solid, 2, None);
        }
        if game.look.real {
            full(&mut work, &self.corner_pipe, &c.to_noisy, &c.noisy);
            full(&mut work, &self.smooth_pipe, &c.to_corners, &c.corners);
        }
        {
            let mut pass = work.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(attachment(&c.light_many, Some(&c.light), LoadOp::Clear(Color::TRANSPARENT)))],
                depth_stencil_attachment: depth(&c.depth, StoreOp::Discard),
                ..Default::default()
            });
            pass.set_pipeline(&self.thing_pipe);
            pass.set_bind_group(0, &c.thing_groups[0], &[]);
            some(&mut pass, p.draws.len(), 2, Some(false));
            if leafy {
                pass.set_pipeline(&self.leaf_pipe);
                pass.set_bind_group(0, &c.to_leaves, &[]);
                some(&mut pass, solid, 2, Some(true));
            }
            pass.set_pipeline(&self.sky_pipe);
            pass.set_bind_group(0, &c.to_sky, &[]);
            pass.draw(0..3, 0..1);
            for (kind, which, glow) in &p.clear {
                pass.set_blend_constant(Color { a: f64::from(*glow), ..Color::TRANSPARENT });
                for (pipe, group) in [(&self.hide_pipe, &c.thing_groups[1]), (&self.clear_pipe, &c.thing_groups[2])] {
                    pass.set_pipeline(pipe);
                    pass.set_bind_group(0, group, &[]);
                    pass.draw_indexed(self.shapes.meshes[*kind].clone(), 0, *which..which + 1);
                }
            }
            for (which, glow) in &p.puffs {
                pass.set_blend_constant(Color { a: f64::from(*glow), ..Color::TRANSPARENT });
                pass.set_pipeline(&self.puff_pipe);
                pass.set_bind_group(0, &c.to_puffs, &[]);
                pass.draw_indexed(self.shapes.meshes[game.kinds.len() + 1].clone(), 0, which.clone());
            }
        }
        let picture = c.picture.create_view(&Default::default());
        full(&mut work, &self.bright_pipe, &c.to_bright, &c.bright);
        full(&mut work, &self.blur_pipe, &c.to_bloom, &c.bloom);
        if game.look.real {
            full(&mut work, &self.bright_pipe, &c.to_wide[0], &c.wide[0]);
            full(&mut work, &self.blur_pipe, &c.to_wide[1], &c.wide[1]);
            full(&mut work, &self.film_pipe, &c.to_film, &picture);
        } else {
            full(&mut work, &self.final_pipe, &c.to_final, &picture);
        }
        if !p.rects.is_empty() {
            let mut pass = work.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(attachment(&picture, None, LoadOp::Load))],
                ..Default::default()
            });
            pass.set_pipeline(&self.rect_pipe);
            pass.set_bind_group(0, &self.flat, &[]);
            pass.set_vertex_buffer(0, self.rects.slice(..));
            pass.draw(0..4, 0..p.rects.len() as u32);
        }
        self.queue.submit([work.finish()]);
    }

    /// Copies the last picture to the window.
    pub fn show(&self, screen: &TextureView) {
        let Some(c) = &self.canvas else { return };
        let mut work = self.device.create_command_encoder(&Default::default());
        full(&mut work, &self.copy_pipe, &c.to_copy, screen);
        self.queue.submit([work.finish()]);
    }

    /// The last picture: red, green, blue and opacity for each pixel, from the top left. Waits for the graphics card.
    #[cfg(not(target_family = "wasm"))]
    pub fn pixels(&self) -> Result<Vec<u8>, String> {
        let c = self.canvas.as_ref().ok_or("nothing was drawn yet")?;
        let (wide, high) = c.size;
        // Rows can only be copied in steps of this many bytes.
        let row = (wide * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let read = self.device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(row) * u64::from(high),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut work = self.device.create_command_encoder(&Default::default());
        let layout = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None };
        work.copy_texture_to_buffer(c.picture.as_image_copy(), TexelCopyBufferInfo { buffer: &read, layout }, c.picture.size());
        self.queue.submit([work.finish()]);
        // Mapping fails below, in `get_mapped_range`, if it fails here.
        read.map_async(MapMode::Read, .., |_| {});
        self.device.poll(PollType::wait_indefinitely()).map_err(|e| format!("the graphics card stopped: {e}"))?;
        let bytes = read.get_mapped_range(..).map_err(|e| format!("the picture cannot be read: {e}"))?;
        Ok(bytes.chunks(row as usize).flat_map(|r| &r[..wide as usize * 4]).copied().collect())
    }
}

/// One pass that fills all of `to`.
fn full(work: &mut CommandEncoder, pipe: &RenderPipeline, from: &BindGroup, to: &TextureView) {
    let mut pass = work.begin_render_pass(&RenderPassDescriptor {
        color_attachments: &[Some(attachment(to, None, LoadOp::Clear(Color::BLACK)))],
        ..Default::default()
    });
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, from, &[]);
    pass.draw(0..3, 0..1);
}
