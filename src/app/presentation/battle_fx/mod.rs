//! A match owns one set of client-only effects. The authoritative simulation
//! never loads these files, receives their handles or advances their clocks.
mod audio;
mod bindings;
mod deferred;
mod frame;
mod tracking;
use tracking::{ObjectKey, Observations, Trail};

use crate::assets::asset_manager::AssetManager;
use crate::render::{
    battle_fx::{Plan, Renderer},
    visual_probe::Coverage,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::{intern::InternedId, world::Simulation};
use anyhow::{Context, Result, ensure};
use oreo_fx::{Book, Command, Event, Lost, MANIFEST, MAX_DOCUMENT, MAX_LIVE};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

type Point = [i32; 3];
type Handle = (usize, u32);

#[derive(Clone, Copy, Debug)]
struct Follow {
    id: u64,
    generation: i32,
    projectile: bool,
}
#[derive(Clone, Copy, Debug, Default)]
struct Pin {
    xyz: Point,
    headings: [u16; 2],
    object: Option<Follow>,
}
impl Pin {
    fn at(xyz: Point) -> Self {
        Self {
            xyz,
            object: None,
            headings: [0; 2],
        }
    }
    fn refresh(&mut self, view: &View<'_>, shield: bool) -> bool {
        let Some(key) = self.object else {
            return true;
        };
        let Some(v) = view
            .sim
            .fx_anchor(view.rules, key.id, view.viewer, view.all)
        else {
            return false;
        };
        if key.generation != v.generation
            || key.projectile != v.projectile
            || (shield && !v.protected)
        {
            return false;
        }
        self.xyz = v.position;
        self.headings = view.headings(key.id, v.position);
        true
    }
}

// Resolve spectator visibility once on the client for both picture and sound.
// Keep the actual viewer ID: local selection cues are private even in a replay.
fn fx_viewer(sim: &Simulation, player: Option<&str>, all: bool) -> (Option<InternedId>, bool) {
    let viewer = player.and_then(|name| sim.interner().get(name));
    let full = all || viewer.is_some_and(|who| sim.session().is_observer_house(who));
    (viewer, full)
}

#[derive(Clone, Copy)]
struct View<'a> {
    sim: &'a Simulation,
    rules: &'a RuleSet,
    viewer: Option<InternedId>,
    hidden: &'a BTreeSet<crate::sim::anim_class::AnimId>,
    all: bool,
}
impl View<'_> {
    fn sees(&self, point: Point) -> bool {
        self.sim.fx_visible(point, self.viewer, self.all)
    }
    fn headings(&self, id: u64, at: Point) -> [u16; 2] {
        let frame = self.sim.session().binary_frame();
        if let Some(e) = self.sim.entities().get(id) {
            let body = crate::app::presentation::render_pose::body_draw_facing(e, frame);
            return [
                body,
                e.barrel_facing.as_ref().map_or(body, |f| f.current(frame)),
            ];
        }
        if let Some(p) = self.sim.projectiles().get(id) {
            let dest = p.launch_target();
            return [crate::util::direction_tables::facing16_from_delta(
                dest.x.saturating_sub(at[0]),
                dest.y.saturating_sub(at[1]),
            ); 2];
        }
        [0; 2]
    }
    fn follow(&self, id: u64) -> Option<Pin> {
        let a = self.sim.fx_anchor(self.rules, id, self.viewer, self.all)?;
        Some(Pin {
            xyz: a.position,
            headings: self.headings(id, a.position),
            object: Some(Follow {
                id,
                generation: a.generation,
                projectile: a.projectile,
            }),
        })
    }
    fn location(&self, cell: Option<[u16; 2]>, wp: Option<u16>) -> Option<Pin> {
        let cell = if let Some(w) = wp {
            let (x, y) = self.sim.session().waypoint_cell(w.into())?;
            [u16::try_from(x).ok()?, u16::try_from(y).ok()?]
        } else {
            cell?
        };
        let xyz = self.sim.fx_cell(cell)?;
        self.sees(xyz).then_some(Pin::at(xyz))
    }
}

