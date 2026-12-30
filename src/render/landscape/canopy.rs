//! Procedural botanical atlas. Build each crown in 3-D, project at the
//! battlefield angle, keep bare branches separate from seasonal foliage.
//! Red = incident light, green = leaf cohort, blue = snow retention.
//! Wood G stores fallen timber (wild page) or flowers (park page). Two more
//! planes retain projected distance and shading normals for each surface.
//! All attributes are stored with coverage, for filtered subpixel twigs.
mod conifers;
mod deciduous;
mod fracture;
mod growth;
mod park;
mod sight;
mod sunprint;
pub(super) use sight::{Outlines, SPANS};
pub(super) use sunprint::enabled as projects_tile_shadows;

use std::f32::consts::TAU;
const SIDE: usize = 128;
pub(super) const SIZE: u32 = 1024;
const AREA: usize = SIDE * SIDE;
const LAYERS: u32 = 4;
const PLANE: usize = (SIZE * SIZE) as usize;

struct Noise(u32);

impl Noise {
    fn sample(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        ((self.0 >> 8) as f32) * (1.0 / 16777216.0)
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.sample()
    }
}

#[derive(Debug, Clone, Copy)]
struct BranchPoint(f32, f32, f32);
impl BranchPoint {
    fn step(self, angle: f32, r: f32, dz: f32) -> Self {
        Self(
            self.0 + angle.cos() * r,
            self.1 + angle.sin() * r,
            self.2 + dz,
        )
    }
    fn project(self) -> [f32; 3] {
        [
            64. + self.0,
            119. + self.1 * 0.46 - self.2 * 0.888,
            self.1 * 0.888 + self.2 * 0.46,
        ]
    }
}

struct Seedling {
    random: Noise,
    pixels: Vec<[u8; 4]>,
    depth: Vec<f32>,
    footprint: Vec<[u8; 4]>,
}

impl Seedling {
    fn new(n: u32) -> Self {
        Seedling {
            random: Noise((n + 182).wrapping_mul(0x63d83595)),
            pixels: vec![[0; 4]; 2 * AREA],
            depth: vec![f32::NEG_INFINITY; 2 * AREA],
            footprint: Vec::new(),
        }
    }
    fn pixel(&mut self, x: i32, y: i32, z: f32, attr: [f32; 3], coverage: f32, leaf: bool) {
        if !(2..126).contains(&x) || !(2..126).contains(&y) || coverage < 0.04 {
            return;
        }
        if !self.footprint.is_empty() {
            // Deposit before visibility testing, including twigs behind the trunk.
            self.cast(x, y, z, coverage, leaf, attr[1]);
        }
        let i = usize::from(leaf) * AREA + y as usize * SIDE + x as usize;
        if self.depth[i] > z {
            return;
        }
        self.depth[i] = z;
        let v = &mut self.pixels[i];
        let covered = coverage.min(1.);
        let a = covered * 255.;
        for c in 0..4 {
            let value = if c == 3 { 1. } else { attr[c].clamp(0., 1.) };
            v[c] = (value * a + (1. - covered) * v[c] as f32).round() as u8;
        }
    }

