interface Sample {
  open: boolean;
  playing: boolean;
  position: number;
  duration: number;
  track?: string | number | null;
  loading?: boolean;
  disabled?: boolean;
}

type Reason = "closed" | "stalled";

export class AudioHealth {
  private last?: Sample;
  private suspect?: Reason;
  private since = 0;
  private retryAt = 0;
  private attempts = 0;
  private healthySince?: number;

  reset() {
    this.last = this.suspect = this.healthySince = undefined;
    this.since = this.retryAt = this.attempts = 0;
  }

  // now is a monotonic timestamp in milliseconds. Never rely on reported
  // ASIO latency or xrun counts: both can be zero on a working device.
  check(s: Sample, now: number): {reason: Reason; attempt: number} | null {
    const prev = this.last;
    this.last = {...s};
    if (s.disabled || s.loading) {
      this.last = this.suspect = this.healthySince = undefined;
      return null;
    }
    const active = s.playing && s.duration > 0 && s.position >= 0 &&
      s.position < s.duration - 0.25;
    const reason = !s.open ? "closed" : active ? "stalled" : undefined;
    const same = prev && prev.track === s.track && prev.duration === s.duration;
    const moved = same && prev.position !== s.position;
    if (s.open && (!active || (moved && s.position > prev.position))) {
      this.healthySince ??= now;
      if (now - this.healthySince >= 3000) this.attempts = this.retryAt = 0;
    } else if (!s.open || !same || moved || now - this.since >= 1500) {
      this.healthySince = undefined;
    }
    if (!reason || reason !== this.suspect || (s.open && (!same || moved))) {
      this.suspect = reason;
      this.since = now;
      return null;
    }
    if (now < this.retryAt || now - this.since < (reason === "closed" ? 1000 : 2500)) return null;
    this.retryAt = now + Math.min(30000, 3000 * 2 ** Math.min(this.attempts, 4));
    this.since = now;
    return {reason, attempt: ++this.attempts};
  }
}
