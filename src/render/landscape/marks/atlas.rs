//! Software virtual texture. Only painted pages occupy slots. The CPU
//! history is authoritative, so resizing does not require a GPU readback.
use super::{History, PAGE};

type Key = [u32; 2];
const SHRINK_AFTER: u32 = 135;

struct Slots {
    width: u32,
    entries: Vec<[u8; 4]>,
    free: Vec<[u8; 2]>,
    rows: std::ops::Range<u32>,
}

impl Slots {
    fn new([w, h]: Key, capacity: u32) -> Self {
        let [cols, _] = shape(capacity);
        Self {
            width: w,
            entries: vec![[0; 4]; (w * h) as usize],
            free: (0..capacity)
                .rev()
                .map(|i| [(i % cols) as u8, (i / cols) as u8])
                .collect(),
            rows: h..h,
        }
    }

    fn location(&self, [x, y]: Key) -> Key {
        let [u, v, active, _] = self.entries[(y * self.width + x) as usize];
        debug_assert_ne!(active, 0);
        [u.into(), v.into()]
    }

    fn assign(&mut self, [x, y]: Key, active: bool) -> Option<Key> {
        let entry = &mut self.entries[(y * self.width + x) as usize];
        let [a, b, present, _] = *entry;
        if (present != 0) != active {
            *entry = if active {
                let [u, v] = self
                    .free
                    .pop()
                    .expect("atlas capacity checked before assigning pages");
                [u, v, 255, 0]
            } else {
                self.free.push([a, b]);
                [0; 4]
            };
            if self.rows.is_empty() {
                self.rows = y..y + 1;
            } else {
                self.rows.start = self.rows.start.min(y);
                self.rows.end = self.rows.end.max(y + 1);
            }
        }
        active.then_some([u32::from(entry[0]), u32::from(entry[1])])
    }
}

// Power-of-two rectangles double in area, not in both dimensions.
fn shape(capacity: u32) -> Key {
    if capacity == 0 {
        return [1, 1];
    }
    let height = 1 << (capacity.ilog2() / 2);
    [capacity / height, height]
}

#[derive(Default)]
struct Budget {
    capacity: u32,
    low_since: Option<u32>,
}

impl Budget {
    fn resize(&mut self, used: u32, frame: u32) -> bool {
        let wanted = if used == 0 {
            0
        } else {
            used.next_power_of_two().max(16)
        };
        if wanted < self.capacity && used <= self.capacity / 4 {
            let start = *self.low_since.get_or_insert(frame);
            if frame.saturating_sub(start) < SHRINK_AFTER {
                return false;
            }
        } else if wanted <= self.capacity {
            self.low_since = None;
            return false;
        }
        self.capacity = wanted;
        self.low_since = None;
        true
    }
}