    fn limb(
        &mut self,
        a: BranchPoint,
        b: BranchPoint,
        r: f32,
        tip: f32,
        leaf: bool,
        attr: [f32; 3],
    ) {
        let [x, y, z] = a.project();
        let [u, v, w] = b.project();
        let steps = (u - x).hypot(v - y).ceil().max(1.) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let px = x + (u - x) * t;
            let py = y + (v - y) * t;
            let depth = z + (w - z) * t;
            let radius = r + (tip - r) * t;
            let l = (radius + 0.9).ceil() as i32;
            for dy in -l..=l {
                for dx in -l..=l {
                    let (xx, yy) = (px.round() as i32 + dx, py.round() as i32 + dy);
                    let sx = xx as f32 - px;
                    let sy = yy as f32 - py;
                    let cov = radius + 0.55 - sx.hypot(sy);
                    if cov < 0.03 {
                        continue;
                    }
                    let gloss =
                        (0.81 - 0.33 * (sx + sy) / (radius + 0.2)) * self.random.range(0.89, 1.12);
                    self.pixel(
                        xx,
                        yy,
                        depth,
                        [gloss * attr[0], attr[1], attr[2] + 0.25 * (-sy).max(0.)],
                        cov,
                        leaf,
                    );
                }
            }
        }
    }

    fn tuft(&mut self, reed: bool) {
        for _ in 0..125 {
            let rot = self.random.sample() * TAU;
            let stem = BranchPoint(0., 0., 0.).step(rot, self.random.range(0., 16.), 8.);
            let n = if reed { 84. } else { 60. };
            let h = self.random.range(21., n);
            let m = stem.step(rot, 8., 0.7 * h);
            let tip = m.step(rot, self.random.range(1.8, 18.), 0.30 * h);
            let color = [self.random.range(0.34, 0.93), self.random.sample(), 0.31];
            self.limb(stem, m, 1.81, 1.31, true, color);
            self.limb(m, tip, 1.35, 0.21, true, color);
            if self.random.sample() < 0.12 {
                self.limb(
                    tip,
                    tip.step(rot, 1.5, if reed { 13. } else { 4. }),
                    2.8,
                    1.7,
                    false,
                    [0.95, 0., 0.84],
                );
            }
        }
    }

    /// The front sample is measured along the view ray, in atlas pixels.
    /// Store each distance biased by 64 and scaled by 1/160 alongside
    /// its own coverage. Empty texels and the *other* seasonal surface
    /// must never pull the depth towards the back at a mip transition.
    fn relief(&self, i: usize) -> [u8; 4] {
        let surface = |index: usize| {
            let a = self.pixels[index][3];
            let value = ((self.depth[index] + 64.) / 160.).clamp(0., 1.);
            [(value * f32::from(a)).round() as u8, a]
        };
        let [branch, wood] = surface(i);
        let [leaf, cover] = surface(i + AREA);
        [branch, wood, leaf, cover]
    }

    // Pixel-centred differences only within the same projected sheet.
    // At a silhouette, a missing neighbour or a gap of many branches is
    // a boundary, never an infinitely steep wall. Store covered normals to
    // preserve the result under mip filtering and seasonal gaps.
    fn normals(&self, i: usize) -> [u8; 4] {
        let mut packed = [0u8; 4];
        for layer in 0..2 {
            let at = layer * AREA + i;
            let a = f32::from(self.pixels[at][3]);
            if a == 0. {
                continue;
            }
            let z = self.depth[at];
            let dz = |j: usize| {
                let d = self.depth[j] - z;
                if d.is_finite() && d.abs() < 5.5 {
                    d.clamp(-2.4, 2.4)
                } else {
                    0.
                }
            };
            let leaf = layer == 1;
            let x = i % SIDE;
            let y = i / SIDE;
            let width = if leaf { 37. } else { 9. };
            let bulge = ((x as f32 - 64.) / width).clamp(-0.88, 0.88);
            let dx = (dz(at - 1) - dz(at + 1)) * 0.52 + bulge * if leaf { 0.65 } else { 0.84 };
            let dy = (dz(at + SIDE) - dz(at - SIDE)) * 0.46
                + if leaf {
                    ((68. - y as f32) / 44.).clamp(-0.46, 0.70)
                } else {
                    0.
                };
            let factor = 0.5 / (dx * dx + dy * dy + 1.).sqrt();
            packed[layer * 2] = ((0.5 + dx * factor) * a).round() as u8;
            packed[layer * 2 + 1] = ((0.5 + dy * factor) * a).round() as u8;
        }
        packed
    }

    fn grow(index: usize) -> Self {
        Self::sprout(index, false)
    }

    fn sprout(index: usize, print: bool) -> Self {
        let mut v = Self::new(park::seed(index));
        if print {
            v.footprint.resize(AREA, [0; 4]);
        }
        match index / 8 {
            8..=15 => v.park(index - 64),
            0 | 1 | 4 => v.deciduous(index),
            2 | 3 => v.conifer(index),
            5 if index >= 44 => v.fern(),
            5 => v.tuft(false),
            6 => v.tuft(true),
            _ => v.tuft(false),
        }
        if !(40..64).contains(&index) {
            v.skylight();
            if index >= 64 {
                v.leaf_relief((index - 64) / 4 + 1);
            }
            if (80..84).contains(&index) {
                v.blossoms();
            }
        }
        v
    }
}

pub(super) fn has_print_plane(style: &super::Surface) -> bool {
    projects_tile_shadows(style) && layer_count(style) > LAYERS
}

