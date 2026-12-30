//! Repeatable, map-independent detail. Custom albedo can replace any layer
//! without a second shader or a change in sample density.
use crate::assets::{asset_manager::AssetManager, picture_file::decode_dds};
use crate::map::landscape::{Biome, Surface};

mod grains;
mod relief;

#[cfg(all(test, tests_render_a_r))]
mod relief_gpu_tests;

pub(super) const SIZE: u32 = 512;
pub(super) const LEVELS: u32 = 10;
mod geology;

pub(super) fn layers(style: &Surface) -> u32 {
    material_count(style) + 4 * u32::from(style.geology_strength() > 0)
}
const DDS_LIMIT: usize = 24 << 20;
const PIXELS: u64 = 4096 * 4096;

fn hash(mut n: u32) -> u32 {
    n ^= n >> 16;
    n = n.wrapping_mul(0x7feb352d);
    n ^= n >> 15;
    n = n.wrapping_mul(0x846ca68b);
    n ^ (n >> 16)
}

fn rand(x: i32, y: i32, seed: u32) -> f32 {
    let u = (x as u32).wrapping_mul(0x9e3779b9) ^ (y as u32).wrapping_mul(0x91e10da5) ^ seed;
    (hash(u) >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}

/// Tileable noise. All sampling cycles divide a texture side exactly.
pub(super) fn noise(x: u32, y: u32, step: u32, seed: u32) -> f32 {
    let period = SIZE / step;
    let px = (x / step) % period;
    let py = (y / step) % period;
    let smooth = |v: u32| {
        let f = (v % step) as f32 / step as f32;
        f * f * (3.0 - 2.0 * f)
    };
    let tx = smooth(x);
    let ty = smooth(y);
    let row = |iy| {
        let a = rand(px as i32, iy, seed);
        let b = rand(((px + 1) % period) as i32, iy, seed);
        a + (b - a) * tx
    };
    let a = row(py as i32);
    let b = row(((py + 1) % period) as i32);
    a + (b - a) * ty
}

fn palette(b: Biome) -> [[u8; 3]; 4] {
    let [turf, soil, rock] = match b {
        Biome::Meadow => [[111, 130, 58], [144, 118, 78], [122, 118, 101]],
        Biome::Tundra => [[129, 131, 107], [124, 108, 93], [102, 108, 122]],
        Biome::Badlands => [[184, 149, 100], [154, 104, 72], [134, 96, 76]],
        Biome::Volcanic => [[75, 72, 72], [98, 82, 74], [70, 67, 68]],
        Biome::Coast => [[125, 147, 84], [203, 186, 137], [132, 130, 113]],
    };
    [turf, soil, rock, [224, 229, 236]]
}

// Distance to the nearest boundary of a warped, repeating basalt field.
// Only the volcanic stone alpha uses this channel, including custom DDS
// albedo. Computing it once avoids a Voronoi search in every fragment.
fn fissures(x: f32, y: f32, seed: u32) -> f32 {
    let n = 7;
    let x = x * n as f32 / SIZE as f32;
    let y = y * n as f32 / SIZE as f32;
    let mut a = f32::MAX;
    let mut b = f32::MAX;
    for j in y.floor() as i32 - 1..=y.floor() as i32 + 1 {
        for i in x.floor() as i32 - 1..=x.floor() as i32 + 1 {
            let u = i.rem_euclid(n);
            let v = j.rem_euclid(n);
            let dx = i as f32 + 0.5 + 0.37 * rand(u, v, seed) - x;
            let dy = j as f32 + 0.5 + 0.37 * rand(u, v, seed ^ 137) - y;
            let d = dx * dx + dy * dy;
            b = b.min(a.max(d));
            a = a.min(d);
        }
    }
    ((b.sqrt() - a.sqrt()) * 2.45).min(1.0)
}

// A one-texel difference on a four-texel grid lights every fourth
// row alike. Those rows project to long diagonal stripes. An integer
// rotation and stretch gives the flakes a similar size while retaining
// the exact tile period on both axes. Only the rock's RGB uses this.
fn stone_facet(x: u32, y: u32, seed: u32) -> [f32; 2] {
    let u = 2 * x + y;
    let v = SIZE + 2 * y - x % SIZE;
    let chip = noise(u, v, 8, seed);
    [chip, noise(u + 2, v + 1, 8, seed) - chip]
}

fn generated(style: &Surface, layer: usize) -> Vec<u8> {
    let seed = hash(style.seed as u32 ^ (layer as u32 + 15) * 941);
    let base = palette(style.biome)[layer];
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let n = noise(x, y, 64, seed);
            let patch = noise(x, y, 16, seed ^ 182) + n * 0.62;
            let chip = noise(x, y, 4, seed ^ 179);
            let fine = rand(x as i32, y as i32, seed ^ 441);
            let grit = noise(x, y, 2, seed ^ 734);
            let (l, tint) = match layer {
                0 => (
                    patch * 12.0 + chip * 19.0 + grit * 16.0 + fine * 26.0,
                    patch * 9.0,
                ),
                1 => (
                    patch * 13.0 + chip * 13.0 + grit * 16.0 + fine * 17.0,
                    n * 7.0,
                ),
                2 => {
                    let [chip, ledge] = stone_facet(x, y, seed ^ 179);
                    let crack = (0.095 - (patch * 0.6 + chip * 0.7 + grit * 0.12).abs()).max(0.0);
                    (
                        ledge * 40.0 + fine * 20.0 + chip * 19.0 + grit * 17.0 + patch * 14.0
                            - crack * 380.0,
                        n * 5.0,
                    )
                }
                _ => (
                    patch * 7.0 + chip * 4.0 + grit * 4.0 + fine * 6.0,
                    patch * 1.8,
                ),
            };
            for (channel, warm) in [1.0, -0.15, -0.8].into_iter().enumerate() {
                pixels.push(
                    (base[channel] as f32 + l + warm * tint)
                        .round()
                        .clamp(0.0, 255.0) as u8,
                );
            }
            // Independent channels of smooth warp noise in unused alphas.
            let alpha = if style.biome == Biome::Volcanic && layer == 2 {
                let a = patch * 9.1 + chip * 2.65 + fine * 0.55;
                let b = noise(x, y, 16, seed ^ 2203) * 10.2 + grit * 1.35;
                fissures(x as f32 + a, y as f32 + b, seed) * 255.0
            } else {
                (n * 0.60 + patch * 0.19 + chip * 0.06) * 127.0 + 128.0
            };
            pixels.push(alpha as u8);
        }
    }
    grains::enrich(&mut pixels, style, layer, seed);
    pixels
}

