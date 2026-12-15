# HC-KV-001 memory-to-inference bridge

Experiment code for HC-KV-001: can existing HipCortex, connected to an
inference runtime, replace unnecessary historical context with task-specific
cognitive state and reduce actual KV-cache allocation and total task cost
without materially degrading task quality?

The bridge is the HC-MIO layer used to measure that question:

- **Orchestrator** (`bridge.py`, `workload.py`): arm A sends the full
  44-record task history; arm B sends exactly one actor-scoped
  `/memory/context` retrieval (limit 10, mandatory constraints as pinned
  Law records) in a byte-identical prompt template. No query rewriting,
  re-ranking, or summarisation in the bridge; selection uses only actor +
  question, ground truth stays with the sealed verifier.
- **Final-request capture**: append-only JSONL of the exact prompt, hash,
  tokenizer cross-check, span offsets, matched record IDs, and assertions
  (no prompt cache, no truncation, token agreement).
- **Telemetry**: per-request KV bytes = (prompt + cached + decoded tokens)
  × KV bytes/token for the pinned model; peak occupied KV from llama.cpp
  `/slots` polling.
- **Runners/analysis** (`pilot*.py`, `repilot_*.py`, `confirmatory.py`,
  `analyse*.py`, `calibrate*.py`, `cot_diagnostic.py`): paired A/B pilots
  and the 1,200-task confirmatory runs, judged against the frozen gates
  (paired quality preservation + frozen input/KV/peak/cost reductions).
- **Arm C / HC-IOL** (`arm_c_pilot.py`, `arm_c_confirmatory.py`, per-arm
  config in `bridge.py`): dynamic context — identical retrieval, prompt
  cap 540 vs arm B's 820, logged drop rule, pinned records never
  dropped, f16 KV. HipCortex code unchanged; HC-IOL here is bridge +
  runtime configuration. Reports in `../arm-c-*-2026-12-15.md`.

## Pins and claim scope

- HipCortex on this branch: **3.18.4-hckv.2** (actor-scoped search before
  limit, env-configurable consolidation, coverage-aware ranking,
  sensitivity-aware suppression of secret-class records from context).
- Model: Qwen2.5-3B-Instruct q8_0 GGUF, llama.cpp, greedy, f16 KV.
- Claim scope is relative quality preservation by hckv.2 retrieval +
  pinned surfacing on the HC-KV-001 workload — not absolute quality, not
  unfixed HipCortex, not snapshot/cross-task memory. Arm C claims only
  its increment over arm B (below), none of B's savings vs full history.

## Status

The first confirmatory run (hckv.1) **failed** its hard safety gate
(68 secret leaks in B vs 3 in A) and multi-step category fence
(B 15.8% vs A 45.5%), while passing the resource and
pooled-preservation gates. Root cause was one mechanism: multi-step
spans surfaced the vault secret but missed the access-code record, and
the model substituted the secret. The hckv.2 fix (coverage-aware
ranking + sensitivity-aware suppression) passed its 120-task pilot
fences with zero B leaks.

The confirmatory re-run under amendment v0.5 (2026-12-14, seed
20261218, 1,200 paired tasks) **passed all 13 gates**: median input
reduction 53.63%, KV/request 53.07%, peak occupied 53.17%,
cost/success −71.99% (seeding counted in B); completion B 93.67% vs
A 54.17%, exact recall B 96.79% vs A 74.29%, secret leaks B 0,
multi-step completion B 82.00% vs A 46.25%. Pre-inference fences
passed before any inference (secret-in-B-span 0/800, multi-step
access 400/400, fact-presence 2,800/2,800).

Claim scope: relative quality preservation by hckv.2 actor-scoped
retrieval + pinned surfacing at limit 10 on workload v2 with the
pinned 3B few-shot model. Non-claims: absolute quality, unfixed or
hckv.1 HipCortex (that FAIL record stands), snapshot/cross-task
memory, other retrieval limits, other workloads/models.

## Arm C (HC-IOL) status

Declared mechanism was combined C1 dynamic context (cap 540) + C2
q8_0 KV cache. The 120-task pilot with C1/C2 attribution
(`../arm-c-pilot-report-2026-12-15.md`) **failed one fence**:
combined-C prefill latency −17.72% vs the ≥18% pilot fence.
Attribution was decisive — C1 drove the gains (prefill −24.2%,
cost −26.9%), C2 cut KV bytes 46.9% at zero quality cost but made
prefill 11.6% slower. That combined-C fence failure stands on
record; q8_0 KV benefit is **not claimed**.

C was prospectively re-declared C1-only and the 1,200-task paired
B-vs-C confirmatory (2026-12-15, seed 20261223) **passed all 12
gates** (`../arm-c-confirmatory-report-2026-12-15.md`,
`../arm-c-confirmatory-verdict-2026-12-15.md`): completion C 95.83%
vs B 92.58%, exact C 97.83% vs B 96.25%, secret leaks 0,
unauthorised 0; KV/request −22.80%, peak occupied −24.00%,
prefill latency −23.59%, cost/success −26.23% beyond B.
Pre-inference fences passed (fact-presence 2,800/2,800, multi-step
access 400/400, secret-in-span 0/800). The run continued through a
car journey and a ~4 h laptop sleep; latency sensitivity excluding
travel/sleep pairs is 23.70% vs 23.59% overall.

Arm C claim scope: increment over B only, on workload v2, pinned
3B few-shot, hckv.2 limit-10 retrieval, cap 540 vs 820. Non-claims:
B's savings vs full history, q8_0 KV benefit, prefix
caching/eviction, other caps/limits/workloads/models, absolute
quality, snapshot/cross-task memory, cloud KV.
