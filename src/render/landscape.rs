//! Optional world-space surface composition, before palette lighting and shroud.
//! Ground classes stay fixed to the authored geography. Live TMP coverage,
//! elevation, Z, bridges, damage decals and water remain authoritative.
mod field;
mod marks;
mod materials;
mod pipeline;

#[cfg(all(test, tests_render_a_r))]
mod ramp_tests;

use crate::assets::asset_manager::AssetManager;
use crate::map::landscape::{Biome, Surface, Weather};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::theater::TheaterData;
use crate::render::batch::BatchRenderer;
use crate::rules::ini_parser::IniFile;
pub(crate) use marks::Contact;

/// Validated, enabled style retained through a graphics-device loss.
/// The renderer is the only place that can construct or change it.
#[derive(Clone)]
pub(crate) struct LandscapeProfile {
    recipe: Surface,
}

impl LandscapeProfile {
    pub(crate) fn recipe(&self) -> &Surface {
        &self.recipe
    }
}

pub(crate) fn restored(style: Option<&Surface>) -> Option<LandscapeProfile> {
    let recipe = style?;
    if let Err(error) = recipe.validate() {
        log::warn!("Saved surface disabled: {error}");
        return None;
    }
    (recipe.strength != 0).then(|| LandscapeProfile {
        recipe: recipe.clone(),
    })
}

