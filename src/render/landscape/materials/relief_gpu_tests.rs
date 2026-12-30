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
    let pipes = pipeline::create(device, &batch, &[], true);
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
    let field = texture(8, 6, 1);
    let data = [
        [128u8, 128, 0, 1],
        [255, 255, 130, 255],
        [128, 255, 0, 128],
        [0; 4],
        [0; 4],
        [0; 4],
    ]
    .map(|pixel| [pixel; 64]);
    write(&field, bytemuck::cast_slice(&data));
    let map = field.create_view(&Default::default());
    let grains = texture(SIZE, 8, super::LEVELS);
    for plane in 0..6 {
        upload_mips(queue, &grains, plane, vec![128; (SIZE * SIZE * 4) as usize]);
    }
    let style = Surface {
        seed: 1742,
        gravel: 18,
        ..Default::default()
    };
    upload_mips(queue, &grains, 6, relief::bake(&style));
    upload_mips(queue, &grains, 7, vec![128; (SIZE * SIZE * 4) as usize]);
    let atlas = grains.create_view(&Default::default());
    let page = texture(1, 1, 1);
    write(&page, &[80, 109, 64, 255]);
    let page_view = page.create_view(&Default::default());
    let seams = texture(32, 1, 1);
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
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    });
    let color = gpu.target(size, format);
    let receiver = gpu.target(size, wgpu::TextureFormat::Rgba8Uint);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let rv = receiver.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let draw_tile = |zoom, budget, azimuth, prior, wear, cliff, deposits: Option<[f32; 3]>| {
        let mut view = camera(size);
        view.camera_pos = [28., 163.];
        view.zoom = zoom;
        batch.write_camera(queue, view);
        let mut values = [0f32; atmosphere::FLOATS];
        values[..4].copy_from_slice(&[1., 1., 0., 0.]);
        values[7] = 8.;
        values[27] = wear;
        values[atmosphere::DETAILS] = 1.;
        values[atmosphere::DETAILS + 2] = wear;
        values[atmosphere::SUN - 2..atmosphere::SUN].copy_from_slice(&[azimuth, 0.55]);
        values[atmosphere::SUN + 2] = 1.;
        values[atmosphere::LOOK + 3] = budget;
        values[atmosphere::TRANSIT + 3] = cliff;
        values[atmosphere::SUN + 3] = 0.9;
        if let Some([global, snow, dust]) = deposits {
            let mut field = crate::render::climate::Field::default();
            field.clock = [0., 1., 0., 1.];
            field.base.soil[1] = global;
            let zone = &mut field.zones[0];
            zone.bounds = [6.5, 4.5, 15., 1.];
            zone.coverage = [1.; 4];
            zone.air.soil = [0., snow, dust, 0.];
            values[4] = global;
            values[atmosphere::GROUND..atmosphere::GEOLOGY]
                .copy_from_slice(bytemuck::cast_slice(std::slice::from_ref(&field)));
            values[atmosphere::GEOLOGY..atmosphere::STRATA].copy_from_slice(&[1., 0., 0., -1.]);
            values[atmosphere::STRATA..].copy_from_slice(&[0., 3., 4., 0.]);
        }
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
    let render_full = |zoom, budget, azimuth, prior, wear, cliff| {
        draw_tile(zoom, budget, azimuth, prior, wear, cliff, None)
    };
    let render =
        |zoom, budget, azimuth, prior, wear| render_full(zoom, budget, azimuth, prior, wear, 0.);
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
    // With all other textures constant a shoulder should keep some
    // gravel, but a single pixel cannot span most of its tonal range.
    // A piecewise constant hash on fine diamonds violates this at 310%.
    let mut pass_field = data;
    pass_field[2].fill([128, 255, 137, 128]);
    write(&field, bytemuck::cast_slice(&pass_field));
    let close = draw(3.1, 0., 1.4, visible);
    let mut low = u8::MAX;
    let mut high = 0;
    let mut jump = 0;
    for y in 20..76 {
        for x in 25..144 {
            let i = (x + y * size[0] as usize) * 4;
            let sample = close[0][i];
            if close[0][i + 3] == 0 || close[0][i + 4 * size[0] as usize + 3] == 0 {
                continue;
            }
            low = low.min(sample);
            high = high.max(sample);
            jump = jump.max(sample.abs_diff(close[0][i + 4 * size[0] as usize]));
        }
    }
    let range = high.saturating_sub(low);
    assert!(
        range > 5 && u16::from(jump) * 3 < u16::from(range) * 2,
        "pass grain steps {jump}, range {range}"
    );
    write(&field, bytemuck::cast_slice(&data));
    let plain = draw(3.1, 0., 1.4, visible);
    assert!(changed(&close[0], &plain[0]) > 140);
    assert!(close[1] == plain[1] && close[2] == plain[2]);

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

    // A ditch or hedge terminates at a missing or perpendicular cell,
    // but connecting either one of its actual neighbours extends that end
    // alone. Exercise both screen diagonals in the production fragment.
    for code in 4u8..=7 {
        let step = if code & 1 == 0 { 1 } else { 8 };
        let centre = 4 * 8 + 6;
        let piece = |left: u8, right: u8| {
            let mut marked = data;
            for (index, accent) in [
                (centre - step, left),
                (centre, code),
                (centre + step, right),
            ] {
                marked[0][index][3] |= accent << 3;
            }
            write(&field, bytemuck::cast_slice(&marked));
            render(2.5, 1., 1.4, visible, 1.)
        };
        let single = piece(0, 0);
        assert!(single == piece(code ^ 1, code ^ 1), "wrong axis {code}");
        assert!(single == piece(code ^ 2, code ^ 2), "wrong line {code}");
        let through = piece(code, code);
        assert!(through == selected(code, 1., visible));
        assert!(single[1] == through[1] && single[2] == through[2]);
        let a = changed(&single[0], &piece(code, 0)[0]);
        let b = changed(&single[0], &piece(0, code)[0]);
        assert!(a > 20 && b > 20, "flat end {code}, changed {a} / {b}");
        assert_eq!(changed(&single[0], &through[0]), a + b);
        assert!(changed(&single[0], &blank[0]) > 100, "lost centre {code}");
    }

    // Change only the cellular crack mask. On level packed ground the
    // final colour and depth must stay identical. A cliff must respond.
    write(&page, &[95, 81, 67, 255]);
    let surface = |kind: u8, joint: u8| {
        let mut flat = data;
        flat[0].fill([128, 128, 188, kind]);
        flat[1].fill([255, 255, 0, 255]);
        write(&field, bytemuck::cast_slice(&flat));
        write(
            &seams,
            bytemuck::cast_slice(&[[127u8, 127, 127, joint]; 1024]),
        );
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

    // Reverse the sampled cross-slope derivative while leaving the
    // cellular mask and the varying drainage heights identical. Only
    // the tilted, eroded surface should respond, never Z or receivers.
    let runnels = |flip: bool, erosion| {
        let mut bank = data;
        bank[0].fill([128, 208, 0, 1]);
        write(&field, bytemuck::cast_slice(&bank));
        let wind: Vec<[u8; 4]> = (0..1024)
            .map(|n| {
                let up = (n / 32) % 4 < 2;
                let across = if up == flip { 190 } else { 66 };
                let height = if up { 138 } else { 118 };
                [127, across, height, 128]
            })
            .collect();
        write(&seams, bytemuck::cast_slice(&wind));
        render(2.5, 1., 1.4, visible, erosion)
    };
    assert!(runnels(false, 0.) == runnels(true, 0.));
    let incised = runnels(false, 1.);
    let opposite = runnels(true, 1.);
    assert!(changed(&incised[0], &opposite[0]) > 70);
    assert!(incised[1] == opposite[1] && incised[2] == opposite[2]);

    // A ramp cap can select either its own ROCK diamond or the extra
    // pixels of a GROUND neighbour. Both must agree on colour and normal
    // at the same projected coordinate. Plane 5 here is the scarp, not a
    // solar horizon. The original art and physical depth remain distinct.
    let shoulder = |kind: u8, face: u8, art: [u8; 4], flags: u8| {
        let mut ground = data;
        ground[0].fill([130, 165, 158, kind]);
        ground[2].fill([88, 255, flags, 92]);
        ground[5].fill([face, 0, 255, 123]);
        write(&page, &art);
        write(&field, bytemuck::cast_slice(&ground));
        render_full(2.5, 1., 1.4, visible, 0.9, 5.)
    };
    let turf = [80, 109, 64, 255];
    let wall = [48, 39, 32, 255];
    for face in [0, 121, 255] {
        for lane in [0, 160] {
            let a = shoulder(1, face, turf, lane);
            let b = shoulder(2, face, wall, lane);
            assert!(
                a[0] == b[0],
                "colour at material change {face}, pass {lane}"
            );
            assert!(a[1] == b[1], "light receiver at material change {face}");
            assert!(a[2] == b[2], "Z at material change {face}");
        }
    }
    // With the solar horizon disabled, moving the optional scarp
    // to the last available slot must not add a spurious dark band.
    let mut plane = data;
    plane[5].fill([0, 0, 255, 0]);
    write(&field, bytemuck::cast_slice(&plane));
    let no_sun = render_full(2.5, 1., 1.4, visible, 0.9, 5.);
    plane[3] = plane[5];
    plane[5].fill([0; 4]);
    write(&field, bytemuck::cast_slice(&plane));
    let empty_sun = render_full(2.5, 1., 1.4, visible, 0.9, 3.);
    assert!(no_sun == empty_sun, "scarp data leaked into solar sectors");
    // Physical rock with profile 1 is a detached outcrop. Changing
    // the neighbouring cliff's projection cannot overwrite its surface.
    let detached = 2 | (1 << 3);
    let isolated = shoulder(detached, 0, wall, 0);
    assert!(isolated == shoulder(detached, 255, wall, 0));
    assert!(changed(&isolated[0], &shoulder(2, 0, wall, 0)[0]) > 140);
    let edge = shoulder(1, 0, turf, 0);
    let outcrop = shoulder(1, 255, turf, 0);
    assert!(changed(&edge[0], &outcrop[0]) > 140);
    assert!(edge[2] == outcrop[2], "scarp moved the native surface");
    // Render through a different physical tile and an inclined footprint.
    // Both level 0 (6,4) and level 2 (7,5) project to the same world ray.
    let low = shoulder(1, 121, turf, 0);
    let flat = earth.draw_state.fx_flags;
    earth.draw_state.fx_flags =
        (130 << crate::render::draw_state::FX_TERRAIN_ELEVATION_SHIFT) | (4 << 24);
    queue.write_buffer(&vertices, 0, bytemuck::bytes_of(&earth));
    let high = shoulder(2, 121, wall, 0);
    assert!(low[0] == high[0], "colour changed with the cap elevation");
    assert!(low[1] == high[1], "receiver changed with the cap elevation");
    assert!(low[2] == high[2], "native Z changed with the material");
    // Inside the broad material apron but off both faces, keep the
    // physical grade and half-level height of a traversable slope.
    let approach = shoulder(1, 0, turf, 0);
    let mut outside = data;
    outside[0].fill([130, 165, 158, 1]);
    outside[2].fill([88, 255, 0, 92]);
    write(&field, bytemuck::cast_slice(&outside));
    let native = render(2.5, 1., 1.4, visible, 0.9);
    assert!(
        approach[1] == native[1],
        "cliff apron changed ramp lighting"
    );
    assert!(
        approach[1] != edge[1],
        "test slope must differ from flat land"
    );
    earth.draw_state.fx_flags = flat;
    queue.write_buffer(&vertices, 0, bytemuck::bytes_of(&earth));

    // The last unpaved part of the road must blend into terrain in both
    // passes. A continuous street still has its painted road surface.
    let strip = |kind: u8, end: u8| {
        let mut ground = data;
        ground[0].fill([128, 128, 0, kind]);
        ground[1].fill([255, 128, 130, 255]);
        ground[2].fill([128, 255, end, 128]);
        write(&page, &wall);
        write(&field, bytemuck::cast_slice(&ground));
        render(2.5, 1., 1.4, visible, 0.9)
    };
    let grass = strip(1, 0);
    let road = strip(3, 0);
    let bare = strip(3, 48); // one quarter of a free-end texel
    assert!(bare[0] == grass[0], "free road end did not meet the ground");
    assert!(
        bare[1] == grass[1],
        "hard lighting persisted beyond the asphalt"
    );
    assert!(changed(&road[0], &bare[0]) > 140);
    assert!(grass[2] == road[2] && bare[2] == grass[2]);

    // The last road texel bleeds into the adjacent paving tile through
    // linear sampling. Neither the colour nor the receiver may restart
    // at full strength on the plaza side of that boundary.
    let plaza = strip(6, 0);
    let border = strip(6, 48);
    assert!(changed(&plaza[0], &grass[0]) > 140);
    assert!(border[0] == bare[0], "plaza reset the free-end blend");
    assert!(border[1] == bare[1], "plaza reset the receiver blend");
    assert!(plaza[2] == border[2] && border[2] == grass[2]);

    // Full geology used to paint a dry meadow over a snowy or dusty
    // district. Test the production colour and depth with no visible flakes.
    let mut plain = data;
    plain[3].fill([128, 128, 128, 0]);
    plain[4].fill([0, 0, 128, 0]);
    write(&field, bytemuck::cast_slice(&plain));
    let district = |soil| draw_tile(2.5, 0., 1.4, visible, 0., 0., Some(soil));
    let dry = district([0., 0., 0.]);
    let snow = district([0., 1., 0.]);
    let sand = district([0., 0., 1.]);
    let clearing = district([1., 0., 0.]);
    assert!(changed(&dry[0], &snow[0]) > 140, "missing local snowpack");
    assert!(changed(&dry[0], &sand[0]) > 140, "missing local deposits");
    assert!(
        clearing[0] == dry[0],
        "global snow leaked into a clear district"
    );
    assert!(dry[2] == snow[2] && dry[2] == sand[2] && dry[2] == clearing[2]);
}