fn load(assets: &AssetManager, name: &str) -> anyhow::Result<Vec<u8>> {
    use anyhow::Context;
    let bytes = assets
        .read_mod_file_bounded(name, DDS_LIMIT)?
        .context("missing mod DDS")?;
    let ([w, h], rgba) = decode_dds(&bytes, PIXELS)?;
    anyhow::ensure!(
        (16..=4096).contains(&w) && (16..=4096).contains(&h),
        "DDS dimensions outside 16..4096"
    );
    let img = image::RgbaImage::from_vec(w, h, rgba).context("bad DDS pixels")?;
    Ok(image::imageops::resize(&img, SIZE, SIZE, image::imageops::FilterType::Triangle).into_raw())
}

// Derive a periodic signed gradient from the actual albedo, after optional
// DDS replacement. Two independent materials fit in one RGBA8 plane.
fn derivative(src: &[u8], packed: &mut [u8], channel: usize, gain: f32) {
    let width = SIZE as usize;
    let lum = |x: usize, y: usize| {
        let i = ((y % width) * width + x % width) * 4;
        src[i] as f32 * 0.27 + src[i + 1] as f32 * 0.62 + src[i + 2] as f32 * 0.11
    };
    for y in 0..width {
        for x in 0..width {
            // A Sobel footprint limits false ridges from a single bright
            // fleck. The neighbouring row and column also wrap for DDS.
            let left = x + width - 1;
            let up = y + width - 1;
            let tl = lum(left, up);
            let tr = lum(x + 1, up);
            let bl = lum(left, y + 1);
            let br = lum(x + 1, y + 1);
            let dx = (tr + br - tl - bl) * 0.25 + (lum(x + 1, y) - lum(left, y)) * 0.5;
            let dy = (bl + br - tl - tr) * 0.25 + (lum(x, y + 1) - lum(x, up)) * 0.5;
            let start = (y * width + x) * 4 + channel;
            packed[start] = (128. + dx * gain).round() as u8;
            packed[start + 1] = (128. + dy * gain).round() as u8;
        }
    }
}

