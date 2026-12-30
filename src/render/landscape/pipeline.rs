//! An additional fragment entry point only compiled for opted-in maps.
//! It shares the base TMP draw's coverage, vertex ABI, light and depth.
mod ledge_bounds;

use self::ledge_bounds::LedgeBounds;
use crate::render::batch::{
    BatchRenderer, CameraUniform, SPRITE_INSTANCE_ATTRIBUTES, SpriteInstance, ZDEPTH_SHADER,
};

pub(super) struct Pipelines {
    pub(super) ground: wgpu::RenderPipeline,
    pub(super) receivers: [wgpu::RenderPipeline; 3],
    pub(super) water: wgpu::RenderPipeline,
    pub(super) basins: wgpu::RenderPipeline,
    spray: wgpu::RenderPipeline,
    falls: Option<Falls>,
    pub(super) airborne: wgpu::RenderPipeline,
    pub(super) shade: wgpu::RenderPipeline,
    pub(super) crown: wgpu::RenderPipeline,
    pub(super) fringe: wgpu::RenderPipeline,
    pub(super) foliage: wgpu::RenderPipeline,
    pub(super) sky: wgpu::RenderPipeline,
    pub(super) precipitation: wgpu::RenderPipeline,
    pub(super) reflect: wgpu::RenderPipeline,
    pub(super) record: wgpu::RenderPipeline,
    pub(super) plate: wgpu::RenderPipeline,
    pub(super) hull: wgpu::RenderPipeline,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub(super) mask: Option<wgpu::RenderPipeline>,
}

const EMBEDDED: &str = include_str!("../../../RenderFilters/Core/oreo_landforms.wgsl");
const PLAIN: &str = "
fn geo_outcrop(s: GeoSample) -> vec3f { return s.legacy; }
fn geo_tide_detail(start:vec3f, p:vec2f, b:vec4f, depth:f32, ripple:vec2f, frost:f32) -> vec3f { return start; }
fn geo_ice_layer(c:vec3f,p:vec2f,b:vec4f,frost:f32) -> vec4f { return vec4f(c,1.); }
fn geo_vent(p:vec2f, uv:vec2f, coast:f32,snowpack:f32) -> vec4f { return vec4f(0.); }
";

struct Falls {
    pipe: wgpu::RenderPipeline,
    instances: wgpu::Buffer,
    bounds: Vec<LedgeBounds>,
}

impl Pipelines {
    pub(super) fn falls_visible(&self, camera: CameraUniform) -> bool {
        self.falls
            .as_ref()
            .is_some_and(|f| f.bounds.iter().any(|bounds| bounds.overlaps(camera)))
    }

    pub(super) fn waterfalls<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if let Some(falls) = &self.falls {
            // One draw for every ledge. Pool, runout, shoulder, feeder
            // and flight, mist and spray. Keep in sync with vs_falls.
            const STRIPS: u32 = 24;
            pass.set_pipeline(&falls.pipe);
            pass.set_vertex_buffer(0, falls.instances.slice(..));
            pass.draw(
                0..6 * (3 + 5 * STRIPS + 1 + 64),
                0..falls.bounds.len() as u32,
            );
        }
    }

    pub(super) fn spray<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, count: u32) {
        if count > 0 {
            // One uniform event per instance. The first eight quads form
            // the column, with 54 independently falling drops above it.
            pass.set_pipeline(&self.spray);
            pass.draw(0..6 * 62, 0..count);
        }
    }

    pub(super) fn vegetation<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        count: u32,
        blend_print: bool,
    ) {
        // Only during a fall: blend the fixed canopy print into the
        // rotating timber shadow in the same instanced draw.
        pass.set_pipeline(&self.shade);
        pass.draw(0..if blend_print { 12 } else { 6 }, 0..count);
        for pipeline in [&self.crown, &self.fringe] {
            pass.set_pipeline(pipeline);
            pass.draw(0..6, 0..count);
        }
    }
}

