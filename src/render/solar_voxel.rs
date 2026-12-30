//! Articulated ground silhouettes for procedural terrain maps. Owned by
//! the match's UnitAtlas, so changing mods never reuses a namesake's VXL.
//! A draw is queued only for a visible body, and admitted only once the
//! tactical plan has also admitted its ground shadow.
mod geometry;
mod pass;

use super::{
    batch::CameraUniform,
    unit_atlas::{UnitAtlas, UnitModel},
};
use crate::rules::voxel_asset_catalog::{VoxelPart, voxel_tilt_half_sizes};
use geometry::Hull;
use glam::{Mat4, Vec3, Vec4};
use std::{collections::HashMap, ops::Range};

const CACHE: usize = 48 * 1024 * 1024;
const MAX_PARTS: usize = 2048;
const DRAW_LIMIT: usize = 16000;
const INDEX_BUDGET: usize = 9_000_000;

#[derive(Default)]
struct FrameBudget {
    indices: usize,
    remaining_area: f64,
}

impl FrameBudget {
    fn new([width, height]: [f32; 2], zoom: f32) -> Self {
        if ![width, height, zoom]
            .into_iter()
            .all(|v| v.is_finite() && v > 0.)
        {
            return Self::default();
        }
        // Eight full screens of unclipped raster area. Leave headroom for
        // dense formations on smaller targets and cap total work at UHD.
        let pixels = (f64::from(width) * f64::from(height)).clamp(1920. * 1080., 3840. * 2160.);
        Self {
            indices: 0,
            remaining_area: 8. * pixels / f64::from(zoom).powi(2),
        }
    }

    fn reserve(&mut self, indices: usize, area: f64) -> bool {
        if indices > INDEX_BUDGET - self.indices || !(area > 0. && area <= self.remaining_area) {
            return false;
        }
        self.indices += indices;
        self.remaining_area -= area;
        true
    }
}

#[derive(Default)]
pub(crate) struct Casters {
    view: Option<([f32; 2], Clip)>,
    groups: HashMap<String, Option<Group>>,
    parts: Vec<Part>,
    proposals: HashMap<u64, (Range<usize>, f64)>,
    staging: Vec<(usize, Placement)>,
    total: usize,
    draws: usize,
    budget: FrameBudget,
    pipeline: Option<pass::Pass>,
    reported: bool,
}

struct Group {
    hull: Range<usize>,
    guns: Vec<[Range<usize>; 2]>,
    half: [f32; 2],
}

struct Part {
    source: VoxelPart,
    slot: usize,
    unit: f32,
    local: Mat4,
    extent: Vec3,
    face_area: Vec3,
    faces: Option<Hull>,
    index_count: usize,
    buffers: Option<pass::Buffers>,
    poses: Vec<Placement>,
}

// Each row maps VXL lattice coordinates directly into the active world
// projection. Camera changes do not invalidate the geometry.
type Pose = [[f32; 4]; 2];

#[derive(Clone, Copy)]
struct Placement {
    pose: Pose,
    origin: [f32; 2],
}

impl Placement {
    fn at_camera(self, camera: [f32; 2]) -> Pose {
        let mut pose = self.pose;
        for axis in 0..2 {
            // Quantize only the common VXL anchor. Rounding the matrix
            // translation itself would snap rotating barrels and the sun.
            let anchor = self.origin[axis];
            pose[axis][3] += (anchor - camera[axis] + 0.5).floor() - anchor;
        }
        pose
    }
}

fn raster_offset(zoom: f32) -> f32 {
    if zoom == 1. { 0. } else { 0.015625 }
}

/// The sunlight scissor in camera-relative world pixels. The native body
/// admission includes a wide margin for bookkeeping and cannot be narrowed.
#[derive(Clone, Copy)]
struct Clip {
    camera: [f32; 2],
    lo: [f32; 2],
    hi: [f32; 2],
}

