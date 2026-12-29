//! Vehicle VXL meshes share indexed geometry across HVA frames. Each limb
//! draws its instances into the same paletted pages as the tactical blitter.
use super::atlas_growth::ShelfCursor;
use super::batch::{BatchRenderer, BatchTexture};
use super::unit_atlas::{UnitModel, UnitSpriteEntry};
use super::{voxel_gpu, vxl_normals, vxl_raster};
use crate::assets::{asset_manager::AssetManager, vpl_file::VplFile, vxl_file::VxlLimb};
use crate::rules::ruleset::RuleSet;
use crate::rules::voxel_asset_catalog::{VoxelPart, voxel_tilt_half_sizes};
use glam::{Mat3, Mat4, Vec2, Vec3};
use std::{collections::HashMap, ops::Range, sync::Arc};
use wgpu::util::DeviceExt;

const SIZE: u32 = 2048;
const PAGE_LIMIT: usize = 4;
const MAX_PARTS: usize = 4096;
const MAX_INSTANCES: usize = 65536;
// Bound both geometry levels before allocating a dense grid or GPU buffer.
// One isolated voxel emits at most six quads, four 8-byte vertices and
// six u32 indices each, on each of two levels. Page textures are separate.
const CACHE_BYTES: usize = 384 * 1024 * 1024;
const VOXEL_BYTES: usize =
    2 * 6 * (4 * std::mem::size_of::<Vertex>() + 6 * std::mem::size_of::<u32>());
#[derive(Default)]
struct Cost {
    parts: usize,
    voxels: usize,
    volume: usize,
}
impl Cost {
    fn reserve(&mut self, dims: [u8; 3], occupied: usize) -> Option<()> {
        if occupied == 0 || dims.contains(&0) {
            return Some(());
        }
        self.parts = self.parts.checked_add(1)?;
        self.voxels = self.voxels.checked_add(occupied)?;
        self.volume = self
            .volume
            .checked_add(dims.map(usize::from).into_iter().product())?;
        (self.parts <= 256 && self.voxels <= 262144 && self.volume <= 4194304).then_some(())
    }
    fn total(&self, used: usize, parts: usize) -> Option<usize> {
        let bytes = used.checked_add(self.voxels.checked_mul(VOXEL_BYTES)?)?;
        (bytes <= CACHE_BYTES && parts.checked_add(self.parts)? <= MAX_PARTS).then_some(bytes)
    }
}
// Mesh pages count down from the high end; ordinary pose pages count up.
pub(super) const FIRST_MESH_PAGE: usize = 1 << (usize::BITS - 1);

#[derive(Default)]
pub(crate) struct VehicleMeshes {
    lod: usize,
    reserved: usize,
    frame_instances: usize,
    models: HashMap<String, Option<Model>>,
    parts: Vec<Part>,
    palettes: Vec<Arc<VplFile>>,
    pending: Vec<(usize, [[f32; 4]; 4])>,
    slots: Option<ShelfCursor>,
    page: usize,
    gpu: Option<Gpu>,
}

pub(crate) fn opaque_frame(opacity: f32, alpha: Option<i32>, retained: bool) -> bool {
    opacity == 1. && alpha.is_none_or(|v| v == 100) && !retained
}

struct Model {
    hull: Range<usize>,
    guns: Vec<[Range<usize>; 2]>,
    half_sizes: [f32; 2],
}

pub(super) fn limb_matrix(
    draw_matrix: Mat4,
    hva_raw: Option<&[f32; 12]>,
    hva_scale: f32,
    local: Mat4,
) -> Mat4 {
    // Match `vxl_native::prepare_geometry`: HVA translates using limb zero's
    // scale and transforms the model-space bounds `[lo..hi]`; missing HVA
    // bypasses the tailer transform (`Mat4::IDENTITY`).
    let hva = hva_raw.map_or(Mat4::IDENTITY, |raw| vxl_raster::hva_to_mat4(raw, hva_scale));
    draw_matrix * hva * local
}

fn instance_transform(matrix: Mat4, light: Vec3, signed_percent: f32) -> [[f32; 4]; 4] {
    // Store pre-HVA model-space light in the unused 4th row of the affine
    // transform so the vertex shader matches `0x00753D00` lighting without
    // extra instance bytes or dependence on HVA/section scale.
    let mut cols = matrix.to_cols_array_2d();
    cols[0][3] = light.x;
    cols[1][3] = light.y;
    cols[2][3] = light.z;
    cols[3][3] = signed_percent;
    cols
}

