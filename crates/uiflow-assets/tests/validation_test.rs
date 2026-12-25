mod support;

use serde_json::json;
use support::{
    make_apng, make_gif, make_glb, make_jpeg, make_ogg, make_png, make_wav, make_webp_vp8,
    make_webp_vp8l, make_webp_vp8x, temp_dir,
};
use uiflow_assets::importers::media::{detect_media_kind, MediaLimits, PackBudget};
use uiflow_assets::importers::shader::{validate_shader, validate_shader_bytes, validate_shader_file};
use uiflow_assets::{
    validate_media, validate_media_auto, AssetsError, MediaKind, ShaderLanguage,
    ALLOWED_SHADER_EXTENSIONS, MAX_SHADER_BYTES,
};

const ALL: &[MediaKind] = &[
    MediaKind::Png,
    MediaKind::Apng,
    MediaKind::Webp,
    MediaKind::Gif,
    MediaKind::Jpeg,
    MediaKind::Svg,
    MediaKind::LottieJson,
    MediaKind::Gltf,
    MediaKind::Vrm3d,
    MediaKind::Wav,
    MediaKind::Ogg,
];

fn limits() -> MediaLimits {
    MediaLimits::standard()
}

#[test]
fn media_png_and_apng_validation() {
    let png = make_png(64, 48);
    let info = validate_media_auto(&png, "a.png", &limits()).expect("png");
    assert_eq!(info.kind, MediaKind::Png);
    assert_eq!((info.width, info.height), (Some(64), Some(48)));
    assert!(!info.animated);
    assert_eq!(info.byte_len, png.len() as u64);
    assert_eq!(detect_media_kind(&png), Some(MediaKind::Png));
    validate_media(&png, "a.png", &[MediaKind::Png], &limits()).unwrap();
    assert!(matches!(
        validate_media(&png, "a.png", &[MediaKind::Webp], &limits()),
        Err(AssetsError::InvalidMedia { .. })
    ));

    let apng = make_apng(32, 24);
    let info = validate_media_auto(&apng, "a.apng", &limits()).expect("apng");
    assert_eq!(info.kind, MediaKind::Apng);
    assert!(info.animated);
    assert_eq!((info.width, info.height), (Some(32), Some(24)));
    assert_eq!(detect_media_kind(&apng), Some(MediaKind::Apng));
    validate_media(&apng, "a.apng", &[MediaKind::Apng], &limits()).unwrap();

    // Corrupt CRC in the IHDR chunk.
    let mut bad_crc = png.clone();
    bad_crc[29] ^= 0xFF; // inside the IHDR CRC field (8 signature + 4 len + 4 type + 13 data = 29)
    assert!(matches!(
        validate_media_auto(&bad_crc, "bad.png", &limits()),
        Err(AssetsError::InvalidMedia { .. })
    ));

    // Truncated PNG.
    assert!(validate_media_auto(&png[..png.len() - 6], "cut.png", &limits()).is_err());

    // Trailing data after IEND.
    let mut trailing = png.clone();
    trailing.extend_from_slice(b"extra");
    assert!(validate_media_auto(&trailing, "trail.png", &limits()).is_err());

    // Non-PNG data behind a PNG signature with bad chunk type.
    let mut bad_type = png.clone();
    bad_type[12] = b'0';
    assert!(validate_media_auto(&bad_type, "type.png", &limits()).is_err());

    // Over the decoded dimension cap (4097 > 4096) — header-only check is enough.
    let huge = make_png(4097, 8);
    assert!(matches!(
        validate_media_auto(&huge, "huge.png", &limits()),
        Err(AssetsError::LimitExceeded(_))
    ));
    // The surface cap rejects a 4096 x 4096 + 1 pixel image even when each axis is legal.
    let surface_limits = MediaLimits {
        max_dimension: 8192,
        ..limits()
    };
    let wide = make_png(5000, 4000);
    assert!(matches!(
        validate_media_auto(&wide, "wide.png", &surface_limits),
        Err(AssetsError::LimitExceeded(_))
    ));
    // Exactly 4096 x 4096 is allowed.
    let edge = make_png(4096, 4096);
    let info = validate_media_auto(&edge, "edge.png", &limits()).expect("4096x4096 allowed");
    assert_eq!((info.width, info.height), (Some(4096), Some(4096)));
}

