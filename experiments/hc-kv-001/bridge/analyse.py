"""Analyse pilot-results.json -> summary dict (pilot readout, not a verdict)."""
import json
import math
import statistics
import sys


def median(xs):
    return statistics.median(xs) if xs else None


def analyse(data):
    results, records = data["results"], data["records"]
    tasks = {}
    out = {}
    for arm in ("A", "B"):
        recs = [r for r in records if r["arm"] == arm]
        by_cat = {}
        for cat in "RMT":
            cr = [r for r in recs if r["category"] == cat]
            by_cat[cat] = {"n": len(cr),
                           "pass": sum(r["verifier"]["pass"] for r in cr)}
        out[arm] = {
            "n": len(recs),
            "pass": sum(r["verifier"]["pass"] for r in recs),
            "by_category": by_cat,
            "median_prompt_tokens": median([r["prompt_tokens_tokenizer"] for r in recs]),
            "median_kv_bytes": median([r["kv_bytes_request"] for r in recs]),
            "peak_occupied_bytes": max(
                (b["peak_occupied_bytes"] for b in results["batches"]
                 if b["arm"] == arm), default=0),
            "facts_found": sum(len(r["verifier"]["facts_found"]) for r in recs),
            "facts_missed": sum(len(r["verifier"]["facts_missed"]) for r in recs),
            "violations": [v for r in recs
                           for v in r["verifier"]["constraint_violations"]],
            "format_failures": sum(1 for r in recs
                                   if r["verifier"].get("format_ok") is False),
            "assertion_failures": {k: sum(1 for r in recs if not r["assertions"][k])
                                   for k in recs[0]["assertions"]} if recs else {},
            "retries": sum(len(r["attempts"]) - 1 for r in recs),
            "median_prefill_ms": median([r["timings"]["prompt_ms"] for r in recs]),
            "median_decode_ms": median([r["timings"]["predicted_ms"] for r in recs]),
            "mean_predicted_n": statistics.mean(
                [r["timings"]["predicted_n"] for r in recs]) if recs else None,
        }
    # paired discordance
    paired = {}
    for r in records:
        paired.setdefault(r["task_id"], {})[r["arm"]] = r["verifier"]["pass"]
    both = [v for v in paired.values() if "A" in v and "B" in v]
    discordant = sum(1 for v in both if v["A"] != v["B"])
    out["paired"] = {"n": len(both), "discordant": discordant,
                     "discordance_rate": discordant / len(both) if both else None,
                     "a_only_pass": sum(1 for v in both if v["A"] and not v["B"]),
                     "b_only_pass": sum(1 for v in both if v["B"] and not v["A"])}
    # reductions
    for key, label in (("median_prompt_tokens", "input_token_reduction"),
                       ("median_kv_bytes", "kv_reduction"),
                       ("peak_occupied_bytes", "peak_reduction")):
        a, b = out["A"][key], out["B"][key]
        out[label] = 1 - b / a if a else None
    # cost: arm wall = prep (orch+retrieval) + batch walls; B + seeding
    rate = 0.085 / 3600  # $/sec
    for arm in ("A", "B"):
        prep = sum(b["prep_wall_sec"] for b in results["batches"] if b["arm"] == arm)
        infer = sum(b["wall_sec"] for b in results["batches"] if b["arm"] == arm)
        seeding = results["seeding"]["wall_sec_run_instance"] if arm == "B" else 0
        total = prep + infer + seeding
        out[arm]["wall_sec"] = {"prep": prep, "inference_batches": infer,
                                "seeding": seeding, "total": total}
        out[arm]["cost_total_usd"] = total * rate
        out[arm]["cost_per_success_usd"] = (
            total * rate / out[arm]["pass"] if out[arm]["pass"] else None)
        total_ex = prep + infer
        out[arm]["cost_per_success_excl_seeding_usd"] = (
            total_ex * rate / out[arm]["pass"] if out[arm]["pass"] else None)
    if out["A"]["cost_per_success_usd"] and out["B"]["cost_per_success_usd"]:
        out["cost_reduction"] = 1 - (out["B"]["cost_per_success_usd"]
                                     / out["A"]["cost_per_success_usd"])
    # B attribution: required fact / mandatory present in span?
    return out


if __name__ == "__main__":
    with open(sys.argv[1]) as f:
        data = json.load(f)
    print(json.dumps(analyse(data), indent=1))
