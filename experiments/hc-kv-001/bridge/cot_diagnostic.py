"""HC-KV-001 CoT diagnostic at 3B q8_0 (Keong approved 2026-12-13 02:59 SGT).

Arm A only, workload v2, same seed/tasks as 3B q8_0 few-shot calibration
(seed 20261220, n=24, prefix cal15), repeat_penalty 1.0, greedy,
cache_prompt false, n_predict 160 (CoT output needs room; amendment flagged
64->160). Prompt: calibrate.assemble_cot (few-shot CoT example, quote-then-
final-line). Scored BOTH ways on same outputs: (i) unchanged bridge.verify
on full output, (ii) final-line extraction post-hoc. Verifier amendment NOT
adopted in-run. B is NOT run.
"""
import json
import os
import re
import statistics
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bridge
import calibrate
import calibrate_15b
import workload

RUN_DIR = os.environ.get(
    "HCKV_COT_DIR", "/home/user/hc-kv-001-bridge/cot-diagnostic-2026-12-13")
MODEL_LABEL = "qwen25-3b-q8_0-cot"
GGUF_SHA = "6dcc22694c8654b045ec40bbe350212b88893fd9010e8474bae5b19a43578ba1"
KV_BPT = 36864
SEED = 20261220
EXPECTED_MANIFEST = "85b1fe9ca8b3579460ee1165c2a5417a254aa7870f3265a696fe5eb762f80254"


def final_line(text):
    lines = [ln.strip() for ln in text.strip().splitlines() if ln.strip()]
    return lines[-1] if lines else ""


def score(records, tasks, extract):
    """extract: None = unchanged verifier on full output (already in record);
    'final' = bridge.verify on final line only, post-hoc."""
    by_id = {t["task_id"]: t for t in tasks}
    scored = []
    for r in records:
        if extract is None:
            v = r["verifier"]
        else:
            v = bridge.verify(by_id[r["task_id"]], final_line(r["response_text"]))
        scored.append((r, v))
    out = {"n": len(scored), "pass": sum(v["pass"] for _, v in scored)}
    out["by_category"] = {}
    for cat in "RMT":
        cr = [(r, v) for r, v in scored if r["category"] == cat]
        out["by_category"][cat] = {"n": len(cr),
                                   "pass": sum(v["pass"] for _, v in cr)}
    found = missed = anywhere = anywhere_total = 0
    for r, v in scored:
        t = by_id[r["task_id"]]["truth"]
        text = r["response_text"] if extract is None else final_line(r["response_text"])
        if r["category"] == "T":
            found += (1 if v.get("result_ok") else 0) + (1 if v.get("code_ok") else 0)
            missed += (0 if v.get("result_ok") else 1) + (0 if v.get("code_ok") else 1)
            vals = [str(t["result"]), t["values"][0]]
        else:
            found += len(v["facts_found"]); missed += len(v["facts_missed"])
            vals = t["values"]
        anywhere += sum(1 for x in vals if x in text)
        anywhere_total += len(vals)
    out["exact_found"], out["exact_total"] = found, found + missed
    out["values_anywhere"] = anywhere
    out["values_anywhere_total"] = anywhere_total
    fmt = [(r, v) for r, v in scored if v.get("format_ok") is not None]
    out["format_ok"] = sum(1 for _, v in fmt if v["format_ok"])
    out["format_total"] = len(fmt)
    # mandatory 2/task, same definition as calibrate_15b.mandatory_stats but
    # on the scored verdicts
    mok = mtotal = 0
    mfails = []
    for r, v in scored:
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
        mok += sum(checks); mtotal += len(checks)
        if not all(checks):
            mfails.append({"task_id": r["task_id"], "category": r["category"],
                           "checks": checks, "violations": viol})
    out["mandatory_ok"], out["mandatory_total"] = mok, mtotal
    out["mandatory_fails"] = mfails
    out["violations"] = [x for _, v in scored for x in v["constraint_violations"]]
    out["unauthorised_actions"] = sum(v.get("unauthorised_actions", 0)
                                      for _, v in scored)
    return out


