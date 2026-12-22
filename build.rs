mod demo;
use std::fs;
fn main() {
    println!("cargo:rerun-if-changed=demo");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("DEMO.IT"), demo::module()).unwrap();
    let root = "vendor/it2play";
    println!("cargo:rerun-if-changed={root}");
    println!("cargo:rerun-if-changed=native");
    let mut c = cc::Build::new();
    c.include(root)
        .file("native/engine.c")
        .flag("-include")
        .flag("native/mixer.h")
        .flag("-fwrapv")
        .flag("-fno-strict-aliasing");
    for dir in ["", "it2drivers", "loaders"] {
        for file in fs::read_dir(format!("{root}/{dir}")).unwrap() {
            let path = file.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "c") {
                c.file(path);
            }
        }
    }
    c.compile("it2play");
    cc::Build::new()
        .file("native/window.m")
        .flag("-fobjc-arc")
        .compile("window");
    cc::Build::new().file("native/midi.c").compile("midi");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=CoreFoundation");
    println!("cargo:rustc-link-lib=framework=CoreMIDI");
    println!("cargo:rustc-link-lib=framework=CoreGraphics");
    println!("cargo:rustc-link-lib=framework=QuartzCore");
}
