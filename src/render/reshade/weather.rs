//! A dedicated pass before objects, then the sky before UI. The normal
//! custom slot stays available for lighting, cinematic grading and mod FX.
use super::*;
use crate::map::landscape::Surface;
use crate::render::climate::{Climate, Cue, Field, Sample};

const LIBRARY: [&str; 3] = ["rain.wgsl", "volumetric-fog.wgsl", "sandstorm.wgsl"];

pub(super) fn managed_filter(filter: &CustomFilter) -> bool {
    filter
        .library_name
        .as_deref()
        .is_some_and(|name| LIBRARY.iter().any(|f| f.eq_ignore_ascii_case(name)))
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable, PartialEq)]
struct Finish {
    args: [f32; 4],
    params: [f32; 4],
    tint: [f32; 4],
}

impl Finish {
    fn read(options: &ShaderOptions, stored: Option<&BTreeMap<String, f32>>) -> Self {
        let mut finish = Self::default();
        let value = |p: &super::super::reshade_wgsl::Parameter| {
            stored
                .and_then(|map| map.get(&p.id))
                .copied()
                .unwrap_or(p.value)
                .clamp(p.range[0], p.range[1])
        };
        for (slot, p) in finish
            .args
            .iter_mut()
            .chain(finish.params.iter_mut())
            .zip(options.effect_parameters())
        {
            *slot = value(p);
        }
        finish.tint = [1., 0., 1., 0.];
        for (c, p) in finish
            .tint
            .iter_mut()
            .zip(&options.parameters[options.effect_parameters().len()..])
        {
            *c = value(p);
        }
        finish
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable, PartialEq)]
struct ClimateFrame {
    field: Field,
    looks: [Finish; 3],
}

struct Pipelines {
    ground: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    options: [ShaderOptions; 3],
    last: Option<ClimateFrame>,
}

#[derive(Default)]
pub(super) struct Atmosphere {
    pipelines: Option<Pipelines>,
    attempted: bool,
    active: bool,
    ground: bool,
    pub(super) listener: Sample,
}

// Use exactly the same precipitation/splash, fog and sand kernels as
// standalone filters. Changing a loose shader and pressing Reload rebuilds
// both pipelines atomically. Keep the last good pair if validation fails.
fn assemble(files: &ShaderFiles) -> Result<(String, [ShaderOptions; 3])> {
    let mut source = String::from(include_str!("../reshade_filter.wgsl"));
    source.push_str("\n");
    source.push_str(include_str!("../climate_field.wgsl"));
    let mut looks = std::array::from_fn(|_| ShaderOptions::default());
    for (i, name) in LIBRARY.into_iter().enumerate() {
        let text = files.filter(name)?;
        looks[i] = ShaderOptions::read(&text, &BTreeMap::new())?;
        let (kernel, _) = text
            .split_once("@fragment")
            .with_context(|| format!("No fragment in {name}"))?;
        source.push_str("\n");
        source.push_str(kernel);
    }
    let snow = files.read("reshade_snow.wgsl")?;
    let start = snow.find("fn snow_hash(").context("snow hash")?;
    let (layers, rest) = snow[start..]
        .split_once("fn lands_in_water(")
        .context("snow water query")?;
    let (_, land) = rest
        .split_once("fn distant_snow(")
        .context("snow landing")?;
    let (land, _) = land.split_once("@fragment").context("snow fragment")?;
    source.push_str(layers);
    source.push_str(
        "\nfn lands_in_water(p: vec2f) -> bool { return vera_is_water(p); }\nfn distant_snow(",
    );
    source.push_str(land);
    source.push_str("\n");
    source.push_str(&files.read("oreo_weather.wgsl")?);
    Ok((source, looks))
}

impl Atmosphere {
    pub(super) fn current_field(&self) -> Option<&wgpu::Buffer> {
        // ClimateFrame starts with Field. A user filter can bind that prefix
        // directly without an extra per-frame upload.
        self.pipelines
            .as_ref()
            .filter(|_| self.active)
            .map(|p| &p.uniform)
    }
    pub(super) fn pipeline(&self, stage: Stage) -> Option<&wgpu::RenderPipeline> {
        let pipes = self.pipelines.as_ref()?;
        match stage {
            Stage::Ground if self.active && self.ground => Some(&pipes.ground),
            Stage::Atmosphere if self.active => Some(&pipes.sky),
            _ => None,
        }
    }
    pub(super) fn group(&self) -> &wgpu::BindGroup {
        &self
            .pipelines
            .as_ref()
            .expect("weather pipeline bound")
            .group
    }
}

