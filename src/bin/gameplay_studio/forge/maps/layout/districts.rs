//! Expand bounded stock districts into ordinary authored objects, physical
//! ground, and optional detailing. All reservations, foundation checks,
//! replay validation and map import then use the same path as hand edits.
use super::*;
use vera20k_core::map::landscape::{Feature, Scenery};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Use {
    Village,
    Farm,
    Freight,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct District {
    at: Point,
    kind: Use,
    #[serde(default)]
    transpose: bool,
}

impl District {
    fn p(&self, x: u16, y: u16) -> Point {
        let [a, b] = self.at;
        if self.transpose {
            [a + y, b + x]
        } else {
            [a + x, b + y]
        }
    }
    fn rect(&self, x: u16, y: u16, w: u16, h: u16) -> [u16; 4] {
        let [i, j] = self.p(x, y);
        if self.transpose {
            [i, j, h, w]
        } else {
            [i, j, w, h]
        }
    }
    fn expand(self, s: &mut Recipe) -> Result<()> {
        ensure!(
            self.at.into_iter().all(|v| v > 0 && v < 990),
            "district origin outside the control grid"
        );
        let mut objects = |assets: &[(&str, u16, u16)]| {
            for &(name, x, y) in assets {
                s.objects.push(Object {
                    at: self.p(x, y),
                    kind: Kind::Building,
                    name: name.to_owned(),
                    owner: None,
                    facing: None,
                    health: None,
                    footprint: None,
                    transfer_to_slot: None,
                });
            }
        };
        let mut accent = |kind, x, y, u, v| {
            if let Some(style) = s.surface.as_mut() {
                style.scenery.push(Scenery {
                    kind,
                    from: self.p(x, y),
                    to: self.p(u, v),
                });
            }
        };
        let rect = |x, y, w, h| self.rect(x, y, w, h);
        let lane = |x, y, w, h| Patch::Lane {
            rect: rect(x, y, w, h),
        };
        let slabs = |x, y, w, h| Patch::Pave {
            rect: rect(x, y, w, h),
        };
        let field = |x, y, w, h| Patch::Cropland {
            rect: rect(x, y, w, h),
        };
        match self.kind {
            Use::Village => {
                // Widen at the market, with two staggered side streets.
                s.terrain.extend([
                    lane(0, 11, 11, 3),
                    slabs(11, 9, 10, 7),
                    lane(21, 11, 11, 3),
                    lane(13, 1, 2, 8),
                    lane(17, 16, 2, 7),
                    slabs(2, 9, 6, 2),
                    slabs(23, 14, 6, 2),
                ]);
                let houses = if (s.seed ^ self.at[0]) & 1 == 0 {
                    ["CAHSE01", "CAHSE02"]
                } else {
                    ["CAHSE04", "CAHSE01"]
                };
                objects(&[
                    (houses[0], 2, 4),
                    ("CAEUR2", 8, 5),
                    ("CAHSE07", 17, 4),
                    ("CAEUR1", 23, 6),
                    ("CAHSE05", 28, 5),
                    ("CAHSE03", 2, 16),
                    (houses[1], 9, 17),
                    ("CAHSE06", 13, 19),
                    ("CAHSE02", 21, 18),
                    ("CAEUR2", 27, 19),
                    // Temperate phone booth, mailbox and vendor cart. The
                    // legacy CALIT light sprites contain replacement labels.
                    ("CAURB01", 9, 9),
                    ("CAMISC04", 21, 14),
                    ("CAMSC01", 16, 9),
                    ("CASIN03E", 26, 10),
                    ("CAURB02", 6, 15),
                    ("CAFRMB", 29, 15),
                ]);
                for x in [2, 3, 4, 6, 7, 8] {
                    objects(&[("CAFNCW", x, 2)]);
                }
                accent(Feature::Hedge, 2, 8, 8, 8);
                accent(Feature::Hedge, 21, 22, 29, 22);
                accent(Feature::Drain, 1, 14, 9, 14);
                accent(Feature::Drain, 22, 9, 30, 9);
            }
            Use::Farm => {
                s.terrain.extend([
                    field(0, 0, 12, 10),
                    field(14, 0, 8, 10),
                    field(0, 14, 9, 9),
                    field(11, 14, 11, 9),
                    lane(0, 11, 32, 2),
                    lane(22, 4, 2, 7),
                    lane(23, 13, 2, 9),
                ]);
                objects(&[
                    ("CAFARM01", 26, 2),
                    ("CAFARM02", 30, 3),
                    ("CABARN02", 26, 7),
                    ("CATS01", 28, 15),
                    ("CAFRMA", 26, 20),
                    ("CAFRMB", 30, 20),
                    ("CAMISC05", 25, 10),
                ]);
                accent(Feature::Hedge, 0, 10, 11, 10);
                accent(Feature::Drain, 13, 0, 13, 9);
                accent(Feature::Hedge, 14, 10, 21, 10);
                accent(Feature::Drain, 10, 14, 10, 22);
                accent(Feature::Drain, 1, 13, 20, 13);
            }
            Use::Freight => {
                // Two sidings, a loading apron and access aisle. The rails
                // are paint on the hardstand and never claim a train path.
                s.terrain
                    .extend([slabs(0, 0, 32, 12), slabs(5, 12, 21, 9), slabs(1, 12, 4, 5)]);
                objects(&[
                    ("CAIND01", 2, 1),
                    ("CANEWY21", 10, 1),
                    ("CANEWY20", 19, 1),
                    ("CAIND01", 26, 1),
                    ("CAMISC01", 8, 4),
                    ("CAMISC02", 9, 5),
                    ("CAMISC02", 8, 5),
                    ("CAGAS01", 8, 15),
                    ("CANEWY21", 16, 15),
                    ("CAMISC02", 3, 12),
                    ("CAMISC01", 12, 12),
                    ("CAMISC02", 26, 10),
                    ("CASIN03E", 29, 10),
                    ("CAURB02", 21, 13),
                ]);
                accent(Feature::Rail, 0, 7, 31, 7);
                accent(Feature::Rail, 5, 9, 30, 9);
                accent(Feature::Quay, 0, 0, 31, 0);
                accent(Feature::Drain, 6, 20, 24, 20);
            }
        }
        Ok(())
    }
}

pub(in super::super) fn expand(s: &mut Recipe) -> Result<()> {
    if s.districts.is_empty() {
        return Ok(());
    }
    ensure!(
        s.districts.len() <= 6 && matches!(s.theater, Theater::Temperate) && s.random.is_none(),
        "districts need a TEMPERATE authored map and at most six sites"
    );
    for district in std::mem::take(&mut s.districts) {
        district.expand(s)?;
    }
    Ok(())
}
