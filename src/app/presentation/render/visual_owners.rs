//! Bind diagnostic picks to the same sprite data and retained order as
//! `merge_passes`. No simulation objects are queried unless a sprite was drawn.
use super::draw_plan_lowering::{ObjectLayerPass, ObjectTexture};
use crate::app::{
    match_runtime::sim_host::SimHost, presentation::state::MatchPresentationState,
    renderer_state::RendererState, studio_trial::Visual,
};
use crate::render::{
    draw_state::FX_SHADOW,
    terrain_draw::TerrainPiece,
    unit_pose_cache::VxlPoseFrameCache,
    visual_probe::{Piece, ownership},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Query only the immutable catalog and the live asset resolver for bodies
/// encountered in this capture. A resolver hash is not an upload receipt.
struct Models<'a> {
    assets: Option<&'a crate::assets::asset_manager::AssetManager>,
    files: BTreeMap<String, Value>,
    remaining: usize,
}

impl Models<'_> {
    fn source(&mut self, file: &str) -> Value {
        if let Some(row) = self.files.get(file) {
            return row.clone();
        }
        let mut result = json!({"file":file});
        if let Some(assets) = self.assets
            && let Some((bytes, origin)) = assets.get_with_source_ref(file)
        {
            result["origin"] = json!(origin.rsplit(['/', '\\']).next().unwrap_or(""));
            result["bytes"] = json!(bytes.len());
            result["modSupplies"] = json!(assets.mod_supplies(file));
            if bytes.len() <= self.remaining {
                self.remaining -= bytes.len();
                result["sha256"] = json!(crate::util::sha256::sha256_hex(bytes));
            } else {
                result["digestLimited"] = json!(true);
            }
        }
        self.files.insert(file.to_owned(), result.clone());
        result
    }

    fn read(
        &mut self,
        runtime: &crate::sim::runtime::SimRuntime,
        object: &crate::app::presentation::frame::ObjectRecord,
    ) -> Value {
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let names = sim.interner();
        let id = crate::app::presentation::instances::drawn_model_id(
            object,
            names,
            Some(rules),
            sim.session().binary_frame(),
            object.seen.observer,
        );
        let mut result = json!({"modelType":id,"catalog":null});
        if rules
            .object(names.resolve(object.type_ref()))
            .is_some_and(|ty| ty.water_image().is_some())
        {
            // A water hook can change the selection again after dispatch.
            result["unknown"] = json!("water-image");
            return result;
        }
        let Some(model) = rules.loaded_voxel_model(&id) else {
            result["unknown"] = json!("no-bound-model");
            return result;
        };
        if let Some(declared) = model.declared_model() {
            result["catalog"] = json!("glb");
            result["section"] = json!(declared.section);
            result["modelSize"] = json!(declared.decl.size);
            result["resolvedAtProbe"] = self.source(&declared.decl.file);
        } else if let Some(body) = model.main() {
            let (vxl, hva) = body.identity();
            result["catalog"] = json!("vxl");
            result["resolvedAtProbe"] = self.source(&format!("{vxl}.VXL"));
            if let Some(name) = hva {
                result["animation"] = self.source(&format!("{name}.HVA"));
            }
        } else {
            result["unknown"] = json!("no-bound-body");
        }
        result
    }
}