fn upload_mips(queue: &wgpu::Queue, tex: &wgpu::Texture, index: u32, mut data: Vec<u8>) {
    for mip in 0..LEVELS {
        let side = SIZE >> mip;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: mip,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: index,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
        if side > 1 {
            minify(&mut data, side as usize);
        }
    }
}

// Tile art still uses the first alpha plane for atmospheric motion.
// No ground, waterfall, water mask or relief pass samples the other layers.
pub(super) fn material_count(style: &Surface) -> u32 {
    if style.keep_ground {
        1
    } else if style.relief > 0 {
        6 + u32::from(relief::enabled(style))
    } else {
        4
    }
}

pub(super) fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    assets: &AssetManager,
    style: &Surface,
) -> wgpu::TextureView {
    let base = material_count(style);
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Landscape · base, earth, stone, snow"),
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: layers(style),
        },
        mip_level_count: LEVELS,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    if base == 1 {
        upload_mips(queue, &tex, 0, generated(style, 0));
        return tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
    }
    let mut packed = Vec::new();
    for (index, custom) in style.layers.ordered().into_iter().enumerate() {
        let mut data = generated(style, index);
        if let Some(name) = custom {
            match load(assets, name) {
                Ok(v) => {
                    for (dst, src) in data.chunks_exact_mut(4).zip(v.chunks_exact(4)) {
                        dst[..3].copy_from_slice(&src[..3]);
                    }
                    log::info!("Landscape DDS layer {index}: {name}");
                }
                Err(e) => {
                    log::warn!("Landscape layer {index} {name}: {e}; using generated texture")
                }
            }
        }
        if style.relief > 0 {
            packed.resize((SIZE * SIZE * 4) as usize, 0);
            derivative(
                &data,
                &mut packed,
                2 * (index % 2),
                [2.96, 2.54, 1.42, 3.09][index],
            );
            if index % 2 == 1 {
                upload_mips(
                    queue,
                    &tex,
                    4 + (index / 2) as u32,
                    std::mem::take(&mut packed),
                );
            }
        }
        upload_mips(queue, &tex, index as u32, data);
    }
    if base == 7 {
        upload_mips(queue, &tex, 6, relief::bake(style));
    }
    // Do not displace packed derivatives or the optional relief material.
    for index in base..layers(style) {
        let data = geology::detail(style.seed, 4 + (index - base) as usize);
        upload_mips(queue, &tex, index, data);
    }
    tex.create_view(&Default::default())
}

