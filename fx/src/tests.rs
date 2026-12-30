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
