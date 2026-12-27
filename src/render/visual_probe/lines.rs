//! Receipts of actual Tactical laser and bolt primitives. No draw is
//! regenerated and no RNG, detail or visibility decision is repeated.
use crate::render::{
    laser::LaserDraw,
    surface_line::{SurfaceLine, SurfaceLineViewport},
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};

const MAX_PATHS: usize = 256;
const MAX_STORES: usize = 262144;
const LASER: u8 = 1;
const BOLT: u8 = 2;
const IMPACT: u8 = 1;
const BLOCKED: u8 = 2;
const ADMITTED: u8 = 4;
const FOREGROUND: u8 = 8;
const FEATHERED: u8 = 16;

struct Pixel {
    xy: [i32; 2],
    z: u32,
    mask: u8,
    path: u8,
}

#[derive(Default)]
pub(crate) struct LineTrace {
    paths: Vec<Value>,
    pixels: Vec<Pixel>,
    kind: u8,
    zoom: f32,
    omitted: usize,
    truncated: bool,
}

impl LineTrace {
    pub(crate) fn has_paths(&self) -> bool {
        !self.paths.is_empty()
    }

    pub(crate) fn laser(&mut self, laser: LaserDraw, viewport: SurfaceLineViewport) {
        self.kind = LASER;
        self.zoom = viewport.zoom;
        if self.paths.len() >= MAX_PATHS {
            self.truncated = true;
            return;
        }
        let screen = |x: i32, y: i32, z: i32| {
            let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
            [
                (sx - (viewport.camera[0] - viewport.clip[0]) as f32) * viewport.zoom,
                (sy - (viewport.camera[1] - viewport.clip[1]) as f32) * viewport.zoom,
            ]
        };
        let (a, b) = (laser.from, laser.to);
        self.paths.push(json!({"kind":"laser","source":[a.x,a.y,a.z],"target":[b.x,b.y,b.z],
            "start":screen(a.x,a.y,a.z),"end":screen(b.x,b.y,b.z),
            "tracking":laser.tracking,"age":laser.age,"duration":laser.duration,"width":laser.width}));
    }

    pub(crate) fn bolt(&mut self, line: SurfaceLine, viewport: SurfaceLineViewport) {
        self.kind = BOLT;
        self.zoom = viewport.zoom;
        if self.paths.len() >= MAX_PATHS {
            self.truncated = true;
            return;
        }
        let screen = |p: [i32; 2]| {
            [
                (p[0] + viewport.clip[0]) as f32 * viewport.zoom,
                (p[1] + viewport.clip[1]) as f32 * viewport.zoom,
            ]
        };
        self.paths.push(
            json!({"kind":"bolt","start":screen(line.from),"end":screen(line.to),
            "zAdjust":line.z_adjust}),
        );
    }

    pub(crate) fn pixel(&mut self, xy: [i32; 2], z: u32, mask: i32) {
        if self.pixels.len() >= MAX_STORES {
            self.omitted += 1;
            return;
        }
        self.pixels.push(Pixel {
            xy,
            z,
            mask: mask.clamp(0, 255) as u8,
            path: self.kind,
        });
    }

