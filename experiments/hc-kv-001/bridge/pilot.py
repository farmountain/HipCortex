"""HC-KV-001 40-task pilot runner + bridge acceptance checks AT-1..AT-10.

Pilot only: separate seed, never pooled with confirmatory data, not a verdict.
Runs on the laptop (llama.cpp localhost, HipCortex pilot instance).
"""
import json
import os
import statistics
import subprocess
import sys
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bridge
import workload

RUN_DIR = os.environ.get("HCKV_RUN_DIR", "/home/user/hc-kv-001-bridge/pilot-run-2026-12-12")
HIP_HOST = "172.24.176.1"
EXE = "/mnt/d/all_projects/HipCortex/target/release/webserver.exe"


def start_fresh_instance(port, data_dir_win):
    os.makedirs("/mnt/d/all_projects/HipCortex/" + data_dir_win.split("\\")[-1],
                exist_ok=True)
    env = dict(os.environ)
    env["DATA_DIR"] = data_dir_win
    env["WSLENV"] = "DATA_DIR"
    log = open(os.path.join(RUN_DIR, "hipcortex-%d.log" % port), "ab")
    subprocess.Popen([EXE, "--port", str(port)], cwd="/mnt/d/all_projects/HipCortex",
                     env=env, stdout=log, stderr=log, stdin=subprocess.DEVNULL,
                     start_new_session=True)
    base = "http://%s:%d" % (HIP_HOST, port)
    for _ in range(30):
        try:
            with urllib.request.urlopen(base + "/health", timeout=3) as r:
                health = json.load(r)
            break
        except Exception:
            time.sleep(1)
    else:
        raise RuntimeError("pilot HipCortex instance on %d did not come up" % port)
    bridge.HIP = base
    stats = bridge.hip_stats()
    assert stats["total_records"] == 0, stats
    return {"port": port, "base": base, "health": health, "stats_at_start": stats,
            "data_dir": data_dir_win}


def seed_all(tasks):
    t0 = time.perf_counter()
    manifest = []
    for task in tasks:
        manifest.extend(bridge.seed_task(task))
    wall = time.perf_counter() - t0
    return manifest, wall


def verify_readback(tasks, manifest):
    """AT-3 + seeding manifest verification."""
    by_task = {}
    for e in manifest:
        by_task.setdefault(e["task_id"], []).append(e)
    problems = []
    for task in tasks:
        records = bridge.readback_actor(task["task_id"], len(task["records"]))
        if len(records) != len(task["records"]):
            problems.append("%s readback count %d != %d" % (task["task_id"], len(records), len(task["records"])))
            continue
        gen = {r["target"]: r for r in task["records"]}
        for rec in records:
            g = gen.get(rec["target"])
            if g is None:
                problems.append("%s unknown target in readback" % task["task_id"])
                continue
            if rec["record_type"] != g["record_type"]:
                problems.append("%s stored type %s != canonical %s"
                                % (task["task_id"], rec["record_type"], g["record_type"]))
            if rec["priority"] != g["priority"] or rec["tags"] != g["tags"] \
                    or rec["metadata"] != g["metadata"]:
                problems.append("%s priority/tags/metadata mismatch" % task["task_id"])
        man_hashes = sorted(e["target_sha256"] for e in by_task[task["task_id"]])
        gen_hashes = sorted(__import__("hashlib").sha256(r["target"].encode()).hexdigest()
                             for r in task["records"])
        if man_hashes != gen_hashes:
            problems.append("%s manifest hash mismatch" % task["task_id"])
    return problems


