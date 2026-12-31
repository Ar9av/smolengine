//! Draws a world. It only reads the world, so looking at a game cannot change how it goes.
//! Everything is drawn into a picture first, and the window shows that same picture: an agent sees what a player sees.

use crate::mesh;
use crate::sim::{FLASH, Over, SHAKE, SPARKS, SQUASH, Thing, World, hash};
use crate::text::{Flat, HIGH, wrap};
use crate::world::{Body, Game, Hud, Value, fill};
use rapier3d::glamx::camera::rh::{proj::directx, view::look_at_mat4};
use rapier3d::glamx::{Mat4, Vec3, Vec4};
use rapier3d::math::Rotation;
use std::borrow::Cow;
use std::ops::Range;
use wgpu::*;

const LIGHT: TextureFormat = TextureFormat::Rgba16Float;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const PICTURE: TextureFormat = TextureFormat::Rgba8Unorm;
const SAMPLES: u32 = 4;
const SHADOW_SIZE: u32 = 2048;
/// Bloom is worked out in a picture of this height, so it looks the same at every size.
const BLOOM_HEIGHT: u32 = 180;
/// ponytail: only the lights nearest to the camera's target shine. More would need a list per part of the screen.
const MOST_LIGHTS: usize = 16;
/// Names on the screen at once. More could not be read, and would need a very large buffer.
const MOST_LABELS: usize = 300;
/// Half the view, from its middle to its top: 22.5 degrees.
const HALF_VIEW: f32 = std::f32::consts::FRAC_PI_8;
const SPARKS_EACH: u32 = 18;
const WHITE: [f32; 4] = [1.0; 4];

/// What to draw over the game.
#[derive(Clone, Debug, Default)]
pub struct Extra {
    /// A box and a name around everything, also around things that have no look.
    pub labels: bool,
    /// One line at the bottom left.
    pub caption: String,
    /// A mistake, in red over the game.
    pub alarm: String,
    /// Says in the middle that the game is over.
    pub banner: bool,
    /// Ticks since the game was over. The world stands still then, but its last sparks go on.
    pub after: u32,
}

/// How far the camera is moved by a shake.
fn shaken(w: &World, now: u32) -> Vec3 {
    let Some((from, far)) = w.show.shake.filter(|s| now < s.0 + SHAKE) else { return Vec3::ZERO };
    let (age, left) = ((now - from) as f32, 1.0 - (now - from) as f32 / SHAKE as f32);
    Vec3::new((age * 1.9).sin(), (age * 2.6).cos(), 0.0) * far * left * left
}

/// How large a thing is drawn, across and upward. It swings back to 1.
fn squashed(t: &Thing, now: u32) -> [f32; 2] {
    let Some((from, height)) = t.squash.filter(|s| now < s.0 + SQUASH) else { return [1.0; 2] };
    let age = (now - from) as f32;
    let up = 1.0 + (height - 1.0) * (-age * 0.13).exp() * (age * 0.42).cos();
    // What it loses in height it gains in width.
    [1.0 / up.sqrt(), up]
}

/// Where the parts of a burst are, how large, and how much they still shine.
fn sparks((from, at, _): (u32, [f32; 3], usize), now: u32) -> impl Iterator<Item = (Vec3, f32)> {
    let age = now.saturating_sub(from) as f32 / 60.0;
    let left = 1.0 - now.saturating_sub(from) as f32 / SPARKS as f32;
    (0..if left > 0.0 { SPARKS_EACH } else { 0 }).map(move |i| {
        let h = hash(&[from.to_le_bytes(), at[0].to_le_bytes(), i.to_le_bytes()].concat());
        let part = |n: u32| (h >> (n * 16) & 0xffff) as f32 / 65535.0;
        let (turn, up) = (part(0) * std::f32::consts::TAU, part(1) * 1.6 - 0.6);
        let way = Vec3::new(turn.cos(), up, turn.sin()).normalize() * (1.5 + 3.5 * part(2)) + Vec3::Y * 1.5;
        (Vec3::from(at) + way * age - Vec3::Y * 4.0 * age * age, left)
    })
}