// Geometry detail and atlas density are independent. Keep logical sprite
// bounds in world pixels so zoom never changes sorting, bridge splits or Z.
fn mesh_detail(zoom: f32, size: Vec2) -> (usize, f32) {
    let lod = usize::from(zoom <= 0.5);
    let scale = if zoom >= 1.5 && size.max_element() <= (SIZE / 2) as f32 {
        2.0
    } else {
        1.0
    };
    (lod, scale)
}

fn normal_table_len(normals_mode: u8) -> usize {
    match normals_mode {
        2 => 36,
        _ => 245,
    }
}

impl VehicleMeshes {
    pub fn begin_frame(&mut self) {
        self.slots = None;
        self.frame_instances = 0;
        self.page = 0;
        for part in &mut self.parts {
            part.instances.clear();
            part.ranges.clear();
        }
    }

    fn load(&mut self, rules: &RuleSet, assets: &AssetManager, id: &str) -> Option<Model> {
        let model = UnitModel::load(assets, id, Some(rules))?;
        let hull = model.body.as_ref()?;
        let half_sizes = voxel_tilt_half_sizes(hull.vxl())?;
        let mut cost = Cost::default();
        let guns = (0..model.gun_count()).flat_map(|i| {
            let (turret, barrel) = model.gun_parts(i as i32);
            [turret, barrel].into_iter().flatten()
        });
        for part in std::iter::once(hull).chain(guns) {
            for l in &part.vxl().limbs {
                cost.reserve([l.size_x, l.size_y, l.size_z], l.voxels.len())?;
            }
        }
        let reserved = cost.total(self.reserved, self.parts.len())?;
        if self.palettes.len() >= 256 && model.custom_vpl.is_some() {
            return None;
        }
        if self.palettes.is_empty() {
            let vpl = VplFile::from_bytes(assets.get_ref("VOXELS.VPL")?).ok()?;
            if vpl.pages_slice().is_empty() {
                return None;
            }
            self.palettes.push(Arc::new(vpl));
        }
        let palette = match &model.custom_vpl {
            None => 0,
            Some(vpl) => self
                .palettes
                .iter()
                .position(|p| Arc::ptr_eq(p, vpl))
                .unwrap_or_else(|| {
                    self.palettes.push(vpl.clone());
                    self.palettes.len() - 1
                }),
        };
        let mut add = |source: Option<&VoxelPart>| {
            let start = self.parts.len();
            if let Some(source) = source {
                let limbs = &source.vxl().limbs;
                let hva_scale = limbs.first().map_or(1.0, |l| l.scale);
                for (index, limb) in limbs.iter().enumerate() {
                    if limb.voxels.is_empty()
                        || limb.size_x == 0
                        || limb.size_y == 0
                        || limb.size_z == 0
                    {
                        continue;
                    }
                    let size = Vec3::new(limb.size_x as f32, limb.size_y as f32, limb.size_z as f32);
                    let [x, y, z, x1, y1, z1] = limb.bounds;
                    let lo = Vec3::new(x, y, z);
                    let local =
                        Mat4::from_translation(lo) * Mat4::from_scale((Vec3::new(x1, y1, z1) - lo) / size);
                    if !local.is_finite() {
                        continue;
                    }
                    self.parts.push(Part {
                        source: source.clone(),
                        index,
                        palette,
                        hva_scale,
                        local,
                        half: size * 0.5,
                        levels: Default::default(),
                        instances: Vec::new(),
                        ranges: Vec::new(),
                        stream: None,
                    });
                }
            }
            start..self.parts.len()
        };
        let hull = add(Some(hull));
        if hull.is_empty() {
            return None;
        }
        let guns = (0..model.gun_count())
            .map(|i| {
                let (turret, barrel) = model.gun_parts(i as i32);
                [add(turret), add(barrel)]
            })
            .collect();
        self.reserved = reserved;
        Some(Model {
            hull,
            guns,
            half_sizes,
        })
    }