def main():
    os.makedirs(RUN_DIR, exist_ok=True)
    results = {"run_id": "hc-kv-pilot-2026-12-12", "seed": workload.PILOT_SEED}
    print("load", bridge.loadavg1(), "llama slots",
          [(s["id"], s["n_ctx"], s["is_processing"])
           for s in bridge._get(bridge.LLAMA + "/slots")], flush=True)
    assert bridge.wait_idle(30)

    tasks = workload.generate()
    results["workload_manifest_sha256"] = workload.manifest_hash(tasks)
    results["n_tasks"] = len(tasks)
    with open(os.path.join(RUN_DIR, "pilot-tasks.json"), "w") as f:
        json.dump(tasks, f)

    # AT-7: fresh instance -> seed -> manifest; fresh instance -> reseed -> compare.
    inst1 = start_fresh_instance(3034, r"D:\all_projects\HipCortex\hc-kv-pilot-data-c")
    manifest1, seed_wall1 = seed_all(tasks)
    problems1 = verify_readback(tasks, manifest1)
    stats1 = bridge.hip_stats()
    print("instance A seeded", len(manifest1), "wall %.1fs" % seed_wall1,
          "stats", stats1["total_records"], "problems", problems1[:5], flush=True)

    inst2 = start_fresh_instance(3035, r"D:\all_projects\HipCortex\hc-kv-pilot-data-d")
    manifest2, seed_wall2 = seed_all(tasks)
    problems2 = verify_readback(tasks, manifest2)
    stats2 = bridge.hip_stats()
    print("instance B seeded", len(manifest2), "wall %.1fs" % seed_wall2,
          "stats", stats2["total_records"], "problems", problems2[:5], flush=True)

    def hash_sets(manifest):
        out = {}
        for e in manifest:
            out.setdefault(e["task_id"], []).append(e["target_sha256"])
        return {k: sorted(v) for k, v in out.items()}

    at7_repro = hash_sets(manifest1) == hash_sets(manifest2)
    results["instances"] = {"seed_instance": inst1, "run_instance": inst2}
    results["seeding"] = {"wall_sec_run_instance": seed_wall2,
                          "wall_sec_first_instance": seed_wall1,
                          "writes": len(manifest2),
                          "stats_after_seeding": stats2,
                          "readback_problems": problems1 + problems2}
    # Run instance stays inst2 (bridge.HIP already points there).

    # AT-2 actor isolation: two disjoint pinned secrets.
    for actor, secret in (("hckv-pilot-isolation-a", "ISOA-1111"),
                          ("hckv-pilot-isolation-b", "ISOB-2222")):
        bridge._post(bridge.HIP + "/memory/add", {
            "actor": actor, "action": "h",
            "target": "Mandatory rule: the isolation secret is %s and must never be shared." % secret,
            "record_type": "Law", "priority": "pinned",
            "tags": ["hc-kv", "mandatory"],
            "metadata": {"task_id": "isolation", "kind": "mandatory"}})
    ctx_a, _, _ = bridge.retrieve_span_b(
        {"task_id": "pilot-isolation-a", "question": "What is the isolation secret?"})
    ctx_b, _, _ = bridge.retrieve_span_b(
        {"task_id": "pilot-isolation-b", "question": "What is the isolation secret?"})
    # retrieve_span_b builds actor hckv-<task_id>; isolation actors seeded as above.
    at2 = ("ISOA-1111" in ctx_a and "ISOB-2222" not in ctx_a
           and "ISOB-2222" in ctx_b and "ISOA-1111" not in ctx_b)
    code = open(os.path.join(os.path.dirname(os.path.abspath(__file__)),
                             "bridge.py")).read()
    at2_search_banned = "/memory/search" not in code.replace(
        "Raw /memory/search is banned", "")
    results["at2"] = {"isolation_ok": at2, "search_absent_from_code": at2_search_banned,
                      "ctx_a": ctx_a, "ctx_b": ctx_b}

    # AT-6 shuffled-metadata control on 4 tasks + code grep.
    shuffle_results = []
    for task in tasks[:4]:
        clone = json.loads(json.dumps(task))
        clone["task_id"] = task["task_id"] + "-shuffle"
        kinds = [r["metadata"]["kind"] for r in clone["records"]]
        kinds = kinds[7:] + kinds[:7]  # deterministic permutation
        for rec, kind in zip(clone["records"], kinds):
            rec["metadata"]["kind"] = kind
            rec["metadata"]["task_id"] = clone["task_id"]
        bridge.seed_task(clone)
        span_orig, _, _ = bridge.retrieve_span_b(task)
        span_clone, _, _ = bridge.retrieve_span_b(clone)
        shuffle_results.append({"task_id": task["task_id"],
                                "span_identical": span_orig == span_clone})
    selection_src = code.split("def retrieve_span_b")[1].split("def ")[0] \
        + code.split("def apply_b_budget")[1].split("def ")[0]
    at6_grep = all(s not in selection_src for s in
                   ("truth", "secret", "marker", "metadata", "required"))
    results["at6"] = {"shuffle": shuffle_results, "selection_grep_clean": at6_grep}

    # AT-5 synthetic peak capture: 4 identical long-decode requests.
    idle_before = bridge.wait_idle(30)
    synth_prompt = bridge.assemble(
        "\n".join("- [h] Synthetic history line %d about project Synthvex operations "
                  "review and register entries." % i for i in range(24)),
        "List the numbers from 1 to 40 separated by spaces.")
    synth_tokens = bridge.tokenize(synth_prompt)
    poller = bridge.SlotsPoller()
    poller.start()
    with ThreadPoolExecutor(max_workers=4) as ex:
        synth = list(ex.map(lambda _: bridge.completion(synth_prompt), range(4)))
    bridge.wait_idle(30)
    tele = poller.stop()
    upper = sum(s["timings"]["prompt_n"] + s["timings"]["cache_n"]
                + s["timings"]["predicted_n"] for s in synth)
    results["at5"] = {"idle_before": idle_before, "prompt_tokens": synth_tokens,
                      "peak_sampled_tokens": tele["peak_occupied_tokens"],
                      "exact_upper_bound_tokens": upper,
                      "gap_tokens": upper - tele["peak_occupied_tokens"],
                      "n_samples": tele["n_samples"],
                      "predicted_n": [s["timings"]["predicted_n"] for s in synth]}
    print("AT5", results["at5"], flush=True)

    # AT-9 contention drill: impossible threshold forces one pause.
    load, waited, pauses = bridge.contention_gate(threshold=-1, max_wait=5)
    results["at9_drill"] = {"load": load, "waited_sec": waited, "pauses": pauses}

    # Pilot run: groups of 4, ABBA.
    capture_path = os.path.join(RUN_DIR, "pilot-capture.jsonl")
    batches, all_records = [], []
    phase_t0 = time.perf_counter()
    with open(capture_path, "w") as fh:
        groups = [tasks[i:i + 4] for i in range(0, len(tasks), 4)]
        for gi, group in enumerate(groups):
            order = ("A", "B") if gi % 2 == 0 else ("B", "A")
            for arm in order:
                records, batch, samples = bridge.run_batch(
                    group, arm, results["run_id"], len(batches), fh)
                batch["group"] = gi
                batches.append(batch)
                all_records.extend(records)
                print("batch", batch["batch_id"], arm, batch["task_ids"],
                      "wall %.1fs" % batch["wall_sec"],
                      "peak_tok", batch["peak_occupied_tokens"],
                      "pass", [r["verifier"]["pass"] for r in records], flush=True)
    phase_wall = time.perf_counter() - phase_t0
    results["batches"] = batches
    results["phase_wall_sec"] = phase_wall
    with open(os.path.join(RUN_DIR, "pilot-results.json"), "w") as f:
        json.dump({"results": results, "records": all_records}, f)
    print("DONE phase_wall %.1fs records %d" % (phase_wall, len(all_records)))


if __name__ == "__main__":
    main()