/// A single small, repeatable ocean spectrum for all zooms and maps.
/// RG stores the signed surface gradient, B the long envelope and A
/// the distance to a cellular ridge (foam and refracted light).
pub(super) fn sea(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    const EDGE: u32 = 256;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Landscape wind and caustics"),
        size: wgpu::Extent3d {
            width: EDGE,
            height: EDGE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 9,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut heights = vec![0.; (EDGE * EDGE) as usize];
    for (i, h) in heights.iter_mut().enumerate() {
        let x = (i as u32 % EDGE) * 2;
        let y = (i as u32 / EDGE) * 2;
        *h = noise(x, y, 32, 717)
            + 0.53 * noise(x, y, 16, 131)
            + 0.25 * noise(x, y, 8, 923)
            + 0.10 * noise(x, y, 4, 241);
    }
    let height = |x: u32, y: u32| heights[((y % EDGE) * EDGE + x % EDGE) as usize];
    let mut pixels = Vec::with_capacity((EDGE * EDGE * 4) as usize);
    for j in 0..EDGE {
        for i in 0..EDGE {
            let dx = height(i + 1, j) - height(i + EDGE - 1, j);
            let dy = height(i, j + 1) - height(i, j + EDGE - 1);
            let (x, y) = (i * 2, j * 2);
            let swirl = noise(x, y, 64, 331) * 21.0 + noise(x, y, 16, 917) * 4.0;
            let fold = noise(x, y, 32, 307) * 8.0 + noise(x, y, 8, 313) * 2.1;
            let pattern = fissures(x as f32 + swirl, y as f32 + fold, 2081);
            pixels.extend_from_slice(&[
                (128. + dx * 178.) as u8,
                (128. + dy * 178.) as u8,
                (128. + height(i, j) * 75.) as u8,
                (255. * pattern) as u8,
            ]);
        }
    }
    for mip in 0..9 {
        let side = EDGE >> mip;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: mip,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
        if side > 1 {
            minify(&mut pixels, side as usize);
        }
    }
    texture.create_view(&Default::default())
}

pub(super) fn minify(data: &mut Vec<u8>, side: usize) {
    let half = side / 2;
    for y in 0..half {
        for x in 0..half {
            for c in 0..4 {
                let src = 8 * (y * side + x) + c;
                let sum = [src, src + 4, src + 4 * side, src + 4 * side + 4]
                    .into_iter()
                    .map(|i| u16::from(data[i]))
                    .sum::<u16>();
                data[4 * (y * half + x) + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    data.truncate(half * half * 4);
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn tile_art_keeps_only_the_atmosphere_plane() {
        let mut s = Surface {
            keep_ground: true,
            relief: 100,
            ..Surface::default()
        };
        assert_eq!(material_count(&s), 1);
        s.keep_ground = false;
        assert!(matches!(material_count(&s), 6 | 7));
        s.relief = 0;
        assert_eq!(material_count(&s), 4);
    }

    #[test]
    fn packed_normals_wrap_albedo_and_leave_the_other_layer_intact() {
        let mut src = vec![32; (SIZE * SIZE * 4) as usize];
        let mut slopes = vec![64; src.len()];
        src[..3].fill(96);
        derivative(&src, &mut slopes, 2, 1.);
        let right = 4 * (SIZE - 1) as usize;
        let bottom = right * SIZE as usize;
        assert_eq!(&slopes[..4], &[64, 64, 128, 128]);
        assert_eq!(&slopes[right..right + 4], &[64, 64, 160, 128]);
        assert_eq!(&slopes[bottom..bottom + 4], &[64, 64, 128, 160]);
        assert_eq!(&slopes[4..8], &[64, 64, 96, 128]);
        src[3] = 255;
        derivative(&src, &mut slopes, 0, 1.);
        assert!(slopes.chunks_exact(4).all(|p| p[..2] == p[2..]));
    }

    #[test]
    fn stone_facets_repeat_without_regular_bright_rows_or_columns() {
        for (x, y) in [(0, 0), (17, 81), (SIZE - 1, SIZE - 1)] {
            let sample = stone_facet(x, y, 1742);
            assert_eq!(sample, stone_facet(x + SIZE, y, 1742));
            assert_eq!(sample, stone_facet(x, y + SIZE, 1742));
        }
        // Check phases of the old four-pixel pattern over the whole
        // repeat. Neither the horizontal nor the vertical energy should
        // concentrate in alternating bands. Flat colour also fails.
        let mut rows = [0_f64; 4];
        let mut columns = [0_f64; 4];
        for y in 0..SIZE {
            for x in 0..SIZE {
                let slope = f64::from(stone_facet(x, y, 1742)[1]);
                rows[y as usize % 4] += slope * slope;
                columns[x as usize % 4] += slope * slope;
            }
        }
        for bands in [rows, columns] {
            let low = bands.into_iter().fold(f64::MAX, f64::min);
            let high = bands.into_iter().fold(0., f64::max);
            assert!(
                low > 0. && high < 1.25 * low,
                "uneven stone detail {bands:?}"
            );
        }
    }

    #[test]
    fn filtering_preserves_tile_period_and_color() {
        for step in [2, 4, 16, 64] {
            assert_eq!(
                noise(44, 113, step, 585),
                noise(44 + SIZE, 113 + SIZE, step, 585)
            );
        }
        for (x, y) in [(0.5, 3.0), (37.25, 57.25), (298.0, 140.0)] {
            assert!(
                (fissures(x, y, 137) - fissures(x + SIZE as f32, y + SIZE as f32, 137)).abs()
                    < 0.0001
            );
        }
        let mut pixels: Vec<u8> = (0..16).flat_map(|i| [i, 120, 150, 190]).collect();
        minify(&mut pixels, 4);
        assert_eq!(
            pixels,
            [
                3, 120, 150, 190, 5, 120, 150, 190, 11, 120, 150, 190, 13, 120, 150, 190
            ]
        );
    }
}
