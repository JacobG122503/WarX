//! wgpu renderer: HDR scene (terrain, defenses, decals, troops, effects),
//! bloom, and tonemapped composite onto the output target.

mod ground;
mod lightning;

use crate::camera::Camera;
use crate::sim::fx::{Decal, PKind, Tracer};
use crate::sim::world::F_HEALING;
use crate::sim::{World, CELL, NAV_W, TEAM_COLORS};
use bytemuck::{Pod, Zeroable};
use rayon::prelude::*;
use wgpu::util::DeviceExt;

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DECAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DECAL_RES: u32 = 4096;
/// Not a troop: an exclamation mark floating over one (see units.wgsl).
const MARK_KIND: u32 = 200;
/// A mark's flag (in the high byte): a white flag, for troops running.
const BROKEN_MARK: u32 = 1;
/// Not a troop: a land mine (see units.wgsl).
const MINE_KIND: u32 = 201;
/// Instance flag (in the high byte of kind_flags): placement preview ghost.
const GHOST_FLAG: u8 = 128;

/// Troops the shader animates over time: a running speedster's arcs, Zeus's
/// storm cloud, a cracked Shardplate, a bomber's light, healing and repairs.
fn moves_by_itself(kind_flags: u32, hp: f32) -> bool {
    use crate::sim::Kind;
    (kind_flags >> 8) as u8 & F_HEALING != 0
        || match Kind::from_u8(kind_flags as u8) {
            Some(Kind::Flash | Kind::Bomber | Kind::Zeus) => true,
            Some(Kind::Shardbearer) => hp < 0.6,
            _ => false,
        }
}

/// Barracks: bit 16 = filled; bits 17..24 = the troop kind it turns out.
/// Trucks and tanks: bits 16..32 = the way the hull points, in 65536ths of a turn.
fn high_bits(u: &crate::sim::world::Unit, l: &crate::sim::world::Look) -> u32 {
    if u.kind.is_vehicle() {
        (((l.hull / std::f32::consts::TAU).rem_euclid(1.0) * 65536.0) as u32).min(65535) << 16
    } else if u.kind == crate::sim::Kind::Barracks && u.garrison != crate::sim::world::EMPTY_GARRISON {
        (1 << 16) | ((u.garrison as u32) << 17)
    } else {
        0
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    center: [f32; 2],
    zoom: f32,
    time: f32,
    viewport: [f32; 2],
    map_size: f32,
    cell: f32,
    params: [f32; 4],
    team: [[f32; 4]; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct UnitInstance {
    pos: [f32; 2],
    dir: [f32; 2],
    radius: f32,
    hp: f32,
    team: u32,
    kind_flags: u32,
    flash: f32,
    hit: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct FxInstance {
    a: [f32; 2],
    b: [f32; 2],
    color: [f32; 4],
    width: f32,
    kind: u32,
    fade: f32,
    seed: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct DecalInstance {
    pos: [f32; 2],
    size: f32,
    rot: f32,
    color: [f32; 4],
    kind: u32,
    seed: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostParams {
    texel: [f32; 2],
    mode: f32,
    intensity: f32,
}

struct GrowBuffer {
    buf: wgpu::Buffer,
    cap: u64,
    usage: wgpu::BufferUsages,
    label: &'static str,
}

impl GrowBuffer {
    fn new(device: &wgpu::Device, label: &'static str, usage: wgpu::BufferUsages, cap: u64) -> Self {
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: cap,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { buf, cap, usage, label }
    }

    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let need = data.len() as u64;
        if need > self.cap {
            let cap = need.next_power_of_two();
            *self = Self::new(device, self.label, self.usage, cap);
        }
        queue.write_buffer(&self.buf, 0, data);
    }
}

struct Targets {
    size: (u32, u32),
    ground_view: wgpu::TextureView,
    ground_bg: wgpu::BindGroup,
    hdr_view: wgpu::TextureView,
    bloom_views: Vec<wgpu::TextureView>,
    bloom_sizes: Vec<(u32, u32)>,
    down_bgs: Vec<wgpu::BindGroup>,
    up_bgs: Vec<wgpu::BindGroup>,
    composite_bg: wgpu::BindGroup,
    _bufs: Vec<wgpu::Buffer>,
}

pub struct Renderer {
    pub format: wgpu::TextureFormat,
    globals_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    /// What drawing the ground cache reads: everything but the cache itself.
    terrain_bg: wgpu::BindGroup,
    terrain_bgl: wgpu::BindGroupLayout,
    /// The land beyond the battlefield (terrain::Scenery), and what it was made from.
    land_buf: wgpu::Buffer,
    land_for: Option<Option<crate::sim::terrain::Settings>>,
    terrain_pipe: wgpu::RenderPipeline,
    ground_bgl: wgpu::BindGroupLayout,
    ground_pipe: wgpu::RenderPipeline,
    ground: ground::Cache,
    shadow_pipe: wgpu::RenderPipeline,
    unit_pipe: wgpu::RenderPipeline,
    fx_alpha_pipe: wgpu::RenderPipeline,
    fx_add_pipe: wgpu::RenderPipeline,
    decal_pipe: wgpu::RenderPipeline,
    /// For soot: slides in under existing blood instead of covering it.
    decal_under_pipe: wgpu::RenderPipeline,
    down_pipe: wgpu::RenderPipeline,
    up_pipe: wgpu::RenderPipeline,
    composite_pipe: wgpu::RenderPipeline,
    post_bgl: wgpu::BindGroupLayout,
    composite_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    decal_view: wgpu::TextureView,
    decals_need_clear: bool,
    wall_tex: wgpu::Texture,
    wall_view: wgpu::TextureView,
    /// Cells along a side of the map the wall texture is for.
    wall_w: usize,
    wall_version: u64,
    wall_hp_version: u64,
    wall_hp_time: f32,
    /// The last frame had something in it that moves even while paused.
    pub animated: bool,
    wall_staging: Vec<u8>,
    unit_buf: GrowBuffer,
    fx_buf: GrowBuffer,
    decal_buf: GrowBuffer,
    targets: Option<Targets>,
    units_scratch: Vec<UnitInstance>,
    fx_scratch: Vec<FxInstance>,
    decal_scratch: Vec<DecalInstance>,
    pub bloom_intensity: f32,
    /// Parts of the picture to leave out, for `--bench-draw` (bit each).
    pub skip: u32,
}

/// The walls of a map `w` cells on a side, a texel each.
fn wall_texture(device: &wgpu::Device, w: usize) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("walls"),
        size: wgpu::Extent3d { width: w as u32, height: w as u32, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    (tex, view)
}

fn terrain_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    decals: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    walls: &wgpu::TextureView,
    land: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("terrain_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(decals) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(walls) },
            wgpu::BindGroupEntry { binding: 4, resource: land.as_entire_binding() },
        ],
    })
}

fn shader(device: &wgpu::Device, label: &str, src: &str, with_common: bool) -> wgpu::ShaderModule {
    let code = if with_common {
        format!("{}\n{}", include_str!("shaders/common.wgsl"), src)
    } else {
        src.to_string()
    };
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(code.into()),
    })
}

