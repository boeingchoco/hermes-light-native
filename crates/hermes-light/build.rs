//! Embeds the icon and the version into the Windows exe. GPUI embeds the manifest.

use std::env::var;

fn main() {
    println!("cargo:rerun-if-changed=windows/app.rc");
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    if var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let cargo = |name: &str| var(name).unwrap_or_else(|_| panic!("Cargo sets {name}"));
        // Windows compares four numbers. The text also names a preview such as 1.2.0-rc.1.
        let version = format!(
            "#define VERSION_NUMBERS {},{},{},0\n#define VERSION_TEXT \"{}\"\n",
            cargo("CARGO_PKG_VERSION_MAJOR"),
            cargo("CARGO_PKG_VERSION_MINOR"),
            cargo("CARGO_PKG_VERSION_PATCH"),
            cargo("CARGO_PKG_VERSION"),
        );
        // The resource compiler looks for included files in this folder.
        let header = std::path::Path::new(&cargo("OUT_DIR")).join("version.h");
        std::fs::write(header, version).expect("writing version.h failed");
        embed_resource::compile("windows/app.rc", embed_resource::NONE)
            .manifest_required()
            .expect("compiling windows/app.rc failed");
    }
}
