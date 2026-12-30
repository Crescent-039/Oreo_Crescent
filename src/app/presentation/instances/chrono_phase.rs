//! Material for one admitted Chronosphere traveller. The simulation owns the
//! phase. All pieces of the live actor share a cut and keep their native depth.

use super::{ObjectPieceInstance, ObjectRecord, ObjectTexture};
use crate::render::draw_state::{
    DrawDecision, DrawState, FX_CHRONO_PHASE, FX_SHADOW, FX_WARP, ObserverDrawContext,
};
use crate::render::native_z::{
    Z_GRADIENT_BUILDING_FOUNDATION_FLAG, Z_GRADIENT_COMPOSITE_RECT_FLAG,
    Z_GRADIENT_LINEAR_SHAPE_FLAG, Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG, Z_GRADIENT_ZSHAPE_CLIP_FLAG,
    Z_GRADIENT_ZSHAPE_FLAG,
};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::terrain_draw::TerrainPiece;

#[derive(Clone, Copy)]
pub(crate) struct Phase {
    progress: f32,
    seed: u32,
}

/// Called *after* visibility and cloak admission. In particular, no hidden
/// enemy can be revealed by the hologram. Keep the replacement active at
/// 100% while the native material still requests its half-opacity blit.
pub(crate) fn resolve(
    entity: &ObjectRecord,
    frame: u32,
    observer: ObserverDrawContext,
    decision: DrawDecision,
) -> (DrawDecision, Option<Phase>) {
    let Some(progress) = entity.chrono_phase().filter(|p| p.is_finite()) else {
        return (decision, None);
    };
    let decision = if decision.state.fx_flags & FX_WARP != 0 {
        DrawState::for_chrono_phase(entity, frame, decision.state.remap_row, observer)
    } else {
        decision
    };
    let phase = (progress < 1.0).then(|| Phase::new(progress, entity.stable_id()));
    (decision, phase)
}

// On an ordinary mobile SHP, zshape_origin is unused. Supply one shared
// vertical extent there, including for a GLB sliced in two over a bridge.
// Composite units and HD pictures already have an exact native extent.
const OWNED_ORIGIN: u32 = Z_GRADIENT_ZSHAPE_FLAG
    | Z_GRADIENT_ZSHAPE_CLIP_FLAG
    | Z_GRADIENT_LINEAR_SHAPE_FLAG
    | Z_GRADIENT_COMPOSITE_RECT_FLAG
    | Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG
    | Z_GRADIENT_BUILDING_FOUNDATION_FLAG;

impl Phase {
    fn new(progress: f32, id: u64) -> Self {
        // Independent of camera, world location and frame. A reversed
        // phase retraces every filament of the object's own material.
        let key = (id ^ (id >> 32)) as u32;
        Self {
            progress,
            seed: key.wrapping_mul(0x9e37_79b9) >> 28,
        }
    }

