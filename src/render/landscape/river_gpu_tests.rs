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
    // A short lip facing +y, a recessed +x ledge and a two-cell tail.
    // Pan to test each independently with the same pipeline.
    let ledges = [
        [6.5, 4.5, 1.5, 0., 2., 3.5, 3.72, 5., 0.],
        [20.5, 22.5, 1.5, 1., 2., 3.5, 3.72, 5., 2.51],
        [23.5, 4.5, 1.5, 0., 2., 3.5, 3.72, 2., 0.],
    ];
    let pipes = pipeline::create(device, &batch, &ledges, false);
    let buffer = |bytes: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage,
        })
    };
    let uniform = wgpu::BufferUsages::UNIFORM;
    let writable = uniform | wgpu::BufferUsages::COPY_DST;
    let camera_data = buffer(bytemuck::bytes_of(&camera(size)), writable);
    let source = buffer(bytemuck::cast_slice(&[0u32, 0, 1, 1000]), writable);
    let pan = |camera_pos, origin: [f32; 2]| {
        let mut view = camera(size);
        view.camera_pos = camera_pos;
        queue.write_buffer(&camera_data, 0, bytemuck::bytes_of(&view));
        queue.write_buffer(&source, 0, bytemuck::bytes_of(&origin));
    };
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
    const SIDE: usize = 32;
    let field = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Raised river bed"),
        size: wgpu::Extent3d {
            width: SIDE as u32,
            height: SIDE as u32,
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
    .map(|pixel| [pixel; SIDE * SIDE]);
    // The physical centre (6.5,4.5) alone has a current. Its projected
    // bed at (5.5,3.5) is still, two levels above the default water.
    layers[3][4 * SIDE + 6] = [0, 0, 246, 128];
    // Protected terrain and road on either side of the recessed apron.
    layers[0][20 * SIDE + 19][3] = 0;
    layers[0][24 * SIDE + 19][3] = 3;
    // A second water level immediately beyond the two-cell run.
    layers[0][6 * SIDE + 23][0] = 131;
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
    let draw_pass = |mut u: [f32; atmosphere::FLOATS], count: u32, fog: u8, z: u16, falls: bool| {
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
        } else if fog == 4 {
            // Hide only the landing line. The high part is still visible.
            let stride = size[0] as usize * 4;
            a[120 * stride..180 * stride].fill(66);
        } else if fog == 5 {
            a.fill(66);
        } else if fog == 6 {
            // Only the border through which the landing line left the view.
            let stride = size[0] as usize * 4;
            for row in a.chunks_exact_mut(stride) {
                row[stride - 4..].fill(66);
            }
            a[239 * stride..].fill(66);
        } else if fog == 7 {
            a[224 * size[0] as usize * 4..].fill(66);
        } else if fog == 8 {
            // Only the true outer landing texel in each camera.
            for x in [90, 38] {
                a[((165 * size[0] + x) * 4) as usize] = 66;
            }
        } else if fog == 9 {
            // Interior only, including the old interpolated anchors
            // (76,158) and (51,158). Both outer landings remain visible.
            for row in a.chunks_exact_mut(size[0] as usize * 4).take(161).skip(142) {
                row[44 * 4..84 * 4].fill(66);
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
            if falls {
                pipes.waterfalls(&mut pass);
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
    let draw = |u, count, fog, z| draw_pass(u, count, fog, z, false);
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
    // The upper half cannot bilinearly reach the only moving cell if
    // ShoreDetail=0 mistakenly reads projected coordinates on plane 3.
    let mid = 150 * size[0] as usize * 4;
    let mut against = old;
    against[24] = -1.;
    let forward = visible(old, 0).0;
    let backward = visible(against, 0).0;
    assert!(changes(&forward[above..mid], &backward[above..mid]) > 16);

    // Isolate the expanding surface ring from airborne spray. The receiver
    // is still wet and in sight, but separated from the blast by a levee.
    let open = layers[0];
    let mut remote = old;
    remote[64..67].copy_from_slice(&[4.75, 4.5, 0.29]);
    assert!(changes(&visible(remote, 1).0[mid..], &forward[mid..]) > 24);
    for row in layers[0].chunks_exact_mut(SIDE) {
        row[5][3] = 1;
    }
    upload(&field, bytemuck::cast_slice(&layers));
    assert_eq!(visible(remote, 1).0[mid..], visible(remote, 0).0[mid..]);
    // An exact diagonal can flow around one exposed corner, not through
    // two closed corners. Test both with the same two endpoints.
    layers[0] = open;
    layers[0][3 * SIDE + 6][3] = 1;
    upload(&field, bytemuck::cast_slice(&layers));
    remote[64..67].copy_from_slice(&[5.5, 3.5, 0.18]);
    let center = mid + 50 * 4..mid + 70 * 4;
    let a = visible(remote, 1).0;
    let b = visible(remote, 0).0;
    assert!(changes(&a[center.clone()], &b[center]) > 8);
    layers[0][4 * SIDE + 5][3] = 1;
    upload(&field, bytemuck::cast_slice(&layers));
    assert_eq!(visible(remote, 1).0[mid..], visible(remote, 0).0[mid..]);
    layers[0] = open;
    upload(&field, bytemuck::cast_slice(&layers));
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

    // No explosions are active here. The spring and spray rise above
    // the water TMP and the aerated train extends below it, without ever
    // changing native depth. Test the impact and fragment sight gates
    // independently, including the bounded outside-A lookup.
    let falls = |u, fog, z| draw_pass(u, 0, fog, z, true);
    let mut flowing = values;
    flowing[atmosphere::LOOK + 1] = 1.;
    flowing[atmosphere::LOOK + 3] = 1.;
    flowing[atmosphere::SUN + 2] = 1.;
    let (base, floor) = visible(flowing, 0);
    let (sheet, sheet_z) = falls(flowing, 0, u16::MAX);
    let below = 165 * size[0] as usize * 4;
    assert_eq!(sheet_z, floor);
    assert!(changes(&base[..above], &sheet[..above]) > 260);
    assert!(changes(&base[below..], &sheet[below..]) > 90);
    assert_eq!(sheet, falls(flowing, 0, u16::MAX).0, "paused waterfall");
    let mut later = flowing;
    later[10] += 0.43;
    assert!(changes(&sheet[..above], &falls(later, 0, u16::MAX).0[..above]) > 190);
    let mut winter = flowing;
    winter[23] = 1.;
    winter[4] = 0.95;
    assert!(changes(&sheet[..above], &falls(winter, 0, u16::MAX).0[..above]) > 120);
    assert_eq!(falls(flowing, 0, 32000), draw(flowing, 0, 0, 32000));
    assert_eq!(falls(flowing, 4, u16::MAX), draw(flowing, 0, 4, u16::MAX));
    assert_eq!(
        falls(flowing, 2, u16::MAX).0[..above],
        draw(flowing, 0, 2, u16::MAX).0[..above]
    );
    let mut distant = flowing;
    distant[atmosphere::LOOK + 3] = 0.;
    let wide_view = falls(distant, 0, u16::MAX).0;
    assert!(changes(&base[..above], &wide_view[..above]) > 240);

    // The pool spans y=135..165. Move just the right half below the
    // viewport. Its fixed upper lip must remain visible at y=180.
    let hidden = |fog| {
        assert_eq!(
            falls(flowing, fog, u16::MAX),
            draw(flowing, 0, fog, u16::MAX)
        )
    };
    pan([0., -90.], [0., -90.]);
    let row = 4 * (180 * size[0] as usize + 108);
    let lip = row..row + 16 * 4;
    let partial = falls(distant, 0, u16::MAX).0;
    let background = visible(distant, 0).0;
    assert!(changes(&partial[lip.clone()], &background[lip]) > 8);
    hidden(7);
    // The entire landing line now lies beyond one edge. No fallback
    // for a fogged edge, a fully fogged map, or a moving blast.
    let mut blast = flowing;
    blast[66] = 0.18;
    for offset in [[0., -108.], [-100., 0.]] {
        pan(offset, offset);
        let clipped = falls(distant, 0, u16::MAX);
        let ground = visible(distant, 0);
        assert_eq!(clipped.1, ground.1);
        assert!(changes(&clipped.0, &ground.0) > 60);
        hidden(6);
        hidden(5);
        assert_eq!(visible(blast, 1), visible(blast, 0));
    }
    // A real fog texel wins even off-screen. Conversely an incomplete
    // A plane is never evidence of visibility, inside or at the edge.
    pan([0., -108.], [0., 0.]);
    hidden(4);
    pan([0., 0.], [0., -120.]);
    hidden(0);
    pan([0., -108.], [0., -145.]);
    hidden(0);
    pan([0., 0.], [0., 0.]);
    assert_eq!(falls(distant, 0, u16::MAX).0, wide_view);

    // The measured run occupies x=5..7. The widening train can reach
    // x=9 while it is connected. Sample only that wing below the spray.
    // At level 2 the line x=9 projects to pixel_x + 2*pixel_y = 510.
    let wing_pixels = |image: &[u8], mirrored: bool| {
        let mut pixels = Vec::new();
        for y in 220..240 {
            let x = 510 - 2 * y;
            let start = (y * size[0] as usize + if mirrored { 128 - x - 8 } else { x }) * 4;
            pixels.extend_from_slice(&image[start..start + 8 * 4]);
        }
        pixels
    };
    let check_wing = |open: &[u8], bed: &[u8], mirrored| {
        let sample = |frame: &[u8]| wing_pixels(frame, mirrored);
        assert!(changes(&sample(open), &sample(bed)) > 4);
        assert_eq!(sample(&falls(distant, 8, u16::MAX).0), sample(bed));
        assert_eq!(sample(&falls(distant, 9, u16::MAX).0), sample(open));
    };
    check_wing(&wide_view, &visible(distant, 0).0, false);
    let offset = [-128., 480.];
    pan(offset, offset);
    let recessed = falls(distant, 0, u16::MAX);
    let bed = visible(distant, 0);
    check_wing(&recessed.0, &bed.0, true);
    assert_eq!(recessed.1, bed.1);
    // Between the recessed toe and the pool, d=-1.48..-1.22.
    // Only the apron reaches these pixels. Their anchors lie in the
    // interior mask, while the fragments themselves remain in sight.
    let patch = |frame: &[u8], x: usize, y: usize| {
        frame
            .chunks_exact(size[0] as usize * 4)
            .skip(y)
            .take(5)
            .flat_map(|row| row[x * 4..(x + 8) * 4].iter().copied())
            .collect::<Vec<_>>()
    };
    let apron = |image: &[u8]| patch(image, 20, 129);
    assert!(changes(&apron(&recessed.0), &apron(&bed.0)) > 24);
    assert_eq!(apron(&falls(distant, 9, u16::MAX).0), apron(&bed.0));

    // Centre at (96,150). Both landing texels remain in sight, yet
    // neither adjacent lane (|q| > 1.5) can receive ground-level foam.
    let offset = [-156., 480.];
    pan(offset, offset);
    let apron_view = falls(distant, 0, u16::MAX).0;
    let floor = visible(distant, 0).0;
    for (x, y) in [(1, 152), (103, 103)] {
        assert_eq!(patch(&apron_view, x, y), patch(&floor, x, y));
    }
    // Last cell centre d=1. A higher river starts at d=1.5.
    let offset = [510., 255.];
    pan(offset, offset);
    let short = falls(distant, 0, u16::MAX).0;
    let floor = visible(distant, 0).0;
    assert!(changes(&patch(&short, 28, 163), &patch(&floor, 28, 163)) > 24);
    assert_eq!(patch(&short, 8, 173), patch(&floor, 8, 173));
    pan([0., 0.], [0., 0.]);
    let wing = |image: &[u8]| wing_pixels(image, false);
    for row in layers[0].chunks_exact_mut(SIDE) {
        row[8][3] = 1;
    }
    upload(&field, bytemuck::cast_slice(&layers));
    let isolated = falls(distant, 0, u16::MAX).0;
    let calm = visible(distant, 0).0;
    assert_eq!(wing(&isolated), wing(&calm));
    assert!(changes(&isolated[below..], &calm[below..]) > 90);

    // Reuse the raised dry tile and verify the moving reflections share
    // the same physical footprint as the baked bowl.
    layers[0].fill([130, 0, 80, 1]);
    layers[1].fill([245, 110, 112, 150]);
    layers[2].fill([128, 245, 150, 128]);
    upload(&field, bytemuck::cast_slice(&layers));
    // The far end of the train overlaps a dry bank. No white water is
    // admitted there even when an authored ledge extends past a spit.
    let dry_tail = falls(distant, 0, u16::MAX).0;
    let underlying = visible(distant, 0).0;
    let stride = size[0] as usize * 4;
    for y in 185..222 {
        let row = y * stride;
        assert_eq!(dry_tail[row..row + 58 * 4], underlying[row..row + 58 * 4]);
    }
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

    // Draw each live pass by itself over a transparent target. Constant
    // wind and an opaque mirror make output alpha a direct measure of
    // reflection strength, independent of ice colour or background light.
    let shore = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Raised shore with physical horizon"),
        size: wgpu::Extent3d {
            depth_or_array_layers: 6,
            ..field.size()
        },
        format: raw,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        view_formats: &[],
    });
    let shore_view = shore.create_view(&Default::default());
    let flat = gpu.target([1, 1], raw);
    upload(&flat, &[128; 4]);
    let flat_view = flat.create_view(&Default::default());
    let plate = gpu.target([4, 4], raw);
    // Also use R=1 for the single connected mixed-material edge.
    upload(&plate, bytemuck::cast_slice(&[[1u8, 0, 0, 255]; 16]));
    let plate_view = plate.create_view(&Default::default());
    let mirror = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipes.reflect.get_bind_group_layout(3),
        entries: &[wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::TextureView(&plate_view),
        }],
    });
    let shore_group = pipeline::bind(
        device,
        &pipes.water.get_bind_group_layout(2),
        [
            &plate_view,
            &shore_view,
            &map,
            &ink,
            &table,
            &dummy,
            &dummy,
            &flat_view,
            &map,
            &dummy,
            &dummy,
        ],
        &params,
    );
    tile.draw_state.fx_flags |= 1 << crate::render::draw_state::FX_TERRAIN_WATER_EDGES_SHIFT;
    let bank = buffer(bytemuck::bytes_of(&tile), wgpu::BufferUsages::VERTEX);
    upload(&sight, &vec![127; (size[0] * size[1] * 4) as usize]);
    const PHYSICAL: usize = 4 * SIDE + 6;
    const PROJECTED: usize = 3 * SIDE + 5;
    // At y=135 the zero depth texel and z_adjust=-60 select native row 195.
    const BED_Z: u16 = 32768 - 195;
    let sample = |kind: u8, flow: [u8; 4], snow: f32, shade: Option<usize>, z: u16| {
        // The signed shore field selects a shallow pool or the exposed
        // wet film. Keep it spatially constant on the projected planes.
        let edge = if shade.is_some() { 149 } else { 122 };
        let mut data = [
            [130u8, 0, 80, kind],
            [edge, 110, 112, 150],
            [128, edge, 150, 128],
            [0, 0, 128, 128],
            [0; 4],
            [0; 4],
        ]
        .map(|pixel| [pixel; SIDE * SIDE]);
        data[3][PHYSICAL] = flow;
        if let Some(idx) = shade {
            data[5][idx] = [255; 4];
        }
        upload(&shore, bytemuck::cast_slice(&data));
        let mut u = flowing;
        u[4] = snow;
        u[25] = 1.;
        u[atmosphere::DETAILS + 3] = 1.;
        u[atmosphere::DETAILS + 7] = 1.;
        queue.write_buffer(&params, 0, bytemuck::cast_slice(&u));
        let mut encoder = device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            z,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        {
            let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                &mut encoder,
                &cv,
                &dv,
            );
            pass.set_bind_group(0, &camera_group, &[]);
            pass.set_bind_group(1, &atlas, &[]);
            pass.set_bind_group(2, &shore_group, &[]);
            pass.set_vertex_buffer(0, bank.slice(..));
            if shade.is_some() {
                pass.set_pipeline(&pipes.water);
            } else {
                pass.set_pipeline(&pipes.reflect);
                pass.set_bind_group(3, &mirror, &[]);
            }
            pass.draw(0..6, 0..1);
        }
        let reads = [
            gpu.read(&mut encoder, &color),
            gpu.read(&mut encoder, &depth),
        ];
        let result = gpu.finish(encoder, &reads, size);
        let at = mid + 60 * 4;
        let depth = f32::from_le_bytes(result[1][at..at + 4].try_into().unwrap());
        assert_eq!(crate::render::native_z::stored_z(depth), z);
        <[u8; 4]>::try_from(&result[0][at..at + 4]).unwrap()
    };
    let calm = [0, 0, 128, 128];
    let loss = |kind, flow| {
        let summer = sample(kind, flow, 0., None, BED_Z)[3];
        let winter = sample(kind, flow, 1., None, BED_Z)[3];
        assert!(summer > 60, "missing reflection");
        i16::from(summer) - i16::from(winter)
    };
    let still_loss = loss(5, calm);
    assert!(still_loss > 30);
    for flow in [[0, 0, 246, 128], [0, 0, 128, 246], [255, 0, 128, 128]] {
        let active_loss = loss(5, flow);
        assert!(active_loss > 5 && active_loss < still_loss - 9);
    }
    assert_eq!(loss(0, calm), 0, "a quay has no procedural ice");
    let film = |idx, z| sample(4, calm, 0., Some(idx), z);
    let bright = film(PROJECTED, BED_Z);
    let shaded = film(PHYSICAL, BED_Z);
    assert!(bright[3] > 24 && shaded[3] == bright[3]);
    assert!(bright[1] > shaded[1] + 3);
    assert_eq!(film(PHYSICAL, BED_Z - 1), [0; 4]);
    assert_eq!(sample(5, calm, 1., None, BED_Z - 1), [0; 4]);
}