#[derive(Clone, Copy)]
struct Native {
    id: u64,
    generation: i32,
    kind: InternedId,
    replace: bool,
}

impl View<'_> {
    /// Only free, visible AnimClass art is eligible. Exclude building
    /// slots and attached status pieces regardless of the requested name.
    fn animation(&self, key: Native) -> Option<Point> {
        let a = self.sim.anim(key.id)?;
        if self.hidden.contains(&key.id)
            || a.native_unique_id() != key.generation
            || a.type_id() != key.kind
            || a.owner_entity().is_some()
            || a.building_slot().is_some()
            || a.is_building_anim()
            || a.hidden_for(self.viewer)
            || (a.is_presentation() && a.presentation_layer().is_none())
        {
            return None;
        }
        let p = self.sim.anim_absolute_coord(key.id)?;
        let xyz = [p.x, p.y, p.z];
        self.sees(xyz).then_some(xyz)
    }
}

#[derive(Clone)]
struct Cast {
    track: Trail,
    object_key: Option<ObjectKey>,
    animation: Option<Native>,
    name: String,
    event: Event,
    handle: Option<Handle>,
    origin: Pin,
    target: Option<Pin>,
    start: u64,
    seed: u32,
    serial: u64,
    duration: u32,
    radius: f32,
    strength: f32,
    parameters: [f32; 8],
    stop: Option<(u64, u32)>,
}
impl Cast {
    fn subject(&self) -> Option<u64> {
        self.target
            .and_then(|p| p.object)
            .or(self.origin.object)
            .map(|o| o.id)
    }
    fn alpha(&self, now: u64) -> f32 {
        match self.stop {
            None => 1.0,
            Some((_, 0)) => 0.0,
            Some((time, span)) => (1.0 - now.saturating_sub(time) as f32 / span as f32).max(0.0),
        }
    }
    fn lost(&mut self, now: u64, e: &oreo_fx::Effect) -> bool {
        if e.on_lost == Lost::Stop || now < self.start {
            return false;
        }
        self.origin.object = None;
        if let Some(p) = &mut self.target {
            p.object = None;
        }
        self.object_key = None;
        if e.on_lost == Lost::Fade || e.cycles == 0 {
            self.stop.get_or_insert((now, 8));
        }
        true
    }
    fn tick(&mut self, now: u64, book: &Book, view: &View<'_>) -> bool {
        let Some(e) = book.manifest.effects.get(&self.name) else {
            return false;
        };
        if self.alpha(now) <= 0.0
            || (e.cycles > 0
                && now.saturating_sub(self.start) >= u64::from(self.duration) * u64::from(e.cycles))
        {
            return false;
        }
        let origin = if let Some(key) = self.animation {
            // Explicitly hidden placement art must never leave a fade or a
            // detached marker, even if a material uses onLost=detach.
            if view.hidden.contains(&key.id) {
                return false;
            }
            if let Some(p) = view.animation(key) {
                self.origin.xyz = p;
                true
            } else {
                self.animation = None;
                false
            }
        } else {
            self.origin.refresh(view, false)
        };
        let target = self
            .target
            .as_mut()
            .is_none_or(|p| p.refresh(view, self.event == Event::Shield));
        (origin && target) || self.lost(now, e)
    }
}

#[derive(Default)]
pub(crate) struct BattleFx {
    deferred_visuals: deferred::DeferredVisuals,
    checked: bool,
    now: u64,
    quality: u8,
    adaptive: bool,
    audio: audio::Cues,
    comfort: Option<[f32; 3]>,
    trace: bool,
    watch: bool,
    recheck: u64,
    last_hash: String,
    revision: u32,
    started: u32,
    book: Option<Arc<Book>>,
    pending: Option<Arc<Book>>,
    renderer: Option<Renderer>,
    failed: bool,
    coverage: Option<Coverage>,
    missing_coverage: u32,
    next: u64,
    casts: Vec<Cast>,
    observations: Observations,
    projectiles: BTreeSet<u64>,
    animations: BTreeMap<u64, (i32, InternedId)>,
    commands: Vec<(usize, serde_json::Value)>,
    plan: Plan,
    dropped: u64,
    rejected: u64,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    terrain: Option<wgpu::TextureView>,
}