impl Effects {
    pub(crate) fn weather_active(&self) -> bool {
        self.atmosphere.active
    }
    pub(crate) fn camera_weather(&self) -> Option<Sample> {
        self.weather_active().then_some(self.atmosphere.listener)
    }
    pub(crate) fn ground_active(&self) -> bool {
        self.weather_active() && self.atmosphere.ground
    }

    fn build_weather(
        &self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        dir: Option<&Path>,
    ) -> Result<Pipelines> {
        let device = gpu.device();
        let (source, options) = assemble(&ShaderFiles::new(dir))?;
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Oreo weather"),
            size: std::mem::size_of::<ClimateFrame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Weather field"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Weather field"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let pipe = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Oreo weather"),
            bind_group_layouts: &[
                Some(&self.layout),
                Some(self.water_mask.layout()),
                Some(batch.camera_bind_group_layout()),
                Some(&layout),
            ],
            immediate_size: 0,
        });
        let compile = |entry| {
            create_pipeline(
                device,
                gpu.surface_format(),
                &pipe,
                &self.custom_vertex,
                &source,
                entry,
            )
        };
        let ground = compile("WeatherGround")?;
        let sky = compile("WeatherSky")?;
        log::info!("Oreo weather: loaded terrain, sky and three filter libraries");
        Ok(Pipelines {
            ground,
            sky,
            group,
            uniform,
            options,
            last: None,
        })
    }

    pub(super) fn reload_weather(
        &mut self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        dir: Option<&Path>,
    ) -> Result<bool> {
        if !self.atmosphere.attempted {
            return Ok(false);
        }
        let mut next = self.build_weather(gpu, batch, dir)?;
        if let Some(last) = self.atmosphere.pipelines.as_ref().and_then(|p| p.last) {
            gpu.queue()
                .write_buffer(&next.uniform, 0, bytemuck::bytes_of(&last));
            next.last = Some(last);
        }
        self.atmosphere.pipelines = Some(next);
        Ok(true)
    }

    pub(crate) fn environment(
        &mut self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        dir: Option<&Path>,
        climate: &mut Climate,
        tick: u32,
        fraction: f32,
        surface: Option<&Surface>,
        cue: Option<Cue>,
    ) {
        let t = self.tuning;
        climate.update(tick, surface, t.weather, self.quality.snow(1.), cue);
        self.atmosphere.active = false;
        if !climate.field().active() {
            return;
        }
        if !self.atmosphere.attempted {
            self.atmosphere.attempted = true;
            if let Err(err) = self.reload_weather(gpu, batch, dir) {
                log::warn!("Oreo weather unavailable (reload after fixing the files): {err:#}");
            }
        }
        let Some(pipes) = self.atmosphere.pipelines.as_mut() else {
            return;
        };
        let mut field = climate.field().at_fraction(fraction);
        if !cue.is_some_and(|c| c.light.snow.is_some()) {
            field.style = [
                t.snow_size,
                1. - t.snow_transparency,
                t.snow_speed,
                t.snow_fade_seconds,
            ];
            field.color[..3].copy_from_slice(&t.snow_color.lanes());
        }
        let looks = std::array::from_fn(|i| {
            let current = self.custom.as_ref().filter(|f| {
                f.library_name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(LIBRARY[i]))
                    && f.pipeline.is_some()
            });
            if let Some(filter) = current {
                Finish::read(&filter.options, None)
            } else {
                Finish::read(&pipes.options[i], self.wgsl_history.get(LIBRARY[i]))
            }
        });
        let next = ClimateFrame { field, looks };
        if pipes.last.as_ref() != Some(&next) {
            gpu.queue()
                .write_buffer(&pipes.uniform, 0, bytemuck::bytes_of(&next));
            pipes.last = Some(next);
        }
        self.atmosphere.listener = field.base;
        self.atmosphere.active = true;
        self.atmosphere.ground = std::iter::once(&field.base)
            .chain(field.zones[..field.count()].iter().map(|z| &z.air))
            .any(|s| s.soil[..3].iter().any(|&v| v > 0.001));
    }

    pub(crate) fn set_weather_listener(&mut self, s: Sample) {
        self.atmosphere.listener = s;
    }

    pub(in crate::render) fn weather_tuning(&self) -> Tuning {
        let mut t = self.tuning;
        if self.weather_active() {
            let a = self.atmosphere.listener;
            // Keep preset and player quality switches authoritative. Storms
            // roughen enabled water, without switching a disabled effect on.
            let breeze = a.wind().min(1.8);
            t.water = (t.water * (0.84 + 0.23 * breeze + 0.28 * a.fall[0])).min(2.);
            t.water_speed = (t.water_speed * (0.65 + 0.70 * breeze)).min(3.);
            t.cloud = (t.cloud * (0.25 + 0.9 * a.sky[2])).min(2.);
            t.cloud_speed = (t.cloud_speed * (0.45 + 0.75 * breeze)).min(3.);
        }
        t
    }

    pub(crate) fn encode_weather(
        &self,
        stage: Stage,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        viewport: [u32; 4],
        batch: &BatchRenderer,
        mask: Option<&wgpu::BindGroup>,
    ) {
        let Some(mask) = mask else {
            return;
        };
        let Some(latest) = self
            .atmosphere
            .pipelines
            .as_ref()
            .and_then(|p| p.last.as_ref())
        else {
            return;
        };
        let uniforms = FilterUniforms {
            speed: latest.looks[0].args[1],
            extra_arg: latest.looks[1].params[2],
            ..Default::default()
        };
        self.encode(
            stage,
            gpu,
            encoder,
            target,
            viewport,
            batch.camera_uniform(),
            latest.field.clock[0],
            &[custom_quad(viewport)],
            Some((mask, batch.camera_bind_group(), uniforms, None)),
        );
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[ignore = "requires a wgpu adapter; run explicitly"]
    fn timeline_filter_and_settings_survive_restart_and_a_broken_loose_shader() {
        use crate::render::climate::Mode;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path();
        let folder = path.join(WGSL_FOLDER);
        let kernel = folder.join("Core/oreo_weather.wgsl");
        std::fs::create_dir_all(kernel.parent().unwrap()).unwrap();
        let name = "cherry-blossoms.wgsl";
        std::fs::write(
            folder.join(name),
            include_str!("../../../RenderFilters/cherry-blossoms.wgsl"),
        )
        .unwrap();
        let gpu = GpuContext::new_offscreen((96, 64), wgpu::Backends::PRIMARY).unwrap();
        let batch = BatchRenderer::new(&gpu);
        let mut fx = Effects::load_for_developer(&gpu, &batch, Some(path)).unwrap();
        fx.edit_tuning(|t| {
            t.weather.choose(Mode::Blizzard);
            t.weather.angle = -38.;
            t.weather.volume = 19.;
            t.weather.flashes = 0.;
        });
        let saved = fx.tuning().weather;
        fx.load_wgsl(&gpu, path, name).unwrap();
        fx.save_preset(path).unwrap();
        drop(fx);
        let mut fx = Effects::load(&gpu, &batch, Some(path)).unwrap();
        assert_eq!(fx.tuning().weather, saved);
        assert_eq!(fx.active_wgsl(), Some(name));
        let mut climate = Climate::new(None);
        let mut update = |fx: &mut Effects, tick| {
            fx.environment(
                &gpu,
                &batch,
                Some(path),
                &mut climate,
                tick,
                0.5,
                None,
                None,
            );
        };
        update(&mut fx, 163);
        assert!(fx.ground_active() && fx.atmosphere.current_field().is_some());
        let last = fx.atmosphere.pipelines.as_ref().unwrap().last.unwrap();
        std::fs::write(&kernel, "this shader is broken").unwrap();
        assert!(fx.reload_wgsl(&gpu, &batch, Some(path)).is_err());
        assert!(fx.atmosphere.pipelines.as_ref().unwrap().last == Some(last));
        update(&mut fx, 164);
        assert!(fx.atmosphere.pipelines.as_ref().unwrap().last != Some(last));
        std::fs::write(
            &kernel,
            include_str!("../../../RenderFilters/Core/oreo_weather.wgsl"),
        )
        .unwrap();
        assert!(fx.reload_wgsl(&gpu, &batch, Some(path)).unwrap());
        fx.edit_tuning(|t| t.weather.choose(Mode::Off));
        update(&mut fx, 165);
        assert!(!fx.weather_active() && fx.atmosphere.current_field().is_none());
        assert_eq!(fx.active_wgsl(), Some(name));
    }

    #[test]
    fn dynamic_filter_contract_compiles_without_consuming_the_user_slot() {
        let (body, options) = assemble(&ShaderFiles::new(None)).unwrap();
        let source = shader_source(&body);
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        assert_eq!(module.entry_points.len(), 2);
        let (_, global) = module
            .global_variables
            .iter()
            .find(|(_, g)| g.binding.as_ref().is_some_and(|b| b.group == 3))
            .unwrap();
        let naga::TypeInner::Struct { span, .. } = &module.types[global.ty].inner else {
            panic!("climate layout")
        };
        assert_eq!(*span as usize, std::mem::size_of::<ClimateFrame>());
        let mut preset = BTreeMap::new();
        preset.insert("size".to_string(), 0.85);
        preset.insert("color_brightness".to_string(), 1.25);
        let style = Finish::read(&options[0], Some(&preset));
        assert_eq!(style.args[3], 0.85);
        assert_eq!(style.tint, [1., 0., 1.25, 0.]);
        assert_eq!(Finish::read(&options[1], None).params[2], 32.);
    }
}
