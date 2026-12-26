use std::env;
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

    let mut cfg = cmake::Config::new(&mgba_dir);
    cfg.define("CMAKE_POLICY_VERSION_MINIMUM", "3.5")
        .define("LIBMGBA_ONLY", "ON")
        .define("DISABLE_FRONTENDS", "ON")
        .define("DISABLE_DEPS", "ON")
        .define("BUILD_STATIC", "ON")
        .define("BUILD_SHARED", "OFF")
        .define("BUILD_QT", "OFF")
        .define("BUILD_SDL", "OFF")
        .define("BUILD_GL", "OFF")
        .define("BUILD_GLES2", "OFF")
        .define("BUILD_GLES3", "OFF")
        .define("BUILD_PYTHON", "OFF")
        .define("BUILD_LTO", "OFF")
        .define("M_CORE_GBA", "ON")
        .define("M_CORE_GB", "OFF")
        .define("USE_DEBUGGERS", "OFF")
        .define("USE_GDB_STUB", "OFF")
        .define("USE_FFMPEG", "OFF")
        .define("USE_ZLIB", "OFF")
        .define("USE_MINIZIP", "OFF")
        .define("USE_PNG", "OFF")
        .define("USE_LIBZIP", "OFF")
        .define("USE_SQLITE3", "OFF")
        .define("USE_ELF", "OFF")
        .define("USE_LUA", "OFF")
        .define("USE_LZMA", "OFF")
        .define("USE_DISCORD_RPC", "OFF")
        .define("ENABLE_SCRIPTING", "OFF")
        .define("CMAKE_INSTALL_LIBDIR", "lib")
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
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
        .generate()
        .expect("unable to generate libmgba bindings");

    let out_path = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    bindings
        .write_to_file(out_path.join("mgba_bindings.rs"))
        .expect("couldn't write mgba_bindings.rs");
}
