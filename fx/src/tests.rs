use super::*;
use serde_json::{Value, json};

fn document() -> Value {
    json!({"schema":VERSION,"materials":{"smoke":{"shader":"smoke.fx.wgsl"}},
        "effects":{"pulse":{"layers":[{"material":"smoke","count":153,"motion":"fly","arc":45,"spread":1.0,"scatter":0.9,
            "tracks":{"opacity":[[0,0],[0.1,1],[1,0.5]]}}]}},
        "bindings":[{"event":"launch","effect":"pulse"}]})
}
fn read(v: &Value) -> anyhow::Result<Book> {
    load(&serde_json::to_vec(v)?, |_, _| {
        Ok(b"fn shade(f:Fx) -> vec4f {return fx_scene(f.pixel);}"
            .as_slice()
            .into())
    })
}
#[test]
fn underlay_is_scoped_to_body_and_world() {
    let sample = "fn shade(f: Fx)->vec4f {return fx_underlay(f.pixel);}";
    let shader = compile(sample).unwrap();
    assert!(shader.underlay && !shader.scene);
    assert!(
        !compile("// fx_underlay(f.pixel)\nfn shade(f:Fx)->vec4f {return vec4f(0.);}")
            .unwrap()
            .underlay
    );
    let mut v = document();
    for stage in ["world", "body", "ground"] {
        v["materials"]["smoke"]["stage"] = json!(stage);
        let b = load(&serde_json::to_vec(&v).unwrap(), |_, _| {
            Ok(sample.as_bytes().into())
        });
        assert_eq!(b.is_ok(), stage != "ground");
    }
}

fn paged() -> Value {
    let mut d = document();
    d["materials"]["smoke"] = json!({"shader":"smoke.fx.wgsl","texture":"base.png",
       "frames":4,"atlas":[2,2],"detail":{"atlas":[2,2],"rate":2,"pages":["a.png","b.png"]}});
    d
}

fn png_asset(w: u32, h: u32) -> std::sync::Arc<[u8]> {
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        writer
            .write_image_data(&vec![255; (w * h * 4) as usize])
            .unwrap();
    }
    bytes.into()
}

#[test]
fn playback_preserves_required_textures_when_enhancement_is_unavailable() {
    let shader = b"fn shade(f:Fx)->vec4f{return fx_smooth_image(f,f.uv);}";
    let mut m = paged();
    m["materials"]["shared"] = m["materials"]["smoke"].clone();
    m["materials"]["intact"] = m["materials"]["smoke"].clone();
    m["materials"]["intact"]["detail"]["pages"] = json!(["a.png", "c.png"]);
    let data = serde_json::to_vec(&m).unwrap();
    let fetch = |file: &str, _: usize| -> anyhow::Result<std::sync::Arc<[u8]>> {
        Ok(match file {
            "a.png" | "base.png" | "c.png" => png_asset(8, 8),
            "b.png" => anyhow::bail!("missing"),
            _ => shader.as_slice().into(),
        })
    };
    assert!(load(&data, fetch).is_err());
    let mut pages = 0;
    let low = load_at_quality(&data, false, |name, cap| {
        assert!(matches!(name, "smoke.fx.wgsl" | "base.png"));
        fetch(name, cap)
    })
    .unwrap();
    assert!(low.pages.is_empty() && low.detail_fallbacks.is_empty());
    assert!(low.manifest.materials.values().all(|m| m.detail.is_none()));
    let high = load_for_play(&data, |name, cap| {
        if name == "b.png" {
            pages += 1;
        }
        fetch(name, cap)
    })
    .unwrap();
    assert_eq!(pages, 1);
    assert_eq!(high.detail_fallbacks.len(), 2);
    assert_eq!((high.textures.len(), high.pages.len()), (1, 2));
    assert!(high.manifest.materials["intact"].detail.is_some());
    assert!(high.manifest.materials["smoke"].detail.is_none());
    for corrupt in [std::sync::Arc::from([0_u8; 8].as_slice()), png_asset(8, 10)] {
        let d = serde_json::to_vec(&paged()).unwrap();
        let broken = load_for_play(&d, |name, cap| {
            if name == "b.png" {
                Ok(corrupt.clone())
            } else {
                fetch(name, cap)
            }
        })
        .unwrap();
        assert_eq!(broken.detail_fallbacks.len(), 1);
        assert!(broken.pages.is_empty());
        assert_eq!(broken.textures.len(), 1);
    }
    for full in [false, true] {
        assert!(
            load_at_quality(&data, full, |file, cap| {
                if file == "base.png" {
                    anyhow::bail!("missing")
                }
                fetch(file, cap)
            })
            .is_err()
        );
    }
}

