//! Observe every committed position. An admitted move or a changed bridge
//! sprite is not evidence of a successful trip.
use super::*;
use vera20k_core::rules::locomotor_type::SpeedType;

fn section(at: Cell, overlay: u8) -> Result<([Cell; 3], u8, usize)> {
    let (across, destroyed) = match overlay {
        74..=77 => (1, 100),
        83..=86 => (0, 101),
        _ => bail!("select the center of an intact low bridge span, got overlay {overlay}"),
    };
    let mut left = at;
    let mut right = at;
    left[across] = left[across].checked_sub(1).context("invalid bridge edge")?;
    right[across] = right[across]
        .checked_add(1)
        .context("invalid bridge edge")?;
    Ok(([left, at, right], destroyed, 1 - across))
}

// A hostile unit may reach the firing position during the return trip.
// Keep only the shooter's own observations, independent of enemy visibility.
pub(super) struct Shooter {
    id: u64,
    previous: Option<(Cell, i32)>,
}

impl Shooter {
    fn sample(&mut self, bridge: &mut Value, frame: u32, state: Option<(Cell, i32)>) -> Result<()> {
        let Some((at, health)) = state else {
            bridge["unavailableAt"] = json!(frame);
            if let Some(([x, y], hp)) = self.previous {
                bail!(
                    "bridge shooter {} became unavailable at frame {frame}, last observed at [{x},{y}] with {hp} health",
                    self.id
                );
            }
            bail!("bridge shooter {} unavailable at frame {frame}", self.id);
        };
        if state != self.previous {
            self.previous = state;
            let entry = json!({"frame":frame,"cell":at,"health":health});
            let history = bridge["shooterHistory"]
                .as_array_mut()
                .context("missing shooter history")?;
            // A mod can move or regenerate every tick. Keep the start and
            // the last changed state even when the observation list fills.
            if history.len() == 32 {
                history[31] = entry;
                bridge["shooterHistoryTruncated"] = json!(true);
            } else {
                history.push(entry);
            }
        }
        Ok(())
    }
}

impl Lab {
    pub(super) fn observe_shooter(&mut self) -> Result<()> {
        if let Some(id) = self.shooter.as_ref().map(|s| s.id) {
            let state = self.active(id).ok().map(|e| (cell(e), e.health.current()));
            if let Some(shooter) = self.shooter.as_mut() {
                shooter.sample(&mut self.evidence["bridge"], self.room.frame, state)?;
            }
        }
        Ok(())
    }

    pub(super) fn ground(&mut self, id: u64) -> Result<()> {
        let e = self.active(id)?;
        let sim = self.room.world.sim();
        let obj = sim
            .interner()
            .object_type(e.type_ref(), &self.room.world.runtime.resources.rules)
            .context("unknown unit")?;
        ensure!(
            matches!(
                e.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            ) && matches!(
                obj.speed_type,
                SpeedType::Foot | SpeedType::Track | SpeedType::Wheel
            ),
            "choose a conventional ground unit (Foot, Track or Wheel)"
        );
        self.evidence["unit"] = json!({"actor":id,"type":sim.interner().resolve(e.type_ref()),
            "speedType":format!("{:?}",obj.speed_type),"zone":format!("{:?}",obj.movement_zone)});
        Ok(())
    }

    pub(super) fn travel(&mut self, id: u64, to: Cell, label: &str) -> Result<Vec<Cell>> {
        self.check_cell(to)?;
        let from = cell(self.active(id)?);
        ensure!(from != to, "the actor is already at the destination");
        let mut trace = vec![from];
        let begin = self.room.frame;
        let mut last = from;
        let result = (|| -> Result<()> {
            self.issue(json!({"op":"move","actor":id,"cell":to}))?;
            loop {
                let current = cell(self.active(id)?);
                if current != last {
                    trace.push(current);
                    ensure!(
                        square_distance(last, current) <= 2,
                        "non-contiguous movement from {last:?} to {current:?}"
                    );
                    last = current;
                }
                if current == to {
                    return Ok(());
                }
                self.wait(1)?;
            }
        })();
        // The checks use every transition. Bound RPC previews even for
        // circling units and leave the full command stream replayable.
        let stride = trace.len().div_ceil(256);
        self.evidence[label] = json!({"actor":id,"from":from,"to":to,"last":last,"arrived":result.is_ok(),
            "startFrame":begin,"endFrame":self.room.frame,"transitions":trace.len()-1,
            "sampleStride":stride,"path":trace.iter().step_by(stride).collect::<Vec<_>>()});
        result?;
        Ok(trace)
    }

    fn overlay(&self, at: Cell) -> Result<(u8, u8)> {
        self.check_cell(at)?;
        let q = self
            .room
            .world
            .sim()
            .overlay_grid()
            .context("no live overlays")?
            .cell(at[0], at[1]);
        Ok((
            q.overlay_id
                .with_context(|| format!("missing overlay at {at:?}"))?,
            q.overlay_data,
        ))
    }

    fn deck(&self, points: [Cell; 3]) -> Result<[u8; 3]> {
        Ok([
            self.overlay(points[0])?.0,
            self.overlay(points[1])?.0,
            self.overlay(points[2])?.0,
        ])
    }

