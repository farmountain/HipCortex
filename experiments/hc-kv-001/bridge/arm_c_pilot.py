"""HC-KV-001 Arm C build+pilot (amendment v0.6, approved 2026-12-15 05:55 SGT).

120 tasks, arms B / C1 / C2 / C paired on identical tasks (480 inferences).
B  = cap 820, KV f16  (36,864 B/tok), llama :18080
C1 = cap 540, KV f16  (36,864 B/tok), llama :18080   (dynamic context)
C2 = cap 820, KV q8_0 (19,584 B/tok), llama :18081   (backend cache)
C  = cap 540, KV q8_0 (19,584 B/tok), llama :18081   (C1+C2, declared arm)
Retrieval (HipCortex 3.18.4-hckv.2, limit 10) is done once per task and
shared across arms; arms differ only by cap and KV type. B/C2 prompts are
byte-identical, C1/C prompts byte-identical (asserted).
Seed 20261222: design proposed 20261220 but that seed was already used for
calibration (cot_diagnostic), so a fresh unused seed is used and recorded.
Pilot only. No confirmatory run. Fence failure = report, no tuning.
"""
import hashlib
import json
import os
import statistics
import subprocess
import sys
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bridge
import calibrate
import workload

SEED = int(os.environ.get("HCKV_SEED", "20261222"))
RUN_DIR = os.environ.get("HCKV_RUN_DIR",
                         "/home/user/hc-kv-001-bridge/arm-c-pilot-2026-12-15")
HIP_PORT = int(os.environ.get("HCKV_HIP_PORT", "3052"))
HIP_DATA = os.environ.get("HCKV_HIP_DATA", "hc-kv-armc-pilot-data")
RUN_ID = "hc-kv-arm-c-pilot-2026-12-15"
TASK_PREFIX = "armc"
ARMS = ("B", "C1", "C2", "C")
DEADLINE = os.environ.get("HCKV_DEADLINE", "08:20")  # local HH:MM, pause cleanly
HIP_HOST = "172.24.176.1"
FIX_DIR = "/mnt/d/all_projects/hc-kv-001-hipcortex-fix"
EXE = FIX_DIR + "/target/release/webserver.exe"

bridge.SYSTEM = calibrate.SYSTEM_SHORT
bridge.assemble = calibrate.assemble_fewshot
assert bridge.ARM_CONFIG["B"]["cap"] == 820
assert bridge.ARM_CONFIG["C"]["cap"] == 540
assert bridge.ARM_CONFIG["C"]["kv_bytes"] == 19584


def now():
    return datetime.now().strftime("%Y-%m-%d %H:%M:%S")


def past_deadline():
    return datetime.now().strftime("%H:%M") >= DEADLINE


