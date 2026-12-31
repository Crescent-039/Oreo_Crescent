//! Per-viewer ground cover. A record belongs to the plant's root, not to a
//! moving sprite or to the simulation's cell occupation. Cleared roots win
//! even if the tree has already fallen. Only the active falls need a tick.
use crate::util::lookup_hash::{LookupMap, LookupSet};
use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;

/// An explicit visual option, never inferred from a weapon name or a damage value.
#[derive(Clone, Copy, Default)]
pub(crate) struct VegetationWave {
    pub frames: u16,
    pub radius: Option<f32>,
    pub charred_timber: bool,
}

type Pixel = [u8; 4];
const EMPTY: Pixel = [0; 4];
const BARREN: Pixel = [0, 0, 0, 1];
const CLEARED: Pixel = [0, 0, 0, 255];
const STRIP: usize = 16;
const DOWN_MS: u64 = 10_000;
const FADE_MS: u64 = 1_000;
// A deadline always lies in the next ten seconds. A local window keeps
// the GPU's float time exact even in a very long game.
const PERIOD_MS: u64 = 32_768;
const _: () = assert!(FADE_MS <= DOWN_MS && DOWN_MS < PERIOD_MS && PERIOD_MS <= 0xfe00);

/// BA = progress and zero during the fall. A settled root stores its
/// 16-bit deadline biased away from zero and the 0xff clear sentinel.
/// The shader interpolates the last second without any texture traffic.
fn settled([x, y, _, _]: Pixel, due: u64) -> Pixel {
    let [lo, hi] = ((due % PERIOD_MS) as u16).to_le_bytes();
    [x, y, lo, hi + 1]
}
const FALL_STEP: u32 = 17; // 15 committed frames, including settling.
/// Shared with the vertex shader. Only the first four moving frames
/// need the second projected quad, never the initial upright pose.
pub(super) const PRINT_FADE: f32 = 0.30;
const MAX_STEP: u32 = 384; // Same discontinuity threshold as unit motion.

pub(crate) struct GroundCover {
    width: usize,
    height: usize,
    cells: Vec<Pixel>,
    // Use final habitat sites for visual diagnostics. A map entry on a
    // rock or a slope might have been culled or replaced by ground cover.
    planted: Vec<usize>,
    retained: usize,
    falling: Vec<usize>,
    // At most one arrival for a given root and tick. A peak of 255
    // means a fall. Smaller impulses rebound and never become saved damage.
    fronts: BTreeMap<(u32, usize), (Pixel, u8)>,
    bends: BTreeMap<usize, (u32, Pixel, u8)>,
    // Deadlines in active match time. Only the queue head needs inspection
    // while the fallen trees are motionless. No countdown texture updates.
    removals: VecDeque<(u64, usize)>,
    active_ms: u64,
    last_clock: Option<u32>,
    dirty: Vec<Option<[Range<usize>; 2]>>,
    last: Option<u32>,
    vehicles: LookupMap<u64, (u32, [i32; 2])>,
    buildings: LookupMap<u64, (u32, [u16; 2], u32)>,
    unseen_walls: LookupSet<(u16, u16)>,
}