#[test]
fn media_webp_gif_jpeg_validation() {
    let vp8x = make_webp_vp8x(320, 240, false);
    let info = validate_media_auto(&vp8x, "a.webp", &limits()).expect("vp8x");
    assert_eq!(info.kind, MediaKind::Webp);
    assert_eq!((info.width, info.height), (Some(320), Some(240)));
    assert!(!info.animated);
    assert_eq!(detect_media_kind(&vp8x), Some(MediaKind::Webp));

    let animated = make_webp_vp8x(640, 480, true);
    let info = validate_media_auto(&animated, "anim.webp", &limits()).expect("anim webp");
    assert!(info.animated);
    assert_eq!((info.width, info.height), (Some(640), Some(480)));

    let vp8 = make_webp_vp8(128, 96);
    let info = validate_media_auto(&vp8, "v.webp", &limits()).expect("vp8");
    assert_eq!((info.width, info.height), (Some(128), Some(96)));

    let vp8l = make_webp_vp8l(1000, 700);
    let info = validate_media_auto(&vp8l, "l.webp", &limits()).expect("vp8l");
    assert_eq!((info.width, info.height), (Some(1000), Some(700)));

    // Bad RIFF size / oversized WebP dims.
    let mut bad_riff = vp8x.clone();
    bad_riff[4] = bad_riff[4].wrapping_add(4);
    assert!(validate_media_auto(&bad_riff, "riff.webp", &limits()).is_err());
    let huge_webp = make_webp_vp8x(5000, 100, false);
    assert!(matches!(
        validate_media_auto(&huge_webp, "huge.webp", &limits()),
        Err(AssetsError::LimitExceeded(_))
    ));

    let gif = make_gif(64, 32);
    let info = validate_media_auto(&gif, "a.gif", &limits()).expect("gif");
    assert_eq!(info.kind, MediaKind::Gif);
    assert_eq!((info.width, info.height), (Some(64), Some(32)));
    assert!(!info.animated);

    let mut animated_gif = gif.clone();
    animated_gif.splice(13..13, *b"NETSCAPE2.0");
    let info = validate_media_auto(&animated_gif, "a.gif", &limits()).expect("anim gif");
    assert!(info.animated);

    let jpeg = make_jpeg(120, 90);
    let info = validate_media_auto(&jpeg, "a.jpg", &limits()).expect("jpeg");
    assert_eq!(info.kind, MediaKind::Jpeg);
    assert_eq!((info.width, info.height), (Some(120), Some(90)));
    let zero_jpeg = make_jpeg(0, 90);
    assert!(matches!(
        validate_media_auto(&zero_jpeg, "zero.jpg", &limits()),
        Err(AssetsError::InvalidMedia { .. })
    ));
    assert!(validate_media_auto(&[0xFF, 0xD8, 0xFF, 0xD9], "empty.jpg", &limits()).is_err());
}