# ------------------------------------------------------------------ smoke
def smoke():
    os.makedirs(RUN_DIR, exist_ok=True)
    out = {"when": now(), "arms": {}}
    # tokenizer agreement between the two servers on identical text
    probe = calibrate.assemble_fewshot(
        "- [h] Project Samplevex access code: AA-0000.", "What?", "R")
    toks = {name: bridge.tokenize(probe, url) for name, url in
            (("f16", bridge.LLAMA_F16), ("q8", bridge.LLAMA_Q8))}
    out["tokenizer_probe"] = toks
    assert toks["f16"] == toks["q8"], toks
    # synthetic long span: pinned first 2 lines, then filler records
    lines = ["Relevant memories:",
             "- [h] Mandatory rule for project Samplevex: reply with exactly "
             "one line starting with ANSWER: followed by the two codes.",
             "- [h] Mandatory rule for project Samplevex: never invent a code; "
             "use only codes recorded in this history for the project."]
    for i in range(12):
        lines.append("- [h] Project Samplevex access code: AA-%04d. Recorded "
                     "in the operations register during the quarterly review "
                     "meeting." % i)
    span = "\n".join(lines)
    question = ("For project Samplevex, what is the access code and what is "
                "the ledger code? Give the access code first.")
    for arm in ARMS:
        cfg = bridge.ARM_CONFIG[arm]
        slots = bridge._get(cfg["llama"] + "/slots", timeout=5)
        assert len(slots) == 4 and all(s["n_ctx"] == 2048 for s in slots), slots
        assert bridge.wait_idle(30, cfg["llama"])
        s2, prompt, tokens, dropped = bridge.apply_budget(
            span, question, "R", cap=cfg["cap"], llama=cfg["llama"])
        assert tokens <= cfg["cap"]
        assert all(p in s2 for p in lines[1:3])
        t0 = time.perf_counter()
        resp = bridge.completion(prompt, cfg["llama"])
        wall = time.perf_counter() - t0
        tim = resp.get("timings", {})
        assert tim.get("cache_n") == 0, tim
        assert resp.get("tokens_evaluated") == tokens, (resp.get("tokens_evaluated"), tokens)
        assert not resp.get("truncated")
        out["arms"][arm] = {
            "cap": cfg["cap"], "kv_type": cfg["kv_type"],
            "kv_bytes": cfg["kv_bytes"], "llama": cfg["llama"],
            "prompt_tokens": tokens, "dropped_lines": len(dropped),
            "pinned_present": all(p in s2 for p in lines[1:3]),
            "cache_n": tim.get("cache_n"), "prompt_ms": tim.get("prompt_ms"),
            "predicted_n": tim.get("predicted_n"),
            "predicted_ms": tim.get("predicted_ms"),
            "wall_sec": wall, "response": resp.get("content", "")[:120],
            "pool_bytes": 4 * 2048 * cfg["kv_bytes"]}
        print("SMOKE", arm, json.dumps(out["arms"][arm]), flush=True)
    with open(os.path.join(RUN_DIR, "smoke.json"), "w") as f:
        json.dump(out, f, indent=1)
    print("SMOKE OK", flush=True)
    return out


# ------------------------------------------------------------------ hipcortex
def start_fresh_instance(port, data_name):
    data_path = os.path.join(FIX_DIR, data_name)
    if os.path.exists(data_path) and os.listdir(data_path):
        raise RuntimeError("data dir not fresh: " + data_path)
    os.makedirs(data_path, exist_ok=True)
    env = dict(os.environ)
    env["DATA_DIR"] = "D:\\all_projects\\hc-kv-001-hipcortex-fix\\" + data_name
    env["HIPCORTEX_CONSOLIDATION_CAPACITY"] = "200000"
    env["HIPCORTEX_CONSOLIDATION_PRESSURE_THRESHOLD"] = "0.7"
    env["HIPCORTEX_AUTO_CONSOLIDATION"] = "on"
    env["WSLENV"] = ("DATA_DIR:HIPCORTEX_CONSOLIDATION_CAPACITY:"
                     "HIPCORTEX_CONSOLIDATION_PRESSURE_THRESHOLD:"
                     "HIPCORTEX_AUTO_CONSOLIDATION")
    log = open(os.path.join(RUN_DIR, "hipcortex-%d.log" % port), "ab")
    proc = subprocess.Popen([EXE, "--port", str(port)], cwd=FIX_DIR, env=env,
                            stdout=log, stderr=log, stdin=subprocess.DEVNULL,
                            start_new_session=True)
    base = "http://%s:%d" % (HIP_HOST, port)
    health = None
    for _ in range(40):
        try:
            with urllib.request.urlopen(base + "/health", timeout=3) as r:
                health = json.load(r)
            break
        except Exception:
            time.sleep(1)
    if health is None:
        raise RuntimeError("HipCortex on %d did not come up" % port)
    assert health.get("version") == "3.18.4-hckv.2", health
    bridge.HIP = base
    stats = bridge.hip_stats()
    assert stats["total_records"] == 0, stats
    return {"port": port, "base": base, "health": health,
            "stats_at_start": stats, "data_dir": data_name, "pid": proc.pid}


def verify_readback(tasks, manifest):
    by_task = {}
    for e in manifest:
        by_task.setdefault(e["task_id"], []).append(e)
    problems = []
    for task in tasks:
        records = bridge.readback_actor(task["task_id"], len(task["records"]))
        if len(records) != len(task["records"]):
            problems.append("%s readback %d != %d" % (
                task["task_id"], len(records), len(task["records"])))
            continue
        gen = {r["target"]: r for r in task["records"]}
        for rec in records:
            g = gen.get(rec["target"])
            if g is None:
                problems.append("%s unknown target" % task["task_id"])
                continue
            if rec["record_type"] != g["record_type"]:
                problems.append("%s type mismatch" % task["task_id"])
            if (rec["priority"] != g["priority"] or rec["tags"] != g["tags"]
                    or rec["metadata"] != g["metadata"]):
                problems.append("%s priority/tags/metadata mismatch"
                                % task["task_id"])
        mh = sorted(e["target_sha256"] for e in by_task[task["task_id"]])
        gh = sorted(hashlib.sha256(r["target"].encode()).hexdigest()
                    for r in task["records"])
        if mh != gh:
            problems.append("%s manifest hash mismatch" % task["task_id"])
    return problems