impl GroundCover {
    pub(super) fn new([w, h]: [u32; 2], habitat: &[u8], saved: &[[u32; 2]]) -> Self {
        let (width, height) = (w as usize, h as usize);
        let mut planted = Vec::new();
        let cells: Vec<Pixel> = habitat
            .chunks_exact(4)
            .enumerate()
            .map(|(index, v)| {
                if crate::map::landscape::Tree::is_habitat(v[1]) {
                    planted.push(index);
                    EMPTY
                } else if matches!(v[1], 1 | 3 | 4) {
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
            planted,
            retained: 0,
            falling: Vec::new(),
            fronts: BTreeMap::new(),
            bends: BTreeMap::new(),
            removals: VecDeque::new(),
            active_ms: 0,
            last_clock: None,
            dirty: vec![None; height.div_ceil(STRIP)],
            last: None,
            vehicles: Default::default(),
            buildings: Default::default(),
            unseen_walls: Default::default(),
        };
        // Only admit compact, finite values inside this map and on a habitat.
        for &[index, value] in saved.iter().take(width * height) {
            let i = index as usize;
            let mut pixel = value.to_le_bytes();
            if this.cells.get(i) != Some(&EMPTY) {
                continue;
            }
            if pixel != CLEARED {
                if pixel[0] == 0 || pixel[1] == 0 || pixel[..2] == [128, 128] {
                    continue;
                }
                // The saved upper word holds fall progress 0..254, then
                // 255 + elapsed milliseconds on the ground. GPU stays RGBA8.
                let state = u16::from_le_bytes([pixel[2], pixel[3]]);
                if is_scorched(pixel) {
                    // A full turn is a retained trunk. It has no real-time
                    // expiry. Keep the tag zero across graphics resets too.
                    if state > 255 {
                        continue;
                    }
                    if state < 255 {
                        this.falling.push(i);
                    }
                } else if let Some(age) = state.checked_sub(255) {
                    if u64::from(age) >= DOWN_MS {
                        continue;
                    }
                    let due = DOWN_MS - u64::from(age);
                    this.removals.push_back((due, i));
                    pixel = settled(pixel, due);
                } else {
                    this.falling.push(i);
                }
            }
            this.write(i, pixel);
        }
        this.removals.make_contiguous().sort_by_key(|&(due, _)| due);
        this
    }

    pub(super) fn snapshot(&self) -> Vec<[u32; 2]> {
        let fixed = self.cells.iter().enumerate().filter_map(|(i, &p)| {
            (p == CLEARED || (p != EMPTY && p[3] == 0 && !self.bends.contains_key(&i)))
                .then_some([i as u32, u32::from_le_bytes(p)])
        });
        let down = self.removals.iter().filter_map(|&(due, i)| {
            let mut p = self.cells[i];
            if p == CLEARED {
                return None;
            }
            let age = DOWN_MS - (due - self.active_ms);
            p[2..].copy_from_slice(&(255 + age as u16).to_le_bytes());
            Some([i as u32, u32::from_le_bytes(p)])
        });
        fixed.chain(down).collect()
    }

    /// Sample the pause-aware clock once per committed frame. A fresh
    /// instance starts from saved remaining lifetimes, independent of the
    /// machine's clock at load or graphics recovery.
    pub(crate) fn advance_clock(&mut self, elapsed_ms: u32) {
        if let Some(last) = self.last_clock.replace(elapsed_ms) {
            self.active_ms += u64::from(elapsed_ms.wrapping_sub(last));
        }
        while let Some(&(due, i)) = self.removals.front() {
            if due > self.active_ms {
                break;
            }
            self.removals.pop_front();
            if self.cells[i] != CLEARED {
                self.write(i, CLEARED);
            }
        }
    }

    pub(super) fn toppling(&self) -> bool {
        !self.falling.is_empty() || !self.bends.is_empty()
    }

    pub(super) fn needs_fall_margin(&self) -> bool {
        self.retained != 0 || self.toppling()
    }

    pub(super) fn transferring_print(&self) -> bool {
        !self.bends.is_empty()
            || self.falling.iter().any(|&i| {
                let [_, _, progress, tag] = self.cells[i];
                tag == 0 && progress > 0 && f32::from(progress) < 255. * PRINT_FADE
            })
    }

    pub(super) fn clock_uniform(&self) -> [f32; 4] {
        [
            (self.active_ms % PERIOD_MS) as f32,
            FADE_MS as f32,
            PERIOD_MS as f32,
            0.,
        ]
    }

    fn write(&mut self, i: usize, value: Pixel) {
        if self.cells[i][..2] != value[..2] {
            self.retained += usize::from(is_scorched(value));
            self.retained -= usize::from(is_scorched(self.cells[i]));
        }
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
                self.fronts.clear();
                self.bends.clear();
                self.removals.clear();
                self.last_clock = None;
                self.active_ms = 0;
                for i in 0..self.cells.len() {
                    if !matches!(self.cells[i], EMPTY | BARREN) {
                        self.write(i, EMPTY);
                    }
                }
            } else {
                let mut active = std::mem::take(&mut self.falling);
                active.retain(|&i| {
                    let mut p = self.cells[i];
                    if p == CLEARED {
                        return false;
                    }
                    let retained = is_scorched(p);
                    // A whole tree takes longer to rotate than a snapped limb.
                    // Vary the weight per root without consuming random draws.
                    let speed = if retained {
                        4 + i as u32 % 3
                    } else {
                        FALL_STEP
                    };
                    let step = (frame - last).saturating_mul(speed).min(255) as u8;
                    p[2] = p[2].saturating_add(step);
                    if p[2] == 255 && !retained {
                        let due = self.active_ms + DOWN_MS;
                        self.removals.push_back((due, i));
                        self.write(i, settled(p, due));
                        false
                    } else {
                        self.write(i, p);
                        p[2] < 255
                    }
                });
                self.falling = active;
                if !self.bends.is_empty() {
                    let mut bends = std::mem::take(&mut self.bends);
                    bends.retain(|&i, &mut (start, mut vector, peak)| {
                        if self.cells[i] == CLEARED {
                            return false;
                        }
                        let dt = frame.saturating_sub(start);
                        if dt >= 19 {
                            self.write(i, EMPTY);
                            return false;
                        }
                        // Fast compression, then a slower elastic return.
                        let u = if dt <= 5 {
                            dt as f32 / 5.0
                        } else {
                            (19 - dt) as f32 / 14.0
                        };
                        vector[2] = (f32::from(peak) * u * u * (3.0 - 2.0 * u)).round() as u8;
                        self.write(i, vector);
                        true
                    });
                    self.bends = bends;
                }
                self.vehicles.retain(|_, (tick, _)| *tick == last);
                self.buildings.retain(|_, (tick, _, _)| *tick == last);
            }
        }
        self.last = Some(frame);
        true
    }

