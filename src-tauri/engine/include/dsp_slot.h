// DSP slot interface agreed with the DSP research thread (2026-12-02).
// Algorithms implement these; the engine owns threading, routing and latency compensation.
// Not wired into the M1 engine yet.
#pragma once

#include <cstdint>

namespace kara {

struct DspSlot {
  virtual ~DspSlot() = default;
  virtual void prepare(double sampleRate, int maxFrames, int numChannels) = 0;
  // Realtime thread: no allocation, no locks, no I/O.
  virtual void process(const float* const* in, float* const* out, int frames) = 0;
  virtual void reset() = 0;
  // Pitch-correction lookahead, lookahead limiters etc. report their delay here.
  virtual int getLatencySamples() const { return 0; }
  // Parameters arrive from the UI through a lock-free queue.
  virtual void setParam(uint32_t id, float value) = 0;
};

struct PitchFrame {
  double t;
  float f0Hz;
  float confidence;
  float rmsDb;
};

struct AnalysisSlot {
  virtual ~AnalysisSlot() = default;
  virtual void analyze(const float* mono, int frames, double t) = 0;
};

}  // namespace kara
