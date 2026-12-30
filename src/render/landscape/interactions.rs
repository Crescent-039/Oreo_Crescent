//! Process visible world contacts before the next draw. Geometry stays
//! entirely local: paths, heights and real trees in the sim never change.
use super::{Brush, Landscape};

impl Landscape {
    pub(crate) fn accepts_damage(&self) -> bool {
        self.style.scars || self.style.shore_detail != 0
    }

    pub(crate) fn note_shot(&mut self, xy: [i32; 2], frame: u32) {
        if self.style.scars {
            self.marks.note_shot(xy, frame);
        }
    }

    pub(crate) fn impact_water(&mut self, id: u64, at: [i32; 3], frame: u32) {
        if self.style.shore_detail != 0 {
            // A projectile and an animation have separate id spaces.
            self.sky.impact(id ^ (1u64 << 63), at, frame);
        }
    }

    pub(crate) fn blast(
        &mut self,
        b: Brush,
        frame: u32,
        wave_frames: u16,
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
        dry: impl Fn(u16, u16) -> bool,
    ) {
        if !self.style.scars {
            return;
        }
        self.marks.queue(b, frame);
        if b.style.force > 0.
            && let Some(cover) = &mut self.cover
        {
            cover.blast(
                b.xy,
                b.style.radius,
                b.style.force,
                frame,
                wave_frames,
                |x, y| dry(x, y) && super::marks::Relief(terrain).reached(b.xy, x, y),
            );
        }
    }

    pub(crate) fn begin_tracks(&mut self, frame: u32) -> bool {
        if !self.paints_ground() || !self.style.tracks || self.marks.last_visit() == Some(frame) {
            return false;
        }
        // Contacts can precede rendering. Use the last submitted forecast
        // instead of silently reverting to map weather at an axle visit.
        self.marks.advance_tracks(frame, &self.style, self.sky.air);
        true
    }

    pub(crate) fn tracks(&mut self, id: u64, xy: [i32; 2], weight: f32, tyre: bool) {
        self.marks.axle_profile(id, xy, weight, tyre);
    }
}

/// Keep mission art and pre-existing marks. Runtime scorches and crater SHPs
/// must not cover a procedural bowl, reappear after expiry, or reveal a hit
/// the viewer could not see. The simulation grid itself remains authoritative.
type Decals = std::collections::BTreeMap<[u16; 2], crate::sim::smudge_grid::SmudgeCell>;
pub(crate) type InitialDecals = std::sync::OnceLock<Decals>;

impl Landscape {
    pub(crate) fn initial_decals(
        &self,
        grid: &crate::sim::smudge_grid::SmudgeGrid,
    ) -> Option<&Decals> {
        self.style.scars.then(|| {
            self.decals.get_or_init(|| {
                grid.iter_occupied()
                    .map(|(x, y, cell)| ([x, y], *cell))
                    .collect()
            })
        })
    }
}
