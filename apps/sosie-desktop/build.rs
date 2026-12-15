//! Gives the Windows executable its icon. Nothing to do on other systems.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=packaging/windows/sosie.rc");
    println!("cargo:rerun-if-changed=packaging/icons/sosie.ico");
    // Only the app itself: test binaries need no icon.
    embed_resource::compile_for(
        "packaging/windows/sosie.rc",
        ["sosie-desktop"],
        embed_resource::ParamsIncludeDirs(["packaging/windows"]),
    )
    .manifest_optional()
    .expect("cannot compile the Windows resources");
}
