//! Optional world-space surface composition, before palette lighting and shroud.
//! Ground classes stay fixed to the authored geography. Live TMP coverage,
//! elevation, Z, bridges, damage decals and water remain authoritative.
mod atmosphere;
pub(super) use atmosphere::{phase as terrain_phase, terrain_precipitation};
mod canopy;
mod field;
mod interactions;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod receivers;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub(crate) use receivers::Receivers;
mod marks;
mod materials;
mod mirror;
mod occlusion;
pub(crate) use occlusion::Foliage;
mod pipeline;
mod transit;
mod underfoot;
pub(crate) use underfoot::VegetationWave;

#[cfg(all(test, tests_render_a_r))]
mod canopy_gpu_tests;
#[cfg(all(test, tests_render_a_r))]
mod ramp_tests;
#[cfg(all(test, tests_render_a_r))]
mod river_gpu_tests;

use crate::assets::asset_manager::AssetManager;
use crate::map::landscape::{Biome, RockStyle, Surface, Weather};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::theater::TheaterData;
use crate::render::batch::BatchRenderer;
use crate::rules::ini_parser::IniFile;
pub(crate) use marks::{Brush, Contact, ImpactStyle};

/// Validated, enabled style retained through a graphics-device loss.
/// The renderer is the only place that can construct or change it.
#[derive(Clone)]
pub(crate) struct LandscapeProfile {
    recipe: Surface,
    cover: Vec<[u32; 2]>,
    battlefield: Option<std::sync::Arc<str>>,
    admit_initial_decals: bool,
}

impl LandscapeProfile {
    pub(crate) fn recipe(&self) -> &Surface {
        &self.recipe
    }
}

pub(crate) fn restored(
    style: Option<&Surface>,
    cover: &[[u32; 2]],
    battlefield: Option<&str>,
) -> Option<LandscapeProfile> {
    let recipe = style?;
    if let Err(error) = recipe.validate() {
        log::warn!("Saved surface disabled: {error}");
        return None;
    }
    (recipe.strength != 0).then(|| LandscapeProfile {
        recipe: recipe.clone(),
        battlefield: battlefield.map(std::sync::Arc::from),
        admit_initial_decals: false,
        cover: cover
            .iter()
            .take(usize::from(crate::map::landscape::MAX_GRID_SIDE).pow(2))
            .copied()
            .collect(),
    })
}

pub(crate) fn settings(ini: &IniFile) -> Option<LandscapeProfile> {
    match Surface::parse(ini) {
        Ok(value) => value
            .filter(|v| v.strength != 0)
            .map(|recipe| LandscapeProfile {
                recipe,
                cover: Vec::new(),
                battlefield: None,
                admit_initial_decals: true,
            }),
        Err(error) => {
            log::warn!("OreoTerrain disabled: {error}");
            None
        }
    }
}

#[derive(PartialEq, Debug, Copy, Clone)]
pub(super) struct WeatherState {
    pub(super) snow: u8,
    pub(super) wet: u8,
    // The cached ground reads these two exact, quantized weights. Canopy
    // and weather motion use continuous weights outside the retained pass.
    palette: [u8; 2],
}

/// Conservative bounds for pit_fill. Different fronts can wet and melt
/// the same crater, so bound the two channels independently. The shader
/// checks the actual overlap at the crater, including feathered borders.
fn can_pool(weather: WeatherState, ground: &super::climate::Field) -> bool {
    let mut wet = weather.wet > 43;
    let mut thawed = weather.snow < 89;
    for zone in &ground.zones[..ground.count()] {
        wet |= zone.coverage[0] > 0. && zone.air.soil[0] > 0.43;
        thawed |= zone.coverage[1] > 0. && zone.air.soil[1] < 0.89;
    }
    wet && thawed
}

/// All four phases come from the match clock, not a client frame counter.
/// Rounding to percent allows stationary cameras to keep their ground copy.
pub(super) fn climate(s: &Surface, frame: u32) -> WeatherState {
    ground_cover(s, frame, false)
}

