//! Run the production canopy and sprite draws against the same attachment.
//! Only the actor's test colour and the single habitable cell are synthetic.
use super::*;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, sprite};
use wgpu::util::DeviceExt;

#[test]
#[ignore = "needs a GPU for native Z and colour readback"]
fn crowns_occlude_the_rear_sprite_but_fallen_wood_and_shadows_do_not() {
    let gpu = Gpu::new();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let size = [192, 240];
    let batch = BatchRenderer::new_with_device(device, queue, format);
    batch.write_camera(queue, camera(size));
    let p = pipeline::create(device, &batch, &[], false);
    let canopies = occlusion::Canopies::new(device, &batch);
    let (book, _) = canopy::texture(
        device,
        queue,
        &Surface {
            forest: 100,
            // Include the extra orthographic plane. Until constant 35 is
            // enabled below, all views still use the moving solar cast.
            keep_ground: true,
            sun_shadows: 0,
            ..Default::default()
        },
    );
    let placeholder = gpu.target([1, 1], format).create_view(&Default::default());
    let field = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("One woodland cell"),
        size: wgpu::Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 5,
        },
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        view_formats: &[],
    });
    let map = field.create_view(&Default::default());
    let write = |z, pixel: [u8; 4]| {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x: 6, y: 4, z },
                ..field.as_image_copy()
            },
            &pixel,
            Default::default(),
            wgpu::Extent3d::default(),
        )
    };
    write(3, [255, 4, 0, 0]);
    let mut constants = [0f32; atmosphere::FLOATS];
    constants[0] = 1.;
    constants[12] = 1.;
    constants[atmosphere::COVER_CLOCK..atmosphere::DETAILS]
        .copy_from_slice(&[0., 1000., 32768., 0.]);
    let buffer = |bytes: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage,
        })
    };
    let u = buffer(
        bytemuck::cast_slice(&constants),
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );
    let bindings = pipeline::bind(
        device,
        &p.ground.get_bind_group_layout(2),
        [
            &placeholder,
            &map,
            &map,
            &placeholder,
            &placeholder,
            &placeholder,
            &placeholder,
            &placeholder,
            &book,
            &placeholder,
            &placeholder,
        ],
        &u,
    );
    let tile = batch.create_zdepth_bind_group_on_device(device, &placeholder, &placeholder);
    // With seed 0, cell (6,4) chooses a deciduous tree. Its diamond
    // centre is (60,180) and its jittered foot is close to that centre.
    let mut root = sprite([30., 165.], [60., 30.], 0.);
    root.draw_state.fx_flags = 128 << crate::render::draw_state::FX_TERRAIN_ELEVATION_SHIFT;
    let verts = buffer(bytemuck::bytes_of(&root), wgpu::BufferUsages::VERTEX);
    let actor = batch.create_texture_on_device(device, queue, &[255, 0, 255, 255], 1, 1, None);
    let color = gpu.target(size, format);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let background = std::cell::Cell::new(wgpu::Color::BLACK);
    let transfer = std::cell::Cell::new(false);
    let draw = |adjust: Option<f32>, state, z, src: &wgpu::BindGroup, side: Option<(bool, u32)>| {
        write(4, state);
        let mut encoder = device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            z,
            wgpu::LoadOp::Clear(background.get()),
        );
        let mut body = sprite([0., 0.], size.map(|v| v as f32), adjust.unwrap_or(0.));
        if let Some((_, gradient)) = side {
            body.z_gradient = gradient;
            body.zshape_origin = [0., size[1] as f32];
            body.uv_size[1] = size[1] as f32 / 256.;
        }
        let body = buffer(bytemuck::bytes_of(&body), wgpu::BufferUsages::VERTEX);
        {
            let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                &mut encoder,
                &cv,
                &dv,
            );
            pass.set_bind_group(0, batch.camera_bind_group(), &[]);
            pass.set_bind_group(1, &tile, &[]);
            pass.set_bind_group(2, &bindings, &[]);
            pass.set_vertex_buffer(0, verts.slice(..));
            p.vegetation(&mut pass, 1, transfer.get());
        }
        let leaves = canopies.paint(
            device,
            &mut encoder,
            [&cv, &dv],
            [0, 0, size[0], size[1]],
            |pass| {
                pass.set_pipeline(&p.foliage);
                pass.set_bind_group(0, batch.camera_bind_group(), &[]);
                pass.set_bind_group(1, &tile, &[]);
                pass.set_bind_group(2, &bindings, &[]);
                pass.set_vertex_buffer(0, verts.slice(..));
                pass.draw(0..6, 0..1);
            },
        );
        if adjust.is_some() {
            let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                &mut encoder,
                &cv,
                &dv,
            );
            leaves.draw(
                &mut pass,
                false,
                side.is_some_and(|(write, _)| write),
                [
                    batch.camera_bind_group(),
                    src,
                    batch.default_zshape_bind_group(),
                ],
                &body,
                0..1,
            );
        }
        let reads = [
            gpu.read(&mut encoder, &color),
            gpu.read(&mut encoder, &depth),
        ];
        let data = gpu.finish(encoder, &reads, size);
        let pixels = data[0]
            .chunks_exact(4)
            .map(|c| <[u8; 4]>::try_from(c).unwrap())
            .collect::<Vec<_>>();
        let z = data[1]
            .chunks_exact(4)
            .map(|c| (f32::from_le_bytes(c.try_into().unwrap()) * 65535.).round() as u16)
            .collect::<Vec<_>>();
        (pixels, z)
    };
    let wall = |adjust, state, z| draw(adjust, state, z, &actor.bind_group, None);
    let render = |adjust, state| wall(adjust, state, 65535);
    let empty = [0, 0, 0, 255];
    let upright = [0; 4];
    let down = [255, 128, 16, 40];
    let (actor_only, clear_depth) = render(Some(300.), empty);
    assert!(actor_only[0][0] > 200 && actor_only[0][2] > 200);
    assert!(clear_depth.iter().all(|&z| z == 65535));
    let (front, tree_z) = render(Some(-300.), upright);
    let (back, back_z) = render(Some(300.), upright);
    assert_eq!(tree_z, back_z);
    assert_eq!(front, actor_only);
    let (tree, _) = render(None, upright);
    let mut rows = std::collections::BTreeSet::new();
    let mut summer = 0;
    for (i, &z) in tree_z.iter().enumerate() {
        if z != 65535 {
            rows.insert(z);
            assert!((145..=235).contains(&(32768 - z)));
            assert_eq!(back[i], tree[i], "wood or leaf leaked a rear sprite");
            summer += 1;
        } else {
            assert_eq!(back[i], actor_only[i], "gap or ground covered a sprite");
        }
    }
    assert!(summer > 700 && rows.len() > 1, "{summer} solid, {rows:?}");
    // A foreground wall rejects both the tree and the rear body.
    assert_eq!(wall(Some(300.), upright, 32400), wall(None, empty, 32400));
    // Even the darkest colours must never bleed through a solid crown.
    let dark = batch.create_texture_on_device(device, queue, &[0, 0, 0, 255], 1, 1, None);
    let (silhouette, _) = draw(Some(300.), upright, 65535, &dark.bind_group, None);
    for (i, &z) in tree_z.iter().enumerate() {
        if z != 65535 {
            assert_eq!(silhouette[i], tree[i]);
        }
    }
    // Give two parts of ONE picture different feet. An uncorrected
    // vertical walk puts both halves in front, seeded from the bottom
    // of the right half. The opaque strip in the next atlas slot must
    // not extend the left edge to the bottom of the page.
    let w = size[0] as usize;
    let mut columns = (0..tree_z.len())
        .filter(|&i| tree_z[i] != 65535 && i / w < 145)
        .map(|i| i % w)
        .collect::<Vec<_>>();
    columns.sort_unstable();
    let split = columns[columns.len() / 2];
    let mask = (0..256 * w)
        .map(|i| u8::from(i % w >= split || i / w < 145 || i / w >= 240))
        .collect::<Vec<_>>();
    let rgba = mask
        .iter()
        .flat_map(|m| [255, 0, 255, *m * 255])
        .collect::<Vec<_>>();
    let side = batch.create_texture_on_device(device, queue, &rgba, size[0], 256, Some(&mask));
    for write in [false, true] {
        let part = |state, gradient| {
            draw(
                Some(0.),
                state,
                65535,
                &side.bind_group,
                Some((write, gradient)),
            )
        };
        let (with_tree, stored) = part(upright, 2);
        let (alone, native) = part(empty, 2);
        // As a turret in a composite, even the short side must follow
        // the common hull depth. A rear turret is still occluded.
        let shared = crate::render::native_z::pack_unit_z_gradient(false, true);
        let (turret, _) = part(upright, shared);
        let (rear, _) = draw(
            Some(300.),
            upright,
            65535,
            &side.bind_group,
            Some((write, shared)),
        );
        let mut samples = [0; 2];
        for (i, &z) in tree_z.iter().enumerate() {
            if i / w >= 145 || z == 65535 {
                continue;
            }
            assert_eq!(alone[i], actor_only[i]);
            assert_eq!(
                turret[i], alone[i],
                "a foreground turret lost a pixel at {i}"
            );
            assert_eq!(rear[i], tree[i], "a rear turret was visible at {i}");
            if i % w < split {
                assert_eq!(with_tree[i], tree[i], "receding side at {i}");
                assert_eq!(stored[i], z, "hidden column must not overwrite the tree");
                samples[0] += 1;
            } else {
                assert_eq!(with_tree[i], alone[i], "foreground side at {i}");
                assert_eq!(stored[i], if write { native[i] } else { z });
                samples[1] += 1;
            }
        }
        assert!(samples.iter().all(|n| *n > 50), "{samples:?}");
    }
    // Move the Z seed far outside the frame. The local mask still has
    // single-row precision at a fractional zoom and camera position.
    let mut offset = camera(size);
    offset.zoom = 1.35;
    offset.camera_pos = [4.25, 50.75];
    offset.native_z_pan = 4096.;
    batch.write_camera(queue, offset);
    let (solo, _) = render(Some(300.), empty);
    assert_eq!(render(Some(-300.), upright).0, solo);
    let (moved, _) = render(Some(300.), upright);
    assert!(moved.iter().zip(&solo).filter(|(a, b)| a != b).count() > summer);
    batch.write_camera(queue, camera(size));
    let (timber, timber_z) = render(None, down);
    assert!(timber.iter().any(|p| p[0] > 32));
    assert_eq!(timber_z, clear_depth);
    assert_eq!(render(Some(300.), down).0, actor_only);
    // Leaf drop must also expose the space between limbs in depth.
    constants[23] = 1.;
    queue.write_buffer(&u, 0, bytemuck::cast_slice(&constants));
    let (bare, bare_z) = render(Some(300.), upright);
    let winter = bare.iter().zip(&actor_only).filter(|(a, b)| a != b).count();
    assert!(bare_z.iter().any(|z| *z != 65535));
    assert!(winter > 30 && winter < summer);
    eprintln!(
        "Tree depth: {summer} solid summer pixels, {winter} bare, {} rows, 0 after falling",
        rows.len()
    );

    // Test the second atlas page with random growth disabled. Each family
    // masks only pixels it owns, and leaves no depth after a fall or build.
    constants[12] = 0.;
    constants[23] = 0.;
    queue.write_buffer(&u, 0, bytemuck::cast_slice(&constants));
    for stamp in 64u8..128 {
        write(3, [100, stamp, 128, 128]);
        let (p, z) = render(None, upright);
        let (behind, _) = render(Some(300.), upright);
        assert_eq!(render(Some(-300.), upright).0, actor_only);
        let mut hits = 0;
        for (i, &d) in z.iter().enumerate() {
            if d != 65535 {
                hits += 1;
                assert_eq!(behind[i], p[i], "rear body through {stamp}");
            } else {
                assert_eq!(behind[i], actor_only[i], "gap in {stamp}");
            }
        }
        assert!(hits > 140, "stamp {stamp}, {hits} hits");
        assert_eq!(render(None, down).1, clear_depth);
        assert_eq!(render(Some(300.), empty).0, actor_only);
    }

    // Tall redwood, 150%. The root is at row 180. Against a receiver
    // 30 rows in front of it, only the far end of the cast should pass.
    // A root-constant Z cuts the entire patch off at row 198.
    write(3, [150, 101, 128, 128]);
    constants[atmosphere::SUN..atmosphere::SUN + 4].copy_from_slice(&[0.55, 0.80, 1., 1.]);
    queue.write_buffer(&u, 0, bytemuck::cast_slice(&constants));
    background.set(wgpu::Color::WHITE);
    let receiver = 32768 - 210;
    let (cast, floor) = wall(None, upright, receiver);
    let (cliff, _) = wall(None, upright, 32768 - 275);
    let rows = |n: usize| size[0] as usize * n;
    let shaded = cast[rows(212)..]
        .iter()
        .filter(|color| color[0] < 220)
        .count();
    assert!(shaded > 100, "long shadow only covers {shaded} pixels");
    assert!(floor[rows(212)..].iter().all(|&z| z == receiver));
    assert!(cast[rows(195)..rows(206)].iter().all(|p| p[0] == 255));
    assert!(cliff[rows(212)..].iter().all(|p| p[0] == 255));
    // In tile-art mode the first contact still has zero tilt. The fixed
    // footprint must stay put, including when the auxiliary quad is active.
    constants[35] = 1.;
    queue.write_buffer(&u, 0, bytemuck::cast_slice(&constants));
    write(3, [100, 64, 128, 128]);
    let (standing, _) = render(None, upright);
    let pixels = |img: &[[u8; 4]], start: usize, end: usize| {
        img.chunks_exact(w)
            .skip(start)
            .take(end - start)
            .map(|line| line[103..].iter().filter(|p| p[0] < 215).count())
            .sum::<usize>()
    };
    let patch = pixels(&standing, 136, 186);
    assert!(patch > 90, "missing right-side print: {patch}");
    assert_eq!(pixels(&standing, 204, 238), 0);
    transfer.set(true);
    for state in [upright, [255, 128, 0, 0], [128, 255, 0, 0]] {
        let image = render(None, state).0;
        assert_eq!(
            standing.iter().zip(&image).filter(|(a, b)| a != b).count(),
            0
        );
    }
    // A falling trunk keeps the same light, then leaves no standing Z.
    let falling = render(None, [255, 128, 17, 0]).0;
    assert!(pixels(&falling, 136, 192) > patch / 2);
    assert_eq!(pixels(&falling, 210, 238), 0);
    assert_eq!(render(None, down).1, clear_depth);
    assert!(render(None, empty).0.iter().all(|v| v[0] == 255));
    eprintln!("Park: all 64 forms, {shaded} far shadow pixels, {patch} tile-art pixels");
}
