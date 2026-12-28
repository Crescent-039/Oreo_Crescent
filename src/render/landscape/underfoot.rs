//! Per-viewer ground cover. A record belongs to the plant's root, not to a
//! moving sprite or to the simulation's cell occupation. Cleared roots win
//! even if the tree has already fallen. Only the active falls need a tick.
use crate::util::lookup_hash::{LookupMap, LookupSet};
use std::ops::Range;

type Pixel = [u8; 4];
const EMPTY: Pixel = [0; 4];
const BARREN: Pixel = [0, 0, 0, 1];
const CLEARED: Pixel = [0, 0, 0, 255];
const STRIP: usize = 16;
const FALL_STEP: u32 = 17; // 15 committed frames, including settling.
const MAX_STEP: u32 = 384; // Same discontinuity threshold as unit motion.

pub(crate) struct GroundCover {
    width: usize,
    height: usize,
    cells: Vec<Pixel>,
    falling: Vec<usize>,
    dirty: Vec<Option<[Range<usize>; 2]>>,
    last: Option<u32>,
    vehicles: LookupMap<u64, (u32, [i32; 2])>,
    buildings: LookupMap<u64, (u32, [u16; 2], u32)>,
    unseen_walls: LookupSet<(u16, u16)>,
}

impl GroundCover {
    pub(super) fn new([w, h]: [u32; 2], habitat: &[u8], saved: &[[u32; 2]]) -> Self {
        let (width, height) = (w as usize, h as usize);
        let cells: Vec<Pixel> = habitat
            .chunks_exact(4)
            .map(|v| {
                if matches!(v[1], 1 | 3 | 4) {
                    EMPTY
                } else {
                    BARREN
                }
            })
            .collect();
        debug_assert_eq!(cells.len(), width * height);
        let mut this = Self {
            width,
            height,
            cells,
            falling: Vec::new(),
            dirty: vec![None; height.div_ceil(STRIP)],
            last: None,
            vehicles: Default::default(),
            buildings: Default::default(),
            unseen_walls: Default::default(),
        };
        // Only admit compact, finite values inside this map and on a habitat.
        for &[index, value] in saved.iter().take(width * height) {
            let i = index as usize;
            let pixel = value.to_le_bytes();
            if this.cells.get(i) != Some(&EMPTY) {
                continue;
            }
            if pixel != CLEARED {
                if pixel[3] != 0 || pixel[0] == 0 || pixel[1] == 0 || pixel[..2] == [128, 128] {
                    continue;
                }
                if pixel[2] < 255 {
                    this.falling.push(i);
                }
            }
            this.write(i, pixel);
        }
        this
    }

    pub(super) fn snapshot(&self) -> Vec<[u32; 2]> {
        self.cells
            .iter()
            .enumerate()
            .filter_map(|(i, &p)| {
                (p != EMPTY && p != BARREN).then_some([i as u32, u32::from_le_bytes(p)])
            })
            .collect()
    }

    fn write(&mut self, i: usize, value: Pixel) {
        self.cells[i] = value;
        let (x, y) = (i % self.width, i / self.width);
        let [xs, ys] = self.dirty[y / STRIP].get_or_insert([x..x + 1, y..y + 1]);
        xs.start = xs.start.min(x);
        xs.end = xs.end.max(x + 1);
        ys.start = ys.start.min(y);
        ys.end = ys.end.max(y + 1);
    }

