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

#if defined(_WIN32)
#include <objbase.h>
#endif
#if defined(__WINDOWS_ASIO__)
// From the ASIO SDK (asio.cpp, compiled in build.rs). ASIOError is a long.
long ASIOControlPanel(void);
#endif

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

int rt_live_callback(void* /*out*/, void* in, unsigned int frames, double /*time*/,
                     RtAudioStreamStatus /*status*/, void* user) {
  return static_cast<Engine*>(user)->process_live_input(static_cast<const float*>(in), frames);
}

double midi_hz(int note) { return 440.0 * std::pow(2.0, (note - 69) / 12.0); }
}  // namespace

namespace {
// Worker threads (phone server, ticker) may reach the engine before COM is set up on them.
// The main thread already has an apartment (Tauri), where this call is a harmless no-op.
void ensure_com() {
#if defined(_WIN32)
  static thread_local bool done = false;
  if (!done) {
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    done = true;
  }
#endif
}

RtAudio::Api api_from_name(const std::string& name) {
  if (name.empty()) return RtAudio::UNSPECIFIED;
  return RtAudio::getCompiledApiByName(name);
}

// Lower-latency APIs first: on Windows ASIO (the Yamaha driver) before WASAPI.
std::vector<RtAudio::Api> ordered_apis() {
  std::vector<RtAudio::Api> compiled;
  RtAudio::getCompiledApi(compiled);
  const RtAudio::Api pref[] = {RtAudio::WINDOWS_ASIO, RtAudio::WINDOWS_WASAPI, RtAudio::MACOSX_CORE,
                               RtAudio::LINUX_ALSA, RtAudio::LINUX_PULSE, RtAudio::UNIX_JACK};
  std::vector<RtAudio::Api> out;
  for (RtAudio::Api a : pref)
    if (std::find(compiled.begin(), compiled.end(), a) != compiled.end()) out.push_back(a);
  return out;
}

// The API for external sources and the fallback for the main stream.
std::string system_api_name() {
  for (RtAudio::Api a : ordered_apis())
    if (a != RtAudio::WINDOWS_ASIO && a != RtAudio::UNIX_JACK) return RtAudio::getApiName(a);
  return "";
}

std::unique_ptr<RtAudio> make_rt(const std::string& api) {
  auto rt = std::make_unique<RtAudio>(api_from_name(api));
  rt->showWarnings(false);
  return rt;
}

// "Speakers (Yamaha Steinberg USB Audio)" -> "Yamaha Steinberg USB Audio"
std::string hardware_part(const std::string& name) {
  const size_t a = name.find('(');
  const size_t b = name.rfind(')');
  if (a == std::string::npos || b == std::string::npos || b <= a + 1) return name;
  return name.substr(a + 1, b - a - 1);
}

void fill_devices(RtAudio& rt, rust::Vec<DeviceInfo>& out) {
  for (unsigned int id : rt.getDeviceIds()) {
    RtAudio::DeviceInfo d = rt.getDeviceInfo(id);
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
}
}  // namespace

Engine::Engine() {
  ensure_com();
  api_ = system_api_name();
  rt_ = make_rt(api_);
}

Engine::~Engine() {
  close_live_device();
  close();
}

rust::Vec<rust::String> Engine::apis() {
  rust::Vec<rust::String> out;
  for (RtAudio::Api a : ordered_apis()) out.push_back(rust::String(RtAudio::getApiName(a)));
  return out;
}

rust::String Engine::system_api() { return rust::String(system_api_name()); }

rust::Vec<DeviceInfo> Engine::list_devices(rust::Str api) {
  ensure_com();
  rust::Vec<DeviceInfo> out;
  std::string name(api.data(), api.size());
  if (name.empty() || name == api_) {
    // ASIO allows one driver per process: while it is open, only rt_ may talk to it
    // (it then answers from its cached list).
    fill_devices(*rt_, out);
  } else {
    if (name == "asio" && open_ && api_ == "asio") return out;
    auto rt = make_rt(name);
    fill_devices(*rt, out);
  }
  return out;
}

rust::String Engine::open(rust::Str api, uint32_t device_id, uint32_t sample_rate, uint32_t buffer_frames, bool output_only) {
  ensure_com();
  close();
  std::string want(api.data(), api.size());
  if (want.empty()) want = api_;
  if (want != api_ || !rt_) {
    rt_.reset();  // release an ASIO driver before another instance probes
    rt_ = make_rt(want);
    api_ = want;
  }
  in_name_.clear();
  RtAudio::DeviceInfo d = rt_->getDeviceInfo(device_id);
  if (d.name.empty()) return rust::String("找不到這個音訊裝置，請按 ↻ 重新整理");
  if (d.outputChannels < 2) return rust::String("這個裝置沒有立體聲輸出");

  RtAudio::StreamParameters out_p;
  out_p.deviceId = device_id;
  out_p.nChannels = 2;
  out_p.firstChannel = 0;

  // ASIO and Core Audio show one device with inputs and outputs. WASAPI lists the
  // capture endpoint ("Line (URX22C)") separately from the render one ("Speakers (URX22C)"),
  // so pick the capture endpoint of the same hardware for the mics.
  RtAudio::StreamParameters in_p;
  in_p.deviceId = device_id;
  in_p.firstChannel = 0;
  uint32_t in_avail = output_only ? 0 : d.inputChannels;
  if (!output_only && in_avail == 0 && api_ == "wasapi") {
    const std::string hw = hardware_part(d.name);
    for (unsigned int id : rt_->getDeviceIds()) {
      RtAudio::DeviceInfo c = rt_->getDeviceInfo(id);
      if (c.inputChannels > 0 && c.outputChannels == 0 && hardware_part(c.name) == hw) {
        in_p.deviceId = id;
        in_avail = c.inputChannels;
        in_name_ = c.name;
        break;
      }
    }
  }
  in_channels_ = std::min<uint32_t>(2, in_avail);
  in_p.nChannels = in_channels_;

  RtAudio::StreamOptions opts;
  // ASIO ignores MINIMIZE_LATENCY (the driver's own buffer setting wins); Core Audio and
  // ALSA use it to keep the fewest periods.
  opts.flags = RTAUDIO_MINIMIZE_LATENCY | RTAUDIO_SCHEDULE_REALTIME;
  opts.streamName = "Kara";

  unsigned int frames = buffer_frames;
  RtAudioErrorType err = rt_->openStream(&out_p, in_channels_ ? &in_p : nullptr, RTAUDIO_FLOAT32,
                                         sample_rate, &frames, &rt_callback, this, &opts);
  if (err != RTAUDIO_NO_ERROR && in_channels_) {
    // Some setups refuse duplex (e.g. a WASAPI capture endpoint in use elsewhere): play anyway.
    std::string first = rt_->getErrorText();
    in_channels_ = 0;
    in_name_.clear();
    frames = buffer_frames;
    err = rt_->openStream(&out_p, nullptr, RTAUDIO_FLOAT32, sample_rate, &frames, &rt_callback, this, &opts);
    if (err != RTAUDIO_NO_ERROR) return rust::String("開啟失敗：" + first);
  }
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

rust::String Engine::control_panel() {
#if defined(__WINDOWS_ASIO__)
  if (api_ != "asio" || !open_) return rust::String("先用 ASIO 開啟裝置，才能打開驅動程式設定");
  if (ASIOControlPanel() != 0) return rust::String("這個 ASIO 驅動沒有設定視窗");
  return rust::String();
#else
  return rust::String("只有 Windows 的 ASIO 驅動有設定視窗");
#endif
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
  std::lock_guard<std::mutex> lock(track_mutex_);
  // Unpublish before checking readers. Sequential consistency pairs with the
  // callback's increment-before-load: only the control thread ever waits.
  track_.store(nullptr);
  while (track_readers_.load() != 0) std::this_thread::yield();
  pos_.store(0);
  owned_ = std::move(next);
  track_.store(owned_.get());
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

// Both tracks share one playhead. Decoding and resampling never run in the callback.
rust::String Engine::load_dual(rust::Vec<float> first, rust::Vec<float> second, bool second_on) {
  if (first.size() < 2 || second.size() < 2 || first.size() % 2 || second.size() % 2)
    return rust::String("雙音軌資料不完整");
  auto t = std::make_unique<Track>();
  size_t len;
  if (sample_rate_ == 48000) {
    // Adopt Rust buffers directly, even when one stream has a shorter tail.
    len = std::max(first.size(), second.size());
    t->primary48 = std::move(first);
    t->alternate48 = std::move(second);
  } else {
    t->data = resample_stereo(std::vector<float>(first.begin(), first.end()), 48000, sample_rate_);
    t->alternate = resample_stereo(std::vector<float>(second.begin(), second.end()), 48000, sample_rate_);
    len = std::max(t->data.size(), t->alternate.size());
    t->data.resize(len);
    t->alternate.resize(len);
  }
  t->frames = static_cast<int64_t>(len / 2);
  t->blend = second_on ? 1.f : 0.f;
  select_second(second_on);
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
  if (live_on_.load()) {
    playing_.store(true);
    return;
  }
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
  const bool live = live_on_.load();
  s.position = live ? 0.0 : static_cast<double>(pos_.load()) / sample_rate_;
  s.duration = (t && !live) ? static_cast<double>(t->frames) / sample_rate_ : 0.0;
  s.live = live;
  s.live_fill_ms = 1000.0 * static_cast<double>(live_w_.load() - live_r_.load()) / sample_rate_;
  s.live_level = live_level_.load();
  s.live_underruns = live_underruns_.load();
  s.live_device = rt_live_ && rt_live_->isStreamOpen();
  s.sample_rate = sample_rate_;
  s.buffer_frames = buffer_frames_;
  s.stream_latency = open_ ? static_cast<uint32_t>(std::max<long>(0, rt_->getStreamLatency())) : 0;
  s.in_channels = in_channels_;
  s.level1 = level_[0].load();
  s.level2 = level_[1].load();
  s.latency_state = lat_state_.load();
  s.latency_ms = lat_ms_.load();
  s.xruns = xruns.load();
  s.api = rust::String(api_);
  s.input_name = rust::String(in_name_);
  return s;
}

int Engine::process(float* out, const float* in, unsigned int frames) {
  std::fill(out, out + frames * 2, 0.f);

  // Live source replaces the backing track while it is on.
  if (live_on_.load(std::memory_order_acquire)) {
    mix_live(out, frames, playing_.load(std::memory_order_relaxed) ? gain_.load(std::memory_order_relaxed) : 0.f);
  }
  // Backing track
  track_readers_.fetch_add(1);
  Track* t = track_.load();
  if (t && playing_.load(std::memory_order_relaxed) && !live_on_.load(std::memory_order_relaxed)) {
    int64_t pos = pos_.load(std::memory_order_relaxed);
    const float g = gain_.load(std::memory_order_relaxed);
    const int64_t n = std::min<int64_t>(frames, t->frames - pos);
    const bool native = !t->primary48.empty();
    const bool dual = native || !t->alternate.empty();
    const float* first = native ? t->primary48.data() : t->data.data();
    const float* second = native ? t->alternate48.data() : t->alternate.data();
    const auto n1 = native ? t->primary48.size() : t->data.size();
    const auto n2 = native ? t->alternate48.size() : t->alternate.size();
    const float target = second_.load(std::memory_order_relaxed) ? 1.f : 0.f;
    const float step = 1.f / (0.012f * sample_rate_);
    for (int64_t i = 0; i < n; ++i) {
      if (dual) t->blend += std::clamp(target - t->blend, -step, step);
      for (int ch = 0; ch < 2; ++ch) {
        const auto j = (pos + i) * 2 + ch;
        const float a = j < n1 ? first[j] : 0.f;
        const float b = j < n2 ? second[j] : 0.f;
        out[i * 2 + ch] = (dual ? a + (b - a) * t->blend : a) * g;
      }
    }
    pos += std::max<int64_t>(n, 0);
    pos_.store(pos, std::memory_order_relaxed);
    if (pos >= t->frames) playing_.store(false, std::memory_order_relaxed);
  }

  track_readers_.fetch_sub(1);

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

// ---------- live source ----------

namespace {
// ~100 ms of buffering absorbs network jitter and the clock difference between the
// sender and the audio interface without being noticeable for a song with no lyrics sync.
int64_t live_target(uint32_t rate) { return rate / 10; }
}  // namespace

void Engine::set_live(bool on) {
  if (on && !live_on_.load()) {
    // Everything before this point is stale; the producer does not write while off.
    live_start_.store(live_w_.load());
    live_reset_.store(true);
    rs_phase_ = 0.0;
    rs_prev_[0] = rs_prev_[1] = 0.f;
    rs_rate_ = 0;
  }
  live_on_.store(on);
  if (!on) live_level_.store(0.f);
}

void Engine::push_live(rust::Slice<const float> data, uint32_t channels, uint32_t rate) {
  if (channels == 0 || rate == 0) return;
  push_frames(data.data(), data.size() / channels, channels, rate);
}

void Engine::push_frames(const float* data, size_t frames, uint32_t channels, uint32_t rate) {
  if (!live_on_.load(std::memory_order_relaxed) || frames == 0) return;
  if (rate != rs_rate_) {
    rs_rate_ = rate;
    rs_phase_ = 0.0;
  }
  const int64_t r = live_r_.load(std::memory_order_acquire);
  int64_t w = live_w_.load(std::memory_order_relaxed);
  // Drift correction: nudge the resampling ratio (at most ±0.5 %, inaudible) so that
  // the buffer settles around the target instead of slowly over- or under-running.
  const double target = static_cast<double>(live_target(sample_rate_));
  const double err = std::clamp((static_cast<double>(w - r) - target) / target, -1.0, 1.0);
  const double step = static_cast<double>(rate) / sample_rate_ * (1.0 + 0.005 * err);
  float peak = 0.f;
  for (size_t i = 0; i < frames; ++i) {
    const float l = data[i * channels];
    const float rr = channels > 1 ? data[i * channels + 1] : l;
    peak = std::max(peak, std::max(std::fabs(l), std::fabs(rr)));
    while (rs_phase_ < 1.0) {
      if (w - r >= kLiveCap) break;  // full (nobody is reading): drop
      const float f = static_cast<float>(rs_phase_);
      const size_t idx = static_cast<size_t>(w % kLiveCap) * 2;
      live_buf_[idx] = rs_prev_[0] + (l - rs_prev_[0]) * f;
      live_buf_[idx + 1] = rs_prev_[1] + (rr - rs_prev_[1]) * f;
      ++w;
      rs_phase_ += step;
    }
    rs_phase_ = std::max(0.0, rs_phase_ - 1.0);
    rs_prev_[0] = l;
    rs_prev_[1] = rr;
  }
  live_w_.store(w, std::memory_order_release);
  const float prev = live_level_.load(std::memory_order_relaxed);
  live_level_.store(std::max(peak, prev * 0.9f), std::memory_order_relaxed);
}

void Engine::mix_live(float* out, unsigned int frames, float gain) {
  const int64_t target = live_target(sample_rate_);
  const int64_t w = live_w_.load(std::memory_order_acquire);
  int64_t r = live_r_.load(std::memory_order_relaxed);
  if (live_reset_.exchange(false, std::memory_order_acq_rel)) {
    r = std::max(r, live_start_.load(std::memory_order_acquire));
    live_primed_ = false;
  }
  // Too much buffered (the device was closed for a while, or a burst arrived): catch up.
  if (w - r > target * 3) r = w - target;
  int64_t avail = w - r;
  if (!live_primed_) {
    if (avail < target / 2) {
      live_r_.store(r, std::memory_order_release);
      return;
    }
    live_primed_ = true;
  }
  const int64_t n = std::min<int64_t>(frames, avail);
  for (int64_t i = 0; i < n; ++i) {
    const size_t idx = static_cast<size_t>((r + i) % kLiveCap) * 2;
    out[i * 2] += live_buf_[idx] * gain;
    out[i * 2 + 1] += live_buf_[idx + 1] * gain;
  }
  r += n;
  if (n < static_cast<int64_t>(frames)) {
    // Ran dry: wait until enough has arrived again instead of crackling.
    live_primed_ = false;
    live_underruns_.fetch_add(1, std::memory_order_relaxed);
  }
  live_r_.store(r, std::memory_order_release);
}

int Engine::process_live_input(const float* in, unsigned int frames) {
  if (in) push_frames(in, frames, live_dev_channels_, live_dev_rate_);
  return 0;
}

rust::String Engine::open_live_device(uint32_t device_id, uint32_t first_channel) {
  close_live_device();
  // On Windows this is WASAPI even when the main stream uses ASIO later: opening an
  // input on an output-only device gives WASAPI loopback (what Windows plays there).
  ensure_com();
  rt_live_ = make_rt(system_api_name());
  RtAudio::DeviceInfo d = rt_live_->getDeviceInfo(device_id);
  if (d.name.empty()) return rust::String("找不到這個外部音源裝置");
#if defined(__WINDOWS_WASAPI__)
  const bool loopback = d.inputChannels == 0 && d.outputChannels >= 2;
  // With ASIO, Kara's own sound bypasses the Windows mixer, so only WASAPI can loop back on itself.
  if (loopback && open_ && api_ == "wasapi" && rt_->getDeviceInfo(device_id).name == d.name)
    return rust::String("這是 Kara 自己出聲的裝置，錄它會錄到自己的聲音。請選另一個裝置（例如 VB-Cable）。");
  const uint32_t avail = loopback ? d.outputChannels : d.inputChannels;
#else
  const uint32_t avail = d.inputChannels;
#endif
  if (avail == 0) return rust::String("這個裝置沒有輸入");
  if (first_channel >= avail) first_channel = 0;
  RtAudio::StreamParameters in_p;
  in_p.deviceId = device_id;
  in_p.nChannels = std::min<uint32_t>(2, avail - first_channel);
  in_p.firstChannel = first_channel;
  RtAudio::StreamOptions opts;
  opts.streamName = "Kara 外部音源";
  unsigned int frames = 512;
  // Prefer the engine rate (no resampling); fall back to the device's own rate.
  uint32_t rate = sample_rate_;
  RtAudioErrorType err = rt_live_->openStream(nullptr, &in_p, RTAUDIO_FLOAT32, rate, &frames, &rt_live_callback, this, &opts);
  if (err != RTAUDIO_NO_ERROR && d.preferredSampleRate && d.preferredSampleRate != rate) {
    rate = d.preferredSampleRate;
    frames = 512;
    err = rt_live_->openStream(nullptr, &in_p, RTAUDIO_FLOAT32, rate, &frames, &rt_live_callback, this, &opts);
  }
  if (err != RTAUDIO_NO_ERROR) {
    std::string msg = "外部音源開啟失敗：" + rt_live_->getErrorText();
    rt_live_.reset();
    return rust::String(msg);
  }
  live_dev_channels_ = in_p.nChannels;
  live_dev_rate_ = rate;
  if (rt_live_->startStream() != RTAUDIO_NO_ERROR) {
    std::string msg = "外部音源啟動失敗：" + rt_live_->getErrorText();
    rt_live_->closeStream();
    rt_live_.reset();
    return rust::String(msg);
  }
  return rust::String();
}

void Engine::close_live_device() {
  if (!rt_live_) return;
  ensure_com();
  if (rt_live_->isStreamOpen()) {
    if (rt_live_->isStreamRunning()) rt_live_->stopStream();
    rt_live_->closeStream();
  }
  rt_live_.reset();
}

rust::Vec<float> Engine::render_offline(uint32_t frames) {
  std::vector<float> buf(static_cast<size_t>(frames) * 2);
  process(buf.data(), nullptr, frames);
  rust::Vec<float> out;
  out.reserve(buf.size());
  for (float v : buf) out.push_back(v);
  return out;
}

std::unique_ptr<Engine> new_engine() { return std::make_unique<Engine>(); }

}  // namespace kara
