//! Read back the production sky and precipitation passes. A synthetic
//! height field isolates terrain dependence from the underlying artwork.
use super::super::{climate, materials, pipeline, uniforms};
use super::*;
use crate::render::batch::BatchRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, sprite};
use wgpu::util::DeviceExt;

#[test]
#[ignore = "needs a GPU for atmosphere, sight and depth readback"]
fn weather_tracks_visible_terrain_without_touching_depth() {
    let gpu = Gpu::new();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let size = [256, 160];
    let raw = wgpu::TextureFormat::Rgba8Unorm;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let batch = BatchRenderer::new_with_device(device, queue, format);
    let pipes = pipeline::create(device, &batch, &[], false);
    let buffer = |bytes: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage,
        })
    };
    let upload = |tex: &wgpu::Texture, bytes: &[u8]| {
        queue.write_texture(
            tex.as_image_copy(),
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * tex.width()),
                rows_per_image: Some(tex.height()),
            },
            tex.size(),
        );
    };
    let uniform = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
    let camera_data = buffer(bytemuck::bytes_of(&camera(size)), uniform);
    let source = buffer(bytemuck::cast_slice(&[0u32, 0, 1, 1000]), uniform);
    let sight = gpu.target(size, raw);
    let sight_view = sight.create_view(&Default::default());
    let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: batch.camera_bind_group_layout(),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_data.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&sight_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: source.as_entire_binding(),
            },
        ],
    });
    let field = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Test valley"),
        size: wgpu::Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 6,
        },
        format: raw,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        view_formats: &[],
    });
    let terrain = |height, shore, bend, horizon| {
        let layers = [
            [height, 128u8, 0, 128],
            [shore, 255, 0, 128],
            [128, shore, 0, bend],
            [0, 0, 128, 128],
            [0; 4],
            [horizon; 4],
        ]
        .map(|pixel| [pixel; 64]);
        upload(&field, bytemuck::cast_slice(&layers));
    };
    let map = field.create_view(&Default::default());
    let wind = materials::sea(device, queue);
    let dummy = gpu.target([1, 1], raw).create_view(&Default::default());
    let atlas = batch.create_zdepth_bind_group_on_device(device, &dummy, &dummy);
    let tile = sprite([0.; 2], [60., 30.], 0.);
    let vertices = buffer(bytemuck::bytes_of(&tile), wgpu::BufferUsages::VERTEX);
    let params = buffer(bytemuck::cast_slice(&[0f32; FLOATS]), uniform);
    let bindings = pipeline::bind(
        device,
        &pipes.ground.get_bind_group_layout(2),
        [
            &dummy, &map, &map, &dummy, &dummy, &dummy, &dummy, &wind, &map, &dummy, &dummy,
        ],
        &params,
    );
    let color = gpu.target(size, format);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let draw = |style: &Surface, frame, offset, zoom| {
        let mut cam = camera(size);
        cam.camera_pos = offset;
        cam.zoom = zoom;
        queue.write_buffer(&camera_data, 0, bytemuck::bytes_of(&cam));
        let mut u = uniforms(
            style,
            climate(style, frame),
            &WeatherFrame::default(),
            frame,
            &[[0.; 2]; 8],
            None,
        );
        // Landscape::update also supplies the first free layer after the
        // ordinary planes. The sixth plane here is the solar horizon.
        u[STRATA + 1] = field.depth_or_array_layers() as f32;
        queue.write_buffer(&params, 0, bytemuck::cast_slice(&u));
        let passes = Passes::for_frame(&u);
        let mut encoder = device.create_command_encoder(&Default::default());
        let grey = wgpu::Color {
            r: 0.05,
            g: 0.05,
            b: 0.05,
            a: 1.,
        };
        clear(&mut encoder, &cv, &dv, 32000, wgpu::LoadOp::Clear(grey));
        {
            let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                &mut encoder,
                &cv,
                &dv,
            );
            pass.set_bind_group(0, &camera_group, &[]);
            pass.set_bind_group(1, &atlas, &[]);
            pass.set_bind_group(2, &bindings, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            for (enabled, pipeline) in [
                (passes.light, &pipes.sky),
                (passes.precipitation, &pipes.precipitation),
            ] {
                if enabled {
                    pass.set_pipeline(pipeline);
                    pass.draw(0..3, 0..1);
                }
            }
        }
        let reads = [
            gpu.read(&mut encoder, &color),
            gpu.read(&mut encoder, &depth),
        ];
        let mut data = gpu.finish(encoder, &reads, size);
        let z = data.pop().unwrap();
        (data.pop().unwrap(), z)
    };
    let still = |s: &Surface, frame| draw(s, frame, [0.; 2], 1.);
    let row = size[0] as usize * 4;
    let mut a = vec![127; row * size[1] as usize];
    upload(&sight, &a);
    terrain(128, 128, 160, 0);
    let (plain, depth_before) = still(&Surface::default(), 0);
    let dawn = Surface {
        moisture: 94,
        air_depth: 100,
        day_offset: 75,
        wind: 17,
        ..Default::default()
    };
    let (mist, z) = still(&dawn, 130);
    assert!(z == depth_before);
    assert!(mist == still(&dawn, 130).0, "a paused cloud drifted");
    let moved = draw(&dawn, 130, [17., 0.], 1.).0;
    for (old, new) in mist.chunks_exact(row).zip(moved.chunks_exact(row)) {
        assert!(
            old[17 * 4..] == new[..row - 17 * 4],
            "mist shifted with the camera"
        );
        assert!(new[row - 17 * 4..] == plain[row - 17 * 4..row]);
    }
    let sum = |data: &[u8]| data.iter().map(|v| u64::from(*v)).sum::<u64>();
    terrain(128, 128, 160, 255);
    let sheltered = still(&dawn, 130).0;
    let red = |data: &[u8]| data.iter().step_by(4).map(|v| u64::from(*v)).sum::<u64>();
    assert!(red(&mist) > red(&sheltered));
    terrain(136, 254, 95, 0);
    let ridge = still(&dawn, 130).0;
    assert!(sum(&mist) > sum(&ridge) + 5 * u64::from(size[0] * size[1]));
    let dry = Surface {
        air_depth: 0,
        ..dawn
    };
    let bare = still(&dry, 130).0;
    terrain(128, 128, 160, 0);
    assert!(bare == still(&dry, 130).0);

    // Broad cloud shade has a fixed footprint in world pixels. Compare
    // matching world points at two zooms, allowing one encoded level.
    let overcast = Surface {
        clouds: 100,
        wind: 75,
        ..Default::default()
    };
    let cloud = still(&overcast, 75).0;
    assert!(cloud != plain && cloud != still(&overcast, 335).0);
    let close = draw(&overcast, 75, [0.25; 2], 2.).0;
    for y in 0..size[1] as usize / 2 {
        for x in 0..size[0] as usize / 2 {
            let i = y * row + 4 * x;
            assert!(cloud[i].abs_diff(close[2 * i]) <= 1);
        }
    }

    // The first three strips are shroud, the shroud fringe, and explored
    // but unseen terrain. A moving squall cannot add local information.
    for strip in a.chunks_exact_mut(row) {
        strip[..32 * 4].fill(2);
        strip[32 * 4..64 * 4].fill(5);
        strip[64 * 4..96 * 4].fill(66);
    }
    upload(&sight, &a);
    for weather in [Weather::Storm, Weather::Blizzard, Weather::Sandstorm] {
        let style = Surface {
            weather,
            air_depth: 100,
            ..overcast.clone()
        };
        let (early, z) = still(&style, 83);
        let later = still(&style, 151).0;
        assert!(z == depth_before);
        assert!(early != later);
        for (first, next) in early.chunks_exact(row).zip(later.chunks_exact(row)) {
            assert!(first[..96 * 4] == next[..96 * 4]);
            assert!(first[..64 * 4] == plain[..64 * 4]);
        }
    }
}