    // One upload per changed strip, independent of the number of roots hit.
    // The retained ground and the river's flow channels never change.
    pub(super) fn flush(&mut self, queue: &wgpu::Queue, field: &wgpu::Texture) {
        for [xs, ys] in self.dirty.iter_mut().filter_map(Option::take) {
            // Keep the map stride for rows in between, but never stage
            // unrelated rows. A lone moving root is one four-byte texel.
            let start = ys.start * self.width + xs.start;
            let end = (ys.end - 1) * self.width + xs.end;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: field,
                    mip_level: 0,
                    aspect: wgpu::TextureAspect::All,
                    origin: wgpu::Origin3d {
                        x: xs.start as u32,
                        y: ys.start as u32,
                        z: 4,
                    },
                },
                bytemuck::cast_slice(&self.cells[start..end]),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * self.width as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: xs.len() as u32,
                    height: ys.len() as u32,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    pub(crate) fn fresh(&self, frame: u32) -> bool {
        self.last.is_none_or(|last| frame < last)
    }

    /// The tick tail and the first draw can visit the same committed frame.
    pub(crate) fn begin(&mut self, frame: u32) -> bool {
        if self.last == Some(frame) {
            return false;
        }
        if let Some(last) = self.last {
            if frame < last {
                self.vehicles.clear();
                self.buildings.clear();
                self.unseen_walls.clear();
                self.falling.clear();
                for i in 0..self.cells.len() {
                    if !matches!(self.cells[i], EMPTY | BARREN) {
                        self.write(i, EMPTY);
                    }
                }
            } else {
                let step = (frame - last).saturating_mul(FALL_STEP).min(255) as u8;
                let mut active = std::mem::take(&mut self.falling);
                active.retain(|&i| {
                    let mut p = self.cells[i];
                    if p == CLEARED {
                        return false;
                    }
                    p[2] = p[2].saturating_add(step);
                    self.write(i, p);
                    p[2] < 255
                });
                self.falling = active;
                self.vehicles.retain(|_, (tick, _)| *tick == last);
                self.buildings.retain(|_, (tick, _, _)| *tick == last);
            }
        }
        self.last = Some(frame);
        true
    }

    pub(crate) fn vehicle(
        &mut self,
        id: u64,
        to: [i32; 2],
        mut crosses: impl FnMut(u16, u16) -> bool,
    ) {
        let Some(frame) = self.last else {
            return;
        };
        let Some((then, from)) = self.vehicles.insert(id, (frame, to)) else {
            return;
        };
        // No traces across a teleport, visibility gap, pickup or a bridge.
        if then.checked_add(1) != Some(frame)
            || from == to
            || (0..2).any(|i| from[i].abs_diff(to[i]) > MAX_STEP)
        {
            return;
        }
        let diff = [to[0] - from[0], to[1] - from[1]];
        let mut cell = from.map(|v| v.div_euclid(256));
        let end = to.map(|v| v.div_euclid(256));
        let step = diff.map(i32::signum);
        let mut pixel = None;
        // Walk exactly the cells intersected by the axle. An exact diagonal
        // corner enters the opposite cell, without cutting either neighbour.
        loop {
            let [x, y] = cell;
            if x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32 {
                let i = y as usize * self.width + x as usize;
                if self.cells[i] == EMPTY && crosses(x as u16, y as u16) {
                    self.write(i, *pixel.get_or_insert_with(|| direction(diff)));
                    self.falling.push(i);
                }
            }
            if cell == end {
                break;
            }
            let next = |axis: usize| {
                if cell[axis] == end[axis] {
                    return i32::MAX;
                }
                let edge = (cell[axis] + i32::from(step[axis] > 0)) * 256;
                (edge - from[axis]).abs() * diff[1 - axis].abs()
            };
            let (tx, ty) = (next(0), next(1));
            if tx <= ty {
                cell[0] += step[0];
            }
            if ty <= tx {
                cell[1] += step[1];
            }
        }
    }

    /// Only an admitted structure reaches this point. Keep its exact signed
    /// foundation offsets, including holes in a custom foundation.
    pub(crate) fn build(
        &mut self,
        id: u64,
        base: [u16; 2],
        kind: u32,
        offsets: impl Iterator<Item = (i16, i16)>,
    ) {
        let Some(frame) = self.last else {
            return;
        };
        if let Some((_, pos, ty)) = self.buildings.insert(id, (frame, base, kind))
            && (pos, ty) == (base, kind)
        {
            return;
        }
        for (dx, dy) in offsets {
            let (Some(x), Some(y)) = (
                base[0].checked_add_signed(dx),
                base[1].checked_add_signed(dy),
            ) else {
                continue;
            };
            self.clear_root(x, y);
        }
    }

    fn clear_root(&mut self, x: u16, y: u16) {
        if x as usize >= self.width || y as usize >= self.height {
            return;
        }
        let i = y as usize * self.width + x as usize;
        if !matches!(self.cells[i], CLEARED | BARREN) {
            self.write(i, CLEARED);
        }
    }

    pub(crate) fn queue_wall(&mut self, x: u16, y: u16) {
        self.unseen_walls.insert((x, y));
    }

    pub(crate) fn reveal_walls(&mut self, mut visible: impl FnMut(u16, u16) -> Option<bool>) {
        if self.unseen_walls.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.unseen_walls);
        pending.retain(|&(x, y)| match visible(x, y) {
            Some(true) => {
                self.clear_root(x, y);
                false
            }
            Some(false) => true,
            None => false,
        });
        self.unseen_walls = pending;
    }
}