fn shader_source(detail: &str) -> String {
    let fade = super::underfoot::PRINT_FADE;
    let spans = super::canopy::SPANS.map(|w| format!("{w}.")).join(",");
    let text = format!(
        "{ZDEPTH_SHADER}\nconst PRINT_FADE: f32 = {fade};\nconst PARK_SPANS = array<f32,16>({spans});\n{}\n{}\n{detail}",
        include_str!("ramp.wgsl"),
        concat!(
            include_str!("../weather_visibility.wgsl"),
            "\n",
            include_str!("../climate_field.wgsl"),
            "\n",
            include_str!("marks.wgsl"),
            "\n",
            include_str!("scarps.wgsl"),
            "\n",
            include_str!("incline.wgsl"),
            "\n",
            include_str!("fields.wgsl"),
            "\n",
            include_str!("scenery.wgsl"),
            "\n",
            include_str!("excavation.wgsl"),
            "\n",
            include_str!("earth.wgsl"),
            "\n",
            include_str!("response.wgsl"),
            "\n",
            include_str!("biotope.wgsl"),
            "\n",
            include_str!("landscape.wgsl"),
            "\n",
            include_str!("tide.wgsl"),
            "\n",
            include_str!("river.wgsl"),
            "\n",
            include_str!("rapids.wgsl"),
            "\n",
            include_str!("basins.wgsl"),
            "\n",
            include_str!("splash.wgsl"),
            "\n",
            include_str!("falls.wgsl"),
            "\n",
            include_str!("transit.wgsl"),
            "\n",
            include_str!("haze.wgsl"),
            "\n",
            include_str!("atmosphere.wgsl"),
            "\n",
            include_str!("park.wgsl"),
            "\n",
            include_str!("canopy.wgsl"),
            "\n",
            include_str!("receivers.wgsl"),
            "\n",
            include_str!("mirror.wgsl")
        )
    );
    crate::render::tactical_shader::world_source(&text)
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn terrain_and_water_validate_as_one_shader_module() {
    for layer in [PLAIN, EMBEDDED] {
        let source = shader_source(layer);
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        for name in [
            "vs_tide",
            "fs_tide",
            "vs_basin",
            "fs_basin",
            "fs_tide_mask",
            "vs_spray",
            "fs_spray",
            "vs_falls",
            "fs_falls",
            "vs_plume",
            "fs_plume",
            "fs_landscape",
            "fs_earth_receiver",
            "fs_timber_receiver",
            "fs_tree_receiver",
            "vs_crown",
            "vs_woodland",
            "fs_foliage",
            "vs_branch_shadow",
            "fs_crown",
            "vs_sky",
            "fs_sky",
            "fs_weather",
            "fs_reflection",
            "fs_mirror_record",
            "fs_hull_plate",
            "fs_hull_mirror",
        ] {
            assert!(
                module.entry_points.iter().any(|entry| entry.name == name),
                "{name}"
            );
        }
        let (_, surface) = module.types.iter().find(|(_, ty)| {
            ty.name.as_deref() == Some("SurfaceParams")
        }).expect("surface uniform");
        let naga::TypeInner::Struct { span, members } = &surface.inner else { panic!("surface layout") };
        assert_eq!(*span as usize, super::atmosphere::FLOATS * 4);
        for (key, offset) in [
            ("motion", super::atmosphere::TRANSIT),
            ("weather", super::atmosphere::GROUND),
            ("geology", super::atmosphere::GEOLOGY),
            ("strata", super::atmosphere::STRATA),
        ] {
            let m = members.iter().find(|m| m.name.as_deref() == Some(key)).unwrap();
            assert_eq!(m.offset as usize, offset * 4, "{key}");
        }
    }
}

pub(super) fn create(
    device: &wgpu::Device,
    batch: &BatchRenderer,
    ledges: &[super::field::Ledge],
    geology: bool,
) -> Pipelines {
    if !geology {
        return make_pipelines(device, batch, ledges, PLAIN);
    }
    // A designer can iterate the climate artwork without rebuilding the
    // executable. Resolve from the installed Core directory at map load,
    // never from the map itself. Keep the bundled version as a fallback.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    if let Ok(source) =
        crate::render::filter_sources::ShaderFiles::new(None).read("oreo_landforms.wgsl")
    {
        if let Some(p) =
            crate::render::display_pipeline(device, "Landscape geology override", || {
                Ok(make_pipelines(device, batch, ledges, &source))
            })
        {
            log::info!("Landscape geology loaded from oreo_landforms.wgsl");
            return p;
        }
        log::warn!("Using embedded landscape geology");
    }
    make_pipelines(device, batch, ledges, EMBEDDED)
}

fn make_pipelines(
    device: &wgpu::Device,
    batch: &BatchRenderer,
    ledges: &[super::field::Ledge],
    detail: &str,
) -> Pipelines {
    let tex = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: if matches!(binding, 1 | 3 | 6) {
            wgpu::ShaderStages::VERTEX_FRAGMENT
        } else {
            wgpu::ShaderStages::FRAGMENT
        },
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Landscape inputs"),
        entries: &[
            tex(0, wgpu::TextureViewDimension::D2),
            tex(1, wgpu::TextureViewDimension::D2Array),
            tex(2, wgpu::TextureViewDimension::D2Array),
            tex(3, wgpu::TextureViewDimension::D2),
            tex(6, wgpu::TextureViewDimension::D2),
            tex(7, wgpu::TextureViewDimension::D2),
            tex(8, wgpu::TextureViewDimension::D2),
            tex(9, wgpu::TextureViewDimension::D2),
            tex(10, wgpu::TextureViewDimension::D2Array),
            tex(11, wgpu::TextureViewDimension::D2),
            tex(12, wgpu::TextureViewDimension::D2),
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Landscape terrain layer"),
        bind_group_layouts: &[
            Some(batch.camera_bind_group_layout()),
            Some(batch.zdepth_texture_layout()),
            Some(&layout),
        ],
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Landscape material shader"),
        source: wgpu::ShaderSource::Wgsl(
            crate::render::webgl::camera_source(device, shader_source(detail)).into(),
        ),
    });
    let make =
        |label, layout: &wgpu::PipelineLayout, vertex, fragment, format, water: bool, blend| {
            let targets = [
                Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                }),
                Some(wgpu::ColorTargetState {
                    format: super::occlusion::FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::RED,
                }),
            ];
            let instances = [Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SpriteInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &SPRITE_INSTANCE_ATTRIBUTES,
            })];
            let fall_attributes =
                wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32];
            let falls = [Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<super::field::Ledge>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &fall_attributes,
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers: if matches!(vertex, "vs_spray" | "vs_plume") {
                        &[]
                    } else if vertex == "vs_falls" {
                        &falls
                    } else {
                        &instances
                    },
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &targets[..if fragment == "fs_foliage" { 2 } else { 1 }],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: (!matches!(
                    fragment,
                    "fs_mirror_record" | "fs_hull_plate" | "fs_hull_mirror"
                ))
                .then_some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(!water),
                    depth_compare: Some(
                        if matches!(
                            fragment,
                            "fs_crown"
                                | "fs_foliage"
                                | "fs_spray"
                                | "fs_falls"
                                | "fs_plume"
                                | "fs_timber_receiver"
                        ) {
                            wgpu::CompareFunction::LessEqual
                        } else if vertex == "vs_sky" {
                            wgpu::CompareFunction::Always
                        } else if water {
                            wgpu::CompareFunction::Equal
                        } else {
                            wgpu::CompareFunction::LessEqual
                        },
                    ),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
    let blend = Some(wgpu::BlendState::ALPHA_BLENDING);
    let botanical = |label, vertex| {
        make(
            label,
            &pipeline_layout,
            vertex,
            "fs_crown",
            batch.target_format(),
            true,
            blend,
        )
    };
    let crown = botanical("Low cover and fallen timber", "vs_crown");
    let fringe = botanical("Filtered woodland edges", "vs_woodland");
    let foliage = make(
        "Opaque foliage, bark and visible surface",
        &pipeline_layout,
        "vs_woodland",
        "fs_foliage",
        batch.target_format(),
        false,
        None,
    );
    let shade = botanical("Tree shadows", "vs_branch_shadow");
    let airborne = make(
        "Wheel dust, tracks, snow and low flight",
        &pipeline_layout,
        "vs_plume",
        "fs_plume",
        batch.target_format(),
        true,
        blend,
    );
    let falls = (!ledges.is_empty()).then(|| {
        use wgpu::util::DeviceExt;
        let pipe = make(
            "Waterfall shelves and spray",
            &pipeline_layout,
            "vs_falls",
            "fs_falls",
            batch.target_format(),
            true,
            blend,
        );
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Waterfall ledges"),
            contents: bytemuck::cast_slice(ledges),
            usage: wgpu::BufferUsages::VERTEX,
        });
        Falls {
            pipe,
            instances,
            bounds: ledges.iter().copied().map(LedgeBounds::project).collect(),
        }
    });
    let spray = make(
        "Water impact columns and spray",
        &pipeline_layout,
        "vs_spray",
        "fs_spray",
        batch.target_format(),
        true,
        blend,
    );
    let precipitation = make(
        "Rain and snow",
        &pipeline_layout,
        "vs_sky",
        "fs_weather",
        batch.target_format(),
        true,
        blend,
    );
    let product = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Dst,
            dst_factor: wgpu::BlendFactor::Zero,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    };
    let sky = make(
        "Daylight and cloud shade",
        &pipeline_layout,
        "vs_sky",
        "fs_sky",
        batch.target_format(),
        true,
        Some(product),
    );
    let mirror_layout = |second: Option<wgpu::TextureSampleType>| {
        let mut entries = vec![tex(1, wgpu::TextureViewDimension::D2)];
        entries[0].visibility = wgpu::ShaderStages::FRAGMENT;
        if let Some(sample_type) = second {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: if sample_type == wgpu::TextureSampleType::Depth {
                    2
                } else {
                    3
                },
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
        }
        let sources = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Landscape mirror"),
            entries: &entries,
        });
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Landscape mirror sources"),
            bind_group_layouts: &[
                Some(batch.camera_bind_group_layout()),
                Some(batch.zdepth_texture_layout()),
                Some(&layout),
                Some(&sources),
            ],
            immediate_size: 0,
        })
    };
    let plate = make(
        "Visible water before hulls",
        &mirror_layout(None),
        "vs_sky",
        "fs_hull_plate",
        wgpu::TextureFormat::Rgba8Unorm,
        true,
        None,
    );
    let hull = make(
        "Reflect surface vessels",
        &mirror_layout(Some(wgpu::TextureSampleType::Float { filterable: true })),
        "vs_sky",
        "fs_hull_mirror",
        wgpu::TextureFormat::Rgba8Unorm,
        true,
        None,
    );
    let record = make(
        "Record landscape reflections",
        &mirror_layout(Some(wgpu::TextureSampleType::Depth)),
        "vs_sky",
        "fs_mirror_record",
        wgpu::TextureFormat::Rgba8Unorm,
        true,
        None,
    );
    let reflect = make(
        "Reflect at water depth",
        &mirror_layout(None),
        "vs_tide",
        "fs_reflection",
        batch.target_format(),
        true,
        blend,
    );
    let ground = make(
        "Landscape terrain",
        &pipeline_layout,
        "vs_main",
        "fs_landscape",
        batch.target_format(),
        false,
        blend,
    );
    let receivers = [
        ("vs_main", "fs_earth_receiver"),
        ("vs_crown", "fs_timber_receiver"),
        ("vs_woodland", "fs_tree_receiver"),
    ]
    .map(|(vertex, fragment)| {
        make(
            "Weathered ground and plant normals",
            &pipeline_layout,
            vertex,
            fragment,
            wgpu::TextureFormat::Rgba8Uint,
            true,
            None,
        )
    });
    let basins = make(
        "Landscape crater water",
        &pipeline_layout,
        "vs_basin",
        "fs_basin",
        batch.target_format(),
        true,
        blend,
    );
    let water = make(
        "Landscape water",
        &pipeline_layout,
        "vs_tide",
        "fs_tide",
        batch.target_format(),
        true,
        blend,
    );
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let mask = batch.water_recognition_layout().map(|recognition| {
        let mask_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Landscape water mask"),
            bind_group_layouts: &[
                Some(batch.camera_bind_group_layout()),
                Some(batch.zdepth_texture_layout()),
                Some(&layout),
                Some(recognition),
            ],
            immediate_size: 0,
        });
        make(
            "Landscape shoreline mask",
            &mask_layout,
            "vs_main",
            "fs_tide_mask",
            wgpu::TextureFormat::Rgba8Unorm,
            false,
            None,
        )
    });
    Pipelines {
        ground,
        receivers,
        water,
        basins,
        spray,
        falls,
        airborne,
        shade,
        crown,
        fringe,
        foliage,
        sky,
        precipitation,
        record,
        plate,
        hull,
        reflect,
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        mask,
    }
}

pub(super) fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    views: [&wgpu::TextureView; 11],
    uniform: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Landscape wrapping detail"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    });
    let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Landscape textures"),
        layout,
        entries: &[
            entry(0, wgpu::BindingResource::TextureView(views[0])),
            entry(1, wgpu::BindingResource::TextureView(views[1])),
            entry(2, wgpu::BindingResource::TextureView(views[2])),
            entry(3, wgpu::BindingResource::TextureView(views[3])),
            entry(4, wgpu::BindingResource::Sampler(&sampler)),
            entry(5, uniform.as_entire_binding()),
            entry(6, wgpu::BindingResource::TextureView(views[4])),
            entry(7, wgpu::BindingResource::TextureView(views[5])),
            entry(8, wgpu::BindingResource::TextureView(views[6])),
            entry(9, wgpu::BindingResource::TextureView(views[7])),
            entry(10, wgpu::BindingResource::TextureView(views[8])),
            entry(11, wgpu::BindingResource::TextureView(views[9])),
            entry(12, wgpu::BindingResource::TextureView(views[10])),
        ],
    })
}
