use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    tauri_build::build();
    build_libmgba();
}

fn build_libmgba() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let mgba_dir = manifest_dir.join("..").join("third_party").join("mgba");
    let wrapper_h = manifest_dir.join("wrapper.h");

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=wrapper.h");
    println!(
        "cargo:rerun-if-changed={}",
        mgba_dir.join("CMakeLists.txt").display()
    );

    assert!(
        mgba_dir.join("CMakeLists.txt").exists(),
        "third_party/mgba submodule is missing; run `git submodule update --init --recursive`"
    );

    // ios/scripts/build-core.sh reads the same file, so both apps run the same emulator.
    let settings = mgba_dir.with_file_name("mgba-build.txt");
    println!("cargo:rerun-if-changed={}", settings.display());
    let settings = fs::read_to_string(settings).expect("read third_party/mgba-build.txt");
    let mut lines = settings.lines();
    let commit = lines
        .next()
        .and_then(|line| line.strip_prefix("commit "))
        .filter(|hash| hash.len() == 40 && hash.bytes().all(|b| b"0123456789abcdef".contains(&b)))
        .expect("line 1 of third_party/mgba-build.txt must be `commit` and its 40 digits");
    println!("cargo:rustc-env=MGBA_COMMIT={commit}");
    assert!(lines.clone().count() > 0, "mgba-build.txt has no settings");

    let mut cfg = cmake::Config::new(&mgba_dir);
    for line in lines {
        match line.split_once('=') {
            Some((name, value)) if !name.is_empty() => cfg.define(name, value),
            _ => panic!("third_party/mgba-build.txt: `{line}` must be NAME=VALUE"),
        };
    }
    cfg.define("CMAKE_INSTALL_LIBDIR", "lib")
        .define("CMAKE_INSTALL_INCLUDEDIR", "include")
        .build_target("mgba");

    // Release C optimization keeps emulated 60 fps fast even under `cargo test` debug builds.
    cfg.profile("Release");

    let dst = cfg.build();
    let build_dir = dst.join("build");

    // Single-config generators (Unix Makefiles/Ninja) emit libmgba.a in build_dir;
    // multi-config generators (MSVC) emit mgba.lib in build_dir/Release.
    println!("cargo:rustc-link-search=native={}", build_dir.display());
    println!(
        "cargo:rustc-link-search=native={}",
        build_dir.join("Release").display()
    );
    println!("cargo:rustc-link-lib=static=mgba");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match target_os.as_str() {
        "macos" => {
            println!("cargo:rustc-link-lib=framework=Foundation");
        }
        "linux" => {
            println!("cargo:rustc-link-lib=m");
            println!("cargo:rustc-link-lib=pthread");
        }
        "windows" => {
            println!("cargo:rustc-link-lib=ws2_32");
            println!("cargo:rustc-link-lib=shlwapi");
        }
        _ => {}
    }

    let bindings = bindgen::Builder::default()
        .header(wrapper_h.to_str().expect("UTF-8 wrapper.h path"))
        .clang_arg(format!("-I{}", mgba_dir.join("include").display()))
        .clang_arg(format!("-I{}", build_dir.join("include").display()))
        .clang_arg("-DM_CORE_GBA=1")
        .allowlist_function("mCore.*")
        .allowlist_function("mLog.*")
        .allowlist_function("ConfigurationSetValue")
        .allowlist_function("GBAIsROM")
        .allowlist_function("VFile.*")
        .allowlist_function("blip_.*")
        .allowlist_type("mCore")
        .allowlist_type("mPlatform")
        .allowlist_type("mLogger")
        .allowlist_type("mLogLevel")
        .allowlist_type("VFile")
        .allowlist_type("blip_t")
        .allowlist_type("color_t")
        .allowlist_type("GBA.*")
        .allowlist_var("GBA_VIDEO_.*")
        .allowlist_var("mPLATFORM_.*")
        .allowlist_var("mLOG_.*")
        .allowlist_var("projectVersion")
        .allowlist_var("gitCommit")
        .allowlist_var("GBASavestateVersion")
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
        .generate()
        .expect("unable to generate libmgba bindings");

    let out_path = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    bindings
        .write_to_file(out_path.join("mgba_bindings.rs"))
        .expect("couldn't write mgba_bindings.rs");
}