    /// Read the same native 16-bit gate as terrain_surface_lines.wgsl.
    /// Alpha, quantization and other tactical stores are later decisions:
    /// measure color change separately, never call "unchanged" a Z failure.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve(
        &self,
        size: [u32; 2],
        origin: [u32; 2],
        owners: &[Value],
        visible: Option<&[u8]>,
        depth: &[u8],
        before: &[u8],
        after: &mut Vec<u8>,
    ) -> Result<Value> {
        let [width, height] = size;
        let n = width as usize * height as usize;
        ensure!(
            depth.len() == 4 * n
                && before.len() == depth.len()
                && after.len() == depth.len()
                && visible.is_none_or(|m| m.len() == 3 * n),
            "inconsistent Tactical line readbacks"
        );
        ensure!(
            self.zoom.is_finite() && self.zoom > 0.0,
            "invalid Tactical line zoom"
        );
        let mut mask = vec![0u8; depth.len()];
        let mut examples = serde_json::Map::new();
        // A logical pixel draws a screen-aligned zoom square. Sample pixel
        // centers inside its half-open rectangle, including non-integer zoom.
        let bounds = |x: i32, limit: u32| {
            let start = x as f32 * self.zoom;
            ((start - 0.5).ceil() as u32).min(limit)
                ..((start + self.zoom - 0.5).ceil() as u32).min(limit)
        };
        for pixel in &self.pixels {
            for y in bounds(pixel.xy[1], height) {
                for x in bounds(pixel.xy[0], width) {
                    let i = (y * width + x) as usize;
                    let z = f32::from_le_bytes(depth[4 * i..4 * i + 4].try_into().unwrap());
                    ensure!((0.0..=1.0).contains(&z), "invalid Tactical Z sample");
                    let gate = (z * 65535.).round() as u32;
                    let flag = if pixel.mask == 255 {
                        IMPACT
                    } else if pixel.z == 0x10000 {
                        FOREGROUND
                    } else if pixel.z >= gate {
                        BLOCKED
                    } else {
                        ADMITTED
                    };
                    let max_delta = (0..3)
                        .map(|c| before[4 * i + c].abs_diff(after[4 * i + c]))
                        .max()
                        .unwrap();
                    let point = &mut mask[4 * i..4 * i + 4];
                    point[0] |= pixel.path;
                    point[1] |= flag;
                    if pixel.mask > 0 && pixel.mask < 255 {
                        point[1] |= FEATHERED
                    }
                    point[2] = max_delta;
                    point[3] = point[3].max(pixel.mask);
                    let owner = visible.and_then(|v| {
                        let idx =
                            u32::from_le_bytes([v[3 * i], v[3 * i + 1], v[3 * i + 2], 0]) as usize;
                        owners.get(idx.checked_sub(1)?)
                    });
                    let structure = owner.is_some_and(|o| o["kind"] == "Structure");
                    let key = match (flag, structure, max_delta > 0) {
                        (IMPACT, _, _) => "impactMasked",
                        (BLOCKED, true, _) => "buildingBlocked",
                        (BLOCKED, false, _) => "zRejected",
                        (FOREGROUND, true, true) => "buildingForegroundChanged",
                        (ADMITTED, true, true) => "buildingPassedChanged",
                        (_, _, true) => "changed",
                        _ => "unchanged",
                    };
                    if !examples.contains_key(key) {
                        examples.insert(key.to_owned(),json!({"point":[origin[0]+x,origin[1]+y],
                            "composition":[x,y],"path":if pixel.path==LASER{"laser"}else{"bolt"},
                            "z":pixel.z,"gate":gate,"impactMask":pixel.mask,"delta":max_delta,"owner":owner.cloned()}));
                    }
                }
            }
        }
        let mut tested = 0usize;
        let mut rejected = 0usize;
        let mut foreground = 0usize;
        let mut admitted = 0usize;
        let mut masked = 0usize;
        let mut altered = 0usize;
        let mut mixed = 0usize;
        for p in mask.chunks_exact(4).filter(|p| p[0] != 0) {
            tested += 1;
            rejected += usize::from(p[1] & BLOCKED != 0);
            admitted += usize::from(p[1] & ADMITTED != 0);
            foreground += usize::from(p[1] & FOREGROUND != 0);
            masked += usize::from(p[1] & IMPACT != 0);
            mixed += usize::from((p[1] & 0xf).count_ones() > 1);
            altered += usize::from(p[2] != 0);
        }
        *after = mask;
        Ok(
            json!({"paths":self.paths,"pathsLimited":self.truncated,"omittedStores":self.omitted,
            "screenPixels":tested,"zRejected":rejected,"foreground":foreground,"zPassed":admitted,
            "impactMasked":masked,"mixed":mixed,"colorChanged":altered,"examples":examples,
            "basis":"Submitted Tactical laser/bolt raster and GPU depth immediately before the batch. Color delta spans the entire line batch, including trails and radials. Pixel counts can overlap. Endpoints are in composition pixels and examples.point in presented pixels."}),
        )
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    #[test]
    fn provenance_distinguishes_depth_impact_and_unchanged_color() -> Result<()> {
        let mut trace = LineTrace {
            zoom: 1.0,
            kind: BOLT,
            ..LineTrace::default()
        };
        trace.pixel([0, 0], 30, 0);
        trace.pixel([1, 0], 29, 255);
        trace.kind = LASER;
        trace.pixel([2, 0], 65536, 0);
        let mut after = vec![0; 12];
        after[8] = 119;
        let depth = (30.0f32 / 65535.).to_le_bytes().repeat(3);
        let report = trace.resolve(
            [3, 1],
            [7, 9],
            &[json!({"kind":"Structure"})],
            Some(&[1, 0, 0, 1, 0, 0, 1, 0, 0]),
            &depth,
            &[0; 12],
            &mut after,
        )?;
        assert_eq!(report["zRejected"], 1);
        assert_eq!(
            report["examples"]["buildingBlocked"]["point"],
            json!([7, 9])
        );
        assert_eq!(report["impactMasked"], 1);
        assert_eq!(report["foreground"], 1);
        assert_eq!(report["colorChanged"], 1);
        assert_eq!(&after[8..12], &[LASER, FOREGROUND, 119, 0]);
        Ok(())
    }
}
