//! Freeze the *drawn* GLB pose. Retain original material, vertex, house mask and
//! animation transforms, never last frame's atlas coordinates. A detailed model
//! separates at authored nodes. A monolithic hull gets spatial triangle groups
//! in a second index buffer, built only on a heavy kill and shared by its type.
use super::*;
use std::ops::Range;

const CELLS: usize = 6;
const MAX_INDICES: usize = 768 * 1024;
const MAX_GROUPS: usize = 12;
const MAX_NODES: usize = 2048;

// Camera space is right, up, towards viewer. The scene is viewed at 30°
// above horizontal. The floor must not rotate with a tumbling fragment.
const UP: Vec3 = Vec3::new(0., 0.8660254, 0.5);

fn project_on_floor(bottom: f32) -> Mat4 {
    let plane = |v: Vec3| {
        let p = v - UP * v.dot(UP);
        Vec4::new(p.x, p.y, 0., 0.)
    };
    Mat4::from_cols(
        plane(Vec3::X),
        plane(Vec3::Y),
        plane(Vec3::Z),
        Vec4::new(f32::from_bits(SHADOW_LIGHT_X_BITS), bottom * UP.y, 0., 1.),
    )
}

/// Keep disconnected shells (tracks, wheels, armour plates) intact even if UV
/// seams duplicate vertices. A truly continuous hull falls back to face bins.
fn shell_centres(positions: &[[f32; 3]], indices: &[u32]) -> Vec<Vec3> {
    if positions.len() > 96_000 {
        return Vec::new();
    }
    fn root(parents: &mut [usize], mut i: usize) -> usize {
        while parents[i] != i {
            parents[i] = parents[parents[i]];
            i = parents[i];
        }
        i
    }
    let mut first = HashMap::with_capacity(positions.len());
    let mut parents = Vec::with_capacity(positions.len());
    for (i, p) in positions.iter().enumerate() {
        parents.push(
            *first
                .entry(p.map(|v| if v == 0. { 0 } else { v.to_bits() }))
                .or_insert(i),
        );
    }
    for tri in indices.chunks_exact(3) {
        let a = root(&mut parents, tri[0] as usize);
        for &i in &tri[1..] {
            let b = root(&mut parents, i as usize);
            parents[b] = a;
        }
    }
    let mut bounds = vec![None; positions.len()];
    let mut counts = vec![0usize; positions.len()];
    for &i in indices {
        let k = root(&mut parents, i as usize);
        grow(&mut bounds[k], Vec3::from(positions[i as usize]));
        counts[k] += 1;
    }
    indices
        .chunks_exact(3)
        .map(|tri| {
            let i = root(&mut parents, tri[0] as usize);
            if let Some(b) = bounds[i]
                && counts[i] * 3 <= indices.len() * 2
            {
                (Vec3::from(b.min) + Vec3::from(b.max)) * 0.5
            } else {
                tri.iter()
                    .map(|&v| Vec3::from(positions[v as usize]))
                    .sum::<Vec3>()
                    / 3.
            }
        })
        .collect()
}

pub(super) struct Cuts {
    indices: Vec<u8>,
    pub(super) ranges: Vec<[Range<u32>; CELLS]>,
    bounds: Vec<[Option<ModelBounds>; CELLS]>,
}

impl Cuts {
    fn new(model: &Model) -> Option<Self> {
        let count: usize = model
            .meshes
            .iter()
            .flat_map(|m| &m.primitives)
            .map(|p| p.indices.len())
            .sum();
        if count == 0 || count > MAX_INDICES {
            return None;
        }
        let mut indices = Vec::with_capacity(count * 4);
        let mut ranges = Vec::new();
        let mut bounds = Vec::new();
        let mut base = 0u32;
        // This order and the empty-primitive rule mirror GpuModel::upload.
        for (i, mesh) in model.meshes.iter().enumerate() {
            let mut cells = [None; CELLS];
            let whole = model.mesh_bounds(i);
            for p in mesh.primitives.iter().filter(|p| !p.indices.is_empty()) {
                let b = whole?;
                let size = Vec3::from(b.max) - Vec3::from(b.min);
                let mut axes = [0, 1, 2];
                axes.sort_by(|&a, &b| size[b].total_cmp(&size[a]));
                let mut bins: [Vec<u32>; CELLS] = std::array::from_fn(|_| Vec::new());
                let shells = shell_centres(&p.positions, &p.indices);
                for (tri_index, tri) in p.indices.chunks_exact(3).enumerate() {
                    let point = |k: usize| Vec3::from(p.positions[tri[k] as usize]);
                    let c = shells
                        .get(tri_index)
                        .copied()
                        .unwrap_or_else(|| (point(0) + point(1) + point(2)) / 3.0);
                    let tile = |axis: usize, n: usize| {
                        let u = (c[axis] - b.min[axis]) / size[axis].max(f32::EPSILON);
                        ((u * n as f32) as usize).min(n - 1)
                    };
                    let cell = tile(axes[0], 3) + 3 * tile(axes[1], 2);
                    for &v in tri {
                        bins[cell].push(base + v);
                        grow(&mut cells[cell], Vec3::from(p.positions[v as usize]));
                    }
                }
                ranges.push(bins.map(|bin| {
                    let first = (indices.len() / 4) as u32;
                    for v in bin {
                        indices.extend_from_slice(&v.to_le_bytes());
                    }
                    first..(indices.len() / 4) as u32
                }));
                base += p.positions.len() as u32;
            }
            bounds.push(cells);
        }
        Some(Self {
            indices,
            ranges,
            bounds,
        })
    }