/// Paint underneath what is already there (premultiplied destination-over).
const UNDER: wgpu::BlendState = {
    let c = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState { color: c, alpha: c }
};

const ADDITIVE: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

#[allow(clippy::too_many_arguments)]
fn pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    vs: &str,
    fs: &str,
    buffers: &[wgpu::VertexBufferLayout],
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

fn tex_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn uniform_entry(binding: u32, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

const UNIT_ATTRS: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![
    0 => Float32x2, 1 => Float32x2, 2 => Float32, 3 => Float32,
    4 => Uint32, 5 => Uint32, 6 => Float32, 7 => Float32
];
const FX_ATTRS: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
    0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32,
    4 => Uint32, 5 => Float32, 6 => Float32
];
const DECAL_ATTRS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x2, 1 => Float32, 2 => Float32, 3 => Float32x4, 4 => Uint32, 5 => Float32
];

impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals_bgl"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals_bg"),
            layout: &globals_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals_buf.as_entire_binding() }],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        // Persistent decal layer.
        let decal_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("decals"),
            size: wgpu::Extent3d { width: DECAL_RES, height: DECAL_RES, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DECAL_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let decal_view = decal_tex.create_view(&Default::default());

        let (wall_tex, wall_view) = wall_texture(device, NAV_W);

        let ground_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ground_bgl"),
            entries: &[tex_entry(0, true), sampler_entry(1), tex_entry(2, false), tex_entry(3, false)],
        });
        let terrain_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("terrain_bgl"),
            entries: &[tex_entry(0, true), sampler_entry(1), tex_entry(2, false), uniform_entry(4, wgpu::ShaderStages::FRAGMENT)],
        });
        let land_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("land"),
            size: std::mem::size_of::<crate::sim::terrain::Scenery>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let terrain_bg = terrain_group(device, &terrain_bgl, &decal_view, &sampler, &wall_view, &land_buf);

        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene_layout"),
            bind_group_layouts: &[&globals_bgl],
            push_constant_ranges: &[],
        });
        let ground_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ground_layout"),
            bind_group_layouts: &[&globals_bgl, &ground_bgl],
            push_constant_ranges: &[],
        });
        let terrain_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("terrain_layout"),
            bind_group_layouts: &[&globals_bgl, &terrain_bgl],
            push_constant_ranges: &[],
        });

        let ground_mod = shader(device, "ground", include_str!("shaders/ground.wgsl"), true);
        let unit_mod = shader(device, "units", include_str!("shaders/units.wgsl"), true);
        let fx_mod = shader(device, "fx", include_str!("shaders/fx.wgsl"), true);
        let decal_mod = shader(device, "decal", include_str!("shaders/decal.wgsl"), true);
        let post_mod = shader(device, "post", include_str!("shaders/post.wgsl"), false);
        let comp_mod = shader(device, "composite", include_str!("shaders/composite.wgsl"), false);

        let unit_vb = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<UnitInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &UNIT_ATTRS,
        };
        let fx_vb = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<FxInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &FX_ATTRS,
        };
        let decal_vb = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<DecalInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &DECAL_ATTRS,
        };
        let premul = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);

        let ground_pipe =
            pipeline(device, "ground", &ground_layout, &ground_mod, "vs_full", "fs_ground", &[], HDR_FORMAT, None);
        let terrain_pipe =
            pipeline(device, "terrain", &terrain_layout, &ground_mod, "vs_terrain", "fs_terrain", &[], HDR_FORMAT, None);
        let shadow_pipe = pipeline(
            device, "unit_shadow", &scene_layout, &unit_mod, "vs_shadow", "fs_shadow",
            &[unit_vb.clone()], HDR_FORMAT, premul,
        );
        let unit_pipe = pipeline(
            device, "units", &scene_layout, &unit_mod, "vs_unit", "fs_unit",
            &[unit_vb], HDR_FORMAT, premul,
        );
        let fx_alpha_pipe = pipeline(
            device, "fx_alpha", &scene_layout, &fx_mod, "vs_fx", "fs_fx",
            &[fx_vb.clone()], HDR_FORMAT, premul,
        );
        let fx_add_pipe =
            pipeline(device, "fx_add", &scene_layout, &fx_mod, "vs_fx", "fs_fx", &[fx_vb], HDR_FORMAT, Some(ADDITIVE));
        let decal_pipe = pipeline(
            device, "decal", &scene_layout, &decal_mod, "vs_decal", "fs_decal",
            &[decal_vb.clone()], DECAL_FORMAT, premul,
        );
        let decal_under_pipe = pipeline(
            device, "decal_under", &scene_layout, &decal_mod, "vs_decal", "fs_decal",
            &[decal_vb], DECAL_FORMAT, Some(UNDER),
        );

        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post_bgl"),
            entries: &[tex_entry(0, true), sampler_entry(1), uniform_entry(2, wgpu::ShaderStages::FRAGMENT)],
        });
        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("composite_bgl"),
            entries: &[
                tex_entry(0, true),
                sampler_entry(1),
                uniform_entry(2, wgpu::ShaderStages::FRAGMENT),
                tex_entry(3, true),
            ],
        });
        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post_layout"),
            bind_group_layouts: &[&post_bgl],
            push_constant_ranges: &[],
        });
        let comp_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("comp_layout"),
            bind_group_layouts: &[&composite_bgl],
            push_constant_ranges: &[],
        });
        let down_pipe = pipeline(device, "bloom_down", &post_layout, &post_mod, "vs_full", "fs_down", &[], HDR_FORMAT, None);
        let up_pipe =
            pipeline(device, "bloom_up", &post_layout, &post_mod, "vs_full", "fs_up", &[], HDR_FORMAT, Some(ADDITIVE));
        let composite_pipe =
            pipeline(device, "composite", &comp_layout, &comp_mod, "vs_full", "fs_composite", &[], format, None);

        let vb = wgpu::BufferUsages::VERTEX;
        let r = Self {
            format,
            globals_buf,
            globals_bg,
            terrain_bg,
            terrain_bgl,
            land_buf,
            land_for: None,
            terrain_pipe,
            ground_bgl,
            ground_pipe,
            ground: ground::Cache::default(),
            shadow_pipe,
            unit_pipe,
            fx_alpha_pipe,
            fx_add_pipe,
            decal_pipe,
            decal_under_pipe,
            down_pipe,
            up_pipe,
            composite_pipe,
            post_bgl,
            composite_bgl,
            sampler,
            decal_view,
            decals_need_clear: true,
            wall_tex,
            wall_view,
            wall_w: NAV_W,
            wall_version: 0,
            wall_hp_version: 0,
            wall_hp_time: 0.0,
            animated: false,
            wall_staging: vec![0; NAV_W * NAV_W * 4],
            unit_buf: GrowBuffer::new(device, "units", vb, 1 << 20),
            fx_buf: GrowBuffer::new(device, "fx", vb, 1 << 20),
            decal_buf: GrowBuffer::new(device, "decals", vb, 1 << 16),
            targets: None,
            units_scratch: Vec::new(),
            fx_scratch: Vec::new(),
            decal_scratch: Vec::new(),
            bloom_intensity: 0.7,
            skip: 0,
        };
        r.upload_walls(queue, &ground::Cells { min: (0, 0), max: (NAV_W, NAV_W) });
        r
    }

    fn upload_walls(&self, queue: &wgpu::Queue, area: &ground::Cells) {
        let (x, y) = area.min;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.wall_tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: x as u32, y: y as u32, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &self.wall_staging,
            wgpu::TexelCopyBufferLayout {
                offset: ((y * self.wall_w + x) * 4) as u64,
                bytes_per_row: Some(self.wall_w as u32 * 4),
                rows_per_image: Some(self.wall_w as u32),
            },
            wgpu::Extent3d {
                width: (area.max.0 - x) as u32,
                height: (area.max.1 - y) as u32,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Bring the ground cache up to date: draws only what came into view or
    /// changed since the last frame.
    fn draw_terrain(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let t = self.targets.as_ref().unwrap();
        let parts = self.ground.take_stale();
        if parts.is_empty() {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("terrain"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &t.ground_view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.terrain_pipe);
        pass.set_bind_group(0, &self.globals_bg, &[]);
        pass.set_bind_group(1, &self.terrain_bg, &[]);
        for p in parts {
            pass.set_scissor_rect(p.x, p.y, p.w, p.h);
            pass.draw(0..3, p.wrap..p.wrap + 1);
        }
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if let Some(t) = &self.targets {
            if t.size == size {
                return;
            }
        }
        let (w, h) = (size.0.max(1), size.1.max(1));
        let hdr = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hdr"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let hdr_view = hdr.create_view(&Default::default());

        let ground = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ground_cache"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let ground_view = ground.create_view(&Default::default());
        let ground_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ground_bg"),
            layout: &self.ground_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&self.decal_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.wall_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&ground_view) },
            ],
        });
        self.ground.forget();

        let bw = (w / 2).max(1);
        let bh = (h / 2).max(1);
        let levels = ((bw.min(bh) as f32).log2().floor() as u32).saturating_sub(3).clamp(1, 6);
        let bloom = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bloom"),
            size: wgpu::Extent3d { width: bw, height: bh, depth_or_array_layers: 1 },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let mut bloom_views = Vec::new();
        let mut bloom_sizes = Vec::new();
        for l in 0..levels {
            bloom_views.push(bloom.create_view(&wgpu::TextureViewDescriptor {
                label: Some("bloom_mip"),
                base_mip_level: l,
                mip_level_count: Some(1),
                ..Default::default()
            }));
            bloom_sizes.push(((bw >> l).max(1), (bh >> l).max(1)));
        }

        let mut bufs = Vec::new();
        let mut make_bg = |device: &wgpu::Device, src: &wgpu::TextureView, params: PostParams| {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("post_params"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("post_bg"),
                layout: &self.post_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: buf.as_entire_binding() },
                ],
            });
            bufs.push(buf);
            bg
        };

        let mut down_bgs = Vec::new();
        for l in 0..levels as usize {
            let (src, src_size) = if l == 0 { (&hdr_view, (w, h)) } else { (&bloom_views[l - 1], bloom_sizes[l - 1]) };
            down_bgs.push(make_bg(
                device,
                src,
                PostParams {
                    texel: [1.0 / src_size.0 as f32, 1.0 / src_size.1 as f32],
                    mode: if l == 0 { 1.0 } else { 0.0 },
                    intensity: 1.0,
                },
            ));
        }
        let mut up_bgs = Vec::new();
        for l in 1..levels as usize {
            let s = bloom_sizes[l];
            up_bgs.push(make_bg(
                device,
                &bloom_views[l],
                PostParams { texel: [1.0 / s.0 as f32, 1.0 / s.1 as f32], mode: 0.0, intensity: 1.0 },
            ));
        }
        let comp_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("composite_params"),
            contents: bytemuck::bytes_of(&PostParams { texel: [0.0; 2], mode: 0.0, intensity: self.bloom_intensity }),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let composite_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("composite_bg"),
            layout: &self.composite_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&hdr_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: comp_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&bloom_views[0]) },
            ],
        });
        bufs.push(comp_buf);

        self.targets = Some(Targets {
            size,
            ground_view,
            ground_bg,
            hdr_view,
            bloom_views,
            bloom_sizes,
            down_bgs,
            up_bgs,
            composite_bg,
            _bufs: bufs,
        });
    }

    pub fn clear_decals(&mut self) {
        self.decals_need_clear = true;
    }

    /// Render one frame of the battlefield into `target` (cleared first).
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
        world: &World,
        new_decals: &[Decal],
        preview: Option<crate::scenarios::FormationPreview>,
        cam: &Camera,
        time: f32,
        grid_alpha: f32,
    ) {
        // A map of another size: the walls go in a texture of its size.
        if world.walls.w != self.wall_w {
            let w = world.walls.w;
            (self.wall_tex, self.wall_view) = wall_texture(device, w);
            self.terrain_bg =
                terrain_group(device, &self.terrain_bgl, &self.decal_view, &self.sampler, &self.wall_view, &self.land_buf);
            (self.wall_w, self.wall_staging, self.wall_version) = (w, vec![0; w * w * 4], 0);
            // The ground cache reads the walls too.
            self.targets = None;
        }
        self.ensure_targets(device, size);
        // The land beyond the battlefield: all of the ground is drawn again.
        if self.land_for != Some(world.land) {
            self.land_for = Some(world.land);
            queue.write_buffer(&self.land_buf, 0, bytemuck::bytes_of(&crate::sim::terrain::scenery(world.land.as_ref())));
            self.ground.forget();
        }

        // Whole pixels, so that the ground can be reused as the camera moves.
        let at = (cam.center.as_dvec2() * cam.zoom as f64).round();
        let cam = &Camera { center: (at / cam.zoom as f64).as_vec2(), ..cam.clone() };
        let corner = self.ground.look(at.as_i64vec2(), cam.zoom, grid_alpha, size);

        // ---- globals
        let mut team = [[0.0f32; 4]; 8];
        for (i, c) in TEAM_COLORS.iter().enumerate() {
            team[i] = [c[0], c[1], c[2], 1.0];
        }
        let globals = Globals {
            center: cam.center.to_array(),
            zoom: cam.zoom,
            time,
            viewport: [size.0 as f32, size.1 as f32],
            map_size: world.size(),
            cell: CELL,
            params: [grid_alpha, world.walls.w as f32, corner.0 as f32, corner.1 as f32],
            team,
        };
        queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));

        // ---- walls
        // Layout changes upload at once; hit-point-only changes (damage, repair)
        // at most a few times a second.
        let hp_due = world.walls.hp_version != self.wall_hp_version && (time - self.wall_hp_time).abs() > 0.2;
        if world.walls.version != self.wall_version || hp_due {
            self.wall_version = world.walls.version;
            self.wall_hp_version = world.walls.hp_version;
            self.wall_hp_time = time;
            let changed = ground::wall_changes(&mut self.wall_staging, &world.walls);
            for area in &changed {
                self.upload_walls(queue, area);
                self.ground.walls_changed(area, cam);
            }
        }
        self.draw_terrain(encoder);

        // ---- decals
        if self.decals_need_clear {
            self.decals_need_clear = false;
            let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("decal_clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.decal_view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }
        if !new_decals.is_empty() {
            self.decal_scratch.clear();
            // Soot (kind 2) first, then blood and bodies.
            let soot = new_decals.iter().filter(|d| d.kind == 2);
            let n_soot = soot.clone().count() as u32;
            let rest = new_decals.iter().filter(|d| d.kind != 2);
            self.decal_scratch.extend(soot.chain(rest).map(|d| DecalInstance {
                pos: d.pos.to_array(),
                size: d.size,
                rot: d.rot,
                color: d.color,
                kind: d.kind,
                seed: d.seed,
            }));
            self.decal_buf.write(device, queue, bytemuck::cast_slice(&self.decal_scratch));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("decal_stamp"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.decal_view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.globals_bg, &[]);
            pass.set_vertex_buffer(0, self.decal_buf.buf.slice(..));
            pass.set_pipeline(&self.decal_under_pipe);
            pass.draw(0..6, 0..n_soot);
            pass.set_pipeline(&self.decal_pipe);
            pass.draw(0..6, n_soot..self.decal_scratch.len() as u32);
        }

        // ---- unit instances
        let view_min = cam.screen_to_world(glam::Vec2::ZERO) - glam::Vec2::splat(9.0);
        let view_max = cam.screen_to_world(glam::Vec2::new(size.0 as f32, size.1 as f32)) + glam::Vec2::splat(9.0);
        // Battle updates can be fewer than frames: draw in between them.
        let (lag, ago) = (world.lag, world.lag_time());
        self.units_scratch.clear();
        // Mines lie under everyone.
        self.units_scratch.extend(world.mines.iter().filter(|m| m.pos.cmpge(view_min).all() && m.pos.cmple(view_max).all()).map(|m| UnitInstance {
            pos: m.pos.to_array(),
            dir: [0.0, -1.0],
            radius: 0.45,
            hp: 1.0,
            team: m.team as u32,
            kind_flags: MINE_KIND,
            flash: 0.0,
            hit: 0.0,
        }));
        let instance = |u: &crate::sim::world::Unit| {
            if u.pos.x < view_min.x || u.pos.y < view_min.y || u.pos.x > view_max.x || u.pos.y > view_max.y {
                return None;
            }
            if u.kind == crate::sim::Kind::Flag {
                return None;
            }
            let s = u.kind.stats();
            let l = u.look(lag);
            let mut flags = u.flags & F_HEALING;
            // A carrier letting its troops out has its ramp down.
            if u.kind == crate::sim::Kind::Carrier && u.task == crate::sim::world::TASK_UNLOAD {
                flags |= F_HEALING;
            }
            Some(UnitInstance {
                pos: l.pos.to_array(),
                dir: l.dir.to_array(),
                radius: s.radius,
                hp: (u.hp / s.hp).clamp(0.0, 1.0),
                team: u.team as u32,
                kind_flags: u.kind as u32 | ((flags as u32) << 8) | high_bits(u, &l),
                flash: l.flash,
                hit: l.hit,
            })
        };
        self.units_scratch.par_extend(world.units.par_iter().filter_map(instance));
        // Anything in view that moves by itself, even with the battle paused?
        self.animated = world.flags().any(|u| u.pos.cmpge(view_min).all() && u.pos.cmple(view_max).all())
            || self.units_scratch.iter().any(|u| u.radius * cam.zoom > 1.0 && moves_by_itself(u.kind_flags, u.hp));
        // Flags fly above the crowd around them.
        self.units_scratch.extend(world.flags().map(|u| UnitInstance {
            pos: u.pos.to_array(),
            dir: u.dir.to_array(),
            radius: u.kind.stats().radius,
            hp: (u.hp / u.kind.stats().hp).clamp(0.0, 1.0),
            team: u.team as u32,
            kind_flags: u.kind as u32,
            flash: u.flash,
            hit: u.hit,
        }));
        // Exclamation marks over troops that just heard (or carry) news, in
        // the color of the team it's about. A
        // scout's stays readable however far out the camera is.
        self.units_scratch.par_extend(world.units.par_iter().filter(|u| u.alert > 0.0).filter_map(|u| {
            if u.pos.x < view_min.x || u.pos.y < view_min.y || u.pos.x > view_max.x || u.pos.y > view_max.y {
                return None;
            }
            let scout = u.kind == crate::sim::Kind::Scout;
            Some(UnitInstance {
                pos: u.look(lag).pos.to_array(),
                dir: [0.0, -1.0],
                radius: if scout { 0.8 } else { 0.42 },
                hp: if scout { 7.0 } else { 0.0 },
                team: u.alert_team as u32,
                kind_flags: MARK_KIND,
                flash: u.alert,
                hit: u.kind.stats().radius,
            })
        }));
        // A white flag over troops that have broken and are running, gone
        // once they rally. (Not over one with news to tell: that mark first.)
        self.units_scratch.par_extend(world.units.par_iter().filter(|u| u.mood == crate::sim::world::command::MOOD_BROKEN && u.alert <= 0.0).filter_map(|u| {
            if u.pos.x < view_min.x || u.pos.y < view_min.y || u.pos.x > view_max.x || u.pos.y > view_max.y {
                return None;
            }
            Some(UnitInstance {
                pos: u.look(lag).pos.to_array(),
                dir: [0.0, -1.0],
                radius: 0.42,
                hp: 0.0,
                team: u.team as u32,
                kind_flags: MARK_KIND | (BROKEN_MARK << 8),
                flash: 0.5,
                hit: u.kind.stats().radius,
            })
        }));
        // Ghost outlines for a formation being dragged out.
        if let Some(pv) = preview {
            let radius = pv.kind.stats().radius;
            let flags = (GHOST_FLAG as u32) << 8 | pv.kind as u32;
            let scratch = &mut self.units_scratch;
            let ghost_dir = pv.facing.to_array();
            crate::scenarios::preview_positions(&pv, |p| {
                if scratch.len() >= 600_000
                    || p.x < view_min.x
                    || p.y < view_min.y
                    || p.x > view_max.x
                    || p.y > view_max.y
                    || p.x < radius
                    || p.y < radius
                    || p.x > world.size() - radius
                    || p.y > world.size() - radius
                    || crate::sim::walls::blocks_move(world.walls.at(p))
                {
                    return;
                }
                scratch.push(UnitInstance {
                    pos: p.to_array(),
                    dir: ghost_dir,
                    radius,
                    hp: 1.0,
                    team: pv.team as u32,
                    kind_flags: flags,
                    flash: 0.0,
                    hit: 0.0,
                });
            });
        }
        let n_units = self.units_scratch.len() as u32;
        self.unit_buf.write(device, queue, bytemuck::cast_slice(&self.units_scratch));

        // ---- fx instances: alpha-blended first, then additive
        self.fx_scratch.clear();
        for p in world.fx.particles.iter().filter(|p| !p.kind.additive()) {
            self.fx_scratch.push(particle_instance(&p.back(ago)));
        }
        let n_alpha = self.fx_scratch.len() as u32;
        for p in world.fx.particles.iter().filter(|p| p.kind.additive()) {
            self.fx_scratch.push(particle_instance(&p.back(ago)));
        }
        // Hundreds of beams at once would add up to a white wall: dimmer
        // the more there are.
        let dim = (60.0 / world.fx.beams.len().max(60) as f32).powf(0.65);
        for b in &world.fx.beams {
            let life = (b.life + ago).min(b.max_life);
            self.fx_scratch.push(FxInstance {
                a: b.from.to_array(),
                b: b.to.to_array(),
                color: [b.color[0], b.color[1], b.color[2], dim],
                width: b.width,
                kind: 7,
                fade: life / b.max_life,
                seed: b.seed,
            });
        }
        let bolts = world.tracers.iter().filter(|tr| tr.style == 4).count();
        for tr in &world.tracers {
            // A railgun slug is seen as the beam it leaves (above).
            if tr.lethal {
                continue;
            }
            let tr = &Tracer { t: (tr.t - ago).max(0.0), ..*tr };
            if tr.style == 3 {
                push_lightning(&mut self.fx_scratch, tr);
                continue;
            }
            if tr.style == 4 {
                lightning::push(&mut self.fx_scratch, tr, bolts);
                continue;
            }
            let k = (tr.t / tr.dur).min(1.0);
            let dir = (tr.to - tr.from).normalize_or_zero();
            let mut head = tr.from.lerp(tr.to, k);
            let travelled = tr.from.distance(head);
            let mut tail = head - dir * tr.len.min(travelled.max(0.3));
            if tr.style == 2 {
                // Mortar shell: fake an arc by lifting it toward the top of the
                // screen mid-flight (reads as height with the top-left light).
                let lift = |kk: f32| glam::Vec2::new(0.0, -4.0 * kk * (1.0 - kk) * tr.from.distance(tr.to) * 0.22);
                let k0 = (k - 0.03).max(0.0);
                tail = tr.from.lerp(tr.to, k0) + lift(k0);
                head += lift(k);
            }
            self.fx_scratch.push(FxInstance {
                a: tail.to_array(),
                b: head.to_array(),
                color: [tr.color[0], tr.color[1], tr.color[2], 1.0],
                width: tr.width,
                kind: 1,
                fade: 1.0,
                seed: 0.0,
            });
        }
        let n_fx = self.fx_scratch.len() as u32;
        self.fx_buf.write(device, queue, bytemuck::cast_slice(&self.fx_scratch));

        let t = self.targets.as_ref().unwrap();

        // ---- scene pass (HDR)
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.hdr_view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.globals_bg, &[]);
            let draws = |part: u32| self.skip & (1 << part) == 0;
            if draws(1) {
                pass.set_pipeline(&self.ground_pipe);
                pass.set_bind_group(1, &t.ground_bg, &[]);
                pass.draw(0..3, 0..1);
            }
            if n_units > 0 {
                pass.set_vertex_buffer(0, self.unit_buf.buf.slice(..));
                if draws(2) {
                    pass.set_pipeline(&self.shadow_pipe);
                    pass.draw(0..6, 0..n_units);
                }
                if draws(3) {
                    pass.set_pipeline(&self.unit_pipe);
                    pass.draw(0..6, 0..n_units);
                }
            }
            if n_fx > 0 && draws(4) {
                pass.set_vertex_buffer(0, self.fx_buf.buf.slice(..));
                if n_alpha > 0 {
                    pass.set_pipeline(&self.fx_alpha_pipe);
                    pass.draw(0..6, 0..n_alpha);
                }
                if n_fx > n_alpha {
                    pass.set_pipeline(&self.fx_add_pipe);
                    pass.draw(0..6, n_alpha..n_fx);
                }
            }
        }

        // ---- bloom
        let levels = if self.skip & (1 << 5) == 0 { t.bloom_views.len() } else { 0 };
        for (l, bg) in t.down_bgs.iter().enumerate().take(levels) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bloom_down"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.bloom_views[l],
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.down_pipe);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..3, 0..1);
        }
        for l in (1..levels).rev() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bloom_up"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.bloom_views[l - 1],
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.up_pipe);
            pass.set_bind_group(0, &t.up_bgs[l - 1], &[]);
            pass.draw(0..3, 0..1);
        }
        let _ = &t.bloom_sizes;

        // ---- composite
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.composite_pipe);
            pass.set_bind_group(0, &t.composite_bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn particle_instance(p: &crate::sim::fx::Particle) -> FxInstance {
    let fade = (p.life / p.max_life).clamp(0.0, 1.0);
    let kind = match p.kind {
        PKind::Glow => 0,
        PKind::Smoke => 2,
        PKind::Blood => 3,
        PKind::Ring => 4,
        PKind::Spark => 5,
    };
    FxInstance {
        a: p.pos.to_array(),
        b: p.pos.to_array(),
        color: p.color,
        width: p.size,
        kind,
        fade,
        seed: (p.max_life * 13.37 + p.size * 7.1).fract(),
    }
}

/// A jagged, fading lightning bolt along a tracer (a speedster's trail or
/// thrown bolt; Zeus's are in lightning.rs).
fn push_lightning(out: &mut Vec<FxInstance>, tr: &crate::sim::fx::Tracer) {
    let fade = 1.0 - (tr.t / tr.dur).min(1.0);
    let d = tr.to - tr.from;
    let len = d.length();
    if len < 1e-3 {
        return;
    }
    let side = glam::Vec2::new(-d.y, d.x) / len;
    let segs = ((len / 2.5).ceil() as usize).clamp(2, 14);
    let amp = (len * 0.07).clamp(0.25, 3.5);
    // Stable per bolt, so it doesn't crawl while it fades.
    let seed = (tr.from.x * 12.9898 + tr.from.y * 78.233).sin() * 43758.547;
    let jit = |k: usize| ((seed + k as f32 * 17.13).sin() * 9631.7).fract() * 2.0 - 1.0;
    let mut prev = tr.from;
    for k in 1..=segs {
        let mut p = tr.from + d * (k as f32 / segs as f32);
        if k < segs {
            p += side * jit(k) * amp;
        }
        out.push(FxInstance {
            a: prev.to_array(),
            b: p.to_array(),
            color: [tr.color[0], tr.color[1], tr.color[2], 1.0],
            width: tr.width,
            kind: 1,
            fade,
            seed: 0.0,
        });
        prev = p;
    }
}