pub(crate) fn settings(ini: &IniFile) -> Option<LandscapeProfile> {
    match Surface::parse(ini) {
        Ok(value) => value
            .filter(|v| v.strength != 0)
            .map(|recipe| LandscapeProfile { recipe }),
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
}

/// All four phases come from the match clock, not a client frame counter.
/// Rounding to percent allows stationary cameras to keep their ground copy.
pub(super) fn climate(s: &Surface, frame: u32) -> WeatherState {
    let biome_snow = if s.biome == Biome::Tundra { 74 } else { 0 };
    let snow = s.snow.unwrap_or(biome_snow) as f32;
    let wet = s.moisture as f32;
    let p = frame as f32 / s.period as f32;
    let rise = |v: f32| v * v * (3.0 - 2.0 * v);
    let (snow, wet) = match s.weather {
        Weather::Clear => (snow, wet),
        Weather::Snow => (snow + (100.0 - snow) * rise(p.min(1.0)), wet * 0.8),
        Weather::Rain => {
            let v = rise(p.min(1.0));
            (snow * (1.0 - v), wet + (100.0 - wet) * v)
        }
        Weather::Seasons => {
            // Late summer, wet autumn, snow cover, spring thaw.
            let phase = (frame % s.period) as f32 * 4.0 / s.period as f32;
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
    WeatherState {
        snow: snow.round() as u8,
        wet: wet.round() as u8,
    }
}

fn uniforms(s: &Surface, w: WeatherState) -> [f32; 12] {
    let biome = match s.biome {
        Biome::Meadow => 0.,
        Biome::Tundra => 1.,
        Biome::Badlands => 2.,
        Biome::Volcanic => 3.,
        Biome::Coast => 4.,
    };
    [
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
        0.,
        0.,
    ]
}

pub(crate) struct Landscape {
    style: Surface,
    pipeline: pipeline::Pipelines,
    bindings: wgpu::BindGroup,
    constants: wgpu::Buffer,
    weather: WeatherState,
    ground: super::climate::Field,
    device: wgpu::Device,
    base_views: [wgpu::TextureView; 4],
    atlas: marks::Atlas,
    wake_atlas: marks::Atlas,
    wakes: marks::Wakes,
    marks: marks::History,
    last: Option<u32>,
    epoch: u64,
    uploads: u64,
}

impl Landscape {
    pub(crate) fn profile(&self) -> LandscapeProfile {
        LandscapeProfile {
            recipe: self.style.clone(),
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
        let size = [terrain.width() as u32, terrain.height() as u32];

        if size.contains(&0)
            || size.into_iter().max().unwrap_or(0) > u32::from(crate::map::landscape::MAX_GRID_SIDE)
            || size[0].max(size[1]).max(materials::SIZE) > device.limits().max_texture_dimension_2d
            || device.limits().max_texture_array_layers < 4
        {
            log::warn!("OreoTerrain skipped: projected field {size:?} outside device limits");
            return None;
        }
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
            depth_or_array_layers: 3,
        };
        let map = texture("Landscape heights and signed distances", field_size);
        let data = field::build(terrain, theater);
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
        let mut marks = marks::History::new(size);
        let atlas = marks::Atlas::new(device, &mut marks);
        let mut wakes = marks::Wakes::new(size);
        let wake_atlas = wakes.atlas(device);
        let material = materials::upload(device, queue, assets, &style);
        let weather = climate(&style, 0);
        let constants = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Landscape weather"),
            size: (48 + std::mem::size_of::<super::climate::Field>()) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(
            &constants,
            0,
            bytemuck::cast_slice(&uniforms(&style, weather)),
        );
        let placeholder;
        let water = match water {
            Some(view) => view,
            None => {
                placeholder = texture("Landscape dry mask", wgpu::Extent3d::default())
                    .create_view(&Default::default());
                &placeholder
            }
        };
        let pipeline = pipeline::create(device, batch);
        let base_views = [
            water.clone(),
            map.create_view(&Default::default()),
            material,
            materials::sea(device, queue),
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
            style,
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
            epoch: 1,
            uploads: 0,
        })
    }

    fn bind(
        device: &wgpu::Device,
        pipeline: &pipeline::Pipelines,
        views: &[wgpu::TextureView; 4],
        atlas: &marks::Atlas,
        wake_atlas: &marks::Atlas,
        constants: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let [ink, table] = atlas.views();
        let [foam, waves] = wake_atlas.views();
        pipeline::bind(
            device,
            &pipeline.ground.get_bind_group_layout(2),
            [
                &views[0], &views[1], &views[2], &ink, &table, &foam, &waves, &views[3],
            ],
            constants,
        )
    }

    pub(crate) fn has_trails(&mut self, live: impl Fn(u64) -> bool) -> bool {
        self.wakes.active(live)
    }

    pub(crate) fn replaces_ring(&mut self, id: u64, xy: [i32; 2]) -> bool {
        self.wakes.replace_ring(id, xy)
    }

    pub(crate) fn revision(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn update(
        &mut self,
        queue: &wgpu::Queue,
        frame: u32,
        contacts: impl Iterator<Item = Contact>,
        atmosphere: &super::climate::Field,
    ) {
        let ground = atmosphere.ground();
        let w = if ground.active() {
            WeatherState {
                wet: (ground.base.soil[0] * 100.).round() as u8,
                snow: (ground.base.soil[1] * 100.).round() as u8,
            }
        } else {
            climate(&self.style, frame)
        };
        if self.ground != ground || self.weather != w {
            self.epoch = self.epoch.wrapping_add(1);
            queue.write_buffer(&self.constants, 0, bytemuck::cast_slice(&uniforms(&self.style, w)));
            queue.write_buffer(&self.constants, 48, bytemuck::bytes_of(&ground));
            self.weather = w;
            self.ground = ground;
            // Tuner changes and cinematic shots can arrive on a frozen game tick.
            if self.last == Some(frame) {
                queue.write_buffer(&self.constants, 40, bytemuck::bytes_of(&(frame as f32 / 30.)));
                return;
            }
        }
        if self.last == Some(frame) {
            return;
        }
        self.last = Some(frame);
        self.wakes.begin(frame);
        let contacts = contacts.inspect(|contact| {
            if let Contact::Wake(id, pos) = *contact {
                self.wakes.add(id, pos, frame);
            }
        });
        if self.style.tracks || self.style.scars {
            let wash = if atmosphere.active() {
                let [rain, snow, _, dust] = atmosphere.base.fall;
                ((rain + snow + dust) * 9.).min(16.) as u32
            } else if matches!(self.style.weather, Weather::Clear) {
                0
            } else {
                u32::from(w.wet.max(w.snow)) / 12
            };
            self.marks.capture(frame, &self.style, wash, contacts);
        } else {
            contacts.take(8192).for_each(drop);
        }
        let wake_resized = self.wakes.flush(&mut self.wake_atlas, queue, frame);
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
            self.epoch = self.epoch.wrapping_add(1);
        }
        // Time and wake motion affect only the water overlay. They must
        // never evict the static land, including its colored beach, from
        // TerrainPicture. Freeze waves with the simulation.
        let seconds = frame as f32 / 30.0;
        queue.write_buffer(&self.constants, 40, bytemuck::bytes_of(&seconds));
        if frame % 30 == 0 && log::log_enabled!(log::Level::Debug) {
            log::debug!(
                "Landscape frame {frame}: marks {:?}, pages {}, snow {}, wet {}, mark bytes {}, wake bytes {}",
                self.marks.counts,
                self.uploads,
                w.snow,
                w.wet,
                self.atlas.bytes(),
                self.wake_atlas.bytes()
            );
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub(super) fn mask(&self) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup)> {
        Some((self.pipeline.mask.as_ref()?, &self.bindings))
    }

    pub(crate) fn draw_water<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        batch: &'a BatchRenderer,
        atlas: &'a wgpu::BindGroup,
        tiles: (&'a wgpu::Buffer, u32),
    ) {
        pass.set_pipeline(&self.pipeline.water);
        pass.set_bind_group(0, batch.camera_bind_group(), &[]);
        pass.set_bind_group(1, atlas, &[]);
        pass.set_bind_group(2, &self.bindings, &[]);
        pass.set_vertex_buffer(0, tiles.0.slice(..));
        pass.draw(0..6, 0..tiles.1);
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
    fn restores_validated_map_settings_only() {
        assert!(restored(None).is_none());
        let mut s = Surface::default();
        assert_eq!(restored(Some(&s)).unwrap().recipe(), &s);
        s.layers.base = Some("../other.dds".into());
        assert!(restored(Some(&s)).is_none());
        s.layers.base = None;
        s.period = 0;
        assert!(restored(Some(&s)).is_none());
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
        assert_eq!(climate(&s, 480), WeatherState { wet: 100, snow: 0 });
    }
}
