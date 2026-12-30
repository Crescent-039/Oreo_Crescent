//! Per-view bins of world-space receivers/casters and short-lived explosion lights.
mod assets;
mod daylight;
mod roof;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use assets::Geometry;

use super::gpu::GpuContext;

pub(super) const WIDTH: usize = 256;
const TILE: f32 = 128.0;

pub(crate) struct LightGrid {
    origin: [f32; 2],
    columns: usize,
    rows: usize,
    bins: Vec<Vec<[f32; 4]>>,
    models: Vec<u64>,
    pub(crate) local_shadows: bool,
}

impl LightGrid {
    pub(crate) fn new(origin: [f32; 2], view_size: [f32; 2]) -> Self {
        let columns = (view_size[0] / TILE).ceil().max(1.) as usize + 1;
        let rows = (view_size[1] / TILE).ceil().max(1.) as usize + 1;
        Self {
            origin,
            columns,
            rows,
            bins: vec![Vec::new(); columns * rows],
            models: Vec::new(),
            local_shadows: false,
        }
    }

    pub(crate) fn insert(&mut self, data: [f32; 4], bounds: [f32; 4]) {
        let x = |v: f32| ((v - self.origin[0]) / TILE).floor() as i32;
        let y = |v: f32| ((v - self.origin[1]) / TILE).floor() as i32;
        for row in y(bounds[1]).max(0)..=y(bounds[3]).min(self.rows as i32 - 1) {
            for col in x(bounds[0]).max(0)..=x(bounds[2]).min(self.columns as i32 - 1) {
                self.bins[row as usize * self.columns + col as usize].push(data);
            }
        }
    }

    /// Mark the small fraction of screen space where a *visible* posed
    /// model can cast a short contact shadow. The two spare float lanes
    /// in each bin are exactly 24 integer bits each, i.e. 8 by 6 subtiles.
    /// No model is ever appended to the lists of blast lights/buildings.
    pub(crate) fn model_reach(&mut self, pos: [f32; 2], size: [f32; 2], cast: [f32; 2]) {
        let extent = size[1].abs().clamp(1., 46.);
        let fringe = 3.;
        let mut lo = [0usize; 2];
        let mut hi = [0usize; 2];
        for axis in 0..2 {
            let n = [8, 6][axis];
            let bound = [self.columns, self.rows][axis] * n;
            let scale = n as f32 / TILE;
            let start = pos[axis] - self.origin[axis];
            let end = start + size[axis];
            let shift = extent * cast[axis];
            let left = (start.min(end) + shift.min(0.) - fringe) * scale;
            let right = (start.max(end) + shift.max(0.) + fringe) * scale;
            if !(left.is_finite() && right.is_finite()) || right < 0. || left >= bound as f32 {
                return;
            }
            lo[axis] = left.max(0.) as usize;
            hi[axis] = (right as usize).min(bound - 1);
        }
        if self.models.is_empty() {
            self.models.resize(self.bins.len(), 0)
        }
        for y in lo[1]..=hi[1] {
            for x in lo[0]..=hi[0] {
                self.models[y / 6 * self.columns + x / 8] |= 1u64 << ((y % 6) * 8 + x % 8);
            }
        }
    }

    pub(super) fn pack(self, tick: u32) -> Vec<[f32; 4]> {
        let mut records = vec![[0.; 4]; self.bins.len() + 2];
        records[0] = [
            self.origin[0],
            self.origin[1],
            self.columns as f32,
            self.rows as f32,
        ];
        records[1][0] = tick as f32;
        records[1][1] = f32::from(u8::from(self.local_shadows));
        for (i, bin) in self.bins.into_iter().enumerate() {
            let mask = self.models.get(i).copied().unwrap_or(0);
            records[i + 2] = [
                records.len() as f32,
                bin.len() as f32,
                (mask & 0xffffff) as f32,
                (mask >> 24) as f32,
            ];
            records.extend(bin);
        }
        records
    }
}

pub(super) fn texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Live tactical light data"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

pub(super) fn upload(gpu: &GpuContext, texture: &wgpu::Texture, bytes: &[u8], height: u32, stride: u32) {
    gpu.queue().write_texture(
        texture.as_image_copy(),
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(stride),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width: texture.width(),
            height,
            depth_or_array_layers: 1,
        },
    );
}

#[derive(Debug, PartialEq, Eq)]
enum SceneWrite {
    Same,
    Clock,
    Full,
}

fn scene_write(previous: &[[f32; 4]], next: &[[f32; 4]]) -> SceneWrite {
    if previous.len() != next.len()
        || next.len() < 2
        || previous[0] != next[0]
        || previous[2..] != next[2..]
    {
        SceneWrite::Full
    } else if previous[1] != next[1] {
        SceneWrite::Clock
    } else {
        SceneWrite::Same
    }
}

