use super::{
    ExactStepError, ExactStepReceipt, upsert_overlay_entries, validate_exact_step_receipt,
    world_point_to_cell,
};
use crate::map::overlay::OverlayEntry;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use std::collections::BTreeMap;

fn entry(rx: u16, ry: u16, overlay_id: u8, frame: u8) -> OverlayEntry {
    OverlayEntry {
        rx,
        ry,
        overlay_id,
        frame,
    }
}

#[test]
fn upsert_updates_existing_and_inserts_absent_coordinates() {
    let mut existing = vec![entry(5, 5, 2, 0)];
    let candidates = vec![entry(5, 5, 2, 3), entry(6, 6, 2, 0)];
    assert_eq!(upsert_overlay_entries(&mut existing, candidates), 2);
    assert_eq!(existing.len(), 2);
    assert_eq!(existing[0].frame, 3);
    assert_eq!((existing[1].rx, existing[1].ry), (6, 6));
}

#[test]
fn upsert_identical_existing_entries_is_a_noop() {
    let mut existing = vec![entry(1, 1, 2, 0), entry(2, 2, 3, 5)];
    let candidates = existing.clone();
    assert_eq!(upsert_overlay_entries(&mut existing, candidates), 0);
}

#[test]
fn exact_receipt_accepts_one_wrapping_gameplay_frame() {
    let receipt = ExactStepReceipt {
        tick_before: 9,
        tick_after: 10,
        binary_frame_before: u32::MAX,
        binary_frame_after: 0,
    };
    assert_eq!(validate_exact_step_receipt(receipt), Ok(()));
}

#[test]
fn exact_receipt_rejects_zero_or_multiple_frame_advances() {
    let receipt = |tick_after, binary_frame_after| ExactStepReceipt {
        tick_before: 10,
        tick_after,
        binary_frame_before: 20,
        binary_frame_after,
    };

    assert_eq!(
        validate_exact_step_receipt(receipt(10, 21)),
        Err(ExactStepError::TickDelta { actual: 0 })
    );
    assert_eq!(
        validate_exact_step_receipt(receipt(11, 20)),
        Err(ExactStepError::FrameDelta { actual: 0 })
    );
    assert_eq!(
        validate_exact_step_receipt(receipt(11, 22)),
        Err(ExactStepError::FrameDelta { actual: 2 })
    );
}

#[test]
fn world_point_to_cell_round_trips_ground_iso_anchor() {
    let (rx, ry, z) = (10_u16, 5_u16, 4_u8);
    let (world_x, world_y) = (150.0, 180.0);
    let mut height_map = BTreeMap::new();
    for hx in 8..=12 {
        for hy in 3..=7 {
            height_map.insert((hx, hy), z);
        }
    }

    assert_eq!(
        world_point_to_cell(
            world_x,
            world_y,
            Some(&crate::map::terrain::TacticalCellFixture {
                levels: &height_map,
                bridges: None
            })
        ),
        (rx, ry)
    );
}

#[test]
fn high_terrain_picking_round_trips_camera_and_zoom() {
    let cells = (0..32)
        .flat_map(|ry| {
            (0..32).map(move |rx| {
                let mut cell = ResolvedTerrainCell::clear_for_test(rx, ry);
                cell.level = 16;
                cell
            })
        })
        .collect();
    let terrain = ResolvedTerrainGrid::from_cells(32, 32, cells);
    let camera = (-93.5, 80.25);
    let zoom = 1.5;
    let (x, y) = crate::map::terrain::iso_to_screen(16, 16, 16);
    let screen = ((x + 30.0 - camera.0) * zoom, (y + 15.0 - camera.1) * zoom);
    let world = super::screen_point_to_world_with_camera(screen, camera, zoom);
    assert_eq!(
        world_point_to_cell(world.0, world.1, Some(&terrain)),
        (16, 16)
    );
}

#[test]
fn world_point_to_cell_clamps_negative_results_to_zero() {
    let height_map = BTreeMap::new();
    assert_eq!(
        world_point_to_cell(
            -500.0,
            -500.0,
            Some(&crate::map::terrain::TacticalCellFixture {
                levels: &height_map,
                bridges: None
            })
        ),
        (0, 0)
    );
}