/// The eye and the point it looks at. A pure function of the world: a replay is filmed the same way.
pub fn camera(game: &Game, w: &World) -> (Vec3, Vec3) {
    let follow = |kind: usize| match game.look.follow {
        Some(k) => k == kind,
        None => game.kinds[kind].body == Body::Character,
    };
    if let Some(t) = w.things.iter().find(|t| t.alive && follow(t.kind)) {
        let at = Vec3::from(t.at);
        return (at + Vec3::from(game.look.camera.unwrap_or([0.0, 4.0, 14.0])), at);
    }
    // Nothing to follow: the whole level as it was written, so the view stays still.
    let sizes = sizes(game);
    let places = || {
        game.levels[w.level].1.iter().map(|p| {
            let size = Rotation::from_rotation_y(p.turn.to_radians());
            let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| (size * (a * sizes[p.kind])).abs());
            (Vec3::from(p.at) - x - y - z, Vec3::from(p.at) + x + y + z)
        })
    };
    let low = places().map(|p| p.0).reduce(Vec3::min).unwrap_or_default();
    let high = places().map(|p| p.1).reduce(Vec3::max).unwrap_or_default();
    let middle = (low + high) / 2.0;
    let far = ((high - low).length() / 2.0 + 1.0) / HALF_VIEW.sin();
    let way = Vec3::from(game.look.camera.unwrap_or([0.0, 0.5, 1.0]));
    (middle + way.normalize() * far.max(game.look.camera.map_or(0.0, |_| way.length())), middle)
}

/// Half the width, height and depth of each kind. Things without a look get a small box.
fn sizes(game: &Game) -> Vec<Vec3> {
    let size = |m: &mesh::Mesh| m.vertices.iter().fold(Vec3::ZERO, |s, v| s.max(Vec3::from(v.at).abs()));
    game.kinds.iter().map(|k| size(&k.mesh()).max(Vec3::splat(0.1))).collect()
}

/// A direction that is safely "up" for something that looks along `way`.
fn upward(way: Vec3) -> Vec3 {
    if way.normalize().y.abs() > 0.999 { Vec3::NEG_Z } else { Vec3::Y }
}

fn view(eye: Vec3, target: Vec3, size: (u32, u32)) -> Mat4 {
    // Depth is coarse far from the eye, and finer when it need not begin so close.
    let near = ((eye - target).length() * 0.01).max(0.05);
    let lens = directx::perspective(HALF_VIEW * 2.0, size.0 as f32 / size.1 as f32, near, 50_000.0);
    lens * look_at_mat4(eye, target, upward(target - eye))
}

/// Textures that depend on the size of the picture.
struct Canvas {
    size: (u32, u32),
    light_many: TextureView,
    light: TextureView,
    depth: TextureView,
    bright: TextureView,
    bloom: TextureView,
    picture: Texture,
    to_bright: BindGroup,
    to_bloom: BindGroup,
    to_final: BindGroup,
    to_copy: BindGroup,
}

