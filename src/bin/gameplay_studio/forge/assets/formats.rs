//! Decode with the engine that will open the published bytes. The one
//! conversion path is deliberately lossless, static, straight RGBA.
use super::*;
use image::{ImageEncoder, codecs::png::PngEncoder};
use vera20k_core::assets::{
    hva_file::HvaFile,
    model_file::{Model, ModelPart},
    pal_file::Palette,
    pcx_file::PcxFile,
    picture_file::{FrameStream, PictureHeader, decode_dds},
    shp_file::ShpFile,
    vxl_file::VxlFile,
    wav_file::{WavFile, WavPcmCursor},
};

const PIXELS: u64 = 16 << 20;
const FRAME_PIXELS: u64 = 128 << 20;
const FRAMES: u32 = 8192;

fn word(bytes: &[u8], at: usize) -> Result<u32> {
    let word = bytes
        .get(at..)
        .and_then(|p| p.first_chunk::<4>())
        .context("truncated header")?;
    Ok(u32::from_le_bytes(*word))
}

fn canvas(size: [u32; 2], frames: u32) -> Result<()> {
    let [w, h] = size;
    let pixels = u64::from(w) * u64::from(h);
    ensure!(
        (1..=PIXELS).contains(&pixels)
            && w <= 16384
            && h <= 16384
            && (1..=FRAMES).contains(&frames)
            && pixels * u64::from(frames) <= FRAME_PIXELS,
        "invalid or excessive canvas {w}x{h} / {frames} frames"
    );
    Ok(())
}

pub(super) fn stream<'a>(format: &str, bytes: &'a [u8]) -> Result<FrameStream<'a>> {
    match format {
        "png" => ensure!(
            bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                && bytes.ends_with(b"\x00\x00\x00\x00IEND\xae\x42\x60\x82"),
            "expected complete PNG/APNG"
        ),
        "webp" => ensure!(
            bytes.starts_with(b"RIFF")
                && bytes.get(8..12) == Some(b"WEBP")
                && u64::from(word(bytes, 4)?) + 8 == bytes.len() as u64,
            "expected complete WebP"
        ),
        _ => bail!("expected PNG/WebP, got {format}"),
    }
    let header = PictureHeader::read(bytes)?;
    let size = [header.width, header.height];
    canvas(size, header.frames)?;
    let stream = FrameStream::new(bytes)?;
    ensure!(
        stream.size() == size && stream.frame_count() == header.frames as usize,
        "image header mismatch"
    );
    Ok(stream)
}

pub(super) struct Raster {
    size: [u32; 2],
    rgba: Vec<u8>,
}

impl Raster {
    pub fn read(format: &str, raw: &[u8]) -> Result<Self> {
        if format == "dds" {
            let (size, rgba) = decode_dds(raw, PIXELS)?;
            canvas(size, 1)?;
            return Ok(Self { size, rgba });
        }
        if format == "pcx" {
            let pcx = PcxFile::from_bytes_bounded(raw, 64 << 20)?;
            let size = [u32::from(pcx.width), u32::from(pcx.height)];
            canvas(size, 1)?;
            return Ok(Self {
                size,
                rgba: pcx.to_rgba(None),
            });
        }
        let mut stream = stream(format, raw)?;
        ensure!(
            stream.frame_count() == 1,
            "a still-image conversion would discard animation frames"
        );
        let size = stream.size();
        let rgba = stream.next_frame().context("missing image")??.to_vec();
        Ok(Self { size, rgba })
    }

    fn dds_header(&self) -> [u8; 128] {
        // DDS_HEADER, DDPF_RGB | DDPF_ALPHAPIXELS. Byte masks are RGBA.
        let [w, h] = self.size;
        let mut header = [0u32; 32];
        header[0..6].copy_from_slice(&[u32::from_le_bytes(*b"DDS "), 124, 0x100f, h, w, w * 4]);
        header[19..28]
            .copy_from_slice(&[32, 0x41, 0, 32, 0xff, 0xff00, 0xff0000, 0xff000000, 0x1000]);
        let mut out = [0u8; 128];
        for (dst, part) in out.chunks_exact_mut(4).zip(header) {
            dst.copy_from_slice(&part.to_le_bytes());
        }
        out
    }

