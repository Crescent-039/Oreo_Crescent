//! Follow actual held factory identities to placed structures, spawned
//! ships and free miners. A green placement ghost never passes a trial.
use super::*;
use production::ProductionCategory;
use vera20k_core::rules::locomotor_type::SpeedType;

impl Lab {
    fn credits(&self) -> Result<i32> {
        let sim = self.room.world.sim();
        Ok(production::credits_for_owner(
            sim,
            sim.interner().resolve(self.owner()?),
        ))
    }

    fn deploy(&mut self) -> Result<Cell> {
        self.stage = "deploy";
        let id = self.actor(self.side.mcv, None)?;
        let home = cell(self.active(id)?);
        self.evidence["mcv"] = json!({"id":id,"cell":home,"type":self.side.mcv});
        let previous = self.own(self.side.base)?;
        self.issue(json!({"op":"deploy","actor":id}))?;
        loop {
            if let Some(n) = self
                .own(self.side.base)?
                .into_iter()
                .find(|n| !previous.contains(n))
            {
                let e = self.active(n)?;
                if !e.in_construction_bstate() {
                    self.evidence["base"] = json!({"id":n,"cell":cell(e),"type":self.side.base,"frame":self.room.frame});
                    return Ok(home);
                }
            }
            self.wait(4)?;
        }
    }

    fn queue(&mut self, name: &str, category: ProductionCategory) -> Result<u64> {
        let owner = self.owner()?;
        let sim = self.room.world.sim();
        let ty = sim
            .interner()
            .get(name)
            .with_context(|| format!("no rules type {name}"))?;
        ensure!(
            sim.production()
                .factories()
                .view(owner, category)
                .is_none_or(|f| f.object.is_none()),
            "the {category:?} queue was already occupied"
        );
        let request = json!({"op":"produce","type":name});
        let begin = self.room.frame;
        while let Err(err) = order(&self.room.world, &self.room.recipe.slots, &request) {
            ensure!(
                self.room.frame - begin < 180,
                "{name} production is unavailable: {err:#}"
            );
            self.wait(5)?;
        }
        self.issue(request)?;
        for _ in 0..30 {
            if let Some(held) = self
                .room
                .world
                .sim()
                .production()
                .factories()
                .view(owner, category)
                .and_then(|f| f.object)
            {
                ensure!(
                    held.type_id == ty,
                    "unexpected factory head while producing {name}"
                );
                if let Some(id) = held.entity_id {
                    return Ok(id);
                }
            }
            self.wait(1)?;
        }
        bail!("no held {name} object after order")
    }

    fn build(&mut self, name: &str, near: Cell) -> Result<(u64, Cell)> {
        let owner = self.owner()?;
        let id = self.queue(name, ProductionCategory::Building)?;
        let ty = self
            .room
            .world
            .sim()
            .interner()
            .get(name)
            .context("type disappeared")?;
        while production::ready_building_entity_for_owner(
            self.room.world.sim(),
            &self.room.world.runtime.resources.rules,
            owner,
            ty,
        ) != Some(id)
        {
            self.wait(5).with_context(|| format!("{name} not ready"))?;
        }
        let options = self.room.player_call(
            "player.placeOptions",
            &json!({"type":name,"near":near,"radius":16,"limit":128}),
        )?;
        let sites = options["placements"]
            .as_array()
            .context("invalid placement response")?;
        self.evidence["construction"][name] = json!({"id":id,"near":near,"checked":options["checked"],
            "validSitesShown":sites.len(),"exhausted":options["exhausted"],"readyFrame":self.room.frame});
        if sites.is_empty() {
            let response = self.room.player_call(
                "player.check",
                &json!({"orders":[{"op":"place","type":name,"cell":near}]}),
            )?;
            self.evidence["construction"][name]["nearCheck"] = response["checks"][0].clone();
        }
        let site = sites.first().with_context(|| {
            format!("no legal, visible {name} site within 16 cells of {near:?}")
        })?;
        let pos: Cell = serde_json::from_value(site["cell"].clone())?;
        self.issue(json!({"op":"place","type":name,"cell":pos}))?;
        loop {
            if let Ok(e) = self.active(id)
                && !e.in_construction_bstate()
            {
                let details = json!({"frame":self.room.frame,"origin":pos,"cell":cell(e),
                    "foundation":site["size"],"credits":self.credits()?});
                self.evidence["construction"][name]["placed"] = details;
                return Ok((id, pos));
            }
            self.wait(3)
                .with_context(|| format!("{name} did not finish at {pos:?}"))?;
        }
    }

    fn open_base(
        &mut self,
        power: Option<Cell>,
        refinery: Option<Cell>,
    ) -> Result<(Cell, u64, Cell)> {
        let home = self.deploy()?;
        let near_home = |point: Cell| {
            std::array::from_fn(|i| {
                point[i].clamp(home[i].saturating_sub(9), home[i].saturating_add(9))
            })
        };
        let (power, refinery) = if let Some(coast) = power {
            (Some(near_home(coast)), refinery.map(near_home))
        } else {
            (power, refinery)
        };
        self.stage = "power";
        self.build(
            self.side.power,
            power.unwrap_or([home[0].saturating_sub(5), home[1].saturating_sub(3)]),
        )?;
        self.stage = "refinery";
        let (id, at) = self.build(
            self.side.processor,
            refinery.unwrap_or([home[0] + 4, home[1] + 1]),
        )?;
        Ok((home, id, at))
    }