pub struct Renderer {
    pub device: Device,
    pub queue: Queue,
    globals: Buffer,
    shadow: TextureView,
    sampler: Sampler,
    shadow_pipe: RenderPipeline,
    thing_pipe: RenderPipeline,
    sky_pipe: RenderPipeline,
    bright_pipe: RenderPipeline,
    blur_pipe: RenderPipeline,
    final_pipe: RenderPipeline,
    rect_pipe: RenderPipeline,
    copy_pipe: RenderPipeline,
    shadow_group: BindGroup,
    thing_group: BindGroup,
    sky_group: BindGroup,
    /// Half the height of each kind.
    half: Vec<f32>,
    /// The meshes of all kinds, one after the other, and then that of a spark.
    corners: Buffer,
    indices: Buffer,
    meshes: Vec<(Range<u32>, i32)>,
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
            source: ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let corner = VertexBufferLayout {
            array_stride: 36,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0 => Float32x3, 1 => Float32x3, 6 => Float32x3],
        };
        let thing = VertexBufferLayout {
            array_stride: 64,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4],
        };
        let rect = VertexBufferLayout {
            array_stride: 32,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![0 => Float32x4, 1 => Float32x4],
        };
        let solid = [Some(corner), Some(thing)];
        let flat = [Some(rect)];
        let make = |vs: &str,
                    fs: Option<&str>,
                    format: TextureFormat,
                    buffers: &[Option<VertexBufferLayout>],
                    deep: Option<CompareFunction>| {
            let target =
                [Some(ColorTargetState { blend: (vs == "rect_vs").then_some(BlendState::ALPHA_BLENDING), ..format.into() })];
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(fs.unwrap_or(vs)),
                layout: None,
                vertex: VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: PrimitiveState {
                    topology: if vs == "rect_vs" { PrimitiveTopology::TriangleStrip } else { PrimitiveTopology::TriangleList },
                    ..Default::default()
                },
                depth_stencil: deep.map(|compare| DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(vs != "screen_vs"),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: DepthBiasState { slope_scale: if fs.is_none() { 2.0 } else { 0.0 }, ..Default::default() },
                }),
                multisample: MultisampleState {
                    count: if deep.is_some() && fs.is_some() { SAMPLES } else { 1 },
                    ..Default::default()
                },
                fragment: fs.map(|fs| FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &target,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let shadow_pipe = make("shadow_vs", None, LIGHT, &solid, Some(CompareFunction::Less));
        let thing_pipe = make("thing_vs", Some("thing_fs"), LIGHT, &solid, Some(CompareFunction::Less));
        let sky_pipe = make("screen_vs", Some("sky_fs"), LIGHT, &[], Some(CompareFunction::LessEqual));
        let bright_pipe = make("screen_vs", Some("bright_fs"), LIGHT, &[], None);
        let blur_pipe = make("screen_vs", Some("blur_fs"), LIGHT, &[], None);
        let final_pipe = make("screen_vs", Some("final_fs"), PICTURE, &[], None);
        let rect_pipe = make("rect_vs", Some("rect_fs"), PICTURE, &flat, None);
        let copy_pipe = make("screen_vs", Some("copy_fs"), screen, &[], None);

        let globals = buffer(&device, size_of::<Globals>(), BufferUsages::UNIFORM);
        let shadow = texture(&device, (SHADOW_SIZE, SHADOW_SIZE), DEPTH, 1, TextureUsages::TEXTURE_BINDING)
            .create_view(&Default::default());
        let linear = SamplerDescriptor { mag_filter: FilterMode::Linear, min_filter: FilterMode::Linear, ..Default::default() };
        let sampler = device.create_sampler(&linear);
        let compare = device.create_sampler(&SamplerDescriptor { compare: Some(CompareFunction::LessEqual), ..linear });
        let shadow_group = group(&device, &shadow_pipe, &[(0, globals.as_entire_binding())]);
        let sky_group = group(&device, &sky_pipe, &[(0, globals.as_entire_binding())]);
        let thing_group = group(
            &device,
            &thing_pipe,
            &[
                (0, globals.as_entire_binding()),
                (1, BindingResource::TextureView(&shadow)),
                (2, BindingResource::Sampler(&compare)),
            ],
        );
        let empty = |usage| buffer(&device, 0, usage);
        let mut r = Self {
            corners: empty(BufferUsages::VERTEX),
            indices: empty(BufferUsages::INDEX),
            things: empty(BufferUsages::VERTEX),
            rects: empty(BufferUsages::VERTEX),
            half: Vec::new(),
            meshes: Vec::new(),
            canvas: None,
            draws: 0,
            triangles: 0,
            device,
            queue,
            globals,
            shadow,
            sampler,
            shadow_pipe,
            thing_pipe,
            sky_pipe,
            bright_pipe,
            blur_pipe,
            final_pipe,
            rect_pipe,
            copy_pipe,
            shadow_group,
            thing_group,
            sky_group,
        };
        r.load(game);
        r
    }

    /// Without a window.
    pub async fn offscreen(game: &Game) -> Result<Self, String> {
        let (_, device, queue) = open(&instance(), None).await?;
        Ok(Self::new(device, queue, PICTURE, game))
    }

    /// Takes over the shapes of a game. Call it again when the game's files change.
    pub fn load(&mut self, game: &Game) {
        let (mut corners, mut indices) = (Vec::<f32>::new(), Vec::<u32>::new());
        self.meshes.clear();
        self.half = sizes(game).iter().map(|s| s.y).collect();
        for m in game.kinds.iter().map(|k| k.mesh()).chain(mesh::shape("box 1 1 1").map(Cow::Owned)) {
            let (from, base) = (indices.len() as u32, corners.len() as i32 / 9);
            corners.extend(m.vertices.iter().flat_map(|v| [v.at, v.normal, v.color]).flatten());
            indices.extend(&m.indices);
            self.meshes.push((from..indices.len() as u32, base));
        }
        self.corners = buffer(&self.device, corners.len() * 4, BufferUsages::VERTEX);
        self.indices = buffer(&self.device, indices.len() * 4, BufferUsages::INDEX);
        self.queue.write_buffer(&self.corners, 0, bytemuck::cast_slice(&corners));
        self.queue.write_buffer(&self.indices, 0, bytemuck::cast_slice(&indices));
    }

    fn resize(&mut self, size: (u32, u32)) {
        if self.canvas.as_ref().is_some_and(|c| c.size == size) {
            return;
        }
        let d = &self.device;
        let make = |size, format, samples, usage| texture(d, size, format, samples, usage).create_view(&Default::default());
        let (read, small) = (TextureUsages::TEXTURE_BINDING, ((BLOOM_HEIGHT * size.0 / size.1).max(1), BLOOM_HEIGHT));
        let light = make(size, LIGHT, 1, read);
        let bright = make(small, LIGHT, 1, read);
        let bloom = make(small, LIGHT, 1, read);
        let picture = texture(d, size, PICTURE, 1, read | TextureUsages::COPY_SRC);
        let view = picture.create_view(&Default::default());
        let from = |pipe, source| {
            group(d, pipe, &[(0, BindingResource::TextureView(source)), (1, BindingResource::Sampler(&self.sampler))])
        };
        self.canvas = Some(Canvas {
            size,
            light_many: make(size, LIGHT, SAMPLES, TextureUsages::empty()),
            depth: make(size, DEPTH, SAMPLES, TextureUsages::empty()),
            to_bright: from(&self.bright_pipe, &light),
            to_bloom: from(&self.blur_pipe, &bright),
            to_copy: from(&self.copy_pipe, &view),
            to_final: group(
                d,
                &self.final_pipe,
                &[
                    (0, BindingResource::TextureView(&light)),
                    (1, BindingResource::Sampler(&self.sampler)),
                    (2, BindingResource::TextureView(&bloom)),
                ],
            ),
            light,
            bright,
            bloom,
            picture,
        });
    }

    /// Draws the world into the picture, which `pixels` reads and `show` copies to a window.
    pub fn draw(&mut self, game: &Game, w: &World, size: (u32, u32), extra: &Extra) {
        let size = (size.0.max(1), size.1.max(1));
        self.resize(size);
        let now = w.tick + extra.after;
        let (eye, target) = camera(game, w);
        let (eye, target) = (eye + shaken(w, now), target + shaken(w, now));
        let view = view(eye, target, size);

        let mut things: Vec<f32> = Vec::new();
        let mut draws: Vec<(usize, Range<u32>)> = Vec::new();
        for (i, kind) in game.kinds.iter().enumerate().filter(|(i, _)| !self.meshes[*i].0.is_empty()) {
            let from = things.len() as u32 / 16;
            for t in w.things.iter().filter(|t| t.alive && t.kind == i) {
                let p = &kind.paint;
                let [wide, high] = squashed(t, now);
                let flash = t.flash.filter(|f| now < f + FLASH).map_or(0.0, |f| 1.0 - (now - f) as f32 / FLASH as f32);
                let [r, g, b] = p.color.map(|c| c + (1.0 - c) * flash);
                // Squashed toward its feet.
                let ([x, y, z], low) = (t.at, self.half[i] * (1.0 - high));
                things.extend([x, y - low, z, p.pattern as f32]);
                things.extend(t.pose().rotation.to_array());
                things.extend([r, g, b, p.glow + flash, p.metal, p.rough, wide, high]);
            }
            let to = things.len() as u32 / 16;
            if to > from {
                draws.push((i, from..to));
            }
        }
        self.draws = draws.len();
        self.triangles = draws.iter().map(|(kind, all)| self.meshes[*kind].0.len() / 3 * all.len()).sum();
        // Sparks are always the same few triangles, so they do not count for the budget.
        let from = things.len() as u32 / 16;
        for burst in &w.show.bursts {
            let [r, g, b] = game.kinds[burst.2].paint.color;
            for (at, left) in sparks(*burst, now) {
                things.extend([
                    at.x,
                    at.y,
                    at.z,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    1.0,
                    r,
                    g,
                    b,
                    2.5 * left,
                    0.0,
                    1.0,
                    0.13 * left,
                    0.13 * left,
                ]);
            }
        }
        draws.push((game.kinds.len(), from..things.len() as u32 / 16));
        if self.things.size() < things.len() as u64 * 4 {
            self.things = buffer(&self.device, things.len() * 8, BufferUsages::VERTEX);
        }
        self.queue.write_buffer(&self.things, 0, bytemuck::cast_slice(&things));
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals(game, w, eye, target, view)));

        let flat = over(game, w, target, view, size, extra);
        // From pixels to the graphics card's -1 to 1.
        let (x, y) = (2.0 / size.0 as f32, 2.0 / size.1 as f32);
        let rects: Vec<[f32; 8]> =
            flat.rects.iter().map(|r| [r[0] * x - 1.0, 1.0 - r[1] * y, r[2] * x, -r[3] * y, r[4], r[5], r[6], r[7]]).collect();
        if self.rects.size() < rects.len() as u64 * 32 {
            self.rects = buffer(&self.device, rects.len() * 64, BufferUsages::VERTEX);
        }
        self.queue.write_buffer(&self.rects, 0, bytemuck::cast_slice(&rects));

        let Some(c) = &self.canvas else { return };
        let mut work = self.device.create_command_encoder(&Default::default());
        let all = |pass: &mut RenderPass| {
            pass.set_vertex_buffer(0, self.corners.slice(..));
            pass.set_vertex_buffer(1, self.things.slice(..));
            pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
            for (kind, which) in &draws {
                let (indices, base) = &self.meshes[*kind];
                pass.draw_indexed(indices.clone(), *base, which.clone());
            }
        };
        {
            let mut pass = work.begin_render_pass(&RenderPassDescriptor {
                depth_stencil_attachment: depth(&self.shadow, StoreOp::Store),
                ..Default::default()
            });
            pass.set_pipeline(&self.shadow_pipe);
            pass.set_bind_group(0, &self.shadow_group, &[]);
            all(&mut pass);
        }
        {
            let mut pass = work.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(attachment(&c.light_many, Some(&c.light), LoadOp::Clear(Color::BLACK)))],
                depth_stencil_attachment: depth(&c.depth, StoreOp::Discard),
                ..Default::default()
            });
            pass.set_pipeline(&self.thing_pipe);
            pass.set_bind_group(0, &self.thing_group, &[]);
            all(&mut pass);
            pass.set_pipeline(&self.sky_pipe);
            pass.set_bind_group(0, &self.sky_group, &[]);
            pass.draw(0..3, 0..1);
        }
        let picture = c.picture.create_view(&Default::default());
        for (pipe, from, to) in [
            (&self.bright_pipe, &c.to_bright, &c.bright),
            (&self.blur_pipe, &c.to_bloom, &c.bloom),
            (&self.final_pipe, &c.to_final, &picture),
        ] {
            full(&mut work, pipe, from, to);
        }
        if !rects.is_empty() {
            let mut pass = work.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(attachment(&picture, None, LoadOp::Load))],
                ..Default::default()
            });
            pass.set_pipeline(&self.rect_pipe);
            pass.set_vertex_buffer(0, self.rects.slice(..));
            pass.draw(0..4, 0..rects.len() as u32);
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