#[test]
fn paged_join_end_and_budget_are_explicit() {
    let body = b"fn shade(f:Fx)->vec4f{return fx_smooth_image(f,f.uv);}";
    let d = serde_json::to_vec(&paged()).unwrap();
    let book = load(&d, |file, _| {
        Ok(if file.ends_with(".png") {
            png_asset(8, 8)
        } else {
            body.as_slice().into()
        })
    })
    .unwrap();
    assert_eq!(book.pages.len(), 2);
    assert_eq!(book.textures.len(), 1);
    assert_eq!(book.pages["a.png"].decode().unwrap().rgba.len(), 8 * 8 * 4);
    let detail = book.manifest.materials["smoke"].detail.as_ref().unwrap();
    assert_eq!(detail.address(-1., 4), (0, 0.));
    assert_eq!(detail.address(0.3125, 4), (0, 2.5));
    assert_eq!(detail.address(0.375, 4), (1, 0.));
    assert_eq!(detail.address(0.4375, 4), (1, 0.5));
    assert_eq!(detail.address(1., 4), (1, 3.));
    assert_eq!(receipt(&book)["detailPixels"], 128);
    assert!(
        load(&d, |file, _| Ok(match file {
            "b.png" => png_asset(10, 8),
            _ if file.ends_with(".png") => png_asset(8, 8),
            _ => body.as_slice().into(),
        }))
        .is_err()
    );
    assert!(
        load(&d, |file, _| Ok(if file.ends_with(".png") {
            png_asset(8, 8)
        } else {
            b"fn shade(f:Fx)->vec4f{return fx_aux(f,f.uv)+fx_smooth_image(f,f.uv);}"
                .as_slice()
                .into()
        }))
        .is_err()
    );
}

#[test]
fn paged_assets_are_checked_before_io() {
    for (field, bad) in [
        ("atlas", json!([1, 1])),
        ("rate", json!(0)),
        ("rate", json!(5)),
        ("pages", json!(["a.png", "a.png"])),
        ("pages", json!(["a.png", "A.png"])),
        ("pages", json!(["base.png", "b.png"])),
        ("pages", json!(["../p.png", "b.png"])),
        ("pages", json!(["x.png"])),
    ] {
        let mut d = paged();
        d["materials"]["smoke"]["detail"][field] = bad;
        assert!(parse(&serde_json::to_vec(&d).unwrap()).is_err(), "{field}");
    }
    let mut d = paged();
    d["materials"]["smoke"]["auxiliary"] = json!("aux1.png");
    assert!(parse(&serde_json::to_vec(&d).unwrap()).is_err());
}

