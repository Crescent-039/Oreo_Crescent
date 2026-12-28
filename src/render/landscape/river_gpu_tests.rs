//! Exercise the real water and spray pipelines on a raised water tile.
//! The A plane is programmable so the impact can lose sight independently
//! of its droplets or the visible edge of its expanding ring.
use super::*;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, sprite};
use wgpu::util::DeviceExt;

#[test]
#[ignore = "needs a GPU for water, sight and native depth readback"]
fn raised_river_impacts_respect_flow_sight_and_native_depth() {
    let gpu = Gpu::new();
    let (device, queue) = (&gpu.device, &gpu.queue);
    // Include both anchors at y=150 and y=210 in the sight texture.
    let size = [128, 240];
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let batch = BatchRenderer::new_with_device(device, queue, format);
    let pipes = pipeline::create(device, &batch);
    let buffer = |bytes: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage,
        })
    };
    let uniform = wgpu::BufferUsages::UNIFORM;
    let camera_data = buffer(bytemuck::bytes_of(&camera(size)), uniform);
    let source = buffer(bytemuck::cast_slice(&[0u32, 0, 1, 1000]), uniform);
    let raw = wgpu::TextureFormat::Rgba8Unorm;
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
        label: Some("Raised river bed"),
        size: wgpu::Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 4,
        },
        format: raw,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        view_formats: &[],
    });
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
    let mut layers = [
        [130u8, 0, 80, 5],
        [112, 110, 112, 150],
        [128, 112, 150, 128],
        [0, 0, 128, 128],
    ]
    .map(|pixel| [pixel; 64]);
    // The physical centre (6.5,4.5) alone has a current. Its projected
    // bed at (5.5,3.5) is still, two levels above the default water.
    layers[3][4 * 8 + 6] = [0, 0, 246, 128];
    upload(&field, bytemuck::cast_slice(&layers));
    let map = field.create_view(&Default::default());
    let wind = materials::sea(device, queue);
    let dummy = gpu.target([1, 1], raw).create_view(&Default::default());
    let page = gpu.target([1, 1], raw);
    upload(&page, &[65, 109, 124, 255]);
    let page_view = page.create_view(&Default::default());
    let atlas = batch.create_zdepth_bind_group_on_device(device, &page_view, &dummy);
    let mut tile = sprite([30., 135.], [60., 30.], -60.);
    tile.draw_state.fx_flags = 130 << crate::render::draw_state::FX_TERRAIN_ELEVATION_SHIFT;
    let vertices = buffer(bytemuck::bytes_of(&tile), wgpu::BufferUsages::VERTEX);
    let mut values = [0f32; atmosphere::FLOATS];
    values[..4].copy_from_slice(&[1., 1., 0.6, 0.5]);
    values[7] = 8.;
    values[10] = 1.36;
    values[24] = 1.;
    values[26] = 1.;
    values[64..68].copy_from_slice(&[6.5, 4.5, 0.18, 2.]);
    values[atmosphere::DETAILS + 3] = 0.75;
    let params = buffer(
        bytemuck::cast_slice(&values),
        uniform | wgpu::BufferUsages::COPY_DST,
    );
    let table_tex = gpu.target([2, 2], raw);
    let ink_tex = gpu.target([32, 32], raw);
    let ink = ink_tex.create_view(&Default::default());
    let table = table_tex.create_view(&Default::default());
    upload(&ink_tex, bytemuck::cast_slice(&[[0u8, 170, 0, 233]; 1024]));
    // Leave the page table empty until the crater checks below.
    let bindings = pipeline::bind(
        device,
        &pipes.ground.get_bind_group_layout(2),
        [
            &dummy, &map, &map, &ink, &table, &dummy, &dummy, &wind, &map, &dummy, &dummy,
        ],
        &params,
    );
    let color = gpu.target(size, format);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let draw = |mut u: [f32; atmosphere::FLOATS], count: u32, fog: u8, z: u16| {
        u[30] = count as f32;
        queue.write_buffer(&params, 0, bytemuck::cast_slice(&u));
        let mut a = vec![127; (size[0] * size[1] * 4) as usize];
        if fog == 1 {
            a[((150 * size[0] + 60) * 4) as usize] = 66;
        } else if fog == 2 {
            a[..135 * size[0] as usize * 4].fill(66);
        } else if fog == 3 {
            for row in a.chunks_exact_mut(size[0] as usize * 4) {
                row[..60 * 4].fill(66);
            }
        }
        upload(&sight, &a);
        let mut encoder = device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            z,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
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
            for pipeline in [&pipes.ground, &pipes.water, &pipes.basins] {
                pass.set_pipeline(pipeline);
                pass.draw(0..6, 0..1);
            }
            pipes.spray(&mut pass, count);
        }
        let reads = [
            gpu.read(&mut encoder, &color),
            gpu.read(&mut encoder, &depth),
        ];
        let mut data = gpu.finish(encoder, &reads, size);
        let z = data.pop().unwrap();
        (data.pop().unwrap(), z)
    };
    let visible = |u, count| draw(u, count, 0, u16::MAX);
    let above = 135 * size[0] as usize * 4;
    let (still, bed_z) = visible(values, 0);
    let (impact, impact_z) = visible(values, 1);
    assert_eq!(impact_z, bed_z, "spray must not write depth");
    assert_eq!(visible(values, 1).0, impact, "paused frame drifted");
    let changes = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(x, y)| x != y)
            .count()
    };
    assert!(changes(&still[..above], &impact[..above]) > 80);
    assert!(changes(&still[above..], &impact[above..]) > 80);
    assert_eq!(draw(values, 1, 1, u16::MAX), draw(values, 0, 1, u16::MAX));
    assert_eq!(draw(values, 1, 2, u16::MAX).0[..above], still[..above]);
    assert_eq!(draw(values, 1, 0, 32000), draw(values, 0, 0, 32000));
    let mut reversed = values;
    reversed[24] = -1.;
    assert!(changes(&visible(reversed, 0).0, &still) > 40);
    let mut old = values;
    old[atmosphere::DETAILS + 3] = 0.;
    old[66] = 0.015;
    let (ring, _) = visible(old, 1);
    assert_eq!(ring[..above], still[..above]);
    assert!(changes(&ring, &visible(old, 0).0) > 40);
    assert_eq!(draw(old, 1, 1, u16::MAX), draw(old, 0, 1, u16::MAX));
    old[67] = -2.;
    assert_eq!(visible(old, 1).0, ring, "level must not scale legacy foam");
    old[67] = -8.;
    assert_eq!(
        visible(old, 1),
        visible(old, 0),
        "a wave with its origin outside sight is hidden"
    );
    values[66] = 0.79;
    assert_eq!(visible(values, 1).0[..above], still[..above]);

    // Reuse the raised dry tile and verify the moving reflections share
    // the same physical footprint as the baked bowl.
    layers[0].fill([130, 0, 80, 1]);
    layers[1].fill([245, 110, 112, 150]);
    layers[2].fill([128, 245, 150, 128]);
    upload(&field, bytemuck::cast_slice(&layers));
    let mut wet = values;
    wet[5] = 1.;
    wet[atmosphere::DETAILS + 4..atmosphere::DETAILS + 6].fill(1.);
    let shifted = |mut params: [f32; atmosphere::FLOATS]| {
        params[10] += 0.79;
        params
    };
    // An ordinary page with a resident bit but no basin flag never animates.
    upload(&table_tex, bytemuck::cast_slice(&[[0u8, 0, 255, 0]; 4]));
    let (dry_image, dry_z) = visible(wet, 0);
    assert_eq!(dry_image, visible(shifted(wet), 0).0);
    upload(&table_tex, bytemuck::cast_slice(&[[0u8, 0, 255, 255]; 4]));
    let (pond, pond_z) = visible(wet, 0);
    assert_eq!(pond_z, dry_z);
    assert!(changes(&dry_image, &pond) > 100);
    assert!(changes(&pond, &visible(shifted(wet), 0).0) > 100);
    assert_eq!(pond, visible(wet, 0).0);
    for (slot, value) in [(4, 1.), (5, 0.), (atmosphere::DETAILS + 5, 0.)] {
        let mut off = wet;
        off[slot] = value;
        assert_eq!(visible(off, 0), visible(shifted(off), 0));
    }
    // A pool has no point-source anchor. Test both sides of a single
    // visible cell cut by a fog boundary, pixel by pixel.
    let (half, _) = draw(wet, 0, 3, u16::MAX);
    let (later, _) = draw(shifted(wet), 0, 3, u16::MAX);
    let mut lit = 0;
    let row = size[0] as usize * 4;
    for (a, b) in half.chunks_exact(row).zip(later.chunks_exact(row)) {
        assert_eq!(&a[..60 * 4], &b[..60 * 4]);
        lit += changes(&a[60 * 4..], &b[60 * 4..]);
    }
    assert!(lit > 50);
    assert_eq!(draw(wet, 0, 0, 32000), draw(shifted(wet), 0, 0, 32000));
}