/// The same as in shader.wgsl.
#[repr(C)]
#[derive(Clone, Copy)]
struct Globals {
    view: [f32; 16],
    back: [f32; 16],
    sun_view: [f32; 16],
    eye: [f32; 4],
    sun: [f32; 4],
    sky: [f32; 4],
    lights: [[f32; 8]; MOST_LIGHTS],
}

// SAFETY: only 32-bit numbers, so there are no gaps and every value is valid.
unsafe impl bytemuck::Zeroable for Globals {}
unsafe impl bytemuck::Pod for Globals {}

fn globals(game: &Game, w: &World, eye: Vec3, target: Vec3, view: Mat4) -> Globals {
    let four = |v: Vec3, last: f32| [v.x, v.y, v.z, last];
    let sun = Vec3::from(game.look.sun).normalize();
    // Shadows cover what is around the camera's target. Further away there are none, or all of them would be coarse.
    let reach = ((eye - target).length() * 1.6).clamp(10.0, 150.0);
    let texel = 2.0 * reach / SHADOW_SIZE as f32;
    let turned = look_at_mat4(Vec3::ZERO, -sun, upward(sun));
    // Moves in whole steps of a texel, or the edges of shadows would crawl when the camera moves.
    let mut middle = turned.transform_point3(target);
    middle.x = (middle.x / texel).round() * texel;
    middle.y = (middle.y / texel).round() * texel;
    let deep = 4.0 * reach + 1000.0;
    let sun_view = directx::orthographic(-reach, reach, -reach, reach, 0.0, 2.0 * deep)
        * Mat4::from_translation(Vec3::new(-middle.x, -middle.y, -middle.z - deep))
        * turned;

    let mut shining: Vec<_> = w.things.iter().filter(|t| t.alive && game.kinds[t.kind].paint.light > 0.0).collect();
    shining.sort_by(|a, b| {
        let far = |at: [f32; 3]| (Vec3::from(at) - target).length_squared();
        far(a.at).total_cmp(&far(b.at)).then(a.id.cmp(&b.id))
    });
    let mut lights = [[0.0; 8]; MOST_LIGHTS];
    for (to, t) in lights.iter_mut().zip(&shining) {
        let (p, [x, y, z]) = (&game.kinds[t.kind].paint, t.at);
        *to = [x, y, z, p.light, p.color[0], p.color[1], p.color[2], 0.0];
    }
    Globals {
        view: view.to_cols_array(),
        back: view.inverse().to_cols_array(),
        sun_view: sun_view.to_cols_array(),
        eye: four(eye, game.look.fog),
        sun: four(sun, texel),
        sky: four(game.look.sky.into(), shining.len().min(MOST_LIGHTS) as f32),
        lights,
    }
}