    pub(crate) fn apply(self, pieces: &mut Vec<ObjectPieceInstance>, anchor_x: f32) {
        if self.progress <= 0.0 {
            pieces.clear();
            return;
        }
        if self.progress >= 1.0 {
            return;
        }
        // No extra vertex attributes: the sprite ABI is already full.
        let flags =
            FX_CHRONO_PHASE | (((self.progress * 4095.0).round() as u32) << 16) | (self.seed << 28);
        let mut top = f32::INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        for piece in pieces.iter() {
            if matches!(piece.target, ObjectTexture::ShpPage(_)) {
                let s = &piece.instance;
                top = top.min(s.position[1]);
                bottom = bottom.max(s.position[1] + s.size[1]);
            }
        }
        let t = self.progress;
        let coverage = t * t * (3.0 - 2.0 * t);
        for piece in pieces {
            let sprite = &mut piece.instance;
            let state = &mut sprite.draw_state;
            match piece.target {
                ObjectTexture::SpriteAtlasEdit(page, TerrainPiece::Shadow) => {
                    // This native destination edit has no alpha lane. Use
                    // the same mask in the blended SHP path until complete.
                    // As in voxel_pixel, 0.782 halves encoded brightness.
                    piece.target = ObjectTexture::ShpPage(page);
                    sprite.tint = [0.0; 3];
                    sprite.alpha *= 0.782 * coverage;
                    state.fx_flags |= FX_SHADOW;
                    continue;
                }
                ObjectTexture::UnitAtlasPage(_) | ObjectTexture::UnitPosePage(_) => {
                    if state.fx_flags & FX_SHADOW != 0 {
                        sprite.alpha *= coverage;
                        continue;
                    }
                }
                ObjectTexture::ShpPage(_) => {
                    if piece.render_z == RenderZPolicy::None {
                        // Unoccluded decorative sprites use the simple quad.
                        sprite.alpha *= coverage;
                        continue;
                    }
                    if sprite.z_gradient & OWNED_ORIGIN == 0 {
                        sprite.zshape_origin = [top, bottom - top];
                    }
                }
                _ => continue,
            }
            // Preserve visibility, remap, palette and any cloak/disguise
            // opacity in X. Y=0 directs these through the alpha-capable
            // shader instead of the packed RGB565 translucency blitter.
            state.fx_flags |= flags;
            state.fx_params[1] = 0.0;
            state.fx_params[2] = anchor_x;
        }
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;
    use crate::render::batch::SpriteInstance;

    fn piece(target: ObjectTexture, y: f32) -> ObjectPieceInstance {
        ObjectPieceInstance {
            target,
            render_z: RenderZPolicy::ReadOnly,
            instance: SpriteInstance {
                position: [73.0, y],
                size: [52.0, 16.0],
                alpha: 1.0,
                tint: [1.0; 3],
                draw_state: DrawState::from_native_selector(7, 2),
                ..Default::default()
            },
        }
    }

    #[test]
    fn chrono_phase_pieces_have_one_front_and_no_orphaned_shadow() {
        let mut shadow = piece(ObjectTexture::UnitPosePage(2), 110.0);
        shadow.instance.draw_state.fx_flags |= FX_SHADOW;
        let mut body = piece(ObjectTexture::UnitAtlasPage(1), 100.0);
        body.instance.zshape_origin = [93.0, 23.0];
        let mut gun = piece(ObjectTexture::UnitPosePage(3), 93.0);
        gun.instance.zshape_origin = body.instance.zshape_origin;
        let mut pieces = vec![body, gun, shadow];
        let before = pieces.clone();
        Phase::new(1.0, 17).apply(&mut pieces, 95.0);
        for (p, original) in pieces.iter().zip(&before) {
            assert_eq!(p.instance.draw_state, original.instance.draw_state);
            assert_eq!(p.instance.alpha, 1.0);
        }
        Phase::new(0.5, 17).apply(&mut pieces, 95.0);
        let flags = pieces[0].instance.draw_state.fx_flags;
        assert_eq!((flags >> 16) & 0xfff, 2048);
        assert_ne!(flags & FX_CHRONO_PHASE, 0);
        for p in &pieces[..2] {
            let state = p.instance.draw_state;
            assert_eq!(state.fx_flags, flags);
            assert_eq!(state.remap_row, 7);
            assert_eq!(
                state.fx_params[0],
                before[0].instance.draw_state.fx_params[0]
            );
            assert_eq!(state.native_selector_bits(), 0);
            assert_eq!(state.fx_params[2], 95.0);
            assert_eq!(p.instance.zshape_origin, [93.0, 23.0]);
        }
        assert_eq!(pieces[2].instance.alpha, 0.5);
        assert_eq!(pieces[2].instance.draw_state.fx_flags, FX_SHADOW);
        Phase::new(0.0, 17).apply(&mut pieces, 95.0);
        assert!(pieces.is_empty());
    }

    #[test]
    fn chrono_phase_shp_slices_use_whole_actor_extent_and_fade_the_stencil() {
        let mut pieces = vec![
            piece(ObjectTexture::ShpPage(1), 70.0),
            piece(ObjectTexture::ShpPage(1), 86.0),
            piece(
                ObjectTexture::SpriteAtlasEdit(4, TerrainPiece::Shadow),
                99.0,
            ),
        ];
        pieces[2].instance.draw_state = DrawState::default();
        Phase::new(0.5, 23).apply(&mut pieces, 104.0);
        for p in &pieces[..2] {
            assert_eq!(p.instance.zshape_origin, [70.0, 32.0]);
        }
        let shadow = &pieces[2];
        assert_eq!(shadow.target, ObjectTexture::ShpPage(4));
        assert_eq!(shadow.instance.tint, [0.0; 3]);
        assert_eq!(shadow.instance.alpha, 0.391);
    }
}
