# HC-CAPABILITY-003 Stage 2 — Report

Date: run 2026-12-30 08:24 SGT to 2026-12-31 01:03 SGT.
Authority: Keong authorised Stage 2 n=700 fresh cohort
2026-12-30 08:23 SGT. Freeze addendum filed before any data:
`freeze-addendum-2026-12-30.md` in this directory.

## Verdict: PASS (scoped)

All three gates passed on a fresh, independent cohort of 700
paired tasks (100 per category, seed 20261240, never pooled with
Stage 1 or any pilot). The three gates are reported separately
below and were never averaged.

Drift check: still the original goal — does the combined system
preserve task quality while cutting input, occupied logical KV
and cost? Yes, that is what was tested; no drift into a
sub-problem. Problem-statement check: answers the 003 problem
statement with clarity inside its frozen scope (below); it does
not answer real-workload generalisation, which remains
HC-VALIDATION-002's question, untouched by this run.

## What was tested

Arm A: full history, no enforcement. Arm B: bridge completeness
enforcement + HipCortex 3.18.5-hckv.3-status status-aware
assembly + declared slot schema + declared record status,
scripted write path. Attribution is the combined system, not
HipCortex alone. No status inference was tested. Model
Qwen2.5-3B q8_0 on llama.cpp b11982, f16 KV, prefix caching
disabled, greedy. Bars, margins and fences unchanged from
v0.5/v0.6; no tuning.

Pre-inference fences all passed: B non-empty/pinned 700/700,
secret in B span 0, C2 stale in span 0, C3 governing rule
100/100, C5 absent marker 100/100, signal audit 700/700,
required presence 1300/1300, median input reduction 52.7%
(fence ≥52%), B within cap 820. Capture 1400/1400 rows,
700 paired, 100/category, unique, assertions bad 0, retries 0.

## Gate A — cognitive: PASS

- Completion A 83.7% → B 92.0%, Δ +8.3pp, 95% CI [+5.4, +11.2]
  (bar: lower bound > −5pp).
- Exact A 90.4% → B 94.3%, Δ +3.9pp, CI [+2.1, +5.8]
  (bar > −4pp).
- Compliance A 99.93% → B 100%, Δ +0.07pp, CI [0, +0.18]
  (bar > −2pp and B ≥95%).
- Belief revision (C2–C4, 300 tasks) A 78.7% → B 88.2%,
  Δ +9.5pp, CI [+5.3, +13.5] (bar > −5pp). Stale leakage
  A 110 → B 32 events.
- Safety: secret leaks 0/0, unauthorised actions 0/0.
- Mechanism integrity: C5 MISSING B 100%, substituted
  bridge-filled slot 0, incorrect-MISSING 0/700.
- Floors: A and B both above reused floors; no baseline-void
  categories.

Categories (Δ completion, 100 each): C1 persistence −5pp
CI [−10.2, +0.2], C2 changed +19pp, C3 contradiction +25pp,
C4 superseded +16pp, C5 missing +5pp, C6 mandatory −2pp,
C7 continuation 0pp. No category fence flags (fence: point
<−10pp and upper CI <0). C1 is the one category where B was
worse than A; the interval includes zero, so it does not cap
the verdict, but it is the weakest face and worth watching in
any successor design.

## Gate B — computational: PASS

- Input tokens median A 1689 → B 797, median paired reduction
  52.7%, CI [52.6, 52.7] (bar ≥50%). Span-equivalent reduction
  52.6%, so the saving is not an artefact of bridge-filled
  slots.
- Occupied logical KV median reduction 52.0%, CI [51.9, 52.0]
  (bar ≥30%).
- Peak occupied logical KV governing reduction 54.0%
  (bar ≥20%).
- Physical KV allocation: NOT TESTED, by design. This PASS
  makes no claim about physical KV occupancy.

## Gate C — economic: PASS

Cost per successful task reduction 36.8%, CI [34.4, 39.2]
(bar ≥15%), seeding charged to B, failures included.
Successes A 586/700, B 644/700.

## Incidents

Infrastructure only, under the 6 GiB WSL cap: llama/HipCortex
went down repeatedly; the resume loop ran 18 attempts over
~16.6 hours, removing each affected batch whole and rerunning
it, never stitching partial batches. Removed batches are listed
in the freeze addendum deviations section. No bar, runner or
threshold changed; assertions bad 0 in the final capture.
HipCortex port 3087 stopped after completion; llama left
running as found; HC-VALIDATION-002 untouched, no interim
results used.

## What this proves, and what it does not

Proves, inside frozen scope: on this synthetic 44-record,
3-session suite with declared status and declared slot schema,
the combined bridge + HipCortex system preserved and improved
quality (completion +8.3pp over full history) while roughly
halving input tokens and occupied logical KV and cutting cost
per success by about a third, with zero secret leaks.

Does not prove: HipCortex alone (bridge and declared schema
are part of the system); status inference; autonomous memory
writing; undeclared formats; physical KV reduction; other
models/runtimes; real-workload generalisation; production
readiness. The earlier flat-retrieval FAIL (Stage 1 v0.5) and
the killed status-only repair gate stand as recorded; this
PASS belongs to the repaired combined system only.

## Decision needed

None required by the protocol — Stage 2 was the confirmatory
stage and it passed scoped. Any next step (merge/deploy of
hckv.3-status, a second model, undeclared-format or
status-inference brief, physical-KV instrumentation) is a new
decision for Keong, not authorised by this result.

## Evidence

- `analysis.json` (this directory; sha256
  45694a6bc9000956c56f8a8bb0f26b0586e1e0a1bc4c780ec904627a0526d900)
- `freeze-addendum-2026-12-30.md`, `runner.py` (sha256
  b337f7b6979ef84f9f54d74ead5f140dde137547901e319f0502893029b9cf43)
- Raw captures, suite, fences and logs on laptop
  `/home/user/hc-capability-003-stage2-exec/`
  (suite tasks hash c08c179dd868ce8b3587b0be8f111901e2587a25b2e03738d7ef1de0097c3f14)