fn texture(device: &wgpu::Device, label: &str, [width, height]: Key) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn upload(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    [x, y]: Key,
    [width, height]: Key,
    data: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

pub(in crate::render::landscape) struct Atlas {
    device: wgpu::Device,
    table: wgpu::Texture,
    ink: wgpu::Texture,
    detail: Option<wgpu::Texture>,
    empty: wgpu::Texture,
    slots: Slots,
    budget: Budget,
    band: Vec<u8>,
}

impl Atlas {
    pub(in crate::render::landscape) fn new(device: &wgpu::Device, history: &mut History) -> Self {
        // WebGL adapters may expose less than 8192. Bound physical ink
        // storage without restricting the virtual terrain dimensions.
        let side = (device.limits().max_texture_dimension_2d / PAGE).min(256);
        history.limit = (1usize << side.ilog2()).pow(2);
        let dummy = texture(device, "Empty landscape marks", [1, 1]);
        Self {
            device: device.clone(),
            table: dummy.clone(),
            empty: dummy.clone(),
            ink: dummy,
            detail: None,
            slots: Slots::new([0, 0], 0),
            budget: Budget::default(),
            band: Vec::new(),
        }
    }

    pub(in crate::render::landscape) fn views(&self) -> [wgpu::TextureView; 2] {
        [&self.ink, &self.table].map(|t| t.create_view(&Default::default()))
    }

    pub(in crate::render::landscape) fn detail(&self) -> wgpu::TextureView {
        // The disabled view must be 1x1, including on tracks-only frames.
        self.detail
            .as_ref()
            .unwrap_or(&self.empty)
            .create_view(&Default::default())
    }

    pub(in crate::render::landscape) fn bytes(&self) -> u64 {
        if self.budget.capacity == 0 {
            return 4;
        }
        4 * (u64::from(self.ink.width())
            * u64::from(self.ink.height())
            * (1 + u64::from(self.detail.is_some()))
            + self.slots.entries.len() as u64)
    }

    // The caller rebinds only when the physical texture was replaced.
    pub(in crate::render::landscape) fn flush(
        &mut self,
        history: &mut History,
        queue: &wgpu::Queue,
        frame: u32,
    ) -> (u32, bool) {
        // Retire dead pages before matching free slots to new pages. A slot
        // is always rewritten in full, even when its previous owner was dark.
        history.dirty.retain(|&key| {
            if let Some(detail) = history.finish.get(&key) {
                if detail.iter().any(|&v| v != 0) {
                    return true;
                }
                // A track can outlive the last temporary stain on its page.
                // Free the secondary texture when only tread data remains.
                history.finish.remove(&key);
            }
            if history.pages[&key].data.iter().any(|v| *v != 0) {
                return true;
            }
            history.pages.remove(&key);
            history.clocks.remove(&key);
            if self.budget.capacity != 0 {
                self.slots.assign(key, false);
            }
            false
        });
        let changed = self.budget.resize(history.pages.len() as u32, frame);
        let detail_changed = self.detail.is_some() == history.finish.is_empty();
        if changed {
            let count = self.budget.capacity;
            let dims = if count == 0 {
                [0, 0]
            } else {
                history.size.map(|n| n / PAGE)
            };
            self.slots = Slots::new(dims, count);
            let size = if count == 0 {
                [1, 1]
            } else {
                shape(count).map(|n| n * PAGE)
            };
            self.ink = texture(&self.device, "Landscape sparse ink", size);
            self.table = if count == 0 {
                self.ink.clone()
            } else {
                texture(&self.device, "Landscape page table", dims)
            };
            history.dirty.clear();
            history.dirty.extend(history.pages.keys().copied());
            log::debug!(
                "Landscape marks resized: {} active, {count} slots, {} bytes",
                history.pages.len(),
                self.bytes()
            );
        }
        if changed || detail_changed {
            self.detail = (!history.finish.is_empty()).then(|| {
                texture(
                    &self.device,
                    "Surface debris, heat, glaze and disturbed snow",
                    [self.ink.width(), self.ink.height()],
                )
            });
        }
        // Group adjacent *physical* pages, independent of world distance.
        // Long wakes typically refresh every tile in a slot row. One write
        // per run avoids many small driver calls without touching a clean gap.
        for &key in &history.dirty {
            self.slots.assign(key, true);
        }
        let location = |key: &Key| self.slots.location(*key);
        history.dirty.sort_unstable_by_key(|key| {
            let [x, y] = location(key);
            (y, x)
        });
        let mut writes = 0;
        const ROW: usize = PAGE as usize * 4;
        for group in history.dirty.chunk_by(|a, b| {
            let [x, y] = location(a);
            [x + 1, y] == location(b)
        }) {
            let origin = location(&group[0]).map(|v| v * PAGE);
            let pixels = if group.len() == 1 {
                let page = history.pages.get_mut(&group[0]).unwrap();
                page.changed = false;
                page.data.as_slice()
            } else {
                let pitch = ROW * group.len();
                self.band.resize(pitch * PAGE as usize, 0);
                for (i, key) in group.iter().enumerate() {
                    let page = history.pages.get_mut(key).unwrap();
                    page.changed = false;
                    for (src, dst) in page
                        .data
                        .chunks_exact(ROW)
                        .zip(self.band.chunks_exact_mut(pitch))
                    {
                        dst[i * ROW..(i + 1) * ROW].copy_from_slice(src);
                    }
                }
                self.band.as_slice()
            };
            upload(
                queue,
                &self.ink,
                origin,
                [PAGE * group.len() as u32, PAGE],
                pixels,
            );
            writes += 1;
            if let Some(plate) = &self.detail {
                // Empty slots must overwrite stale ash even when reused for ordinary tracks.
                let pitch = ROW * group.len();
                self.band.resize(pitch * PAGE as usize, 0);
                self.band.fill(0);
                for (i, key) in group.iter().enumerate() {
                    if let Some(p) = history.finish.get(key) {
                        for (src, dst) in p.chunks_exact(ROW).zip(self.band.chunks_exact_mut(pitch))
                        {
                            dst[i * ROW..(i + 1) * ROW].copy_from_slice(src);
                        }
                    }
                }
                upload(
                    queue,
                    plate,
                    origin,
                    [PAGE * group.len() as u32, PAGE],
                    &self.band,
                );
                writes += 1;
            }
        }
        history.dirty.clear();
        let rows = &mut self.slots.rows;
        if rows.start < rows.end {
            let w = self.slots.width;
            let data = &self.slots.entries[(rows.start * w) as usize..(rows.end * w) as usize];
            upload(
                queue,
                &self.table,
                [0, rows.start],
                [w, rows.end - rows.start],
                bytemuck::cast_slice(data),
            );
            rows.start = rows.end;
            writes += 1;
        }
        (writes, changed || detail_changed)
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn growth_and_quiet_reclamation() {
        let mut b = Budget::default();
        assert!(!b.resize(0, 0));
        assert!(b.resize(1, 1));
        assert_eq!(shape(b.capacity), [4, 4]);
        assert!(b.resize(17, 2));
        assert_eq!(shape(b.capacity), [8, 4]);
        assert!(!b.resize(0, 3));
        assert!(!b.resize(12, 99));
        assert!(!b.resize(0, 200));
        assert!(b.resize(0, 335));
        assert_eq!(b.capacity, 0);
        assert!(b.resize(65536, 400));
        assert_eq!(shape(b.capacity), [256, 256]);
    }

    #[test]
    fn page_origin_is_valid_and_slots_are_recycled() {
        let mut slots = Slots::new([256, 256], 16);
        assert_eq!(slots.assign([255, 255], true), Some([0, 0]));
        assert_eq!(slots.entries[65535], [0, 0, 255, 0]);
        assert_eq!(slots.assign([255, 255], true), Some([0, 0]));
        assert_eq!(slots.rows, 255..256);
        assert_eq!(slots.assign([255, 255], false), None);
        assert_eq!(slots.entries[65535], [0; 4]);
        assert_eq!(slots.assign([0, 0], true), Some([0, 0]));
        assert_eq!(slots.rows, 0..256);
        assert_eq!(slots.free.len(), 15);
    }
}

#[cfg(all(test, tests_render_a_r))]
mod gpu_tests;