/// A garden with only named specimens needs the fracture mask, but no
/// wild canopies. Maps with only ground cover never allocate a park page.
pub(super) fn layer_count(style: &super::Surface) -> u32 {
    if !style.has_vegetation() {
        2
    } else if style.trees.is_empty() && (style.forest == 0 || style.ecology == 0) {
        LAYERS
    } else {
        let wild = if style.forest == 0 && style.understory == 0 {
            1
        } else {
            LAYERS
        };
        wild + LAYERS + u32::from(sunprint::enabled(style))
    }
}

pub(super) fn maximum_span(style: &super::Surface) -> f32 {
    // 85 px wild canopy with at most 1.187 maturity and the species
    // scale used by planted(). Named roots always sit at the tile centre.
    let natural = if style.forest > 0 { 106. } else { 0. };
    style.trees.iter().map(sight::span).fold(natural, f32::max)
}

pub(super) fn tile_view(view: [f32; 4], span: f32, cast: f32, falling: bool) -> [f32; 4] {
    use crate::render::terrain_instances::CULL_MARGIN;
    let [x, y, w, h] = view;
    // Bound planted()'s projected quad, including a bending tip at 0.298
    // sway. A falling trunk rotates through the ground and sun projections.
    // Ordinary noon views stay in the original 120 px walk.
    let extra = |factor: f32| (factor * span - CULL_MARGIN).max(0.).ceil();
    let reach = |sun: f32| {
        let s = sun.max(0.);
        if falling {
            extra(0.82 + 1.06 * s.hypot(1.))
        } else {
            // The cast turns its width across the sun. Ground Y never
            // exceeds 0.80. Even at dusk the softened side is at most
            // 0.86. A centred crown can extend 0.82 either way.
            let side = (0.94 * 0.80 / s.hypot(0.80)).max(0.86);
            extra(0.82f32.max(0.82 * side + 1.06 * s))
        }
    };
    let left = reach(cast);
    let right = reach(-cast);
    // At the largest cast the tipped horizontal axis contributes up to
    // 0.82 * 0.47, in addition to 0.93 * 0.40 / 0.888 vertically.
    let top = extra(if falling { 1.49 } else { 0.81 });
    let bottom = extra(if falling { 2.04 } else { 0.94 });
    [x - left, y - top, w + left + right, h + top + bottom]
}

fn page(first: usize, shadows: &mut [u8]) -> Vec<u8> {
    // Generate one eight-tile row per job. RNG, projection and sky coverage
    // are private to each tile and never depend on scheduling or camera.
    let mut atlas = vec![0u8; PLANE * 4 * LAYERS as usize];
    let [bark, leaves, relief, normals] = atlas.as_chunks_mut::<{ PLANE * 4 }>().0 else {
        unreachable!()
    };
    const ROW: usize = SIDE * SIZE as usize * 4;
    let mut rows = shadows.chunks_exact_mut(ROW);
    let casts: [Option<&mut [u8]>; 8] = std::array::from_fn(|_| rows.next());
    let build = |y: usize,
                 wood: &mut [u8],
                 leaf: &mut [u8],
                 range: &mut [u8],
                 light: &mut [u8],
                 mut print: Option<&mut [u8]>| {
        for x in 0..8 {
            let tile = first + y * 8 + x;
            let sapling = if print.is_some() {
                Seedling::sprout(tile, true)
            } else {
                Seedling::grow(tile)
            };
            for row in 0..SIDE {
                let i = row * SIDE;
                let at = (row * SIZE as usize + x * SIDE) * 4;
                wood[at..at + SIDE * 4]
                    .copy_from_slice(bytemuck::cast_slice(&sapling.pixels[i..i + SIDE]));
                leaf[at..at + SIDE * 4].copy_from_slice(bytemuck::cast_slice(
                    &sapling.pixels[AREA + i..AREA + i + SIDE],
                ));
                if let Some(row) = print.as_deref_mut() {
                    row[at..at + SIDE * 4]
                        .copy_from_slice(bytemuck::cast_slice(&sapling.footprint[i..i + SIDE]));
                }
                if (40..64).contains(&tile) {
                    continue;
                }
                for j in 0..SIDE {
                    let k = at + j * 4;
                    range[k..k + 4].copy_from_slice(&sapling.relief(i + j));
                    light[k..k + 4].copy_from_slice(&sapling.normals(i + j));
                }
            }
        }
    };
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        use rayon::prelude::*;
        (
            bark.par_chunks_mut(ROW),
            leaves.par_chunks_mut(ROW),
            relief.par_chunks_mut(ROW),
            normals.par_chunks_mut(ROW),
            casts.into_par_iter(),
        )
            .into_par_iter()
            .enumerate()
            .for_each(|(y, (w, l, r, n, c))| build(y, w, l, r, n, c));
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    for (y, cast) in casts.into_iter().enumerate() {
        let row = y * ROW..(y + 1) * ROW;
        build(
            y,
            &mut bark[row.clone()],
            &mut leaves[row.clone()],
            &mut relief[row.clone()],
            &mut normals[row],
            cast,
        );
    }
    if first == 0 {
        fracture::pack(bark);
    }
    atlas
}

