use super::*;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::{
    combat::TargetKind,
    world::{SimFireEvent, SimSoundEvent, SurfaceImpact},
};
use oreo_fx::{Anchor, Binding, Op};

// Source selection is private, even if a generic launch binding matches,
// the viewer sees that cell or an observer is allowed to see the whole map.
// The second activation and the two public ChronoFold anchors still pass
// through their ordinary, independent visibility checks.
fn allow_launch(local: bool, kind: Option<SuperWeaponKind>, source_only: bool) -> bool {
    local || (!source_only && kind != Some(SuperWeaponKind::ChronoSphere))
}

fn trigger_matches(b: &Binding, event: Event, name: &str) -> bool {
    b.event == event && b.name.as_ref().is_none_or(|n| n.eq_ignore_ascii_case(name))
}

fn resolve(view: &View<'_>, cmd: &Command) -> Result<(Option<Pin>, Option<Pin>)> {
    let fixed = |p: Point| -> Result<Pin> {
        ensure!(view.sees(p), "point is not visible");
        Ok(Pin::at(p))
    };
    let origin = if let Some(id) = cmd.follow {
        Some(view.follow(id).context("origin unavailable")?)
    } else if let Some(p) = cmd.position {
        Some(fixed(p)?)
    } else if cmd.cell.is_some() || cmd.waypoint.is_some() {
        Some(
            view.location(cmd.cell, cmd.waypoint)
                .context("point unavailable")?,
        )
    } else {
        None
    };
    let target = if let Some(id) = cmd.target {
        Some(view.follow(id).context("target unavailable")?)
    } else if let Some(p) = cmd.destination {
        Some(fixed(p)?)
    } else {
        None
    };
    Ok((origin, target))
}

impl BattleFx {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bind(
        &mut self,
        book: &Book,
        b: &Binding,
        origin: Pin,
        target: Option<Pin>,
        seed: u32,
        handle: Option<Handle>,
    ) {
        let e = &book.manifest.effects[&b.effect];
        let Ok(parameters) = e.values(&b.params) else {
            return;
        };
        self.push(
            book,
            Cast {
                animation: None,
                track: Trail::default(),
                object_key: None,
                name: b.effect.clone(),
                event: b.event,
                handle,
                origin,
                target,
                parameters,
                stop: None,
                serial: 0,
                seed: b.seed.unwrap_or(seed),
                start: self.now + u64::from(b.delay),
                duration: b.duration.unwrap_or(e.duration),
                radius: b.radius.unwrap_or(e.radius),
                strength: b.strength.unwrap_or(e.strength),
            },
        );
    }

    fn emit(
        &mut self,
        book: &Book,
        event: Event,
        name: &str,
        origin: Pin,
        target: Option<Pin>,
        seed: u32,
    ) {
        for b in book
            .manifest
            .bindings
            .iter()
            .filter(|b| trigger_matches(b, event, name))
        {
            self.bind(book, b, origin, target, seed, None);
        }
    }

