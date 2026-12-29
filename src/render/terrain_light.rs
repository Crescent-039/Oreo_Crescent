//! Corner lighting for the TMP pass. Only the displayed light field changes:
//! damage, sight, simulation and single-cell sprite palette lookups stay discrete.

use super::batch::SpriteInstance;
use super::draw_state::FX_TERRAIN_LIGHT;
use super::palette_light::{PaletteLight, native_row};
use crate::map::lighting::{CellLight, CellLightGrid};
use crate::map::resolved_terrain::ResolvedTerrainGrid;

/// Resolve the neutral A row the shader would use at a cell centre. Keep
/// gains above unity (up to 4) until they meet a source texel.
fn gain(light: PaletteLight) -> [u32; 3] {
    let rows = light.rows();
    let row = native_row(light.brightness(), 127, rows);
    std::array::from_fn(|c| {
        let scale = light.0[c] & 0x3ffff;
        if rows > 1 {
            scale * (2 * row) / (rows - 1)
        } else {
            scale
        }
    })
}

/// Average the incident cells in fixed point, rounding only once. Use the
/// same four cells on both sides of a shared vertex, including offscreen
/// cells. A missing cell contributes no weight at the edge of the map.
fn corner(samples: &[Option<[u32; 3]>; 9], indices: [usize; 4]) -> u32 {
    let mut sum = [0; 3];
    let mut count = 0;
    for i in indices {
        if let Some(rgb) = samples[i] {
            for c in 0..3 {
                sum[c] += rgb[c];
            }
            count += 1;
        }
    }
    // 8 bits per channel, 64 = unity. Fits exactly in either u32 or f32.
    let [r, g, b] = sum.map(|n| ((n + count * 512) / (count * 1024)).min(255));
    r | (g << 8) | (b << 16)
}

pub(super) fn apply(tile: &mut SpriteInstance, grid: &CellLightGrid, (x, y): (u16, u16)) {
    apply_inner(tile, grid, (x, y), None)
}