    pub fn request(
        &mut self,
        rules: &RuleSet,
        assets: &AssetManager,
        id: &str,
        gun: Option<usize>,
        frames: [u32; 3],
        zoom: f32,
        pose: impl FnOnce([f32; 2]) -> [Mat4; 3],
    ) -> Option<UnitSpriteEntry> {
        if !self.models.contains_key(id) {
            let model = self.load(rules, assets, id);
            if model.is_none() {
                log::warn!("Vehicle mesh: no usable VXL for {id}, using classic path");
            }
            self.models.insert(id.to_owned(), model);
        }
        let model = self.models[id].as_ref()?;
        let transforms = pose(model.half_sizes);
        let [turret, barrel] = gun.and_then(|i| model.guns.get(i)).cloned().unwrap_or_default();
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        let mut depth = 1.0_f32;
        self.pending.clear();
        let (lighting, diffuse_only) = vxl_raster::mesh_light();
        let percent = f32::from(lighting.intensity_percent);
        let signed_percent = if diffuse_only { -percent } else { percent };
        for (layer, range) in [model.hull.clone(), turret, barrel].into_iter().enumerate() {
            let draw_matrix = transforms[layer];
            let light = Mat3::from_mat4(draw_matrix).transpose() * lighting.direction;
            if !light.is_finite() {
                return None;
            }
            for index in range {
                let part = &self.parts[index];
                let raw = part.source.hva().and_then(|hva| {
                    hva.get_transform(frames[layer], part.index as u32)
                        .or_else(|| hva.get_transform(0, part.index as u32))
                });
                let matrix = limb_matrix(draw_matrix, raw, part.hva_scale, part.local);
                if !matrix.is_finite() {
                    return None;
                }
                let center = matrix.transform_point3(part.half);
                let radius = matrix.x_axis.abs() * part.half.x
                    + matrix.y_axis.abs() * part.half.y
                    + matrix.z_axis.abs() * part.half.z;
                depth = depth.max(center.z.abs() + radius.z);
                let xy = Vec2::new(center.x, -center.y);
                min = min.min(xy - radius.truncate().truncate());
                max = max.max(xy + radius.truncate().truncate());
                self.pending.push((index, instance_transform(matrix, light, signed_percent)));
            }
        }
        if self.pending.is_empty() || !min.is_finite() || !max.is_finite() || !depth.is_finite() {
            return None;
        }
        let origin = min.floor() - Vec2::ONE;
        let size = max.ceil() + Vec2::ONE - origin;
        if size.x <= 0.0 || size.y <= 0.0 || size.x > SIZE as f32 || size.y > SIZE as f32 {
            return None;
        }
        let (lod, scale) = mesh_detail(zoom, size);
        let texels = size * scale;
        let [width, height] = texels.to_array().map(|n| n as u32);
        if width == 0 || height == 0 || width > SIZE || height > SIZE {
            return None;
        }
        let instances = self.frame_instances.checked_add(self.pending.len())?;
        if instances > MAX_INSTANCES {
            return None;
        }
        let slots = self
            .slots
            .get_or_insert_with(|| ShelfCursor::new(SIZE, SIZE));
        let [x, y] = slots.place(width, height).or_else(|| {
            if self.page + 1 >= PAGE_LIMIT {
                return None;
            }
            let mut next = ShelfCursor::new(SIZE, SIZE);
            let placed = next.place(width, height)?;
            self.page += 1;
            *slots = next;
            Some(placed)
        })?;
        let corner = Vec2::new(x as f32, y as f32);
        let to_clip = 2.0 / SIZE as f32;
        let anchor = (corner - origin * scale) * to_clip - Vec2::ONE;
        for &(index, transform) in &self.pending {
            let part = &mut self.parts[index];
            let count = part.instances.len() as u32;
            part.ranges.resize(self.page + 1, count..count);
            part.ranges[self.page].end += 1;
            part.instances.push(Instance {
                transform,
                anchor: [anchor.x, -anchor.y, scale * to_clip, 0.49 / depth],
            });
        }
        self.frame_instances = instances;
        self.lod = lod;
        Some(UnitSpriteEntry {
            uv_origin: (corner / SIZE as f32).to_array(),
            uv_size: (texels / SIZE as f32).to_array(),
            pixel_size: size.to_array(),
            offset_x: origin.x,
            offset_y: origin.y,
            native_draw_bounds: vxl_raster::native_draw_bounds_from_extents(
                min.to_array(),
                max.to_array(),
            ),
            page: usize::MAX - self.page,
        })
    }

    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        if self.slots.is_none() {
            return;
        }
        let gpu = self.gpu.get_or_insert_with(|| {
            log::info!(
                "VXL GPU mesh active: {} limbs, {} reserved bytes",
                self.parts.len(),
                self.reserved
            );
            Gpu::new(device)
        });
        while gpu.pages.len() <= self.page {
            gpu.pages.push(batch.create_unit_page_texture(device, SIZE, SIZE));
        }
        for vpl in &self.palettes[gpu.groups.len()..] {
            gpu.add_palette(device, queue, vpl);
        }
        let lod = self.lod;
        for part in self.parts.iter_mut().filter(|p| !p.instances.is_empty()) {
            part.upload(device, queue, lod);
        }
        for page in 0..=self.page {
            gpu.draw(encoder, &self.parts, lod, page);
        }
    }

    pub fn page(&self, id: usize) -> Option<&BatchTexture> {
        self.gpu.as_ref()?.pages.get(usize::MAX - id)
    }
}

