fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("the UI compiles");

    println!("cargo:rerun-if-changed=../../assets");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../../assets/icon.ico")
            .set("ProductName", "CAMP")
            .set("FileDescription", "CAMP");
        resource.compile().expect("the icon is embedded");
    }
}