impl Clip {
    fn new(camera: CameraUniform, tactical: [u32; 4]) -> Option<Self> {
        let zoom = camera.zoom;
        let [x, y, w, h] = tactical.map(|p| p as f32);
        if w == 0. || h == 0. || !camera.camera_pos.into_iter().all(f32::is_finite) {
            return None;
        }
        // Invert the same pixel transform as pass::Pass::paint. Keep the
        // taps of soft_vehicle_shadow plus one raster pixel for edge rounding.
        let offset = raster_offset(zoom);
        let pad = (zoom * 0.86).round_ties_even().clamp(1., 3.) + 1.;
        Some(Self {
            camera: camera.camera_pos,
            lo: [x, y].map(|p| (p - offset - pad) / zoom),
            hi: [x + w, y + h].map(|p| (p - offset + pad) / zoom),
        })
    }

    fn intersects(self, placement: Placement, extent: Vec3) -> bool {
        // The support of a signed affine row over the full limb lattice
        // bounds every vertex, including an animated barrel or a long cast.
        let pose = placement.at_camera(self.camera);
        for (axis, row) in pose.into_iter().enumerate() {
            let span = Vec4::from(row).truncate() * extent;
            let left = row[3] + span.min(Vec3::ZERO).element_sum();
            let right = row[3] + span.max(Vec3::ZERO).element_sum();
            if right < self.lo[axis] || left > self.hi[axis] {
                return false;
            }
        }
        true
    }
}

fn project(matrix: Mat4, origin: [f32; 2], bottom: f32, sun: [f32; 2]) -> Pose {
    // The body view looks down at 30 degrees. Undo its pitch for height;
    // screen Y is the negated second row. A unit rise along Z has no
    // horizontal footprint until the light is applied.
    let x = matrix.row(0);
    let y = matrix.row(1);
    let height = y * 0.8660254 + matrix.row(2) * 0.5;
    let rise = height - Vec4::W * bottom;
    [
        (x + Vec4::W * origin[0] + rise * sun[0]).to_array(),
        (-y + rise * 0.8660254 + Vec4::W * origin[1] + rise * (sun[1] * 0.5)).to_array(),
    ]
}
fn floor(matrix: Mat4, extent: Vec3) -> f32 {
    let up = matrix.row(1) * 0.8660254 + matrix.row(2) * 0.5;
    up.w + up.truncate().min(Vec3::ZERO).dot(extent)
}

// The three 2x2 minors scale the areas of YZ, ZX and XY faces. Count
// overlapping layers separately, as the R8 pass draws every exposed face.
fn projected_area(pose: Pose, face_area: Vec3) -> f64 {
    let [u, v] = pose.map(|row| Vec4::from(row).truncate());
    let minors = u.cross(v).abs();
    // An oblique line can retain a few rounding bits after the camera and
    // HVA multiplies. A relative tolerance keeps small, well-shaped plates.
    let scale = u.abs().max_element() * v.abs().max_element();
    if scale.is_finite() && minors.max_element() <= 8. * f32::EPSILON * scale {
        return 0.;
    }
    f64::from(minors.dot(face_area))
}

fn hull_bottom(sections: impl Iterator<Item = (Mat4, Vec3, Vec3)>, sun: [f32; 2]) -> Option<f32> {
    // HVA can hide a limb by collapsing it at a point below the vehicle.
    // Translation and ground height affect only the last column.
    let bottom = sections
        .filter(|&(m, _, area)| projected_area(project(m, [0.; 2], 0., sun), area) > 0.)
        .map(|(m, extent, _)| floor(m, extent))
        .fold(f32::INFINITY, f32::min);
    bottom.is_finite().then_some(bottom)
}