#[test]
fn material_abi() {
    let b = read(&document()).unwrap();
    assert_eq!(receipt(&b)["effects"]["pulse"]["instances"], 153);
    let s=compile("fn hue(v:vec2f)->f32 { return fx_noise(v); }\nfn shade(f: Fx) -> vec4f { let t = fx_terrain(f.pixel); return fx_volume(f,vec3f(f.uv,fx_target(f,f.pixel))) * (hue(f.local)+t.x); }").unwrap();
    assert!(s.owners && s.terrain && !s.scene);
}
#[test]
fn shader_boundary() {
    for code in [
        "loop {}",
        "var x = textureLoad(pr_scene, vec2i(1), 0);",
        "let x = pr_frame;",
        "while true {}",
        "let x = array<u32,9000000>();",
        "let x = pr_owners;",
        "discard;",
        "let x = 0u; /*comment*/",
    ] {
        assert!(
            compile(&format!(
                "fn shade(f: Fx) -> vec4f {{ {code} return vec4f(0); }}"
            ))
            .is_err(),
            "{code}"
        );
    }
    let mut x = String::from("fn x0(f:Fx)->vec4f{return fx_scene(f.pixel);}");
    for i in 1..14 {
        let a = i - 1;
        x += &format!("fn x{i}(f:Fx)->vec4f{{return x{a}(f)+x{a}(f);}}");
    }
    assert!(compile(&(x + "fn shade(f:Fx)->vec4f{return x13(f);}")).is_err());
}
#[test]
fn fails_closed() {
    for (path, bad) in [
        ("/materials/smoke/shader", json!("../x.fx.wgsl")),
        ("/materials/smoke/shader", json!("con.fx.wgsl")),
        ("/effects/pulse/layers/0/count", json!(1025)),
        (
            "/effects/pulse/layers/0/tracks/opacity",
            json!([[0.5, 0], [0.3, 1]]),
        ),
        ("/bindings/0/event", json!("nonexistent")),
        ("/bindings/0/effect", json!("absent")),
    ] {
        let mut v = document();
        *v.pointer_mut(path).unwrap() = bad;
        assert!(read(&v).is_err(), "{path}");
    }
}
#[test]
fn playback_uses_frame_ranges_and_fractional_ticks() {
    let mut d = document();
    d["materials"]["smoke"]["texture"] = json!("sheet.png");
    d["materials"]["smoke"]["atlas"] = json!([8, 8]);
    d["effects"]["pulse"]["layers"][0]["playback"] =
        json!({"fps":30,"ticksPerSecond":15,"first":8,"length":16,"repeat":true});
    let v = parse(&serde_json::to_vec(&d).unwrap()).unwrap();
    let layer = &v.effects["pulse"].layers[0];
    for (age, want) in [(1., 10.), (3.5, 15.), (7.75, 23.), (8., 8.), (16.5, 9.)] {
        let env = Envelope {
            origin: [0.; 2],
            target: [40., -4.],
            screen: [0.; 2],
            radius: 20.,
            age,
            duration: 60.,
            strength: 1.,
            seed: 36,
            params: [0.; 8],
        };
        let sample = sample(layer, &env, Particle { index: 0, layer: 0 }).unwrap();
        assert!((playhead(layer, &env, &sample, 64) * 64. - want).abs() < 0.001);
    }
    d["effects"]["pulse"]["layers"][0]["playback"]["first"] = json!(50);
    assert!(parse(&serde_json::to_vec(&d).unwrap()).is_err());
    assert!(compile("fn shade(f:Fx)->vec4f{return fx_smooth_image(f,f.uv);}").is_ok());
    let guide = capabilities();
    assert!(
        guide["abi"]["fields"]
            .as_str()
            .unwrap()
            .contains("halfSize")
    );
}

#[test]
fn authored_streams_pair_particles_and_converge() {
    let mut d = document();
    let layer = &mut d["effects"]["pulse"]["layers"][0];
    layer["stream"] = json!(912);
    layer["variation"] = json!(0.83);
    layer["sector"] = json!([35, 88]);
    layer["turbulence"] = json!(12);
    layer["bounce"] = json!(0.41);
    let b = read(&d).unwrap();
    let l = &b.manifest.effects["pulse"].layers[0];
    let mut env = Envelope {
        origin: [0.; 2],
        target: [40., -4.],
        screen: [0.; 2],
        radius: 20.,
        age: 17.,
        duration: 60.,
        strength: 1.,
        seed: 36,
        params: [0.; 8],
    };
    assert_eq!(
        sample(l, &env, Particle { index: 3, layer: 0 }),
        sample(l, &env, Particle { index: 3, layer: 5 })
    );
    env.age = 59.999;
    let s = sample(l, &env, Particle { index: 3, layer: 1 }).unwrap();
    assert!((s.center[0] - 40.).abs() < 0.04 && (s.center[1] + 4.).abs() < 0.04);
    d["effects"]["pulse"]["layers"][0]["variation"] = json!(2);
    assert!(read(&d).is_err());
}

