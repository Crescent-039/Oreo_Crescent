//! Project map-authored guides onto actual visible terrain diamonds. Every
//! fragment belongs to one checked cell, including dashes and glows. No
//! workstation camera or visibility state is ever fed back to the mission.
use super::super::gameplay::Gameplay;
use super::{FieldInstances, FieldView, UiModules};
use crate::render::batch::SpriteInstance;
use crate::sim::gameplay_sdk::ground::{Guide, Shape};
use crate::util::lepton::{absolute_leptons_to_screen, ground_height_leptons};

const MAX_PATCHES: usize = 8192;
const MAX_VISITS: usize = 49152;
type Cell = [i32; 2];

impl UiModules {
    /// Record actual submitted geometry for hidden workshop captures only.
    pub(crate) fn inspect_guides(&mut self, field: &FieldInstances) {
        if let Some(hud) = self.gameplay.as_mut() {
            hud.ground_probe = hud
                .guides()
                .zip(&field.counts)
                .filter_map(|((plugin, g), n)| {
                    (*n > 0).then(|| {
                        serde_json::json!({
                            "plugin":plugin,"id":g.id,"points":g.points,"patches":n,
                            "color":g.color,"animated":g.animated,
                        })
                    })
                })
                .collect();
        }
    }
}

fn candidates(g: &Guide, a: Cell, b: Cell, mut visit: impl FnMut(Cell) -> bool) {
    match g.kind {
        Shape::Route => {
            // Scan one narrow strip along the major axis even when the
            // polyline spans the entire map. The fragment mask is <0.6 cells.
            let m = usize::from((b[1] - a[1]).abs() > (b[0] - a[0]).abs());
            let s = 1 - m;
            let span = (b[m] - a[m]).abs();
            if span == 0 {
                return;
            }
            for i in -1..=span + 1 {
                let t = i.clamp(0, span) as f32 / span as f32;
                let mut p = a;
                p[m] += i * (b[m] - a[m]).signum();
                for shift in -2..=2 {
                    p[s] = a[s] + ((b[s] - a[s]) as f32 * t).round() as i32 + shift;
                    if !visit(p) {
                        return;
                    }
                }
            }
        }
        Shape::Box | Shape::Circle => {
            let r = i32::from(g.radius.unwrap_or(0));
            let pad = if r > 0 { r + 1 } else { 1 };
            for y in a[1].min(b[1]) - pad..=a[1].max(b[1]) + pad {
                for x in a[0].min(b[0]) - pad..=a[0].max(b[0]) + pad {
                    if r > 0 && (x - a[0]).pow(2) + (y - a[1]).pow(2) > (r + 1).pow(2) {
                        continue;
                    }
                    if !visit([x, y]) {
                        return;
                    }
                }
            }
        }
    }
}

/// Only validated, existing waypoints are connected. A missing intermediate
/// vertex must not synthesize a shortcut; the whole guide waits for the map.
fn resolve(view: &FieldView<'_>, g: &Guide) -> Option<Vec<Cell>> {
    let terrain = view.sim.resolved_terrain()?;
    let nodes = g
        .points
        .iter()
        .map(|&id| {
            let (x, y) = view.sim.session().waypoint_cell(id)?;
            terrain.cell(u16::try_from(x).ok()?, u16::try_from(y).ok()?)?;
            Some([i32::from(x), i32::from(y)])
        })
        .collect::<Option<Vec<_>>>()?;
    if nodes.windows(2).any(|p| p[0] == p[1]) {
        return None;
    }
    if g.kind == Shape::Box && (0..2).any(|i| (nodes[0][i] - nodes[1][i]).abs() > 47) {
        return None;
    }
    Some(nodes)
}

fn patch(view: &FieldView<'_>, [x, y]: Cell, base: &SpriteInstance) -> Option<SpriteInstance> {
    let (cx, cy) = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
    let terrain = view.sim.resolved_terrain()?;
    let c = terrain.cell(cx, cy)?;
    let cam = view.viewport;
    let (px, py) = absolute_leptons_to_screen(x * 256, y * 256, 0);
    // build_world_instances receives (sw / zoom, sh / zoom). These are already
    // world dimensions. Dividing again clips guides halfway across a 2x shot.
    if px + 31.0 < cam.camera[0] || px - 31.0 > cam.camera[0] + cam.size[0] {
        return None;
    }
    let level = c.level;
    let z = ground_height_leptons(level, c.slope_type, x * 256, y * 256).ok()?;
    let top = absolute_leptons_to_screen(0, 0, z).1 - absolute_leptons_to_screen(0, 0, 0).1;
    if py + top + 64.0 < cam.camera[1] || py + top - 32.0 > cam.camera[1] + cam.size[1] {
        return None;
    }
    if !cam.ignore_visibility {
        let owner = view.player?;
        if !view.sim.fog().shows_objects_to(
            owner,
            cx,
            cy,
            view.sim.effective_fog_of_war(Some(owner)),
            Some(terrain),
        ) {
            return None;
        }
    }
    let mut tile = *base;
    tile.position = [px, py];
    tile.size = [x as f32, y as f32];
    let mut heights = [top; 4];
    if c.slope_type != 0 {
        for (index, (dx, dy)) in [(255, 0), (0, 255), (255, 255)].into_iter().enumerate() {
            let z = ground_height_leptons(level, c.slope_type, x * 256 + dx, y * 256 + dy).ok()?;
            heights[index + 1] =
                absolute_leptons_to_screen(0, 0, z).1 - absolute_leptons_to_screen(0, 0, 0).1;
        }
    }
    tile.draw_state.fx_params = heights;
    Some(tile)
}