    pub(super) fn upload(&self, device: &wgpu::Device) -> wgpu::Buffer {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Oreo GLB hull fragment indices"),
            contents: &self.indices,
            usage: wgpu::BufferUsages::INDEX,
        })
    }
}

fn grow(b: &mut Option<ModelBounds>, p: Vec3) {
    let b = b.get_or_insert(ModelBounds {
        min: p.to_array(),
        max: p.to_array(),
    });
    b.min = p.min(Vec3::from(b.min)).to_array();
    b.max = p.max(Vec3::from(b.max)).to_array();
}

#[derive(Clone, Copy)]
struct Frozen {
    node: usize,
    bounds: ModelBounds,
    camera: Mat4,
    viewer: Vec3,
}

pub(crate) struct ModelShard {
    pub(crate) gun: bool,
    floor: f32,
    center: Vec3,
    nodes: Vec<Frozen>,
    cut: Option<(Arc<Cuts>, usize)>,
}

impl ModelShard {
    fn lowest(&self, turn: Mat4) -> f32 {
        let mut low = f32::INFINITY;
        for n in &self.nodes {
            let m = turn * n.camera;
            // Select the lowest support corner along the fixed vertical
            // directly. No mesh scan while rotating or after touchdown.
            let support = |a: Vec4, i: usize| {
                let slope = a.truncate().dot(UP);
                slope
                    * if slope < 0. {
                        n.bounds.max[i]
                    } else {
                        n.bounds.min[i]
                    }
            };
            low = low.min(
                m.w_axis.truncate().dot(UP)
                    + support(m.x_axis, 0)
                    + support(m.y_axis, 1)
                    + support(m.z_axis, 2),
            );
        }
        low
    }

    pub(crate) fn seat(&self, rotation: glam::Quat) -> f32 {
        (self.floor - self.lowest(self.transform(rotation))) * UP.y
    }

    pub(crate) fn cost(&self, pose: &ModelPose) -> usize {
        let m = &pose.model.model;
        self.nodes
            .iter()
            .filter_map(|n| m.nodes[n.node].mesh)
            .map(|mesh| m.meshes[mesh].primitives.len())
            .sum()
    }

    fn new(nodes: Vec<Frozen>, gun: bool, cut: Option<(Arc<Cuts>, usize)>) -> Option<Self> {
        let mut bounds = None;
        for node in &nodes {
            for corner in box_corners(node.bounds) {
                let point = node.camera.transform_point3(corner);
                if !point.is_finite() || point.abs().max_element() > 2048.0 {
                    return None;
                }
                grow(&mut bounds, point);
            }
        }
        let b = bounds?;
        let center = (Vec3::from(b.min) + Vec3::from(b.max)) * 0.5;
        Some(Self {
            gun,
            floor: 0.,
            nodes,
            center,
            cut,
        })
    }

    fn transform(&self, rotation: glam::Quat) -> Mat4 {
        Mat4::from_translation(self.center)
            * Mat4::from_quat(rotation)
            * Mat4::from_translation(-self.center)
    }
}