pub(super) struct LiveData {
    pub(super) group: wgpu::BindGroup,
    pub(super) normals: wgpu::TextureView,
    pub(super) silhouette: wgpu::TextureView,
    scene: wgpu::Texture,
    prior: Vec<[f32; 4]>,
    atlas: wgpu::TextureView,
    loaded: Option<bool>,
}
pub(crate) struct LivePlane {
    pub(super) layout: wgpu::BindGroupLayout,
    pub(super) data: LiveData,
    assets: Option<PathBuf>,
    geometry: HashMap<String, Geometry>,
    roofs: Vec<roof::Roof>,
}
impl LivePlane {
    pub(super) fn new(gpu: &GpuContext, settings: Option<&Path>) -> anyhow::Result<Self> {
        let entry = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = gpu
            .device()
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Live building lighting"),
                entries: &[
                    entry(0, wgpu::TextureSampleType::Float { filterable: false }),
                    entry(1, wgpu::TextureSampleType::Uint),
                    entry(2, wgpu::TextureSampleType::Uint),
                    entry(3, wgpu::TextureSampleType::Float { filterable: false }),
                ],
            });
        let placeholder = texture(gpu.device(), 1, 1, wgpu::TextureFormat::Rgba8Uint);
        let view = placeholder.create_view(&Default::default());
        let data = Self::allocate(
            gpu,
            &layout,
            view.clone(),
            1,
            None,
            view,
            texture(gpu.device(), 1, 1, wgpu::TextureFormat::R8Unorm)
                .create_view(&Default::default()),
        );
        Ok(Self {
            layout,
            data,
            assets: settings.map(|dir| dir.join(assets::DIRECTORY)),
            geometry: HashMap::new(),
            roofs: Vec::new(),
        })
    }

    pub(crate) fn ensure_loaded(&mut self, gpu: &GpuContext) -> bool {
        let data = &mut self.data;
        if let Some(loaded) = data.loaded {
            return loaded;
        }
        let mut load = || -> anyhow::Result<wgpu::TextureView> {
            let limit = gpu.device().limits().max_texture_dimension_2d;
            let (image, geometry) = assets::load(self.assets.as_deref(), limit)?;
            log::info!("Loaded {} external building textures ({}x{})",
                geometry.len(), image.width(), image.height());
            self.geometry = geometry;
            self.roofs = roof::Roof::decode(&image);
            let atlas = texture(
                gpu.device(),
                image.width(),
                image.height(),
                wgpu::TextureFormat::Rgba8Uint,
            );
            upload(gpu, &atlas, &image, image.height(), image.width() * 4);
            Ok(atlas.create_view(&Default::default()))
        };
        match load() {
            Ok(atlas) => {
                *data = Self::allocate(
                    gpu,
                    &self.layout,
                    atlas,
                    1,
                    Some(true),
                    data.normals.clone(),
                    data.silhouette.clone(),
                );
                true
            }
            Err(error) => {
                log::warn!("Live lighting atlas unavailable: {error:#}");
                data.loaded = Some(false);
                false
            }
        }
    }

    pub(crate) fn roof_covers(&self, id: &str, back: [f32; 2], body: Option<[f32; 2]>,
        blast: &super::batch::SpriteInstance, camera_depth: f32) -> Option<bool> {
        let (index, raw, _) = self.lookup(id)?;
        let [x, y] = if let Some([dx, dy]) = raw {
            let p = body?;
            [p[0] - f32::from(dx), p[1] - f32::from(dy)]
        } else {
            back
        };
        let left = blast.position[0] - x;
        let top = blast.position[1] - y;
        self.roofs.get(usize::from(index))?.covers(
            [left, top, left + blast.size[0], top + blast.size[1]], camera_depth - y)
    }

    pub(crate) fn front_bounds(&self, asset: u16) -> Option<[f32; 4]> {
        self.roofs.get(usize::from(asset))?.front_bounds()
    }

    pub(crate) fn lookup(&self, id: &str) -> Option<Geometry> {
        let geometry = &self.geometry;
        geometry
            .get(id)
            .copied()
            .or_else(|| {
                if id.bytes().any(|c| c.is_ascii_lowercase()) {
                    geometry.get(&id.to_ascii_uppercase()).copied()
                } else {
                    None
                }
            })
    }

    fn allocate(
        gpu: &GpuContext,
        layout: &wgpu::BindGroupLayout,
        atlas: wgpu::TextureView,
        rows: u32,
        loaded: Option<bool>,
        normals: wgpu::TextureView,
        silhouette: wgpu::TextureView,
    ) -> LiveData {
        let scene = texture(
            gpu.device(),
            WIDTH as u32,
            rows,
            wgpu::TextureFormat::Rgba32Float,
        );
        let group = Self::bind(gpu.device(), layout, &scene, &atlas, &normals, &silhouette);
        LiveData {
            group,
            normals,
            silhouette,
            scene,
            prior: Vec::new(),
            atlas,
            loaded,
        }
    }

    fn bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        scene: &wgpu::Texture,
        atlas: &wgpu::TextureView,
        normals: &wgpu::TextureView,
        silhouette: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let view = scene.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Live building lighting"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(atlas),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(normals),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(silhouette),
                },
            ],
        })
    }

    // One full-resolution surface for both solar lighting and local glow.
    // The caller clears it every active frame, including empty views.
    pub(super) fn resize_normals(&mut self, device: &wgpu::Device, size: wgpu::Extent3d) {
        let data = &mut self.data;
        if data.normals.texture().size() == size
            && data.normals.texture().usage().contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
        {
            return;
        }
        data.normals = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Visible model normals and lift"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Uint,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        data.group = Self::bind(
            device,
            &self.layout,
            &data.scene,
            &data.atlas,
            &data.normals,
            &data.silhouette,
        );
    }
    // No second colour copy. This single R8 attachment is created only
    // for a map with an admitted caster, and is cleared on each use.
    pub(super) fn shadow_mask(
        &mut self,
        device: &wgpu::Device,
        size: wgpu::Extent3d,
    ) -> &wgpu::TextureView {
        let data = &mut self.data;
        if data.silhouette.texture().size() != size
            || !data
                .silhouette
                .texture()
                .usage()
                .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
        {
            data.silhouette = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Occupied VXL projection"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::R8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            data.group = Self::bind(
                device,
                &self.layout,
                &data.scene,
                &data.atlas,
                &data.normals,
                &data.silhouette,
            );
        }
        &data.silhouette
    }

    pub(crate) fn update(
        &mut self,
        gpu: &GpuContext,
        grid: LightGrid,
        tick: u32,
        inspect: impl FnOnce(&[[f32; 4]]),
    ) {
        let mut records = grid.pack(tick);
        let mut rows = records.len().div_ceil(WIDTH) as u32;
        if rows > gpu.device().limits().max_texture_dimension_2d {
            records.clear();
            rows = 1;
        }
        inspect(&records);
        records.resize(rows as usize * WIDTH, [0.; 4]);
        let data = &mut self.data;
        if rows > data.scene.height() {
            *data = Self::allocate(
                gpu,
                &self.layout,
                data.atlas.clone(),
                rows,
                data.loaded,
                data.normals.clone(),
                data.silhouette.clone(),
            );
        }
        // The only dynamic word in a stationary view is normally the
        // clock. Keep that texel live without re-uploading the whole grid.
        match scene_write(&data.prior, &records) {
            SceneWrite::Same => return,
            SceneWrite::Clock => {
                gpu.queue().write_texture(
                    data.scene.as_image_copy(),
                    bytemuck::cast_slice(&records[..2]),
                    wgpu::TexelCopyBufferLayout::default(),
                    wgpu::Extent3d {
                        width: 2,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                );
                data.prior[1] = records[1];
            }
            SceneWrite::Full => {
                upload(
                    gpu,
                    &data.scene,
                    bytemuck::cast_slice(&records),
                    rows,
                    WIDTH as u32 * 16,
                );
                data.prior = records;
            }
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn static_lighting_only_updates_clock_until_masks_or_camera_change() {
        let mut data = LightGrid::new([0., 0.], [1080., 720.]).pack(51);
        assert_eq!(scene_write(&[], &data), SceneWrite::Full);
        assert_eq!(scene_write(&data, &data), SceneWrite::Same);
        let old = data.clone();
        data[1][0] += 1.;
        assert_eq!(scene_write(&old, &data), SceneWrite::Clock);
        data[2][3] = 128.;
        assert_eq!(scene_write(&old, &data), SceneWrite::Full);
        data[2] = old[2];
        data[0][0] += 0.5;
        assert_eq!(scene_write(&old, &data), SceneWrite::Full);
    }

    #[test]
    fn posed_shadow_subtiles_preserve_all_bits_and_leave_the_scene_records_alone() {
        let mut grid = LightGrid::new([57., 36.], [220., 146.]);
        grid.model_reach([12., -10.], [168., 180.], [0., 0.]);
        grid.model_reach([f32::INFINITY, 4.], [32., 34.], [1., 1.]);
        let data = grid.pack(12);
        assert_eq!(data[2][1..], [0., 16777215., 16777215.]);
        assert_eq!(data[3][1..], [0.; 3]);
        assert_eq!(data.len(), 11);
        let mut grid = LightGrid::new([57., 36.], [220., 146.]);
        grid.model_reach([184., 92.], [12., 12.], [-1., 1.]);
        let data = grid.pack(12);
        assert_ne!(data[2][2], 0.);
        assert_ne!(data[3][3], 0.);
        assert_eq!(data[4][2], 0.);
    }

    #[test]
    fn grid_includes_bottom_right_of_zoomed_view_and_culls_distant_objects() {
        let mut grid = LightGrid::new([100., 200.], [3840., 2160.]);
        let visible = [3938., 2358., 0., -1.];
        grid.insert(visible, [3937., 2357., 3941., 2361.]);
        grid.insert([0.; 4], [-400., -300., -200., -100.]);
        let data = grid.pack(17);
        let column = (3838. / TILE).floor() as usize;
        let row = (2158. / TILE).floor() as usize;
        let bin = data[2 + row * data[0][2] as usize + column];
        assert_eq!(bin[1], 1.);
        assert_eq!(data[bin[0] as usize], visible);
        assert_eq!(data[1][0], 17.);
    }
}