#[test]
fn explicit_animation_identity_is_required_for_substitution() {
    let mut d = document();
    d["bindings"][0]["replaceNative"] = json!(true);
    assert!(read(&d).is_err());
    d["bindings"][0]["event"] = json!("animation");
    assert!(read(&d).is_err());
    d["bindings"][0]["name"] = json!("IMPACT_A");
    assert!(read(&d).is_ok());
    d["effects"]["pulse"]["layers"][0]["mask"] = json!("target");
    assert!(read(&d).is_err());
}

#[test]
fn paired_atlases_and_volume_projection_share_the_limited_interface() {
    let mut d = document();
    d["materials"]["smoke"]["auxiliary"] = json!("height.png");
    assert!(parse(&serde_json::to_vec(&d).unwrap()).is_err());
    d["materials"]["smoke"]["texture"] = json!("smoke.png");
    assert!(parse(&serde_json::to_vec(&d).unwrap()).is_ok());
    d["materials"]["smoke"]["auxiliary"] = json!("../../private.png");
    assert!(parse(&serde_json::to_vec(&d).unwrap()).is_err());
    let shader = compile(
        "fn shade(f:Fx)->vec4f{let a=fx_aux(f,f.uv);return fx_integrate(f,f.uv,a.xy,2.0);}",
    )
    .unwrap();
    assert!(shader.cost > 100 && shader.cost <= 8192);
}

#[test]
fn moving_targets_share_no_random_state() {
    let b = read(&document()).unwrap();
    let l = &b.manifest.effects["pulse"].layers[0];
    let mut env = Envelope {
        origin: [120.0; 2],
        target: [300.0, 400.0],
        screen: [0.0; 2],
        radius: 65.0,
        age: 40.0,
        duration: 60.0,
        strength: 1.0,
        seed: 78,
        params: [0.0; 8],
    };
    let a: Vec<_> = (0..153)
        .map(|index| sample(l, &env, Particle { index, layer: 0 }).unwrap())
        .collect();
    assert_ne!(a[1].center, a[69].center);
    for i in (0..153).rev() {
        assert_eq!(
            Some(a[i]),
            sample(
                l,
                &env,
                Particle {
                    index: i as u32,
                    layer: 0
                }
            )
        );
    }
    env.age = 59.99;
    env.target = [-10.0, 2.0];
    let p = sample(l, &env, Particle { index: 1, layer: 0 }).unwrap();
    assert!((p.center[0] + 10.0).abs() < 0.1);
    env.age = 60.0;
    assert!(sample(l, &env, Particle { index: 1, layer: 0 }).is_none());
}

#[test]
fn unnamed_watch_is_scoped_to_departing_entities() {
    let mut d = document();
    d["bindings"] = json!([{"event":"object","effect":"pulse","when":{"departing":true}}]);
    let b = read(&d).unwrap();
    let state = b.manifest.bindings[0].when.as_ref().unwrap();
    assert!(state.matches(0.9, false, true, true));
    assert!(!state.matches(0.9, false, true, false));
    d["bindings"][0]["when"]["departing"] = json!(false);
    assert!(read(&d).is_err());
    d["bindings"][0]["name"] = json!("Tank");
    assert!(read(&d).is_ok());
}