impl Casters {
    pub(crate) fn begin(
        &mut self,
        sun: Option<[f32; 2]>,
        camera: CameraUniform,
        tactical: [u32; 4],
    ) {
        self.budget = FrameBudget::new(camera.screen_size, camera.zoom);
        self.view = sun
            .filter(|_| self.budget.remaining_area > 0.)
            .and_then(|sun| Some((sun, Clip::new(camera, tactical)?)));
        self.draws = 0;
        self.proposals.clear();
        self.staging.clear();
        for p in &mut self.parts {
            p.poses.clear();
        }
    }
    fn prepare(&mut self, model: &UnitModel) -> Option<Group> {
        let body = model.body.as_ref()?;
        let half = voxel_tilt_half_sizes(body.vxl())?;
        let mut parts = Vec::new();
        let mut work = 2_000_000usize;
        let mut room = Hull::budget(CACHE.checked_sub(self.total)?);
        let space = room;
        let base = self.parts.len();
        if model.gun_count() > 128 {
            return None;
        }
        let mut add = |part: Option<&VoxelPart>| -> Option<Range<usize>> {
            let start = base + parts.len();
            if let Some(source) = part {
                let limbs = &source.vxl().limbs;
                work = work.checked_sub(limbs.len())?;
                if limbs.len() > 256 {
                    return None;
                }
                let unit = limbs.first().map_or(1., |l| l.scale);
                for (slot, l) in limbs.iter().enumerate() {
                    if l.voxels.is_empty() {
                        continue;
                    }
                    if parts.len() >= 256 || base + parts.len() >= MAX_PARTS {
                        return None;
                    }
                    let faces = Hull::from_part(l, &mut work, &mut room)?;
                    if faces.indices.is_empty() {
                        continue;
                    }
                    let extent = Vec3::new(l.size_x as f32, l.size_y as f32, l.size_z as f32);
                    let [x, y, z, r, b, h] = l.bounds;
                    let lo = Vec3::new(x, y, z);
                    let local = Mat4::from_translation(lo)
                        * Mat4::from_scale((Vec3::new(r, b, h) - lo) / extent);
                    if !local.is_finite() {
                        return None;
                    }
                    parts.push(Part {
                        source: source.clone(),
                        slot,
                        unit,
                        local,
                        extent,
                        face_area: Vec3::from_array(faces.face_area.map(|a| a as f32)),
                        index_count: faces.indices.len(),
                        faces: Some(faces),
                        buffers: None,
                        poses: Vec::new(),
                    });
                }
            }
            Some(start..base + parts.len())
        };
        let hull = add(Some(body))?;
        if hull.is_empty() {
            return None;
        }
        let mut guns = Vec::new();
        for i in 0..model.gun_count() {
            let (g, b) = model.gun_parts(i as i32);
            guns.push([add(g)?, add(b)?]);
        }
        debug_assert_eq!(
            parts
                .iter()
                .filter_map(|p| p.faces.as_ref())
                .map(|m| m.bytes())
                .sum::<usize>(),
            space - room
        );
        self.total += space - room;
        self.parts.extend(parts);
        Some(Group { hull, guns, half })
    }
    pub(crate) fn queue(
        &mut self,
        atlas: &UnitAtlas,
        owner: u64,
        name: &str,
        gun: Option<usize>,
        frames: [u32; 3],
        origin: [f32; 2],
        pose: impl FnOnce([f32; 2]) -> [Mat4; 3],
    ) {
        let Some((sun, clip)) = self.view else {
            return;
        };
        if !origin.into_iter().all(f32::is_finite) || self.staging.len() >= DRAW_LIMIT {
            return;
        }
        if !self.groups.contains_key(name) {
            if self.groups.len() >= 2048 {
                return;
            }
            let group = atlas.solar_model(name).and_then(|m| self.prepare(m));
            if group.is_none() {
                log::debug!(
                    "Solar projection unavailable for {name}, retaining the contact shadow"
                );
            }
            self.groups.insert(name.to_owned(), group);
        }
        let Some(group) = self.groups[name].as_ref() else {
            return;
        };
        let draw = pose(group.half);
        let [turret, barrel] = gun
            .and_then(|g| group.guns.get(g))
            .cloned()
            .unwrap_or_default();
        let ranges = [group.hull.clone(), turret, barrel];
        let count = ranges.iter().map(|r| r.len()).sum::<usize>();
        if self.staging.len() + count > DRAW_LIMIT {
            return;
        }
        let matrix = |layer: usize, i: usize| {
            let p = &self.parts[i];
            let raw = p.source.hva().and_then(|h| {
                h.get_transform(frames[layer], p.slot as u32)
                    .or_else(|| h.get_transform(0, p.slot as u32))
            });
            super::vehicle_mesh::limb_matrix(draw[layer], raw, p.unit, p.local)
        };
        let hull = group.hull.clone().map(|i| {
            let p = &self.parts[i];
            (matrix(0, i), p.extent, p.face_area)
        });
        let Some(bottom) = hull_bottom(hull, sun) else {
            return;
        };
        let start = self.staging.len();
        let mut area = 0.;
        let mut visible = false;
        for (layer, parts) in ranges.into_iter().enumerate() {
            for i in parts {
                let m = matrix(layer, i);
                let data = project(m, origin, bottom, sun);
                let coverage = projected_area(data, self.parts[i].face_area);
                area += coverage;
                if !m.is_finite() || !area.is_finite() || area > self.budget.remaining_area {
                    self.staging.truncate(start);
                    return;
                }
                if coverage == 0. {
                    continue;
                }
                // Reject a malformed transform as one unit, not a floating gun.
                let bounds = m.transform_point3(self.parts[i].extent * 0.5);
                let radius = m.x_axis.abs() * self.parts[i].extent.x
                    + m.y_axis.abs() * self.parts[i].extent.y
                    + m.z_axis.abs() * self.parts[i].extent.z;
                if !data.iter().flatten().all(|x| x.is_finite())
                    || !bounds.is_finite()
                    || bounds.abs().max_element() > 1024.
                    || radius.max_element() > 2048.
                {
                    self.staging.truncate(start);
                    return;
                }
                let placement = Placement { pose: data, origin };
                visible = visible || clip.intersects(placement, self.parts[i].extent);
                self.staging.push((i, placement));
            }
        }
        // One visible limb keeps the entire vehicle. Otherwise release the
        // staging slots now and charge neither fill nor indices at admission.
        if !visible {
            self.staging.truncate(start);
            return;
        }
        self.proposals
            .insert(owner, (start..self.staging.len(), area));
    }

