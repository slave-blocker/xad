fn main() {
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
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