    fn choose_ore(&mut self, id: u64, requested: Option<Cell>) -> Result<Cell> {
        let here = cell(self.active(id)?);
        let sites = if let Some(p) = requested {
            vec![p]
        } else {
            let scan = self.room.as_player(
                &json!({"area":[here[0].saturating_sub(24),here[1].saturating_sub(24),49,49],
                "catalog":false,"limit":1}),
            )?;
            let mut choices = scan["cells"]
                .as_array()
                .context("missing visible cells")?
                .iter()
                .filter(|q| q.get("ore").is_some())
                .map(|q| serde_json::from_value::<Cell>(q["cell"].clone()))
                .collect::<Result<Vec<_>, _>>()?;
            choices.sort_unstable_by_key(|&p| (square_distance(here, p), p));
            choices
        };
        for p in sites {
            let harvest = json!({"op":"harvest","actor":id,"cell":p});
            if order(&self.room.world, &self.room.recipe.slots, &harvest).is_ok() {
                return Ok(p);
            }
        }
        bail!("no visible, harvestable ore at the requested cell or within 24 cells of {here:?}")
    }

    pub(super) fn mine(&mut self, near: Option<Cell>, requested: Option<Cell>) -> Result<()> {
        let ty = self.side.miner.context("no truck for this side")?;
        let old = self.own(ty)?;
        let (_, processor, origin) = self.open_base(None, near)?;
        self.stage = "miner";
        let id = loop {
            if let Some(n) = self.own(ty)?.into_iter().find(|n| !old.contains(n)) {
                break n;
            }
            self.wait(2)?;
        };
        let start = cell(self.active(id)?);
        self.stage = "ore";
        let target = self.choose_ore(id, requested)?;
        let owner = self.owner()?;
        let start_money = self.credits()?;
        let mut previous = start_money;
        let mut cargo = self.active(id)?.storage_bales().len();
        let mut max_cargo = cargo;
        let mut cut = None;
        let mut paid = 0i64;
        let mut trace = vec![];
        self.evidence["miner"] = json!({"id":id,"type":ty,"origin":start,"target":target,
            "refinery":processor,"creditsBefore":start_money,"initialCargo":cargo});
        self.stage = "harvest";
        self.issue(json!({"op":"harvest","actor":id,"cell":target}))?;
        loop {
            // A Chrono Miner can be in transit. Read its cargo cache even
            // while it is temporarily unavailable to a new player command.
            let e = self
                .room
                .world
                .sim()
                .entities()
                .get(id)
                .filter(|e| e.owner() == owner && e.is_alive())
                .context("miner lost")?;
            let amount = e.storage_bales().len();
            let pos = cell(e);
            let credits = self.credits()?;
            if amount != cargo {
                max_cargo = max_cargo.max(amount);
                if amount > cargo && (requested.is_none() || pos == target) {
                    cut.get_or_insert(self.room.frame);
                    self.stage = "returnOre";
                }
                let gain = i64::from(credits) - i64::from(previous);
                let close = square_distance(origin, pos) <= 36;
                if amount < cargo
                    && gain > 0
                    && cut.is_some()
                    && close
                    && self.active(processor).is_ok()
                {
                    paid += gain;
                }
                if trace.len() < 96 {
                    trace.push(
                        json!({"frame":self.room.frame,"cell":pos,"cargo":amount,"credits":credits,
                        "change":gain,"harvesting":e.miner().is_some_and(|m|m.harvesting())}),
                    );
                }
                self.evidence["miner"]["changes"] = json!(trace);
                self.evidence["miner"]["peakCargo"] = json!(max_cargo);
                self.evidence["miner"]["harvestFrame"] = json!(cut);
                self.evidence["miner"]["incomeDuringUnload"] = json!(paid);
                if cargo > 0 && amount == 0 && paid > 0 && close {
                    self.evidence["miner"]["unload"] =
                        json!({"frame":self.room.frame,"cell":pos,"credits":credits});
                    return Ok(());
                }
            }
            cargo = amount;
            previous = credits;
            self.wait(1)?;
        }
    }

    fn water(&self, c: Cell) -> bool {
        self.room
            .world
            .sim()
            .resolved_terrain()
            .and_then(|t| t.cell(c[0], c[1]))
            .is_some_and(|t| t.land_type == LandType::Water.as_index())
    }

