fn main() {
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    // A Git checkout builds without the local unit tests.
    println!("cargo:rustc-check-cfg=cfg(xad_local_tests)");
    if std::path::Path::new("tests/unit").is_dir() {
        println!("cargo:rerun-if-changed=tests/unit");
        println!("cargo:rustc-cfg=xad_local_tests");
    }

    let target = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let lib = format!("{root}/build/sysroot/usr/lib/{target}-linux-gnu");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={lib}/librandomx.so");
    if std::path::Path::new(&lib).join("librandomx.so").exists() {
        println!("cargo:rustc-link-search=native={lib}");
        println!("cargo:rustc-link-arg=-Wl,-rpath,{lib}");
    }
    println!("cargo:rustc-link-lib=randomx");
}
