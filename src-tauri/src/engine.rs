//! cxx bridge to the C++ audio engine (engine/src/engine.cpp).

#[allow(dead_code)] // render_offline is for tests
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
        /// A live source (AirPlay, Bluetooth, line-in) is playing instead of a file.
        live: bool,
        live_fill_ms: f64,
        live_level: f32,
        live_underruns: u32,
        live_device: bool,
        /// Audio API of the main stream: "asio", "wasapi", "core", "alsa".
        api: String,
        /// Capture endpoint used for the mics when it differs from the output (WASAPI).
        input_name: String,
    }

    unsafe extern "C++" {
        include!("engine.h");
        type Engine;
        fn new_engine() -> UniquePtr<Engine>;
        fn apis(self: Pin<&mut Engine>) -> Vec<String>;
        fn system_api(self: Pin<&mut Engine>) -> String;
        fn list_devices(self: Pin<&mut Engine>, api: &str) -> Vec<DeviceInfo>;
        fn open(self: Pin<&mut Engine>, api: &str, device_id: u32, sample_rate: u32, buffer_frames: u32, output_only: bool) -> String;
        fn close(self: Pin<&mut Engine>);
        fn control_panel(self: Pin<&mut Engine>) -> String;
        fn load_pcm(self: Pin<&mut Engine>, data: &[f32], channels: u32, rate: u32) -> String;
        fn load_dual(self: Pin<&mut Engine>, first: Vec<f32>, second: Vec<f32>, second_on: bool) -> String;
        fn select_second(self: Pin<&mut Engine>, on: bool);
        fn load_demo(self: Pin<&mut Engine>, variant: u32);
        fn play(self: Pin<&mut Engine>);
        fn pause(self: Pin<&mut Engine>);
        fn seek(self: Pin<&mut Engine>, seconds: f64);
        fn set_music_gain(self: Pin<&mut Engine>, gain: f32);
        fn start_latency_test(self: Pin<&mut Engine>);
        fn status(self: &Engine) -> EngineStatus;
        fn set_live(self: Pin<&mut Engine>, on: bool);
        fn push_live(self: Pin<&mut Engine>, data: &[f32], channels: u32, rate: u32);
        fn open_live_device(self: Pin<&mut Engine>, device_id: u32, first_channel: u32) -> String;
        fn close_live_device(self: Pin<&mut Engine>);
        fn render_offline(self: Pin<&mut Engine>, frames: u32) -> Vec<f32>;
    }
}

// The engine is only touched behind a Mutex on the Rust side; its own
// realtime thread talks to it through atomics.
unsafe impl Send for ffi::Engine {}
