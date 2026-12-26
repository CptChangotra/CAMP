fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("the UI compiles");

    println!("cargo:rerun-if-changed=../../assets");
    // The updater tells two builds of one version apart.
    println!("cargo:rerun-if-changed=../../Cargo.toml");
    let manifest = std::fs::read_to_string("../../Cargo.toml").expect("the workspace manifest");
    let build = manifest
        .lines()
        .find_map(|line| line.strip_prefix("build = "))
        .unwrap_or("1");
    println!("cargo:rustc-env=CAMP_BUILD={}", build.trim());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../../assets/icon.ico")
            .set("ProductName", "CAMP")
            .set("FileDescription", "CAMP");
        resource.compile().expect("the icon is embedded");
    }
}