pub(super) fn texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    style: &super::Surface,
) -> (wgpu::TextureView, Outlines) {
    let active = style.has_vegetation();
    let count = layer_count(style);
    let side = if active { SIZE } else { 1 };
    let levels = if active { 5 } else { 1 };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Seasonal foliage, broken timber and projected depth"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: count,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let upload = |start: u32, raw: Vec<u8>| {
        for (layer, plane) in raw.chunks_exact(PLANE * 4).enumerate() {
            let mut data = plane.to_vec();
            for mip in 0..levels {
                let width = side >> mip;
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: mip,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: start + layer as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width,
                        height: width,
                        depth_or_array_layers: 1,
                    },
                );
                super::materials::minify(&mut data, width as usize);
            }
        }
    };
    let mut outlines = Outlines::default();
    if active {
        let print = count > LAYERS && sunprint::enabled(style);
        if count == LAYERS + 1 + u32::from(print) {
            let mut timber = vec![0; PLANE * 4];
            fracture::pack(&mut timber);
            upload(0, timber);
        } else {
            upload(0, page(0, &mut []));
        }
        if count > LAYERS {
            let mut shadow = if print {
                vec![0u8; PLANE * 4]
            } else {
                Vec::new()
            };
            let park = page(64, &mut shadow);
            if print {
                upload(count - LAYERS - 1, shadow);
            }
            if style.slope_contrast > 0 && !style.trees.is_empty() {
                outlines = Outlines::from_page(&park);
            }
            upload(count - LAYERS, park);
        }
    }
    (tex.create_view(&Default::default()), outlines)
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn wood_and_leaves_retain_independent_filtered_depths() {
        let mut tree = Seedling::new(0);
        let at = 7 * SIDE + 5;
        assert_eq!(tree.relief(at), [0; 4]);
        tree.pixel(5, 7, -4., [1.; 3], 0.5, false);
        tree.pixel(5, 7, 56., [1.; 3], 0.75, true);
        tree.pixel(5, 7, 10., [1.; 3], 1., true);
        let [b, ba, l, la] = tree.relief(at);
        assert_eq!((ba, la), (128, 191));
        let decode = |d: u8, a: u8| 160. * f32::from(d) / f32::from(a) - 64.;
        assert!((decode(b, ba) + 4.).abs() < 1.);
        assert!((decode(l, la) - 56.).abs() < 1.);
        let mut cell = [tree.relief(at), [0; 4], [0; 4], [0; 4]].concat();
        super::super::materials::minify(&mut cell, 2);
        assert!((decode(cell[0], cell[1]) + 4.).abs() < 2.);
        assert!((decode(cell[2], cell[3]) - 56.).abs() < 2.);
    }

    #[test]
    fn crowns_leave_gaps_and_keep_depth_for_every_occupied_spot() {
        let mut footprints = std::collections::HashSet::new();
        for i in 0..32 {
            let plant = Seedling::grow(i);
            let mut width = vec![0u8; SIDE];
            for (j, px) in plant.pixels.iter().enumerate() {
                let a = px[3];
                assert!(px[..3].iter().all(|&v| v <= a));
                if a != 0 {
                    assert!(plant.depth[j].is_finite());
                    assert!((2..126).contains(&(j % SIDE)));
                    if j >= AREA && a > 127 {
                        width[(j - AREA) / SIDE] += 1;
                    }
                }
            }
            let count = width.iter().map(|&w| usize::from(w)).sum::<usize>();
            assert!((490..8400).contains(&count), "crown {i} coverage {count}");
            assert!(footprints.insert(width));
        }
    }

    #[test]
    fn bare_branches_and_seasonal_canopies_are_separate() {
        for k in [0, 8, 16, 24, 32, 40, 48] {
            let tree = Seedling::grow(k);
            assert!(tree.pixels[..AREA].iter().any(|p| p[3] > 120));
            assert!(tree.pixels[AREA..].iter().filter(|p| p[3] >= 80).count() > 120);
            assert!(
                tree.pixels
                    .iter()
                    .enumerate()
                    .all(|(i, p)| i % SIDE >= 2 || p[3] == 0)
            );
            assert_eq!(tree.pixels, Seedling::grow(k).pixels);
        }
    }

    #[test]
    fn offscreen_roots_keep_their_tall_tips_and_directional_shadows() {
        let view = [1000., 2000., 1680., 1010.];
        assert_eq!(tile_view(view, 106., 0.34, false), view);
        let [x, y, w, h] = tile_view(view, 201., 1.98, false);
        assert!(x < 800. && y < 2000. && h >= 1050.);
        let reverse = tile_view(view, 201., -1.98, false);
        assert!(reverse[0] > x && reverse[2] == w && reverse[3] == h);
        let tumble = tile_view(view, 201., -1.98, true);
        assert!(tumble[1] < y && tumble[3] > h);
    }
    #[test]
    fn garden_pages_are_only_allocated_for_woody_plants() {
        use crate::map::landscape::{Surface, Tree};
        let mut s = Surface::default();
        assert_eq!(layer_count(&s), 2);
        s.understory = 75;
        assert_eq!(layer_count(&s), 4);
        let grass = Surface {
            keep_ground: true,
            sun_shadows: 0,
            ..s.clone()
        };
        assert!(!has_print_plane(&grass));
        s.forest = 65;
        s.ecology = 0;
        assert_eq!(layer_count(&s), 4);
        s.forest = 0;
        s.trees.push(Tree {
            id: "GWT05D".parse().unwrap(),
            at: [86, 86],
            scale: 100,
        });
        assert_eq!(layer_count(&s), 8);
        s.understory = 0;
        assert_eq!(layer_count(&s), 5);
        s.keep_ground = true;
        assert_eq!(layer_count(&s), 5);
        s.sun_shadows = 0;
        assert_eq!(layer_count(&s), 6);
        assert!(has_print_plane(&s));
        s.forest = 36;
        assert_eq!(layer_count(&s), 9);
        s.keep_ground = false;
        assert_eq!(layer_count(&s), 8);
    }

    #[test]
    fn each_garden_form_has_its_own_silhouette_depth_and_boundaries() {
        let mut footprints = std::collections::HashSet::new();
        let mut clipped = Vec::new();
        for slot in 64..128 {
            let sapling = Seedling::grow(slot);
            let mut outline = [0u8; SIDE];
            let mut edges = [0usize; 4];
            let mut blossoms = 0;
            assert!(sapling.pixels[119 * SIDE + 64][3] > 140, "root {slot}");
            for i in 0..AREA {
                let [_, petal, _, wood] = sapling.pixels[i];
                let [_, _, _, cover] = sapling.pixels[i + AREA];
                let [_, w, _, a] = sapling.relief(i);
                assert_eq!((w, a), (wood, cover));
                assert!(petal <= cover);
                blossoms += usize::from(petal > 80);
                let (x, y) = (i % SIDE, i / SIDE);
                if wood.max(cover) > 105 {
                    for (i, hit) in [x <= 2, y <= 2, x >= 125, y >= 125].into_iter().enumerate() {
                        edges[i] += usize::from(hit);
                    }
                }
                if cover > 127 {
                    outline[y] += 1;
                }
            }
            let count = outline.iter().map(|&w| usize::from(w)).sum::<usize>();
            assert!(count > 330 && count < 9750, "stamp {slot}, {count}");
            assert!(footprints.insert(outline), "same shape {slot}");
            assert_eq!(
                blossoms > 100,
                (80..84).contains(&slot),
                "flowers {slot} ({blossoms})"
            );
            if edges != [0; 4] {
                clipped.push((slot, edges));
            }
            if slot % 4 == 2 {
                assert_eq!(sapling.pixels, Seedling::grow(slot).pixels);
            }
        }
        assert!(
            clipped.is_empty(),
            "garden shapes touch the page gutter: {clipped:?}"
        );
    }
}