/// How long a bar is, in dots.
const BAR: f32 = 62.0;

/// Where each line of the HUD is: left, top, width and height in pixels.
fn places(game: &Game, w: &World, size: (u32, u32), caption: bool) -> Vec<[f32; 4]> {
    let flat = Flat::new(size.1);
    let (wide, high, d) = (size.0 as f32, size.1 as f32, flat.dot);
    let edge = 5.0 * d;
    // A caption has the lowest line for itself.
    let floor = if caption { high - 13.0 * d } else { high };
    let tall = |h: &Hud| if h.button.is_some() { 18.0 * d } else { HIGH * d };
    let mut used: Vec<(&str, f32)> = Vec::new();
    let place = |h: &'_ Hud, above: f32| {
        let text = flat.width(&fill(&h.text, &game.fields, &w.game));
        let long = match (h.bar, h.button) {
            (Some(_), _) => text + BAR * d,
            (_, Some(_)) => text + 7.0 * d,
            _ => text - d,
        };
        let x = match h.at.as_str() {
            a if a.ends_with("left") => edge,
            a if a.ends_with("right") => wide - edge - long,
            _ => (wide - long) / 2.0,
        };
        let all: f32 = game.hud.iter().filter(|o| o.at == h.at).map(tall).sum();
        let y = match h.at.as_str() {
            a if a.starts_with("top") => edge,
            a if a.starts_with("bottom") => floor - edge - all,
            _ => (high - all) / 2.0,
        };
        [x.round(), (y + above).round(), long, if h.button.is_some() { 15.0 * d } else { HIGH * d }]
    };
    let mut out = Vec::new();
    for h in &game.hud {
        // Texts in the same place go below each other.
        let above = used.iter().filter(|u| u.0 == h.at).map(|u| u.1).sum();
        used.push((&h.at, tall(h)));
        out.push(place(h, above));
    }
    out
}

