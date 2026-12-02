// Kara audio engine (C++17).
// One duplex stream on the URX22C: stereo backing track out, up to two mic channels in.
// The realtime callback never allocates or locks.
#pragma once

#include <atomic>
#include <cstdint>
#include <memory>
#include <mutex>
#include <vector>

#include "rust/cxx.h"

class RtAudio;

namespace kara {

struct DeviceInfo;
struct EngineStatus;

// Stereo interleaved float samples at the engine's sample rate.
struct Track {
  std::vector<float> data;
  int64_t frames = 0;
};

class Engine {
 public:
  Engine();
  ~Engine();

  rust::Vec<DeviceInfo> list_devices();
  // Returns an empty string on success, otherwise a readable error.
  rust::String open(uint32_t device_id, uint32_t sample_rate, uint32_t buffer_frames);
  void close();

  rust::String load_wav(rust::Str path);
  // Decoded audio from the Rust side (any format), interleaved, any channel count / rate.
  rust::String load_pcm(rust::Slice<const float> data, uint32_t channels, uint32_t rate);
  void load_demo(uint32_t variant);

  void play();
  void pause();
  void seek(double seconds);
  void set_music_gain(float gain);
  void start_latency_test();

  EngineStatus status() const;

  // Called from the audio callback only.
  int process(float* out, const float* in, unsigned int frames);
  std::atomic<uint32_t> xruns{0};

 private:
  void swap_track(std::unique_ptr<Track> next);

  std::unique_ptr<RtAudio> rt_;
  uint32_t sample_rate_ = 48000;
  uint32_t buffer_frames_ = 128;
  uint32_t in_channels_ = 0;
  bool open_ = false;

  std::mutex track_mutex_;              // guards owned_ (never touched by the callback)
  std::unique_ptr<Track> owned_;        // keeps the current track alive
  std::atomic<Track*> track_{nullptr};  // what the callback reads

  std::atomic<bool> playing_{false};
  std::atomic<int64_t> pos_{0};
  std::atomic<float> gain_{0.8f};
  std::atomic<float> level_[2] = {{0.f}, {0.f}};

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