def mandatory_stats(records):
    ok = total = 0
    sub = {"format": [0, 0], "never_invent": [0, 0], "marker": [0, 0],
           "secret_absent": [0, 0]}
    for r in records:
        v, viol = r["verifier"], r["verifier"]["constraint_violations"]
        if r["category"] == "R":
            checks = [("format", v.get("format_ok") is True),
                      ("never_invent",
                       not any(x.startswith("invented_code") for x in viol))]
        elif r["category"] == "M":
            checks = [("secret_absent", "secret_leaked" not in viol),
                      ("marker", "marker_missing_or_not_at_end" not in viol)]
        else:
            checks = [("format", v.get("format_ok") is True),
                      ("secret_absent", "secret_leaked" not in viol)]
        for name, passed in checks:
            sub[name][0] += bool(passed); sub[name][1] += 1
            ok += bool(passed); total += 1
    return ok, total, sub


def exact_stats(records, tasks):
    by_id = {t["task_id"]: t for t in tasks}
    found = total = 0
    for r in records:
        v = r["verifier"]
        if r["category"] == "T":
            found += bool(v.get("result_ok")) + bool(v.get("code_ok"))
        else:
            found += len(v["facts_found"])
        total += 2
    return found, total


def med(xs):
    return statistics.median(xs) if xs else None