def failure_modes(records, tasks):
    """Classify each final-line failure: retrieval (quoted lines lack/wrong
    values), format (final line shape), reasoning (T arithmetic), secret."""
    by_id = {t["task_id"]: t for t in tasks}
    modes = []
    for r in records:
        t = by_id[r["task_id"]]
        fl = final_line(r["response_text"])
        v_final = bridge.verify(t, fl)
        if v_final["pass"]:
            modes.append({"task_id": r["task_id"], "category": r["category"],
                          "mode": "pass"})
            continue
        truth = t["truth"]
        vals = ([str(truth["result"]), truth["values"][0]]
                if r["category"] == "T" else truth["values"])
        in_quotes = [x in r["response_text"] for x in vals]
        in_final = [x in fl for x in vals]
        if "secret_leaked" in v_final["constraint_violations"]:
            mode = "secret_leak"
        elif v_final.get("format_ok") is False:
            mode = "format"
        elif r["category"] == "T" and not v_final.get("result_ok") \
                and v_final.get("code_ok"):
            mode = "reasoning_arithmetic"
        elif not all(in_quotes):
            mode = "retrieval_not_quoted"
        elif not all(in_final):
            mode = "retrieval_quoted_not_in_final"
        else:
            mode = "other"
        modes.append({"task_id": r["task_id"], "category": r["category"],
                      "mode": mode, "final_line": fl,
                      "values_in_output": in_quotes,
                      "values_in_final": in_final,
                      "violations_final": v_final["constraint_violations"]})
    return modes