struct Part {
    source: VoxelPart,
    index: usize,
    palette: usize,
    hva_scale: f32,
    local: Mat4,
    half: Vec3,
    levels: [Option<(wgpu::Buffer, wgpu::Buffer, u32)>; 2],
    instances: Vec<Instance>,
    ranges: Vec<Range<u32>>,
    stream: Option<wgpu::Buffer>,
}

impl Part {
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, lod: usize) {
        self.levels[lod].get_or_insert_with(|| {
            let mesh = Mesh::build(&self.source.vxl().limbs[self.index], 1 << lod);
            let upload = |contents, usage| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("VXL static mesh"),
                    contents,
                    usage,
                })
            };
            (
                upload(bytemuck::cast_slice(&mesh.vertices), wgpu::BufferUsages::VERTEX),
                upload(bytemuck::cast_slice(&mesh.indices), wgpu::BufferUsages::INDEX),
                mesh.indices.len() as u32,
            )
        });
        let bytes = bytemuck::cast_slice(&self.instances);
        let size = bytes.len() as u64;
        if self.stream.as_ref().is_none_or(|b| b.size() < size) {
            self.stream = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("VXL instances"),
                size: size.next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        queue.write_buffer(self.stream.as_ref().unwrap(), 0, bytes);
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    transform: [[f32; 4]; 4],
    anchor: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    point: [u8; 4],
    normal: [i8; 4],
}

#[derive(Default)]
struct Mesh {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

impl Mesh {
    // At distant zoom, reduce a 2x2x2 block to one occupied cell, retaining
    // a real palette/normal pair. Clip odd final blocks to the source bounds.
    fn build(limb: &VxlLimb, step: usize) -> Self {
        let size = [limb.size_x as usize, limb.size_y as usize, limb.size_z as usize];
        if size.contains(&0) {
            return Self::default();
        }
        let dims = size.map(|v| v.div_ceil(step));
        let stride = [1, dims[0], dims[0] * dims[1]];
        let mut cells = vec![None; stride[2] * dims[2]];
        for v in &limb.voxels {
            // An encoded voxel with palette index zero still participates
            // in depth. A custom VPL may map that index to visible color.
            let (vx, vy, vz) = (usize::from(v.x), usize::from(v.y), usize::from(v.z));
            if vx >= size[0] || vy >= size[1] || vz >= size[2] {
                continue;
            }
            let index = vx / step + (vy / step) * stride[1] + (vz / step) * stride[2];
            cells[index] = Some((v.color_index, v.normal_index));
        }
        let valid_normals = normal_table_len(limb.normals_mode);
        let mut mesh = Self::default();
        for (idx, cell) in cells.iter().enumerate() {
            let Some((color, normal_idx)) = *cell else { continue };
            let xyz = [idx % dims[0], idx / stride[1] % dims[1], idx / stride[2]];
            let ambient = normal_idx >= 253;
            let normal = if usize::from(normal_idx) < valid_normals {
                vxl_normals::get_normal(limb.normals_mode, normal_idx).to_array()
            } else {
                [0.0; 3]
            };
            let [nx, ny, nz] = normal.map(|v| (v * 127.0).round() as i8);
            let nw = if ambient { 127 } else { 0 };
            for axis in 0..3 {
                for side in 0..2 {
                    let covered = if side == 0 {
                        xyz[axis] != 0 && cells[idx - stride[axis]].is_some()
                    } else {
                        xyz[axis] + 1 < dims[axis] && cells[idx + stride[axis]].is_some()
                    };
                    if covered {
                        continue;
                    }
                    let start = mesh.vertices.len() as u32;
                    for (du, dv) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
                        let mut p = xyz;
                        p[axis] += side;
                        p[(axis + 1) % 3] += du;
                        p[(axis + 2) % 3] += dv;
                        let [x, y, z] = std::array::from_fn(|i| (p[i] * step).min(size[i]) as u8);
                        mesh.vertices.push(Vertex {
                            point: [x, y, z, color],
                            normal: [nx, ny, nz, nw],
                        });
                    }
                    mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
                }
            }
        }
        mesh
    }
}