pub(super) fn build(hud: &Gameplay, view: &FieldView<'_>, out: &mut FieldInstances) {
    let mut visits = 0;
    let clock = (view.sim.session().binary_frame() % 2880) as f32 / 96.;
    for (_, g) in hud.guides() {
        let start = out.guides.len();
        out.counts.push(0);
        let Some(nodes) = resolve(view, g) else {
            continue;
        };
        let Ok(rgb) = u32::from_str_radix(g.color.trim_start_matches('#'), 16) else {
            continue;
        };
        let mut base = SpriteInstance {
            tint: [16, 8, 0].map(|shift| ((rgb >> shift) & 255u32) as f32 / 255.),
            alpha: f32::from(g.opacity) * 0.01,
            depth: match g.kind {
                Shape::Circle => 0.,
                Shape::Box => 1.,
                Shape::Route => 2.,
            },
            // The guide pipeline reuses the batch stride, never its rotation.
            rotation: [
                if g.animated { clock } else { 0. },
                f32::from(g.radius.unwrap_or(0)),
                0.,
            ],
            ..Default::default()
        };
        let segments = nodes.len().saturating_sub(1).max(1);
        for i in 0..segments {
            let a = nodes[i];
            let b = nodes.get(i + 1).copied().unwrap_or(a);
            base.uv_origin = a.map(|v| v as f32);
            base.uv_size = b.map(|v| v as f32);
            base.draw_state.fx_flags = (i == 0) as u32 + 2 * ((i + 1 == segments) as u32);
            candidates(g, a, b, |p| {
                if visits >= MAX_VISITS || out.guides.len() >= MAX_PATCHES {
                    return false;
                }
                visits += 1;
                if let Some(instance) = patch(view, p, &base) {
                    out.guides.push(instance);
                }
                true
            });
            base.rotation[2] += ((b[0] - a[0]) as f32).hypot((b[1] - a[1]) as f32);
        }
        *out.counts.last_mut().unwrap() = out.guides.len() - start;
        if visits >= MAX_VISITS || out.guides.len() >= MAX_PATCHES {
            break;
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn cells(kind: Shape, a: Cell, b: Cell, radius: Option<u8>) -> HashSet<Cell> {
        let mut seen = HashSet::new();
        let g = Guide {
            id: "a".into(),
            kind,
            points: vec![],
            radius,
            color: "#abcdef".into(),
            animated: true,
            opacity: 100,
        };
        candidates(&g, a, b, |p| {
            assert!(seen.insert(p));
            true
        });
        seen
    }
    #[test]
    fn ground_routes_use_bounded_coverage_in_both_directions() {
        for b in [[511, 511], [70, 131], [2, 500], [2, 1], [0, 0], [1, 320]] {
            let a = [2, 2];
            let s = cells(Shape::Route, a, b, None);
            assert!(s.len() <= 5 * 514);
            for k in 0..=5000 {
                let p = [0, 1].map(|i| {
                    (a[i] as f32 + (b[i] - a[i]) as f32 * k as f32 / 5000.).round() as i32
                });
                assert!(s.contains(&p));
            }
            assert!(s.contains(&a) && s.contains(&b));
            assert_eq!(s.len(), cells(Shape::Route, b, a, None).len());
        }
    }
    #[test]
    fn ground_region_masks_have_padding_and_preserve_map_edges() {
        let s = cells(Shape::Circle, [0, 0], [0, 0], Some(4));
        assert!(s.contains(&[0, 0]) && s.contains(&[-5, 0]));
        assert!(!s.contains(&[5, 5]));
        let s = cells(Shape::Box, [5, 7], [2, 3], None);
        assert_eq!(s.len(), 42);
        assert!(s.contains(&[1, 2]) && s.contains(&[6, 8]));
    }
}
