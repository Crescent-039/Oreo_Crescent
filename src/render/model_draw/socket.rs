//! Read only the pose already accepted for drawing. Marker nodes need no
//! mesh, and a marker on an alternate or hidden gun is unavailable.
use super::*;

type Markers = HashMap<String, Option<(ModelPart, usize)>>;

pub(super) struct Names(std::sync::OnceLock<Markers>);
impl Default for Names {
    fn default() -> Self {
        Self(std::sync::OnceLock::new())
    }
}

fn index(model: &Model) -> Markers {
    let mut names = Markers::new();
    let mut seen = vec![false; model.nodes.len()];
    for (root, node) in model.nodes.iter().enumerate() {
        let Some(part) = node.name.as_deref().and_then(ModelPart::from_name) else {
            continue;
        };
        if model.part(part) != Some(root) || part == ModelPart::Shadow {
            continue;
        }
        let mut stack = vec![root];
        while let Some(i) = stack.pop() {
            let Some(node) = model.nodes.get(i) else {
                continue;
            };
            if i != root
                && node
                    .name
                    .as_deref()
                    .and_then(ModelPart::from_name)
                    .is_some()
            {
                continue;
            }
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            if let Some(name) = &node.name {
                names
                    .entry(name.clone())
                    .and_modify(|v| *v = None)
                    .or_insert(Some((part, i)));
            }
            stack.extend(node.children.iter().copied());
        }
    }
    names
}

impl ModelFrame {
    /// Relative to the unit's draw origin. Y grows down the screen.
    pub(crate) fn unit_marker(&mut self, pose: &ModelPose, name: &str) -> Option<([f32; 2], f32)> {
        let key = Arc::as_ptr(&pose.model) as usize;
        let (layout, cache) = self.layouts.get_mut(&key)?;
        let model = &pose.model.model;
        let (part, i) = (*layout.markers.0.get_or_init(|| index(model)).get(name)?)?;
        let (m, frame) = match part {
            ModelPart::Body => (0, 0),
            ModelPart::Turret(n) if Some(n) == pose.gun => (1, 1),
            ModelPart::Barrel(n) if Some(n) == pose.gun => (2, 0),
            _ => return None,
        };
        let world = if let Some(clip) = layout.part(part)?.clip {
            *cache.sample(model, clip, pose.frames[frame])?.get(i)?
        } else {
            model.rest_world_matrix(i)
        };
        let camera = pose.matrices[m] * layout.to_voxels * Mat4::from_cols_array(&world);
        let at = camera.transform_point3(Vec3::ZERO);
        let d = camera.transform_vector3(Vec3::Z);
        if !at.is_finite() || !d.is_finite() || at.x.abs().max(at.y.abs()) > 8192. {
            return None;
        }
        Some(([at.x, -at.y], (-d.y).atan2(d.x)))
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn battle_fx_glb_marker_uses_only_the_selected_gun_and_camera() {
        use crate::assets::model_file::{ModelNode, NodeTransform};
        let data = crate::assets::model_file::test_glb::box_model(2., 1., 4., &["turret"]);
        let mut model = Model::from_glb(&data).unwrap();
        let root = model.part(ModelPart::Turret(0)).unwrap();
        let i = model.nodes.len();
        model.nodes.push(ModelNode {
            name: Some("Muzzle".into()),
            mesh: None,
            children: vec![],
            transform: NodeTransform::Matrix(Mat4::IDENTITY.to_cols_array()),
        });
        model.nodes[root].children.push(i);
        model.parents.push(Some(root));
        let model = Arc::new(DeclaredModel::for_test(Arc::new(model), 256));
        let mut frame = ModelFrame::default();
        let key = frame.hold(&model);
        frame
            .layouts
            .insert(key, (Layout::of(&model), PoseCache::default()));
        let mut pose = ModelPose {
            model,
            matrices: [Mat4::IDENTITY; 3],
            gun: None,
            ramp: None,
            frames: [0, 0],
            light: ModelLight::Unit,
        };
        assert!(frame.unit_marker(&pose, "Muzzle").is_none());
        pose.gun = Some(0);
        let p = frame.unit_marker(&pose, "Muzzle").unwrap().0;
        pose.matrices[1] = Mat4::from_translation(Vec3::new(6., 5., 0.));
        let q = frame.unit_marker(&pose, "Muzzle").unwrap().0;
        assert!((q[0] - p[0] - 6.).abs() < 1e-4 && (q[1] - p[1] + 5.).abs() < 1e-4);
        assert!(frame.unit_marker(&pose, "muzzle").is_none());
        pose.gun = Some(1);
        assert!(frame.unit_marker(&pose, "Muzzle").is_none());
    }
}