fn ground_cover(s: &Surface, frame: u32, muted: bool) -> WeatherState {
    let biome_snow = if s.biome == Biome::Tundra { 74 } else { 0 };
    let snow = s.snow.unwrap_or(biome_snow) as f32;
    let wet = s.moisture as f32;
    // Turning weather off stops storm deposits, while the map keeps its
    // authored soil, tundra cover and seasonal cycle.
    let weather = if muted && s.weather != Weather::Seasons {
        Weather::Clear
    } else {
        s.weather
    };
    let p = frame as f32 / s.period as f32;
    let rise = |v: f32| v * v * (3.0 - 2.0 * v);
    let (snow, wet) = match weather {
        Weather::Clear | Weather::Sandstorm => (snow, wet),
        Weather::Snow | Weather::Blizzard => (snow + (100.0 - snow) * rise(p.min(1.0)), wet * 0.8),
        Weather::Rain | Weather::Storm => {
            let v = rise(p.min(1.0));
            (snow * (1.0 - v), wet + (100.0 - wet) * v)
        }
        Weather::Seasons => {
            // Late summer, wet autumn, snow cover, spring thaw.
            let phase = atmosphere::phase(s, frame);
            let seasons = [
                (snow * 0.15, wet * 0.45),
                (snow * 0.25, wet.max(84.0)),
                (98.0, wet * 0.5),
                (snow * 0.46, wet.max(95.0)),
                (snow * 0.15, wet * 0.45),
            ];
            let i = (phase as usize).min(3);
            let t = rise(phase.fract());
            let (a, b) = seasons[i];
            let (x, y) = seasons[i + 1];
            (a + (x - a) * t, b + (y - b) * t)
        }
    };
    let [_, autumn, _, spring] = atmosphere::year(atmosphere::phase(s, frame));
    WeatherState {
        palette: [autumn, spring].map(|v| (v * 100.).round() as u8),
        snow: snow.round() as u8,
        wet: wet.round() as u8,
    }
}

fn weathering_step(s: &Surface, w: WeatherState, air: Option<super::climate::Sample>) -> u32 {
    if let Some(air) = air {
        let [rain, snow, _, dust] = air.fall;
        return ((rain + snow + dust) * 9. * f32::from(s.weathering) * 0.01).min(16.) as u32;
    }
    if matches!(s.weather, Weather::Clear | Weather::Sandstorm) {
        0
    } else {
        (u32::from(w.wet.max(w.snow)) * u32::from(s.weathering) + 600) / 1200
    }
}

fn uniforms(
    s: &Surface,
    w: WeatherState,
    sky: &atmosphere::WeatherFrame,
    frame: u32,
    homes: &[[f32; 2]; 8],
    cover: Option<&underfoot::GroundCover>,
) -> [f32; atmosphere::FLOATS] {
    let biome = match s.biome {
        Biome::Meadow => 0.,
        Biome::Tundra => 1.,
        Biome::Badlands => 2.,
        Biome::Volcanic => 3.,
        Biome::Coast => 4.,
    };
    let mut u = [0.; atmosphere::FLOATS];
    u[..10].copy_from_slice(&[
        s.strength as f32 / 100.0,
        100.0 / s.scale as f32,
        s.variation as f32 / 100.0,
        s.gravel as f32 / 100.0,
        w.snow as f32 / 100.0,
        w.wet as f32 / 100.0,
        biome,
        marks::RES as f32,
        (s.seed % 257) as f32 / 257.0,
        (s.seed / 257) as f32 / 256.0,
    ]);
    sky.write(&mut u, s, frame, homes, w.palette);
    // homes[0].zw describes the planting atlas. Layer bindings stay
    // fragment-only even when a vertex selects the fixed shadow quad.
    u[35] = u8::from(canopy::projects_tile_shadows(s)) as f32;
    if let Some(cover) = cover {
        u[atmosphere::COVER_CLOCK..atmosphere::DETAILS].copy_from_slice(&cover.clock_uniform());
    }
    let pct = |v: u8| f32::from(v) * 0.01;
    u[atmosphere::COVER_CLOCK + 3] = pct(s.crop_rows);
    u[atmosphere::DETAILS..atmosphere::SUN - 2].copy_from_slice(&[
        pct(s.relief),
        pct(s.ecology),
        pct(s.erosion),
        pct(s.shore_detail),
        pct(s.craters),
        pct(s.weathering),
    ]);
    u[atmosphere::GEOLOGY..atmosphere::STRATA].copy_from_slice(&[
        f32::from(s.geology_strength()) / 100.,
        match s.rock() {
            RockStyle::Granite => 0.,
            RockStyle::Sandstone => 1.,
            RockStyle::Glacier => 2.,
            RockStyle::Basalt => 3.,
        },
        f32::from(s.layers != Default::default()),
        s.snow_line.map_or(-1., f32::from),
    ]);
    u[atmosphere::STRATA] = pct(s.vent_strength());
    u[atmosphere::STRATA + 2] = materials::material_count(s) as f32;
    u
}