impl Layout {
    fn freeze(&mut self, cache: &mut PoseCache, pose: &ModelPose, split: bool) -> Vec<ModelShard> {
        let model = &pose.model.model;
        let mut body = Vec::new();
        let mut gun = Vec::new();
        for (idx, part, f) in self.drawn(ModelNodes::Unit, pose.gun) {
            let viewer = pose.matrices[idx]
                .transform_vector3(Vec3::Z)
                .normalize_or(Vec3::Z);
            for (node, world) in part.posed(model, f.map(|i| pose.frames[i]), cache) {
                let Some(bounds) = node.local else { continue };
                if body.len() + gun.len() >= MAX_NODES {
                    return Vec::new();
                }
                let camera = pose.matrices[idx] * self.to_voxels * world;
                let list = if idx == 0 { &mut body } else { &mut gun };
                list.push(Frozen {
                    node: node.node,
                    bounds,
                    camera,
                    viewer,
                });
            }
        }
        let mut shards = Vec::new();
        if split && body.len() <= 2 {
            if self.fracture.is_none() {
                self.fracture = Cuts::new(model).map(Arc::new);
            }
            if let Some(cuts) = self.fracture.as_ref() {
                for node in &body {
                    let Some(mesh) = model.nodes[node.node].mesh else {
                        continue;
                    };
                    for (cell, bounds) in cuts.bounds[mesh].iter().enumerate() {
                        let Some(bounds) = *bounds else { continue };
                        if let Some(s) = ModelShard::new(
                            vec![Frozen { bounds, ..*node }],
                            false,
                            Some((Arc::clone(cuts), cell)),
                        ) {
                            shards.push(s);
                        }
                    }
                }
            }
        }
        if shards.is_empty() && !body.is_empty() {
            if split && body.len() > MAX_GROUPS {
                let centre = |n: &Frozen| {
                    n.camera.transform_point3(
                        (Vec3::from(n.bounds.min) + Vec3::from(n.bounds.max)) * 0.5,
                    )
                };
                body.sort_by(|a, b| centre(a).x.total_cmp(&centre(b).x));
            }
            // Keep large authored assemblies bounded without discarding nodes.
            let size = if split {
                body.len().div_ceil(MAX_GROUPS)
            } else {
                body.len()
            };
            for group in body.chunks(size) {
                if let Some(s) = ModelShard::new(group.to_vec(), false, None) {
                    shards.push(s);
                }
            }
        }
        // A section kill ejects the gun and barrel as a single rigid assembly.
        let size = if split {
            gun.len().div_ceil(3).max(1)
        } else {
            gun.len().max(1)
        };
        for group in gun.chunks(size) {
            if let Some(s) = ModelShard::new(group.to_vec(), true, None) {
                shards.push(s);
            }
        }
        let floor = shards
            .iter()
            .map(|s| s.lowest(Mat4::IDENTITY))
            .fold(f32::INFINITY, f32::min);
        for s in &mut shards {
            s.floor = floor;
        }
        shards
    }
}

impl ModelFrame {
    pub(crate) fn fracture(&mut self, pose: &ModelPose, split: bool) -> Vec<ModelShard> {
        let model = self.hold(&pose.model);
        let (layout, cache) = self
            .layouts
            .entry(model)
            .or_insert_with(|| (Layout::of(&pose.model), PoseCache::default()));
        layout.freeze(cache, pose, split)
    }

