fn main() {
    tauri_build::build();

    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let mut b = cxx_build::bridge("src/engine.rs");
    b.file("engine/src/engine.cpp")
        .file("engine/third_party/rtaudio/RtAudio.cpp")
        .include("engine/include")
        .include("engine/third_party/rtaudio")
        .include("engine/third_party/dr_libs")
        .flag_if_supported("-std=c++17")
        .flag_if_supported("/std:c++17")
        .flag_if_supported("-Wno-unused-parameter")
        .flag_if_supported("-Wno-deprecated-declarations");
    match os.as_str() {
        "macos" => {
            b.define("__MACOSX_CORE__", None);
            println!("cargo:rustc-link-lib=framework=CoreAudio");
            println!("cargo:rustc-link-lib=framework=CoreFoundation");
        }
        "windows" => {
            // M1 uses WASAPI; ASIO needs the Steinberg SDK and comes later.
            b.define("__WINDOWS_WASAPI__", None);
            for l in ["ole32", "winmm", "ksuser", "mfplat", "mfuuid", "wmcodecdspuuid"] {
                println!("cargo:rustc-link-lib={l}");
            }
        }
        _ => {
            b.define("__LINUX_ALSA__", None);
            println!("cargo:rustc-link-lib=asound");
            println!("cargo:rustc-link-lib=pthread");
        }
    }
    b.compile("kara_engine");
    for f in ["src/engine.rs", "engine/src/engine.cpp", "engine/include/engine.h", "engine/include/dsp_slot.h"] {
        println!("cargo:rerun-if-changed={f}");
    }
}