fn direction([x, y]: [i32; 2]) -> Pixel {
    // Rotate lepton coordinates into the game's isometric right / near
    // axes. The vertex shader projects the near axis at half width.
    let [right, near] = [(x - y) as f32, (x + y) as f32];
    let scale = 127. / right.hypot(near);
    let channel = |v: f32| (128. + v * scale).round() as u8;
    [channel(right), channel(near), 0, 0]
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    fn patch() -> GroundCover {
        GroundCover::new([6, 6], &[0, 4, 128, 128].repeat(36), &[])
    }
    fn move_to(c: &mut GroundCover, frame: u32, pos: [i32; 2]) {
        assert!(c.begin(frame));
        c.vehicle(7, pos, |_, _| true);
    }

    #[test]
    fn tracks_the_eight_projected_directions_including_reverse() {
        for (d, want) in [
            ([1, 0], [218, 218]),
            ([1, 1], [128, 255]),
            ([0, 1], [38, 218]),
            ([-1, 1], [1, 128]),
            ([-1, 0], [38, 38]),
            ([-1, -1], [128, 1]),
            ([0, -1], [218, 38]),
            ([1, -1], [255, 128]),
        ] {
            assert_eq!(direction(d)[..2], want);
        }
        let mut c = patch();
        move_to(&mut c, 1, [384, 384]);
        move_to(&mut c, 2, [640, 384]);
        let first = c.cells[8];
        move_to(&mut c, 3, [384, 384]);
        assert_eq!(c.cells[8][..2], first[..2]);
        assert_eq!(c.falling.len(), 2);
        c.begin(17);
        assert_eq!(c.cells[8][2], 255);
        assert!(c.falling.is_empty());
        assert!(!c.begin(17));
        assert_eq!(c.snapshot().len(), 2);
    }

    #[test]
    fn exact_corner_high_speed_and_filtered_crossings() {
        let mut c = patch();
        move_to(&mut c, 10, [255, 255]);
        move_to(&mut c, 11, [570, 570]);
        assert_eq!(c.falling, [0, 7, 14]);
        c.begin(12);
        c.vehicle(7, [941, 570], |x, _| x != 3);
        assert_eq!(c.cells[15], EMPTY);
        c.begin(13);
        c.vehicle(7, [563, 570], |_, _| true);
        assert_eq!(c.cells[15], direction([-1, 0]));
        let mut c = patch();
        move_to(&mut c, 1, [256, 256]);
        move_to(&mut c, 2, [255, 255]);
        assert_eq!(c.falling, [7, 0]);
    }

    #[test]
    fn stopped_missing_airborne_and_teleported_vehicles_leave_no_track() {
        let mut c = patch();
        move_to(&mut c, 30, [500, 500]);
        move_to(&mut c, 31, [500, 500]);
        c.begin(32);
        move_to(&mut c, 33, [501, 500]);
        move_to(&mut c, 34, [886, 500]);
        move_to(&mut c, 36, [888, 500]);
        assert!(c.snapshot().is_empty());
        move_to(&mut c, 37, [889, 500]);
        assert_eq!(c.falling, [9]);
        c.begin(0);
        assert!(c.snapshot().is_empty());
        assert!(c.vehicles.is_empty());
    }

    #[test]
    fn a_real_foundation_clears_mid_fall_leaves_holes_and_survives_sale() {
        let mut c = patch();
        move_to(&mut c, 1, [128, 128]);
        move_to(&mut c, 2, [384, 128]);
        c.build(
            15,
            [1, 0],
            1,
            [(-1, 0), (0, 0), (0, 1), (6, 0), (0, -1)].into_iter(),
        );
        assert_eq!(c.cells[0], CLEARED);
        assert_eq!(c.cells[1], CLEARED);
        assert_eq!(c.cells[6], EMPTY);
        assert_eq!(c.cells[7], CLEARED);
        assert_eq!(c.snapshot().len(), 3);
        let saved = c.snapshot();
        move_to(&mut c, 3, [128, 128]);
        c.begin(100);
        assert!(c.falling.is_empty());
        assert!(c.buildings.is_empty());
        assert_eq!(c.snapshot(), saved);
    }

    #[test]
    fn snapshot_restores_a_fall_once_and_skips_outside_or_barren_cells() {
        let mut c = patch();
        move_to(&mut c, 4, [10, 10]);
        move_to(&mut c, 5, [268, 10]);
        c.begin(8);
        c.build(9, [1, 1], 3, [(0, 0)].into_iter());
        let mut save = c.snapshot();
        save.extend([
            [1, u32::from_le_bytes(CLEARED)],
            [36, 12],
            [u32::MAX, 1],
            [3, 0xff00_0000],
            [10, 0x8080],
        ]);
        let mut habitat = [0, 4, 128, 128].repeat(36);
        habitat[3 * 4 + 1] = 2;
        let mut copy = GroundCover::new([6, 6], &habitat, &save);
        assert_eq!(copy.snapshot(), c.snapshot());
        assert_eq!(copy.falling, [0, 1]);
        copy.begin(8);
        copy.begin(20);
        assert!(copy.falling.is_empty());
        assert_eq!(copy.cells[7], CLEARED);
        assert_eq!(copy.cells[0][2], 255);
    }

    #[test]
    fn real_walls_clear_only_once_seen_and_erased_hidden_segments_do_not_leak() {
        let mut c = patch();
        for x in 0..3 {
            c.queue_wall(x, 2);
        }
        c.reveal_walls(|x, _| Some(x == 1));
        assert_eq!(c.snapshot().len(), 1);
        c.reveal_walls(|x, _| (x == 2).then_some(true));
        assert_eq!(c.cells[12], EMPTY);
        assert_eq!(c.cells[13], CLEARED);
        assert_eq!(c.cells[14], CLEARED);
        assert!(c.unseen_walls.is_empty());
    }

    #[test]
    #[ignore = "needs a GPU to check the contact plane against live flow data"]
    fn gpu_holds_headings_progress_and_removal_separate_from_flow() {
        use crate::render::terrain_draw_gpu_tests::Gpu;
        let gpu = Gpu::new();
        let field = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Ground cover readback"),
            size: wgpu::Extent3d {
                width: 1024,
                height: 1024,
                depth_or_array_layers: 5,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let flow: Pixel = [183, 4, 99, 192];
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x: 1023,
                    y: 1023,
                    z: 3,
                },
                ..field.as_image_copy()
            },
            &flow,
            Default::default(),
            wgpu::Extent3d::default(),
        );
        let inspect = |layer, x, y| {
            let view = field.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            });
            gpu.read_float_texels(&view, [x, y], [1, 1])[0].map(|v| (v * 255.).round() as u8)
        };
        let mut c = GroundCover::new([1024, 1024], &flow.repeat(1024 * 1024), &[]);
        move_to(&mut c, 15, [256 * 1023 + 128, 256 * 1022 + 128]);
        move_to(&mut c, 16, [256 * 1023 + 128, 256 * 1023 + 128]);
        c.build(22, [0, 15], 3, [(0, 0), (1, 1), (2, 2)].into_iter());
        c.flush(&gpu.queue, &field);
        assert_eq!(inspect(4, 0, 15), CLEARED);
        assert_eq!(inspect(4, 2, 17), CLEARED);
        assert_eq!(inspect(4, 1, 17), EMPTY);
        assert_eq!(inspect(4, 1023, 1023), direction([0, 1]));
        c.begin(21);
        c.build(23, [1023, 1022], 4, [(0, 0)].into_iter());
        c.flush(&gpu.queue, &field);
        assert_eq!(inspect(4, 1023, 1022), CLEARED);
        assert_eq!(inspect(4, 1023, 1023), [38, 218, 85, 0]);
        c.begin(45);
        c.flush(&gpu.queue, &field);
        assert_eq!(inspect(4, 1023, 1023), [38, 218, 255, 0]);
        assert_eq!(inspect(3, 1023, 1023), flow);
        assert!(c.dirty.iter().all(Option::is_none));
    }

    #[test]
    fn far_edge_and_persistent_traffic_only_dirty_the_affected_strips() {
        let mut c = GroundCover::new([1024, 1024], &[1, 3, 0, 0].repeat(1024 * 1024), &[]);
        c.begin(144);
        c.build(1, [1023, 1023], 1, [(0, 0), (1, 0), (0, 1)].into_iter());
        assert_eq!(c.dirty.iter().flatten().count(), 1);
        assert_eq!(c.dirty[63].take(), Some([1023..1024, 1023..1024]));
        c.begin(145);
        c.build(1, [1023, 1023], 1, [(0, 0)].into_iter());
        assert!(c.dirty.iter().all(Option::is_none));
    }
}
