//! Four tiny procedural opacity masks share a single native-Z draw. Each
//! tile has a clear border even with linear filtering and texture magnification.

pub(crate) const SIDE: u32 = 40;
pub(crate) const TILES: u32 = 4;
#[derive(Clone, Copy)]
pub(crate) enum Shape {
    Puff,
    Spark,
    Flame,
    Ripple,
}
impl Shape {
    pub(crate) fn uv(self) -> ([f32; 2], [f32; 2]) {
        let w = 1. / TILES as f32;
        ([self as u32 as f32 * w, 0.], [w, 1.])
    }
}

fn falloff(low: f32, high: f32, r: f32) -> f32 {
    let t = ((high - r) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
pub(super) fn pixels() -> Vec<u8> {
    let mut data = Vec::with_capacity((SIDE * SIDE * TILES * 4) as usize);
    for y in 0..SIDE {
        let v = (2. * y as f32 + 1.) / SIDE as f32 - 1.;
        for shape in [Shape::Puff, Shape::Spark, Shape::Flame, Shape::Ripple] {
            for x in 0..SIDE {
                let u = (2. * x as f32 + 1.) / SIDE as f32 - 1.;
                let r = u.hypot(v);
                let alpha = match shape {
                    Shape::Puff => {
                        let swirl = (u * 9. + v * 2.).sin() * (v * 7. - u * 4.).cos()
                            + 0.52 * (v * 19. + u * 11.).sin() * (u * 17. - v * 6.).cos();
                        let edge = r + 0.093 * swirl;
                        falloff(0.07, 0.90, edge) * (0.93 + 0.09 * swirl) * falloff(0.81, 0.96, r)
                    }
                    Shape::Spark => falloff(0.51, 0.97, r) * (0.82 + 0.16 * (-3. * v * v).exp()),
                    Shape::Flame => {
                        let dx = (u + 0.15 * (v * 4.2).sin() * (1. - v.abs())) / (0.46 + 0.36 * v);
                        falloff(0.23, 1.08, dx.hypot(v)) * falloff(0.7, 0.96, r)
                    }
                    Shape::Ripple => {
                        let rim = falloff(0.015, 0.12, (r - 0.76).abs());
                        rim * (0.75 + 0.19 * (u * 16. + v * 4.).sin())
                            + 0.28 * falloff(0.02, 0.095, (r - 0.53).abs())
                    }
                };
                data.extend([255, 255, 255, (alpha * 255.).round() as u8]);
            }
        }
    }
    data
}

#[cfg(all(test, tests_render_s_z))]
#[test]
fn soft_isolated_tiles_keep_the_ripples_open_and_edges_clear() {
    let image = pixels();
    let at = |i, x, y| image[(((y * TILES + i) * SIDE + x) * 4 + 3) as usize];
    assert_eq!(at(3, 20, 20), 0);
    for i in 0..TILES {
        for j in 0..SIDE {
            assert_eq!(
                at(i, j, 0) | at(i, j, SIDE - 1) | at(i, 0, j) | at(i, SIDE - 1, j),
                0
            );
        }
        if i < 3 {
            assert!(at(i, 20, 20) > 175);
        }
    }
}
