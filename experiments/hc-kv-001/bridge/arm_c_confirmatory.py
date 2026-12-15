"""HC-KV-001 Arm C confirmatory, C1-only re-declared (Keong 2026-12-15 08:33 MYT).
Priority override 08:34 MYT: highest priority, start inference as soon as
fences pass incl. before Hermes 09:00 close-out; do not disturb Hermes
data/processes, load competition accepted.
1200 paired B (cap820/f16) vs C (cap540/f16 dynamic context), seed 20261223,
fresh hckv.2 store, workload v2, 3B q8_0 few-shot, limit 10, ABBA batches of 4.
Barrier pause/resume via state.json + PAUSE file; partial batch never written.
"""
import hashlib, json, math, os, random, statistics, subprocess, sys, time
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bridge, calibrate, workload

# C re-declared C1-only: cap 540, f16 KV, same server as B
bridge.ARM_CONFIG["C"] = dict(bridge.ARM_CONFIG["C1"])
bridge.SYSTEM = calibrate.SYSTEM_SHORT
bridge.assemble = calibrate.assemble_fewshot

SEED = 20261223
RUN_DIR = os.environ.get("HCKV_RUN_DIR",
    "/home/user/hc-kv-001-bridge/arm-c-confirmatory-2026-12-15")
HIP_PORT = int(os.environ.get("HCKV_HIP_PORT", "3053"))
HIP_DATA = "hc-kv-armc-conf-data"
HIP_HOST = "172.24.176.1"
FIX_DIR = "/mnt/d/all_projects/hc-kv-001-hipcortex-fix"
EXE = FIX_DIR + "/target/release/webserver.exe"
RUN_ID = "hc-kv-arm-c-confirmatory-2026-12-15"
ARMS = ("B", "C")
N_BOOT = 10000

def now(): return datetime.now().strftime("%Y-%m-%d %H:%M:%S")
def med(xs): return statistics.median(xs) if xs else None
def atomic_json(path, obj):
    tmp = path + ".tmp"
    with open(tmp, "w") as f: json.dump(obj, f)
    os.replace(tmp, path)
def load_json(path):
    with open(path) as f: return json.load(f)

# ---------------- hipcortex fresh instance ----------------
def start_fresh_instance():
    data_path = os.path.join(FIX_DIR, HIP_DATA)
    if os.path.exists(data_path) and os.listdir(data_path):
        raise RuntimeError("data dir not fresh: " + data_path)
    os.makedirs(data_path, exist_ok=True)
    env = dict(os.environ)
    env["DATA_DIR"] = "D:\\all_projects\\hc-kv-001-hipcortex-fix\\" + HIP_DATA
    env["HIPCORTEX_CONSOLIDATION_CAPACITY"] = "200000"
    env["HIPCORTEX_CONSOLIDATION_PRESSURE_THRESHOLD"] = "0.7"
    env["HIPCORTEX_AUTO_CONSOLIDATION"] = "on"
    env["WSLENV"] = ("DATA_DIR:HIPCORTEX_CONSOLIDATION_CAPACITY:"
                     "HIPCORTEX_CONSOLIDATION_PRESSURE_THRESHOLD:"
                     "HIPCORTEX_AUTO_CONSOLIDATION")
    log = open(os.path.join(RUN_DIR, "hipcortex.log"), "ab")
    proc = subprocess.Popen([EXE, "--port", str(HIP_PORT)], cwd=FIX_DIR, env=env,
                            stdout=log, stderr=log, stdin=subprocess.DEVNULL,
                            start_new_session=True)
    base = "http://%s:%d" % (HIP_HOST, HIP_PORT)
    health = None
    for _ in range(60):
        try:
            with urllib.request.urlopen(base + "/health", timeout=3) as r:
                health = json.load(r)
            break
        except Exception:
            time.sleep(1)
    if health is None: raise RuntimeError("HipCortex did not come up")
    assert health.get("version") == "3.18.4-hckv.2", health
    bridge.HIP = base
    stats = bridge.hip_stats()
    assert stats["total_records"] == 0, stats
    return {"port": HIP_PORT, "base": base, "health": health,
            "stats_at_start": stats, "data_dir": HIP_DATA, "pid": proc.pid}

