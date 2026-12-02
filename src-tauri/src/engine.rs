//! cxx bridge to the C++ audio engine (engine/src/engine.cpp).

#[cxx::bridge(namespace = "kara")]
pub mod ffi {
    #[derive(Debug, Clone, Serialize)]
    struct DeviceInfo {
        id: u32,
        name: String,
        inputs: u32,
        outputs: u32,
        default_in: bool,
        default_out: bool,
        preferred_rate: u32,
    }

    #[derive(Debug, Clone, Default, Serialize)]
    struct EngineStatus {
        open: bool,
        playing: bool,
        position: f64,
        duration: f64,
        sample_rate: u32,
        buffer_frames: u32,
        stream_latency: u32,
        in_channels: u32,
        level1: f32,
        level2: f32,
        latency_state: i32,
        latency_ms: f64,
        xruns: u32,
    }

    unsafe extern "C++" {
        include!("engine.h");
        type Engine;
        fn new_engine() -> UniquePtr<Engine>;
        fn list_devices(self: Pin<&mut Engine>) -> Vec<DeviceInfo>;
        fn open(self: Pin<&mut Engine>, device_id: u32, sample_rate: u32, buffer_frames: u32) -> String;
        fn close(self: Pin<&mut Engine>);
        fn load_pcm(self: Pin<&mut Engine>, data: &[f32], channels: u32, rate: u32) -> String;
        fn load_demo(self: Pin<&mut Engine>, variant: u32);
        fn play(self: Pin<&mut Engine>);
        fn pause(self: Pin<&mut Engine>);
        fn seek(self: Pin<&mut Engine>, seconds: f64);
        fn set_music_gain(self: Pin<&mut Engine>, gain: f32);
        fn start_latency_test(self: Pin<&mut Engine>);
        fn status(self: &Engine) -> EngineStatus;
    }
}

// The engine is only touched behind a Mutex on the Rust side; its own
// realtime thread talks to it through atomics.
unsafe impl Send for ffi::Engine {}