    // A valid header and matching pixels alone cannot rule out trailing
    // data or unexpected PNG chunks. On first use in a fresh process,
    // require exactly the bytes our own encoder would have written.
    pub fn checked_output(&self, format: &str, cached: Option<Vec<u8>>) -> Result<(Vec<u8>, bool)> {
        if format == "dds" {
            if let Some(data) = cached
                && data.strip_prefix(&self.dds_header()[..]) == Some(&self.rgba[..])
            {
                return Ok((data, true));
            }
            return Ok((self.encode(format)?, false));
        }
        let fresh = self.encode(format)?;
        let hit = cached.as_deref() == Some(fresh.as_slice());
        Ok((fresh, hit))
    }

    pub fn encode(&self, format: &str) -> Result<Vec<u8>> {
        let [w, h] = self.size;
        let mut bytes = Vec::new();
        match format {
            "dds" => {
                bytes.reserve_exact(128 + self.rgba.len());
                bytes.extend_from_slice(&self.dds_header());
                bytes.extend_from_slice(&self.rgba);
            }
            "png" => PngEncoder::new(&mut bytes).write_image(
                &self.rgba,
                w,
                h,
                image::ExtendedColorType::Rgba8,
            )?,
            _ => bail!("expected PNG or DDS output"),
        }
        Ok(bytes)
    }

    pub fn matches(&self, details: &Value) -> bool {
        details["size"] == json!(self.size)
            && details["frames"] == 1
            && details["rgbaSha256"] == sha256_hex(&self.rgba)
    }
}

fn raster(format: &str, bytes: &[u8]) -> Result<Value> {
    let (mut visible, mut border, mut partial, mut red, mut empty) = (0u64, 0u64, 0u64, 0u64, 0u32);
    let mut digest = Sha256::new();
    let mut add = |width: u32, height: u32, pixels: &[u8]| {
        digest.update(pixels);
        let before = visible;
        for (index, &[r, _, _, a]) in pixels.as_chunks::<4>().0.iter().enumerate() {
            red += u64::from(r >= 128);
            if a == 0 {
                continue;
            }
            visible += 1;
            partial += u64::from(a < 255);
            let (x, y) = (index as u32 % width, index as u32 / width);
            border += u64::from(x == 0 || y == 0 || x + 1 == width || y + 1 == height);
        }
        empty += u32::from(visible == before);
    };
    let (size, frames, mut details) = if format == "pcx" {
        let raster = Raster::read(format, bytes)?;
        let [w, h] = raster.size;
        add(w, h, &raster.rgba);
        (
            raster.size,
            1,
            json!({"planes":bytes.get(65),"transparency":"none"}),
        )
    } else if format == "dds" {
        let raster = Raster::read(format, bytes)?;
        let [w, h] = raster.size;
        add(w, h, &raster.rgba);
        let fourcc = word(bytes, 84)?;
        let code = if fourcc == 0 {
            None
        } else {
            Some(String::from_utf8_lossy(&fourcc.to_le_bytes()).to_string())
        };
        (
            raster.size,
            1,
            json!({"fourCC":code,"mips":word(bytes,28)?.max(1),"bitsPerPixel":word(bytes,88)?,"surface":"top"}),
        )
    } else {
        let mut stream = stream(format, bytes)?;
        let [w, h] = stream.size();
        let count = stream.frame_count();
        let mut ms = 0u64;
        for i in 0..count {
            add(
                w,
                h,
                stream
                    .next_frame()
                    .with_context(|| format!("missing frame {i}"))??,
            );
            ms += u64::from(stream.delay_ms().unwrap_or(0));
        }
        ([w, h], count, json!({"durationMs":ms}))
    };
    details["size"] = json!(size);
    details["frames"] = json!(frames);
    details["rgbaSha256"] = json!(digest_hex(digest.finalize()));
    details["visiblePixels"] = json!(visible);
    details["borderPixels"] = json!(border);
    details["partialAlpha"] = json!(partial);
    details["maskRedPixels"] = json!(red);
    details["emptyFrames"] = json!(empty);
    Ok(details)
}