fn describe(state: &SimHost, id: u64, index: u32, layer: usize, models: &mut Models<'_>) -> Value {
    // Preserve all 64 bits in consumers built on JSON.parse.
    let mut info = json!({"index":index,"display":id.to_string(),"layer":layer});
    let Some(runtime) = state.presentation() else {
        return info;
    };
    let sim = &runtime.simulation;
    if let Some(object) = state.frame().and_then(|frame| frame.object(id)) {
        info["type"] = json!(sim.interner().resolve(object.type_ref()));
        info["owner"] = json!(sim.interner().resolve(object.owner()));
        info["kind"] = json!(format!("{:?}", object.category()));
        info["cell"] = json!([object.position.rx(), object.position.ry()]);
        use crate::map::entities::EntityCategory;
        if index <= 256
            && matches!(
                object.category(),
                EntityCategory::Unit | EntityCategory::Aircraft
            )
        {
            info["material"] = models.read(runtime, object);
        }
    } else if let Some(terrain) = sim.terrain_objects().get(id) {
        info["type"] = json!(sim.interner().resolve(terrain.type_ref()));
        info["kind"] = json!("terrain");
        info["cell"] = json!(terrain.cell());
    } else if let Some(anim) = sim.anim(id) {
        info["type"] = json!(sim.interner().resolve(anim.type_id()));
        info["kind"] = json!("animation");
    }
    info
}

#[allow(clippy::too_many_arguments)]
pub(super) fn capture(
    probe: &mut Visual,
    renderer: &RendererState,
    state: &SimHost,
    p: &MatchPresentationState,
    poses: &VxlPoseFrameCache,
    assets: Option<&crate::assets::asset_manager::AssetManager>,
    encoder: &mut wgpu::CommandEncoder,
    depth: &wgpu::TextureView,
    viewport: [u32; 4],
    layers: &[ObjectLayerPass; 5],
    foliage: Option<&crate::render::landscape::Foliage>,
) {
    let batch = &renderer.batch_renderer;
    let pieces = match gather(Some(probe), None, renderer, state, p, poses, assets, layers) {
        Ok(pieces) => pieces,
        Err(e) => return probe.fail(e),
    };
    let device = renderer.gpu.device();
    let [objects, bodies, shadows] =
        ownership(device, encoder, batch, depth, viewport, &pieces, foliage);
    probe.words(device, encoder, "objects", "GPU sprite replay", &objects);
    probe.words(device, encoder, "bodies", "GPU body replay", &bodies);
    probe.words(device, encoder, "shadows", "GPU shadow replay", &shadows);
}