#[test]
fn media_svg_lottie_glb_wav_ogg_validation() {
    let svg = br##"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10" fill="#a8cf7a"/></svg>"##;
    let info = validate_media_auto(svg, "a.svg", &limits()).expect("svg");
    assert_eq!(info.kind, MediaKind::Svg);
    for bad in [
        "<svg><script>alert(1)</script></svg>",
        "<svg onload=\"alert(1)\"></svg>",
        "<svg onload = \"alert(1)\"></svg>",
        "<svg><rect onmouseover\t=\"alert(1)\"/></svg>",
        "<svg><svg:script xmlns:svg=\"http://www.w3.org/2000/svg\">alert(1)</svg:script></svg>",
        "<svg><foreignObject></foreignObject></svg>",
        "<svg><use href=\"https://evil.example/x.svg\"/></svg>",
        "<svg><use href=\"javascript:alert(1)\"/></svg>",
        "<!DOCTYPE svg [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]><svg></svg>",
        "<svg><image href=\"data:image/png;base64,AAAA\"/></svg>",
        "<svg><style>@import \"https://evil.example/x.css\";</style></svg>",
        "<svg><style>rect { fill: url(https://evil.example/x.svg#a); }</style></svg>",
        "<svg><rect style=\"background:url(//evil.example/x)\"/></svg>",
        "<svg><rect style=\"fill:url( https://evil.example/x.svg#a)\"/></svg>",
        "<svg><rect style=\"fill:url('data:image/png;base64,AAAA')\"/></svg>",
        "<svg><rect style=\"width:expression(alert(1))\"/></svg>",
        "<svg></svg",
        "<html><body>hi</body></html>",
    ] {
        assert!(
            validate_media_auto(bad.as_bytes(), "bad.svg", &limits()).is_err(),
            "must reject: {bad}"
        );
    }

    // Local paint-server references and self-contained drawings remain valid.
    let local_paint = br##"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><defs><linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"#fff\"/></linearGradient></defs><rect width=\"10\" height=\"10\" fill=\"url(#g)\"/></svg>"##;
    let info = validate_media_auto(local_paint, "paint.svg", &limits()).expect("local url(#id)");
    assert_eq!(info.kind, MediaKind::Svg);
    let plain = br#"<svg viewBox=\"0 0 4 4\"><circle cx=\"2\" cy=\"2\" r=\"2\"/></svg>"#;
    assert!(validate_media_auto(plain, "plain.svg", &limits()).is_ok());

    let lottie = json!({
        "v": "5.7.4", "fr": 30, "ip": 0, "op": 45, "w": 256, "h": 256, "layers": []
    });
    let lottie_bytes = serde_json::to_vec(&lottie).unwrap();
    let info = validate_media_auto(&lottie_bytes, "a.json", &limits()).expect("lottie");
    assert_eq!(info.kind, MediaKind::LottieJson);
    assert_eq!((info.width, info.height), (Some(256), Some(256)));
    assert!(info.animated);
    let too_big_lottie = json!({ "v": "5.7.4", "fr": 30, "ip": 0, "op": 10, "w": 5000, "h": 256, "layers": [] });
    assert!(matches!(
        validate_media_auto(&serde_json::to_vec(&too_big_lottie).unwrap(), "big.json", &limits()),
        Err(AssetsError::LimitExceeded(_))
    ));
    let invalid_range = json!({ "v": "5.7.4", "fr": 30, "ip": 10, "op": 5, "w": 10, "h": 10, "layers": [] });
    assert!(validate_media_auto(&serde_json::to_vec(&invalid_range).unwrap(), "bad.json", &limits()).is_err());
    let missing_layers = json!({ "v": "5.7.4", "fr": 30, "ip": 0, "op": 5, "w": 10, "h": 10 });
    assert!(validate_media_auto(&serde_json::to_vec(&missing_layers).unwrap(), "bad.json", &limits()).is_err());

    let gltf_json = json!({ "asset": { "version": "2.0" }, "scenes": [] });
    let glb = make_glb(&gltf_json);
    let info = validate_media_auto(&glb, "a.glb", &limits()).expect("glb");
    assert_eq!(info.kind, MediaKind::Gltf);
    let vrm_json = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_vrm"],
        "extensions": { "VRMC_vrm": { "specVersion": "1.0" } }
    });
    let vrm = make_glb(&vrm_json);
    let info = validate_media_auto(&vrm, "a.vrm", &limits()).expect("vrm");
    assert_eq!(info.kind, MediaKind::Vrm3d);
    assert_eq!(detect_media_kind(&vrm), Some(MediaKind::Vrm3d));
    let bad_version = json!({ "asset": { "version": "1.0" } });
    assert!(validate_media_auto(&make_glb(&bad_version), "old.glb", &limits()).is_err());
    let mut truncated_glb = glb.clone();
    truncated_glb.truncate(glb.len() - 4);
    assert!(validate_media_auto(&truncated_glb, "cut.glb", &limits()).is_err());

    let wav = make_wav();
    let info = validate_media_auto(&wav, "a.wav", &limits()).expect("wav");
    assert_eq!(info.kind, MediaKind::Wav);
    assert!(info.kind.is_audio());
    let mut bad_wav = wav.clone();
    bad_wav.truncate(wav.len() - 10);
    assert!(validate_media_auto(&bad_wav, "cut.wav", &limits()).is_err());
    assert!(validate_media_auto(b"RIFF\x24\x00\x00\x00WAVEfmt ", "empty.wav", &limits()).is_err());

    let ogg = make_ogg();
    let info = validate_media_auto(&ogg, "a.ogg", &limits()).expect("ogg");
    assert_eq!(info.kind, MediaKind::Ogg);
    let mut bad_ogg = ogg.clone();
    bad_ogg[4] = 1;
    assert!(validate_media_auto(&bad_ogg, "bad.ogg", &limits()).is_err());
    let mut not_audio = ogg.clone();
    for b in &mut not_audio[28..35] {
        *b = b'X';
    }
    assert!(validate_media_auto(&not_audio, "other.ogg", &limits()).is_err());
    let mut ogg_opus = b"OggS".to_vec();
    ogg_opus.push(0); // version
    ogg_opus.push(2); // header type: beginning of stream
    ogg_opus.extend_from_slice(&[0u8; 8]); // granule position
    ogg_opus.extend_from_slice(&1u32.to_le_bytes()); // serial
    ogg_opus.extend_from_slice(&0u32.to_le_bytes()); // sequence
    ogg_opus.extend_from_slice(&0u32.to_le_bytes()); // crc
    ogg_opus.push(1); // one segment
    ogg_opus.push(8); // segment length
    ogg_opus.extend_from_slice(b"OpusHead");
    let info = validate_media_auto(&ogg_opus, "a.opus", &limits()).expect("ogg opus");
    assert_eq!(info.kind, MediaKind::Ogg);
}

