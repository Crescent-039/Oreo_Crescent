//! Small, local-only tactical thumbnails. Use the embedded map picture,
//! otherwise build the same terrain projection as the static map inspector.
//! No live game, renderer, scenario script or mutable world is involved.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{
    GrayImage, Luma,
    imageops::{self, FilterType},
};

fn intensity(rgb: &[u8]) -> u8 {
    match rgb {
        [20, 27, 36, ..] => 16,     // outside the playfield
        [34, 89, 138, ..] => 32,    // water
        [214, 111, 84, ..] => 166,  // building footprint
        [230, 179, 117, ..] => 201, // bridge
        [133, 139, 138, ..] => 128, // road
        _ => {
            let y =
                (u32::from(rgb[0]) * 54 + u32::from(rgb[1]) * 183 + u32::from(rgb[2]) * 19) / 256;
            ((y as i32 - 40) * 7 / 6 + 12).clamp(18, 215) as u8
        }
    }
}

fn marker(img: &mut GrayImage, (x, y): (i32, i32)) {
    let (w, h) = img.dimensions();
    for dy in -19_i32..=19 {
        for dx in -19_i32..=19 {
            let (u, v) = (x + dx, y + dy);
            if u < 0 || v < 0 || u >= w as i32 || v >= h as i32 {
                continue;
            }
            let line = dx.abs() + dy.abs();
            let level = match line {
                0..=3 | 9..=11 => 255,
                4..=8 | 12..=13 => 5,
                _ if dx == 0 || dy == 0 => 224,
                _ => continue,
            };
            img.put_pixel(u as u32, v as u32, Luma([level]));
        }
    }
}

pub(in super::super) fn briefing(s: &Service, raw: &[u8]) -> Result<Value> {
    let map = MapFile::from_bytes(raw)?;
    let multiplayer = is_multiplayer_map(&map);
    let header = &map.header;
    ensure!(
        header.width > 0 && header.height > 0 && header.width <= 1024 && header.height <= 1024,
        "map size"
    );
    let (w, h, rgba, projected) = if let Some(image) = map.preview.decoded {
        let known = preview_source_bounds_from_verified_source(&map.ini).is_some_and(|b| {
            b.origin_x == 0 && b.origin_y == 0 && (b.width, b.height) == (image.width, image.height)
        }) && (image.width, image.height) == (2 * header.width, 2 * header.height);
        (image.width, image.height, image.rgba, known)
    } else {
        let grid = survey::Grid::from_map(&map, None).or_else(|_| -> Result<_> {
            let data = simulation::data_dir(&s.ws, s.data.as_deref())?;
            let catalog = Catalog::open(&data, &header.theater)?;
            survey::Grid::from_map(&map, Some(&catalog))
        })?;
        let surface = Surface::parse(&map.ini).ok().flatten();
        let (img, _) = grid.preview(&[], false, surface.as_ref())?;
        (img.width, img.height, img.rgba, true)
    };
    ensure!(
        w > 0 && h > 0 && w <= 2048 && h <= 2048 && rgba.len() == (w * h * 4) as usize,
        "preview bounds"
    );
    let bytes = rgba.chunks_exact(4).map(intensity).collect::<Vec<_>>();
    let picture = GrayImage::from_raw(w, h, bytes).context("thumbnail")?;
    // Each map diamond is twice as wide as high. Do not apply that
    // correction, or invent a start marker, for a custom illustration.
    let ratio = f64::from(w) * if projected { 2.0 } else { 1.0 } / f64::from(h);
    let (width, height) = if ratio > 2.0 {
        (640, (640.0 / ratio).round() as u32)
    } else {
        ((320.0 * ratio).round() as u32, 320)
    };
    let (width, height) = (width.clamp(1, 640), height.clamp(1, 320));
    let mut img = imageops::resize(
        &picture,
        width,
        height,
        if w <= width && h <= height {
            FilterType::Nearest
        } else {
            FilterType::Triangle
        },
    );
    if projected {
        for (x, y, p) in img.enumerate_pixels_mut() {
            if x % 72 == 0 || y % 36 == 0 {
                p.0[0] = p.0[0].saturating_add(17);
            }
        }
    }
    let mut marked = false;
    if projected && multiplayer && let Some(start) = map.waypoints.get(&0) {
        let (rx, ry) = (i64::from(start.rx), i64::from(start.ry));
        let x = rx - ry + i64::from(header.width);
        let y = rx + ry - i64::from(header.width) - 1;
        if (0..i64::from(w)).contains(&x) && (0..i64::from(h)).contains(&y) {
            marker(
                &mut img,
                (
                    (x * i64::from(width) / i64::from(w)) as i32,
                    (y * i64::from(height) / i64::from(h)) as i32,
                ),
            );
            marked = true;
        }
    }
    Ok(
        json!({"theater":header.theater,"width":width,"height":height,
        "mapWidth":header.local_width, "mapHeight":header.local_height, "start":marked,
        "gray":STANDARD.encode(img.into_raw())}),
    )
}

#[cfg(test)]
#[test]
fn gameplay_studio_mission_preview_uses_embedded_terrain_without_installation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Mods").join("Demo");
    create_project(&path).unwrap();
    let s = Service::new(Workspace::open(&path, None, false).unwrap(), None);
    for raw in [
        include_bytes!("../../../../../examples/gameplay/SignalRun/Maps/ridge.map").as_slice(),
        include_bytes!("../../../../../examples/gameplay/SignalRun/Maps/polar.map").as_slice(),
    ] {
        let view = briefing(&s, raw).unwrap();
        let size = view["width"].as_u64().unwrap() * view["height"].as_u64().unwrap();
        assert!(size > 0 && size <= 640 * 320);
        assert_eq!(view["start"], true);
        assert_eq!(
            STANDARD
                .decode(view["gray"].as_str().unwrap())
                .unwrap()
                .len() as u64,
            size
        );
    }
    let campaign = String::from_utf8(
        include_bytes!("../../../../../examples/gameplay/SignalRun/Maps/ridge.map").to_vec(),
    )
    .unwrap()
    .replace("MultiplayerOnly=1", "MultiplayerOnly=0");
    let view = briefing(&s, campaign.as_bytes()).unwrap();
    assert_eq!(view["start"], false);
    assert!(briefing(&s, b"not a map").is_err());
}
