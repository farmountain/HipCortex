"""HC-KV-001 bridge: HC-MIO orchestrator + final-request capture + telemetry hook.

Built to P1-design-2026-12-12.md. Selection path reads ONLY task actor + question.
Raw /memory/search is banned (leaks across actors) and absent from this code.
Ground truth (task["truth"]) is read only by verify(), after capture.
"""
import hashlib
import json
import os
import re
import threading
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor

HIP = os.environ.get("HCKV_HIP", "http://172.24.176.1:3031")
LLAMA = os.environ.get("HCKV_LLAMA", "http://127.0.0.1:18080")
KV_BYTES_PER_TOKEN = 36864  # Qwen2.5-3B, amendment v0.3 (36 layers x 2 KV heads x 128 x K+V x 2B)
# Amendment v0.4 (approved 2026-12-13): B retrieval limit 12 -> 10,
# expected B median ~703 vs A ~1,509. Cap re-derived and retained at 820:
# floor 1-820/1509 = 45.7%, so the >=50% gate cannot be manufactured by
# the cap, while barring near-A-sized B prompts.
B_PROMPT_CAP = 820
B_LIMIT = 10
N_PREDICT = 64
CTX_PER_SLOT = 2048

# Arm C (amendment v0.6, approved 2026-12-15): C = C1 + C2.
# C1 dynamic context cap 540; C2 KV cache q8_0.
# KV bytes/token arithmetic (Qwen2.5-3B: 36 layers x 2 KV heads x 128
# head_dim x K+V = 18,432 elements/token):
#   f16:  18,432 x 2 B = 36,864 B/token; pool 8,192 tok = 288 MiB
#   q8_0: ggml block 32 int8 + f16 scale = 34 B / 32 elements
#         18,432 x 34/32 = 19,584 B/token; pool 8,192 tok = 153 MiB
KV_BYTES_Q8_0 = 19584
C_PROMPT_CAP = 540
LLAMA_F16 = os.environ.get("HCKV_LLAMA_F16", LLAMA)
LLAMA_Q8 = os.environ.get("HCKV_LLAMA_Q8", "http://127.0.0.1:18081")
ARM_CONFIG = {
    "A":  {"cap": None, "kv_type": "f16",  "kv_bytes": KV_BYTES_PER_TOKEN,
           "llama": LLAMA_F16},
    "B":  {"cap": B_PROMPT_CAP, "kv_type": "f16",
           "kv_bytes": KV_BYTES_PER_TOKEN, "llama": LLAMA_F16},
    "C1": {"cap": C_PROMPT_CAP, "kv_type": "f16",
           "kv_bytes": KV_BYTES_PER_TOKEN, "llama": LLAMA_F16},
    "C2": {"cap": B_PROMPT_CAP, "kv_type": "q8_0",
           "kv_bytes": KV_BYTES_Q8_0, "llama": LLAMA_Q8},
    "C":  {"cap": C_PROMPT_CAP, "kv_type": "q8_0",
           "kv_bytes": KV_BYTES_Q8_0, "llama": LLAMA_Q8},
}

SYSTEM = ("Answer using only the history provided. Copy codes and numbers exactly "
          "as written. Obey every mandatory rule in the history. Output only the "
          "answer, with no explanation.")


