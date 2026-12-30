//! Mesh the binary occupancy, not the painted VPL. A single quad can
//! represent a hundred different colours if they form one continuous face.
//! A bore, a gap between a crane's booms or an open gun mount stays open.
use crate::assets::vxl_file::{VxlLimb, VxlVoxel};

#[derive(Default)]
pub(super) struct Hull {
    pub vertices: Vec<[u8; 4]>,
    pub indices: Vec<u32>,
    /// Exposed lattice area perpendicular to each axis, counting both sides.
    pub face_area: [u32; 3],
}
const CACHE_PER_MODEL: usize = 4 * 1024 * 1024;
impl Hull {
    pub fn bytes(&self) -> usize {
        (self.vertices.len() + self.indices.len()) * 4
    }
    pub fn from_part(limb: &VxlLimb, work: &mut usize, space: &mut usize) -> Option<Self> {
        let dims = [limb.size_x, limb.size_y, limb.size_z].map(usize::from);
        let volume = dims.into_iter().product();
        if volume == 0 || limb.voxels.is_empty() {
            return Some(Self::default());
        }
        // Debit sparse input as well as dense work. Do not allocate a
        // 255^3 volume because one bad section declares oversized bounds.
        *work = work.checked_sub(volume)?.checked_sub(limb.voxels.len())?;
        let mut blocked = vec![false; volume];
        let strides = [1, dims[0], dims[0] * dims[1]];
        let occupied = fill(&mut blocked, dims, strides, &limb.voxels);
        if !occupied {
            return Some(Self::default());
        }
        let mut mesh = Self::default();
        for axis in 0..3 {
            let a = (axis + 1) % 3;
            let b = (axis + 2) % 3;
            let (w, h) = (dims[a], dims[b]);
            let mut exposed = vec![0i8; w * h];
            for z in 0..=dims[axis] {
                for v in 0..h {
                    for u in 0..w {
                        let at = z * strides[axis] + v * strides[b] + u * strides[a];
                        let prev = z > 0 && blocked[at - strides[axis]];
                        let next = z < dims[axis] && blocked[at];
                        exposed[v * w + u] = i8::from(prev) - i8::from(next);
                    }
                }
                // Cull internal planes and greedily join exposed faces.
                for v in 0..h {
                    let mut u = 0;
                    while u < w {
                        let face = exposed[v * w + u];
                        if face == 0 {
                            u += 1;
                            continue;
                        }
                        let mut end = u + 1;
                        while end < w && exposed[v * w + end] == face {
                            end += 1;
                        }
                        let mut bottom = v + 1;
                        while bottom < h
                            && exposed[bottom * w + u..bottom * w + end]
                                .iter()
                                .all(|&s| s == face)
                        {
                            bottom += 1;
                        }
                        for line in v..bottom {
                            exposed[line * w + u..line * w + end].fill(0);
                        }
                        *space = space.checked_sub(40)?;
                        // Each axis has at most two unit faces per occupied voxel.
                        mesh.face_area[axis] += ((end - u) * (bottom - v)) as u32;
                        let idx = mesh.vertices.len() as u32;
                        for (x, y) in [(u, v), (end, v), (end, bottom), (u, bottom)] {
                            let mut p = [0; 4];
                            p[axis] = z as u8;
                            p[a] = x as u8;
                            p[b] = y as u8;
                            mesh.vertices.push(p);
                        }
                        // Both sides are rasterized. No winding information is needed.
                        mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|n| idx + n));
                        u = end;
                    }
                }
            }
        }
        Some(mesh)
    }
    pub fn budget(remaining: usize) -> usize {
        remaining.min(CACHE_PER_MODEL)
    }
}

fn fill(data: &mut [bool], dims: [usize; 3], stride: [usize; 3], voxels: &[VxlVoxel]) -> bool {
    let mut any = false;
    for v in voxels {
        let (x, y, z) = (v.x as usize, v.y as usize, v.z as usize);
        // Presence in a VXL span defines occupancy. Palette index zero
        // still writes depth and can be visible with a custom VPL.
        if x >= dims[0] || y >= dims[1] || z >= dims[2] {
            continue;
        }
        data[x + y * stride[1] + z * stride[2]] = true;
        any = true;
    }
    any
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    fn box3() -> VxlLimb {
        let mut v = VxlLimb {
            name: "open".to_owned(),
            size_x: 3,
            size_y: 3,
            size_z: 4,
            bounds: [0., 0., 0., 3., 3., 4.],
            scale: 1.,
            normals_mode: 4,
            voxels: Vec::new(),
            native_spans: None,
            transform: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
        };
        for y in 0..3 {
            for x in 0..3 {
                for z in 0..4 {
                    v.voxels.push(VxlVoxel {
                        x,
                        y,
                        z,
                        color_index: 1 + x + y,
                        normal_index: 12,
                    });
                }
            }
        }
        v
    }

    #[test]
    fn coloured_blocks_merge_and_a_through_bore_stays_open() {
        let mut v = box3();
        let mut space = Hull::budget(usize::MAX);
        let h = Hull::from_part(&v, &mut 100, &mut space).unwrap();
        assert_eq!(h.indices.len(), 36);
        assert_eq!(h.face_area, [24, 24, 18]);
        assert_eq!(h.bytes(), 240);
        assert_eq!(space, CACHE_PER_MODEL - 240);
        for cell in &mut v.voxels {
            if cell.x == 1 && cell.y == 1 {
                cell.color_index = 0;
            }
        }
        let painted = Hull::from_part(&v, &mut 100, &mut space).unwrap();
        assert_eq!(painted.indices, h.indices);
        assert_eq!(painted.vertices, h.vertices);
        assert_eq!(painted.face_area, h.face_area);
        v.voxels.retain(|c| c.x != 1 || c.y != 1);
        let h = Hull::from_part(&v, &mut 100, &mut space).unwrap();
        assert!(h.indices.len() > 36);
        assert_eq!(h.face_area, [32, 32, 16]);
        for quad in h.vertices.chunks_exact(4) {
            if quad.iter().all(|p| p[2] == 4) {
                assert!(
                    !(quad[0][0] <= 1 && quad[2][0] >= 2 && quad[0][1] <= 1 && quad[2][1] >= 2)
                );
            }
        }
    }

    #[test]
    fn malformed_and_oversized_limbs_cannot_force_dense_allocations() {
        let mut v = box3();
        assert!(Hull::from_part(&v, &mut 71, &mut 1000).is_none());
        assert!(Hull::from_part(&v, &mut 72, &mut 239).is_none());
        v.size_x = 255;
        v.size_y = 255;
        v.size_z = 255;
        assert!(Hull::from_part(&v, &mut 1_000_000, &mut 1000).is_none());
        v.size_x = 1;
        v.size_y = 1;
        v.size_z = 1;
        let h = Hull::from_part(&v, &mut 100, &mut 240).unwrap();
        assert_eq!(h.bytes(), 240);
    }
}
