fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-env-changed=DEP_SYPHON_FRAMEWORK_DIR");
        if let Ok(path) = std::env::var("DEP_SYPHON_FRAMEWORK_DIR") {
            println!("cargo:rustc-link-arg=-Wl,-rpath,{path}");
        }
        println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
    }
}