fn sprite(bytes: &[u8]) -> Result<Value> {
    let [w, h] = ShpFile::canvas_size_from_bytes(bytes)?.map(u32::from);
    let count = ShpFile::frame_count_from_bytes(bytes)? as u32;
    canvas([w, h], count)?;
    let sprite = ShpFile::from_bytes_bounded(bytes, FRAME_PIXELS as usize)?;
    let (mut occupied, mut remap, mut empty) = (0usize, 0usize, 0usize);
    let mut used = [false; 256];
    for (index, f) in sprite.frames.iter().enumerate() {
        let x = u32::from(f.frame_x);
        let y = u32::from(f.frame_y);
        ensure!(
            f.pixels.is_empty()
                || (x + u32::from(f.frame_width) <= w && y + u32::from(f.frame_height) <= h),
            "SHP frame {index} outside canvas"
        );
        let before = occupied;
        for &n in &f.pixels {
            if n == 0 {
                continue;
            }
            used[usize::from(n)] = true;
            occupied += 1;
            remap += usize::from((16..=31).contains(&n));
        }
        empty += usize::from(before == occupied);
    }
    Ok(
        json!({"size":[w,h],"frames":count,"emptyFrames":empty,"visiblePixels":occupied,"indexedTeamPixels":remap,"usedIndices":used.iter().filter(|v|**v).count()}),
    )
}

fn voxel(bytes: &[u8]) -> Result<Value> {
    visual::limit_voxels(bytes)?;
    let model = VxlFile::from_bytes(bytes)?;
    let (mut count, mut team, mut invalid) = (0usize, 0usize, 0usize);
    let mut limbs = vec![];
    let mut names = vec![];
    for part in &model.limbs {
        ensure!(
            part.scale.is_finite()
                && part
                    .bounds
                    .iter()
                    .chain(&part.transform)
                    .all(|x| x.is_finite()),
            "non-finite VXL transform {}",
            part.name
        );
        let limit = match part.normals_mode {
            2 => 36,
            4 => 245,
            _ => 0,
        };
        for voxel in &part.voxels {
            count += 1;
            team += usize::from((16..=31).contains(&voxel.color_index));
            invalid += usize::from(voxel.normal_index >= limit);
        }
        names.push(&part.name);
        limbs.push(json!({"name":part.name,"grid":[part.size_x,part.size_y,part.size_z],"bounds":part.bounds,"scale":part.scale,"normalMode":part.normals_mode,"voxels":part.voxels.len()}));
    }
    ensure!(count > 0, "VXL has no visible voxels");
    Ok(
        json!({"frames":1,"sections":names,"limbs":limbs,"voxels":count,"indexedTeamPixels":team,"invalidNormals":invalid}),
    )
}

fn animation(bytes: &[u8]) -> Result<Value> {
    let (frames, limbs) = (word(bytes, 16)?, word(bytes, 20)?);
    ensure!(
        (1..=FRAMES).contains(&frames) && (1..=128).contains(&limbs) && bytes.len() <= 8 << 20,
        "invalid HVA dimensions"
    );
    let file = HvaFile::from_bytes(bytes)?;
    ensure!(
        file.transforms.iter().flatten().all(|v| v.is_finite()),
        "non-finite HVA transform"
    );
    Ok(
        json!({"frames":file.frame_count,"sections":file.section_names,"transforms":file.transforms.len()}),
    )
}

fn glb(bytes: &[u8]) -> Result<Value> {
    ensure!(
        word(bytes, 8)? as usize == bytes.len(),
        "wrong GLB byte length"
    );
    let model = Model::from_glb(bytes)?;
    ensure!(model.animations.len() <= 256, "at most 256 GLB clips");
    let mut vertices = 0usize;
    let mut triangles = 0usize;
    let mut no_uv = 0usize;
    let mut no_normals = 0usize;
    for part in model.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        vertices += part.positions.len();
        triangles += part.indices.len() / 3;
        no_uv += usize::from(part.uvs.is_none());
        no_normals += usize::from(part.normals.is_none());
    }
    ensure!(triangles > 0, "GLB has no triangles");
    let mut work = 0usize;
    for mesh in model
        .nodes
        .iter()
        .filter_map(|n| n.mesh.and_then(|i| model.meshes.get(i)))
    {
        work += mesh
            .primitives
            .iter()
            .map(|p| p.positions.len())
            .sum::<usize>();
        ensure!(work <= 1 << 22, "excessive GLB instancing");
    }
    ensure!(work > 0, "GLB has no mesh instances");
    let bounds = model.body_bounds();
    if let Some(b) = &bounds {
        ensure!(
            b.min
                .iter()
                .chain(&b.max)
                .all(|v| v.is_finite() && v.abs() < 1.0e10),
            "invalid GLB body bounds"
        );
    }
    let mut clips = Vec::new();
    for clip in &model.animations {
        ensure!(
            clip.name.as_deref().is_none_or(|s| s.len() <= 128),
            "oversized GLB clip name"
        );
        clips.push(json!({"name":clip.name,"frames":clip.frame_count(),"seconds":clip.duration}));
    }
    let names = model
        .nodes
        .iter()
        .filter_map(|v| v.name.as_deref())
        .take(64)
        .map(|s| s.chars().take(64).collect::<String>())
        .collect::<Vec<_>>();
    let body_clip = model.part_clip(ModelPart::Body);
    Ok(
        json!({"frames":body_clip.map_or(1,|i|model.animations[i].frame_count()),"clips":clips,"bodyClip":body_clip,
        "body":bounds.map(|b|json!({"min":b.min,"max":b.max,"length":b.max[2]-b.min[2]})),
        "vertices":vertices,"triangles":triangles,"nodes":model.nodes.len(),"nodeNames":names,
        "textures":model.images.len(),"meshes":model.meshes.len(),"materials":model.materials.len(),"noUv":no_uv,"noNormals":no_normals}),
    )
}

