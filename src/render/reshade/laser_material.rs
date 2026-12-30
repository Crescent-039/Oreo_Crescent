//! One bounded array per filter installation. Loose PNGs are collected once,
//! never looked up through paths supplied by a mod.
use super::*;
use crate::rules::weapon_type::LaserMaterial;
const W: u32 = 256;
const H: u32 = 64;
const LIMIT: usize = 128;

pub(super) struct Atlas {
    layers: BTreeMap<u16, u32>,
    pub group: wgpu::BindGroup,
}

fn decode(path: &Path) -> Option<Vec<u8>> {
    if std::fs::metadata(path).ok()?.len() > 8 * 1024 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::with_format(
        std::io::BufReader::new(std::fs::File::open(path).ok()?),
        image::ImageFormat::Png,
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    Some(
        reader
            .decode()
            .ok()?
            .resize_exact(W, H, image::imageops::FilterType::Triangle)
            .into_rgba8()
            .into_raw(),
    )
}

fn files_in(files: &ShaderFiles) -> BTreeMap<u16, PathBuf> {
    let mut paths = BTreeMap::new();
    for root in &files.roots {
        let Ok(entries) = std::fs::read_dir(root.join("Core/Lasers")) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.ends_with(".png") || !entry.file_type().is_ok_and(|k| k.is_file()) {
                continue;
            }
            paths.entry(name).or_insert_with(|| entry.path());
        }
    }
    let mut by_key = BTreeMap::new();
    for (name, path) in paths {
        let id = LaserMaterial::key(&name);
        by_key
            .entry(id)
            .and_modify(|p| {
                *p = None;
                log::warn!("Laser texture key collision: {name}");
            })
            .or_insert(Some(path));
    }
    by_key
        .into_iter()
        .filter_map(|(k, p)| Some((k, p?)))
        .collect()
}

