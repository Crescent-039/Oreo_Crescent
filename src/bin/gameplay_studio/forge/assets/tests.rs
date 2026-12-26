use super::*;

fn manifest(rows: Value) -> Result<Book> {
    Book::parse(&json!({"version":1,"recipes":rows}).to_string())
}

#[test]
fn recipe_closure_is_stable_and_rejects_ambiguous_names() -> Result<()> {
    let a = json!({"id":"original","plugin":"demo","source":"src/x.png","output":"x.png"});
    let b = json!({"id":"icon","plugin":"demo","from":"original","output":"button.dds"});
    let c = json!({"id":"other","plugin":"demo","source":"src/y.png","output":"y.png"});
    let book = manifest(json!([b, c, a]))?;
    let ids = book.targets(&json!({"targets":["icon"]}))?;
    assert_eq!(book.order(&ids)?, ["original", "icon"]);
    let mut cycle = a.clone();
    cycle["depends"] = json!(["icon"]);
    assert!(manifest(json!([cycle, b])).is_err());
    for bad in [
        "C:/temp/image.png",
        "src/../x.png",
        "file.png:stream",
        "CON.png",
        "bad\\name.png",
        "f/~/x.png",
        "/not.png",
        "a.jpg",
    ] {
        let mut row = a.clone();
        row["source"] = json!(bad);
        assert!(manifest(json!([row])).is_err(), "{bad}");
    }
    let mut collision = c.clone();
    collision["output"] = json!("X.PNG");
    assert!(manifest(json!([a, collision])).is_err());
    Ok(())
}

#[test]
fn engine_round_trip_preserves_rgba_and_checks_events() -> Result<()> {
    use image::ImageEncoder;
    let mut png = vec![];
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        &[250, 0, 0, 255, 10, 20, 30, 128],
        2,
        1,
        image::ExtendedColorType::Rgba8,
    )?;
    let src = formats::Raster::read("png", &png)?;
    let dds = src.encode("dds")?;
    let mut info = formats::inspect("dds", &dds)?;
    assert!(src.matches(&info));
    let mut wrong = dds.clone();
    wrong.extend_from_slice(b"trailing");
    let (fixed, hit) = src.checked_output("dds", Some(wrong))?;
    assert!(!hit);
    assert_eq!(fixed, dds);
    assert!(src.checked_output("dds", Some(fixed))?.1);
    assert_eq!(info["size"], json!([2, 1]));
    assert_eq!(info["partialAlpha"], 1);
    let pcx = vera20k_core::assets::pcx_file::encode_direct_rgb(2, 1, &[14, 5, 24, 9, 31, 12])?;
    let imported = formats::Raster::read("pcx", &pcx)?;
    let png = imported.encode("png")?;
    assert!(imported.matches(&formats::inspect("png", &png)?));
    let book = manifest(
        json!([{"id":"sprite","plugin":"demo","source":"x.png","output":"x.dds",
        "meta":{"scale":0.5,"anchor":[0,1],"muzzles":{"main":[2,0]},"frames":1,"events":[{"name":"fire","frame":0,"muzzle":"main"}]}}]),
    )?;
    let mut r = book.items.into_values().next().context("recipe")?;
    verify::check(&r, &mut info, &BTreeMap::new())?;
    assert_eq!(info["muzzleOffsets"]["main"], json!([1.0, -0.5]));
    r.meta["events"][0]["frame"] = json!(1);
    assert!(verify::check(&r, &mut info, &BTreeMap::new()).is_err());
    for format in FORMATS {
        assert!(formats::inspect(format, b"short").is_err(), "{format}");
    }
    Ok(())
}

#[test]
fn selection_never_bypasses_pair_or_mask_dependencies() -> Result<()> {
    let vxl = json!({"id":"hull","plugin":"demo","source":"h.vxl","output":"h.vxl"});
    let hva = json!({"id":"pose","plugin":"demo","source":"h.hva","output":"h.hva"});
    let sprite = json!({"id":"unit","plugin":"demo","source":"u.png","output":"u.png","meta":{"teamColor":"mask"}});
    let mask = json!({"id":"mask","plugin":"demo","source":"u.mask.png","output":"u.mask.png"});
    assert!(manifest(json!([hva])).is_err());
    assert!(manifest(json!([sprite])).is_err());
    let book = manifest(json!([vxl, hva, sprite, mask]))?;
    for selected in ["hull", "pose"] {
        let ids = book.targets(&json!({"id":selected}))?;
        assert_eq!(book.order(&ids)?, ["pose", "hull"]);
    }
    assert_eq!(
        book.order(&book.targets(&json!({"targets":["unit"]}))?)?,
        ["mask", "unit"]
    );
    Ok(())
}

#[test]
fn only_the_current_service_reuses_decodes_even_on_the_same_thread() -> Result<()> {
    use image::ImageEncoder;
    let folder = tempfile::tempdir()?;
    let root = folder.path().join("Mods").join("Materials");
    create_project(&root)?;
    let assets = root.join("Assets");
    fs::create_dir_all(&assets)?;
    let mut png = vec![];
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        &[24, 60, 201, 255],
        1,
        1,
        image::ExtendedColorType::Rgba8,
    )?;
    fs::write(assets.join("tile.png"), png)?;
    fs::write(
        assets.join("recipes.json"),
        json!({"version":1,"recipes":[{
            "plugin":"user.main","source":"tile.png","output":"leaf.dds","id":"leaf"
        }]})
        .to_string(),
    )?;
    let mut a = Service::new(Workspace::open(&root, None, false)?, None);
    let mut b = Service::new(Workspace::open(&root, None, false)?, None);
    let base = Image::read(&a.ws)?.revision();
    let build = run(&mut a, "build", &json!({"base":base}))?;
    assert_eq!(build["ok"], true, "{build}");
    assert_eq!(build["items"][0]["reusedDecode"], false);
    let audit = |service: &mut Service| run(service, "plan", &json!({}));
    let warm = audit(&mut a)?;
    assert_eq!(warm["items"][0]["reusedDecode"], true);
    let cold = audit(&mut b)?;
    assert_eq!(cold["items"][0]["cached"], true);
    assert_eq!(cold["items"][0]["reusedDecode"], false);
    assert_eq!(warm["fingerprint"], cold["fingerprint"]);
    assert_eq!(audit(&mut b)?["items"][0]["reusedDecode"], true);
    let mut bounded = Verified::default();
    bounded.remember("badge", "a", &json!({"light":true}));
    assert!(bounded.recall("badge", "b").is_none());
    bounded.remember("large", "b", &json!("X".repeat(33 << 10)));
    assert!(bounded.recall("large", "b").is_none());
    Ok(())
}