pub(super) fn apply_inner(
    tile: &mut SpriteInstance,
    grid: &CellLightGrid,
    (x, y): (u16, u16),
    terrain: Option<(&ResolvedTerrainGrid, i32)>,
) {
    let Some(center) = grid.cell_light_at((x, y)) else {
        return;
    };
    let mut cells: [Option<&CellLight>; 9] = [None; 9];
    cells[4] = Some(center);
    let mut different = false;
    for (i, slot) in cells.iter_mut().enumerate() {
        if i == 4 {
            continue;
        }
        let Some(nx) = x.checked_add_signed((i % 3) as i16 - 1) else {
            continue;
        };
        let Some(ny) = y.checked_add_signed((i / 3) as i16 - 1) else {
            continue;
        };
        let Some(cell) = grid.cell_light_at((nx, ny)) else {
            continue;
        };
        // On procedural ground, a sloped TMP and the ground it joins may
        // occupy two different native brightness rows. Share light at
        // that seam only. Never carry it across a cliff or a level jump.
        if cell
            .raw_top_scalar
            .wrapping_sub(cell.raw_additive_intensity)
            != center
                .raw_top_scalar
                .wrapping_sub(center.raw_additive_intensity)
            && !terrain.is_some_and(|(terrain, level)| {
                terrain.cell(nx, ny).is_some_and(|neighbor| {
                    (tile.draw_state.fx_flags >> 24 != 0 || neighbor.slope_type != 0)
                        && level.abs_diff(i32::from(neighbor.level as i8)) <= 1
                })
            })
        {
            continue;
        }
        different |=
            (cell.profile_id, cell.common_scalar) != (center.profile_id, center.common_scalar);
        *slot = Some(cell);
    }
    if !different {
        return;
    }
    let base = gain(tile.palette_light);
    let samples = cells.map(|entry| {
        entry.map(|c| {
            if (c.profile_id, c.common_scalar) == (center.profile_id, center.common_scalar) {
                return base;
            }
            gain(PaletteLight::new(
                grid.palette_rgb(c.profile_id),
                grid.palette_rows(c.profile_id),
                c.common_scalar,
                false,
            ))
        })
    });
    let values = [[0, 1, 3, 4], [1, 2, 4, 5], [3, 4, 6, 7], [4, 5, 7, 8]]
        .map(|indices| corner(&samples, indices));
    // TMP does not use SHP remap, sinking, Z-gradient or source-palette
    // lanes. Shore depth, water classification, tile Z and rotation stay intact.
    tile.draw_state.fx_flags |= FX_TERRAIN_LIGHT;
    tile.draw_state.remap_row = values[0];
    tile.draw_state.sinking_row = values[1] as f32;
    tile.z_gradient = values[2];
    tile.source_palette = values[3];
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::map::lighting::{
        LightingConfig, accumulate_point_lights, build_cell_light_grid_from_heights,
        radiation_point_light,
    };

    fn tile(grid: &CellLightGrid, pos: (u16, u16)) -> SpriteInstance {
        let mut tile = SpriteInstance {
            palette_light: PaletteLight::cell(grid, pos, false),
            ..Default::default()
        };
        apply(&mut tile, grid, pos);
        tile
    }

    #[test]
    fn opted_in_ramps_share_light_but_sharp_drops_do_not() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let config = LightingConfig {
            level: 0.12,
            ambient: 0.72,
            ..Default::default()
        };
        for step in [1, 4] {
            let height = |x| if x > 4 { step } else { 0 };
            let grid = build_cell_light_grid_from_heights(
                (1..10).flat_map(|x| (1..10).map(move |y| ((x, y), height(x)))),
                &config,
            );
            let terrain = test_grid(10, 10, |x, y| {
                let mut c = test_flat_cell(x, y);
                c.level = height(x);
                c.slope_type = u8::from(x == 4);
                c
            });
            let mut left = tile(&grid, (4, 4));
            let mut right = tile(&grid, (5, 4));
            assert_eq!(left.draw_state.fx_flags & FX_TERRAIN_LIGHT, 0);
            left.draw_state.fx_flags |= 1 << 24;
            apply_inner(&mut left, &grid, (4, 4), Some((&terrain, 0)));
            apply_inner(&mut right, &grid, (5, 4), Some((&terrain, i32::from(step))));
            assert_eq!(left.draw_state.fx_flags & FX_TERRAIN_LIGHT != 0, step == 1);
            assert_eq!(right.draw_state.fx_flags & FX_TERRAIN_LIGHT != 0, step == 1);
            if step == 1 {
                assert_eq!(
                    left.draw_state.sinking_row as u32,
                    right.draw_state.remap_row
                );
                assert_eq!(left.source_palette, right.z_gradient);
            }
        }
    }

    #[test]
    fn shared_edges_are_identical_and_an_inactive_field_has_no_cost_in_the_shader() {
        let mut grid = build_cell_light_grid_from_heights(
            (1..=10).flat_map(|x| (1..=10).map(move |y| ((x, y), 0))),
            &LightingConfig::default(),
        );
        assert_eq!(tile(&grid, (5, 5)).draw_state.fx_flags, 0);
        let light = radiation_point_light(4, 5, 4 * 256, 500, [-400, 900, -350]);
        accumulate_point_lights(&mut grid, &[light]);
        let c = tile(&grid, (5, 5));
        let e = tile(&grid, (6, 5));
        let s = tile(&grid, (5, 6));
        assert_ne!(c.draw_state.fx_flags & FX_TERRAIN_LIGHT, 0);
        assert_eq!(c.draw_state.sinking_row as u32, e.draw_state.remap_row);
        assert_eq!(c.source_palette, e.z_gradient);
        assert_eq!(c.z_gradient, s.draw_state.remap_row);
        assert_eq!(c.source_palette, s.draw_state.sinking_row as u32);
        assert_ne!(c.z_gradient, c.source_palette);
        assert_eq!(tile(&grid, (10, 10)).draw_state.fx_flags, 0);
        assert_eq!(tile(&grid, (0, 0)).draw_state.fx_flags, 0);
    }
}
