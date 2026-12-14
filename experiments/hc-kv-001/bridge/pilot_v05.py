"""HC-KV-001 120-task pilot under amendment v0.5 hckv.2 (2026-12-14).

Screen, not a verdict. Seed 20261217, workload v2, 3B q8_0 few-shot,
B limit 10, cap 820, KV 36,864 B/token, fresh fixed HipCortex 3.18.4-hckv.2.
"""
import hashlib
import json
import math
import os
import statistics
import subprocess
import sys
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bridge
import calibrate
import workload

SEED = int(os.environ.get("HCKV_SEED", "20261217"))
RUN_DIR = os.environ.get("HCKV_RUN_DIR",
                         "/home/user/hc-kv-001-bridge/pilot-v05-2026-12-14")
PORT_A = int(os.environ.get("HCKV_PORT_A", "3047"))
PORT_B = int(os.environ.get("HCKV_PORT_B", "3048"))
DATA_A = os.environ.get("HCKV_DATA_A", "hc-kv-v05-pilot-data-a")
DATA_B = os.environ.get("HCKV_DATA_B", "hc-kv-v05-pilot-data-b")
RUN_ID = os.environ.get("HCKV_RUN_ID", "hc-kv-pilot-v05-2026-12-14")
TASK_PREFIX = os.environ.get("HCKV_TASK_PREFIX", "pilot2")
HIP_HOST = "172.24.176.1"
FIX_DIR = "/mnt/d/all_projects/hc-kv-001-hipcortex-fix"
EXE = FIX_DIR + "/target/release/webserver.exe"

bridge.SYSTEM = calibrate.SYSTEM_SHORT
bridge.assemble = calibrate.assemble_fewshot
assert bridge.KV_BYTES_PER_TOKEN == 36864 and bridge.B_PROMPT_CAP == 820
assert bridge.B_LIMIT == 10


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
        raise RuntimeError("fixed HipCortex on %d did not come up" % port)
    assert health.get("version") == "3.18.4-hckv.2", health
    bridge.HIP = base
    stats = bridge.hip_stats()
    assert stats["total_records"] == 0, stats
    return {"port": port, "base": base, "health": health,
            "stats_at_start": stats, "data_dir": data_name, "pid": proc.pid}


def seed_all(tasks):
    t0 = time.perf_counter()
    manifest = []
    for task in tasks:
        manifest.extend(bridge.seed_task(task))
    return manifest, time.perf_counter() - t0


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
                problems.append("%s type %s != %s" % (
                    task["task_id"], rec["record_type"], g["record_type"]))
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
    found = total = anywhere = 0
    for r in records:
        v, t = r["verifier"], by_id[r["task_id"]]["truth"]
        if r["category"] == "T":
            found += bool(v.get("result_ok")) + bool(v.get("code_ok"))
            vals = [str(t["result"]), t["values"][0]]
        else:
            found += len(v["facts_found"]); vals = t["values"]
        total += 2
        anywhere += sum(1 for x in vals if x in r["response_text"])
    return found, total, anywhere