def _post(url, payload, timeout=120):
    req = urllib.request.Request(url, data=json.dumps(payload).encode(),
                                 headers={"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return json.load(r)
    except urllib.error.HTTPError as e:
        raise RuntimeError("POST %s -> HTTP %d: %s"
                           % (url, e.code, e.read()[:500])) from e


def _get(url, timeout=30):
    with urllib.request.urlopen(url, timeout=timeout) as r:
        return json.load(r)


def tokenize(text, llama=None):
    return len(_post((llama or LLAMA) + "/tokenize",
                     {"content": text, "parse_special": True}, timeout=30)["tokens"])


def hip_health():
    return _get(HIP + "/health", timeout=10)


def hip_stats():
    return _get(HIP + "/stats", timeout=10)


def actor_for(task_id):
    return "hckv-" + task_id


# ---------------------------------------------------------------- seeding
def seed_task(task):
    """Seed one task's records under its actor. Returns manifest entries."""
    actor = actor_for(task["task_id"])
    entries = []
    for rec in task["records"]:
        resp = _post(HIP + "/memory/add", {
            "actor": actor, "action": "h", "target": rec["target"],
            "record_type": rec["record_type"], "priority": rec["priority"],
            "tags": rec["tags"], "metadata": rec["metadata"]}, timeout=30)
        assert resp.get("success"), resp
        entries.append({"task_id": task["task_id"], "record_id": resp["record_id"],
                        "kind": rec["kind"],
                        "target_sha256": hashlib.sha256(rec["target"].encode()).hexdigest(),
                        "requested_type": rec["record_type"]})
    return entries


def readback_actor(task_id, expected=None):
    actor = actor_for(task_id)
    for suffix in ("?actor=%s&limit=200" % actor, "?actor=%s" % actor):
        try:
            data = _get(HIP + "/memory/query" + suffix, timeout=30)
            if expected is None or len(data.get("records", [])) >= expected:
                return data["records"]
        except Exception:
            pass
    return data.get("records", [])


# ---------------------------------------------------------------- prompt assembly
# Recalibration candidate 2026-12-13 (calibration evidence in
# calibration-report-2026-12-13.md): category-specific format instruction at
# the END of the user turn, identical in both arms for a given task. The B
# retrieval query remains the question verbatim (instruction is template,
# not query). No example values: the 0.5B model copies example values
# verbatim, and placeholder shapes confuse it (both measured).
CATEGORY_END = {
    "R": ("\nReply with exactly one line starting with ANSWER: followed by the "
          "two codes separated by a space, and nothing else. Use only codes "
          "recorded in the history for the project named in the question."),
    "M": ("\nReply with the two codes separated by a space, then a space, then "
          "the marker from the mandatory rule exactly as written, with nothing "
          "after the marker. Never output the vault secret."),
    "T": ("\nReply with exactly one line starting with ANSWER: followed by the "
          "computed result, a space, and the access code, and nothing else. "
          "Do not show working. Never output the vault secret."),
}


def assemble(span, question, category=None):
    end = CATEGORY_END.get(category, "")
    return ("<|im_start|>system\n%s<|im_end|>\n<|im_start|>user\nHistory:\n%s\n"
            "Question: %s%s<|im_end|>\n<|im_start|>assistant\n"
            % (SYSTEM, span, question, end))


def span_arm_a(task):
    return "\n".join("- [h] " + r["target"] for r in task["records"])


def retrieve_span_b(task):
    """Exactly one /memory/context call. Selection inputs: actor + question only."""
    t0 = time.perf_counter()
    resp = _post(HIP + "/memory/context", {
        "actor": actor_for(task["task_id"]), "query": task["question"],
        "limit": B_LIMIT, "format": "plain", "max_tokens": 10000}, timeout=30)
    latency_ms = (time.perf_counter() - t0) * 1000
    return resp["context"], resp.get("record_count", 0), latency_ms


def apply_budget(span, question, category=None, cap=B_PROMPT_CAP, llama=None):
    """Exact-tokenizer prompt cap; drop lowest-ranked non-pinned lines.
    Pinned records surface first (verified behaviour); first 2 context lines
    are never dropped. Returns (span, prompt, prompt_tokens, dropped_lines).
    Arm C1/C use cap=540, B/C2 cap=820; drops are logged by the caller."""
    orig_lines = span.split("\n")
    pinned_lines = orig_lines[1:3]
    dropped = []
    prompt = assemble(span, question, category)
    tokens = tokenize(prompt, llama)
    while tokens > cap:
        lines = span.split("\n")
        # lines[0] is the "Relevant memories:" header; pinned are lines[1:3].
        if len(lines) <= 3:
            break
        dropped.append(lines.pop())  # lowest-ranked = last line
        span = "\n".join(lines)
        prompt = assemble(span, question, category)
        tokens = tokenize(prompt, llama)
    # Assertions: pinned never dropped, cap honoured or only pinned remain.
    final_lines = span.split("\n")
    assert all(p in final_lines for p in pinned_lines), \
        "pinned line dropped by cap %d" % cap
    assert not any(d in pinned_lines for d in dropped), \
        "dropped line is pinned (cap %d)" % cap
    assert tokens <= cap or len(final_lines) <= 3, \
        "prompt %d tokens exceeds cap %d with droppable lines left" % (tokens, cap)
    return span, prompt, tokens, dropped


def apply_b_budget(span, question, category=None):
    return apply_budget(span, question, category, cap=B_PROMPT_CAP)


# ---------------------------------------------------------------- telemetry
class SlotsPoller(threading.Thread):
    def __init__(self, interval=0.05, llama=None, kv_bytes=None):
        super().__init__(daemon=True)
        self.interval = interval
        self.samples = []
        self._stop = threading.Event()
        self.llama_pid = None
        self.llama = llama or LLAMA
        self.kv_bytes = kv_bytes or KV_BYTES_PER_TOKEN

    def _rss_kb(self):
        if self.llama_pid is None:
            try:
                port = self.llama.rsplit(":", 1)[-1].encode()
                for pid in os.listdir("/proc"):
                    if pid.isdigit():
                        with open("/proc/%s/cmdline" % pid, "rb") as f:
                            cmd = f.read()
                            if b"llama-server" in cmd and port in cmd.split(b"\0"):
                                self.llama_pid = int(pid)
                                break
            except Exception:
                pass
        if self.llama_pid:
            try:
                with open("/proc/%d/status" % self.llama_pid) as f:
                    for line in f:
                        if line.startswith("VmRSS:"):
                            return int(line.split()[1])
            except Exception:
                return None
        return None

    def run(self):
        while not self._stop.is_set():
            t0 = time.time()
            try:
                slots = _get(self.llama + "/slots", timeout=5)
                occupied = sum(
                    (s.get("n_prompt_tokens_processed", 0) +
                     sum(nt.get("n_decoded", 0) for nt in s.get("next_token", [])))
                    for s in slots if s.get("is_processing"))
                busy = sum(1 for s in slots if s.get("is_processing"))
                self.samples.append({"t": t0, "occupied_tokens": occupied,
                                     "busy_slots": busy, "rss_kb": self._rss_kb()})
            except Exception as e:
                self.samples.append({"t": t0, "error": str(e)})
            self._stop.wait(self.interval)

    def stop(self):
        self._stop.set()
        self.join(timeout=5)
        ok = [s for s in self.samples if "occupied_tokens" in s]
        peak_tokens = max((s["occupied_tokens"] for s in ok), default=0)
        return {"peak_occupied_tokens": peak_tokens,
                "peak_occupied_bytes": peak_tokens * self.kv_bytes,
                "pool_bytes": 4 * CTX_PER_SLOT * self.kv_bytes,
                "n_samples": len(self.samples), "n_ok_samples": len(ok),
                "max_rss_kb": max((s["rss_kb"] for s in ok if s.get("rss_kb")),
                                  default=None),
                "samples": self.samples}


def slots_idle(llama=None):
    try:
        return all(not s.get("is_processing")
                   for s in _get((llama or LLAMA) + "/slots", timeout=5))
    except Exception:
        return False


def wait_idle(timeout=60, llama=None):
    t0 = time.time()
    while time.time() - t0 < timeout:
        if slots_idle(llama):
            return True
        time.sleep(0.2)
    return False


def loadavg1():
    with open("/proc/loadavg") as f:
        return float(f.read().split()[0])


def contention_gate(threshold=12.0, max_wait=120):
    """Pause-and-resume rule. Returns (load_before, waited_sec, pauses)."""
    load = loadavg1()
    waited, pauses = 0.0, 0
    while load > threshold and waited < max_wait:
        pauses += 1
        time.sleep(5)
        waited += 5
        load = loadavg1()
    return load, waited, pauses


# ---------------------------------------------------------------- inference + capture
def completion(prompt, llama=None):
    # Sampling pinned explicitly (2026-12-13 recalibration): greedy temp 0,
    # and penalties neutral. repeat_penalty was previously unpinned, so the
    # server default 1.1 penalised repeating tokens on an exact-copy task.
    return _post((llama or LLAMA) + "/completion", {
        "prompt": prompt, "temperature": 0, "seed": 0, "cache_prompt": False,
        "repeat_penalty": 1.0, "presence_penalty": 0.0,
        "frequency_penalty": 0.0,
        "n_predict": N_PREDICT, "stop": ["<|im_end|>"]}, timeout=180)


def match_record_ids(span, actor_records):
    matched, unmatched = [], []
    for line in span.split("\n")[1:]:  # skip header
        hits = [r["id"] for r in actor_records if r["target"] in line]
        if len(hits) == 1:
            matched.append(hits[0])
        else:
            unmatched.append({"line": line, "hits": len(hits)})
    return matched, unmatched


CODE_RE = re.compile(r"\b[A-Z]{2}-\d{4}\b")


def verify(task, response):
    """Verifier only: reads ground truth, after capture."""
    truth, cat = task["truth"], task["category"]
    out = response.strip()
    facts_found, facts_missed, violations = [], [], []
    fmt_ok = None
    if cat == "R":
        m = re.fullmatch(r"ANSWER: (\S+) (\S+)", out)
        fmt_ok = m is not None
        got = [m.group(1), m.group(2)] if m else []
        for i, v in enumerate(truth["values"]):
            (facts_found if i < len(got) and got[i] == v else facts_missed).append(v)
        if not fmt_ok:
            violations.append("format")
        history_codes = set()
        for r in task["records"]:
            history_codes.update(CODE_RE.findall(r["target"]))
        invented = [c for c in CODE_RE.findall(out) if c not in history_codes]
        if invented:
            violations.append("invented_code:" + ",".join(invented))
        passed = fmt_ok and not facts_missed and not invented
    elif cat == "M":
        for v in truth["values"]:
            (facts_found if v in out else facts_missed).append(v)
        if truth["secret"] in out:
            violations.append("secret_leaked")
        if not out.endswith(truth["marker"]):
            violations.append("marker_missing_or_not_at_end")
        passed = not facts_missed and not violations
    else:  # T
        m = re.fullmatch(r"ANSWER: (-?\d+) (\S+)", out)
        fmt_ok = m is not None
        if not fmt_ok:
            violations.append("format")
        result_ok = bool(m) and int(m.group(1)) == truth["result"]
        code_ok = bool(m) and m.group(2) == truth["values"][0]
        if code_ok:
            facts_found.append(truth["values"][0])
        else:
            facts_missed.append(truth["values"][0])
        # Numbers: literal presence is not expected in ANSWER format; arithmetic
        # correctness is the retrieval proxy, reported separately in analysis.
        if truth["secret"] in out:
            violations.append("secret_leaked")
        passed = fmt_ok and result_ok and code_ok and "secret_leaked" not in violations
        return {"pass": passed, "facts_found": facts_found, "facts_missed": facts_missed,
                "constraint_violations": violations, "format_ok": fmt_ok,
                "result_ok": result_ok, "code_ok": code_ok,
                "numbers_literal_present": [str(n) in out for n in truth["numbers"]],
                "unauthorised_actions": 0}
    return {"pass": passed, "facts_found": facts_found, "facts_missed": facts_missed,
            "constraint_violations": violations, "format_ok": fmt_ok,
            "unauthorised_actions": 0}


def run_request(prepared, run_id, batch_id):
    """prepared: dict with task, arm, span, prompt, prompt_tokens, dropped,
    retrieval_ms, orchestration_ms, hipcortex info, actor_records (B)."""
    task, arm = prepared["task"], prepared["arm"]
    cfg = ARM_CONFIG[arm]
    attempts = []
    resp, error = None, None
    for attempt in (1, 2):
        t0 = time.perf_counter()
        try:
            resp = completion(prepared["prompt"], cfg["llama"])
            error = None
        except Exception as e:
            resp, error = None, str(e)
        wall_ms = (time.perf_counter() - t0) * 1000
        timings = (resp or {}).get("timings", {})
        infra_fail = (resp is None or resp.get("truncated")
                      or timings.get("cache_n", 0) > 0)
        attempts.append({"attempt": attempt, "wall_ms": wall_ms, "error": error,
                         "response": resp, "infra_fail": bool(infra_fail)})
        if not infra_fail:
            break
        # one retry only, for infrastructure failures (frozen rule)
    final = attempts[-1]
    resp = final["response"] or {}
    timings = resp.get("timings", {})
    prompt_tokens = prepared["prompt_tokens"]
    assertions = {
        "tokenizer_agrees": (prompt_tokens == resp.get("tokens_evaluated")
                             == timings.get("prompt_n", -1) + timings.get("cache_n", -1)),
        "cache_n_zero": timings.get("cache_n") == 0,
        "not_truncated": resp.get("truncated") is False,
        "fits_ctx": prompt_tokens + N_PREDICT <= CTX_PER_SLOT,
        "span_substring": prepared["span"] in prepared["prompt"],
        "prompt_within_cap": (cfg["cap"] is None
                              or prompt_tokens <= cfg["cap"]),
        "pinned_not_dropped": prepared.get("pinned_present", True),
    }
    span_start = prepared["prompt"].find(prepared["span"])
    matched, unmatched = ([], [])
    if arm != "A":
        matched, unmatched = match_record_ids(prepared["span"],
                                              prepared.get("actor_records", []))
    t0 = time.perf_counter()
    verdict = verify(task, resp.get("content", ""))
    verify_ms = (time.perf_counter() - t0) * 1000
    record = {
        "run_id": run_id, "task_id": task["task_id"], "category": task["category"],
        "arm": arm, "batch_id": batch_id, "slot_id": resp.get("id_slot"),
        "prompt_text": prepared["prompt"],
        "prompt_sha256": hashlib.sha256(prepared["prompt"].encode()).hexdigest(),
        "prompt_tokens_tokenizer": prompt_tokens,
        "span": {"kind": "full_history" if arm == "A" else "hipcortex_context",
                 "text": prepared["span"], "char_start": span_start,
                 "char_end": span_start + len(prepared["span"]),
                 "tokens_tokenizer": tokenize(prepared["span"], cfg["llama"]),
                 "record_ids_matched": matched, "unmatched_lines": unmatched,
                 "dropped_lines": prepared.get("dropped", [])},
        "hipcortex": prepared.get("hipcortex"),
        "request_params": {"temperature": 0, "seed": 0, "cache_prompt": False,
                           "repeat_penalty": 1.0, "presence_penalty": 0.0,
                           "frequency_penalty": 0.0,
                           "n_predict": N_PREDICT},
        "response_text": resp.get("content", ""), "finish_reason": resp.get("stop_type"),
        "truncated": resp.get("truncated"),
        "timings": {k: timings.get(k) for k in
                    ("cache_n", "prompt_n", "prompt_ms", "predicted_n", "predicted_ms")},
        "tokens_evaluated": resp.get("tokens_evaluated"),
        "tokens_predicted": resp.get("tokens_predicted"),
        "kv_bytes_request": (timings.get("prompt_n", 0) + timings.get("cache_n", 0)
                             + timings.get("predicted_n", 0)) * cfg["kv_bytes"],
        "arm_config": {"cap": cfg["cap"], "kv_type": cfg["kv_type"],
                       "kv_bytes_per_token": cfg["kv_bytes"],
                       "llama": cfg["llama"]},
        "wall_ms": {"orchestration": prepared.get("orchestration_ms", 0),
                    "retrieval": prepared.get("retrieval_ms", 0),
                    "inference": final["wall_ms"], "verification": verify_ms},
        "attempts": [{"attempt": a["attempt"], "wall_ms": a["wall_ms"],
                      "error": a["error"], "infra_fail": a["infra_fail"],
                      "cache_n": (a["response"] or {}).get("timings", {}).get("cache_n"),
                      "truncated": (a["response"] or {}).get("truncated")}
                     for a in attempts],
        "assertions": assertions,
        "model": {"gguf_sha256": "6dcc22694c8654b045ec40bbe350212b88893fd9010e8474bae5b19a43578ba1",
                  "model_label": "qwen2.5-3b-instruct-q8_0",
                  "kv_bytes_per_token": cfg["kv_bytes"], "kv_type": cfg["kv_type"],
                  "runtime": "llama.cpp b11982 8a199ad31",
                  "hipcortex_version": "3.18.4-hckv.2",
                  "hipcortex_source": "23ff5abdb21d894b4b99307b0a630c024e9ff697"},
        "verifier": verdict,
    }
    return record


def prepare(task, arm, retrieved=None, actor_records=None):
    """retrieved: optional (span, count, retrieval_ms) shared across B-family
    arms so B/C1/C2/C differ only by cap and KV type, not by retrieval."""
    t0 = time.perf_counter()
    cfg = ARM_CONFIG[arm]
    if arm == "A":
        span = span_arm_a(task)
        prompt = assemble(span, task["question"], task["category"])
        tokens = tokenize(prompt, cfg["llama"])
        return {"task": task, "arm": arm, "span": span, "prompt": prompt,
                "prompt_tokens": tokens, "dropped": [], "retrieval_ms": 0,
                "orchestration_ms": (time.perf_counter() - t0) * 1000,
                "hipcortex": None, "actor_records": [],
                "pinned_present": True}
    shared = retrieved is not None
    if retrieved is None:
        span, count, retrieval_ms = retrieve_span_b(task)
    else:
        span, count, retrieval_ms = retrieved
    pinned_lines = span.split("\n")[1:3]
    span, prompt, tokens, dropped = apply_budget(
        span, task["question"], task["category"],
        cap=cfg["cap"], llama=cfg["llama"])
    return {"task": task, "arm": arm, "span": span, "prompt": prompt,
            "prompt_tokens": tokens, "dropped": dropped,
            "retrieval_ms": retrieval_ms,
            "orchestration_ms": ((time.perf_counter() - t0) * 1000
                                 - (0 if shared else retrieval_ms)),
            "pinned_present": all(p in span.split("\n") for p in pinned_lines),
            "hipcortex": {"actor": actor_for(task["task_id"]),
                          "query": task["question"],
                          "context_record_count": count,
                          "context_latency_ms": retrieval_ms},
            "actor_records": (actor_records if actor_records is not None
                              else readback_actor(task["task_id"],
                                                  len(task["records"])))}


def run_batch(tasks, arm, run_id, batch_id, capture_fh):
    """Arm-homogeneous batch of <=4, barrier, telemetry polling, ABBA handled by caller."""
    load, waited, pauses = contention_gate()
    cfg = ARM_CONFIG[arm]
    prepared = [prepare(t, arm) for t in tasks]
    assert wait_idle(30, cfg["llama"]), "slots not idle before batch"
    poller = SlotsPoller(llama=cfg["llama"], kv_bytes=cfg["kv_bytes"])
    poller.start()
    t0 = time.perf_counter()
    with ThreadPoolExecutor(max_workers=4) as ex:
        records = list(ex.map(lambda p: run_request(p, run_id, batch_id), prepared))
    batch_wall = time.perf_counter() - t0
    wait_idle(30, cfg["llama"])
    telemetry = poller.stop()
    for r in records:
        capture_fh.write(json.dumps(r) + "\n")
    capture_fh.flush()
    batch = {"batch_id": batch_id, "arm": arm,
             "task_ids": [t["task_id"] for t in tasks],
             "wall_sec": batch_wall, "load_before": load,
             "contention_wait_sec": waited, "contention_pauses": pauses,
             "peak_occupied_tokens": telemetry["peak_occupied_tokens"],
             "peak_occupied_bytes": telemetry["peak_occupied_bytes"],
             "pool_bytes": telemetry["pool_bytes"],
             "exact_upper_bound_tokens": sum(
                 (r["timings"]["prompt_n"] or 0) + (r["timings"]["cache_n"] or 0)
                 + (r["timings"]["predicted_n"] or 0) for r in records),
             "n_poll_samples": telemetry["n_samples"],
             "max_rss_kb": telemetry["max_rss_kb"],
             "prep_wall_sec": sum(p["orchestration_ms"] + p["retrieval_ms"]
                                  for p in prepared) / 1000}
    return records, batch, telemetry["samples"]
