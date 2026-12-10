fn main() {
    // The UI only builds for Windows; skip on other targets so the rest of
    // the workspace still builds and tests on Linux/macOS.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        slint_build::compile("ui/bar.slint").expect("slint compile");
    }
    println!("cargo:rerun-if-changed=ui/bar.slint");
}
