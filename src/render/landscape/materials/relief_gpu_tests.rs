//! A flat, uniformly lit TMP with no art normals isolates the height atlas.
//! Run the shipping fragment and light receiver on the same native depth.
use super::{SIZE, Surface, relief, upload_mips};
use crate::render::batch::BatchRenderer;
use crate::render::landscape::{atmosphere, pipeline};
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, sprite};
use wgpu::util::DeviceExt;

#[test]
#[ignore = "needs a GPU for close-up material and light receiver readback"]
fn grains_respond_to_zoom_and_lighting_without_moving_native_depth() {
    let gpu = Gpu::new();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let size = [168, 96];
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let batch = BatchRenderer::new_with_device(device, queue, format);
    let pipes = pipeline::create(device, &batch, &[]);
    let texture = |side, layers, levels| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Material fixture"),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: layers,
            },
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            view_formats: &[],
        })
    };
    let write = |tex: &wgpu::Texture, bytes: &[u8]| {
        queue.write_texture(
            tex.as_image_copy(),
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(tex.width() * 4),
                rows_per_image: Some(tex.height()),
            },
            tex.size(),
        );
    };
    let field = texture(8, 3, 1);
    let data =
        [[128u8, 128, 0, 1], [255, 255, 130, 255], [128, 255, 0, 128]].map(|pixel| [pixel; 64]);
    write(&field, bytemuck::cast_slice(&data));
    let map = field.create_view(&Default::default());
    let grains = texture(SIZE, 7, super::LEVELS);
    for plane in 0..6 {
        upload_mips(queue, &grains, plane, vec![128; (SIZE * SIZE * 4) as usize]);
    }
    let style = Surface {
        seed: 1742,
        gravel: 18,
        ..Default::default()
    };
    upload_mips(queue, &grains, 6, relief::bake(&style));
    let atlas = grains.create_view(&Default::default());
    let page = texture(1, 1, 1);
    write(&page, &[80, 109, 64, 255]);
    let page_view = page.create_view(&Default::default());
    let seams = texture(1, 1, 1);
    let seam_view = seams.create_view(&Default::default());
    let dummy = texture(1, 1, 1).create_view(&Default::default());
    let tile = batch.create_zdepth_bind_group_on_device(device, &page_view, &dummy);
    let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&[0f32; atmosphere::FLOATS]),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let materials = pipeline::bind(
        device,
        &pipes.ground.get_bind_group_layout(2),
        [
            &dummy, &map, &atlas, &dummy, &dummy, &dummy, &dummy, &seam_view, &map, &dummy, &dummy,
        ],
        &params,
    );
    let mut earth = sprite([30., 165.], [60., 30.], 0.);
    earth.draw_state.fx_flags = 128 << crate::render::draw_state::FX_TERRAIN_ELEVATION_SHIFT;
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&earth),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let color = gpu.target(size, format);
    let receiver = gpu.target(size, wgpu::TextureFormat::Rgba8Uint);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let rv = receiver.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let render = |zoom, budget, azimuth, prior, wear| {
        let mut view = camera(size);
        view.camera_pos = [28., 163.];
        view.zoom = zoom;
        batch.write_camera(queue, view);
        let mut values = [0f32; atmosphere::FLOATS];
        values[..4].copy_from_slice(&[1., 1., 0., 0.]);
        values[7] = 8.;
        values[27] = wear;
        values[atmosphere::DETAILS] = 1.;
        values[atmosphere::SUN - 2..atmosphere::SUN].copy_from_slice(&[azimuth, 0.55]);
        values[atmosphere::SUN + 2] = 1.;
        values[atmosphere::LOOK + 3] = budget;
        queue.write_buffer(&params, 0, bytemuck::cast_slice(&values));
        let mut encoder = device.create_command_encoder(&Default::default());
        for target in [&cv, &rv] {
            clear(
                &mut encoder,
                target,
                &dv,
                prior,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
        }
        for (target, pipe) in [(&cv, &pipes.ground), (&rv, &pipes.receivers[0])] {
            let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                &mut encoder,
                target,
                &dv,
            );
            pass.set_bind_group(0, batch.camera_bind_group(), &[]);
            pass.set_bind_group(1, &tile, &[]);
            pass.set_bind_group(2, &materials, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_pipeline(pipe);
            pass.draw(0..6, 0..1);
        }
        let reads = [&color, &receiver, &depth].map(|t| gpu.read(&mut encoder, t));
        gpu.finish(encoder, &reads, size)
    };
    let draw = |zoom, budget, azimuth, prior| render(zoom, budget, azimuth, prior, 0.);
    let visible = u16::MAX;
    let changed = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(x, y)| x != y)
            .count()
    };
    let base = draw(2.5, 0., 1.4, visible);
    let near = draw(2.5, 1., 1.4, visible);
    let sunset = draw(2.5, 1., -1.4, visible);
    assert!(
        changed(&base[0], &near[0]) > 140,
        "grains must affect colour"
    );
    assert!(
        changed(&base[1], &near[1]) > 20,
        "expected nonflat receivers"
    );
    assert!(
        changed(&near[0], &sunset[0]) > 140,
        "sun must light the facets"
    );
    assert!(
        near[1] == sunset[1],
        "light direction must not rotate normals"
    );
    assert!(near[2] == base[2], "surface relief must not write native Z");
    assert!(
        near == draw(2.5, 1., 1.4, visible),
        "stationary grains drifted"
    );
    assert!(draw(0.66, 1., 1.4, visible) == draw(0.66, 0., 1.4, visible));
    assert!(draw(2.5, 1., 1.4, 32000) == draw(2.5, 0., 1.4, 32000));
    // Exercise both axes, single and paired centres, plus a hedge and
    // ditch. Line colour must not change the receiver class or native Z.
    let selected = |code: u8, wear, z| {
        let mut marked = data;
        for texel in &mut marked[0] {
            texel[3] |= code << 3;
        }
        write(&field, bytemuck::cast_slice(&marked));
        render(2.5, 1., 1.4, z, wear)
    };
    let blank = selected(0, 1., visible);
    let hidden = selected(0, 1., 32000);
    for code in [4, 6, 10, 13, 16, 19, 20, 23] {
        let painted = selected(code, 1., visible);
        assert!(changed(&blank[0], &painted[0]) > 36, "empty accent {code}");
        assert!(blank[1] == painted[1] && blank[2] == painted[2]);
        assert!(hidden == selected(code, 1., 32000));
        if code >= 10 {
            assert!(near == selected(code, 0., visible));
        }
    }

    // Change only the cellular crack mask. On level packed ground the
    // final colour and depth must stay identical. A cliff must respond.
    write(&page, &[95, 81, 67, 255]);
    let surface = |kind: u8, joint: u8| {
        let mut flat = data;
        flat[0].fill([128, 128, 188, kind]);
        flat[1].fill([255, 255, 0, 255]);
        write(&field, bytemuck::cast_slice(&flat));
        write(&seams, &[127, 127, 127, joint]);
        render(2.5, 1., 1.4, visible, 0.9)
    };
    assert!(
        surface(1, 0) == surface(1, 255),
        "cliff joints leaked onto flat ground"
    );
    assert!(
        changed(&surface(2, 0)[0], &surface(2, 255)[0]) > 70,
        "cliff joint control had no effect"
    );
}
