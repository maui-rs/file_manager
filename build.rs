use std::{env, path::PathBuf};

fn main() {
    let target = env::var("TARGET").unwrap();
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("ohos") {
        println!("cargo:rerun-if-env-changed=OHOS_SDK_NATIVE");
        println!("cargo:rerun-if-changed=platforms/ohos/cloud.cpp");
        let ndk = PathBuf::from(
            env::var_os("OHOS_SDK_NATIVE")
                .or_else(|| env::var_os("OHOS_NDK_HOME"))
                .expect("OHOS native SDK"),
        );
        let arch = target.split('-').next().unwrap();
        let cxx = ndk.join("llvm/bin").join(format!(
            "{target}-clang++{}",
            if cfg!(windows) { ".cmd" } else { "" }
        ));
        cc::Build::new()
            .cpp(true)
            .compiler(cxx)
            .cpp_link_stdlib(None)
            .file("platforms/ohos/cloud.cpp")
            .std("c++17")
            .flag("-fno-exceptions")
            .compile("file_manager_cloud");
        println!(
            "cargo:rustc-link-search=native={}",
            ndk.join("llvm/lib")
                .join(format!("{arch}-linux-ohos"))
                .display()
        );
        println!("cargo:rustc-link-lib=static=c++_static");
        return;
    }
    maui_plugin::swiftpm::build(
        "Mauifile_manager",
        &[
            ("macos", "platforms/apple"),
            ("ios", "platforms/apple"),
            ("tvos", "platforms/apple"),
            ("watchos", "platforms/apple"),
        ],
    );
}