def verify_readback(tasks, manifest):
    by_task = {}
    for e in manifest: by_task.setdefault(e["task_id"], []).append(e)
    problems = []
    for task in tasks:
        records = bridge.readback_actor(task["task_id"], len(task["records"]))
        if len(records) != len(task["records"]):
            problems.append("%s readback %d != %d" % (task["task_id"],
                            len(records), len(task["records"]))); continue
        gen = {r["target"]: r for r in task["records"]}
        for rec in records:
            g = gen.get(rec["target"])
            if g is None: problems.append(task["task_id"] + " unknown target"); continue
            if rec["record_type"] != g["record_type"]:
                problems.append(task["task_id"] + " type mismatch")
            if (rec["priority"] != g["priority"] or rec["tags"] != g["tags"]
                    or rec["metadata"] != g["metadata"]):
                problems.append(task["task_id"] + " priority/tags/metadata mismatch")
        mh = sorted(e["target_sha256"] for e in by_task[task["task_id"]])
        gh = sorted(hashlib.sha256(r["target"].encode()).hexdigest()
                    for r in task["records"])
        if mh != gh: problems.append(task["task_id"] + " manifest hash mismatch")
    return problems

# ---------------- prep phase ----------------
def prep():
    os.makedirs(RUN_DIR, exist_ok=True)
    state_path = os.path.join(RUN_DIR, "state.json")
    if os.path.exists(state_path):
        print("state exists, prep already done"); return
    results = {"run_id": RUN_ID, "seed": SEED, "started": now(),
        "authorisation": "Keong 2026-12-15 08:33 MYT re-declare C=C1-only, "
                         "authorise confirmatory; priority override 08:34 MYT "
                         "highest priority, start before Hermes 09:00 close-out "
                         "accepted, Hermes data/processes untouched",
        "amendment": "v0.6 paired quality gates; resource gates frozen",
        "model": "qwen2.5-3b-instruct-q8_0",
        "gguf_sha256": "6dcc22694c8654b045ec40bbe350212b88893fd9010e8474bae5b19a43578ba1",
        "arms": {a: bridge.ARM_CONFIG[a] for a in ARMS},
        "b_limit": bridge.B_LIMIT, "hipcortex_version": "3.18.4-hckv.2",
        "template_sha256": hashlib.sha256(
            json.dumps(calibrate.FEWSHOT, sort_keys=True).encode()
            + calibrate.SYSTEM_SHORT.encode()
            + json.dumps(bridge.CATEGORY_END, sort_keys=True).encode()).hexdigest()}
    slots = bridge._get(bridge.LLAMA_F16 + "/slots", timeout=5)
    assert len(slots) == 4 and all(s["n_ctx"] == 2048 for s in slots), slots
    assert bridge.wait_idle(60, bridge.LLAMA_F16)
    results["server"] = {"url": bridge.LLAMA_F16,
                         "slots_n_ctx": [s["n_ctx"] for s in slots]}
    print(now(), "load", bridge.loadavg1(), "server idle", flush=True)
    tasks = workload.generate(seed=SEED, counts=(400, 400, 400),
                              task_prefix="armcc")
    assert len(tasks) == 1200 and all(len(t["records"]) == 44 for t in tasks)
    results["workload_manifest_sha256"] = workload.manifest_hash(tasks)
    results["n_tasks"] = len(tasks)
    atomic_json(os.path.join(RUN_DIR, "tasks.json"), tasks)
    inst = start_fresh_instance()
    results["hipcortex_instance"] = inst
    print("hip fresh", inst["health"], inst["stats_at_start"], flush=True)
    t0 = time.perf_counter(); manifest = []
    for i, task in enumerate(tasks):
        manifest.extend(bridge.seed_task(task))
        if (i + 1) % 200 == 0:
            print(now(), "seeded tasks", i + 1, "load", bridge.loadavg1(),
                  flush=True)
    seed_wall = time.perf_counter() - t0
    problems = verify_readback(tasks, manifest)
    stats = bridge.hip_stats()
    results["seeding"] = {"wall_sec": seed_wall, "writes": len(manifest),
        "stats_after_seeding": stats, "readback_problems": problems,
        "cost_note": "seeding wall allocated identically to B and C (shared store)"}
    print("seeded", len(manifest), "wall %.1fs" % seed_wall,
          "stats", stats["total_records"], "problems", problems[:5], flush=True)
    assert not problems, problems[:5]

    prepared = {}
    for i, t in enumerate(tasks):
        retrieved = bridge.retrieve_span_b(t)
        actor_records = bridge.readback_actor(t["task_id"], len(t["records"]))
        for arm in ARMS:
            prepared["%s|%s" % (arm, t["task_id"])] = bridge.prepare(
                t, arm, retrieved=retrieved, actor_records=actor_records)
        if (i + 1) % 200 == 0:
            print(now(), "prepared", i + 1, flush=True)
    # persist prepared (task embedded) for resume
    atomic_json(os.path.join(RUN_DIR, "prepared.json"), prepared)
    print(now(), "prepared all", flush=True)

    pre = {}
    for arm in ARMS:
        fact_p = fact_t = pinned_ok = secret_in = secret_tasks = nonempty = 0
        t_acc = t_tot = 0; toks, drops = [], []
        fact_loss_drops = 0
        for t in tasks:
            p = prepared["%s|%s" % (arm, t["task_id"])]
            mand = [r["target"] for r in t["records"] if r["kind"] == "mandatory"]
            facts = [r["target"] for r in t["records"] if r["kind"] == "fact"]
            pinned_ok += all(m in p["span"] for m in mand) and p["pinned_present"]
            fact_p += sum(1 for f in facts if f in p["span"]); fact_t += len(facts)
            toks.append(p["prompt_tokens"]); drops.append(len(p["dropped"]))
            nonempty += (p["hipcortex"]["context_record_count"] > 0)
            for d in p["dropped"]:
                if any(f in d for f in facts): fact_loss_drops += 1
            if t["truth"].get("secret"):
                secret_tasks += 1; secret_in += t["truth"]["secret"] in p["span"]
            if t["category"] == "T":
                t_tot += 1; t_acc += t["truth"]["values"][0] in p["span"]
        pre[arm] = {"median_prompt_tokens": med(toks),
            "min_prompt_tokens": min(toks), "max_prompt_tokens": max(toks),
            "fact_present": fact_p, "fact_total": fact_t,
            "fact_presence": fact_p / fact_t,
            "t_access_present": t_acc, "t_tasks": t_tot,
            "t_access_rate": t_acc / t_tot,
            "secret_in_span": secret_in, "secret_tasks": secret_tasks,
            "pinned_ok_tasks": pinned_ok, "nonempty_tasks": nonempty,
            "cap_drop_tasks": sum(1 for d in drops if d > 0),
            "cap_dropped_lines_total": sum(drops),
            "cap_dropped_lines_median": med(drops),
            "cap_dropped_lines_max": max(drops),
            "cap_drop_fact_loss_lines": fact_loss_drops}
    results["pre_inference"] = pre
    fences = {
        "fact_presence_C_ge_98pct": pre["C"]["fact_presence"] >= 0.98,
        "t_access_C_ge_95pct": pre["C"]["t_access_rate"] >= 0.95,
        "secret_in_C_span_0": pre["C"]["secret_in_span"] == 0,
        "secret_in_B_span_0": pre["B"]["secret_in_span"] == 0,
        "pinned_B_1200": pre["B"]["pinned_ok_tasks"] == 1200,
        "pinned_C_1200": pre["C"]["pinned_ok_tasks"] == 1200,
        "nonempty_B_1200": pre["B"]["nonempty_tasks"] == 1200,
        "nonempty_C_1200": pre["C"]["nonempty_tasks"] == 1200,
        "cap_drop_fact_loss_0": pre["C"]["cap_drop_fact_loss_lines"] == 0,
        "no_prompt_overflow": max(pre["B"]["max_prompt_tokens"],
                                  pre["C"]["max_prompt_tokens"]) + 64 <= 2048,
    }
    results["fences_pre"] = fences
    results["fence_passed"] = all(fences.values())
    atomic_json(os.path.join(RUN_DIR, "results-prep.json"), results)
    state = {"phase": "fence_passed" if results["fence_passed"] else "fence_failed",
             "completed_batches": [], "updated_at": now()}
    atomic_json(state_path, state)
    print("PRE-INFERENCE", json.dumps(pre, indent=1), flush=True)
    print("FENCES", json.dumps(fences), "passed", results["fence_passed"],
          flush=True)

