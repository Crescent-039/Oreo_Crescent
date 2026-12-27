use crate::render::terrain_draw_gpu_tests::Gpu;
use crate::util::lepton::{GROUND_LEVEL_HEIGHT_LEPTONS, ground_height_leptons};
use wgpu::util::DeviceExt;

#[test]
#[ignore = "requires GPU, projects simulation heights through the shipping footprint shader"]
fn contact_projection_round_trips_all_ground_planes() {
    let mut probes = Vec::new();
    let mut expected = Vec::new();
    for ramp in 0u8..=20 {
        // Multiples of 32 give exact multiples of 13 height leptons.
        for x in (0..256).step_by(32) {
            for y in (0..256).step_by(32) {
                let h = ground_height_leptons(0, ramp, x, y).unwrap() as f32
                    / GROUND_LEVEL_HEIGHT_LEPTONS as f32;
                let (x, y) = (x as f32 / 256.0, y as f32 / 256.0);
                probes.push([30.0 + 30.0 * (x - y), 15.0 * (x + y - h), ramp as f32, 0.0]);
                // A face parallel to our view collapses onto one line. The
                // visible edge (or midpoint) has the same projected position.
                let shift = match ramp {
                    5 => -h * 0.5,
                    9 | 13 => (1.0 - h) * 0.5,
                    _ => 0.0,
                };
                expected.push((ramp, x + shift, y + shift));
            }
        }
    }
    let Gpu { device, queue } = Gpu::new();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("ramp.wgsl"),
                r#"
@group(0) @binding(0) var<storage,read_write> probes: array<vec4f>;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id:vec3u) {
    let p = probes[id.x];
    probes[id.x] = vec4f(geo_footprint(p.xy,u32(p.z)),0.0,0.0);
}
"#
            )
            .into(),
        ),
    });
    let kernel = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let samples = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&probes),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: samples.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &kernel.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: samples.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&kernel);
        pass.set_bind_group(0, &bindings, &[]);
        assert_eq!(probes.len(), 64 * 21);
        pass.dispatch_workgroups(21, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&samples, 0, &read, 0, samples.size());
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    read.slice(..)
        .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let bytes = read.slice(..).get_mapped_range().unwrap();
    let result: &[[f32; 4]] = bytemuck::cast_slice(&bytes);
    assert_eq!(result.len(), expected.len());
    for (point, (ramp, x, y)) in result.iter().zip(expected) {
        assert!(
            (point[0] - x).abs().max((point[1] - y).abs()) < 1.0e-5,
            "ramp {ramp}: {point:?}, expected {x}, {y}"
        );
    }
}