    pub(crate) fn admit(&mut self, id: u64) -> bool {
        let Some((range, area)) = self.proposals.remove(&id) else {
            return false;
        };
        let packet = &self.staging[range];
        let extra = packet
            .iter()
            .map(|(i, _)| self.parts[*i].index_count)
            .sum::<usize>();
        // Charge only admitted vehicles. Reject hull, turret and barrel together.
        if !self.budget.reserve(extra, area) {
            return false;
        }
        self.draws += packet.len();
        for &(index, pose) in packet {
            self.parts[index].poses.push(pose);
        }
        true
    }
    pub(crate) fn any(&self) -> bool {
        self.draws != 0
    }
    pub(crate) fn paint(
        &mut self,
        gpu: &super::gpu::GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        camera: CameraUniform,
        mask: &wgpu::TextureView,
    ) {
        if self.draws == 0 {
            return;
        }
        let pipeline = self
            .pipeline
            .get_or_insert_with(|| pass::Pass::new(gpu.device()));
        pipeline.paint(&mut self.parts, gpu, encoder, camera, mask);
        if !self.reported {
            log::info!(
                "Landscape sunlight: VXL section silhouettes active ({} section instances, {} triangles, {} KiB retained)",
                self.draws,
                self.budget.indices / 3,
                self.total / 1024
            );
            self.reported = true;
        }
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    fn camera(zoom: f32) -> CameraUniform {
        CameraUniform {
            camera_pos: [100.25, -23.375],
            screen_size: [1920., 1080.],
            zoom,
            ..CameraUniform::zeroed()
        }
    }

    #[test]
    fn tactical_clip_uses_composition_pixels_snapped_anchors_and_filter_taps() {
        let hits = |zoom, dx, dy| {
            let camera = camera(zoom);
            let clip = Clip::new(camera, [80, 40, 300, 200]).unwrap();
            let [x, y] = [camera.camera_pos[0] + dx, camera.camera_pos[1] + dy];
            let square = Placement {
                origin: [x, y],
                pose: [[1., 0., 0., x], [0., 1., 0., y]],
            };
            clip.intersects(square, Vec3::ONE)
        };
        // At 2x a one-unit square ends at pixel 76 or 78 depending on
        // anchor rounding. The first is outside even the three-pixel halo.
        assert!(!hits(2., 37.49, 50.));
        assert!(hits(2., 37.51, 50.));
        assert!(!hits(2., 70., 17.49));
        assert!(hits(2., 70., 17.51));
        assert!(hits(2., 191., 121.));
        assert!(!hits(2., 192., 121.));
        assert!(!hits(2., 191., 122.));
        // At half zoom the right edge includes two extra render pixels,
        // with the non-native raster offset applied before clipping.
        assert!(hits(0.5, 763., 80.));
        assert!(!hits(0.5, 764., 80.));
        assert!(hits(1., 382., 100.));
        assert!(!hits(1., 383., 100.));
        assert!(hits(4., 95., 30.));
        assert!(!hits(4., 96., 30.));
    }

    #[test]
    fn only_the_projected_volume_must_reach_the_view() {
        let camera = camera(1.);
        let clip = Clip::new(camera, [100, 50, 300, 130]).unwrap();
        let m = Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_3);
        let reaches = |x, sun, height| {
            let origin = [camera.camera_pos[0] + x, camera.camera_pos[1] + 100.];
            let placement = Placement {
                origin,
                pose: project(m, origin, 0., sun),
            };
            clip.intersects(placement, Vec3::new(8., 4., height))
        };
        // The hull stays in the native admission margin. A taller section
        // can reach the battlefield from either side as the sun moves.
        assert!(!reaches(450., [-2., 0.8], 20.));
        assert!(reaches(450., [-2., 0.8], 40.));
        assert!(!reaches(450., [2., 0.8], 40.));
        assert!(!reaches(30., [2., 0.8], 20.));
        assert!(reaches(30., [2., 0.8], 40.));
        assert!(!reaches(30., [-2., 0.8], 40.));
    }

