"""Smoke tests for confirmatory package plumbing. No servers, no inference.

Run: python3 test_confirmatory_smoke.py
"""
import json
import os
import shutil
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import analyse_confirmatory
import confirmatory


def test_batch_plan_abba():
    tasks = [{"task_id": "conf-r%02d" % i} for i in range(12)]
    plan = confirmatory.batch_plan(tasks)
    assert [b["arm"] for b in plan] == ["A", "B", "B", "A", "A", "B"], plan
    assert [b["batch_id"] for b in plan] == list(range(6))
    # every task exactly once per arm
    seen = [(tid, b["arm"]) for b in plan for tid in b["task_ids"]]
    assert len(seen) == len(set(seen)) == 24


def test_fence_verdict():
    good = [{"a_tokens": 1500, "b_tokens": 700, "cap_dropped": 0,
             "facts_present": 2, "facts_total": 2, "pinned_present": True,
             "b_record_count": 10} for _ in range(100)]
    v = confirmatory.fence_verdict(good, 100)
    assert v["passed"] and abs(v["median_paired_input_reduction"]
                               - (1 - 700 / 1500)) < 1e-9, v
    bad = [dict(x, b_tokens=800) for x in good]  # reduction 46.7% < 52%
    v = confirmatory.fence_verdict(bad, 100)
    assert not v["passed"] and any("52" in s or "0.52" in s
                                   for s in v["stops"]), v
    drops = [dict(x, cap_dropped=1) for x in good[:6]] + good[6:]
    assert not confirmatory.fence_verdict(drops, 100)["passed"]


def test_init_status_and_partial_guard():
    run_dir = tempfile.mkdtemp(prefix="hckv-smoke-")
    try:
        class A:  # minimal args
            pass
        a = A()
        a.run_dir = run_dir
        a.seed = 20261216
        a.counts = [2, 2, 2]
        a.hip_port = 3046
        a.hip_data_name = "hc-kv-confirmatory-data"
        confirmatory.cmd_init(a)
        manifest = json.load(open(os.path.join(run_dir, "manifest.json")))
        assert manifest["smoke"] is True and manifest["n_tasks"] == 6
        # second init refused
        try:
            confirmatory.cmd_init(a)
            raise AssertionError("second init not refused")
        except SystemExit:
            pass
        confirmatory.cmd_status(a)
        # run refused before fence
        a.max_batches = 0
        a.contention_max_wait = 0
        a.discard_partial_batch = False
        a.acknowledge_safety_fail = False
        try:
            confirmatory.cmd_run(a)
            raise AssertionError("run before fence not refused")
        except SystemExit as e:
            assert "fence" in str(e)
    finally:
        shutil.rmtree(run_dir, ignore_errors=True)


def test_analysis_incomplete_is_inconclusive():
    summary = analyse_confirmatory.analyse(
        {"results": {"batches": []}, "records": []}, expected_n=1200,
        n_boot=10)
    assert summary["verdict"] == "INCONCLUSIVE", summary["verdict"]


if __name__ == "__main__":
    test_batch_plan_abba()
    test_fence_verdict()
    test_init_status_and_partial_guard()
    test_analysis_incomplete_is_inconclusive()
    print("SMOKE OK")