    pub(crate) fn fragment(
        &mut self,
        pose: &ModelPose,
        shard: &ModelShard,
        rotation: glam::Quat,
        shadow: bool,
    ) -> Option<ModelImage> {
        let turn = shard.transform(rotation);
        let turn = if shadow {
            project_on_floor(shard.floor) * turn
        } else {
            turn
        };
        let mut extents = Extents::new();
        let mut draws = Vec::with_capacity(shard.nodes.len());
        for n in &shard.nodes {
            let camera = turn * n.camera;
            extents.add(camera, n.bounds);
            draws.push((n.node, camera, rotation * n.viewer));
        }
        let rect = extents.rect()?;
        if rect[2] > 512 || rect[3] > 512 {
            return None;
        }
        self.allocate(Placed {
            model: Arc::clone(&pose.model),
            corner: [0; 2],
            rect,
            draws,
            cut: shard.cut.clone(),
            ramp: pose.ramp,
            shadow,
            light: pose.light,
        })
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    fn fixture() -> ModelPose {
        let glb = crate::assets::model_file::test_glb::box_model(
            2.,
            1.,
            4.,
            &["turret", "barrel", "turret2", "shadow"],
        );
        let mut m = Model::from_glb(&glb).unwrap();
        // The parser fixture may provide just a single triangle. Use a closed hull.
        let body = m.part(ModelPart::Body).unwrap();
        let mesh = m.nodes[body].mesh.unwrap();
        let p = &mut m.meshes[mesh].primitives[0];
        p.positions = box_corners(ModelBounds {
            min: [-1., -0.5, -2.],
            max: [1., 0.5, 2.],
        })
        .map(|p| p.to_array())
        .to_vec();
        p.indices = vec![
            0, 1, 3, 0, 3, 2, 4, 7, 5, 4, 6, 7, 0, 2, 6, 0, 6, 4, 1, 5, 7, 1, 7, 3, 0, 4, 5, 0, 5,
            1, 2, 3, 7, 2, 7, 6,
        ];
        ModelPose {
            model: Arc::new(DeclaredModel::for_test(Arc::new(m), 256)),
            matrices: [
                Mat4::from_rotation_z(0.1),
                Mat4::from_rotation_x(0.7),
                Mat4::from_rotation_x(1.1),
            ],
            gun: Some(0),
            frames: [0, 0],
            ramp: Some([[37, 118, 84]; 16]),
            light: ModelLight::Unit,
        }
    }

    #[test]
    fn debris_projects_the_frozen_silhouette_and_touches_the_same_ground_after_a_turn() {
        let pose = fixture();
        let mut layout = Layout::of(&pose.model);
        let shards = layout.freeze(&mut PoseCache::default(), &pose, true);
        assert!(shards.len() >= 3);
        let rotation = glam::Quat::from_rotation_y(1.52);
        for s in &shards {
            let a = project_on_floor(s.floor);
            let low = a.transform_point3(s.center);
            assert!(
                a.transform_point3(s.center + UP * 73.)
                    .abs_diff_eq(low, 0.0001)
            );
            let turn = s.transform(rotation);
            let seated = Mat4::from_translation(UP * (s.seat(rotation) / UP.y)) * turn;
            let bottom = s
                .nodes
                .iter()
                .flat_map(|n| {
                    box_corners(n.bounds).map(|p| (seated * n.camera).transform_point3(p).dot(UP))
                })
                .fold(f32::INFINITY, f32::min);
            assert!((bottom - s.floor).abs() < 0.0002);
        }
    }

    #[test]
    fn uv_seams_do_not_sever_independent_wheels() {
        let positions = [
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [-0., 1., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [5., 0., 0.],
            [6., 0., 0.],
            [6., 1., 0.],
        ];
        let centres = shell_centres(&positions, &[0, 1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(centres[0], centres[1]);
        assert_ne!(centres[0], centres[2]);
    }

    #[test]
    fn closed_hull_assigns_each_triangle_once_without_changing_winding() {
        let pose = fixture();
        let model = &pose.model.model;
        let cuts = Cuts::new(model).unwrap();
        let mut base = 0;
        for (p, parts) in model
            .meshes
            .iter()
            .flat_map(|m| &m.primitives)
            .filter(|p| !p.indices.is_empty())
            .zip(&cuts.ranges)
        {
            let mut orig: Vec<_> = p
                .indices
                .chunks_exact(3)
                .map(|tri| [base + tri[0], base + tri[1], base + tri[2]])
                .collect();
            let mut broken: Vec<_> = parts
                .iter()
                .flat_map(|r| {
                    cuts.indices[r.start as usize * 4..r.end as usize * 4]
                        .chunks_exact(12)
                        .map(|tri| {
                            std::array::from_fn::<_, 3, _>(|i| {
                                u32::from_le_bytes(tri[i * 4..i * 4 + 4].try_into().unwrap())
                            })
                        })
                })
                .collect();
            orig.sort_unstable();
            broken.sort_unstable();
            assert_eq!(orig, broken);
            base += p.positions.len() as u32;
        }
    }

    #[test]
    fn keeps_selected_gun_rigid_then_splits_single_mesh_and_reuses_topology() {
        let pose = fixture();
        let mut layout = Layout::of(&pose.model);
        let mut cache = PoseCache::default();
        let pieces = layout.freeze(&mut cache, &pose, false);
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[1].nodes.len(), 2);
        assert!(layout.fracture.is_none());
        let pieces = layout.freeze(&mut cache, &pose, true);
        assert!(pieces.iter().filter(|p| !p.gun).count() >= 3);
        for p in &pieces {
            assert!(
                p.transform(glam::Quat::IDENTITY)
                    .abs_diff_eq(Mat4::IDENTITY, 0.0001)
            );
            let turn = p.transform(glam::Quat::from_rotation_y(1.5));
            assert!(
                turn.transform_point3(p.center)
                    .abs_diff_eq(p.center, 0.0001)
            );
        }
        let cuts = layout.fracture.clone().unwrap();
        let parts = layout.freeze(&mut cache, &ModelPose { gun: None, ..pose }, true);
        assert!(parts.iter().all(|p| !p.gun));
        assert!(Arc::ptr_eq(&cuts, layout.fracture.as_ref().unwrap()));
    }
}
