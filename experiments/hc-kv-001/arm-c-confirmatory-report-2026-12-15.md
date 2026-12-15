# HC-KV-001 Arm C Confirmatory Report (C1-only) — 2026-12-15

## Verdict: PASS — 12/12 gates

Authorised by Keong 2026-12-15 08:33 MYT: prospectively re-declare
C = C1 dynamic context only (prompt cap 540, f16 KV), authorise
1,200-task paired B-vs-C confirmatory. Priority override 08:34 MYT:
highest priority, start inference as soon as fences pass including
before Hermes 09:00 close-out; Hermes data/processes untouched, load
competition accepted. Travel decision 09:30 MYT: laptop kept awake
running in car Penang→Ipoh, do not pause.

Problem statement answered with clarity, increment only: dynamic
context cap 540 on top of proven arm B delivers additional measured
KV, peak, prefill-latency and cost savings beyond B while preserving
— in fact improving — quality and safety within the pre-registered
paired margins. C claims none of B's ~53% savings vs full history.

## Setup

- B: HipCortex 3.18.4-hckv.2 actor-scoped retrieval limit 10, cap 820,
  f16 KV (36,864 B/token). C: identical retrieval, cap 540, f16 KV,
  logged drop rule, pinned never dropped. HipCortex code unchanged;
  HC-IOL here is bridge + runtime configuration.
- Workload v2, 1,200 paired tasks (400 R / 400 M / 400 T), fresh seed
  20261223, fresh hckv.2 store verified empty (0 records), 52,800
  writes in 343 s, read-back 0 problems, manifest sha256
  `dc550c21…`. Qwen2.5-3B-Instruct q8_0 few-shot, llama.cpp b11982,
  `-c 8192 -np 4`, greedy, repeat_penalty 1.0, `cache_prompt:false`.
- ABBA arm-homogeneous batches of 4, 600 batches, barrier
  pause/resume, one infra retry allowed (0 used), systematic
  assertion failure = INCONCLUSIVE (0 failures), secret leak =
  pause (none).
- Combined C (C1+C2 q8_0) pilot fence failure stands on record;
  C2 dropped after attribution showed q8_0 prefill +11.6% slower.

## Pre-inference fences (all pass, before inference)

| Fence | B | C |
|---|---:|---:|
| Fact-presence | 2,800/2,800 (100%) | 2,800/2,800 (100% ≥98%) |
| T access | 400/400 | 400/400 (100% ≥95%) |
| Secret-in-span | 0/800 | 0/800 |
| Pinned / non-empty | 1,200/1,200 | 1,200/1,200 |
| Cap drops | 0 tasks | 1,200 tasks, median 4 lines, total 5,359, fact loss 0 |
| Median prompt | 700 tok | 530 tok |

## Results vs gates (C vs B, increment only)

| Gate | Result | Bar | Verdict |
|---|---:|---:|---|
| Completion LCB95 ΔQ | **+1.78 pp** (Δ +3.25, C 95.83% vs B 92.58%) | > −5 pp | PASS |
| Exact LCB95 ΔR | **+0.83 pp** (Δ +1.58, C 97.83% vs B 96.25%, denom 2,400) | > −4 pp | PASS |
| Compliance LCB95 ΔM | **−0.21 pp**, C 99.92% | > −2 pp, C ≥95% | PASS |
| Secret leaks C | **0** (B 0) | hard 0 | PASS |
| Unauthorised C | **0** | hard 0 | PASS |
| B baseline floors | 92.6% / 96.3% / 100.0% | ≥45/60/95% | PASS |
| C floors | 95.8% / 97.8% / 99.9% | ≥40/55/95% | PASS |
| Category fence | R −0.25, M −0.75, T **+10.75 pp** ΔQ | none < −10 pp | PASS |
| KV/request median paired | **−22.80%** (CI 22.70–23.02) | ≥20% | PASS |
| Peak occupied | **−24.00%** sampled (−23.85% upper bound) | ≥20% | PASS |
| Prefill latency median paired | **−23.59%** (CI 23.32–23.92) | ≥15% | PASS |
| Cost/success | **−26.23%** (sens. CI 25.29–27.62) | ≥10% | PASS |

Input tokens median paired −23.40% (reported, no gate). Discordance
6.75% (C-only 60, B-only 21). Quality gain is concentrated in T
multi-step (C 358/400 vs B 315/400; exact 756/800 vs 714/800):
shorter span, fewer distractors, zero facts lost to cap drops.
Assertions 0 failures / 2,400, retries 0, `cache_n=0` 2,400/2,400.
Cost: wall-clock $0.085/hr, seeding allocated identically to B and C;
B $0.000257/success, C $0.000190/success (excl. seeding −26.90%).

## Travel window, sleep gap, latency sensitivity

- Inference 08:43:10–18:40:17 MYT. Drive window from 09:30 MYT:
  batches 77–342 completed in car (last 12:01:50). Laptop then
  slept / link down ~12:03–16:16 MYT (gap 15,281 s between batches
  342 and 343, the only gap >300 s). Runner survived sleep; batch
  343 completed 16:16:31 on wake, capture/batches consistent
  (1,376 records / 344 batches at wake), partial batch never
  stitched. Remaining batches 344–599 ran 16:16–18:40.
- No thermal/power anomaly in measured data: batch wall medians
  B 42.0 s / C 31.8 s, max 48.4 / 36.7 s; load-before median ~7.9
  both arms, max 11.95; contention waits 0.
- Prefill median-paired sensitivity (gate judged on full set):
  all 1,200 pairs **23.59%**; excluding travel+sleep pairs
  (664 pairs) **23.70%**; travel-window pairs only (536)
  **23.52%**; excluding sleep-spanning batch 343 pairs (1,196)
  **23.63%**. Latency verdict is robust to the drive and sleep.

## Claim scope

PASS claims only: on workload v2, pinned Qwen2.5-3B q8_0 few-shot,
HipCortex 3.18.4-hckv.2 limit-10 retrieval, concurrency 4, dynamic
context cap 540 (vs 820) cuts KV/request ~23%, peak occupied ~24%,
prefill latency ~24%, cost/success ~26% beyond arm B, with quality
preserved/improved within paired margins and zero secret leaks.
Chained with B's PASS, A-vs-C overall may be reported by chaining,
never as C's achievement. Does not claim: absolute quality, other
workloads/models/limits/caps, q8_0 KV benefit (pilot fence failed),
prefix caching/eviction, snapshot/cross-task memory, cloud KV.

## Evidence

Laptop run dir `/home/user/hc-kv-001-bridge/arm-c-confirmatory-2026-12-15/`:
`capture.jsonl` sha256 `2f367614…` (2,400 records), `batches.jsonl`
`0ef4623e…` (600), `driver.log` `3d459353…`, `verdict.json`
`eeec48d3…`, `results-prep.json`, `tasks.json`, `prepared.json`,
`state.json` (complete 600/600). Local: `bridge/arm_c_confirmatory.py`,
verdict copies `arm-c-confirmatory-verdict-2026-12-15.md/.json`.
No GitHub push/merge in this run; HipCortex code unchanged.