pub(crate) struct Landscape {
    style: Surface,
    crown_span: f32,
    scarp_layer: u32,
    strata_layer: u32,
    motion_cap: u8,
    applied_cap: u8,
    decals: interactions::InitialDecals,
    pub(crate) cover: Option<underfoot::GroundCover>,
    pipeline: pipeline::Pipelines,
    bindings: wgpu::BindGroup,
    constants: wgpu::Buffer,
    weather: WeatherState,
    ground: super::climate::Field,
    device: wgpu::Device,
    base_views: [wgpu::TextureView; 5],
    sky: atmosphere::WeatherFrame,
    passes: atmosphere::Passes,
    mirror: mirror::Mirror,
    leaves: Option<occlusion::Canopies>,
    atlas: marks::Atlas,
    wake_atlas: marks::Atlas,
    wakes: marks::Wakes,
    marks: marks::History,
    last: Option<u32>,
    revisions: marks::Revisions,
    uploads: u64,
}

impl Landscape {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub(crate) fn sun_at(
        &self,
        frame: u32,
        forecast: &super::climate::Climate,
    ) -> Option<[f32; 4]> {
        (self.style.sun_shadows > 0)
            .then(|| atmosphere::sunlight(&self.style, frame, forecast.terrain_air()))
    }

    pub(crate) fn profile(&self) -> LandscapeProfile {
        LandscapeProfile {
            recipe: self.style.clone(),
            cover: Vec::new(),
            battlefield: None,
            admit_initial_decals: true,
        }
    }

    /// The root tile can be invisible while its crown or long shadow is
    /// on-screen. Only expand the tile walk, never the camera or picking.
    pub(crate) fn foliage_view(&self, view: [f32; 4], frame: u32) -> [f32; 4] {
        if self.crown_span == 0. {
            return view;
        }
        let [x, _, _, power] = atmosphere::sunlight(&self.style, frame, self.sky.air);
        let cast = if power > 0. { x } else { 0.34 };
        let falling = self.cover.as_ref().is_some_and(|c| c.needs_fall_margin());
        canopy::tile_view(view, self.crown_span, cast, falling)
    }

    pub(crate) fn saved_cover(&self) -> Vec<[u32; 2]> {
        self.cover
            .as_ref()
            .map_or_else(Vec::new, underfoot::GroundCover::snapshot)
    }