    pub(super) fn bridge(&mut self, id: u64, to: Cell, at: Cell, gun: u64) -> Result<()> {
        self.stage = "inspectBridge";
        let bridge = self
            .room
            .world
            .sim()
            .bridge_state()
            .context("no runtime bridge state")?;
        ensure!(
            bridge.is_destroyable(),
            "bridge destruction disabled by the match"
        );
        let strength = bridge.bridge_strength();
        let initial = self.overlay(at)?.0;
        let (points, destroyed, along) = section(at, initial)?;
        for (i, c) in points.iter().enumerate() {
            ensure!(
                self.overlay(*c)? == (initial, i as u8),
                "the three low-deck frames do not align at {at:?}"
            );
        }
        let from = cell(self.active(id)?);
        ensure!(
            from[along].min(to[along]) < at[along] && at[along] < from[along].max(to[along]),
            "the start and destination must be on opposite sides of this section"
        );
        self.evidence["bridge"] = json!({"section":points,"strength":strength,"shooter":gun,
            "before":([initial;3]),"destroyedId":destroyed,"shooterHistory":[]});
        self.stage = "crossIntact";
        self.shooter = Some(Shooter {
            id: gun,
            previous: None,
        });
        self.observe_shooter()?;
        let intact = self.travel(id, to, "intact")?;
        ensure!(
            intact.iter().any(|c| points.contains(c)),
            "the unit bypassed the target section before demolition"
        );
        self.stage = "returnIntact";
        self.travel(id, from, "return")?;
        ensure!(
            self.deck(points)? == [initial; 3],
            "bridge already damaged before firing"
        );
        // No driver calls or artificial overlay changes. The weapon, hit,
        // warhead, bridge strength and native RNG gates must all succeed.
        self.stage = "demolition";
        let mut previous = [initial; 3];
        let mut changes = Vec::new();
        let mut next = 0;
        loop {
            if self.room.frame >= next {
                self.issue(json!({"op":"forceFire","actor":gun,"cell":at}))?;
                next = self.room.frame + 360;
            } else {
                self.wait(1)?;
            }
            let live = self.deck(points)?;
            if live != previous {
                changes.push(json!({"frame":self.room.frame,"overlays":live}));
                self.evidence["bridge"]["changes"] = json!(changes);
                previous = live;
            }
            if live == [destroyed; 3] {
                break;
            }
        }
        self.evidence["bridge"]["collapsedAt"] = json!(self.room.frame);
        self.shooter = None;
        self.issue(json!({"op":"stop","actor":gun}))?;
        self.stage = "reroute";
        ensure!(
            cell(self.active(id)?) == from,
            "probe moved away from its starting cell during demolition"
        );
        let detour = self.travel(id, to, "detour")?;
        let bypass = detour.iter().find(|c| c[along] == at[along]).copied();
        self.evidence["bridge"]["bypass"] = json!(bypass);
        ensure!(
            bypass.is_some() && !detour.iter().any(|c| points.contains(c)),
            "the unit touched the destroyed bridge instead of bypassing it"
        );
        ensure!(
            self.deck(points)? == [destroyed; 3],
            "destroyed span changed before arrival"
        );
        self.evidence["bridge"]["detourExtraCells"] =
            json!(detour.len() as i64 - intact.len() as i64);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn track_shooter_until_first_loss_without_repeating_unchanged_observations() -> Result<()> {
        let mut a = Shooter {
            id: 17,
            previous: None,
        };
        let mut b = json!({"shooterHistory":[]});
        for f in 1..=100 {
            a.sample(&mut b, f, Some(([299, 246], 300)))?;
        }
        a.sample(&mut b, 101, Some(([300, 246], 250)))?;
        a.sample(&mut b, 102, Some(([300, 246], 200)))?;
        assert_eq!(b["shooterHistory"].as_array().unwrap().len(), 3);
        assert!(a.sample(&mut b, 103, None).is_err());
        assert_eq!(b["unavailableAt"], 103);
        assert_eq!(b["shooterHistory"][2]["health"], 200);
        Ok(())
    }
    #[test]
    fn moving_shooter_keeps_bounded_history_and_the_latest_position() -> Result<()> {
        let mut a = Shooter {
            id: 8,
            previous: None,
        };
        let mut b = json!({"shooterHistory":[]});
        for f in 1..=80 {
            a.sample(&mut b, f, Some(([f as u16, 246], 300)))?;
        }
        let history = b["shooterHistory"].as_array().unwrap();
        assert_eq!(history.len(), 32);
        assert_eq!(history[0]["frame"], 1);
        assert_eq!(history[31]["cell"][0], 80);
        assert_eq!(b["shooterHistoryTruncated"], true);
        Ok(())
    }

    #[test]
    fn bridge_admits_only_complete_undamaged_center_sections() -> Result<()> {
        assert_eq!(
            section([51, 56], 77)?,
            ([[51, 55], [51, 56], [51, 57]], 100, 0)
        );
        assert_eq!(
            section([51, 56], 84)?,
            ([[50, 56], [51, 56], [52, 56]], 101, 1)
        );
        for id in [0, 73, 78, 80, 82, 88, 95, 100, 101, 102, 205] {
            assert!(section([51, 56], id).is_err());
        }
        assert!(section([1, 0], 74).is_err());
        Ok(())
    }
}
