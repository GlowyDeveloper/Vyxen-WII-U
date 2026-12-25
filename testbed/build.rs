use core::convert::From;
use core::default::Default;
use naga::back::glsl;
use naga::front::wgsl;
use naga::valid::{Capabilities, ValidationFlags, Validator};
use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

fn error(title: &str, details: &str, fix: &str) {
    println!("cargo::error={title}");
    println!("cargo::error=\r\x1b[2K \x1b[1;34m|\x1b[0m       {details}");
    println!("cargo::error=\r\x1b[2K \x1b[1;32m|\x1b[0m  Fix: {fix}");
}

fn main() {
    println!("cargo:rerun-if-changed=src/wgsl_shaders/triangle.wgsl");

    let wgsl_src = fs::read_to_string("src/wgsl_shaders/triangle.wgsl").unwrap();
    let module = wgsl::parse_str(&wgsl_src).expect("Failed to parse wgsl");

    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .expect("wgsl validation failed");

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    let write_stage = |stage: naga::ShaderStage, entry: &str, filename: &str| {
        let mut glsl_out = String::new();
        let options = glsl::Options {
            version: glsl::Version::Desktop(330),
            writer_flags: glsl::WriterFlags::empty(),
            ..Default::default()
        };
        let pipeline_options = glsl::PipelineOptions {
            shader_stage: stage,
            entry_point: entry.to_string(),
            multiview: None,
        };

        let mut writer = glsl::Writer::new(
            &mut glsl_out,
            &module,
            &info,
            &options,
            &pipeline_options,
            naga::proc::BoundsCheckPolicies::default(),
        )
        .unwrap();

        let _ = fs::remove_file(out_dir.join(filename));
        writer.write().expect("Failed to write glsl");
        fs::write(out_dir.join(filename), glsl_out).unwrap();
    };

    write_stage(naga::ShaderStage::Vertex, "vs_main", "vertex.glsl");
    write_stage(naga::ShaderStage::Fragment, "fs_main", "fragment.glsl");

    let cafe_glsl_env = env::var("CAFE_GLSL");
    if cafe_glsl_env.is_err() {
        error(
            "CAFE_GLSL is not set.",
            "CAFE_GLSL is required to pre-compile shaders.",
            "Download a working glslcompiler binary from https://github.com/Exzap/CafeGLSL/releases and point CAFE_GLSL to it.",
        );
        return;
    }

    // The file does not exist on a clean checkout, so ignore the error.
    let _ = fs::remove_file("src/precompiled_shaders/triangle.gsh");

    let output = Command::new(cafe_glsl_env.unwrap())
        .args([
            "-vs",
            out_dir.join("vertex.glsl").to_str().unwrap(),
            "-ps",
            out_dir.join("fragment.glsl").to_str().unwrap(),
            "-o",
            "src/precompiled_shaders/triangle.gsh",
        ])
        .output()
        .expect("Failed to run glslcompiler");

    if !output.status.success() {
        eprintln!("glslcompiler exit code: {:?}", output.status.code());

        eprintln!("stdout:\n{}", String::from_utf8_lossy(&output.stdout));

        eprintln!("stderr:\n{}", String::from_utf8_lossy(&output.stderr));

        panic!("glslcompiler failed");
    }

    println!("cargo:rerun-if-env-changed=DEVKITPRO");
    println!("cargo:rerun-if-env-changed=WUT_REF");

    let devkitpro =
        env::var("DEVKITPRO").expect("DEVKITPRO must point to your devkitPro installation");

    let devkitppc = env::var("DEVKITPPC").unwrap_or_else(|_| format!("{}/devkitPPC", devkitpro));

    let wut_ref_name = env::var("WUT_REF").unwrap_or_else(|_| "master".to_string());
    let home = env::var("HOME").expect("HOME is not set");
    let wut_dir = PathBuf::from(home)
        .join(".cache/vyxen-wut")
        .join(wut_ref_name.replace('/', "-"));

    let wut_ref = env::var("WUT_REF").unwrap_or_else(|_| "master".to_string());

    if !wut_dir.join(".git").exists() {
        let status = Command::new("git")
            .args([
                "clone",
                "--depth",
                "1",
                "--branch",
                &wut_ref,
                "https://github.com/devkitPro/wut.git",
            ])
            .arg(&wut_dir)
            .status()
            .expect("Failed to execute git");

        assert!(status.success(), "Failed to clone WUT");
    }

    let status = Command::new("make")
        .arg("-j")
        .current_dir(&wut_dir)
        .env("DEVKITPRO", &devkitpro)
        .env("DEVKITPPC", &devkitppc)
        .status()
        .expect("Failed to execute make");

    assert!(status.success(), "Failed to build WUT");

    let lib_dir = wut_dir.join("lib");

    assert!(
        lib_dir.join("libwut.a").exists(),
        "WUT build did not produce libwut.a"
    );

    println!("cargo:rustc-link-search=native={}", lib_dir.display());

    // Link with our own script. These flags replace the ones wut.specs added.
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rerun-if-changed=../linker.ld");
    println!("cargo:rustc-link-arg=-T");
    println!("cargo:rustc-link-arg={manifest_dir}/../linker.ld");
    println!(
        "cargo:rustc-link-arg=-Wl,--gc-sections,--emit-relocs,--no-eh-frame-hdr,-z,nocopyreloc"
    );

    // Pass the libraries as link args so they really sit inside the group.
    // `rustc-link-lib` entries are placed elsewhere on the linker command line.
    for arg in [
        // Pull in wut's crt0 (entry point and __preinit_user export).
        "-Wl,--undefined=__rpx_start",
        "-Wl,--start-group",
        "-lwut",
        "-lsysbase",
        "-lc",
        "-lm",
        "-lgcc",
        "-Wl,--end-group",
    ] {
        println!("cargo:rustc-link-arg={arg}");
    }

    println!("cargo:include={}", wut_dir.join("include").display());
    println!(
        "cargo:include={}",
        wut_dir.join("libraries/libwhb/include").display()
    );
    println!(
        "cargo:include={}",
        wut_dir.join("libraries/libgfd/include").display()
    );
}