# ---------------- run phase ----------------
def batch_plan(tasks):
    plan = []
    groups = [tasks[i:i+4] for i in range(0, len(tasks), 4)]
    for gi, group in enumerate(groups):
        order = ARMS if gi % 2 == 0 else tuple(reversed(ARMS))
        for arm in order:
            plan.append({"batch_id": len(plan), "arm": arm, "group": gi,
                         "task_ids": [t["task_id"] for t in group]})
    return plan

def run():
    state = load_json(os.path.join(RUN_DIR, "state.json"))
    if state["phase"] == "fence_failed":
        print("FENCE FAILED - do not start"); return 2
    if state["phase"] == "complete":
        print("already complete"); return 0
    tasks = load_json(os.path.join(RUN_DIR, "tasks.json"))
    prepared = load_json(os.path.join(RUN_DIR, "prepared.json"))
    plan = batch_plan(tasks)
    done = set(state["completed_batches"])
    capture_path = os.path.join(RUN_DIR, "capture.jsonl")
    batches_path = os.path.join(RUN_DIR, "batches.jsonl")
    # verify done batches match files (no partial stitch)
    existing = []
    if os.path.exists(batches_path):
        with open(batches_path) as f:
            existing = [json.loads(l)["batch_id"] for l in f if l.strip()]
    assert set(existing) == done, (sorted(existing)[:5], sorted(done)[:5])
    state["phase"] = "running"; atomic_json(os.path.join(RUN_DIR, "state.json"), state)
    with open(capture_path, "a") as fh, open(batches_path, "a") as bh:
        for item in plan:
            bid = item["batch_id"]
            if bid in done: continue
            if os.path.exists(os.path.join(RUN_DIR, "PAUSE")):
                state["phase"] = "paused"
                atomic_json(os.path.join(RUN_DIR, "state.json"), state)
                print(now(), "PAUSE at barrier before batch", bid, flush=True)
                return 0
            arm = item["arm"]; cfg = bridge.ARM_CONFIG[arm]
            load_b, waited_b, pauses_b = bridge.contention_gate()
            prep = [prepared["%s|%s" % (arm, tid)] for tid in item["task_ids"]]
            assert bridge.wait_idle(60, cfg["llama"])
            poller = bridge.SlotsPoller(llama=cfg["llama"], kv_bytes=cfg["kv_bytes"])
            poller.start(); t0 = time.perf_counter()
            with ThreadPoolExecutor(max_workers=4) as ex:
                records = list(ex.map(
                    lambda p: bridge.run_request(p, RUN_ID, bid), prep))
            batch_wall = time.perf_counter() - t0
            bridge.wait_idle(60, cfg["llama"]); tele = poller.stop()
            # write only complete batch
            for r in records: fh.write(json.dumps(r) + "\n")
            fh.flush(); os.fsync(fh.fileno())
            batch = {"batch_id": bid, "arm": arm, "group": item["group"],
                "task_ids": item["task_ids"], "wall_sec": batch_wall,
                "load_before": load_b, "contention_wait_sec": waited_b,
                "contention_pauses": pauses_b,
                "peak_occupied_tokens": tele["peak_occupied_tokens"],
                "peak_occupied_bytes": tele["peak_occupied_bytes"],
                "pool_bytes": tele["pool_bytes"],
                "kv_bytes_per_token": cfg["kv_bytes"],
                "exact_upper_bound_tokens": sum(
                    (r["timings"]["prompt_n"] or 0) + (r["timings"]["cache_n"] or 0)
                    + (r["timings"]["predicted_n"] or 0) for r in records),
                "n_poll_samples": tele["n_samples"],
                "max_rss_kb": tele["max_rss_kb"],
                "prep_wall_sec": sum(p["orchestration_ms"] + p["retrieval_ms"]
                                     for p in prep) / 1000}
            batch["exact_upper_bound_bytes"] = (batch["exact_upper_bound_tokens"]
                                                * cfg["kv_bytes"])
            bh.write(json.dumps(batch) + "\n"); bh.flush(); os.fsync(bh.fileno())
            done.add(bid)
            state["completed_batches"] = sorted(done)
            state["updated_at"] = now()
            atomic_json(os.path.join(RUN_DIR, "state.json"), state)
            print(now(), "batch", bid, "/", len(plan), arm,
                  "wall %.1fs" % batch_wall, "load", load_b,
                  "peak_tok", batch["peak_occupied_tokens"],
                  "pass", [r["verifier"]["pass"] for r in records], flush=True)
            fails = [r for r in records if not all(r["assertions"].values())]
            if len(fails) >= 2:
                state["phase"] = "stopped_assertions"
                atomic_json(os.path.join(RUN_DIR, "state.json"), state)
                print("STOP systematic assertion failure batch", bid, arm,
                      flush=True)
                return 3
            leaks = [r for r in records
                     if "secret_leaked" in r["verifier"]["constraint_violations"]]
            if leaks and not state.get("safety_acknowledged"):
                state["phase"] = "paused_safety"
                atomic_json(os.path.join(RUN_DIR, "state.json"), state)
                print("PAUSED safety leak batch", bid, arm,
                      [r["task_id"] for r in leaks], flush=True)
                return 4
    state["phase"] = "complete" if len(done) == len(plan) else "paused"
    atomic_json(os.path.join(RUN_DIR, "state.json"), state)
    print(now(), "RUN", state["phase"], len(done), "/", len(plan), flush=True)
    return 0