    /// Optional start from an unmodified skirmish map. Follow each held
    /// factory identity onto the field, using no preplaced demolition units.
    pub(super) fn mobilize(
        &mut self,
        build: &[String],
        unit: &str,
        start: Cell,
        gun: &str,
        gun_at: Cell,
    ) -> Result<(u64, u64)> {
        self.check_cell(start)?;
        self.check_cell(gun_at)?;
        let (home, _, _) = self.open_base(None, None)?;
        self.stage = "prerequisites";
        for name in build {
            self.build(name, home)?;
        }
        let mut pair = [0; 2];
        for (index, (name, to, label)) in [
            (gun, gun_at, "gunApproach"),
            (unit, start, "columnApproach"),
        ]
        .into_iter()
        .enumerate()
        {
            self.stage = "train";
            let id = self.queue(name, ProductionCategory::Vehicle)?;
            pair[index] = id;
            while self.active(id).is_err() {
                self.wait(1)?;
            }
            self.ground(id)?;
            self.stage = label;
            // An exiting vehicle first has to clear its own factory.
            let factory_exit = cell(self.active(id)?);
            for _ in 0..150 {
                if square_distance(cell(self.active(id)?), factory_exit) >= 9 {
                    break;
                }
                self.wait(1)?;
            }
            self.travel(id, to, label)?;
        }
        ensure!(
            cell(self.active(pair[0])?) == gun_at,
            "shooter left its firing position"
        );
        Ok((pair[1], pair[0]))
    }

    fn shore_survey(&mut self, survey: &Survey) -> Result<()> {
        self.stage = "barracks";
        self.check_cell(survey.to)?;
        let base = self.actor(self.side.base, None)?;
        let (facility, _) = self.build(&survey.facility, cell(self.active(base)?))?;
        self.stage = "recruit";
        let queued = self.room.frame;
        let id = self.queue(&survey.unit, ProductionCategory::Infantry)?;
        while self.active(id).is_err() {
            self.wait(1)?;
        }
        self.ground(id)?;
        self.wait(24)?;
        let origin = cell(self.active(id)?);
        self.evidence["recon"] = json!({"barracks":facility,"type":survey.unit,
            "queuedFrame":queued,"id":id,"spawn":origin,"frame":self.room.frame});
        self.stage = "survey";
        if origin != survey.to {
            self.travel(id, survey.to, "coast")?;
        }
        // Allow the normal sight update at the destination before planning the yard.
        self.wait(3)?;
        self.active(id)?;
        Ok(())
    }

    pub(super) fn shipyard(
        &mut self,
        near: Option<Cell>,
        to: Cell,
        ship: &str,
        survey: Option<&Survey>,
    ) -> Result<()> {
        self.stage = "seaTarget";
        self.check_cell(to)?;
        ensure!(self.water(to), "the exit destination is not open water");
        // Grow towards the selected shoreline, not always towards the same
        // compass point. All sites still pass the player's visibility test.
        let (home, _, _) = self.open_base(near, near)?;
        if let Some(s) = survey {
            self.shore_survey(s)?;
        }
        if self.side.country == "Yuri" && ship.eq_ignore_ascii_case("BSUB") {
            self.stage = "radar";
            self.build("NAPSIS", [home[0], home[1].saturating_sub(5)])?;
        }
        self.stage = "shipyard";
        let (yard, origin) = self.build(self.side.yard, near.unwrap_or(home))?;
        self.stage = "ship";
        let sim = self.room.world.sim();
        let rules = &self.room.world.runtime.resources.rules;
        let owner = self.owner()?;
        let producers = production::producer_candidates_for_owner_category(
            sim.entities(),
            rules,
            sim.interner().resolve(owner),
            ProductionCategory::Ship,
            true,
            sim.interner(),
        );
        ensure!(
            producers.len() == 1 && producers[0].0 == yard,
            "an unambiguous newly built yard is required, producers {producers:?}"
        );
        let target = sim
            .interner()
            .get(ship)
            .and_then(|ty| sim.interner().object_type(ty, rules))
            .context("unknown ship type")?;
        ensure!(
            target.naval && target.speed_type == SpeedType::Float,
            "test the exit with a Float naval unit, not a hovercraft"
        );
        let id = self.queue(ship, ProductionCategory::Ship)?;
        self.stage = "launch";
        self.evidence["ship"] = json!({"type":ship,"factory":yard,"origin":origin,
            "held":id,"queuedFrame":self.room.frame});
        let pos = loop {
            if let Ok(e) = self.active(id) {
                break cell(e);
            }
            self.wait(1)?;
        };
        ensure!(self.active(yard).is_ok(), "producer was lost");
        self.evidence["ship"]["launch"] = json!({"frame":self.room.frame,"cell":pos,"id":id});
        ensure!(
            self.water(pos) && square_distance(pos, origin) <= 100,
            "the new ship did not appear in water beside the shipyard"
        );
        ensure!(
            square_distance(origin, to) >= 49 && square_distance(pos, to) >= 16,
            "select a destination farther out, at least seven cells from the yard and four from the ship"
        );
        self.stage = "sail";
        for _ in 0..90 {
            if order(
                &self.room.world,
                &self.room.recipe.slots,
                &json!({"op":"move","actor":id,"cell":to}),
            )
            .is_ok()
            {
                break;
            }
            self.wait(1)?;
        }
        let route = self.travel(id, to, "sailing")?;
        ensure!(
            route.iter().all(|&p| self.water(p)),
            "the ship left its open water corridor"
        );
        Ok(())
    }
}
