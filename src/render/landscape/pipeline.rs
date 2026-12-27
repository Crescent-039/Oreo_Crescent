//! An additional fragment entry point only compiled for opted-in maps.
//! It shares the base TMP draw's coverage, vertex ABI, light and depth.
use crate::render::batch::{
    BatchRenderer, SPRITE_INSTANCE_ATTRIBUTES, SpriteInstance, ZDEPTH_SHADER,
};

pub(super) fn create(device: &wgpu::Device, batch: &BatchRenderer) -> wgpu::RenderPipeline {
    let tex = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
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
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::FRAGMENT,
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
    let text = format!(
        "{ZDEPTH_SHADER}\n{}\n{}",
        include_str!("ramp.wgsl"),
        concat!(
            include_str!("marks.wgsl"),
            "\n",
            include_str!("landscape.wgsl")
        )
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Landscape material shader"),
        source: wgpu::ShaderSource::Wgsl(
            crate::render::webgl::camera_source(
                device,
                crate::render::tactical_shader::world_source(&text),
            )
            .into(),
        ),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Landscape terrain"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SpriteInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &SPRITE_INSTANCE_ATTRIBUTES,
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_landscape"),
            targets: &[Some(wgpu::ColorTargetState {
                format: batch.target_format(),
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    pipeline
}

pub(super) fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    views: [&wgpu::TextureView; 5],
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
        ],
    })
}