/// The control whose button is at this pixel.
pub fn button_at(game: &Game, w: &World, size: (u32, u32), (x, y): (f32, f32)) -> Option<usize> {
    let all = game.hud.iter().zip(places(game, w, size, false));
    let hit = |[left, top, wide, high]: [f32; 4]| (left..left + wide).contains(&x) && (top..top + high).contains(&y);
    all.filter(|(_, place)| hit(*place)).find_map(|(h, _)| h.button)
}

/// Everything flat that lies over the game.
fn over(game: &Game, w: &World, target: Vec3, view: Mat4, size: (u32, u32), extra: &Extra) -> Flat {
    let mut flat = Flat::new(size.1);
    let (wide, high, d) = (size.0 as f32, size.1 as f32, flat.dot);
    if extra.labels {
        labels(game, w, target, view, (wide, high), &mut flat);
    }
    let edge = 5.0 * d;
    for (h, [x, y, long, tall]) in game.hud.iter().zip(places(game, w, size, !extra.caption.is_empty())) {
        let text = fill(&h.text, &game.fields, &w.game);
        if h.button.is_some() {
            flat.rect(x, y, long, tall, [0.0, 0.0, 0.0, 0.5]);
            flat.frame([x, y, long, tall], WHITE);
            flat.text(x + 4.0 * d, y + 4.0 * d, &text, WHITE);
            continue;
        }
        flat.bold(x, y, &text, WHITE);
        if let Some((field, of)) = h.bar {
            let now = match w.game[field] {
                Value::Int(n) => n as f32,
                Value::Float(n) => n as f32,
                _ => 0.0,
            };
            let (x, full) = (x + long - BAR * d, (now / of).clamp(0.0, 1.0));
            flat.rect(x, y, BAR * d, 7.0 * d, [0.0, 0.0, 0.0, 0.6]);
            // Red when little is left.
            let color = if full > 0.3 { WHITE } else { [1.0, 0.35, 0.25, 1.0] };
            flat.rect(x + d, y + d, (BAR - 2.0) * d * full, 5.0 * d, color);
        }
    }
    if let Some(over) = w.over.as_ref().filter(|_| extra.banner) {
        let text = match over {
            Over::Won => "You won - F5 plays again".to_string(),
            Over::Lost(why) => format!("You lost: {why} - F5 plays again"),
        };
        flat.plate(((wide - flat.width(&text)) / 2.0).round(), (high * 0.3).round(), &text, WHITE);
    }
    if !extra.caption.is_empty() {
        flat.plate(edge, high - edge - 7.0 * d, &extra.caption, WHITE);
    }
    if !extra.alarm.is_empty() {
        let lines = wrap(&extra.alarm, ((wide - 2.0 * edge) / flat.width(" ")) as usize);
        flat.rect(0.0, 0.0, wide, 2.0 * edge + lines.len() as f32 * HIGH * d, [0.35, 0.02, 0.02, 0.92]);
        for (i, line) in lines.iter().enumerate() {
            flat.text(edge, edge + i as f32 * HIGH * d, line, WHITE);
        }
    }
    flat
}