    pub(crate) fn saved_marks(&self) -> Option<String> {
        if self.style.scars || self.style.tracks {
            self.marks.archive(&self.decals)
        } else {
            None
        }
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn recovery_profile(&self) -> LandscapeProfile {
        LandscapeProfile {
            recipe: self.style.clone(),
            cover: self.saved_cover(),
            battlefield: self.saved_marks().map(std::sync::Arc::from),
            admit_initial_decals: false,
        }
    }

    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        theater: &TheaterData,
        terrain: &ResolvedTerrainGrid,
        profile: LandscapeProfile,
        water: Option<&wgpu::TextureView>,
    ) -> Option<Self> {
        let style = profile.recipe;
        let geology = style.geology_strength() > 0;
        let size = [terrain.width() as u32, terrain.height() as u32];

        let vegetation = style.has_vegetation();
        let planes = field::planes(&style);
        let extra = field::geology_planes(&style);
        let ordinary_layers = planes + u32::from(vegetation);
        if size.contains(&0)
            || size.into_iter().max().unwrap_or(0) > u32::from(crate::map::landscape::MAX_GRID_SIDE)
            || size[0].max(size[1]).max(materials::SIZE) > device.limits().max_texture_dimension_2d
            || (vegetation && device.limits().max_texture_dimension_2d < canopy::SIZE)
            || device.limits().max_texture_array_layers
                < (ordinary_layers + extra).max(canopy::layer_count(&style))
            || device.limits().max_texture_array_layers < materials::layers(&style)
        {
            log::warn!("OreoTerrain skipped: projected field {size:?} outside device limits");
            return None;
        }
        // Keep the habitat and sparse vegetation state at their fixed
        // indices. On flat maps there is no horizon texture or sampling.
        let horizon = if device.limits().max_texture_array_layers >= 6 + extra {
            field::horizon::prepare(terrain, style.sun_shadows)
        } else {
            None
        };
        let (plants, outlines) = canopy::texture(device, queue, &style);
        let (data, falls, scarps, strata) = field::build(terrain, theater, &style, &outlines);
        let base_layers = if horizon.is_some() {
            6
        } else {
            ordinary_layers
        };
        // Append one plane only on maps with real cliff edges. The original
        // indices of habitat, damage and solar sectors stay fixed.
        let scarps = scarps.filter(|_| base_layers + extra < device.limits().max_texture_array_layers);
        let scarp_layer = if scarps.is_some() { base_layers } else { 0 };
        let strata_layer = base_layers + u32::from(scarps.is_some());
        let layers = strata_layer + extra;
        let texture = |label, extent| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let field_size = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: planes,
        };
        // The optional fifth layer starts zeroed. Never overwrite the
        // habitat/flow plane or invalidate the stationary terrain picture.
        let map = texture(
            "Landscape heights and signed distances",
            wgpu::Extent3d {
                depth_or_array_layers: layers,
                ..field_size
            },
        );
        let cover = vegetation.then(|| {
            let habitat = &data[(3 * 4 * size[0] * size[1]) as usize..];
            underfoot::GroundCover::new(size, habitat, &profile.cover)
        });
        log::info!(
            "Landscape controls: {} planes, {} bytes, canopy={vegetation}",
            layers,
            4 * size[0] * size[1] * layers
        );
        queue.write_texture(
            map.as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * size[0]),
                rows_per_image: Some(size[1]),
            },
            field_size,
        );
        drop(data);
        if extra > 0 {
            let mut dst = map.as_image_copy();
            dst.origin.z = strata_layer;
            queue.write_texture(
                dst,
                &strata,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * size[0]),
                    rows_per_image: Some(size[1]),
                },
                wgpu::Extent3d {
                    depth_or_array_layers: extra,
                    ..field_size
                },
            );
        }
        drop(strata);
        for (layer, bytes) in [(5, horizon), (scarp_layer, scarps)] {
            let Some(bytes) = bytes else { continue };
            let mut dst = map.as_image_copy();
            dst.origin.z = layer;
            queue.write_texture(
                dst,
                &bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * size[0]),
                    rows_per_image: Some(size[1]),
                },
                wgpu::Extent3d {
                    depth_or_array_layers: 1,
                    ..field_size
                },
            );
        }
        let mut marks = marks::History::new(size);
        let atlas = marks::Atlas::new(device, &mut marks);
        let decals = interactions::InitialDecals::new();
        marks.retention(style.retention);
        if let Some(data) = profile.battlefield {
            if let Err(e) = marks.recover(&data, size, &decals) {
                // A failed restore must not turn a hidden runtime decal
                // into a newly authored one.
                decals.get_or_init(Default::default);
                log::warn!("Saved terrain marks skipped: {e}");
            } else {
                log::info!("Restored {} terrain mark pages", marks.page_count());
            }
        } else if !profile.admit_initial_decals {
            // When local history is unavailable the current simulation
            // smudges cannot be distinguished from authored map decoration.
            decals.get_or_init(Default::default);
        }
        let revisions = marks::Revisions::new(&marks);
        let mut wakes = marks::Wakes::new(size);
        let wake_atlas = wakes.atlas(device);
        let material = materials::upload(device, queue, assets, &style);
        let weather = climate(&style, 0);
        let sky = atmosphere::WeatherFrame::default();
        let constants = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Landscape weather"),
            size: (atmosphere::FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut initial = uniforms(&style, weather, &sky, 0, &[[0.; 2]; 8], cover.as_ref());
        initial[atmosphere::TRANSIT + 3] = scarp_layer as f32;
        initial[atmosphere::STRATA + 1] = strata_layer as f32;
        queue.write_buffer(&constants, 0, bytemuck::cast_slice(&initial));
        let placeholder;
        let water = match water {
            Some(view) => view,
            None => {
                placeholder = texture("Landscape dry mask", wgpu::Extent3d::default())
                    .create_view(&Default::default());
                &placeholder
            }
        };
        let pipeline = pipeline::create(device, batch, &falls, geology);
        let base_views = [
            water.clone(),
            map.create_view(&Default::default()),
            material,
            materials::sea(device, queue),
            plants,
        ];
        let bindings = Self::bind(
            device,
            &pipeline,
            &base_views,
            &atlas,
            &wake_atlas,
            &constants,
        );
        log::info!(
            "Landscape active: {:?}, seed {}, {:?}, snow {}%, moisture {}%",
            style.biome,
            style.seed,
            style.weather,
            weather.snow,
            weather.wet
        );
        Some(Self {
            crown_span: canopy::maximum_span(&style),
            style,
            scarp_layer,
            strata_layer,
            motion_cap: 100,
            applied_cap: 100,
            decals,
            cover,
            sky,
            passes: atmosphere::Passes::for_frame(&initial),
            mirror: Default::default(),
            leaves: vegetation.then(|| occlusion::Canopies::new(device, batch)),
            pipeline,
            bindings,
            constants,
            weather,
            ground: Default::default(),
            device: device.clone(),
            base_views,
            atlas,
            wake_atlas,
            wakes,
            marks,
            last: None,
            revisions,
            uploads: 0,
        })
    }

    fn bind(
        device: &wgpu::Device,
        pipeline: &pipeline::Pipelines,
        views: &[wgpu::TextureView; 5],
        atlas: &marks::Atlas,
        wake_atlas: &marks::Atlas,
        constants: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let [ink, table] = atlas.views();
        let [foam, waves] = wake_atlas.views();
        let [debris, debris_pages] = atlas.detail();
        pipeline::bind(
            device,
            &pipeline.ground.get_bind_group_layout(2),
            [
                &views[0],
                &views[1],
                &views[2],
                &ink,
                &table,
                &foam,
                &waves,
                &views[3],
                &views[4],
                &debris,
                &debris_pages,
            ],
            constants,
        )
    }

    pub(super) fn paints_ground(&self) -> bool {
        !self.style.keep_ground
    }

    pub(crate) fn has_trails(&mut self, live: impl Fn(u64) -> bool) -> bool {
        self.paints_ground() && self.wakes.active(live)
    }

    pub(crate) fn replaces_ring(&mut self, id: u64, xy: [i32; 2]) -> bool {
        self.paints_ground() && self.wakes.replace_ring(id, xy)
    }

    pub(crate) fn revision(&self, camera: crate::render::batch::CameraUniform) -> u64 {
        self.revisions.visible(camera)
    }

    /// The fixed recipe still controls baked materials, marks and trees.
    pub(crate) fn limit_motion(&mut self, timer: &super::gpu_timer::GpuTimer) {
        self.motion_cap = timer.landscape_cap(self.last.is_none());
    }

    /// What this frame actually uses, even if no simulation tick advanced.
    pub(crate) fn applied_motion_cap(&self) -> u8 {
        self.applied_cap
    }

    pub(crate) fn animates_vents(&self) -> bool {
        self.style.vent_strength() > 0
    }

    pub(crate) fn smooths_slopes(&self) -> bool {
        self.style.geology_strength() > 0
    }

    pub(crate) fn update(
        &mut self,
        queue: &wgpu::Queue,
        frame: u32,
        contacts: impl Iterator<Item = Contact>,
        forecast: &super::climate::Climate,
        homes: &[[f32; 2]; 8],
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
        animation_alive: impl Fn(u64) -> bool,
    ) {
        if let Some(cover) = &mut self.cover {
            cover.flush(queue, self.base_views[1].texture());
        }
        // The visible fleet can change on a frozen tick when the camera pans.
        // Refresh the mirror apertures without advancing trails or weather.
        self.mirror.anchors.clear();
        let contacts = contacts.take(8192).inspect(|contact| {
            if self.style.reflections > 0
                && let Contact::Wake(_, [x, y], z) = *contact
            {
                self.mirror
                    .anchors
                    .push(crate::util::lepton::absolute_leptons_to_screen(x, y, z));
            }
        });
        let air = forecast.terrain_air();
        let ground = forecast.field().ground();
        let mut w = ground_cover(&self.style, frame, air.is_some() && !ground.active());
        if ground.active() {
            w.wet = (ground.base.soil[0] * 100.).round() as u8;
            w.snow = (ground.base.soil[1] * 100.).round() as u8;
        }
        let climate_changed = self.ground != ground
            || w != self.weather
            || atmosphere::cloud_cover(&self.style, air)
                != atmosphere::cloud_cover(&self.style, self.sky.air);
        self.ground = ground;
        self.weather = w;
        if self.last == Some(frame) {
            // A paused camera or weather edit may change uniforms. Do not
            // observe contacts twice or age marks while refreshing the view.
            if self.style.reflections > 0 {
                contacts.for_each(drop);
            }
            if climate_changed {
                self.revisions.mark(&self.marks, true);
            }
            if climate_changed || self.sky.air != air || self.applied_cap != self.motion_cap {
                self.write_frame(queue, frame, homes, air);
            }
            return;
        }
        let sun_changed = self.last.is_some_and(|last| {
            atmosphere::sun_step(&self.style, last) != atmosphere::sun_step(&self.style, frame)
        });
        self.sky.begin(frame, self.last);
        self.sky.transit.begin(&self.style, frame, self.last);
        self.last = Some(frame);
        self.wakes.begin(frame);
        let contacts = contacts.inspect(|contact| {
            self.sky.transit.observe(*contact, frame);
            match *contact {
                Contact::Wake(id, pos, _) if !self.style.keep_ground => self.wakes.add(id, pos, frame),
                Contact::Splash(id, pos) => self.sky.impact(id, pos, frame),
                _ => {}
            }
        });
        if self.style.tracks || self.style.scars {
            let wash = weathering_step(&self.style, w, air);
            self.marks.capture_live(
                frame,
                &self.style,
                wash,
                contacts,
                Some(marks::Relief(terrain)),
                animation_alive,
            );
        } else {
            contacts.for_each(drop);
        }
        let wake_resized = self.wakes.flush(&mut self.wake_atlas, queue, frame);
        self.revisions
            .mark(&self.marks, sun_changed || climate_changed);
        let (uploaded, resized) = self.atlas.flush(&mut self.marks, queue, frame);
        if resized || wake_resized {
            self.bindings = Self::bind(
                &self.device,
                &self.pipeline,
                &self.base_views,
                &self.atlas,
                &self.wake_atlas,
                &self.constants,
            );
        }
        if resized || uploaded != 0 {
            self.uploads += u64::from(uploaded);
        }
        self.write_frame(queue, frame, homes, air);
        if frame % 30 == 0 && log::log_enabled!(log::Level::Debug) {
            log::debug!(
                "Landscape frame {frame}: marks {:?}, pages {}, snow {}, wet {}, mark bytes {}, wake bytes {}, uploads {}, splashes {}, plumes {}, gusts {}",
                self.marks.counts,
                self.marks.page_count(),
                w.snow,
                w.wet,
                self.atlas.bytes(),
                self.wake_atlas.bytes(),
                self.uploads,
                self.sky.splash_count(),
                self.sky.transit.count(),
                self.sky.transit.impulses(),
            );
        }
    }

    fn write_frame(
        &mut self,
        queue: &wgpu::Queue,
        frame: u32,
        homes: &[[f32; 2]; 8],
        air: Option<super::climate::Sample>,
    ) {
        self.sky.air = air;
        // Animate above the terrain cache. Only changes to ground or
        // its quantized weather and season should invalidate TerrainPicture.
        let mut u = uniforms(
            &self.style,
            self.weather,
            &self.sky,
            frame,
            homes,
            self.cover.as_ref(),
        );
        atmosphere::apply_climate(&mut u, &self.ground, air.unwrap_or_default());
        // Commit the GPU and CPU reflection scales together, even on a
        // paused camera pan. Unused transit padding, no changed bind layout.
        self.applied_cap = self.motion_cap;
        u[atmosphere::TRANSIT + 2] = f32::from(100 - self.applied_cap) / 100.;
        u[atmosphere::TRANSIT + 3] = self.scarp_layer as f32;
        u[atmosphere::STRATA + 1] = self.strata_layer as f32;
        self.passes = atmosphere::Passes::for_frame(&u);
        queue.write_buffer(&self.constants, 0, bytemuck::cast_slice(&u));
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub(super) fn mask(&self) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup)> {
        Some((self.pipeline.mask.as_ref()?, &self.bindings))
    }

    /// Keep animated reflections and low vegetation out of TerrainPicture.
    /// Both are depth tested before solid canopies and live units.
    pub(crate) fn draw_ground_motion<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        batch: &'a BatchRenderer,
        atlas: &'a wgpu::BindGroup,
        tiles: (&'a wgpu::Buffer, u32),
    ) {
        let plants = self.style.has_vegetation();
        let pools = self.paints_ground()
            && self.style.scars
            && self.style.craters > 0
            && self.style.weathering > 0
            && self.atlas.has_basins()
            && can_pool(self.weather, &self.ground);
        let plumes = self.sky.transit.count();
        if !(plants || pools || plumes != 0) || batch.camera_uniform()._pad > 0.5 {
            return;
        }
        pass.set_bind_group(0, batch.camera_bind_group(), &[]);
        pass.set_bind_group(1, atlas, &[]);
        pass.set_bind_group(2, &self.bindings, &[]);
        pass.set_vertex_buffer(0, tiles.0.slice(..));
        if pools {
            pass.set_pipeline(&self.pipeline.basins);
            pass.draw(0..6, 0..tiles.1);
        }
        if plumes > 0 {
            pass.set_pipeline(&self.pipeline.airborne);
            pass.draw(0..6 * 14, 0..plumes);
        }
        if plants {
            let blend_print = canopy::has_print_plane(&self.style)
                && self.cover.as_ref().is_some_and(|cover| cover.transferring_print());
            self.pipeline.vegetation(pass, tiles.1, blend_print);
        }
    }

    pub(crate) fn falls_visible(&self, camera: crate::render::batch::CameraUniform) -> bool {
        self.pipeline.falls_visible(camera)
    }

    pub(crate) fn draw_water<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        batch: &'a BatchRenderer,
        atlas: &'a wgpu::BindGroup,
        tiles: Option<(&'a wgpu::Buffer, u32)>,
        falls: bool,
    ) {
        pass.set_bind_group(0, batch.camera_bind_group(), &[]);
        pass.set_bind_group(1, atlas, &[]);
        pass.set_bind_group(2, &self.bindings, &[]);
        if let Some((buffer, count)) = tiles {
            pass.set_pipeline(&self.pipeline.water);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..6, 0..count);
        }
        if falls {
            self.pipeline.waterfalls(pass);
        }
        if tiles.is_some() && self.style.shore_detail != 0 {
            self.pipeline.spray(pass, self.sky.splash_count());
        }
    }

    pub(crate) fn draw<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        batch: &'a BatchRenderer,
        atlas: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        range: std::ops::Range<u32>,
    ) {
        if range.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline.ground);
        pass.set_bind_group(0, batch.camera_bind_group(), &[]);
        pass.set_bind_group(1, atlas, &[]);
        pass.set_bind_group(2, &self.bindings, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..6, range);
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn basin_pass_admits_local_rain_and_thaw_but_skips_inactive_districts() {
        let dry = WeatherState {
            wet: 0,
            snow: 0,
            palette: [0; 2],
        };
        let frozen = WeatherState {
            wet: 91,
            snow: 100,
            ..dry
        };
        let mut ground = crate::render::climate::Field::default();
        assert!(!can_pool(dry, &ground));
        assert!(!can_pool(frozen, &ground));
        assert!(can_pool(WeatherState { wet: 75, ..dry }, &ground));

        ground.clock = [0., 1., 1., 1.];
        ground.zones[0].air.soil = [0.95, 1., 0., 0.];
        assert!(!can_pool(dry, &ground));
        ground.zones[0].coverage[0] = 1.;
        assert!(can_pool(dry, &ground));
        assert!(!can_pool(frozen, &ground));

        ground.zones[1].coverage[1] = 1.;
        assert!(!can_pool(frozen, &ground));
        ground.clock[1] = 2.;
        assert!(can_pool(frozen, &ground));
        assert!(can_pool(WeatherState { snow: 95, ..dry }, &ground));
    }

    #[test]
    fn restores_validated_map_settings_only() {
        assert!(restored(None, &[], None).is_none());
        let mut s = Surface::default();
        assert_eq!(restored(Some(&s), &[], None).unwrap().recipe(), &s);
        s.layers.base = Some("../other.dds".into());
        assert!(restored(Some(&s), &[], None).is_none());
        s.layers.base = None;
        s.period = 0;
        assert!(restored(Some(&s), &[], None).is_none());
    }

    #[test]
    fn restored_ground_cannot_reuse_a_different_season_color() {
        let s = Surface {
            weather: Weather::Seasons,
            period: 14400,
            ..Default::default()
        };
        let sky = atmosphere::WeatherFrame::default();
        // Autumn and spring have similar moisture and little snow. A
        // renderer using only those two channels would mix cached strips.
        let mut keys = std::collections::BTreeMap::new();
        let mut found = false;
        for f in 0..s.period {
            let w = climate(&s, f);
            let u = uniforms(&s, w, &sky, f, &[[0.; 2]; 8], None);
            assert_eq!(u[28..30], w.palette.map(|v| f32::from(v) / 100.));
            if let Some(prev) = keys.insert((w.wet, w.snow), w) {
                if prev.palette != w.palette {
                    assert_ne!(prev, w);
                    found = true;
                }
            }
        }
        assert!(found);
        assert_eq!(climate(&s, 3600).palette, [100, 0]);
        assert_eq!(climate(&s, 10800).palette, [0, 100]);
    }

    #[test]
    fn climate_uses_match_time_and_round_trips() {
        let mut s = Surface {
            weather: Weather::Seasons,
            period: 480,
            ..Default::default()
        };
        assert_eq!(climate(&s, 0), climate(&s, 480));
        assert!(climate(&s, 240).snow > 90 && climate(&s, 360).wet >= 90);
        s.weather = Weather::Snow;
        assert_eq!(climate(&s, 0).snow, 0);
        assert_eq!(climate(&s, 240).snow, 50);
        assert_eq!(climate(&s, 999).snow, 100);
        s.weather = Weather::Rain;
        s.snow = Some(55);
        assert_eq!(
            climate(&s, 480),
            WeatherState {
                wet: 100,
                snow: 0,
                palette: [0, 0]
            }
        );
    }
}