#[allow(clippy::too_many_arguments)]
fn gather<'a>(
    mut probe: Option<&mut Visual>,
    keys: Option<&BTreeMap<u64, u32>>,
    renderer: &'a RendererState,
    state: &SimHost,
    p: &'a MatchPresentationState,
    poses: &'a VxlPoseFrameCache,
    assets: Option<&crate::assets::asset_manager::AssetManager>,
    layers: &[ObjectLayerPass; 5],
) -> Result<Vec<Piece<'a>>, &'static str> {
    let batch = &renderer.batch_renderer;
    let zshape = p
        .building_zshape
        .as_ref()
        .map_or(batch.default_zshape_bind_group(), |z| &z.bind_group);
    let mut indices = BTreeMap::new();
    let mut models = Models {
        assets,
        files: BTreeMap::new(),
        remaining: 64 << 20,
    };
    let model_page = p.sprite_atlas.as_ref().and_then(|a| a.model_page());
    let mut pieces = Vec::new();
    let underlay = [
        (2, &layers[2].static_tree_runs, false),
        (2, &layers[2].building_base_runs, true),
    ];
    let display = layers
        .iter()
        .enumerate()
        .map(|(i, objects)| (i, &objects.runs, i == 2));
    for (layer, runs, woodland) in underlay.into_iter().chain(display) {
        let Some((instances, _)) = renderer.instance_pool.get_page("object_layer", layer) else {
            continue;
        };
        let pass = &layers[layer];
        if pass.owners.len() != pass.instances.len() {
            return Err("display instance owner mismatch");
        }
        for run in runs {
            let texture = match run.target {
                ObjectTexture::UnitAtlasPage(i) => {
                    p.unit_atlas.as_ref().and_then(|a| a.page_texture(i))
                }
                ObjectTexture::UnitPosePage(i) => poses.page_texture(i),
                ObjectTexture::ShpPage(i) | ObjectTexture::SpriteAtlasEdit(i, _) => p
                    .sprite_atlas
                    .as_ref()
                    .and_then(|a| a.page(i))
                    .map(|p| &p.texture),
                ObjectTexture::TerrainShp(_) => p.overlay_atlas.as_ref().map(|a| &a.texture),
                _ => continue,
            };
            let Some(texture) = texture else { continue };
            let voxel = matches!(
                run.target,
                ObjectTexture::UnitAtlasPage(_) | ObjectTexture::UnitPosePage(_)
            );
            let material = if voxel {
                let Some(palette) = p.palette_set.as_ref() else {
                    continue;
                };
                &palette.bind_group
            } else {
                zshape
            };
            let mask = matches!(
                run.target,
                ObjectTexture::TerrainShp(TerrainPiece::Shadow)
                    | ObjectTexture::SpriteAtlasEdit(_, TerrainPiece::Shadow)
            );
            for index in run.start..run.start + run.count {
                let id = pass.owners[index as usize];
                let (owner, body) = if let Some(keys) = keys {
                    // Only a followed object gets a private frame-local index.
                    // All other displayed sprites share a single occluder id.
                    (keys.get(&id).copied().unwrap_or(1), true)
                } else if let Some(probe) = probe.as_deref_mut() {
                    *indices.entry(id).or_insert_with(|| {
                        let slot = probe.owners.len() as u32 + 1;
                        let details = describe(state, id, slot, layer, &mut models);
                        let body = details["cell"].is_array();
                        probe.owners.push(details);
                        (slot, body)
                    })
                } else {
                    return Err("no owner index");
                };
                if owner > 10_000 || pieces.len() >= 32_768 {
                    return Err("over 10000 Display owners or 32768 sprite pieces");
                }
                let shadow =
                    mask || pass.instances[index as usize].draw_state.fx_flags & FX_SHADOW != 0;
                if !shadow
                    && owner <= 256
                    && let Some(probe) = probe.as_deref_mut()
                {
                    let channel = match run.target {
                        ObjectTexture::UnitAtlasPage(_) | ObjectTexture::UnitPosePage(_) => {
                            "voxelPage"
                        }
                        ObjectTexture::ShpPage(page) if Some(page) == model_page => "modelPage",
                        _ => "spritePage",
                    };
                    probe.owners[(owner - 1) as usize][channel] = json!(true);
                }
                pieces.push(Piece {
                    index,
                    owner,
                    voxel,
                    shadow,
                    body,
                    woodland: woodland
                        && !shadow
                        && run.packed_parent.is_none()
                        && (voxel || matches!(run.target, ObjectTexture::ShpPage(_))),
                    z: run.render_z,
                    instances,
                    source: &texture.bind_group,
                    material,
                });
            }
        }
    }
    Ok(pieces)
}

/// GPU-only visible coverage. No diagnostic metadata, model hashing, copy
/// back to the host, or stable identifier is made available to a shader.
#[allow(clippy::too_many_arguments)]
pub(super) fn coverage(
    renderer: &RendererState,
    state: &SimHost,
    p: &mut MatchPresentationState,
    poses: &VxlPoseFrameCache,
    encoder: &mut wgpu::CommandEncoder,
    depth: &wgpu::TextureView,
    viewport: [u32; 4],
    layers: &[ObjectLayerPass; 5],
    foliage: Option<&crate::render::landscape::Foliage>,
) -> Option<wgpu::TextureView> {
    let mut cache = p.battle_fx.take_coverage()?;
    let keys = p.battle_fx.coverage_keys();
    let view = gather(None, keys, renderer, state, p, poses, None, layers)
        .ok()
        .map(|pieces| {
            cache.draw(
                renderer.gpu.device(),
                encoder,
                &renderer.batch_renderer,
                depth,
                viewport,
                &pieces,
                foliage,
            )
        });
    p.battle_fx.finish_coverage(cache, view.is_some());
    view
}