/// A box around each thing on the screen, with the same names as in the description of the world.
fn labels(game: &Game, w: &World, target: Vec3, view: Mat4, (wide, high): (f32, f32), flat: &mut Flat) {
    let sizes = sizes(game);
    let mut all: Vec<_> = w.things.iter().filter(|t| t.alive).collect();
    if all.len() > MOST_LABELS {
        all.sort_by(|a, b| {
            let far = |at: [f32; 3]| (Vec3::from(at) - target).length_squared();
            far(a.at).total_cmp(&far(b.at)).then(a.id.cmp(&b.id))
        });
        all.truncate(MOST_LABELS);
    }
    for t in all {
        let (kind, size) = (&game.kinds[t.kind], sizes[t.kind]);
        let pose = t.pose();
        let corners: Vec<_> = (0..8)
            .map(|i| size * Vec3::new([-1.0, 1.0][i & 1], [-1.0, 1.0][i >> 1 & 1], [-1.0, 1.0][i >> 2]))
            .map(|c| view * (pose.rotation * c + pose.translation).extend(1.0))
            .collect();
        // What is behind the camera has no place on the screen, so edges that go there are cut off in front of it.
        let edges = (0..8).flat_map(|a| [1, 2, 4].map(|b| (corners[a], corners[a ^ b])));
        let seen: Vec<Vec4> = edges
            .filter(|(a, b)| a.w.max(b.w) > 0.05)
            .map(|(a, b)| if a.w > 0.05 { a } else { a.lerp(b, (0.05 - a.w) / (b.w - a.w)) })
            .collect();
        if seen.is_empty() {
            continue;
        }
        let on_screen = |c: &Vec4| ((c.x / c.w * 0.5 + 0.5) * wide, (0.5 - c.y / c.w * 0.5) * high);
        let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in seen.iter().map(on_screen) {
            (left, right) = (left.min(x), right.max(x));
            (top, bottom) = (top.min(y), bottom.max(y));
        }
        if right < 0.0 || left > wide || bottom < 0.0 || top > high {
            continue;
        }
        // Just outside the picture is far enough.
        let out = 2.0 * flat.dot;
        (left, right) = (left.max(-out), right.min(wide + out));
        (top, bottom) = (top.max(-out), bottom.min(high + out));
        let color = match kind.body {
            Body::None => [0.8, 0.8, 0.8, 1.0],
            Body::Trigger => [1.0, 0.85, 0.2, 1.0],
            Body::Fixed => [0.45, 0.75, 1.0, 1.0],
            Body::Moving | Body::Dynamic => [1.0, 0.55, 0.9, 1.0],
            Body::Character => [0.4, 1.0, 0.5, 1.0],
        };
        flat.frame([left, top, right - left, bottom - top], color);
        let line = 11.0 * flat.dot;
        flat.plate(left.max(2.0 * flat.dot), (top - line).clamp(2.0 * flat.dot, high - line), &kind.name, color);
    }
}