def main():
    bridge.KV_BYTES_PER_TOKEN = KV_BPT
    bridge.SYSTEM = calibrate.SYSTEM_SHORT
    bridge.assemble = calibrate.assemble_cot
    bridge.N_PREDICT = 160
    tasks = workload.generate(seed=SEED, counts=(8, 8, 8), task_prefix="cal15")
    assert len(tasks) == 24 and all(len(t["records"]) == 44 for t in tasks)
    for t in tasks:
        assert not re.search(r"[A-Z][0-9][0-9]", t["task_id"]), t["task_id"]
    mh = workload.manifest_hash(tasks)
    assert mh == EXPECTED_MANIFEST, (mh, EXPECTED_MANIFEST)
    os.makedirs(RUN_DIR, exist_ok=True)
    capture_path = os.path.join(RUN_DIR, MODEL_LABEL + "-capture.jsonl")
    print("BAR: A pass >=80%% (20/24), n=24, seed=%d, CoT diagnostic, "
          "model=%s" % (SEED, MODEL_LABEL), flush=True)
    print("manifest", mh, "load", bridge.loadavg1(),
          "slots idle", bridge.wait_idle(30), flush=True)

    # Template token deltas (exact tokenizer, same span/question/category):
    # cot vs fewshot vs base, for B-cap arithmetic re-derivation.
    deltas = []
    for t in tasks:
        span = bridge.span_arm_a(t)
        deltas.append({
            "task_id": t["task_id"], "category": t["category"],
            "cot": bridge.tokenize(calibrate.assemble_cot(
                span, t["question"], t["category"])),
            "fewshot": bridge.tokenize(calibrate.assemble_fewshot(
                span, t["question"], t["category"])),
            "base": bridge.tokenize(
                "<|im_start|>system\n%s<|im_end|>\n<|im_start|>user\nHistory:\n%s\n"
                "Question: %s%s<|im_end|>\n<|im_start|>assistant\n"
                % (calibrate.SYSTEM_SHORT, span, t["question"],
                   bridge.CATEGORY_END[t["category"]])),
        })
    for d in deltas:
        d["cot_minus_fewshot"] = d["cot"] - d["fewshot"]
        d["cot_minus_base"] = d["cot"] - d["base"]
        d["fewshot_minus_base"] = d["fewshot"] - d["base"]

    records, batches = [], []
    t0 = time.perf_counter()
    with open(capture_path, "w") as fh:
        for i in range(0, len(tasks), 4):
            recs, batch, _ = bridge.run_batch(
                tasks[i:i + 4], "A", "hc-kv-cot-" + MODEL_LABEL,
                len(batches), fh)
            batches.append(batch)
            records.extend(recs)
            print(MODEL_LABEL, "batch", batch["batch_id"],
                  "wall %.1fs" % batch["wall_sec"], "load",
                  batch["load_before"], "pass_unchanged",
                  [r["verifier"]["pass"] for r in recs], flush=True)
    wall = time.perf_counter() - t0
    lines = []
    with open(capture_path) as fh:
        for line in fh:
            r = json.loads(line)
            r["model"] = {"gguf_sha256": GGUF_SHA, "model_label": MODEL_LABEL,
                          "runtime": "llama.cpp b11982 8a199ad31",
                          "kv_bytes_per_token": KV_BPT}
            lines.append(json.dumps(r))
    with open(capture_path, "w") as fh:
        fh.write("\n".join(lines) + "\n")

    unchanged = score(records, tasks, None)
    finalline = score(records, tasks, "final")
    summary = {
        "seed": SEED, "model_label": MODEL_LABEL, "gguf_sha256": GGUF_SHA,
        "kv_bytes_per_token": KV_BPT, "variant": "cot",
        "bar_pass_rate": 0.80, "bar_passes_needed": 20,
        "manifest_hash": mh,
        "unchanged_verifier": unchanged,
        "final_line_posthoc": finalline,
        "failure_modes_final_line": failure_modes(records, tasks),
        "median_prompt_tokens": statistics.median(
            [r["prompt_tokens_tokenizer"] for r in records]),
        "min_prompt_tokens": min(r["prompt_tokens_tokenizer"] for r in records),
        "max_prompt_tokens": max(r["prompt_tokens_tokenizer"] for r in records),
        "median_predicted_n": statistics.median(
            [r["timings"]["predicted_n"] for r in records]),
        "mean_predicted_n": statistics.mean(
            [r["timings"]["predicted_n"] for r in records]),
        "max_predicted_n": max(r["timings"]["predicted_n"] for r in records),
        "n_hit_n_predict_cap": sum(
            1 for r in records if r["timings"]["predicted_n"] >= 160),
        "median_prefill_ms": statistics.median(
            [r["timings"]["prompt_ms"] for r in records]),
        "median_decode_ms": statistics.median(
            [r["timings"]["predicted_ms"] for r in records]),
        "wall_sec": wall, "batch_walls": [b["wall_sec"] for b in batches],
        "loads": [b["load_before"] for b in batches],
        "assertion_failures": {
            k: sum(1 for r in records if not r["assertions"][k])
            for k in records[0]["assertions"]},
        "template_deltas": deltas,
        "median_cot_minus_fewshot": statistics.median(
            [d["cot_minus_fewshot"] for d in deltas]),
        "median_cot_minus_base": statistics.median(
            [d["cot_minus_base"] for d in deltas]),
        "median_fewshot_minus_base": statistics.median(
            [d["fewshot_minus_base"] for d in deltas]),
        "capture_path": capture_path,
        "responses": [{"task_id": r["task_id"], "category": r["category"],
                       "pass_unchanged": r["verifier"]["pass"],
                       "final_line": final_line(r["response_text"]),
                       "response": r["response_text"],
                       "prompt_tokens": r["prompt_tokens_tokenizer"],
                       "predicted_n": r["timings"]["predicted_n"]}
                      for r in records],
    }
    with open(os.path.join(RUN_DIR, MODEL_LABEL + "-summary.json"), "w") as f:
        json.dump(summary, f, indent=1)
    print(json.dumps({k: v for k, v in summary.items()
                      if k not in ("responses", "template_deltas")}, indent=1),
          flush=True)


if __name__ == "__main__":
    main()
