//! An additional fragment entry point only compiled for opted-in maps.
//! It shares the base TMP draw's coverage, vertex ABI, light and depth.
use crate::render::batch::{
    BatchRenderer, SPRITE_INSTANCE_ATTRIBUTES, SpriteInstance, ZDEPTH_SHADER,
};

pub(super) struct Pipelines {
    pub(super) ground: wgpu::RenderPipeline,
    pub(super) water: wgpu::RenderPipeline,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub(super) mask: Option<wgpu::RenderPipeline>,
}

const EMBEDDED: &str = include_str!("../../../RenderFilters/Core/oreo_landforms.wgsl");
const PLAIN: &str = "
fn geo_outcrop(s: GeoSample) -> vec3f { return s.legacy; }
fn geo_tide_detail(start:vec3f, p:vec2f, b:vec4f, depth:f32, ripple:vec2f) -> vec3f { return start; }
fn geo_vent(p:vec2f, uv:vec2f, coast:f32) -> vec4f { return vec4f(0.); }
";

fn shader_source(detail: &str) -> String {
    let text = format!(
        "{ZDEPTH_SHADER}\n{}\n{}\n{detail}",
        include_str!("ramp.wgsl"),
        concat!(
            include_str!("marks.wgsl"),
            "\n",
            include_str!("landscape.wgsl"),
            "\n",
            include_str!("tide.wgsl")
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
        for name in ["vs_tide", "fs_tide", "fs_tide_mask", "fs_landscape"] {
            assert!(
                module.entry_points.iter().any(|entry| entry.name == name),
                "{name}"
            );
        }
    }
}

pub(super) fn create(device: &wgpu::Device, batch: &BatchRenderer, geology: bool) -> Pipelines {
    if !geology {
        return make_pipelines(device, batch, PLAIN);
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
                Ok(make_pipelines(device, batch, &source))
            })
        {
            log::info!("Landscape geology loaded from oreo_landforms.wgsl");
            return p;
        }
        log::warn!("Using embedded landscape geology");
    }
    make_pipelines(device, batch, EMBEDDED)
}

fn make_pipelines(device: &wgpu::Device, batch: &BatchRenderer, detail: &str) -> Pipelines {
    let tex = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: if binding == 1 {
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
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<SpriteInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &SPRITE_INSTANCE_ATTRIBUTES,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(!water),
                    depth_compare: Some(if water {
                        wgpu::CompareFunction::Equal
                    } else {
                        wgpu::CompareFunction::LessEqual
                    }),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
    let blend = Some(wgpu::BlendState::ALPHA_BLENDING);
    let ground = make(
        "Landscape terrain",
        &pipeline_layout,
        "vs_main",
        "fs_landscape",
        batch.target_format(),
        false,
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
        water,
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        mask,
    }
}

pub(super) fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    views: [&wgpu::TextureView; 8],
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
        ],
    })
}