fn wav(bytes: &[u8]) -> Result<Value> {
    let file = WavFile::parse(bytes).context("invalid RIFF/WAVE")?;
    let range = file.data_range();
    ensure!(
        u64::from(word(bytes, 4)?) + 8 == bytes.len() as u64
            && word(bytes, range.start - 4)? as usize == range.len(),
        "truncated WAV chunk"
    );
    ensure!(
        (1..=2).contains(&file.channels)
            && (1..=384000).contains(&file.sample_rate)
            && file.block_align != 0
            && !file.data.is_empty(),
        "invalid WAV channels/rate/alignment"
    );
    if file.format_tag == 1 {
        ensure!(
            matches!(file.bits_per_sample, 8 | 16)
                && file.block_align == file.channels * (file.bits_per_sample / 8)
                && file
                    .data
                    .len()
                    .is_multiple_of(usize::from(file.block_align)),
            "expected complete PCM 8/16 samples"
        );
    } else {
        ensure!(
            file.format_tag == 0x11
                && file.bits_per_sample == 4
                && file.block_align >= file.channels * 4,
            "expected PCM 8/16 or IMA ADPCM"
        );
        for block in file.data.chunks(usize::from(file.block_align)) {
            ensure!(
                block.len() >= usize::from(file.channels) * 4,
                "truncated ADPCM block"
            );
            for channel in 0..usize::from(file.channels) {
                ensure!(block[4 * channel + 2] <= 88, "invalid ADPCM step index");
            }
        }
    }
    let mut cursor = WavPcmCursor::new(&file).context("unsupported WAV format")?;
    let mut pcm = vec![];
    let (mut count, mut peak, mut clipped) = (0usize, 0u16, 0usize);
    while cursor.decode_next(file.data, &mut pcm) {
        count += pcm.len();
        for &sample in &pcm {
            peak = peak.max(sample.unsigned_abs());
            clipped += usize::from(sample == i16::MIN || sample == i16::MAX);
        }
        pcm.clear();
    }
    ensure!(
        count > 0 && count.is_multiple_of(usize::from(file.channels)),
        "empty or incomplete WAV"
    );
    let frames = count / usize::from(file.channels);
    Ok(
        json!({"encoding":if file.format_tag==1{"pcm"}else{"ima-adpcm"},"channels":file.channels,
        "sampleRate":file.sample_rate,"bits":file.bits_per_sample,"sampleFrames":frames,
        "durationMs":frames as u64*1000/u64::from(file.sample_rate),"peak":peak,"fullScaleSamples":clipped}),
    )
}

pub(super) fn inspect(format: &str, bytes: &[u8]) -> Result<Value> {
    match format {
        "png" | "webp" | "dds" | "pcx" => raster(format, bytes),
        "shp" => sprite(bytes),
        "glb" => glb(bytes),
        "vxl" => voxel(bytes),
        "hva" => animation(bytes),
        "wav" => wav(bytes),
        "pal" => {
            ensure!(bytes.len() == 768, "PAL requires 768 bytes");
            Palette::from_bytes(bytes)?;
            Ok(json!({"colors":256,"over6Bits":bytes.iter().filter(|&&v|v>63).count()}))
        }
        _ => bail!("unsupported format {format}"),
    }
}