    /// Only seed the cells directly under visible, grounded start units.
    /// A newly revealed or teleported vehicle later in the match must not
    /// make a stationary tree disappear. Never erase a restored fall.
    pub(crate) fn starting_vehicle(&mut self, x: u16, y: u16) {
        if !matches!(self.last, Some(0 | 1))
            || x as usize >= self.width
            || y as usize >= self.height
        {
            return;
        }
        let i = y as usize * self.width + x as usize;
        if self.cells[i] == EMPTY {
            self.write(i, CLEARED);
        }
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
                if (self.cells[i] == EMPTY || self.bends.contains_key(&i))
                    && crosses(x as u16, y as u16)
                {
                    self.bends.remove(&i);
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
        self.bends.remove(&i);
        if !matches!(self.cells[i], CLEARED | BARREN) {
            self.write(i, CLEARED);
        }
    }

    /// Gust front at a real impact. A trunk is always anchored at its
    /// root; the impulse is projected by the same code as a vehicle roll.
    pub(super) fn blast(
        &mut self,
        xy: [i32; 2],
        radius: f32,
        force: f32,
        frame: u32,
        wave: VegetationWave,
        dry: impl Fn(u16, u16) -> bool,
    ) {
        let travel = wave.frames;
        // A pressure front may extend far beyond the crater. Preserve the
        // original force-derived reach unless the author specified a radius.
        let reach = wave.radius.unwrap_or(radius * (0.65 + 1.12 * force)) * 256.;
        let [cx, cy] = xy.map(|v| v.div_euclid(256));
        let span = (reach / 256.).ceil() as i32;
        for y in (cy - span).max(0)..=(cy + span).min(self.height as i32 - 1) {
            for x in (cx - span).max(0)..=(cx + span).min(self.width as i32 - 1) {
                let i = y as usize * self.width + x as usize;
                if self.cells[i] != EMPTY && !self.bends.contains_key(&i) {
                    continue;
                }
                let d = [x * 256 + 128 - xy[0], y * 256 + 128 - xy[1]];
                let distance = (d[0] as f32).hypot(d[1] as f32);
                let strength = force * (1. - distance / reach.max(1.)).max(0.);
                let resist = 0.29 + (((i as u32).wrapping_mul(2654435761) >> 24) as f32) * 0.00093;
                if strength < (if travel == 0 { resist } else { 0.045 }) || !dry(x as u16, y as u16)
                {
                    continue;
                }
                let away = if d == [0; 2] {
                    if i % 2 == 0 { [2, -1] } else { [-1, -2] }
                } else {
                    d
                };
                let vector = if wave.charred_timber && strength >= resist {
                    // Normal vectors have radius 127. The shader normalises the
                    // direction either way. A shorter vector also carries the
                    // heat dose without another texture or per-frame traffic.
                    let heat = ((strength - 0.34) * 2.25).clamp(0., 1.);
                    scaled_direction(away, 94. - 38. * heat)
                } else {
                    direction(away)
                };
                if travel == 0 {
                    self.bends.remove(&i);
                    self.write(i, vector);
                    self.falling.push(i);
                } else if self.fronts.len() < 32768 {
                    let delay = (distance / reach.max(1.) * f32::from(travel)).round() as u32;
                    let peak = if strength >= resist {
                        255
                    } else {
                        (strength / resist * 74.).ceil() as u8
                    };
                    let event = self
                        .fronts
                        .entry((frame.saturating_add(delay), i))
                        .or_insert((vector, peak));
                    if peak > event.1 {
                        *event = (vector, peak);
                    }
                }
            }
        }
    }

    /// Resolve again on contact, as a foundation, a vehicle, visibility
    /// or a stronger impulse may have changed since the originating hit.
    pub(crate) fn advance_front(&mut self, frame: u32, visible: impl Fn(u16, u16) -> bool) {
        while let Some((&(due, i), _)) = self.fronts.first_key_value() {
            if due > frame {
                break;
            }
            let (_, (vector, peak)) = self.fronts.pop_first().unwrap();
            if !visible((i % self.width) as u16, (i / self.width) as u16)
                || (self.cells[i] != EMPTY && !self.bends.contains_key(&i))
            {
                continue;
            }
            if peak == 255 {
                self.bends.remove(&i);
                self.write(i, vector);
                self.falling.push(i);
            } else if self.bends.len() < 8192 && self.bends.get(&i).is_none_or(|v| peak >= v.2) {
                self.bends.insert(i, (frame, vector, peak));
                self.write(i, vector);
            }
        }
    }

    pub(super) fn tree_response(&self) -> [usize; 3] {
        let mut counts = [0; 3];
        for &i in &self.planted {
            let pixel = self.cells[i];
            if self.bends.contains_key(&i) {
                counts[2] += 1;
            } else if is_scorched(pixel) {
                counts[usize::from(pixel[2] == 255)] += 1;
            }
        }
        counts
    }

    pub(crate) fn front_counts(&self) -> [usize; 3] {
        [self.fronts.len(), self.falling.len(), self.bends.len()]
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

/// Keep these bounds in lockstep with the vertex shader in canopy.wgsl.
/// EMPTY, BARREN and CLEARED have both channels zero, outside the band.
fn is_scorched([r, g, _, _]: Pixel) -> bool {
    let x = i32::from(r) - 128;
    let y = i32::from(g) - 128;
    (52 * 52..=98 * 98).contains(&(x * x + y * y))
}

fn direction(delta: [i32; 2]) -> Pixel {
    scaled_direction(delta, 127.)
}

fn scaled_direction([x, y]: [i32; 2], radius: f32) -> Pixel {
    // Rotate lepton coordinates into the game's isometric right / near
    // axes. The vertex shader projects the near axis at half width.
    let [right, near] = [(x - y) as f32, (x + y) as f32];
    let scale = radius / right.hypot(near);
    let channel = |v: f32| (128. + v * scale).round() as u8;
    [channel(right), channel(near), 0, 0]
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    fn patch() -> GroundCover {
        GroundCover::new([6, 6], &[0, 4, 128, 128].repeat(36), &[])
    }
    #[test]
    fn scorched_trunks_keep_their_roots_after_settling_and_restore() {
        let mut c = patch();
        let wave = VegetationWave {
            frames: 35,
            charred_timber: true,
            ..Default::default()
        };
        c.advance_clock(0);
        c.begin(0);
        c.blast([384, 384], 2., 1., 0, wave, |_, y| y == 1);
        c.begin(10);
        c.advance_front(10, |x, _| x != 0);
        assert_eq!(c.cells[6], EMPTY);
        assert!(is_scorched(c.cells[8]));
        assert_eq!(c.cells[8][2], 0);
        assert!(c.cells[8][0] > 128 && c.cells[8][1] > 128);
        c.begin(27);
        assert!((68..=102).contains(&c.cells[8][2]));
        c.advance_front(30, |_, _| true);
        assert!(!is_scorched(c.cells[10]));
        assert!(c.bends.contains_key(&10));
        let mut b = GroundCover::new([6, 6], &[0, 4, 128, 128].repeat(36), &c.snapshot());
        assert_ne!(b.cells[8], EMPTY);
        b.begin(27);
        b.begin(115);
        b.advance_clock(0);
        b.advance_clock(60_000);
        assert_eq!(b.cells[8][2..], [255, 0]);
        assert!(b.removals.is_empty());
        let mut d = GroundCover::new([6, 6], &[0, 4, 128, 128].repeat(36), &b.snapshot());
        assert!(!d.toppling());
        assert!(d.needs_fall_margin());
        assert_eq!(b.cells[8], d.cells[8]);
        d.clear_root(2, 1);
        assert_eq!(d.cells[8], CLEARED);
    }

    #[test]
    fn probe_counts_only_final_named_sites_and_reserves_space_for_downed_trees() {
        let mut habitat = [0, 4, 128, 128].repeat(36);
        // Adjacent grass and authored crown receive identical pressure.
        habitat[8 * 4 + 1] = crate::map::landscape::Tree::HABITAT_START;
        let mut cover = GroundCover::new([6, 6], &habitat, &[]);
        assert_eq!(cover.tree_response(), [0; 3]);
        cover.begin(2);
        let impulse = VegetationWave {
            frames: 0,
            radius: Some(3.),
            charred_timber: true,
        };
        cover.blast([384, 384], 0.1, 1., 2, impulse, |_, y| y == 1);
        assert!(is_scorched(cover.cells[7]));
        assert_eq!(cover.tree_response(), [1, 0, 0]);
        cover.begin(85);
        assert_eq!(cover.tree_response(), [0, 1, 0]);
        let mut copy = GroundCover::new([6, 6], &habitat, &cover.snapshot());
        assert!(copy.needs_fall_margin());
        assert_eq!(copy.tree_response(), [0, 1, 0]);
        for x in 0..6 {
            copy.clear_root(x, 1);
        }
        assert_eq!(copy.tree_response(), [0; 3]);
        assert!(!copy.needs_fall_margin());
        cover.begin(0);
        assert_eq!(cover.tree_response(), [0; 3]);
        assert!(!cover.needs_fall_margin());
    }

    #[test]
    fn timber_and_ordinary_direction_bands_never_overlap() {
        assert!(
            [EMPTY, CLEARED, BARREN]
                .into_iter()
                .all(|p| !is_scorched(p))
        );
        for dx in -16..=16 {
            for dy in -16..=16 {
                let d = [dx, dy];
                if d == [0; 2] {
                    continue;
                }
                let p = direction(d);
                assert!(!is_scorched(p));
                for radius in [56., 71., 94.] {
                    let q = scaled_direction(d, radius);
                    assert!(is_scorched(q));
                    let a = p[..2].iter().map(|&v| f32::from(v) - 128.);
                    let b = q[..2].iter().map(|&v| f32::from(v) - 128.);
                    let dot: f32 = a.zip(b).map(|(x, y)| x * y).sum();
                    assert!(dot > 0.975 * 127. * radius);
                }
            }
        }
    }

    #[test]
    fn pressure_front_delays_falls_and_returns_weak_roots() {
        let mut c = patch();
        c.begin(1);
        c.blast(
            [384, 384],
            2.,
            1.,
            2,
            VegetationWave {
                frames: 35,
                ..Default::default()
            },
            |_, y| y == 1,
        );
        c.begin(2);
        c.advance_front(2, |_, _| true);
        assert_ne!(c.cells[7], EMPTY);
        assert_eq!(c.cells[8], EMPTY);
        c.begin(12);
        c.advance_front(12, |x, _| x != 0);
        assert_eq!(c.cells[6], EMPTY);
        assert_eq!(c.cells[8], direction([256, 0]));
        c.clear_root(3, 1);
        c.begin(32);
        c.advance_front(32, |_, _| true);
        assert_eq!(c.cells[9], CLEARED);
        assert!(c.bends.contains_key(&10));
        c.begin(37);
        assert!(c.cells[10][2] > 0 && c.cells[10][2] < 80);
        assert!(!c.snapshot().iter().any(|[i, _]| *i == 10));
        c.begin(52);
        assert_eq!(c.cells[10], EMPTY);
        assert!(c.bends.is_empty());
        c.blast(
            [384, 384],
            2.,
            1.,
            54,
            VegetationWave {
                frames: 20,
                ..Default::default()
            },
            |_, _| true,
        );
        c.begin(0);
        assert!(c.fronts.is_empty());
    }
    fn move_to(c: &mut GroundCover, frame: u32, pos: [i32; 2]) {
        assert!(c.begin(frame));
        c.vehicle(7, pos, |_, _| true);
    }

    #[test]
    fn only_the_initial_lean_blends_two_projections() {
        let mut c = patch();
        move_to(&mut c, 1, [384, 384]);
        move_to(&mut c, 2, [640, 384]);
        assert!(!c.transferring_print());
        for frame in 3..=17 {
            c.begin(frame);
            assert_eq!(c.transferring_print(), frame <= 6);
            assert_eq!(c.toppling(), frame < 17);
        }
        let mut erased = patch();
        move_to(&mut erased, 1, [384, 384]);
        move_to(&mut erased, 2, [640, 384]);
        erased.begin(3);
        assert!(erased.transferring_print());
        erased.build(8, [1, 1], 4, [(0, 0), (1, 0)].into_iter());
        assert!(!erased.transferring_print());
    }

    #[test]
    fn planted_rows_fall_with_traffic_and_foundations_clear_the_same_roots() {
        use crate::map::landscape::Tree;
        for id in Tree::HABITAT_START..=Tree::HABITAT_END {
            let mut c = GroundCover::new([6, 6], &[100, id, 128, 128].repeat(36), &[]);
            move_to(&mut c, 1, [384, 384]);
            move_to(&mut c, 2, [640, 384]);
            assert_eq!(c.cells[8], direction([1, 0]));
            c.build(8, [2, 1], 4, [(0, 0), (1, 0)].into_iter());
            assert_eq!(&c.cells[8..10], &[CLEARED, CLEARED]);
            c.begin(20);
            assert_eq!(c.cells[8], CLEARED);
        }
    }

    #[test]
    fn blast_only_fells_observed_dry_roots_and_preserves_building_holes() {
        let mut c = patch();
        c.begin(1);
        c.build(7, [3, 2], 8, [(0, 0)].into_iter());
        c.blast([640, 640], 2.1, 1., 0, VegetationWave::default(), |x, _| {
            x != 1
        });
        assert_eq!(c.cells[13], EMPTY);
        assert_eq!(c.cells[15], CLEARED);
        assert_ne!(c.cells[14], EMPTY);
        assert_eq!(&c.cells[20][..2], &direction([0, 256])[..2]);
        c.begin(16);
        c.advance_clock(0);
        c.advance_clock(10005);
        assert_eq!(c.cells[20], CLEARED);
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
        assert_eq!(c.cells[8], settled(first, DOWN_MS));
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
    fn opening_vehicle_leaves_the_neighbouring_trees_and_saved_falls_alone() {
        let mut c = patch();
        assert!(c.begin(0));
        c.starting_vehicle(1, 1);
        c.starting_vehicle(6, 0);
        c.starting_vehicle(1, 1);
        assert_eq!(c.cells[7], CLEARED);
        assert_eq!(c.snapshot().len(), 1);
        assert_eq!(c.cells[8], EMPTY);
        c.vehicle(7, [384, 384], |_, _| true);
        move_to(&mut c, 1, [640, 384]);
        assert_eq!(c.falling, [8]);
        c.starting_vehicle(2, 1);
        assert_eq!(c.cells[8], direction([1, 0]));
        c.begin(23);
        c.starting_vehicle(3, 1);
        assert_eq!(c.cells[9], EMPTY);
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
        assert_eq!(copy.cells[0], settled(direction([1, 0]), DOWN_MS));
    }

    #[test]
    fn removal_is_ten_active_seconds_after_settling_with_no_redraw_or_rearming() {
        let mut c = patch();
        c.advance_clock(500);
        move_to(&mut c, 1, [10, 10]);
        move_to(&mut c, 2, [20, 10]);
        // Even an unusually slow fall gets its full lifetime once settled.
        c.advance_clock(15_500);
        c.begin(16);
        assert_eq!(c.cells[0][2], 238);
        assert!(c.removals.is_empty());
        c.advance_clock(16_000);
        move_to(&mut c, 17, [25, 10]);
        let full = settled(direction([1, 0]), 25_500);
        assert_eq!(c.cells[0], full);
        assert_eq!(c.removals.len(), 1);
        c.dirty.fill(None);
        let down = c.snapshot();
        for _ in 0..30 {
            c.advance_clock(16_000);
            assert!(!c.begin(17));
        }
        assert_eq!(c.snapshot(), down);
        c.advance_clock(25_999);
        move_to(&mut c, 18, [40, 10]);
        assert_eq!(c.removals.len(), 1);
        assert_eq!(c.cells[0], full);
        assert!(c.dirty.iter().all(Option::is_none));
        c.advance_clock(26_000);
        move_to(&mut c, 19, [50, 10]);
        assert_eq!(c.cells[0], CLEARED);
        assert!(c.removals.is_empty());
        assert_eq!(c.dirty[0].take(), Some([0..1, 0..1]));
        c.advance_clock(100_000);
        move_to(&mut c, 20, [60, 10]);
        assert!(c.falling.is_empty());
        assert!(c.dirty.iter().all(Option::is_none));
    }

    #[test]
    fn fade_deadline_wraps_on_gpu_and_round_trips_during_the_last_second() {
        let remaining = |c: &GroundCover| {
            let [_, _, lo, tag] = c.cells[0];
            let due = u16::from_le_bytes([lo, tag - 1]) as u32;
            let [now, fade, window, _] = c.clock_uniform();
            assert_eq!(fade, 1000.);
            (due + window as u32 - now as u32) % window as u32
        };
        let mut c = patch();
        c.advance_clock(0);
        c.advance_clock(23_200);
        move_to(&mut c, 1, [8, 8]);
        move_to(&mut c, 2, [9, 8]);
        c.begin(17);
        assert_eq!(remaining(&c), 10_000);
        let texture = c.cells[0];
        c.dirty.fill(None);
        for (time, left) in [(32_200, 1_000), (32_700, 500), (32_800, 400)] {
            c.advance_clock(time);
            assert_eq!(remaining(&c), left);
            assert_eq!(c.cells[0], texture);
            assert!(c.dirty.iter().all(Option::is_none));
        }
        let mut copy = GroundCover::new([6, 6], &[0, 4, 0, 0].repeat(36), &c.snapshot());
        assert_eq!(copy.snapshot(), c.snapshot());
        copy.advance_clock(2_000_000);
        assert_eq!(remaining(&copy), 400);
        copy.advance_clock(2_000_400);
        assert_eq!(copy.cells[0], CLEARED);
        c.build(49, [0, 0], 1, [(0, 0)].into_iter());
        assert_eq!(c.cells[0], CLEARED);
        assert_eq!(c.snapshot(), copy.snapshot());
    }

    #[test]
    fn recovery_keeps_staggered_deadlines_and_construction_wins_immediately() {
        let mut c = patch();
        c.advance_clock(16_000);
        move_to(&mut c, 1, [1, 1]);
        move_to(&mut c, 2, [2, 1]);
        c.begin(17);
        c.advance_clock(18_000);
        move_to(&mut c, 18, [257, 1]);
        move_to(&mut c, 19, [513, 1]);
        c.begin(34);
        c.advance_clock(22_000);
        c.build(10, [2, 0], 1, [(0, 0)].into_iter());
        let mut records = c.snapshot();
        assert_eq!(records.len(), 3);
        records.reverse();
        let mut restored = GroundCover::new([6, 6], &[0, 4, 0, 0].repeat(36), &records);
        assert_eq!(restored.removals.len(), 2);
        assert_eq!(restored.cells[2], CLEARED);
        restored.advance_clock(230_000);
        restored.advance_clock(233_999);
        assert_eq!(restored.cells[0], settled(direction([1, 0]), 4_000));
        restored.advance_clock(234_000);
        assert_eq!(restored.cells[0], CLEARED);
        assert_eq!(restored.cells[1], settled(direction([1, 0]), 6_000));
        restored.advance_clock(236_000);
        assert!(restored.removals.is_empty());
        assert_eq!(restored.cells[..3], [CLEARED; 3]);
        // The queued expiration of a built-over cell cannot dirty it again.
        c.dirty.fill(None);
        c.advance_clock(28_000);
        assert_eq!(c.dirty[0], Some([0..2, 0..1]));
        assert_eq!(restored.snapshot(), c.snapshot());
    }

    #[test]
    fn interval_survives_counter_wrap_and_frame_rewind_drops_old_deadlines() {
        let mut c = patch();
        c.advance_clock(u32::MAX - 999);
        move_to(&mut c, 1, [10, 10]);
        move_to(&mut c, 2, [20, 10]);
        c.begin(17);
        c.advance_clock(8_999);
        assert_eq!(c.cells[0], settled(direction([1, 0]), DOWN_MS));
        c.advance_clock(9_000);
        assert_eq!(c.cells[0], CLEARED);
        move_to(&mut c, 18, [10, 257]);
        move_to(&mut c, 19, [11, 257]);
        c.begin(34);
        assert_eq!(c.removals.len(), 1);
        c.begin(1);
        assert!(c.removals.is_empty());
        c.advance_clock(60_000);
        assert!(c.snapshot().is_empty());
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
        c.advance_clock(500);
        c.begin(45);
        c.flush(&gpu.queue, &field);
        let encoded = settled(direction([0, 1]), DOWN_MS);
        assert_eq!(inspect(4, 1023, 1023), encoded);
        c.advance_clock(10_000);
        assert_eq!(c.clock_uniform(), [9500., 1000., 32768., 0.]);
        assert!(c.dirty.iter().all(Option::is_none));
        assert_eq!(inspect(4, 1023, 1023), encoded);
        c.advance_clock(10_499);
        assert!(c.dirty.iter().all(Option::is_none));
        c.advance_clock(10_500);
        c.flush(&gpu.queue, &field);
        assert_eq!(inspect(4, 1023, 1023), CLEARED);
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