struct Gpu {
    pages: Vec<BatchTexture>,
    depth: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    groups: Vec<wgpu::BindGroup>,
}

impl Gpu {
    fn new(device: &wgpu::Device) -> Self {
        let depth = voxel_gpu::depth_view(device, [SIZE; 2]);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("VXL mesh"),
            source: wgpu::ShaderSource::Wgsl(include_str!("vehicle_mesh.wgsl").into()),
        });
        let target = Some(wgpu::ColorTargetState {
            format: wgpu::TextureFormat::R8Uint,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("VXL indexed instancing"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Uint8x4, 1 => Snorm8x4],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Instance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
                            6 => Float32x4, 7 => Float32x4
                        ],
                    }),
                ],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[target.clone(), target],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pages: Vec::new(), depth, pipeline, groups: Vec::new() }
    }

    fn add_palette(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, vpl: &VplFile) {
        let lighting = voxel_gpu::vpl_texture(device, queue, Some(vpl));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("VXL VPL"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&lighting),
            }],
        });
        self.groups.push(group);
    }

    fn draw(&self, encoder: &mut wgpu::CommandEncoder, parts: &[Part], lod: usize, id: usize) {
        let page = &self.pages[id];
        let attachments = [&page.view, page.surface_normals.as_ref().unwrap()].map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("VXL hulls + turrets"),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        let mut bound_palette = None;
        for part in parts {
            let Some(range) = part.ranges.get(id).filter(|r| !r.is_empty()) else {
                continue;
            };
            let Some((vertices, indices, count)) = part.levels[lod].as_ref() else {
                continue;
            };
            if *count == 0 {
                continue;
            }
            if bound_palette != Some(part.palette) {
                pass.set_bind_group(0, &self.groups[part.palette], &[]);
                bound_palette = Some(part.palette);
            }
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_vertex_buffer(1, part.stream.as_ref().unwrap().slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..*count, 0, range.clone());
        }
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::assets::vxl_file::VxlVoxel;

    fn test_limb(size: [u8; 3], voxels: Vec<VxlVoxel>) -> VxlLimb {
        VxlLimb {
            name: "BODY".to_owned(),
            scale: 1.0,
            bounds: [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0],
            transform: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            size_x: size[0],
            size_y: size[1],
            size_z: size[2],
            normals_mode: 4,
            voxels,
            native_spans: None,
        }
    }

    #[test]
    fn mesh_build_culls_interior_faces_for_lod0_and_lod1() {
        let mut voxels = Vec::new();
        for z in 0..2 {
            for y in 0..2 {
                for x in 0..2 {
                    voxels.push(VxlVoxel { x, y, z, color_index: 20, normal_index: 10 });
                }
            }
        }
        let limb = test_limb([2, 2, 2], voxels);
        let lod0 = Mesh::build(&limb, 1);
        // 2x2x2 cube has 24 outer unit faces -> 96 vertices, 144 indices.
        assert_eq!(lod0.vertices.len(), 24 * 4);
        assert_eq!(lod0.indices.len(), 24 * 6);

        let lod1 = Mesh::build(&limb, 2);
        // Merged into 1x1x1 block -> 6 outer faces -> 24 vertices, 36 indices.
        assert_eq!(lod1.vertices.len(), 6 * 4);
        assert_eq!(lod1.indices.len(), 6 * 6);
    }

    #[test]
    fn transient_pages_require_an_opaque_unretained_frame() {
        assert!(opaque_frame(1., None, false));
        assert!(opaque_frame(1., Some(100), false));
        assert!(!opaque_frame(1., Some(99), false));
        assert!(!opaque_frame(0.4, None, false));
        assert!(!opaque_frame(1., None, true));
    }
    #[test]
    fn mesh_cost_bounds_models_and_retained_buffers_before_emission() {
        assert!(Cost::default().reserve([144; 3], 1492992).is_none());
        assert!(Cost::default().reserve([255; 3], 1).is_none());
        let mut cost = Cost::default();
        cost.reserve([48; 3], 7700).unwrap();
        assert!(cost.total(0, 0).is_some());
        assert!(cost.total(CACHE_BYTES, 1).is_none());
        assert!(cost.total(0, MAX_PARTS).is_none());
        assert!(cost.total(usize::MAX, 0).is_none());
    }
    #[test]
    fn palette_zero_remains_a_solid_vpl_input() {
        let limb = test_limb(
            [1; 3],
            vec![VxlVoxel {
                x: 0,
                y: 0,
                z: 0,
                color_index: 0,
                normal_index: 10,
            }],
        );
        let mesh = Mesh::build(&limb, 1);
        assert_eq!(mesh.vertices.len(), 24);
        assert!(mesh.vertices.iter().all(|v| v.point[3] == 0));
    }
    #[test]
    fn mesh_build_skips_oob_and_handles_normal_gaps() {
        let limb = test_limb(
            [2, 2, 2],
            vec![
                VxlVoxel { x: 0, y: 0, z: 0, color_index: 0, normal_index: 10 },
                VxlVoxel { x: 5, y: 0, z: 0, color_index: 20, normal_index: 10 },
                VxlVoxel { x: 0, y: 0, z: 0, color_index: 30, normal_index: 250 },
                VxlVoxel { x: 1, y: 0, z: 0, color_index: 40, normal_index: 255 },
            ],
        );
        let mesh = Mesh::build(&limb, 1);
        // Two adjacent valid voxels share 1 face -> 10 outer faces.
        assert_eq!(mesh.indices.len(), 10 * 6);
        let gap_v = mesh.vertices.iter().find(|v| v.point[3] == 30).unwrap();
        assert_eq!(gap_v.normal, [0, 0, 0, 0]);
        let ambient_v = mesh.vertices.iter().find(|v| v.point[3] == 40).unwrap();
        assert_eq!(ambient_v.normal[3], 127);
    }

    #[test]
    fn limb_matrix_applies_hva_around_model_bounds_and_identity_without_hva() {
        let local = Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0)) * Mat4::from_scale(Vec3::splat(1.0));
        // 90-degree Z rotation in HVA plus translation (10, 0, 0) scaled by limb0 scale 0.5.
        let hva = [0.0, -1.0, 0.0, 10.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let m = limb_matrix(Mat4::IDENTITY, Some(&hva), 0.5, local);
        // Voxel (0,0,0) -> local (2,0,0) -> rotated by +90 deg Z to (0,2,0) + (5,0,0) = (5,2,0).
        let p = m.transform_point3(Vec3::ZERO);
        assert!((p - Vec3::new(5.0, 2.0, 0.0)).length() < 1e-4, "got {p:?}");

        // Without HVA, identity is used (tailer transform is bypassed).
        let no_hva = limb_matrix(Mat4::IDENTITY, None, 0.5, local);
        let p0 = no_hva.transform_point3(Vec3::ZERO);
        assert!((p0 - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4, "got {p0:?}");
    }

    #[test]
    fn instance_transform_packs_pre_hva_light_into_fourth_row() {
        let draw = Mat4::from_rotation_z(0.75);
        let matrix = draw * Mat4::from_scale(Vec3::new(0.0, 2.0, 3.0));
        let expected = Mat3::from_mat4(draw).transpose() * vxl_normals::world_light();
        let cols = instance_transform(matrix, expected, -75.0);
        let packed = Vec3::new(cols[0][3], cols[1][3], cols[2][3]);
        assert!((packed - expected).length() < 1e-6);
        assert_eq!(cols[3][3], -75.0);
    }

    #[test]
    fn mesh_detail_preserves_normal_zoom_and_bounds_closeups() {
        let size = Vec2::new(64.0, 48.0);
        assert_eq!(mesh_detail(0.5, size), (1, 1.0));
        assert_eq!(mesh_detail(1.0, size), (0, 1.0));
        assert_eq!(mesh_detail(1.5, size), (0, 2.0));
        assert_eq!(mesh_detail(2.0, Vec2::new(80.0, 1025.0)), (0, 1.0));
    }

    #[test]
    fn vehicle_mesh_shader_validates() {
        let module = naga::front::wgsl::parse_str(include_str!("vehicle_mesh.wgsl")).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        ).validate(&module).unwrap();
    }
}