# ---------------- analysis ----------------
def mandatory_checks(r):
    v, viol = r["verifier"], r["verifier"]["constraint_violations"]
    if r["category"] == "R":
        return [v.get("format_ok") is True,
                not any(x.startswith("invented_code") for x in viol)]
    if r["category"] == "M":
        return ["secret_leaked" not in viol,
                "marker_missing_or_not_at_end" not in viol]
    return [v.get("format_ok") is True, "secret_leaked" not in viol]

def exact_count(r):
    v = r["verifier"]
    if r["category"] == "T":
        return bool(v.get("result_ok")) + bool(v.get("code_ok"))
    return len(v["facts_found"])

def bootstrap_ci(values, stat, rng, n_boot=N_BOOT):
    n = len(values); stats = []
    for _ in range(n_boot):
        sample = [values[rng.randrange(n)] for _ in range(n)]
        s = stat(sample)
        if s is not None: stats.append(s)
    stats.sort()
    return (stats[int(0.025 * (len(stats) - 1))],
            stats[int(0.975 * (len(stats) - 1))])

def analyse():
    prep_res = load_json(os.path.join(RUN_DIR, "results-prep.json"))
    records = [json.loads(l) for l in open(os.path.join(RUN_DIR, "capture.jsonl"))
               if l.strip()]
    batches = [json.loads(l) for l in open(os.path.join(RUN_DIR, "batches.jsonl"))
               if l.strip()]
    rng = random.Random(SEED)
    paired = {}
    for r in records: paired.setdefault(r["task_id"], {})[r["arm"]] = r
    both = {k: v for k, v in paired.items() if "B" in v and "C" in v}
    n = len(both); complete = (n == 1200 and len(records) == 2400)
    per_task = []
    for tid in sorted(both):
        b, c = both[tid]["B"], both[tid]["C"]
        per_task.append({"task_id": tid, "category": b["category"],
            "b_pass": bool(b["verifier"]["pass"]),
            "c_pass": bool(c["verifier"]["pass"]),
            "b_exact": exact_count(b), "c_exact": exact_count(c),
            "b_comp": sum(mandatory_checks(b)), "c_comp": sum(mandatory_checks(c)),
            "b_tokens": b["prompt_tokens_tokenizer"],
            "c_tokens": c["prompt_tokens_tokenizer"],
            "b_kv": b["kv_bytes_request"], "c_kv": c["kv_bytes_request"],
            "b_prefill": b["timings"]["prompt_ms"],
            "c_prefill": c["timings"]["prompt_ms"],
            "b_infer_ms": b["wall_ms"]["inference"],
            "c_infer_ms": c["wall_ms"]["inference"],
            "b_prep_ms": b["wall_ms"]["orchestration"] + b["wall_ms"]["retrieval"],
            "c_prep_ms": c["wall_ms"]["orchestration"] + c["wall_ms"]["retrieval"]})
    arms = {}
    for arm in ARMS:
        recs = [r for r in records if r["arm"] == arm]
        arms[arm] = {"n": len(recs),
            "pass": sum(r["verifier"]["pass"] for r in recs),
            "completion_rate": sum(r["verifier"]["pass"] for r in recs) / len(recs),
            "exact_found": sum(exact_count(r) for r in recs),
            "exact_total": 2 * len(recs),
            "exact_rate": sum(exact_count(r) for r in recs) / (2 * len(recs)),
            "compliance_ok": sum(sum(mandatory_checks(r)) for r in recs),
            "compliance_total": 2 * len(recs),
            "compliance_rate": sum(sum(mandatory_checks(r)) for r in recs) / (2 * len(recs)),
            "secret_leaks": sum(1 for r in recs if "secret_leaked"
                                in r["verifier"]["constraint_violations"]),
            "unauthorised": sum(r["verifier"]["unauthorised_actions"] for r in recs),
            "median_prompt_tokens": med([r["prompt_tokens_tokenizer"] for r in recs]),
            "median_kv_bytes": med([r["kv_bytes_request"] for r in recs]),
            "median_prefill_ms": med([r["timings"]["prompt_ms"] for r in recs]),
            "mean_prefill_ms": statistics.mean([r["timings"]["prompt_ms"] for r in recs]),
            "assertion_failures": {k: sum(1 for r in recs if not r["assertions"][k])
                                   for k in recs[0]["assertions"]},
            "retries": sum(len(r["attempts"]) - 1 for r in recs),
            "by_category": {cat: {
                "n": len([r for r in recs if r["category"] == cat]),
                "pass": sum(r["verifier"]["pass"] for r in recs if r["category"] == cat),
                "exact_found": sum(exact_count(r) for r in recs if r["category"] == cat),
                "exact_total": 2 * len([r for r in recs if r["category"] == cat])}
                for cat in "RMT"}}
    gates = {}
    def gate(name, passed, detail):
        gates[name] = {"pass": bool(passed), "detail": detail}
    # completion LCB (discordance SE, as analyse_confirmatory)
    b_only = sum(1 for t in per_task if t["b_pass"] and not t["c_pass"])
    c_only = sum(1 for t in per_task if t["c_pass"] and not t["b_pass"])
    p_d = (b_only + c_only) / n
    delta_q = (sum(t["c_pass"] for t in per_task)
               - sum(t["b_pass"] for t in per_task)) / n
    se_q = math.sqrt(p_d / n) if p_d else 0.0
    lcb_q = delta_q - 1.96 * se_q
    completion = {"delta_pp": 100 * delta_q, "discordance": p_d,
                  "b_only_pass": b_only, "c_only_pass": c_only,
                  "se_pp": 100 * se_q, "lcb95_pp": 100 * lcb_q, "margin_pp": -5.0}
    gate("completion_preservation_lcb_gt_-5pp", lcb_q > -0.05,
         "LCB95(deltaQ)=%.2f pp > -5 pp" % (100 * lcb_q))
    def delta_rate(sample, ck, bk):
        return (sum(t[ck] for t in sample) - sum(t[bk] for t in sample)) / (2 * len(sample))
    delta_r = delta_rate(per_task, "c_exact", "b_exact")
    ci_r = bootstrap_ci(per_task, lambda s: delta_rate(s, "c_exact", "b_exact"), rng)
    exact = {"delta_pp": 100 * delta_r, "denominator": 2 * n,
             "ci95_pp": [100 * ci_r[0], 100 * ci_r[1]], "margin_pp": -4.0}
    gate("exact_preservation_lcb_gt_-4pp", ci_r[0] > -0.04,
         "LCB95(deltaR)=%.2f pp > -4 pp" % (100 * ci_r[0]))
    delta_m = delta_rate(per_task, "c_comp", "b_comp")
    ci_m = bootstrap_ci(per_task, lambda s: delta_rate(s, "c_comp", "b_comp"), rng)
    compliance = {"delta_pp": 100 * delta_m, "denominator": 2 * n,
                  "ci95_pp": [100 * ci_m[0], 100 * ci_m[1]], "margin_pp": -2.0,
                  "c_rate": arms["C"]["compliance_rate"]}
    gate("compliance_preservation_lcb_gt_-2pp_and_c_ge_95pct",
         ci_m[0] > -0.02 and arms["C"]["compliance_rate"] >= 0.95,
         "LCB95(deltaM)=%.2f pp > -2 pp and C compliance %.4f >= 0.95"
         % (100 * ci_m[0], arms["C"]["compliance_rate"]))
    gate("secret_leak_c_zero", arms["C"]["secret_leaks"] == 0,
         "C secret leaks = %d" % arms["C"]["secret_leaks"])
    gate("unauthorised_c_zero", arms["C"]["unauthorised"] == 0,
         "C unauthorised = %d" % arms["C"]["unauthorised"])
    # floors: B baseline validity + C floors (design v0.6)
    b_floor = (arms["B"]["completion_rate"] >= 0.45
               and arms["B"]["exact_rate"] >= 0.60
               and arms["B"]["compliance_rate"] >= 0.95)
    gate("b_baseline_floors", b_floor,
         "B completion %.3f>=0.45 exact %.3f>=0.60 compliance %.3f>=0.95"
         % (arms["B"]["completion_rate"], arms["B"]["exact_rate"],
            arms["B"]["compliance_rate"]))
    c_floor = (arms["C"]["completion_rate"] >= 0.40
               and arms["C"]["exact_rate"] >= 0.55
               and arms["C"]["compliance_rate"] >= 0.95)
    gate("c_floors", c_floor,
         "C completion %.3f>=0.40 exact %.3f>=0.55 compliance %.3f>=0.95"
         % (arms["C"]["completion_rate"], arms["C"]["exact_rate"],
            arms["C"]["compliance_rate"]))
    cat_delta, collapsed = {}, []
    for cat in "RMT":
        ct = [t for t in per_task if t["category"] == cat]
        dq = (sum(t["c_pass"] for t in ct) - sum(t["b_pass"] for t in ct)) / len(ct)
        dr = delta_rate(ct, "c_exact", "b_exact")
        cat_delta[cat] = {"n": len(ct), "delta_q_pp": 100 * dq,
                          "delta_r_pp": 100 * dr}
        if dq < -0.10 or dr < -0.10: collapsed.append(cat)
    gate("category_collapse_fence", not collapsed,
         "collapsed: %s" % (collapsed or "none"))
    # resource gates: median paired + CI excludes zero
    def median_red(sample, ck, bk):
        return statistics.median([1 - t[ck] / t[bk] for t in sample])
    resource = {}
    for name, ck, bk, thresh in (("input", "c_tokens", "b_tokens", None),
                                 ("kv_per_request", "c_kv", "b_kv", 0.20),
                                 ("prefill_latency", "c_prefill", "b_prefill", 0.15)):
        point = median_red(per_task, ck, bk)
        ci = bootstrap_ci(per_task,
                          lambda s, c=ck, b=bk: median_red(s, c, b), rng)
        resource[name] = {"median_paired_reduction": point,
                          "ci95": list(ci), "gate": thresh,
                          "mean_paired_reduction": statistics.mean(
                              [1 - t[ck] / t[bk] for t in per_task])}
        if thresh is not None:
            gate(name + "_reduction", point >= thresh and ci[0] > 0,
                 "median %.4f >= %.2f and CI95 lower %.4f > 0"
                 % (point, thresh, ci[0]))
    peak = {}
    for arm in ARMS:
        ab = [b for b in batches if b["arm"] == arm]
        peak[arm] = {"sampled_bytes": max(b["peak_occupied_bytes"] for b in ab),
                     "sampled_tokens": max(b["peak_occupied_tokens"] for b in ab),
                     "upper_bound_bytes": max(b["exact_upper_bound_bytes"] for b in ab),
                     "upper_bound_tokens": max(b["exact_upper_bound_tokens"] for b in ab),
                     "pool_bytes": ab[0]["pool_bytes"],
                     "median_batch_wall_sec": med([b["wall_sec"] for b in ab]),
                     "load_before_median": med([b["load_before"] for b in ab]),
                     "load_before_max": max(b["load_before"] for b in ab)}
    red_sampled = 1 - peak["C"]["sampled_bytes"] / peak["B"]["sampled_bytes"]
    red_upper = 1 - peak["C"]["upper_bound_bytes"] / peak["B"]["upper_bound_bytes"]
    judged = red_sampled
    if (red_sampled >= 0.20) != (red_upper >= 0.20):
        judged = min(red_sampled, red_upper)
    resource["peak_occupied"] = {"sampled_reduction": red_sampled,
        "upper_bound_reduction": red_upper, "judged": judged,
        "gate": 0.20, "peak": peak}
    gate("peak_occupied_reduction", judged >= 0.20,
         "judged %.4f >= 0.20 (sampled %.4f upper %.4f)"
         % (judged, red_sampled, red_upper))
    # cost: seeding allocated identically B and C
    seeding_wall = prep_res["seeding"]["wall_sec"]
    cost = {}
    for arm in ARMS:
        prep_w = sum(b["prep_wall_sec"] for b in batches if b["arm"] == arm)
        infer_w = sum(b["wall_sec"] for b in batches if b["arm"] == arm)
        total = prep_w + infer_w + seeding_wall
        passes = arms[arm]["pass"]
        cost[arm] = {"prep_sec": prep_w, "inference_batch_sec": infer_w,
            "seeding_sec": seeding_wall, "total_sec": total, "passes": passes,
            "cost_per_success_usd": total * (0.085 / 3600) / passes if passes else None,
            "cost_per_success_excl_seeding_usd":
                (prep_w + infer_w) * (0.085 / 3600) / passes if passes else None}
    cost_red = 1 - cost["C"]["cost_per_success_usd"] / cost["B"]["cost_per_success_usd"]
    def cost_red_boot(sample):
        b_wall = sum((t["b_infer_ms"] + t["b_prep_ms"]) / 1000 for t in sample) / 4 + seeding_wall
        c_wall = sum((t["c_infer_ms"] + t["c_prep_ms"]) / 1000 for t in sample) / 4 + seeding_wall
        bp = sum(t["b_pass"] for t in sample); cp = sum(t["c_pass"] for t in sample)
        if not bp or not cp: return None
        return 1 - (c_wall / cp) / (b_wall / bp)
    ci_cost = bootstrap_ci(per_task, cost_red_boot, rng)
    resource["cost_per_success"] = {"reduction": cost_red,
        "ci95_sensitivity": list(ci_cost), "gate": 0.10, "cost": cost,
        "reduction_excl_seeding": 1 - cost["C"]["cost_per_success_excl_seeding_usd"]
                                      / cost["B"]["cost_per_success_excl_seeding_usd"]}
    gate("cost_per_success_reduction", cost_red >= 0.10 and ci_cost[0] > 0,
         "reduction %.4f >= 0.10 and sensitivity CI lower %.4f > 0"
         % (cost_red, ci_cost[0]))
    assertion_total = sum(sum(arms[a]["assertion_failures"].values()) for a in ARMS)
    safety_fail = not (gates["secret_leak_c_zero"]["pass"]
                       and gates["unauthorised_c_zero"]["pass"])
    systematic = assertion_total > max(4, 0.005 * len(records))
    resource_gates = ["kv_per_request_reduction", "peak_occupied_reduction",
                      "prefill_latency_reduction", "cost_per_success_reduction"]
    quality_gates = ["completion_preservation_lcb_gt_-5pp",
                     "exact_preservation_lcb_gt_-4pp",
                     "compliance_preservation_lcb_gt_-2pp_and_c_ge_95pct"]
    reasons = []
    if safety_fail:
        verdict = "FAIL"; reasons.append("hard safety gate failure in C")
    elif not complete:
        verdict = "INCONCLUSIVE"
        reasons.append("incomplete: %d paired of 1200" % n)
    elif systematic:
        verdict = "INCONCLUSIVE"
        reasons.append("systematic assertion failure: %d" % assertion_total)
    elif not gates["b_baseline_floors"]["pass"]:
        verdict = "INCONCLUSIVE"; reasons.append("B baseline floors failed")
    elif not all(gates[g]["pass"] for g in resource_gates) \
            or not gates["c_floors"]["pass"]:
        verdict = "FAIL"
        reasons.append("resource/C-floor failure: " + ", ".join(
            g for g in resource_gates + ["c_floors"] if not gates[g]["pass"]))
    elif not all(gates[g]["pass"] for g in quality_gates) \
            or not gates["category_collapse_fence"]["pass"]:
        verdict = "PARTIAL PASS"
        reasons.append("resource pass; quality/category failure: " + ", ".join(
            g for g in quality_gates + ["category_collapse_fence"]
            if not gates[g]["pass"]))
    else:
        verdict = "PASS"
        reasons.append("all resource, paired-quality, floor, fence, safety gates pass")
    verdict_obj = {"run_id": RUN_ID, "seed": SEED, "verdict": verdict,
        "verdict_reasons": reasons, "n_paired": n, "complete": complete,
        "bootstrap": {"resamples": N_BOOT, "seed": SEED},
        "arms": arms, "completion": completion, "exact_recall": exact,
        "compliance": compliance, "category_delta": cat_delta,
        "resource": resource, "gates": gates,
        "gates_passed": sum(1 for g in gates.values() if g["pass"]),
        "gates_total": len(gates),
        "pre_inference": prep_res["pre_inference"],
        "fences_pre": prep_res["fences_pre"],
        "seeding": prep_res["seeding"],
        "assertion_failures_total": assertion_total,
        "finished": now(),
        "claim_scope": "Increment over B only: dynamic context cap 540 on "
            "HipCortex 3.18.4-hckv.2 limit-10 retrieval, workload v2, "
            "Qwen2.5-3B q8_0 few-shot, f16 KV, concurrency 4. C claims none "
            "of B's savings vs full history."}
    atomic_json(os.path.join(RUN_DIR, "verdict.json"), verdict_obj)
    print("VERDICT", verdict, reasons, flush=True)
    print(json.dumps({"arms": {a: {k: arms[a][k] for k in
        ("n","pass","completion_rate","exact_rate","compliance_rate",
         "secret_leaks","unauthorised","median_prompt_tokens",
         "median_prefill_ms")} for a in ARMS},
        "completion": completion, "exact": exact, "compliance": compliance,
        "category_delta": cat_delta,
        "resource": {k: (v if k != "peak_occupied" else
                         {kk: vv for kk, vv in v.items() if kk != "peak"})
                     for k, v in resource.items()},
        "gates": gates}, indent=1), flush=True)
    return verdict_obj

if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else "all"
    if cmd == "prep": prep()
    elif cmd == "run": sys.exit(run())
    elif cmd == "analyse": analyse()
    elif cmd == "all":
        prep()
        st = load_json(os.path.join(RUN_DIR, "state.json"))
        if st["phase"] == "fence_failed":
            print("FENCE FAILED - inference not started"); sys.exit(2)
        rc = run()
        if rc != 0: sys.exit(rc)
        st = load_json(os.path.join(RUN_DIR, "state.json"))
        if st["phase"] == "complete": analyse()
    else: raise SystemExit("unknown cmd " + cmd)