#[test]
fn object_gates_and_recorded_paths_are_bounded() {
    let mut d = document();
    d["bindings"] = json!([{"event":"object","name":"Tank","effect":"pulse",
        "when":{"moving":true,"health":[0.2,0.65],"protected":false}}]);
    d["effects"]["pulse"]["cycles"] = json!(0);
    d["effects"]["pulse"]["layers"] =
        json!([{"material":"smoke","motion":"beam","count":4,"history":10}]);
    let b = read(&d).unwrap();
    let state = b.manifest.bindings[0].when.as_ref().unwrap();
    assert!(state.matches(0.65, true, false, false));
    assert!(!state.matches(0.5, false, false, false));
    assert!(!state.matches(0.5, true, true, false));
    assert!(!state.matches(0.83, true, false, false));
    let env = Envelope {
        origin: [0.; 2],
        target: [0.; 2],
        screen: [0.; 2],
        radius: 100.,
        age: 22.,
        duration: 47.,
        strength: 1.,
        seed: 11,
        params: [0.; 8],
    };
    let l = &b.manifest.effects["pulse"].layers[0];
    let sample = |i| recorded_path(l, &env, i, |t| Some([t, t * t]));
    let a = sample(0).unwrap();
    assert_eq!(a.target, [2.5, 6.25]);
    assert_eq!(a.target, sample(1).unwrap().origin);
    assert_eq!(sample(3).unwrap().target, [10., 100.]);
    assert!(recorded_path(l, &env, 0, |_| Some([7., 9.])).is_none());
    assert!(recorded_path(l, &env, 0, |_| None).is_none());
    for x in [0, 65, 1024] {
        let mut broken = d.clone();
        broken["effects"]["pulse"]["layers"][0]["history"] = json!(x);
        assert!(read(&broken).is_err());
    }
    let mut bad = d.clone();
    bad["bindings"][0]["when"]["health"] = json!([0.85, 0.6]);
    assert!(read(&bad).is_err());
    d["bindings"][0].as_object_mut().unwrap().remove("name");
    assert!(read(&d).is_err());
}

#[test]
fn direction_clip_does_not_bleed_and_rejects_incompatible_sockets() {
    let mut d = document();
    d["materials"]["smoke"]["texture"] = json!("sheet.png");
    d["materials"]["smoke"]["atlas"] = json!([8, 8]);
    let env = Envelope {
        origin: [0.; 2],
        target: [20., 30.],
        screen: [0.; 2],
        radius: 20.,
        age: 59.,
        duration: 60.,
        strength: 1.,
        seed: 73,
        params: [0.; 8],
    };
    for n in [8, 16, 32] {
        for reverse in [true, false] {
            d["effects"]["pulse"]["layers"][0]["socket"] = json!({"pivot":"turret","flh":[220,-30,32],"directions":n,"reverse":reverse,"firstFacing":64});
            let v = parse(&serde_json::to_vec(&d).unwrap()).unwrap();
            let l = &v.effects["pulse"].layers[0];
            let sample = sample(l, &env, Particle { index: 0, layer: 0 }).unwrap();
            for i in 0..n {
                let facing = (16384 + i * (65536 / n)) as u16;
                let frame = directed_frame(l, &env, &sample, 64, facing) * 64.;
                let group = if reverse { (n - i) % n } else { i };
                assert_eq!(frame, ((group + 1) * (64 / n) - 1) as f32);
            }
        }
    }
    for v in [
        json!({"required":true}),
        json!({"directions":31}),
        json!({"orient":true,"directions":8}),
        json!({"flh":[-8193,0,0]}),
    ] {
        d["effects"]["pulse"]["layers"][0]["socket"] = v;
        assert!(parse(&serde_json::to_vec(&d).unwrap()).is_err());
    }
    d["effects"]["pulse"]["layers"][0]["socket"] = json!({"directions":32});
    d["effects"]["pulse"]["layers"][0]["playback"] =
        json!({"fps":30,"ticksPerSecond":15,"length":3});
    assert!(parse(&serde_json::to_vec(&d).unwrap()).is_err());
}

#[test]
fn timeline_sounds_and_comfort_controls_are_bounded() {
    let mut v = document();
    v["effects"]["pulse"]["sounds"] = json!([{"at":1,"sound":"TeslaTankAttack","cooldown":6}]);
    v["effects"]["pulse"]["layers"][0]["sensitivity"] = json!("distortion");
    let b = read(&v).unwrap();
    assert_eq!(b.manifest.effects["pulse"].sounds[0].anchor, Anchor::Origin);
    for bad in [
        json!([{"sound":"../track.wav"}]),
        json!([{"sound":"test","at":54000}]),
        json!([{"sound":"test","cooldown":3601}]),
        json!(vec![json!({"sound":"test"}); 9]),
    ] {
        v["effects"]["pulse"]["sounds"] = bad;
        assert!(read(&v).is_err());
    }
}
