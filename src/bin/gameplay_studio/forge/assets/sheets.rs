//! Exact, ordered PNG/APNG inputs from an authoring project's Assets folder.
//! Reuse the same bounded decoder as the normal Workshop import. The sheet
//! itself is the only installed resource. A frame's anchor never moves.
use super::*;
use image::{ImageEncoder, codecs::png::PngEncoder};

const SOURCE_BUDGET: usize = 128 << 20;
const DECODE_PIXELS: u64 = 128 << 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Sheet {
    output: String,
    sources: Vec<String>,
    #[serde(default = "one")]
    divisor: u32,
}
fn one() -> u32 {
    1
}
struct Budget {
    bytes: usize,
    pixels: u64,
    packed: u64,
}
fn scaled_frame(
    src: &[u8],
    [w, h]: [u32; 2],
    dst: &mut [u8],
    stride: u32,
    [left, top]: [u32; 2],
    div: u32,
) {
    // Average in premultiplied space, store straight alpha. A fully
    // transparent pixel contributes no colour to the adjacent flame.
    for y in 0..h.div_ceil(div) {
        let from = ((top + y) * stride + left) as usize * 4;
        if div == 1 {
            let start = y as usize * w as usize * 4;
            let len = w as usize * 4;
            dst[from..from + len].copy_from_slice(&src[start..start + len]);
            continue;
        }
        for x in 0..w.div_ceil(div) {
            let mut sum = [0u32; 3];
            let (mut alpha, mut n) = (0u32, 0u32);
            for yy in y * div..((y + 1) * div).min(h) {
                for xx in x * div..((x + 1) * div).min(w) {
                    let i = ((yy * w + xx) * 4) as usize;
                    let a = u32::from(src[i + 3]);
                    for j in 0..3 {
                        sum[j] += u32::from(src[i + j]) * a
                    }
                    alpha += a;
                    n += 1;
                }
            }
            let off = from + x as usize * 4;
            if alpha > 0 {
                for j in 0..3 {
                    dst[off + j] = ((sum[j] + alpha / 2) / alpha) as u8;
                }
                dst[off + 3] = ((alpha + n / 2) / n) as u8;
            }
        }
    }
}
impl Sheet {
    fn encode(
        &self,
        ws: &Workspace,
        manifest: &oreo_fx::Manifest,
        budget: &mut Budget,
    ) -> Result<Vec<u8>> {
        content::name(&self.output)?;
        ensure!(
            oreo_fx::identifier(&self.output) && self.output.to_ascii_lowercase().ends_with(".png"),
            "expected PNG output"
        );
        let mat = manifest
            .materials
            .values()
            .find(|m| {
                m.texture.as_ref() == Some(&self.output)
                    || m.auxiliary.as_ref() == Some(&self.output)
            })
            .context("sheet output must be a declared texture")?;
        let [cols, rows] = mat.atlas;
        ensure!(
            (1..=256).contains(&cols)
                && (1..=256).contains(&rows)
                && (1..=1024).contains(&mat.frames())
                && mat.frames() <= cols * rows
                && (1..=mat.frames() as usize).contains(&self.sources.len())
                && (1..=8).contains(&self.divisor),
            "invalid grid, frame count, inputs or divisor"
        );
        let (mut size, mut dst, mut packed, mut frame) = (None, Vec::new(), [0u32; 2], 0u32);
        for file in &self.sources {
            ensure!(
                file.to_ascii_lowercase().ends_with(".png"),
                "PNG/APNG input expected"
            );
            let data = recipe::read(recipe::root(ws), file, budget.bytes.min(content::SINGLE))
                .with_context(|| format!("Assets/{file}"))?;
            budget.bytes = budget
                .bytes
                .checked_sub(data.len())
                .context("source byte limit")?;
            let mut stream =
                formats::stream("png", &data).with_context(|| format!("Assets/{file}"))?;
            let [w, h] = stream.size();
            let count = stream.frame_count() as u32;
            ensure!(
                frame + count <= mat.frames(),
                "too many source frames at {file}"
            );
            budget.pixels = budget
                .pixels
                .checked_sub(u64::from(w) * u64::from(h) * u64::from(count))
                .context("source pixel budget")?;
            let [tw, th] = [w, h].map(|n| n.div_ceil(self.divisor));
            if let Some(previous) = size {
                ensure!([w, h] == previous, "source canvas mismatch at {file}");
            } else {
                size = Some([w, h]);
                packed = [tw * cols, th * rows];
                ensure!(
                    packed.iter().all(|v| *v <= 4096),
                    "sheet exceeds 4096 per side. Increase divisor or split layers"
                );
                let pixels = u64::from(packed[0]) * u64::from(packed[1]);
                budget.packed = budget
                    .packed
                    .checked_sub(pixels)
                    .context("sheet pixel budget")?;
                dst.resize(pixels as usize * 4, 0);
            }
            for i in 0..count {
                let rgba = stream
                    .next_frame()
                    .with_context(|| format!("{file} missing frame {i}"))??;
                ensure!(rgba.len() == (w * h * 4) as usize, "invalid frame stride");
                scaled_frame(
                    rgba,
                    [w, h],
                    &mut dst,
                    packed[0],
                    [(frame % cols) * tw, (frame / cols) * th],
                    self.divisor,
                );
                frame += 1;
            }
        }
        ensure!(
            frame == mat.frames(),
            "expected {} frames, got {frame}",
            mat.frames()
        );
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes).write_image(
            &dst,
            packed[0],
            packed[1],
            image::ExtendedColorType::Rgba8,
        )?;
        ensure!(
            bytes.len() <= oreo_fx::MAX_TEXTURE,
            "sheet is larger than the runtime file budget"
        );
        Ok(bytes)
    }
}

pub(in super::super) fn render(ws: &Workspace, v: &Value) -> Result<Vec<(String, Vec<u8>)>> {
    let Some(items) = v.get("atlases") else {
        return Ok(Vec::new());
    };
    let recipes: Vec<Sheet> = serde_json::from_value(items.clone())?;
    ensure!((1..=16).contains(&recipes.len()), "expected 1..16 sheets");
    let manifest: oreo_fx::Manifest = serde_json::from_value(v["spec"].clone())?;
    let mut budget = Budget {
        bytes: SOURCE_BUDGET,
        pixels: DECODE_PIXELS,
        packed: 24 << 20,
    };
    let mut files = BTreeMap::new();
    for r in recipes {
        let bytes = r
            .encode(ws, &manifest, &mut budget)
            .with_context(|| format!("sheet {}", r.output))?;
        ensure!(files.insert(r.output, bytes).is_none(), "duplicate sheet");
    }
    Ok(files.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fx_sheet_alpha_is_straight_and_frames_are_separate() {
        let rgba = [240, 140, 40, 255, 1, 11, 88, 0, 1, 41, 5, 0, 0, 0, 77, 0];
        let mut tile = [0; 12];
        scaled_frame(&rgba, [2, 2], &mut tile, 3, [1, 0], 2);
        assert_eq!(tile, [0, 0, 0, 0, 240, 140, 40, 64, 0, 0, 0, 0]);
        let mut artist = [0u8; 16];
        scaled_frame(&rgba, [2, 2], &mut artist, 2, [0, 0], 1);
        assert_eq!(artist, rgba);
    }
}
