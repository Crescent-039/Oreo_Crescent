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
    let p = pipeline::create(device, &batch);
    let canopies = occlusion::Canopies::new(device, &batch);
    let book = canopy::texture(device, queue, true);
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
    constants[atmosphere::COVER_CLOCK..].copy_from_slice(&[0., 1000., 32768., 0.]);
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
    let draw = |adjust: Option<f32>, state, initial_depth, sprite_group: &wgpu::BindGroup| {
        write(4, state);
        let mut encoder = device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            initial_depth,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        let body = sprite([0., 0.], size.map(|v| v as f32), adjust.unwrap_or(0.));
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
            p.vegetation(&mut pass, 1);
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
                [
                    batch.camera_bind_group(),
                    sprite_group,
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
    let wall = |adjust, state, z| draw(adjust, state, z, &actor.bind_group);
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
    let mut hard = 0;
    let mut soft = 0;
    for (i, &z) in tree_z.iter().enumerate() {
        if z != 65535 {
            rows.insert(z);
            assert!((145..=229).contains(&(32768 - z)));
            assert_eq!(back[i], tree[i], "opaque wood");
            hard += 1;
        } else if back[i] != actor_only[i] {
            // Even through opaque summer foliage, the actor contributes.
            assert_ne!(back[i], tree[i], "leaves");
            assert!(back[i][2] > 100);
            soft += 1;
        }
    }
    let summer = hard + soft;
    assert!(
        soft > 700 && hard > 5 && rows.len() > 1,
        "{hard} solid, {soft} soft, {rows:?}"
    );
    // A foreground wall rejects both the tree and the rear body.
    assert_eq!(wall(Some(300.), upright, 32400), wall(None, empty, 32400));
    // A dark uniform should remain discernible, but only behind leaves.
    let dark = batch.create_texture_on_device(device, queue, &[0, 0, 0, 255], 1, 1, None);
    let (silhouette, _) = draw(Some(300.), upright, 65535, &dark.bind_group);
    let mut dark_edges = 0;
    for (i, &z) in tree_z.iter().enumerate() {
        if z != 65535 {
            assert_eq!(silhouette[i], tree[i]);
        } else if tree[i][1] > 64 && back[i] != actor_only[i] {
            // Linear blend with a dark texel should lower green in sRGB
            // by more than one quarter even below a dense summer crown.
            assert!(u32::from(silhouette[i][1]) * 4 < u32::from(tree[i][1]) * 3);
            dark_edges += 1;
        }
    }
    assert!(dark_edges > 100);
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
        "Tree depth: {summer} summer pixels ({hard} solid, {soft} soft), {winter} bare, {} rows, 0 after falling",
        rows.len()
    );
}
