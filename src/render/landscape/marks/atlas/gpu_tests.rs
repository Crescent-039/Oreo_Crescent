use super::*;
use crate::render::terrain_draw_gpu_tests::Gpu;
use wgpu::util::DeviceExt;

#[test]
#[ignore = "needs a GPU for sparse terrain texture readback"]
fn exact_page_seams_growth_reuse_and_reclamation() {
    let Gpu { device, queue } = Gpu::new();
    let mut h = History::new([1024, 1024]);
    let mut atlas = Atlas::new(&device, &mut h);
    let shader = format!(
        "{}\n{}",
        include_str!("../../marks.wgsl").replace("@group(2)", "@group(0)"),
        r#"
@group(0) @binding(0) var<storage,read_write> probes:array<vec4f>;
@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id:vec3u) {
    probes[id.x]=geo_ink(probes[id.x].xy);
}"#
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(shader.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let sample_layer = |atlas: &Atlas, probes: &[[f32; 4]], extra: bool| {
        let [ink, table] = if extra { atlas.detail() } else { atlas.views() };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(probes),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&ink),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&table),
                },
            ],
        });
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: buffer.size(),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut cmd = device.create_command_encoder(&Default::default());
        {
            let mut pass = cmd.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(probes.len() as u32, 1, 1);
        }
        cmd.copy_buffer_to_buffer(&buffer, 0, &read, 0, buffer.size());
        queue.submit([cmd.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        let result: Vec<[f32; 4]> =
            bytemuck::cast_slice(&read.slice(..).get_mapped_range().unwrap()).to_vec();
        result
    };
    let sample = |atlas: &Atlas, pts: &[[f32; 4]]| sample_layer(atlas, pts, false);
    let probes = [
        [32., 32., 0., 0.],
        [8191.5, 8191.5, 0., 0.],
        [32., 31.5, 0., 0.],
        [64.5, 64.5, 0., 0.],
        [512.5, 512.5, 0., 0.],
        [32.5, 32.5, 0., 0.],
    ];
    let zero = [0.; 4];
    assert_eq!(atlas.bytes(), 4);
    assert_eq!(sample(&atlas, &probes), [zero; 6]);
    h.pixel(31, 31, [255, 0, 0, 0]);
    h.pixel(8191, 8191, [0, 255, 0, 0]);
    assert!(atlas.flush(&mut h, &queue, 1).1);
    assert_eq!(atlas.bytes(), 256 * 256 * 4 + 16 * 4096);
    let first = sample(&atlas, &probes);
    assert_eq!(first[0], [0.25, 0., 0., 0.]);
    assert_eq!(first[1], [0., 1., 0., 0.]);
    assert_eq!(first[2], [0.5, 0., 0., 0.]);
    h.pixel(32, 31, [0, 255, 0, 0]);
    h.pixel(31, 32, [0, 0, 255, 0]);
    h.pixel(32, 32, [0, 0, 0, 255]);
    for i in 1..=12 {
        h.pixel(i * 32, 200, [255; 4]);
    }
    assert!(atlas.flush(&mut h, &queue, 2).1);
    let after = sample(&atlas, &probes);
    assert_eq!(after[0], [0.25; 4]);
    assert_eq!(after[1], first[1]);
    assert_eq!(after[2], [0.5, 0.5, 0., 0.]);
    assert_eq!(after[5], [0., 0., 0., 1.]);
    assert_eq!(atlas.flush(&mut h, &queue, 3), (0, false));
    h.decay(3, 0);
    h.decay(12003, 0);
    h.pixel(64, 64, [255; 4]);
    assert!(!atlas.flush(&mut h, &queue, 12003).1);
    assert_eq!(
        sample(&atlas, &probes),
        [zero, zero, zero, [1.; 4], zero, zero]
    );
    assert!(atlas.flush(&mut h, &queue, 12140).1);
    assert_eq!(sample(&atlas, &probes)[3], [1.; 4]);
    h.decay(24003, 0);
    atlas.flush(&mut h, &queue, 24003);
    assert!(atlas.flush(&mut h, &queue, 24140).1);
    assert_eq!(atlas.bytes(), 4);
    assert_eq!(sample(&atlas, &probes), [zero; 6]);
    assert!(!atlas.has_basins());
    // One row-sized batch per group of eight, plus a page table write.
    h.decay(24200, 0);
    let mut row = Vec::new();
    for i in 0..64 {
        let x = i * 64 + 6;
        h.pixel(x, 7, [i as u8 + 1, 0, 0, 255]);
        row.push([x as f32 + 0.5, 7.5, 0., 0.]);
    }
    assert_eq!(atlas.flush(&mut h, &queue, 24200), (9, true));
    let sampled = sample(&atlas, &row);
    for (i, value) in sampled.iter().enumerate() {
        assert!((value[0] * 255. - (i + 1) as f32).abs() < 0.001);
    }
    // A clean page between two dirty ones is never overwritten.
    for i in [2, 4] {
        h.pixel(i * 64 + 6, 7, [0, 255, 0, 0]);
    }
    assert_eq!(atlas.flush(&mut h, &queue, 24201), (2, false));
    let edited = sample(&atlas, &row);
    assert_eq!(edited[3], sampled[3]);
    assert_eq!(edited[4][1], 1.);
    // The smaller plane is allocated independently and does not need
    // a duplicate of the 64 base slots. A thermal-only change only
    // updates that side. The original tread survives the timed blast.
    assert!(atlas.has_basins());
    let baseline = atlas.bytes();
    assert_eq!(atlas.detail.budget.capacity, 0);
    let extra = [[6.5, 7.5, 0., 0.], [70.5, 7.5, 0., 0.]];
    h.touch(6, 7, [0, 255, 0, 0], [0, 255, 0, 0], 24204, false);
    assert!(atlas.flush(&mut h, &queue, 24202).1);
    assert_eq!(atlas.detail.budget.capacity, 16);
    assert_eq!(
        atlas.bytes(),
        baseline + 16 * 4096 + atlas.detail.slots.entries.len() as u64 * 4
    );
    assert_eq!(sample_layer(&atlas, &extra, true), [[0., 1., 0., 0.], zero]);
    h.decay(24204, 0);
    assert!(!atlas.flush(&mut h, &queue, 24204).1);
    assert_eq!(sample_layer(&atlas, &extra, true), [zero; 2]);
    assert_eq!(sample(&atlas, &extra)[0], sampled[0]);
    assert!(atlas.flush(&mut h, &queue, 24340).1);
    assert_eq!(atlas.detail.budget.capacity, 0);
    assert_eq!(sample_layer(&atlas, &extra, true), [zero; 2]);
    assert_eq!(sample(&atlas, &extra)[1], sampled[1]);

    // A rejected thirteenth coat cannot pin an empty detail page or
    // prevent the original plane from returning all its slots.
    let mut h = History::new([32, 32]);
    let mut atlas = Atlas::new(&device, &mut h);
    for t in 50..62 {
        h.touch(3, 5, [0, 88, 0, 0], [0; 4], t, false);
    }
    atlas.flush(&mut h, &queue, 1);
    assert!(h.finish.is_empty());
    h.touch(3, 5, [0, 99, 0, 0], [12, 230, 0, 0], 5, false);
    assert!(h.finish.is_empty() && h.film_dirty.is_empty());
    atlas.flush(&mut h, &queue, 2);
    h.decay(63, 0);
    atlas.flush(&mut h, &queue, 63);
    assert!(h.pages.is_empty() && h.finish.is_empty());
    atlas.flush(&mut h, &queue, 249);
    assert_eq!(atlas.bytes(), 4);
}
