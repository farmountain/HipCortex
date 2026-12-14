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

## Pins and claim scope

- HipCortex on this branch: **3.18.4-hckv.2** (actor-scoped search before
  limit, env-configurable consolidation, coverage-aware ranking,
  sensitivity-aware suppression of secret-class records from context).
- Model: Qwen2.5-3B-Instruct q8_0 GGUF, llama.cpp, greedy, f16 KV.
- Claim scope is relative quality preservation by hckv.2 retrieval +
  pinned surfacing on the HC-KV-001 workload — not absolute quality, not
  unfixed HipCortex, not snapshot/cross-task memory, not an inference
  optimisation layer (HC-IOL).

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
memory, other retrieval limits, other workloads/models, and HC-IOL
benefit (unauthorised, untested).
