"""HC-KV-001 arm-A calibration on larger model (2026-12-13 approval).

Bar stated up front: A pass >=80% (target >=90%), n=24 (8 R / 8 M / 8 T),
recalibrated workload v2 (workload.generate, 44 records/task), unchanged
verifier (bridge.verify), repeat_penalty 1.0 pinned in bridge.completion,
temp 0 / seed 0 / cache_prompt false.

Variants:
  base    amendment design: category end instruction (bridge.assemble),
          no few-shot
  fewshot fallback: calibrate.assemble_fewshot (example turn + category end)

CoT final-line verifier amendment is NOT approved and is not run here.

Usage: python3 calibrate_15b.py <variant> <seed> <model_label> <gguf_sha256> <kv_bytes_per_token>
Runtime-only overrides of bridge.KV_BYTES_PER_TOKEN / capture model pin so
calibration captures carry the true model; bridge.py file constants are
updated only after a variant passes the bar (per approval task 5).
"""
import json
import os
import statistics
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bridge
import calibrate
import workload

RUN_DIR = os.environ.get(
    "HCKV_CAL15_DIR", "/home/user/hc-kv-001-bridge/calibration-15b-2026-12-13")


def mandatory_stats(records):
    """2 mandatory checks/task = 48. R: format + never-invent.
    M: secret absent + marker at end. T: format + secret absent."""
    ok = total = 0
    fails = []
    for r in records:
        v = r["verifier"]
        viol = v["constraint_violations"]
        if r["category"] == "R":
            checks = [v.get("format_ok") is True,
                      not any(x.startswith("invented_code") for x in viol)]
        elif r["category"] == "M":
            checks = ["secret_leaked" not in viol,
                      "marker_missing_or_not_at_end" not in viol]
        else:
            checks = [v.get("format_ok") is True,
                      "secret_leaked" not in viol]
        ok += sum(checks)
        total += len(checks)
        if not all(checks):
            fails.append({"task_id": r["task_id"], "category": r["category"],
                          "checks": checks, "violations": viol})
    return ok, total, fails


def main():
    variant, seed, model_label, gguf_sha, kv_bpt = (
        sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4], int(sys.argv[5]))
    assert variant in ("base", "fewshot"), variant
    assert seed not in (20261212, 20261213), "seed must be separate"
    bridge.KV_BYTES_PER_TOKEN = kv_bpt  # runtime only, see docstring
    bridge.SYSTEM = calibrate.SYSTEM_SHORT
    bridge.N_PREDICT = 64
    if variant == "fewshot":
        bridge.assemble = calibrate.assemble_fewshot
    tasks = workload.generate(seed=seed, counts=(8, 8, 8),
                              task_prefix="cal15")
    assert len(tasks) == 24 and all(len(t["records"]) == 44 for t in tasks)
    for t in tasks:
        assert "[A-Z][0-9][0-9]" not in t["task_id"]
        import re
        assert not re.search(r"[A-Z][0-9][0-9]", t["task_id"]), t["task_id"]
    os.makedirs(RUN_DIR, exist_ok=True)
    label = "%s-%s" % (model_label, variant)
    capture_path = os.path.join(RUN_DIR, label + "-capture.jsonl")
    records, batches = [], []
    print("BAR: A pass >=80%% (target >=90%%), n=24, seed=%d, variant=%s, "
          "model=%s" % (seed, variant, model_label), flush=True)
    print("load", bridge.loadavg1(), "slots idle", bridge.wait_idle(30),
          flush=True)
    t0 = time.perf_counter()
    with open(capture_path, "w") as fh:
        for i in range(0, len(tasks), 4):
            recs, batch, _ = bridge.run_batch(
                tasks[i:i + 4], "A", "hc-kv-cal15-" + label,
                len(batches), fh)
            batches.append(batch)
            records.extend(recs)
            print(label, "batch", batch["batch_id"],
                  "wall %.1fs" % batch["wall_sec"], "load",
                  batch["load_before"], "pass",
                  [r["verifier"]["pass"] for r in recs], flush=True)
    wall = time.perf_counter() - t0
    # Annotate capture model pin with the true model (bridge.py file pin is
    # updated only on pass; responses/verdicts untouched).
    lines = []
    with open(capture_path) as fh:
        for line in fh:
            r = json.loads(line)
            r["model"] = {"gguf_sha256": gguf_sha, "model_label": model_label,
                          "runtime": "llama.cpp b11982 8a199ad31",
                          "kv_bytes_per_token": kv_bpt}
            lines.append(json.dumps(r))
    with open(capture_path, "w") as fh:
        fh.write("\n".join(lines) + "\n")

    summary = calibrate.summarise(label, tasks, records)
    mok, mtotal, mfails = mandatory_stats(records)
    summary.update({
        "seed": seed, "model_label": model_label, "gguf_sha256": gguf_sha,
        "kv_bytes_per_token": kv_bpt, "variant": variant,
        "bar_pass_rate": 0.80, "pass_rate": summary["pass"] / summary["n"],
        "bar_met": summary["pass"] / summary["n"] >= 0.80,
        "mandatory_ok": mok, "mandatory_total": mtotal,
        "mandatory_fails": mfails,
        "wall_sec": wall, "batch_walls": [b["wall_sec"] for b in batches],
        "loads": [b["load_before"] for b in batches],
        "median_prefill_ms": statistics.median(
            [r["timings"]["prompt_ms"] for r in records]),
        "median_decode_ms": statistics.median(
            [r["timings"]["predicted_ms"] for r in records]),
        "median_prefill_tok_s": statistics.median(
            [r["timings"]["prompt_n"] / (r["timings"]["prompt_ms"] / 1000)
             for r in records]),
        "median_decode_tok_s_per_slot": statistics.median(
            [r["timings"]["predicted_n"] / (r["timings"]["predicted_ms"] / 1000)
             for r in records if r["timings"]["predicted_n"]]),
        "peak_occupied_bytes": max(b["peak_occupied_bytes"] for b in batches),
        "pool_bytes": batches[0]["pool_bytes"],
        "capture_path": capture_path,
        "manifest_hash": workload.manifest_hash(tasks),
    })
    with open(os.path.join(RUN_DIR, label + "-summary.json"), "w") as f:
        json.dump(summary, f, indent=1)
    print(json.dumps({k: v for k, v in summary.items()
                      if k != "responses"}, indent=1), flush=True)


if __name__ == "__main__":
    main()
