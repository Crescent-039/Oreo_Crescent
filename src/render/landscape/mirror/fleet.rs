//! Small, disjoint scissors around this frame's visible surface ships.
//! Bin into at most 32 rows and 32 columns. Collapse adjacent identical
//! scanlines so one stationary ship usually costs a single draw.
use super::{Landscape, Sheet, Usage};
use wgpu::{BindGroup, TextureView};

pub(super) struct Fleet {
    pub(super) view: TextureView,
    pub(super) ground: BindGroup,
    pub(super) composite: BindGroup,
}

impl Fleet {
    pub(super) fn new(surface: &Landscape, sheet: &Sheet) -> Self {
        let device = &surface.device;
        let view = surface.target(&sheet.color, sheet.scale, "Pre-hull water");
        let scene = sheet.color.create_view(&wgpu::TextureViewDescriptor {
            usage: Some(Usage::TEXTURE_BINDING),
            ..Default::default()
        });
        let input = wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::TextureView(&scene),
        };
        let ground = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Vessel backdrop"),
            layout: &surface.pipeline.plate.get_bind_group_layout(3),
            entries: std::slice::from_ref(&input),
        });
        let composite = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Vessel surface and backdrop"),
            layout: &surface.pipeline.hull.get_bind_group_layout(3),
            entries: &[
                input,
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        log::info!(
            "Landscape vessel plate {} bytes",
            u64::from(view.texture().width()) * u64::from(view.texture().height()) * 4
        );
        Self {
            view,
            ground,
            composite,
        }
    }
}

pub(super) fn windows(
    points: &[(f32, f32)],
    [cx, cy]: [f32; 2],
    zoom: f32,
    [x, y, w, h]: [u32; 4],
    scale: u32,
) -> Vec<[u32; 4]> {
    let mut rows = [0u32; 32];
    let step = w.max(h).div_ceil(32).max(32);
    let right = x + w;
    let bottom = y + h;
    for &(wx, wy) in points {
        let (a, b) = ((wx - cx) * zoom, (wy - cy) * zoom);
        let x0 = ((a - 112. * zoom).floor() as u32).max(x);
        let x1 = ((a + 112. * zoom).ceil() as u32).min(right);
        let y0 = ((b - 100. * zoom).floor() as u32).max(y);
        let y1 = ((b + 100. * zoom).ceil() as u32).min(bottom);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let start = (x0 - x) / step;
        let end = (x1 - x).div_ceil(step);
        let bits = (u32::MAX << start) & (u32::MAX >> (32 - end));
        for row in &mut rows[((y0 - y) / step) as usize..(y1 - y).div_ceil(step) as usize] {
            *row |= bits;
        }
    }
    let mut regions = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let row = i;
        let mut mask = rows[i];
        i += 1;
        while i < rows.len() && rows[i] == mask {
            i += 1;
        }
        // Use the same rounding at shared edges to ensure disjoint draws.
        let top = (y + step * row as u32).div_ceil(scale);
        let end = (y + step * i as u32).min(bottom).div_ceil(scale);
        while mask != 0 && end > top {
            let first = mask.trailing_zeros();
            let last = first + (mask >> first).trailing_ones();
            let l = (x + step * first).div_ceil(scale);
            let r = (x + step * last).min(right).div_ceil(scale);
            if r > l {
                regions.push([l, top, r - l, end - top]);
            }
            mask = mask.checked_shr(last).map_or(0, |m| m << last);
        }
    }
    regions
}

pub(super) fn draw(pass: &mut wgpu::RenderPass<'_>, regions: &[[u32; 4]]) {
    for &[x, y, w, h] in regions {
        pass.set_scissor_rect(x, y, w, h);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn visible_fleet_is_local_clipped_and_disjoint() {
    let cam = [-18., 21.];
    let vp = [3, 7, 1667, 1041];
    for scale in [2, 4] {
        let clip = |p: &[_]| windows(p, cam, 1.25, vp, scale);
        assert!(clip(&[]).is_empty());
        assert!(clip(&[(-2000., 20.)]).is_empty());
        assert_eq!(clip(&[(480., 390.)]).len(), 1);
        let pair = clip(&[(500., 420.), (1000., 420.)]);
        assert_eq!(pair.len(), 2);
        let positions = [(0., 11.), (450., 360.), (532., 410.), (1260., 820.)];
        let boxes = clip(&positions);
        let mut area = 0;
        for (i, &[x, y, w, h]) in boxes.iter().enumerate() {
            assert!(x >= 3 / scale && y >= 7 / scale && w > 0 && h > 0);
            assert!(x + w <= 1670u32.div_ceil(scale) && y + h <= 1048u32.div_ceil(scale));
            for &[a, b, c, d] in &boxes[..i] {
                assert!(a + c <= x || b + d <= y || x + w <= a || y + h <= b);
            }
            area += w * h * scale * scale;
        }
        assert!(area < vp[2] * vp[3] / 3);
        let strip = clip(&(0..16).map(|i| (i as f32 * 90., 120.)).collect::<Vec<_>>());
        assert_eq!(strip.len(), 1);
        assert_eq!(strip[0][0] + strip[0][2], 1670u32.div_ceil(scale));
    }
}