fn read(assets: &AssetManager, bytes: &[u8], detail: bool) -> Result<Book> {
    oreo_fx::load_at_quality(bytes, detail, |file, max| {
        assets
            .read_mod_file_bounded(file, max)?
            .with_context(|| format!("missing {file} in selected mod"))
    })
}

/// Discover a newly written flat FX file between catalogue scans only for
/// the opt-in offline watcher. The regular network path always uses the
/// selected asset catalogue. Paths come from the checked document.
fn read_asset(
    assets: &AssetManager,
    name: &str,
    max: usize,
    watch: bool,
) -> Result<Option<Arc<[u8]>>> {
    if watch && let Some(dir) = assets.mod_dir() {
        use std::io::Read;
        ensure!(oreo_fx::identifier(name), "expected a flat asset name");
        let path = dir.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(m) => {
                ensure!(
                    m.is_file() && m.len() <= max as u64,
                    "not a bounded regular file: {name}"
                );
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        m.file_attributes() & 0x400 == 0,
                        "unexpected reparse point: {name}"
                    );
                }
                let mut bytes = Vec::with_capacity(m.len() as usize);
                std::fs::File::open(path)?
                    .take(max as u64 + 1)
                    .read_to_end(&mut bytes)?;
                ensure!(bytes.len() <= max, "oversized {name}");
                return Ok(Some(bytes.into()));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(assets.read_mod_file_bounded(name, max)?)
}

fn watched(
    raw: &[u8],
    last: &mut String,
    mut read: impl FnMut(&str, usize) -> Result<Arc<[u8]>>,
) -> Result<Option<Book>> {
    let manifest = oreo_fx::parse(raw)?;
    let mut stamp = crate::util::sha256::sha256_hex(raw);
    let mut files = BTreeMap::new();
    let mut budget = 128usize << 20;
    for material in manifest.materials.values() {
        for (name, max) in std::iter::once((&material.shader, oreo_fx::MAX_SHADER)).chain(
            material
                .texture
                .iter()
                .chain(&material.auxiliary)
                .chain(material.detail.iter().flat_map(|d| &d.pages))
                .map(|t| (t, oreo_fx::MAX_TEXTURE)),
        ) {
            if files.contains_key(name) {
                continue;
            }
            let bytes = read(name, max.min(budget))?;
            budget = budget
                .checked_sub(bytes.len())
                .context("offline source budget")?;
            stamp.push_str(&crate::util::sha256::sha256_hex(&bytes));
            files.insert(name.clone(), bytes);
        }
    }
    if *last == stamp {
        return Ok(None);
    }
    *last = stamp;
    oreo_fx::load(raw, |name, _| {
        files.remove(name).context("missing staged asset")
    })
    .map(Some)
}