    #[test]
    fn invalid_view_or_inactive_sun_cannot_reuse_a_previous_clip() {
        let mut c = Casters::default();
        let sun = Some([1., 0.5]);
        let area = [10, 5, 1024, 600];
        c.begin(sun, camera(2.), area);
        assert!(c.view.is_some());
        c.begin(sun, camera(2.), [10, 5, 0, 600]);
        assert!(c.view.is_none());
        c.begin(sun, camera(f32::NAN), area);
        assert!(c.view.is_none());
        c.begin(None, camera(2.), area);
        assert!(c.view.is_none());
    }

    #[test]
    fn solar_cast_respects_the_footpoint_and_uses_physical_height() {
        let m = Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_3);
        let test = |sun, p: Vec4| project(m, [87., 133.], -5., sun).map(|r| Vec4::from(r).dot(p));
        let foot = Vec4::new(3., 0., -5., 1.);
        let head = Vec4::new(3., 0., 15., 1.);
        for sun in [[1., -1.], [-2., 0.5], [0., 0.]] {
            let [x, y] = test(sun, foot);
            let base = 133. - (m * foot).y;
            assert!((x - 90.).abs() < 0.001 && (y - base).abs() < 0.001);
            let [u, v] = test(sun, head);
            assert!((u - x - 20. * sun[0]).abs() < 0.001 && (v - y - 10. * sun[1]).abs() < 0.001);
        }
    }
    #[test]
    fn every_limb_uses_the_same_rounded_anchor() {
        let a = Placement {
            pose: [[1., 0., 0., 37.5], [0., 1., 0., -12.25]],
            origin: [38., -12.],
        };
        let centered = a.at_camera([22.38, -13.35]);
        assert_eq!(centered[0][3], 15.5);
        assert_eq!(centered[1][3], 0.75);
        assert_eq!(centered, a.at_camera([22.15, -13.24]));
    }

    #[test]
    fn collapsed_sections_do_not_ground_the_body_or_admit_a_lone_gun() {
        let camera = Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_3);
        let section = |z: f32, scale: Vec3| {
            let m = camera * Mat4::from_translation(Vec3::Z * z) * Mat4::from_scale(scale);
            (m, Vec3::ONE, Vec3::splat(2.))
        };
        let point = section(-128., Vec3::ZERO);
        let line = section(-90., Vec3::X);
        // A flat plate still has area even though its 3D determinant is zero.
        let plate = section(-5., Vec3::new(1., 1., 0.));
        for sun in [[0.34, 0.49], [-1.96, 0.8]] {
            let bottom = hull_bottom([point, plate, line].into_iter(), sun).unwrap();
            assert!((bottom + 5.).abs() < 0.001);
            assert!(hull_bottom([line, point].into_iter(), sun).is_none());
        }
    }

    #[test]
    fn projected_area_counts_both_windings_and_ignores_translation() {
        let [u, v] = [[2., -1., 3., 71.], [1., 3., 4., -53.]];
        let faces = Vec3::new(24., 24., 18.);
        // The signed minors are -13, -5 and 7.
        assert_eq!(projected_area([u, v], faces), 558.);
        assert_eq!(projected_area([v, u], faces), 558.);
        assert_eq!(projected_area([u, u], faces), 0.);
        let line = [[1., 3., 5., 0.], [0.7, 2.1, 3.5000002, 0.]];
        assert_eq!(projected_area(line, faces), 0.);
        let plate = [[0.0001, 0., 0., 0.], [0., 0.0001, 0., 0.]];
        assert!(projected_area(plate, faces) > 0.);
    }

    #[test]
    fn fill_budget_scales_with_zoom_and_rejects_whole_overlapping_vehicles() {
        let uhd = [3840., 2160.];
        let mut b = FrameBudget::new(uhd, 1.);
        let full = b.remaining_area;
        assert_eq!(FrameBudget::new(uhd, 2.).remaining_area, full / 4.);
        assert_eq!(FrameBudget::new([7680., 4320.], 1.).remaining_area, full);
        assert_eq!(FrameBudget::new(uhd, f32::NAN).remaining_area, 0.);
        // 128 separate horizontal layers, each 128 by 64 projected pixels.
        let pose = [[128., 0., 0., 0.], [0., 64., 0., 0.]];
        let layers = projected_area(pose, Vec3::splat(256.));
        assert_eq!(layers, 2_097_152.);
        for _ in 0..31 {
            assert!(b.reserve(4608, layers));
        }
        let left = b.remaining_area;
        assert!(!b.reserve(4608, layers));
        assert!(!b.reserve(INDEX_BUDGET, 1.));
        assert_eq!((b.indices, b.remaining_area), (31 * 4608, left));
        assert!(b.reserve(36, 4096.));

        // A dense ordinary formation stays within both limits at native zoom.
        let mut ordinary = FrameBudget::new(uhd, 1.);
        assert!(ordinary.reserve(2048 * 4096, 2048. * 24_000.));
    }

    #[test]
    fn beginning_a_frame_drops_unadmitted_and_previously_drawn_units() {
        let mut c = Casters::default();
        c.proposals.insert(5, (0..0, 1.));
        c.draws = 15;
        c.begin(None, camera(1.), [0, 0, 1920, 1080]);
        assert!(!c.any() && !c.admit(5));
    }
}
