//! Compare game facts, not compressed bytes. The whole map is checked;
//! response examples are limited independently of that complete scan.
use super::*;

pub(super) fn tile(c: &MapCell) -> (i32, u8, u8, u8) {
    (c.tile_index, c.sub_tile, c.z, c.legacy_ice_byte)
}

#[derive(Default)]
pub(super) struct Delta {
    layers: BTreeMap<&'static str, usize>,
    points: BTreeSet<Point>,
    sample: Vec<Value>,
    pub(super) overlays: BTreeMap<Point, Option<(u8, u8)>>,
    pub(super) trees: BTreeMap<Point, Option<String>>,
}

impl Delta {
    pub(super) fn tiles(&self) -> bool {
        self.layers.contains_key("terrain")
    }
    pub(super) fn empty(&self) -> bool {
        self.points.is_empty()
    }

    fn changed(&mut self, layer: &'static str, p: Point, details: impl FnOnce() -> Value) {
        self.points.insert(p);
        *self.layers.entry(layer).or_default() += 1;
        if self.sample.len() < 128 {
            self.sample
                .push(json!({"layer":layer,"at":p,"detail":details()}));
        }
    }

    pub(super) fn report(&self) -> Value {
        let mut min = [u16::MAX; 2];
        let mut max = [0; 2];
        for p in &self.points {
            for i in 0..2 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        let bounds =
            (!self.empty()).then(|| [min[0], min[1], max[0] - min[0] + 1, max[1] - min[1] + 1]);
        json!({"cells":self.points.len(),"bounds":bounds,"layers":self.layers,"sample":self.sample,
            "sampleTruncated":self.layers.values().sum::<usize>()>self.sample.len(),"outsideRegion":0})
    }
}

fn overlays(map: &MapFile) -> Result<BTreeMap<Point, (u8, u8)>> {
    let rows = map
        .overlays
        .iter()
        .map(|o| ([o.rx, o.ry], (o.overlay_id, o.frame)))
        .collect::<BTreeMap<_, _>>();
    ensure!(
        rows.len() == map.overlays.len(),
        "duplicate overlay coordinates"
    );
    Ok(rows)
}

fn trees(map: &MapFile) -> Result<BTreeMap<Point, String>> {
    let rows = map
        .terrain_objects
        .iter()
        .map(|o| ([o.rx, o.ry], o.name.clone()))
        .collect::<BTreeMap<_, _>>();
    ensure!(
        rows.len() == map.terrain_objects.len(),
        "duplicate terrain-object coordinates"
    );
    Ok(rows)
}

pub(super) fn compare(
    a: &MapFile,
    b: &MapFile,
    region: Region,
    reserved: &BTreeSet<Point>,
    stock: Option<&Catalog>,
) -> Result<Delta> {
    let mut out = Delta::default();
    ensure!(
        a.cells.len() == b.cells.len() && a.entities.len() <= b.entities.len(),
        "unexpected row loss"
    );
    for (old, new) in a.cells.iter().zip(&b.cells) {
        let p = [old.rx, old.ry];
        ensure!(p == [new.rx, new.ry], "tile record order changed");
        if tile(old) != tile(new) {
            out.changed(
                "terrain",
                p,
                || json!({"before":tile(old),"after":tile(new)}),
            );
        }
    }
    let previous = overlays(a)?;
    let after = overlays(b)?;
    for &p in previous.keys().chain(after.keys()) {
        if previous.get(&p) != after.get(&p) && !out.overlays.contains_key(&p) {
            out.changed(
                "overlay",
                p,
                || json!({"before":previous.get(&p),"after":after.get(&p)}),
            );
            out.overlays.insert(p, after.get(&p).copied());
        }
    }
    let previous = trees(a)?;
    let after = trees(b)?;
    for &p in previous.keys().chain(after.keys()) {
        if previous.get(&p) != after.get(&p) && !out.trees.contains_key(&p) {
            out.changed(
                "tree",
                p,
                || json!({"before":previous.get(&p),"after":after.get(&p)}),
            );
            out.trees.insert(p, after.get(&p).cloned());
        }
    }
    for (i, e) in b.entities.iter().enumerate() {
        let to = [e.cell_x, e.cell_y];
        let from = a.entities.get(i).map(|old| [old.cell_x, old.cell_y]);
        if Some(to) != from {
            let size = layout::entity_rect(e, &b.ini, stock);
            out.changed(
                if from.is_some() { "relocate" } else { "add" },
                to,
                || json!({"type":e.type_id,"from":from,"size":size}),
            );
            for origin in from.into_iter().chain([to]) {
                out.points.extend(layout::rect(origin, size));
            }
        }
    }
    let field = PlayfieldBounds::from_map_header(&b.header);
    for &p in &out.points {
        ensure!(
            region.contains(p),
            "change at {p:?} escapes {:?}. Include stamp and auto-tiling margins",
            region.0
        );
        ensure!(
            !reserved.contains(&p),
            "change at {p:?} touches a reserved start, waypoint, cell tag or smudge"
        );
        ensure!(
            field.contains_geometry_packed(p[0].into(), p[1].into()),
            "change outside the playable diamond at {p:?}"
        );
    }
    Ok(out)
}