impl Atlas {
    pub fn new(gpu: &GpuContext, files: &ShaderFiles) -> (Self, wgpu::BindGroupLayout) {
        let device = gpu.device();
        let mut layers = BTreeMap::new();
        let mut data = vec![0; (W * H * 4) as usize];
        for (key, path) in files_in(files) {
            if layers.len()
                >= LIMIT.min(device.limits().max_texture_array_layers.saturating_sub(1) as usize)
            {
                break;
            }
            let Some(bytes) = decode(&path) else {
                log::warn!("Invalid laser texture {}", path.display());
                continue;
            };
            layers.insert(key, 1 + layers.len() as u32);
            data.extend(bytes);
        }
        let texture = device.create_texture_with_data(
            gpu.queue(),
            &wgpu::TextureDescriptor {
                label: Some("Laser material array"),
                size: wgpu::Extent3d {
                    width: W,
                    height: H,
                    depth_or_array_layers: layers.len() as u32 + 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &data,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Laser textures"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Laser textures"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        (Self { layers, group }, layout)
    }
    pub fn resolve(&self, q: &mut Quad, zoom: f32) {
        let [_, _, ids, attr] = q.params;
        let ids = ids.to_bits();
        let attr = attr.to_bits();
        let lookup = |k| self.layers.get(&k).copied().unwrap_or(0);
        let image = lookup(ids as u16);
        let distortion = lookup((ids >> 16) as u16);
        q.params[2] = 0.;
        q.params[3] = 0.;
        if image | distortion == 0 {
            return;
        }
        let width = attr & 1023;
        if width != 0 {
            let r = width as f32 * 0.5 * zoom;
            let delta = r - q.params[0];
            q.params[0] = r;
            q.bounds[0] -= delta;
            q.bounds[1] -= delta;
            q.bounds[2] += 2. * delta;
            q.bounds[3] += 2. * delta;
        }
        q.params[2] = (image | (distortion << 8) | ((attr >> 29) << 16)) as f32;
        q.params[3] = (((attr >> 10) & 524287) as f32 - 262144.) / 1000.;
    }
}

// The two spare CPU lanes are opaque until resolve, before upload.
pub(super) fn assign(q: &mut Quad, m: LaserMaterial) {
    if m.image | m.distortion == 0 {
        return;
    }
    q.params[2] = f32::from_bits(u32::from(m.image) | (u32::from(m.distortion) << 16));
    q.params[3] = f32::from_bits(
        u32::from(m.width)
            | (((m.speed_milli + 262144) as u32) << 10)
            | (u32::from(m.tile) << 29)
            | (u32::from(m.fade) << 30)
            | (u32::from(m.nearest) << 31),
    );
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn laser_files_ignore_case_and_invalid_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("RenderFilters/Core/Lasers");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("Bad.PNG"), b"bad").unwrap();
        std::fs::write(path.join("ignored.txt"), b"bad").unwrap();
        let files = files_in(&ShaderFiles {
            roots: vec![dir.path().join("RenderFilters")],
        });
        assert_eq!(files.len(), 1);
        assert!(decode(&files[&LaserMaterial::key("bad.png")]).is_none());
    }

    #[test]
    #[ignore = "requires an offscreen GPU adapter"]
    fn laser_material_draw() {
        let dir = tempfile::tempdir().unwrap();
        let core = dir.path().join("RenderFilters/Core");
        let folder = core.join("Lasers");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            core.join("reshade_preset.wgsl"),
            include_str!("../../../RenderFilters/Core/reshade_preset.wgsl"),
        )
        .unwrap();
        image::RgbaImage::from_pixel(8, 2, image::Rgba([255, 0, 0, 255]))
            .save(folder.join("test.png"))
            .unwrap();
        let gpu = GpuContext::new_offscreen((80, 64), wgpu::Backends::PRIMARY).unwrap();
        let device = gpu.device();
        let batch = BatchRenderer::new(&gpu);
        let mut fx = Effects::load_for_developer(&gpu, &batch, Some(dir.path())).unwrap();
        fx.tuning.laser = 1.;
        assert!(fx.enabled(Stage::Laser));
        let atlas = fx.laser_atlas.as_ref().unwrap();
        let mut q = Quad {
            args: [10., 32., 70., 32.],
            bounds: [4., 26., 72., 12.],
            params: [6., 1., 0., 0.],
        };
        let mut missing = q;
        assign(
            &mut missing,
            LaserMaterial {
                image: LaserMaterial::key("missing"),
                width: 80,
                ..Default::default()
            },
        );
        atlas.resolve(&mut missing, 1.);
        assert_eq!(missing.params, q.params);
        assign(
            &mut q,
            LaserMaterial {
                image: LaserMaterial::key("Test.PNG"),
                width: 40,
                speed_milli: -12000,
                tile: true,
                ..Default::default()
            },
        );
        let mut bound = q;
        atlas.resolve(&mut bound, 1.);
        assert_eq!(bound.params[0], 20.);
        assert_eq!(bound.params[3], -12.);
        assert!(bound.params[2] > 65536.);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 80,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: gpu.surface_format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let camera = CameraUniform {
            screen_size: [80., 64.],
            zoom: 1.,
            ..CameraUniform::zeroed()
        };
        fx.encode(
            Stage::Laser,
            &gpu,
            &mut encoder,
            &target,
            [0, 0, 80, 64],
            camera,
            1.,
            &[q],
            None,
        );
        let readback = crate::render::frame_readback::PendingTextureReadback::encode(
            device,
            &mut encoder,
            &target,
            gpu.surface_format(),
            80,
            64,
        )
        .unwrap();
        let ticket = gpu.queue().submit([encoder.finish()]);
        let pixels = readback
            .finish(device, ticket, std::time::Duration::from_secs(20))
            .unwrap();
        let red = |y: usize| pixels[(80 * y + 40) * 4 + 2];
        assert!(red(32) > 230 && red(17) > 230);
        assert_eq!(red(5), 0);
    }
}
