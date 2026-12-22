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
            // ASIO (the Yamaha Steinberg USB driver) is the low-latency path; WASAPI is the
            // fallback and is also used for external sources (loopback, VB-Cable).
            b.flag_if_supported("/utf-8").define("__WINDOWS_ASIO__", None)
                .define("__WINDOWS_WASAPI__", None)
                .define("NOMINMAX", None)
                .define("_CRT_SECURE_NO_WARNINGS", None)
                .include("engine/third_party/rtaudio/asio");
            for f in ["asio.cpp", "asiodrivers.cpp", "asiolist.cpp", "iasiothiscallresolver.cpp"] {
                b.file(format!("engine/third_party/rtaudio/asio/{f}"));
            }
            for l in ["ole32", "oleaut32", "winmm", "ksuser", "mfplat", "mfuuid", "wmcodecdspuuid", "advapi32", "user32", "avrt"] {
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
