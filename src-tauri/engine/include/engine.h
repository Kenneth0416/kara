// Kara audio engine (C++17).
// One duplex stream on the URX22C: stereo backing track out, up to two mic channels in.
// The realtime callback never allocates or locks.
#pragma once

#include <atomic>
#include <cstdint>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

#include "rust/cxx.h"

class RtAudio;

namespace kara {

struct DeviceInfo;
struct EngineStatus;

// Stereo interleaved float samples at the engine's sample rate.
struct Track {
  std::vector<float> data, alternate;
  rust::Vec<float> primary48, alternate48;
  float blend = 0.f;  // only touched by the render thread after publication
  int64_t frames = 0;
};

class Engine {
 public:
  Engine();
  ~Engine();

  // Audio APIs compiled in, best first: Windows "asio", "wasapi"; macOS "core"; Linux "alsa".
  rust::Vec<rust::String> apis();
  // The API used for everything except the main stream (external sources): WASAPI on Windows.
  rust::String system_api();
  // Devices of one API ("" = the API of the main stream). Ids are only valid for that API.
  rust::Vec<DeviceInfo> list_devices(rust::Str api);
  // Returns an empty string on success, otherwise a readable error.
  rust::String open(rust::Str api, uint32_t device_id, uint32_t sample_rate, uint32_t buffer_frames, bool output_only);
  void close();
  // Opens the ASIO driver's own settings window (buffer size lives there). Empty on success.
  rust::String control_panel();

  rust::String load_wav(rust::Str path);
  // Decoded audio from the Rust side (any format), interleaved, any channel count / rate.
  rust::String load_pcm(rust::Slice<const float> data, uint32_t channels, uint32_t rate);
  rust::String load_dual(rust::Vec<float> first, rust::Vec<float> second, bool second_on);
  void select_second(bool on) { second_.store(on, std::memory_order_relaxed); }
  void load_demo(uint32_t variant);

  void play();
  void pause();
  void seek(double seconds);
  void set_music_gain(float gain);
  void start_latency_test();

  // ---- Live source ("temporary song": AirPlay, Bluetooth, line-in) ----
  // While live mode is on, the backing track is replaced by whatever is pushed
  // into the live ring buffer. It goes through the same music gain.
  void set_live(bool on);
  // Producer side (one producer at a time): interleaved samples at any rate and channel count.
  // Resampled to the engine rate, with a slow drift correction that keeps ~100 ms buffered.
  void push_live(rust::Slice<const float> data, uint32_t channels, uint32_t rate);
  // Captures a second audio device (a loopback driver, a line-in, or on Windows the
  // loopback of an output device) into the live ring. Empty string on success.
  rust::String open_live_device(uint32_t device_id, uint32_t first_channel);
  void close_live_device();
  // Renders `frames` frames without an audio device (tests and diagnostics).
  rust::Vec<float> render_offline(uint32_t frames);

  EngineStatus status() const;

  // Called from the audio callback only.
  int process(float* out, const float* in, unsigned int frames);
  std::atomic<uint32_t> xruns{0};

 private:
  void swap_track(std::unique_ptr<Track> next);
  void push_frames(const float* data, size_t frames, uint32_t channels, uint32_t rate);
  void mix_live(float* out, unsigned int frames, float gain);

 public:
  // Called from the live device callback only.
  int process_live_input(const float* in, unsigned int frames);

 private:

  std::unique_ptr<RtAudio> rt_;
  std::string api_;  // API of rt_
  std::string in_name_;  // WASAPI: the capture endpoint paired with the output
  uint32_t sample_rate_ = 48000;
  uint32_t buffer_frames_ = 128;
  uint32_t in_channels_ = 0;
  bool open_ = false;

  std::atomic<unsigned> track_readers_{0};
  std::mutex track_mutex_;              // guards owned_ (never touched by the callback)
  std::unique_ptr<Track> owned_;        // keeps the current track alive
  std::atomic<Track*> track_{nullptr};  // what the callback reads

  std::atomic<bool> second_{false};
  std::atomic<bool> playing_{false};
  std::atomic<int64_t> pos_{0};
  std::atomic<float> gain_{0.8f};
  std::atomic<float> level_[2] = {{0.f}, {0.f}};

  // Live ring buffer: single producer (Rust reader thread or live device callback),
  // single consumer (the main audio callback). Positions count frames and only grow.
  static constexpr int64_t kLiveCap = 1 << 18;  // frames, ~5.4 s at 48 kHz
  std::vector<float> live_buf_ = std::vector<float>(static_cast<size_t>(kLiveCap) * 2, 0.f);
  std::atomic<int64_t> live_w_{0};
  std::atomic<int64_t> live_r_{0};
  std::atomic<bool> live_on_{false};
  std::atomic<bool> live_reset_{false};
  std::atomic<int64_t> live_start_{0};   // consumer drops what is buffered (set when live turns on)
  std::atomic<float> live_level_{0.f};
  std::atomic<uint32_t> live_underruns_{0};
  bool live_primed_ = false;              // callback-only
  // Resampler state (producer only)
  float rs_prev_[2] = {0.f, 0.f};
  double rs_phase_ = 0.0;
  uint32_t rs_rate_ = 0;
  // Second device for capture
  std::unique_ptr<RtAudio> rt_live_;
  uint32_t live_dev_channels_ = 0;
  uint32_t live_dev_rate_ = 0;

  // Latency test: 0 idle, 1 armed, 2 listening, 3 done, 4 failed
  std::atomic<int> lat_state_{0};
  std::atomic<double> lat_ms_{0.0};
  int64_t clock_ = 0;       // callback-only
  int64_t lat_emit_ = 0;    // callback-only
  float lat_threshold_ = 0; // callback-only
  float noise_peak_ = 0;    // callback-only
};

std::unique_ptr<Engine> new_engine();

}  // namespace kara
