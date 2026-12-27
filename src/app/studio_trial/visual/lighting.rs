//! Optional ledger of the light grid sent to the GPU. The CPU submission
//! and the measured lit color are intentionally separate observations.
use serde_json::json;
use std::collections::BTreeMap;

const MAX_LIGHTS: usize = 256;
#[derive(Default)]
pub(super) struct Lights {
    candidates: Vec<(u64, String, i32, [f32; 4])>,
    omitted: usize,
}

impl super::Visual {
    pub(crate) fn observe_explosion(&mut self, id: u64, name: &str, age: i32, record: [f32; 4]) {
        let lights = &mut self.lights;
        if lights.candidates.len() < MAX_LIGHTS {
            lights.candidates.push((id, name.to_owned(), age, record));
        } else {
            lights.omitted += 1;
        }
    }

    /// The callback sees the packed grid after bounds and the texture-size
    /// fallback, without padding. One light may occupy many spatial bins.
    pub(crate) fn submitted_lights(&mut self, records: &[[f32; 4]]) {
        let [header, time, tail @ ..] = records else {
            self.sources = json!({"uploaded":false,"reason":"texture-size-fallback"});
            return;
        };
        let n = header[2] as usize * header[3] as usize;
        let entries = &tail[n..];
        let mut counts = BTreeMap::<[u32; 4], (usize, usize)>::new();
        for (_, _, _, row) in &self.lights.candidates {
            counts.entry(row.map(f32::to_bits)).or_default().0 += 1;
        }
        let mut casters = 0;
        for row in entries {
            if row[3] < 0. {
                casters += 1;
            } else if let Some(count) = counts.get_mut(&row.map(f32::to_bits)) {
                count.1 += 1;
            }
        }
        let mut explosions = vec![];
        for (id, name, frame, row) in &self.lights.candidates {
            let (same, copies) = counts[&row.map(f32::to_bits)];
            if copies != 0 {
                explosions.push(
                    json!({"display":id.to_string(),"type":name,"animFrame":frame,
                    "worldPixel":[row[0],row[1]],"lift":row[2],"power":row[3],
                    "matchingEntries":copies,"overlappingCandidates":same}),
                );
            }
        }
        self.sources = json!({"uploaded":true,"tick":time[0] as u32,"binCount":n,
            "casterEntries":casters,"explosionEntries":entries.len()-casters,
            "explosions":explosions,"omittedCandidates":self.lights.omitted,
            "scope":"Packed grid. Counts include copies across bins. Coincident sources share matching entries."});
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    #[test]
    fn provenance_grid_filters_outside_the_view_and_keeps_bin_counts_separate() {
        let mut view = super::super::Visual::default();
        let source = [9., 7., 12., 0.25];
        view.observe_explosion(7, "flash", 2, source);
        view.observe_explosion(8, "culled", 2, [998., 749., 12., 0.25]);
        view.submitted_lights(&[
            [0., 0., 2., 1.],
            [15., 0., 0., 0.],
            [4., 2., 0., 0.],
            [6., 1., 0., 0.],
            source,
            [1., 2., 3., -4.],
            source,
        ]);
        assert_eq!(view.sources["explosions"].as_array().unwrap().len(), 1);
        assert_eq!(view.sources["explosions"][0]["matchingEntries"], 2);
        assert_eq!(view.sources["casterEntries"], 1);
        view.submitted_lights(&[]);
        assert_eq!(view.sources["uploaded"], false);
    }
}