    fn command(&mut self, book: &Book, view: &View<'_>, plugin: usize, c: Command) -> Result<()> {
        c.validate()?;
        let handle = Some((plugin, c.handle));
        if c.op == Op::Stop {
            for v in self.casts.iter_mut().filter(|v| v.handle == handle) {
                v.stop = Some((self.now, if v.start > self.now { 0 } else { c.fade }));
                v.handle = None;
            }
            return Ok(());
        }
        let (origin, target) = resolve(view, &c)?;
        let name = c.name.as_deref().unwrap_or_default();
        if c.op == Op::Update {
            // Validate all associated branches before modifying any of them.
            for v in self.casts.iter().filter(|v| v.handle == handle) {
                book.manifest.effects[&v.name].values(&c.params)?;
            }
            for v in self.casts.iter_mut().filter(|v| v.handle == handle) {
                if let Some(pin) = origin {
                    v.origin = pin;
                }
                if let Some(pin) = target {
                    v.target = Some(pin);
                }
                if let Some(x) = c.radius {
                    v.radius = x
                }
                if let Some(x) = c.duration {
                    v.duration = x
                }
                if let Some(x) = c.strength {
                    v.strength = x
                }
                if let Some(x) = c.seed {
                    v.seed = x
                }
                for (i, p) in book.manifest.effects[&v.name].parameters.iter().enumerate() {
                    if let Some(x) = c.params.get(&p.name) {
                        v.parameters[i] = *x;
                    }
                }
            }
            return Ok(());
        }
        let seed = c.seed.unwrap_or(c.handle ^ self.now as u32);
        if c.op == Op::Signal {
            let mut branches = Vec::new();
            for b in book
                .manifest
                .bindings
                .iter()
                .filter(|b| trigger_matches(b, Event::Signal, name))
            {
                let mut b = b.clone();
                let e = &book.manifest.effects[&b.effect];
                ensure!(
                    origin.is_some() || e.layers.iter().all(|l| l.anchor == Anchor::Screen),
                    "missing signal origin"
                );
                b.radius = c.radius.or(b.radius);
                b.duration = c.duration.or(b.duration);
                b.strength = c.strength.or(b.strength);
                b.params.extend(c.params.clone());
                e.values(&b.params)?;
                branches.push(b);
            }
            ensure!(!branches.is_empty(), "no signal binding for {name}");
            for b in &branches {
                self.bind(book, b, origin.unwrap_or_default(), target, seed, handle);
            }
        } else {
            let e = book
                .manifest
                .effects
                .get(name)
                .context("unknown material effect")?;
            ensure!(
                origin.is_some() || e.layers.iter().all(|l| l.anchor == Anchor::Screen),
                "missing effect origin"
            );
            let parameters = e.values(&c.params)?;
            self.push(
                book,
                Cast {
                    animation: None,
                    track: Trail::default(),
                    object_key: None,
                    name: name.to_owned(),
                    event: Event::Signal,
                    handle,
                    origin: origin.unwrap_or_default(),
                    target,
                    start: self.now,
                    seed,
                    serial: 0,
                    duration: c.duration.unwrap_or(e.duration),
                    radius: c.radius.unwrap_or(e.radius),
                    strength: c.strength.unwrap_or(e.strength),
                    parameters,
                    stop: None,
                },
            );
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn observe(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        assets: Option<&AssetManager>,
        sounds: &[SimSoundEvent],
        impacts: &[SurfaceImpact],
        fires: &[SimFireEvent],
        player: Option<&str>,
        targeting: bool,
        hidden: &BTreeSet<crate::sim::anim_class::AnimId>,
        all: bool,
        online: bool,
    ) {
        let now = sim.session().tick();
        if now < self.now {
            *self = Self::default();
        }
        self.now = now;
        self.load(assets, online);
        let Some(book) = self.book.clone() else {
            self.commands.clear();
            return;
        };
        if self.failed && !self.watch {
            self.commands.clear();
            return;
        }
        let (viewer, all) = fx_viewer(sim, player, all);
        let view = View {
            sim,
            rules,
            viewer,
            hidden,
            all,
        };
        let names = sim.interner();
        self.casts
            .retain_mut(|c| (c.event != Event::Preview || targeting) && c.tick(now, &book, &view));
        let has = |event| book.manifest.bindings.iter().any(|b| b.event == event);
        if self.started != self.revision {
            self.started = self.revision;
            self.casts.retain(|c| c.event != Event::Start);
            for b in book
                .manifest
                .bindings
                .iter()
                .filter(|b| b.event == Event::Start)
            {
                let origin = if b.waypoint.is_some() || b.cell.is_some() {
                    let Some(p) = view.location(b.cell, b.waypoint) else {
                        continue;
                    };
                    p
                } else {
                    Pin::default()
                };
                self.bind(&book, b, origin, None, now as u32, None);
            }
        }
        for (i, event) in sounds.iter().enumerate() {
            let seed = (now as u32).wrapping_mul(7177) ^ i as u32;
            match *event {
                SimSoundEvent::SuperWeaponLaunched {
                    owner,
                    sw_type,
                    world,
                } if has(Event::Launch) => {
                    let local = view.viewer == Some(owner);
                    let kind = rules.super_weapon(names.resolve(sw_type)).map(|sw| sw.kind);
                    if !allow_launch(
                        local,
                        kind,
                        !local
                            && sim
                                .next_paid_super_weapon_selection(rules, owner, sw_type)
                                .is_some(),
                    ) {
                        continue;
                    }
                    let mut p = [world.x, world.y, world.z];
                    if !view.sees(p) {
                        continue;
                    }
                    if p[2] == 0
                        && let Some(at) = sim.fx_cell([(p[0] >> 8) as u16, (p[1] >> 8) as u16])
                    {
                        p[2] = at[2];
                    }
                    self.emit(
                        &book,
                        Event::Launch,
                        names.resolve(sw_type),
                        Pin::at(p),
                        None,
                        seed,
                    );
                }
                SimSoundEvent::ChronoFold {
                    owner,
                    source,
                    destination,
                } => {
                    let local = view.viewer == Some(owner);
                    if local {
                        self.casts.retain(|c| c.event != Event::Preview);
                    }
                    if let Some(dst) = destination {
                        let a = view.sees(source).then_some(Pin::at(source));
                        let b = view.sees(dst).then_some(Pin::at(dst));
                        if let Some(from) = a {
                            self.emit(&book, Event::Depart, "", from, b, seed);
                        }
                        if let Some(to) = b {
                            self.emit(&book, Event::Arrive, "", to, a, seed);
                        }
                    } else if local && targeting && view.sees(source) {
                        self.emit(&book, Event::Preview, "", Pin::at(source), None, seed);
                    }
                }
                SimSoundEvent::StormFrontStrike { at, .. }
                | SimSoundEvent::BattleContact { at }
                    if view.sees(at) =>
                {
                    self.emit(&book, Event::Strike, "", Pin::at(at), None, seed);
                }
                SimSoundEvent::ShieldApplied {
                    sw_type,
                    center,
                    subject,
                } if has(Event::Shield) => {
                    let Some(to) = view.follow(subject) else {
                        continue;
                    };
                    let from = if view.sees(center) {
                        Pin::at(center)
                    } else {
                        Pin::at(to.xyz)
                    };
                    self.emit(
                        &book,
                        Event::Shield,
                        names.resolve(sw_type),
                        from,
                        Some(to),
                        seed,
                    );
                }
                SimSoundEvent::TransportArrival { subject } if has(Event::Transport) => {
                    let Some(to) = view.follow(subject) else {
                        continue;
                    };
                    self.emit(&book, Event::Transport, "", to, Some(to), seed);
                }
                _ => {}
            }
        }
        if has(Event::Detonate) || has(Event::Weapon) || has(Event::Wreck) {
            for impact in impacts {
                match *impact {
                    SurfaceImpact::Detonation {
                        at,
                        id,
                        weapon,
                        warhead,
                        ..
                    } if view.sees(at) => {
                        self.emit(
                            &book,
                            Event::Detonate,
                            names.resolve(warhead),
                            Pin::at(at),
                            None,
                            id as u32,
                        );
                        if let Some(w) = weapon {
                            self.emit(
                                &book,
                                Event::Weapon,
                                names.resolve(w),
                                Pin::at(at),
                                None,
                                id as u32,
                            );
                        }
                    }
                    SurfaceImpact::Wreck { at, id, kind, .. } if view.sees(at) => {
                        self.emit(
                            &book,
                            Event::Wreck,
                            names.resolve(kind),
                            Pin::at(at),
                            None,
                            id as u32,
                        );
                    }
                    _ => {}
                }
            }
        }
        if has(Event::Fire) {
            for fire in fires {
                let p = fire.fire_coord;
                let Some(attacker) = view.follow(fire.attacker_id) else {
                    continue;
                };
                if !view.sees([p.x, p.y, p.z]) {
                    continue;
                }
                let to = match fire.target {
                    TargetKind::Entity(id) => view.follow(id),
                    TargetKind::Cell(x, y) => view.location(Some([x, y]), None),
                };
                self.emit(
                    &book,
                    Event::Fire,
                    names.resolve(fire.weapon_id),
                    Pin {
                        headings: attacker.headings,
                        ..Pin::at([p.x, p.y, p.z])
                    },
                    to,
                    fire.attacker_id as u32 ^ now as u32,
                );
            }
        }
        if has(Event::Object) {
            self.observe_objects(&book, &view);
        }
        if has(Event::Animation) {
            let mut visible = BTreeMap::new();
            let bindings: Vec<_> = book
                .manifest
                .bindings
                .iter()
                .filter_map(|b| {
                    if b.event != Event::Animation {
                        return None;
                    }
                    Some((b, b.name.as_deref()?))
                })
                .collect();
            let candidates = sim
                .anims()
                .map(|(&id, a)| (id, a.type_id(), a.native_unique_id()))
                .chain(sim.presentation_anims().filter_map(|(id, _)| {
                    let a = sim.anim(id)?;
                    Some((id, a.type_id(), a.native_unique_id()))
                }));
            for (id, kind, generation) in candidates {
                let name = names.resolve(kind);
                if !bindings.iter().any(|(_, n)| n.eq_ignore_ascii_case(name)) {
                    continue;
                }
                let key = Native {
                    id,
                    generation,
                    kind,
                    replace: false,
                };
                let Some(point) = view.animation(key) else {
                    continue;
                };
                let identity = (key.generation, kind);
                visible.insert(id, identity);
                if self.animations.get(&id) == Some(&identity) {
                    continue;
                }
                for (b, _) in bindings
                    .iter()
                    .filter(|(_, n)| n.eq_ignore_ascii_case(name))
                {
                    let prior = self.next;
                    self.bind(
                        &book,
                        b,
                        Pin::at(point),
                        None,
                        (id as u32) ^ now as u32,
                        None,
                    );
                    if prior != self.next
                        && let Some(c) = self.casts.last_mut()
                    {
                        c.animation = Some(Native {
                            replace: b.replace_native,
                            ..key
                        });
                    }
                }
            }
            self.animations = visible;
        }
        if has(Event::Projectile) {
            let mut visible = BTreeSet::new();
            for (&id, p) in sim.projectiles().iter() {
                let Some(w) = p
                    .payload()
                    .installed_weapon()
                    .or(p.payload().projectile_type())
                else {
                    continue;
                };
                let name = names.resolve(w);
                if !book
                    .manifest
                    .bindings
                    .iter()
                    .any(|b| trigger_matches(b, Event::Projectile, name))
                {
                    continue;
                }
                let Some(origin) = view.follow(id) else {
                    continue;
                };
                visible.insert(id);
                if self.projectiles.contains(&id) {
                    continue;
                }
                let t = p.launch_target();
                let dest = [t.x, t.y, t.z];
                let target = view.sees(dest).then_some(Pin::at(dest));
                self.emit(&book, Event::Projectile, name, origin, target, id as u32);
            }
            self.projectiles = visible;
        }
        for (plugin, v) in std::mem::take(&mut self.commands) {
            let result = serde_json::from_value::<Command>(v)
                .map_err(anyhow::Error::from)
                .and_then(|c| self.command(&book, &view, plugin, c));
            if let Err(e) = result {
                self.warn(&format!("HUD {plugin}: {e:#}"));
            }
        }
        for c in &mut self.casts {
            if self.now < c.start {
                continue;
            }
            let e = &book.manifest.effects[&c.name];
            if let Some(keep) = e.layers.iter().filter_map(|l| l.history).max() {
                c.track.push(
                    self.now,
                    keep,
                    c.origin.xyz,
                    c.target.unwrap_or(c.origin).xyz,
                );
            }
        }
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    #[test]
    fn generic_launch_never_reveals_a_remote_source_selection() {
        for local in [false, true] {
            assert_eq!(
                allow_launch(local, Some(SuperWeaponKind::ChronoSphere), false),
                local
            );
            assert_eq!(
                allow_launch(local, Some(SuperWeaponKind::GenericWarhead), true),
                local
            );
            assert!(allow_launch(
                local,
                Some(SuperWeaponKind::ChronoWarp),
                false
            ));
            assert!(allow_launch(
                local,
                Some(SuperWeaponKind::GenericWarhead),
                false
            ));
        }
    }
}