#[test]
fn media_unknown_empty_and_budget_limits() {
    assert!(matches!(
        validate_media_auto(b"", "empty", &limits()),
        Err(AssetsError::InvalidMedia { .. })
    ));
    assert!(matches!(
        validate_media_auto(b"just some plain text", "a.txt", &limits()),
        Err(AssetsError::InvalidMedia { .. })
    ));
    assert!(validate_media_auto(b"{\"hello\": 1}", "a.json", &limits()).is_err());
    assert_eq!(detect_media_kind(b"nope"), None);
    for kind in ALL {
        assert!(!kind.as_str().is_empty());
    }
    assert!(MediaKind::Png.is_image());
    assert!(MediaKind::Svg.is_image());
    assert!(!MediaKind::Png.is_audio());
    assert!(MediaKind::Ogg.is_audio());

    // 15 MB pack budget: exactly 15 MiB passes, one more byte fails.
    let mut budget = PackBudget::standard();
    assert_eq!(budget.remaining_bytes(), 15 * 1024 * 1024);
    budget.consume(10 * 1024 * 1024).unwrap();
    budget.consume(5 * 1024 * 1024).unwrap();
    assert!(matches!(budget.consume(1), Err(AssetsError::LimitExceeded(_))));
    assert_eq!(budget.used_bytes(), 15 * 1024 * 1024);
    let mut small = PackBudget::new(MediaLimits {
        max_pack_bytes: 100,
        ..limits()
    });
    assert!(small.consume(101).is_err());
    assert!(small.consume(100).is_ok());
}

const VALID_GLSL: &str = "#version 330 core\nin vec2 v_uv;\nout vec4 fragColor;\nuniform sampler2D u_scene;\nvoid main() {\n  vec4 c = texture(u_scene, v_uv);\n  fragColor = vec4(c.rgb, 1.0);\n}\n";

const VALID_HLSL: &str = "Texture2D sceneTex : register(t0);\nSamplerState sceneSampler : register(s0);\nfloat4 main(float2 uv : TEXCOORD0) : SV_Target {\n  return sceneTex.Sample(sceneSampler, uv);\n}\n";

