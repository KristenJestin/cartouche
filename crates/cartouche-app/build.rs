//! The Windows program carries its icon: the compiled resource `tools/icons.py` makes goes to the
//! linker, so that the build needs no resource compiler.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let of = |name| std::env::var(name).unwrap_or_default();
    if of("CARGO_CFG_TARGET_OS") == "windows" && of("CARGO_CFG_TARGET_ENV") == "msvc" {
        let icon = format!(
            "{}/../../assets/icon/cartouche.res",
            of("CARGO_MANIFEST_DIR")
        );
        println!("cargo::rerun-if-changed={icon}");
        println!("cargo::rustc-link-arg-bin=cartouche={icon}");
    }
}
