"""Offline YAMNet scoring. Receives only fixed-length PCM blocks over stdin."""
import sys
import numpy as np
import onnxruntime as ort

N = 20
SAMPLES = 30720

def decide(a, b):
    # Use the same time windows on both tracks. No decision from one loud chorus.
    diff = np.log((a + .002) / (b + .002))
    informative = np.maximum(a, b) >= .006
    vote = diff[informative]
    if vote.size < 7:
        return "unknown"
    support = np.mean(np.sign(vote))
    margin = np.median(vote)
    if support >= .4 and margin >= .38 and a.mean() > 1.25 * b.mean():
        return "first"
    if support <= -.4 and margin <= -.38 and b.mean() > 1.25 * a.mean():
        return "second"
    return "unknown"

def score(model, x):
    # Three overlapping YAMNet frames wholly inside each 1.92 s window.
    y = model.run(["output_0"], {"waveform": x})[0]
    voice = y[:, [24, 25, 29, 31]].max(axis=1)
    return np.mean([voice[j::4][:N] for j in range(3)],axis=0)

def load(path):
    options = ort.SessionOptions()
    options.intra_op_num_threads = 2
    options.inter_op_num_threads = 1
    options.add_session_config_entry("session.intra_op.allow_spinning","0")
    return ort.InferenceSession(path,options,providers=["CPUExecutionProvider"])

if __name__ == "__main__":
    model = load(sys.argv[1])
    size = 2 * N * SAMPLES * 4
    while True:
        chunk = sys.stdin.buffer.read(size)
        if len(chunk) != size:
            break
        a, b = np.frombuffer(chunk, "<f4").reshape(2,-1)
        print(decide(score(model,a),score(model,b)),flush=True)