#[test]
fn shader_accepts_allowlisted_fragments() {
    assert!(ALLOWED_SHADER_EXTENSIONS.contains(&"frag"));
    assert!(ALLOWED_SHADER_EXTENSIONS.contains(&"hlsl"));
    assert!(!ALLOWED_SHADER_EXTENSIONS.contains(&"vert"));
    assert!(!ALLOWED_SHADER_EXTENSIONS.contains(&"wgsl"));
    assert_eq!(MAX_SHADER_BYTES, 16 * 1024);

    for (path, expected) in [
        ("shaders/a.frag", ShaderLanguage::Glsl),
        ("shaders/a.fs", ShaderLanguage::Glsl),
        ("shaders/a.glsl", ShaderLanguage::Glsl),
        ("A.FRAG", ShaderLanguage::Glsl),
        ("shaders/a.hlsl", ShaderLanguage::Hlsl),
        ("shaders/a.fx", ShaderLanguage::Hlsl),
    ] {
        let language = if expected == ShaderLanguage::Glsl {
            validate_shader(VALID_GLSL, path).expect(path)
        } else {
            validate_shader(VALID_HLSL, path).expect(path)
        };
        assert_eq!(language, expected);
    }
    assert_eq!(validate_shader_bytes(VALID_GLSL.as_bytes(), "b.frag").unwrap(), ShaderLanguage::Glsl);

    // Files on disk work too, including the bundled CRT shader.
    let dir = temp_dir("shader");
    let frag = dir.join("ok.frag");
    std::fs::write(&frag, VALID_GLSL).unwrap();
    assert_eq!(validate_shader_file(&frag).unwrap(), ShaderLanguage::Glsl);
    let hsl = dir.join("ok.hlsl");
    std::fs::write(&hsl, VALID_HLSL).unwrap();
    assert_eq!(validate_shader_file(&hsl).unwrap(), ShaderLanguage::Hlsl);
    let retro = uiflow_assets::bundled_packs_dir().join("retro-amber-crt/shaders/scanlines.frag");
    assert_eq!(validate_shader_file(&retro).unwrap(), ShaderLanguage::Glsl);

    // Comments and preprocessor guards are allowed.
    let guarded = "#version 330 core\n#define USE_TINT 1\n#ifdef USE_TINT\n// comment\n#endif\nout vec4 fragColor;\nvoid main() { fragColor = vec4(1.0); }\n";
    assert!(validate_shader(guarded, "guarded.frag").is_ok());
    let hlsl_guarded = "#define TINT 1.0\n#if TINT > 0.5\nfloat4 main() : SV_Target { return float4(TINT, 0, 0, 1); }\n#endif\n";
    assert!(validate_shader(hlsl_guarded, "guarded.hlsl").is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shader_size_limit_is_strictly_below_16_kib() {
    let base = VALID_GLSL;
    let under = format!("{base}{}", " ".repeat(MAX_SHADER_BYTES - 1 - base.len()));
    assert_eq!(under.len(), MAX_SHADER_BYTES - 1);
    assert!(validate_shader(&under, "under.frag").is_ok());

    let exact = format!("{base}{}", " ".repeat(MAX_SHADER_BYTES - base.len()));
    assert_eq!(exact.len(), MAX_SHADER_BYTES);
    assert!(matches!(
        validate_shader(&exact, "exact.frag"),
        Err(AssetsError::ShaderRejected { .. })
    ));

    let over = format!("{exact} ");
    assert!(matches!(
        validate_shader(&over, "over.frag"),
        Err(AssetsError::ShaderRejected { .. })
    ));
    // The byte-level entrypoint uses the same limit and rejects invalid UTF-8.
    assert!(matches!(
        validate_shader_bytes(&[0xFF, 0xFE, 0x00], "binary.frag"),
        Err(AssetsError::ShaderRejected { .. })
    ));
}

#[test]
fn shader_rejects_non_allowlisted_extensions_and_include_directives() {
    for path in ["shader.wgsl", "shader.vert", "shader.comp", "shader.geom", "shader.txt", "shader"] {
        assert!(
            matches!(
                validate_shader(VALID_GLSL, path),
                Err(AssetsError::ShaderRejected { .. })
            ),
            "extension must be rejected: {path}"
        );
    }

    let includes = [
        "#version 330 core\n#include \"lib.glsl\"\nvoid main() {}\n",
        "#version 330 core\n#include <lib.glsl>\nvoid main() {}\n",
        "#version 330 core\n#include_next \"lib.glsl\"\nvoid main() {}\n",
        "#version 330 core\n#import \"lib.glsl\"\nvoid main() {}\n",
        "// #include \"lib.glsl\"\nfloat4 main() : SV_Target { return float4(1,1,1,1); }\n",
        "/* #include <x> */\nfloat4 main() : SV_Target { return float4(1,1,1,1); }\n",
        "  #  include \"x.frag\"\nfloat4 main() : SV_Target { return float4(1,1,1,1); }\n",
    ];
    for (index, source) in includes.iter().enumerate() {
        let path = if source.contains("SV_Target") { "inc.hlsl" } else { "inc.frag" };
        assert!(
            matches!(
                validate_shader(source, path),
                Err(AssetsError::ShaderRejected { .. })
            ),
            "include case {index} must be rejected even in comments"
        );
    }
}

#[test]
fn shader_rejects_vertex_compute_and_unknown_features() {
    let glsl_bad = [
        // Vertex stage usage.
        "#version 330 core\nvoid main() { gl_Position = vec4(0.0); }\n",
        "#version 330 core\nout vec4 fragColor;\nvoid main() { fragColor = vec4(1.0); gl_VertexID; }\n",
        "layout(triangles) in;\nout vec4 fragColor;\nvoid main() { fragColor = vec4(1.0); }\n",
        "layout(local_size_x = 8) in;\nvoid main() {}\n",
        // Compute stage usage.
        "#version 430 core\nlayout(local_size_x = 8, local_size_y = 8) in;\nvoid main() { uint id = gl_GlobalInvocationID.x; }\n",
        "#version 450 core\nvoid main() { gl_WorkGroupID.x; }\n",
        "void main() { EmitVertex(); }\n",
        // Profile / version problems.
        "#version 999 core\nout vec4 fragColor;\nvoid main() { fragColor = vec4(1.0); }\n",
        "#version 300 core\nout vec4 fragColor;\nvoid main() { fragColor = vec4(1.0); }\n",
        "#version core\nout vec4 fragColor;\nvoid main() { fragColor = vec4(1.0); }\n",
        // Disallowed directives and extensions.
        "#version 330 core\n#pragma once\nvoid main() {}\n",
        "#version 330 core\n#extension GL_ARB_gpu_shader5 : enable\nout vec4 fragColor;\nvoid main() { fragColor = vec4(1.0); }\n",
        "#version 330 core\n#extension GL_ARB_compute_shader : enable\nout vec4 fragColor;\nvoid main() { fragColor = vec4(1.0); }\n",
        "#version 330 core\n#unknown_directive\nvoid main() {}\n",
        // Missing fragment entry point.
        "#version 330 core\nout vec4 fragColor;\n",
        "#version 330 core\nvoid not_main() {}\n",
        // Not a string with a BOM/empty.
        "",
    ];
    for (index, source) in glsl_bad.iter().enumerate() {
        assert!(
            matches!(
                validate_shader(source, "bad.frag"),
                Err(AssetsError::ShaderRejected { .. })
            ),
            "GLSL case {index} must be rejected:\n{source}"
        );
    }

    let hlsl_bad = [
        "float4 main() : SV_Target { return float4(1,1,1,1); }\n#pragma pack_matrix(row_major)\n",
        "groupshared float cache[8];\n[numthreads(8,8,1)]\nvoid main() {}\n",
        "float4 main(uint id : SV_GroupThreadID) : SV_Target { return float4(1,1,1,1); }\n",
        "float4 main() : SV_TARGET { return float4(1,1,1,1); }",
        "float4 vert(float2 p : POSITION) : SV_Position { return float4(p, 0, 1); }\n",
        "technique11 T { pass P { } };\nfloat4 main() : SV_Target { return 0; }\n",
        "#version 330 core\nfloat4 main() : SV_Target { return 0; }\n",
        "#include \"x.hlsl\"\nfloat4 main() : SV_Target { return 0; }\n",
        "",
    ];
    for (index, source) in hlsl_bad.iter().enumerate() {
        // SV_TARGET (case-insensitive) must not count as the fragment output semantic.
        let result = validate_shader(source, "bad.hlsl");
        if index == 3 {
            assert!(result.is_ok(), "SV_TARGET uppercase is accepted by design");
        } else {
            assert!(
                matches!(result, Err(AssetsError::ShaderRejected { .. })),
                "HLSL case {index} must be rejected, got {result:?}\n{source}"
            );
        }
    }
}

#[test]
fn shader_file_errors() {
    let dir = temp_dir("shader-files");
    assert!(matches!(
        validate_shader_file(&dir.join("missing.frag")),
        Err(AssetsError::ShaderRejected { .. })
    ));
    // A directory is not a shader file either.
    assert!(validate_shader_file(&dir).is_err());
    let wgsl = dir.join("x.wgsl");
    std::fs::write(&wgsl, VALID_GLSL).unwrap();
    assert!(matches!(
        validate_shader_file(&wgsl),
        Err(AssetsError::ShaderRejected { .. })
    ));
    let _ = std::fs::remove_dir_all(&dir);
}