impl BattleFx {
    fn gain(&self, sensitivity: oreo_fx::Sensitivity) -> f32 {
        let levels = self.comfort.unwrap_or([1.; 3]);
        match sensitivity {
            oreo_fx::Sensitivity::None => 1.,
            oreo_fx::Sensitivity::Flash => levels[0],
            oreo_fx::Sensitivity::Shake => levels[1],
            oreo_fx::Sensitivity::Distortion => levels[2],
        }
    }
    fn load(&mut self, assets: Option<&AssetManager>, online: bool) {
        if self.checked && (!self.watch || online || self.now < self.recheck) {
            return;
        }
        if !self.checked {
            self.checked = true;
            if cfg!(target_arch = "wasm32") {
                return;
            }
            self.audio.silent = std::env::var("OREO_FX_AUDIO").as_deref() == Ok("0");
            self.comfort = Some(
                ["OREO_FX_FLASH", "OREO_FX_SHAKE", "OREO_FX_DISTORTION"].map(|k| {
                    std::env::var(k)
                        .ok()
                        .and_then(|v| v.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                        .unwrap_or(1.)
                        .clamp(0., 1.)
                }),
            );
            self.quality = match std::env::var("OREO_FX_QUALITY").as_deref() {
                Ok("off") => return,
                Ok("low") => 0,
                Ok("medium") => 1,
                _ => 2,
            };
            self.adaptive = std::env::var("OREO_FX_QUALITY").as_deref() == Ok("auto");
            self.watch = !online && std::env::var("OREO_FX_WATCH").as_deref() == Ok("1");
            self.trace = std::env::var("OREO_FX_TRACE").as_deref() == Ok("1");
        }
        self.recheck = self.now.saturating_add(15);
        let Some(assets) = assets else {
            return;
        };
        let result = (|| -> Result<()> {
            let Some(raw) = read_asset(assets, MANIFEST, MAX_DOCUMENT, self.watch)? else {
                return Ok(());
            };
            let book = if self.watch {
                let Some(next) = watched(&raw, &mut self.last_hash, |name, max| {
                    read_asset(assets, name, max, true)?
                        .with_context(|| format!("missing {name} in selected mod"))
                })?
                else {
                    return Ok(());
                };
                Arc::new(next)
            } else {
                Arc::new(read(assets, &raw, self.quality >= 2 || self.adaptive)?)
            };
            if self.book.is_some() {
                // Commit the replacement only after wgpu accepts all pipelines.
                self.pending = Some(book);
            } else {
                self.activate(book);
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.warn(&format!("manifest rejected: {e:#}"));
        }
    }

    fn activate(&mut self, book: Arc<Book>) {
        self.revision += 1;
        self.failed = false;
        for reason in &book.detail_fallbacks {
            log::warn!("BattleFX detail unavailable, using base atlas for {reason}");
        }
        log::info!(
            "BattleFX ready revision={} materials={} effects={} quality={} watch={}",
            self.revision,
            book.manifest.materials.len(),
            book.manifest.effects.len(),
            self.quality,
            self.watch
        );
        self.casts
            .retain(|c| book.manifest.effects.contains_key(&c.name));
        // Old casts keep their stamped parameters until they finish. A
        // live projectile must not spawn a duplicate on a shader-only edit.
        if !book
            .manifest
            .bindings
            .iter()
            .any(|b| b.event == Event::Projectile)
        {
            self.projectiles.clear();
        }
        // A changed replacement policy must take effect even if the
        // underlying native animation was already being displayed.
        self.casts.retain(|c| c.animation.is_none());
        self.animations.clear();
        self.observations = Observations::default();
        self.casts.retain(|c| c.event != Event::Object);
        self.book = Some(book);
    }

    fn warn(&mut self, why: &str) {
        self.rejected += 1;
        if self.rejected.is_power_of_two() || self.trace {
            log::warn!("BattleFX rejected {}: {why}", self.rejected);
        }
    }

    pub fn enqueue(&mut self, plugin: usize, commands: Vec<serde_json::Value>) {
        if self.checked && self.book.is_none() {
            return;
        }
        let n = commands
            .len()
            .min(256usize.saturating_sub(self.commands.len()));
        self.dropped += (commands.len() - n) as u64;
        self.commands
            .extend(commands.into_iter().take(n).map(|c| (plugin, c)));
    }

    fn push(&mut self, book: &Book, mut c: Cast) {
        if c.event == Event::Shield && c.subject().is_some() {
            self.casts.retain(|v| {
                !(v.event == c.event && v.subject() == c.subject() && v.name == c.name)
            });
        }
        if self.casts.len() >= MAX_LIVE {
            self.dropped += 1;
            let priority = |x: &Cast| book.manifest.effects[&x.name].priority;
            let Some((index, _)) = self
                .casts
                .iter()
                .enumerate()
                .filter(|(_, v)| priority(v) < priority(&c))
                .min_by_key(|(_, v)| (priority(v), v.serial))
            else {
                return;
            };
            self.casts.remove(index);
        }
        self.next += 1;
        c.serial = self.next;
        if self.trace {
            log::info!(
                "BattleFX cast={} tick={} trigger={:?} effect={} subject={:?} start={} duration={}",
                c.serial,
                self.now,
                c.event,
                c.name,
                c.subject(),
                c.start,
                c.duration
            );
        }
        self.casts.push(c);
    }
}