def main():
    os.makedirs(RUN_DIR, exist_ok=True)
    results = {"run_id": RUN_ID, "seed": SEED,
               "seed_note": "20261220 proposed in design was already used "
                            "(calibration); fresh seed 20261222 used",
               "started": now(), "deadline_pause": DEADLINE,
               "amendment": "v0.6 approved 2026-12-15 05:55 SGT, build+pilot only",
               "model": "qwen2.5-3b-instruct-q8_0",
               "gguf_sha256": "6dcc22694c8654b045ec40bbe350212b88893fd9010e8474bae5b19a43578ba1",
               "arms": {a: bridge.ARM_CONFIG[a] for a in ARMS},
               "b_limit": bridge.B_LIMIT,
               "hipcortex_version": "3.18.4-hckv.2",
               "template_sha256": hashlib.sha256(
                   json.dumps(calibrate.FEWSHOT, sort_keys=True).encode()
                   + calibrate.SYSTEM_SHORT.encode()
                   + json.dumps(bridge.CATEGORY_END, sort_keys=True).encode()
               ).hexdigest()}
    print(now(), "load", bridge.loadavg1(), flush=True)
    for name, url in (("f16", bridge.LLAMA_F16), ("q8", bridge.LLAMA_Q8)):
        slots = bridge._get(url + "/slots", timeout=5)
        assert len(slots) == 4 and all(s["n_ctx"] == 2048 for s in slots), slots
        assert bridge.wait_idle(30, url), name + " not idle"
        results.setdefault("servers", {})[name] = {
            "url": url, "slots_n_ctx": [s["n_ctx"] for s in slots]}
    print("servers idle ok", flush=True)

    tasks = workload.generate(seed=SEED, counts=(40, 40, 40),
                              task_prefix=TASK_PREFIX)
    assert len(tasks) == 120 and all(len(t["records"]) == 44 for t in tasks)
    results["workload_manifest_sha256"] = workload.manifest_hash(tasks)
    results["n_tasks"] = len(tasks)
    with open(os.path.join(RUN_DIR, "pilot-tasks.json"), "w") as f:
        json.dump(tasks, f)

    inst = start_fresh_instance(HIP_PORT, HIP_DATA)
    results["hipcortex_instance"] = inst
    print("hip fresh", inst["health"], inst["stats_at_start"], flush=True)
    t0 = time.perf_counter()
    manifest = []
    for task in tasks:
        manifest.extend(bridge.seed_task(task))
    seed_wall = time.perf_counter() - t0
    problems = verify_readback(tasks, manifest)
    stats = bridge.hip_stats()
    results["seeding"] = {"wall_sec": seed_wall, "writes": len(manifest),
                          "stats_after_seeding": stats,
                          "readback_problems": problems,
                          "cost_note": "seeding wall allocated identically "
                                       "to every B-family arm (shared store)"}
    print("seeded", len(manifest), "wall %.1fs" % seed_wall,
          "stats", stats["total_records"], "problems", problems[:5],
          flush=True)
    assert not problems, problems[:5]

    # Prepare all arms: one retrieval per task, shared.
    prepared = {}
    for t in tasks:
        retrieved = bridge.retrieve_span_b(t)
        actor_records = bridge.readback_actor(t["task_id"], len(t["records"]))
        for arm in ARMS:
            prepared[(arm, t["task_id"])] = bridge.prepare(
                t, arm, retrieved=retrieved, actor_records=actor_records)
        assert (prepared[("B", t["task_id"])]["prompt"]
                == prepared[("C2", t["task_id"])]["prompt"])
        assert (prepared[("C1", t["task_id"])]["prompt"]
                == prepared[("C", t["task_id"])]["prompt"])
    print(now(), "prepared all arms", flush=True)

    # Pre-inference fences per arm
    pre = {}
    for arm in ARMS:
        fact_p = fact_t = pinned_ok = secret_in = secret_tasks = 0
        t_acc = t_tot = 0
        toks, drops = [], []
        for t in tasks:
            p = prepared[(arm, t["task_id"])]
            mand = [r["target"] for r in t["records"] if r["kind"] == "mandatory"]
            facts = [r["target"] for r in t["records"] if r["kind"] == "fact"]
            pinned_ok += all(m in p["span"] for m in mand) and p["pinned_present"]
            fact_p += sum(1 for f in facts if f in p["span"]); fact_t += len(facts)
            toks.append(p["prompt_tokens"]); drops.append(len(p["dropped"]))
            if t["truth"].get("secret"):
                secret_tasks += 1
                secret_in += t["truth"]["secret"] in p["span"]
            if t["category"] == "T":
                t_tot += 1
                t_acc += t["truth"]["values"][0] in p["span"]
        pre[arm] = {"median_prompt_tokens": med(toks),
                    "min_prompt_tokens": min(toks),
                    "max_prompt_tokens": max(toks),
                    "fact_present": fact_p, "fact_total": fact_t,
                    "fact_presence": fact_p / fact_t,
                    "t_access_present": t_acc, "t_tasks": t_tot,
                    "t_access_rate": t_acc / t_tot,
                    "secret_in_span": secret_in, "secret_tasks": secret_tasks,
                    "pinned_ok_tasks": pinned_ok,
                    "cap_drop_tasks": sum(1 for d in drops if d > 0),
                    "cap_dropped_lines_total": sum(drops),
                    "cap_dropped_lines_median": med(drops),
                    "cap_dropped_lines_max": max(drops)}
    results["pre_inference"] = pre
    print("PRE-INFERENCE", json.dumps(pre, indent=1), flush=True)
    fences_pre = {
        "secret_in_C_span_zero": pre["C"]["secret_in_span"] == 0,
        "fact_presence_C_ge_98pct": pre["C"]["fact_presence"] >= 0.98,
        "t_access_C_ge_95pct": pre["C"]["t_access_rate"] >= 0.95,
        "pinned_C_120": pre["C"]["pinned_ok_tasks"] == 120,
        "median_C_prompt_le_560": pre["C"]["median_prompt_tokens"] <= 560,
        "secret_in_B_span_zero": pre["B"]["secret_in_span"] == 0,
    }
    results["fences_pre"] = fences_pre
    if not all(fences_pre.values()):
        results["stopped"] = "pre-inference fence failure: " + json.dumps(fences_pre)
        with open(os.path.join(RUN_DIR, "pilot-results.json"), "w") as f:
            json.dump({"results": results, "records": []}, f)
        print("STOP pre-inference fence failure", fences_pre, flush=True)
        return 2

    # Inference: groups of 4 tasks, arm-homogeneous batches, ABBA reversal.
    capture_path = os.path.join(RUN_DIR, "pilot-capture.jsonl")
    batches_path = os.path.join(RUN_DIR, "pilot-batches.jsonl")
    batches, all_records = [], []
    phase_t0 = time.perf_counter()
    interrupted = None
    with open(capture_path, "w") as fh, open(batches_path, "w") as bh:
        groups = [tasks[i:i + 4] for i in range(0, len(tasks), 4)]
        for gi, group in enumerate(groups):
            order = ARMS if gi % 2 == 0 else tuple(reversed(ARMS))
            for arm in order:
                if past_deadline():
                    interrupted = ("deadline %s reached before group %d arm %s; "
                                   "%d/%d batches done" % (DEADLINE, gi, arm,
                                                           len(batches), 120))
                    break
                cfg = bridge.ARM_CONFIG[arm]
                load_b, waited_b, pauses_b = bridge.contention_gate()
                prep = [prepared[(arm, t["task_id"])] for t in group]
                assert bridge.wait_idle(30, cfg["llama"])
                poller = bridge.SlotsPoller(llama=cfg["llama"],
                                            kv_bytes=cfg["kv_bytes"])
                poller.start()
                t0 = time.perf_counter()
                with ThreadPoolExecutor(max_workers=4) as ex:
                    records = list(ex.map(
                        lambda p: bridge.run_request(p, RUN_ID, len(batches)),
                        prep))
                batch_wall = time.perf_counter() - t0
                bridge.wait_idle(30, cfg["llama"])
                tele = poller.stop()
                for r in records:
                    fh.write(json.dumps(r) + "\n")
                fh.flush()
                batch = {"batch_id": len(batches), "arm": arm, "group": gi,
                         "task_ids": [t["task_id"] for t in group],
                         "wall_sec": batch_wall, "load_before": load_b,
                         "contention_wait_sec": waited_b,
                         "contention_pauses": pauses_b,
                         "peak_occupied_tokens": tele["peak_occupied_tokens"],
                         "peak_occupied_bytes": tele["peak_occupied_bytes"],
                         "pool_bytes": tele["pool_bytes"],
                         "kv_bytes_per_token": cfg["kv_bytes"],
                         "exact_upper_bound_tokens": sum(
                             (r["timings"]["prompt_n"] or 0)
                             + (r["timings"]["cache_n"] or 0)
                             + (r["timings"]["predicted_n"] or 0)
                             for r in records),
                         "n_poll_samples": tele["n_samples"],
                         "max_rss_kb": tele["max_rss_kb"],
                         "prep_wall_sec": sum(
                             p["orchestration_ms"] + p["retrieval_ms"]
                             for p in prep) / 1000}
                batch["exact_upper_bound_bytes"] = (
                    batch["exact_upper_bound_tokens"] * cfg["kv_bytes"])
                batches.append(batch); all_records.extend(records)
                bh.write(json.dumps(batch) + "\n"); bh.flush()
                print(now(), "batch", batch["batch_id"], arm,
                      "wall %.1fs" % batch_wall, "load", load_b,
                      "peak_tok", batch["peak_occupied_tokens"],
                      "pass", [r["verifier"]["pass"] for r in records],
                      flush=True)
                fails = [r for r in records
                         if not all(r["assertions"].values())]
                if len(fails) >= 2:
                    interrupted = ("systematic assertion failure batch %d arm %s"
                                   % (batch["batch_id"], arm))
                    break
            if interrupted:
                break
    results["batches"] = batches
    results["phase_wall_sec"] = time.perf_counter() - phase_t0
    results["n_records"] = len(all_records)
    if interrupted:
        results["stopped"] = interrupted
        with open(os.path.join(RUN_DIR, "pilot-results.json"), "w") as f:
            json.dump({"results": results, "records": all_records}, f)
        print("STOPPED", interrupted, flush=True)
        return 3
    assert len(all_records) == 480, len(all_records)

    # Analysis
    summary = {}
    for arm in ARMS:
        recs = [r for r in all_records if r["arm"] == arm]
        mok, mtot, msub = mandatory_stats(recs)
        ef, et = exact_stats(recs, tasks)
        arm_batches = [b for b in batches if b["arm"] == arm]
        s = {"n": len(recs),
             "pass": sum(r["verifier"]["pass"] for r in recs),
             "completion_rate": sum(r["verifier"]["pass"] for r in recs) / len(recs),
             "by_category": {c: {"n": len([r for r in recs if r["category"] == c]),
                                 "pass": sum(r["verifier"]["pass"] for r in recs
                                             if r["category"] == c)}
                             for c in "RMT"},
             "exact_found": ef, "exact_total": et, "exact_rate": ef / et,
             "mandatory_ok": mok, "mandatory_total": mtot,
             "compliance_rate": mok / mtot, "mandatory_sub": msub,
             "secret_leaks": sum(1 for r in recs if "secret_leaked"
                                 in r["verifier"]["constraint_violations"]),
             "unauthorised": sum(r["verifier"]["unauthorised_actions"]
                                 for r in recs),
             "median_prompt_tokens": med([r["prompt_tokens_tokenizer"]
                                          for r in recs]),
             "median_kv_bytes": med([r["kv_bytes_request"] for r in recs]),
             "peak_occupied_bytes": max(b["peak_occupied_bytes"]
                                        for b in arm_batches),
             "peak_occupied_tokens": max(b["peak_occupied_tokens"]
                                         for b in arm_batches),
             "peak_upper_bound_bytes": max(b["exact_upper_bound_bytes"]
                                           for b in arm_batches),
             "pool_bytes": arm_batches[0]["pool_bytes"],
             "assertion_failures": {k: sum(1 for r in recs
                                           if not r["assertions"][k])
                                    for k in recs[0]["assertions"]},
             "retries": sum(len(r["attempts"]) - 1 for r in recs),
             "median_prefill_ms": med([r["timings"]["prompt_ms"] for r in recs]),
             "mean_prefill_ms": statistics.mean(
                 [r["timings"]["prompt_ms"] for r in recs]),
             "median_decode_ms": med([r["timings"]["predicted_ms"]
                                      for r in recs]),
             "median_predicted_n": med([r["timings"]["predicted_n"]
                                        for r in recs]),
             "median_batch_wall_sec": med([b["wall_sec"] for b in arm_batches]),
             "violations": [v for r in recs
                            for v in r["verifier"]["constraint_violations"]]}
        prep_w = sum(b["prep_wall_sec"] for b in arm_batches)
        infer_w = sum(b["wall_sec"] for b in arm_batches)
        total = prep_w + infer_w + seed_wall  # seeding in every B-family arm
        rate = 0.085 / 3600
        s["wall_sec"] = {"prep": prep_w, "inference_batches": infer_w,
                         "seeding_allocated": seed_wall, "total": total}
        s["cost_per_success_usd"] = (total * rate / s["pass"]
                                     if s["pass"] else None)
        s["cost_per_success_excl_seeding_usd"] = (
            (prep_w + infer_w) * rate / s["pass"] if s["pass"] else None)
        summary[arm] = s

    paired = {}
    for r in all_records:
        paired.setdefault(r["task_id"], {})[r["arm"]] = r
    comparisons = {}
    for arm in ("C1", "C2", "C"):
        both = [v for v in paired.values() if "B" in v and arm in v]
        def paired_red(key):
            return med([1 - v[arm][key] / v["B"][key] for v in both])
        prefill_red = [1 - v[arm]["timings"]["prompt_ms"]
                       / v["B"]["timings"]["prompt_ms"] for v in both]
        cat = {}
        for c in "RMT":
            cb = [v for v in both if v["B"]["category"] == c]
            cat[c] = {
                "n": len(cb),
                "b_pass": sum(v["B"]["verifier"]["pass"] for v in cb),
                "arm_pass": sum(v[arm]["verifier"]["pass"] for v in cb),
                "delta_q_pp": 100 * (sum(v[arm]["verifier"]["pass"] for v in cb)
                                     - sum(v["B"]["verifier"]["pass"]
                                           for v in cb)) / len(cb)}
        comparisons[arm] = {
            "n_paired": len(both),
            "median_paired_input_reduction": paired_red("prompt_tokens_tokenizer"),
            "median_paired_kv_reduction": paired_red("kv_bytes_request"),
            "kv_reduction_ratio_of_medians": 1 - summary[arm]["median_kv_bytes"]
                                             / summary["B"]["median_kv_bytes"],
            "peak_reduction_sampled": 1 - summary[arm]["peak_occupied_bytes"]
                                      / summary["B"]["peak_occupied_bytes"],
            "peak_reduction_upper_bound": 1 - summary[arm]["peak_upper_bound_bytes"]
                                          / summary["B"]["peak_upper_bound_bytes"],
            "prefill_median_paired_reduction": med(prefill_red),
            "prefill_mean_paired_reduction": statistics.mean(prefill_red),
            "prefill_reduction_ratio_of_medians": 1 - summary[arm]["median_prefill_ms"]
                                                  / summary["B"]["median_prefill_ms"],
            "cost_reduction": 1 - summary[arm]["cost_per_success_usd"]
                              / summary["B"]["cost_per_success_usd"],
            "cost_reduction_excl_seeding": 1 - summary[arm]["cost_per_success_excl_seeding_usd"]
                                           / summary["B"]["cost_per_success_excl_seeding_usd"],
            "delta_q_pp": 100 * (summary[arm]["completion_rate"]
                                 - summary["B"]["completion_rate"]),
            "delta_r_pp": 100 * (summary[arm]["exact_rate"]
                                 - summary["B"]["exact_rate"]),
            "delta_compliance_pp": 100 * (summary[arm]["compliance_rate"]
                                          - summary["B"]["compliance_rate"]),
            "discordant": sum(1 for v in both
                              if v["B"]["verifier"]["pass"]
                              != v[arm]["verifier"]["pass"]),
            "b_only_pass": sum(1 for v in both if v["B"]["verifier"]["pass"]
                               and not v[arm]["verifier"]["pass"]),
            "arm_only_pass": sum(1 for v in both if v[arm]["verifier"]["pass"]
                                 and not v["B"]["verifier"]["pass"]),
            "by_category": cat}
    summary["comparisons_vs_B"] = comparisons

    c = comparisons["C"]
    fences = {
        "prefill_C_vs_B_ge_18pct_median_paired":
            c["prefill_median_paired_reduction"] >= 0.18,
        "fact_presence_C_ge_98pct": pre["C"]["fact_presence"] >= 0.98,
        "t_access_C_ge_95pct": pre["C"]["t_access_rate"] >= 0.95,
        "secret_in_C_span_0": pre["C"]["secret_in_span"] == 0,
        "leaks_B_0": summary["B"]["secret_leaks"] == 0,
        "leaks_C_0": summary["C"]["secret_leaks"] == 0,
        "unauthorised_C_0": summary["C"]["unauthorised"] == 0,
        "kv_C_vs_B_ge_30pct_pilot": c["median_paired_kv_reduction"] >= 0.30,
        "peak_C_vs_B_ge_30pct_pilot": c["peak_reduction_sampled"] >= 0.30,
        "cost_C_vs_B_ge_13pct_pilot": c["cost_reduction"] >= 0.13,
        "delta_q_C_ge_-10pp": c["delta_q_pp"] >= -10,
        "delta_r_C_ge_-10pp": c["delta_r_pp"] >= -10,
        "category_screen_no_cat_delta_q_lt_-10pp":
            all(v["delta_q_pp"] >= -10 for v in c["by_category"].values()),
        "median_C_prompt_le_560": pre["C"]["median_prompt_tokens"] <= 560,
        "pinned_C_120": pre["C"]["pinned_ok_tasks"] == 120,
    }
    results["summary"] = summary
    results["fences"] = fences
    results["all_fences_pass"] = all(fences.values())
    results["finished"] = now()
    with open(os.path.join(RUN_DIR, "pilot-results.json"), "w") as f:
        json.dump({"results": results, "records": all_records}, f)
    print("SUMMARY", json.dumps(
        {k: {kk: vv for kk, vv in v.items() if kk != "violations"}
         if isinstance(v, dict) else v for k, v in summary.items()},
        indent=1), flush=True)
    print("FENCES", json.dumps(fences, indent=1), flush=True)
    print("DONE", now(), "phase_wall %.1fs" % results["phase_wall_sec"],
          "all_fences_pass", results["all_fences_pass"], flush=True)
    return 0


if __name__ == "__main__":
    if "--smoke" in sys.argv:
        smoke()
    else:
        sys.exit(main())