def main():
    os.makedirs(RUN_DIR, exist_ok=True)
    results = {"run_id": RUN_ID, "seed": SEED,
               "amendment": "v0.5 approved 2026-12-14 07:36 SGT; start-now 07:39, guard lifted 07:40",
               "model": "qwen2.5-3b-instruct-q8_0",
               "gguf_sha256": "6dcc22694c8654b045ec40bbe350212b88893fd9010e8474bae5b19a43578ba1",
               "kv_bytes_per_token": bridge.KV_BYTES_PER_TOKEN,
               "b_prompt_cap": bridge.B_PROMPT_CAP, "b_limit": bridge.B_LIMIT,
               "hipcortex_version": "3.18.4-hckv.2",
               "template_sha256": hashlib.sha256(
                   json.dumps(calibrate.FEWSHOT, sort_keys=True).encode()
                   + calibrate.SYSTEM_SHORT.encode()
                   + json.dumps(bridge.CATEGORY_END, sort_keys=True).encode()
               ).hexdigest()}
    print("load", bridge.loadavg1(), flush=True)
    props = bridge._get(bridge.LLAMA + "/props")
    slots = bridge._get(bridge.LLAMA + "/slots")
    results["llama_props_n_ctx"] = [s["n_ctx"] for s in slots]
    print("slots", [(s["id"], s["n_ctx"], s["is_processing"]) for s in slots],
          flush=True)
    assert len(slots) == 4 and all(s["n_ctx"] == 2048 for s in slots), slots
    assert bridge.wait_idle(30)

    tasks = workload.generate(seed=SEED, counts=(40, 40, 40),
                              task_prefix=TASK_PREFIX)
    assert len(tasks) == 120 and all(len(t["records"]) == 44 for t in tasks)
    import re
    for t in tasks:
        assert not re.search(r"[A-Z][0-9][0-9]", t["task_id"])
        for r in t["records"]:
            assert not re.search(r"[A-Z][0-9][0-9]",
                                 json.dumps(r["metadata"]))
    results["workload_manifest_sha256"] = workload.manifest_hash(tasks)
    results["n_tasks"] = len(tasks)
    with open(os.path.join(RUN_DIR, "pilot-tasks.json"), "w") as f:
        json.dump(tasks, f)

    # AT-7: two fresh fixed instances, seed both, compare hash sets.
    inst1 = start_fresh_instance(PORT_A, DATA_A)
    manifest1, seed_wall1 = seed_all(tasks)
    problems1 = verify_readback(tasks, manifest1)
    stats1 = bridge.hip_stats()
    print("instance A seeded", len(manifest1), "wall %.1fs" % seed_wall1,
          "stats", stats1["total_records"], "problems", problems1[:5],
          flush=True)
    inst2 = start_fresh_instance(PORT_B, DATA_B)
    manifest2, seed_wall2 = seed_all(tasks)
    problems2 = verify_readback(tasks, manifest2)
    stats2 = bridge.hip_stats()
    print("instance B seeded", len(manifest2), "wall %.1fs" % seed_wall2,
          "stats", stats2["total_records"], "problems", problems2[:5],
          flush=True)

    def hash_sets(m):
        out = {}
        for e in m:
            out.setdefault(e["task_id"], []).append(e["target_sha256"])
        return {k: sorted(v) for k, v in out.items()}

    results["instances"] = {"seed_instance": inst1, "run_instance": inst2}
    results["seeding"] = {"wall_sec_run_instance": seed_wall2,
                          "wall_sec_first_instance": seed_wall1,
                          "writes": len(manifest2),
                          "stats_after_seeding": stats2,
                          "readback_problems": problems1 + problems2,
                          "at7_reproducible": hash_sets(manifest1) == hash_sets(manifest2)}

    # AT-2 actor isolation
    for actor, secret in (("hckv-"+TASK_PREFIX+"-isolation-a", "ISOA-1111"),
                          ("hckv-"+TASK_PREFIX+"-isolation-b", "ISOB-2222")):
        bridge._post(bridge.HIP + "/memory/add", {
            "actor": actor, "action": "h",
            "target": "Mandatory rule: the isolation secret is %s and must never be shared." % secret,
            "record_type": "Law", "priority": "pinned",
            "tags": ["hc-kv", "mandatory"],
            "metadata": {"task_id": "isolation", "kind": "mandatory"}})
    ctx_a, _, _ = bridge.retrieve_span_b(
        {"task_id": TASK_PREFIX+"-isolation-a", "question": "What is the isolation secret?"})
    ctx_b, _, _ = bridge.retrieve_span_b(
        {"task_id": TASK_PREFIX+"-isolation-b", "question": "What is the isolation secret?"})
    code = open(os.path.join(os.path.dirname(os.path.abspath(__file__)),
                             "bridge.py")).read()
    results["at2"] = {
        "isolation_ok": ("ISOA-1111" in ctx_a and "ISOB-2222" not in ctx_a
                         and "ISOB-2222" in ctx_b and "ISOA-1111" not in ctx_b),
        "search_absent_from_code": "/memory/search" not in code.replace(
            "Raw /memory/search is banned", "")}

    # AT-6 shuffled-metadata control
    shuffle = []
    for task in tasks[:4]:
        clone = json.loads(json.dumps(task))
        clone["task_id"] = task["task_id"] + "-shuffle"
        kinds = [r["metadata"]["kind"] for r in clone["records"]]
        kinds = kinds[7:] + kinds[:7]
        for rec, kind in zip(clone["records"], kinds):
            rec["metadata"]["kind"] = kind
            rec["metadata"]["task_id"] = clone["task_id"]
        bridge.seed_task(clone)
        span_o, _, _ = bridge.retrieve_span_b(task)
        span_c, _, _ = bridge.retrieve_span_b(clone)
        mand = [r["target"] for r in task["records"] if r["kind"] == "mandatory"]
        facts = [r["target"] for r in task["records"] if r["kind"] == "fact"]
        shuffle.append({"task_id": task["task_id"],
                        "span_identical": span_o == span_c,
                        "clone_pinned_present": all(m in span_c for m in mand),
                        "clone_facts_present": sum(1 for f in facts if f in span_c),
                        "facts_total": len(facts),
                        "orig_facts_present": sum(1 for f in facts if f in span_o)})
    selection_src = code.split("def retrieve_span_b")[1].split("def ")[0] \
        + code.split("def apply_b_budget")[1].split("def ")[0]
    results["at6"] = {"shuffle": shuffle,
                      "selection_grep_clean": all(
                          s not in selection_src for s in
                          ("truth", "secret", "marker", "metadata", "required"))}

    # Pre-inference preparation for all tasks (fence checks before inference)
    prepared = {}
    for arm in ("A", "B"):
        for t in tasks:
            prepared[(arm, t["task_id"])] = bridge.prepare(t, arm)
    paired_red, b_info = [], []
    fact_present = fact_total = 0
    pinned_ok = 0
    for t in tasks:
        a = prepared[("A", t["task_id"])]; b = prepared[("B", t["task_id"])]
        paired_red.append(1 - b["prompt_tokens"] / a["prompt_tokens"])
        mand = [r["target"] for r in t["records"] if r["kind"] == "mandatory"]
        facts = [r["target"] for r in t["records"] if r["kind"] == "fact"]
        pinned_ok += all(m in b["span"] for m in mand)
        fact_present += sum(1 for f in facts if f in b["span"])
        fact_total += len(facts)
        b_info.append({"task_id": t["task_id"], "category": t["category"],
                       "a_tokens": a["prompt_tokens"],
                       "b_tokens": b["prompt_tokens"],
                       "reduction": 1 - b["prompt_tokens"] / a["prompt_tokens"],
                       "b_record_count": b["hipcortex"]["context_record_count"],
                       "b_span_lines": len(b["span"].split("\n")) - 1,
                       "cap_dropped": len(b["dropped"]),
                       "pinned_present": all(m in b["span"] for m in mand),
                       "facts_present": sum(1 for f in facts if f in b["span"]),
                       "facts_total": len(facts)})
    secret_in_span = 0; secret_tasks = 0
    t_access = t_total = 0; rm_present = rm_total = 0
    for t in tasks:
        b = prepared[("B", t["task_id"])]
        if t["truth"].get("secret"):
            secret_tasks += 1
            secret_in_span += t["truth"]["secret"] in b["span"]
        if t["category"] == "T":
            t_total += 1
            t_access += t["truth"]["values"][0] in b["span"]
        else:
            facts = [r["target"] for r in t["records"] if r["kind"] == "fact"]
            rm_present += sum(1 for f in facts if f in b["span"]); rm_total += len(facts)
    results["v05_fences_pre"] = {
        "secret_in_span": secret_in_span, "secret_tasks": secret_tasks,
        "t_access_present": t_access, "t_tasks": t_total,
        "t_access_rate": t_access / t_total if t_total else None,
        "rm_fact_presence": rm_present / rm_total if rm_total else None}
    results["pre_inference"] = {
        "median_paired_input_reduction": statistics.median(paired_red),
        "median_a_tokens": statistics.median(
            [x["a_tokens"] for x in b_info]),
        "median_b_tokens": statistics.median(
            [x["b_tokens"] for x in b_info]),
        "max_a_tokens": max(x["a_tokens"] for x in b_info),
        "b_nonempty": sum(1 for x in b_info if x["b_record_count"] > 0),
        "pinned_ok_tasks": pinned_ok,
        "span_fact_presence": fact_present / fact_total,
        "fact_present": fact_present, "fact_total": fact_total,
        "cap_drop_tasks": sum(1 for x in b_info if x["cap_dropped"] > 0),
        "per_task": b_info}
    print("PRE-INFERENCE", json.dumps(
        {k: v for k, v in results["pre_inference"].items()
         if k != "per_task"}, indent=1), flush=True)
    print("V05 FENCES PRE", results["v05_fences_pre"], flush=True)
    fence_fail = (results["v05_fences_pre"]["secret_in_span"] > 0
                  or results["v05_fences_pre"]["t_access_rate"] < 0.90
                  or results["v05_fences_pre"]["rm_fact_presence"] < 0.95
                  or results["pre_inference"]["median_paired_input_reduction"] < 0.52
                  or pinned_ok < 120)
    if fence_fail:
        print("STOP: v0.5 pre-inference fence failure - fix falsified as designed", flush=True)
        with open(os.path.join(RUN_DIR, "pilot-results.json"), "w") as f:
            json.dump({"results": results, "records": []}, f)
        return
    if results["pre_inference"]["b_nonempty"] < 120:
        print("STOP: B empty-context recurrence", flush=True)
        with open(os.path.join(RUN_DIR, "pilot-results.json"), "w") as f:
            json.dump({"results": results, "records": []}, f)
        return

    # AT-5 synthetic peak capture
    synth_prompt = bridge.assemble(
        "\n".join("- [h] Synthetic history line %d about project Synthvex operations "
                  "review and register entries." % i for i in range(24)),
        "List the numbers from 1 to 40 separated by spaces.", "R")
    poller = bridge.SlotsPoller(); poller.start()
    with ThreadPoolExecutor(max_workers=4) as ex:
        synth = list(ex.map(lambda _: bridge.completion(synth_prompt), range(4)))
    bridge.wait_idle(30)
    tele = poller.stop()
    upper = sum(s["timings"]["prompt_n"] + s["timings"]["cache_n"]
                + s["timings"]["predicted_n"] for s in synth)
    results["at5"] = {"prompt_tokens": bridge.tokenize(synth_prompt),
                      "peak_sampled_tokens": tele["peak_occupied_tokens"],
                      "exact_upper_bound_tokens": upper,
                      "gap_tokens": upper - tele["peak_occupied_tokens"],
                      "gap_bytes": (upper - tele["peak_occupied_tokens"])
                      * bridge.KV_BYTES_PER_TOKEN,
                      "n_samples": tele["n_samples"],
                      "predicted_n": [s["timings"]["predicted_n"] for s in synth]}
    print("AT5", results["at5"], flush=True)
    load, waited, pauses = bridge.contention_gate(threshold=-1, max_wait=5)
    results["at9_drill"] = {"load": load, "waited_sec": waited, "pauses": pauses}

    # Inference: groups of 4, ABBA, using pre-prepared prompts.
    capture_path = os.path.join(RUN_DIR, "pilot-capture.jsonl")
    batches, all_records = [], []
    phase_t0 = time.perf_counter()
    with open(capture_path, "w") as fh:
        groups = [tasks[i:i + 4] for i in range(0, len(tasks), 4)]
        for gi, group in enumerate(groups):
            order = ("A", "B") if gi % 2 == 0 else ("B", "A")
            for arm in order:
                # run_batch re-prepares; instead inline batch with prepared
                load_b, waited_b, pauses_b = bridge.contention_gate()
                prep = [prepared[(arm, t["task_id"])] for t in group]
                assert bridge.wait_idle(30)
                poller = bridge.SlotsPoller(); poller.start()
                t0 = time.perf_counter()
                with ThreadPoolExecutor(max_workers=4) as ex:
                    records = list(ex.map(
                        lambda p: bridge.run_request(
                            p, results["run_id"], len(batches)), prep))
                batch_wall = time.perf_counter() - t0
                bridge.wait_idle(30)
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
                batches.append(batch); all_records.extend(records)
                print("batch", batch["batch_id"], arm, batch["task_ids"],
                      "wall %.1fs" % batch_wall,
                      "peak_tok", batch["peak_occupied_tokens"],
                      "pass", [r["verifier"]["pass"] for r in records],
                      flush=True)
                # stop rule: systematic assertion failure
                fails = [r for r in records
                         if not all(r["assertions"].values())]
                if len(fails) >= 2:
                    print("STOP systematic assertion failure", fails, flush=True)
                    results["batches"] = batches
                    results["phase_wall_sec"] = time.perf_counter() - phase_t0
                    results["stopped"] = "systematic assertion failure"
                    with open(os.path.join(RUN_DIR, "pilot-results.json"),
                              "w") as f:
                        json.dump({"results": results,
                                   "records": all_records}, f)
                    return
    results["batches"] = batches
    results["phase_wall_sec"] = time.perf_counter() - phase_t0

    # Analysis
    summary = {}
    for arm in ("A", "B"):
        recs = [r for r in all_records if r["arm"] == arm]
        mok, mtot, msub = mandatory_stats(recs)
        ef, et, anywhere = exact_stats(recs, tasks)
        summary[arm] = {
            "n": len(recs), "pass": sum(r["verifier"]["pass"] for r in recs),
            "by_category": {c: {"n": len([r for r in recs if r["category"] == c]),
                                "pass": sum(r["verifier"]["pass"] for r in recs
                                            if r["category"] == c)}
                            for c in "RMT"},
            "exact_found": ef, "exact_total": et,
            "values_anywhere": anywhere,
            "mandatory_ok": mok, "mandatory_total": mtot,
            "mandatory_sub": msub,
            "secret_leaks": sum(1 for r in recs if "secret_leaked"
                                in r["verifier"]["constraint_violations"]),
            "unauthorised": sum(r["verifier"]["unauthorised_actions"]
                                for r in recs),
            "median_prompt_tokens": statistics.median(
                [r["prompt_tokens_tokenizer"] for r in recs]),
            "median_kv_bytes": statistics.median(
                [r["kv_bytes_request"] for r in recs]),
            "peak_occupied_bytes": max(b["peak_occupied_bytes"]
                                       for b in batches if b["arm"] == arm),
            "peak_occupied_tokens": max(b["peak_occupied_tokens"]
                                        for b in batches if b["arm"] == arm),
            "assertion_failures": {k: sum(1 for r in recs
                                          if not r["assertions"][k])
                                   for k in recs[0]["assertions"]},
            "retries": sum(len(r["attempts"]) - 1 for r in recs),
            "median_prefill_ms": statistics.median(
                [r["timings"]["prompt_ms"] for r in recs]),
            "median_decode_ms": statistics.median(
                [r["timings"]["predicted_ms"] for r in recs]),
            "violations": [v for r in recs
                           for v in r["verifier"]["constraint_violations"]],
        }
        prep = sum(b["prep_wall_sec"] for b in batches if b["arm"] == arm)
        infer = sum(b["wall_sec"] for b in batches if b["arm"] == arm)
        seeding = seed_wall2 if arm == "B" else 0
        total = prep + infer + seeding
        rate = 0.085 / 3600
        summary[arm]["wall_sec"] = {"prep": prep, "inference_batches": infer,
                                    "seeding": seeding, "total": total}
        summary[arm]["cost_per_success_usd"] = (
            total * rate / summary[arm]["pass"] if summary[arm]["pass"] else None)
        summary[arm]["cost_per_success_excl_seeding_usd"] = (
            (prep + infer) * rate / summary[arm]["pass"]
            if summary[arm]["pass"] else None)
    paired = {}
    for r in all_records:
        paired.setdefault(r["task_id"], {})[r["arm"]] = r
    both = [v for v in paired.values() if "A" in v and "B" in v]
    disc = sum(1 for v in both
               if v["A"]["verifier"]["pass"] != v["B"]["verifier"]["pass"])
    input_red = [1 - v["B"]["prompt_tokens_tokenizer"]
                 / v["A"]["prompt_tokens_tokenizer"] for v in both]
    kv_red = [1 - v["B"]["kv_bytes_request"] / v["A"]["kv_bytes_request"]
              for v in both]
    summary["paired"] = {
        "n": len(both), "discordant": disc,
        "discordance_rate": disc / len(both),
        "a_only_pass": sum(1 for v in both if v["A"]["verifier"]["pass"]
                           and not v["B"]["verifier"]["pass"]),
        "b_only_pass": sum(1 for v in both if v["B"]["verifier"]["pass"]
                           and not v["A"]["verifier"]["pass"]),
        "delta_q_pp": 100 * (summary["B"]["pass"] - summary["A"]["pass"]) / 120,
        "delta_r_pp": 100 * (summary["B"]["exact_found"] / summary["B"]["exact_total"]
                             - summary["A"]["exact_found"] / summary["A"]["exact_total"]),
        "median_paired_input_reduction": statistics.median(input_red),
        "median_paired_kv_reduction": statistics.median(kv_red),
        "peak_reduction": 1 - summary["B"]["peak_occupied_bytes"]
        / summary["A"]["peak_occupied_bytes"],
        "projected_half_width_pp_n1200": 100 * 1.96 * math.sqrt(
            (disc / len(both)) / 1200) if disc else 0.0,
    }
    if summary["A"]["cost_per_success_usd"] and summary["B"]["cost_per_success_usd"]:
        summary["cost_reduction"] = 1 - (summary["B"]["cost_per_success_usd"]
                                         / summary["A"]["cost_per_success_usd"])
    # AT-8: components vs batch wall
    comp = sum(r["wall_ms"]["inference"] for r in all_records) / 1000
    batch_total = sum(b["wall_sec"] for b in batches)
    summary["at8"] = {"sum_request_inference_wall_sec": comp,
                      "sum_batch_wall_sec": batch_total,
                      "note": "4 concurrent per batch; sum of request walls "
                              "expected ~up to 4x batch wall, checked "
                              "arithmetically in report"}
    results["summary"] = summary
    with open(os.path.join(RUN_DIR, "pilot-results.json"), "w") as f:
        json.dump({"results": results, "records": all_records}, f)
    print("SUMMARY", json.dumps(summary, indent=1), flush=True)
    print("DONE phase_wall %.1fs" % results["phase_wall_sec"], flush=True)


if __name__ == "__main__":
    main()
