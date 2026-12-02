#include "engine.h"

#include <algorithm>
#include <chrono>
#include <cmath>
#include <string>
#include <thread>

#include "RtAudio.h"
#include "kara/src/engine.rs.h"

#define DR_WAV_IMPLEMENTATION
#include "dr_wav.h"

namespace kara {

namespace {
constexpr double kPi = 3.14159265358979323846;

int rt_callback(void* out, void* in, unsigned int frames, double /*time*/,
                RtAudioStreamStatus status, void* user) {
  auto* e = static_cast<Engine*>(user);
  if (status) e->xruns.fetch_add(1, std::memory_order_relaxed);
  return e->process(static_cast<float*>(out), static_cast<const float*>(in), frames);
}

// Linear resample of interleaved stereo.
std::vector<float> resample_stereo(const std::vector<float>& src, uint32_t from, uint32_t to) {
  if (from == to || src.empty()) return src;
  const int64_t in_frames = static_cast<int64_t>(src.size() / 2);
  const int64_t out_frames = static_cast<int64_t>(std::llround(static_cast<double>(in_frames) * to / from));
  std::vector<float> dst(static_cast<size_t>(out_frames) * 2);
  const double step = static_cast<double>(from) / to;
  for (int64_t i = 0; i < out_frames; ++i) {
    const double x = i * step;
    const int64_t a = std::min<int64_t>(static_cast<int64_t>(x), in_frames - 1);
    const int64_t b = std::min<int64_t>(a + 1, in_frames - 1);
    const float f = static_cast<float>(x - a);
    for (int c = 0; c < 2; ++c)
      dst[i * 2 + c] = src[a * 2 + c] * (1.f - f) + src[b * 2 + c] * f;
  }
  return dst;
}

double midi_hz(int note) { return 440.0 * std::pow(2.0, (note - 69) / 12.0); }
}  // namespace

Engine::Engine() {
  rt_ = std::make_unique<RtAudio>();
  rt_->showWarnings(false);
}

Engine::~Engine() { close(); }

rust::Vec<DeviceInfo> Engine::list_devices() {
  rust::Vec<DeviceInfo> out;
  for (unsigned int id : rt_->getDeviceIds()) {
    RtAudio::DeviceInfo d = rt_->getDeviceInfo(id);
    if (d.name.empty()) continue;
    DeviceInfo info;
    info.id = d.ID;
    info.name = rust::String(d.name);
    info.inputs = d.inputChannels;
    info.outputs = d.outputChannels;
    info.default_in = d.isDefaultInput;
    info.default_out = d.isDefaultOutput;
    info.preferred_rate = d.preferredSampleRate;
    out.push_back(std::move(info));
  }
  return out;
}

rust::String Engine::open(uint32_t device_id, uint32_t sample_rate, uint32_t buffer_frames) {
  close();
  RtAudio::DeviceInfo d = rt_->getDeviceInfo(device_id);
  if (d.outputChannels < 2) return rust::String("這個裝置沒有立體聲輸出");

  RtAudio::StreamParameters out_p;
  out_p.deviceId = device_id;
  out_p.nChannels = 2;
  out_p.firstChannel = 0;

  RtAudio::StreamParameters in_p;
  in_channels_ = std::min<uint32_t>(2, d.inputChannels);
  in_p.deviceId = device_id;
  in_p.nChannels = in_channels_;
  in_p.firstChannel = 0;

  RtAudio::StreamOptions opts;
  opts.flags = RTAUDIO_MINIMIZE_LATENCY | RTAUDIO_SCHEDULE_REALTIME;
  opts.streamName = "Kara";

  unsigned int frames = buffer_frames;
  RtAudioErrorType err = rt_->openStream(&out_p, in_channels_ ? &in_p : nullptr, RTAUDIO_FLOAT32,
                                         sample_rate, &frames, &rt_callback, this, &opts);
  if (err != RTAUDIO_NO_ERROR) return rust::String("開啟失敗：" + rt_->getErrorText());

  sample_rate_ = sample_rate;
  buffer_frames_ = frames;
  if (rt_->startStream() != RTAUDIO_NO_ERROR) {
    std::string msg = "啟動失敗：" + rt_->getErrorText();
    rt_->closeStream();
    return rust::String(msg);
  }
  open_ = true;
  return rust::String();
}

void Engine::close() {
  if (rt_ && rt_->isStreamOpen()) {
    if (rt_->isStreamRunning()) rt_->stopStream();
    rt_->closeStream();
  }
  open_ = false;
}

void Engine::swap_track(std::unique_ptr<Track> next) {
  playing_.store(false);
  Track* old = track_.exchange(next.get(), std::memory_order_acq_rel);
  pos_.store(0);
  // Give the callback time to finish any block that still reads the old track.
  if (old && open_) std::this_thread::sleep_for(std::chrono::milliseconds(30));
  std::lock_guard<std::mutex> lock(track_mutex_);
  owned_ = std::move(next);
}

rust::String Engine::load_wav(rust::Str path) {
  unsigned int channels = 0, rate = 0;
  drwav_uint64 frames = 0;
  std::string p(path.data(), path.size());
  float* pcm = drwav_open_file_and_read_pcm_frames_f32(p.c_str(), &channels, &rate, &frames, nullptr);
  if (!pcm) return rust::String("讀不到這個 WAV 檔：" + p);

  std::vector<float> stereo(static_cast<size_t>(frames) * 2);
  for (drwav_uint64 i = 0; i < frames; ++i) {
    const float l = pcm[i * channels];
    const float r = channels > 1 ? pcm[i * channels + 1] : l;
    stereo[i * 2] = l;
    stereo[i * 2 + 1] = r;
  }
  drwav_free(pcm, nullptr);

  auto t = std::make_unique<Track>();
  t->data = resample_stereo(stereo, rate, sample_rate_);
  t->frames = static_cast<int64_t>(t->data.size() / 2);
  swap_track(std::move(t));
  return rust::String();
}

rust::String Engine::load_pcm(rust::Slice<const float> data, uint32_t channels, uint32_t rate) {
  if (channels == 0 || rate == 0 || data.size() < channels) return rust::String("音訊資料是空的");
  const size_t frames = data.size() / channels;
  std::vector<float> stereo(frames * 2);
  for (size_t i = 0; i < frames; ++i) {
    const float l = data[i * channels];
    const float r = channels > 1 ? data[i * channels + 1] : l;
    stereo[i * 2] = l;
    stereo[i * 2 + 1] = r;
  }
  auto t = std::make_unique<Track>();
  t->data = resample_stereo(stereo, rate, sample_rate_);
  t->frames = static_cast<int64_t>(t->data.size() / 2);
  swap_track(std::move(t));
  return rust::String();
}

// Synthesised demo backing tracks, so the skeleton runs without any music files.
// variant 0: 80 BPM, 38 s, C - Am - F - G   variant 1: 96 BPM, 34 s, F - G - Em - Am
void Engine::load_demo(uint32_t variant) {
  const uint32_t sr = sample_rate_;
  const double bpm = variant == 0 ? 80.0 : 96.0;
  const double seconds = variant == 0 ? 38.0 : 34.0;
  const int chords0[4][3] = {{60, 64, 67}, {57, 60, 64}, {53, 57, 60}, {55, 59, 62}};
  const int chords1[4][3] = {{53, 57, 60}, {55, 59, 62}, {52, 55, 59}, {57, 60, 64}};
  const auto& chords = variant == 0 ? chords0 : chords1;

  const int64_t total = static_cast<int64_t>(seconds * sr);
  const double beat = 60.0 / bpm;
  const double bar = beat * 4;
  auto t = std::make_unique<Track>();
  t->data.assign(static_cast<size_t>(total) * 2, 0.f);
  t->frames = total;

  uint32_t noise = 12345;
  for (int64_t i = 0; i < total; ++i) {
    const double time = static_cast<double>(i) / sr;
    const int chord_idx = static_cast<int>(time / bar) % 4;
    const double in_bar = std::fmod(time, bar);
    const double env = std::min(1.0, in_bar / 0.08) * (0.6 + 0.4 * std::exp(-in_bar * 1.5));
    double pad = 0;
    for (int n = 0; n < 3; ++n) {
      const double f = midi_hz(chords[chord_idx][n]);
      pad += std::sin(2 * kPi * f * time) + 0.3 * std::sin(2 * kPi * f * 2.003 * time);
    }
    pad *= env / 6.0;
    const double bass = 0.35 * std::sin(2 * kPi * midi_hz(chords[chord_idx][0] - 24) * time) * env;
    const double in_beat = std::fmod(time, beat);
    noise = noise * 1664525u + 1013904223u;
    const double click = in_beat < 0.015 ? ((noise >> 9) / 8388608.0 - 1.0) * 0.25 * (1 - in_beat / 0.015) : 0;
    const double fade = std::min(1.0, (seconds - time) / 2.0);
    const double s = (pad + bass + click) * 0.55 * std::max(0.0, fade);
    t->data[i * 2] = static_cast<float>(s * 0.95 + click * 0.05);
    t->data[i * 2 + 1] = static_cast<float>(s);
  }
  swap_track(std::move(t));
}

void Engine::play() {
  Track* t = track_.load();
  if (!t) return;
  if (pos_.load() >= t->frames) pos_.store(0);
  playing_.store(true);
}

void Engine::pause() { playing_.store(false); }

void Engine::seek(double seconds) {
  Track* t = track_.load();
  if (!t) return;
  int64_t f = static_cast<int64_t>(std::max(0.0, seconds) * sample_rate_);
  pos_.store(std::min(f, t->frames));
}

void Engine::set_music_gain(float gain) { gain_.store(std::clamp(gain, 0.f, 1.f)); }

void Engine::start_latency_test() {
  lat_ms_.store(0.0);
  lat_state_.store(open_ ? 1 : 4);
}

EngineStatus Engine::status() const {
  EngineStatus s;
  Track* t = track_.load();
  s.open = open_;
  s.playing = playing_.load();
  s.position = static_cast<double>(pos_.load()) / sample_rate_;
  s.duration = t ? static_cast<double>(t->frames) / sample_rate_ : 0.0;
  s.sample_rate = sample_rate_;
  s.buffer_frames = buffer_frames_;
  s.stream_latency = open_ ? static_cast<uint32_t>(std::max<long>(0, rt_->getStreamLatency())) : 0;
  s.in_channels = in_channels_;
  s.level1 = level_[0].load();
  s.level2 = level_[1].load();
  s.latency_state = lat_state_.load();
  s.latency_ms = lat_ms_.load();
  s.xruns = xruns.load();
  return s;
}

int Engine::process(float* out, const float* in, unsigned int frames) {
  std::fill(out, out + frames * 2, 0.f);

  // Backing track
  Track* t = track_.load(std::memory_order_acquire);
  if (t && playing_.load(std::memory_order_relaxed)) {
    int64_t pos = pos_.load(std::memory_order_relaxed);
    const float g = gain_.load(std::memory_order_relaxed);
    const int64_t n = std::min<int64_t>(frames, t->frames - pos);
    for (int64_t i = 0; i < n; ++i) {
      out[i * 2] = t->data[(pos + i) * 2] * g;
      out[i * 2 + 1] = t->data[(pos + i) * 2 + 1] * g;
    }
    pos += std::max<int64_t>(n, 0);
    pos_.store(pos, std::memory_order_relaxed);
    if (pos >= t->frames) playing_.store(false, std::memory_order_relaxed);
  }

  // Mic levels (peak with decay)
  float block_peak = 0.f;
  for (uint32_t c = 0; c < in_channels_ && in; ++c) {
    float peak = 0.f;
    for (unsigned int i = 0; i < frames; ++i) peak = std::max(peak, std::fabs(in[i * in_channels_ + c]));
    block_peak = std::max(block_peak, peak);
    const float prev = level_[c].load(std::memory_order_relaxed);
    level_[c].store(std::max(peak, prev * 0.92f), std::memory_order_relaxed);
  }

  // Round-trip latency: emit a short 1 kHz burst, find it again on the mic input.
  const int state = lat_state_.load(std::memory_order_relaxed);
  if (state == 0) {
    noise_peak_ = std::max(block_peak, noise_peak_ * 0.995f);
  } else if (state == 1) {
    const unsigned int burst = std::min<unsigned int>(frames, sample_rate_ / 200);  // 5 ms
    for (unsigned int i = 0; i < burst; ++i) {
      const float w = 0.5f - 0.5f * std::cos(2.f * static_cast<float>(kPi) * i / burst);
      const float s = 0.7f * w * std::sin(2.f * static_cast<float>(kPi) * 1000.f * i / sample_rate_);
      out[i * 2] += s;
      out[i * 2 + 1] += s;
    }
    lat_emit_ = clock_;
    lat_threshold_ = std::max(0.08f, noise_peak_ * 4.f);
    lat_state_.store(2, std::memory_order_relaxed);
  } else if (state == 2 && in) {
    for (unsigned int i = 0; i < frames; ++i) {
      bool hit = false;
      for (uint32_t c = 0; c < in_channels_; ++c)
        if (std::fabs(in[i * in_channels_ + c]) > lat_threshold_) hit = true;
      if (hit) {
        lat_ms_.store(1000.0 * static_cast<double>(clock_ + i - lat_emit_) / sample_rate_);
        lat_state_.store(3, std::memory_order_relaxed);
        break;
      }
    }
    if (lat_state_.load(std::memory_order_relaxed) == 2 && clock_ - lat_emit_ > sample_rate_)
      lat_state_.store(4, std::memory_order_relaxed);
  }

  clock_ += frames;
  return 0;
}

std::unique_ptr<Engine> new_engine() { return std::make_unique<Engine>(); }

}  // namespace kara
