//! Optional detail paging. A manifest without detail creates no worker.
//! The render thread never decompresses or waits. A miss is the base atlas
//! at the same time and pivot, not a stale frame or a hidden object.
use super::{BindingResource, Book, GpuContext, Plan, TextureFormat, bind, blank};
use oreo_fx::{Detail, Image, MAX_RESIDENT_PAGES as CAP, Page};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};

type Key = (usize, usize); // material index and page
struct Clip {
    spec: Detail,
    base: wgpu::TextureView,
    pages: Vec<Page>,
}
struct Ready {
    binding: wgpu::BindGroup,
    bytes: usize,
}
struct Worker {
    jobs: SyncSender<(Key, Page)>,
    done: Receiver<(Key, Option<Image>)>,
}

impl Worker {
    fn new() -> Option<Self> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let (jobs, recv) = mpsc::sync_channel::<(Key, Page)>(CAP);
        let (send, done) = mpsc::sync_channel(CAP);
        std::thread::Builder::new()
            .name("battle-fx-page".into())
            .spawn(move || {
                while let Ok((key, p)) = recv.recv() {
                    let decoded = match p.decode() {
                        Ok(image) => Some(image),
                        Err(e) => {
                            log::warn!("BattleFX optional page {key:?} could not decode: {e:#}");
                            None
                        }
                    };
                    if send.send((key, decoded)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { jobs, done })
    }
}

pub(super) struct Stream {
    layout: wgpu::BindGroupLayout,
    clips: BTreeMap<usize, Clip>,
    worker: Option<Worker>,
    pending: BTreeSet<Key>,
    bad: BTreeSet<Key>,
    ready: BTreeMap<Key, Ready>,
    chosen: Vec<Option<Key>>,
    uploaded: u64,
    gpu_failures: u32,
    hits: u64,
    misses: u64,
    active: usize,
    plain: usize,
    peak: usize,
}
fn request(keys: &mut Vec<Key>, key: Key) {
    if keys.len() < CAP && !keys.contains(&key) {
        keys.push(key);
    }
}

impl Stream {
    pub fn create(
        book: &Book,
        layout: &wgpu::BindGroupLayout,
        art: &BTreeMap<&String, wgpu::TextureView>,
    ) -> Option<Self> {
        if book.pages.is_empty() {
            return None;
        }
        let mut clips = BTreeMap::new();
        for (n, m) in book.manifest.materials.values().enumerate() {
            if let Some(d) = &m.detail {
                clips.insert(
                    n,
                    Clip {
                        spec: d.clone(),
                        base: art.get(m.texture.as_ref()?)?.clone(),
                        pages: d.pages.iter().map(|p| book.pages[p].clone()).collect(),
                    },
                );
            }
        }
        Some(Self {
            layout: layout.clone(),
            clips,
            worker: Worker::new(),
            pending: BTreeSet::new(),
            bad: BTreeSet::new(),
            ready: BTreeMap::new(),
            chosen: Vec::new(),
            uploaded: 0,
            gpu_failures: 0,
            hits: 0,
            misses: 0,
            active: 0,
            plain: 0,
            peak: 0,
        })
    }
    fn resident(&self) -> usize {
        self.ready.values().map(|r| r.bytes).sum()
    }
    pub fn stats(&self) -> serde_json::Value {
        serde_json::json!({"residentPages":self.ready.len(),"residentBytes":self.resident(),
            "peakBytes":self.peak,"requested":self.pending.len(),"uploads":self.uploaded,
            "active":self.active,"base":self.plain,"hits":self.hits,"misses":self.misses,
            "decodeErrors":self.bad.len(),"gpuErrors":self.gpu_failures,"worker":self.worker.is_some()})
    }
    pub fn choice(&self, i: usize) -> Option<Key> {
        self.chosen.get(i).copied().flatten()
    }
    pub fn binding(&self, i: usize) -> Option<&wgpu::BindGroup> {
        Some(&self.ready.get(&self.choice(i)?)?.binding)
    }
    fn receive(&mut self, gpu: &GpuContext, want: &[Key]) {
        // Limit uploads as well as resident textures. Already queued work
        // that the camera no longer needs is discarded without a GPU copy.
        let Some(worker) = self.worker.as_ref() else {
            return;
        };
        for _ in 0..CAP {
            let (key, image) = match worker.done.try_recv() {
                Ok(next) => next,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.pending.clear();
                    break;
                }
            };
            self.pending.remove(&key);
            let Some(image) = image else {
                self.bad.insert(key);
                continue;
            };
            if !want.contains(&key) || self.ready.contains_key(&key) {
                continue;
            }
            let device = gpu.device();
            let limit = device.limits().max_texture_dimension_2d;
            if image.width > limit || image.height > limit {
                self.bad.insert(key);
                continue;
            }
            if self.ready.len() >= CAP {
                let Some(old) = self.ready.keys().copied().find(|k| !want.contains(k)) else {
                    continue;
                };
                self.ready.remove(&old);
            }
            let binding = super::allocate(device, "enhancement page", || {
                let view = blank(device, TextureFormat::Rgba8Unorm, image.width, image.height);
                gpu.queue().write_texture(
                    view.texture().as_image_copy(),
                    &image.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * image.width),
                        rows_per_image: None,
                    },
                    view.texture().size(),
                );
                bind(
                    device,
                    &self.layout,
                    &[
                        BindingResource::TextureView(&self.clips[&key.0].base),
                        BindingResource::TextureView(&view),
                    ],
                )
            });
            let binding = match binding {
                Ok(group) => group,
                Err(error) => {
                    // Stop uploading on this device. The preloaded atlases
                    // are complete and the clip can finish with them alone.
                    log::warn!("BattleFX disabling page streaming: {error:#}");
                    self.gpu_failures += 1;
                    self.worker = None;
                    self.ready.clear();
                    self.pending.clear();
                    break;
                }
            };
            self.ready.insert(
                key,
                Ready {
                    binding,
                    bytes: image.rgba.len(),
                },
            );
            self.peak = self.peak.max(self.resident());
            self.uploaded += 1;
            break;
        }
    }
    pub fn prepare(&mut self, gpu: &GpuContext, plan: &mut Plan, quality: u8) {
        self.active = 0;
        self.plain = 0;
        self.chosen.clear();
        if quality < 2 {
            self.ready.clear();
            self.receive(gpu, &[]);
            return;
        }
        let mut keys = Vec::with_capacity(CAP);
        // Prefer the largest projected screen areas. Ranking is bounded by
        // the project's 96 files and the renderer's instance budget.
        let mut sizes = BTreeMap::<Key, u32>::new();
        for draw in &plan.draws {
            if let Some(clip) = self.clips.get(&draw.material) {
                let a = draw.quad.art;
                let key = (draw.material, clip.spec.address(a[3], a[2] as u32).0);
                let area = (draw.quad.area[2] * draw.quad.area[3]) as u32;
                if area >= 1024 && !self.bad.contains(&key) {
                    let prev = sizes.entry(key).or_default();
                    *prev = (*prev).max(area);
                }
            }
        }
        let mut ordered: Vec<_> = sizes.into_iter().collect();
        ordered.sort_unstable_by_key(|&(k, s)| (std::cmp::Reverse(s), k));
        for &(key, _) in &ordered {
            request(&mut keys, key);
        }
        for &((i, n), _) in ordered.iter().take(CAP) {
            let k = (i, n + 1);
            if n + 1 < self.clips[&i].pages.len() && !self.bad.contains(&k) {
                request(&mut keys, k);
            }
        }
        // Warm up the beginnings of clips while idle, without waiting
        // for the first explosion or looking at any hidden game objects.
        for &i in self.clips.keys() {
            if !self.bad.contains(&(i, 0)) {
                request(&mut keys, (i, 0));
            }
        }
        self.receive(gpu, &keys);
        if let Some(worker) = &self.worker {
            for &key in &keys {
                if self.pending.len() >= CAP {
                    break;
                }
                if self.bad.contains(&key)
                    || self.ready.contains_key(&key)
                    || self.pending.contains(&key)
                {
                    continue;
                }
                let page = self.clips[&key.0].pages[key.1].clone();
                match worker.jobs.try_send((key, page)) {
                    Ok(()) => {
                        self.pending.insert(key);
                    }
                    Err(TrySendError::Full(_)) => break,
                    Err(TrySendError::Disconnected(_)) => {
                        self.worker = None;
                        self.pending.clear();
                        break;
                    }
                }
            }
        }
        let mut prior = None;
        for d in &mut plan.draws {
            let mut selected = None;
            if let Some(clip) = self.clips.get(&d.material) {
                let q = &mut d.quad;
                let (n, local) = clip.spec.address(q.art[3], q.art[2] as u32);
                let key = (d.material, n);
                if q.area[2] * q.area[3] >= 1024. && self.ready.contains_key(&key) {
                    selected = Some(key);
                    let [w, h] = clip.spec.atlas;
                    q.extra[2] = (w + 512 * h) as f32;
                    q.extra[3] = local;
                    self.active += 1;
                } else if q.area[2] * q.area[3] >= 1024. {
                    self.plain += 1;
                }
            }
            let batch = (d.stage, d.phase, d.material);
            if prior == Some(batch) && self.chosen.last() != Some(&selected) {
                plan.batches += 1;
            }
            prior = Some(batch);
            self.chosen.push(selected);
        }
        self.hits += self.active as u64;
        self.misses += self.plain as u64;
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn page_work_is_capped_and_shared_across_instances() {
        let mut keys = vec![];
        for i in 0..128 {
            request(&mut keys, (1, i / 3));
        }
        assert_eq!(keys, vec![(1, 0), (1, 1), (1, 2), (1, 3)]);
    }
}
