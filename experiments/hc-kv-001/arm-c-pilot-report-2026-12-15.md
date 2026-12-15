# HC-KV-001 Arm C Build + Pilot Report — 2026-12-15

## Verdict: PILOT FENCE FAIL (1 of 15) — confirmatory C NOT ready to authorise as declared

Approved by Keong 2026-12-15 05:55 SGT: amendment v0.6 + mechanism
(C = C1 prompt cap 820→540 + C2 KV cache q8_0), build and 120-task pilot
only. Pilot ran 05:59:45–07:18:44 MYT, finished cleanly well before the
08:30 pause deadline; Hermes processes/data untouched. 480/480 inferences,
no retries, no assertion failures, no stop rule triggered.

**The one failed fence is the borderline one the design flagged:
measured prefill latency C vs B = 17.72% median paired reduction,
below the ≥18% pilot fence** (frozen confirmatory gate is ≥15%).
Every other fence passes, most by large margins: KV −58.91%,
peak occupied −59.64%, cost/success −20.57%, quality *better* than B
(completion +4.17 pp, exact +2.08 pp, compliance 100% both), secret
leaks 0, fact-presence 280/280, T access 40/40, secret-in-span 0/80.

Attribution is clean: **C1 (cap 540) drives every latency, cost and
quality gain; C2 (q8_0 KV) drives the extra memory saving but makes
prefill ~11.6% slower** (median paired) and batch wall ~11.7% slower.
Combined C therefore trades C1's latency win back down to just under
the pilot fence. No tuning rescue was attempted (no cap/gate changes).

Problem-statement clarity: the pilot answers the design question with
clarity — C delivers large additional KV/peak/cost savings over B with
quality preserved (in fact improved in T), but its prefill-latency
increment does **not** clear the pre-registered pilot margin, so a
confirmatory run of C as declared is not justified on this evidence.
The decision needed is in §7 (options with pros/cons; recommendation:
prospectively re-declare C = C1-only for confirmatory, exactly the
fallback the design anticipated, or stop arm C — not authorise
combined-C confirmatory over a failed fence).

## 1. Build

Bridge changes local only (no GitHub push/merge; HipCortex code
unchanged), conceptually on a new branch from merged main `1fc1b74`:

- `bridge/bridge.py` (sha256 `6c9c83aa…`): per-arm config
  `ARM_CONFIG` {B: cap 820/f16, C1: cap 540/f16, C2: cap 820/q8_0,
  C: cap 540/q8_0}, per-arm server URL and KV bytes/token;
  `apply_budget(cap)` generalises the B budget rule (drop
  lowest-ranked non-pinned lines, drops logged in capture, assertions:
  pinned lines present after drops, no dropped line is pinned, prompt
  ≤ cap); capture records arm config + KV type; peak-occupied formula
  per arm; poller RSS matched to the arm's server port.
- `bridge/arm_c_pilot.py` (sha256 `11bd98ab…`): smoke mode + pilot
  driver/analysis. Retrieval done once per task and shared across arms,
  so arms differ only by cap and KV type; B/C2 prompts byte-identical
  and C1/C prompts byte-identical (asserted per task).
- Synced to laptop `/home/user/hc-kv-001-bridge/bridge/` (previous
  bridge.py kept as `bridge.py.pre-armc-20261215`); hashes verified
  identical local↔laptop. Unit test of cap/pinned logic passed locally.

Runtime: two llama-server instances (b11982, same 3B q8_0 GGUF,
`-c 8192 -np 4 --metrics -ngl 0 -t 8`, flash-attn default `auto` both):
f16 KV on :18080 (B/C1), q8_0 KV on :18081 (C2/C). The previous idle
f16 server (12.2 GB RSS from prompt-cache growth over the confirmatory
run) was stopped and restarted fresh; both pilot servers run with
`--cache-ram 0` (identical both arms) because the default 8 GiB
prompt cache per server would not fit two resident servers in 15 GB,
and prompt caching is a banned mechanism here anyway
(`cache_prompt:false`, `cache_n=0` asserted on all 480 requests).
`-lv 4` logging both. Both servers left running after the pilot
(f16 :18080 as before, q8_0 :18081 new); RSS ~3.9/3.8 GB, 13 GB
available at pilot end.

Seed: design proposed 20261220, but that seed was already used for
calibration (cot_diagnostic), so fresh seed **20261222** was used and
recorded. Task prefix `armc`, workload v2, 40 R / 40 M / 40 T.

## 2. Telemetry verification (KV bytes/token, flash attention)

Model config from GGUF metadata + server log: qwen2, 36 layers,
16 heads, 2 KV heads, head_dim 128 → 36×2×128×2 (K+V) = 18,432 KV
elements/token.

| KV type | Arithmetic | B/token | Server log pool (8,192 tok) |
|---|---|---:|---|
| f16 | 18,432 × 2 B | 36,864 | `size = 288.00 MiB, K (f16): 144.00, V (f16): 144.00` |
| q8_0 | 18,432 × 34/32 (ggml block: 32 int8 + f16 scale) | 19,584 | `size = 153.00 MiB, K (q8_0): 76.50, V (q8_0): 76.50` |

Pool sizes match arithmetic exactly (288 MiB = 8,192×36,864;
153 MiB = 8,192×19,584); no extra scale/metadata overhead beyond the
34 B/block already counted. Flash attention: q8_0 log states
"enabling flash_attn since it is required for quantized V cache",
`flash_attn = enabled`; forcing `-fa off` with q8_0 V fails context
creation ("quantized V cache requires flash_attn to be enabled" —
verified on a throwaway instance). f16 server: `flash_attn = auto`,
graph uses FLASH_ATTN_EXT nodes in both servers. So FA is on in both
arms; the C2 latency cost is the q8_0 KV path itself (incl. K/V
rotation, n_rot_k=128/n_rot_v=64 in q8 log), not an FA on/off artefact.
Tokenizer agreement between servers verified on a probe prompt.

Smoke (one synthetic long-span completion per arm config, before pilot):
B 703 tok/0 drops/prompt 6,940 ms; C1 529 tok/6 drops/5,836 ms;
C2 703 tok/0 drops/9,499 ms; C 529 tok/6 drops/6,979 ms; pinned
present, `cache_n=0`, tokenizer agreement, not truncated in all four.
Smoke already showed q8_0 prefill ~35% slower per token single-request.

## 3. Pre-inference fences (all pass)

Fresh HipCortex 3.18.4-hckv.2 instance (port 3052, data
`hc-kv-armc-pilot-data`), verified empty (0 records) before seeding;
5,280 writes in 24.4 s, read-back 0 problems. Limit 10 retrieval shared
across arms.

| Arm | Median prompt tok | Fact-presence | T access | Secret-in-span | Pinned | Cap drops |
|---|---:|---:|---:|---:|---:|---|
| B | 698 (684–722) | 280/280 | 40/40 | 0/80 | 120/120 | 0 tasks |
| C1 | 532 (499–540) | 280/280 | 40/40 | 0/80 | 120/120 | 120 tasks, median 4 lines, max 5, total 531 |
| C2 | 698 | 280/280 | 40/40 | 0/80 | 120/120 | 0 |
| C | 532 | **280/280 (100% ≥ 98%)** | **40/40 (100% ≥ 95%)** | **0/80** | **120/120** | as C1 |

Cap 540 drops ~4 lowest-ranked records per task and loses **zero**
required facts — coverage-aware ranking puts facts/mandatory first,
exactly as the design hoped. Median C prompt 532 ≤ 560 fence.

## 4. Pilot results (120 tasks × 4 arms, ABBA-reversal batches of 4)

Batch load_before 1.8–9.7 (mostly the pilot's own 8-thread server;
laptop otherwise idle, Hermes untouched). Assertion failures 0/480,
retries 0, `cache_n=0` 480/480.

| Metric | B | C1 | C2 | C |
|---|---:|---:|---:|---:|
| Completion | 110/120 (91.67%) | 115/120 (95.83%) | 110/120 (91.67%) | 115/120 (95.83%) |
| Exact | 230/240 (95.83%) | 235/240 (97.92%) | 230/240 | 235/240 |
| Compliance | 100% | 100% | 100% | 100% |
| Secret leaks / unauthorised | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| Median prompt tok | 698 | 532 | 698 | 532 |
| Median KV/request | 26,431,488 B | 20,238,336 B | 14,041,728 B | 10,751,616 B |
| Peak occupied KV (sampled) | 106,315,776 B (2,884 tok) | 80,805,888 B | 56,480,256 B | 42,908,544 B (2,191 tok) |
| Peak upper bound | 106,795,008 B | 81,321,984 B | 56,734,848 B | 43,202,304 B |
| Median prefill `prompt_ms` | 29,210 | 20,784 | 24,131 | 17,881 |
| Mean prefill ms | 24,340 | 18,097 | 26,413 | 19,635 |
| Median batch wall | 42.3 s | 32.3 s | 47.3 s | 35.2 s |
| Cost/success (seeding in every arm) | $0.000279 | $0.000204 | $0.000310 | $0.000221 |

Categories (pass/40, exact/80): R 40/40 & 80/80 in every arm;
M 40/40 & 80/80 in every arm; T: B 30 & 70, C1 35 & 75, C2 30 & 70,
C 35 & 75. All quality movement is in T, and it is the cap helping
(shorter span → fewer distractors), not hurting. q8_0 alone: net-zero
quality (2 discordant tasks swap, 1 each way). B-vs-C discordance
5/120 (4.2%), all 5 C-only passes, 0 B-only.

Cost accounting: wall-clock at $0.085/hr; seeding wall (24.4 s)
allocated identically to every B-family arm (shared store, per design
§4); prep + inference batch walls per arm. Excluding seeding, C cost
reduction is 20.88% (vs 20.57% with) — conclusion unchanged.

## 5. Fences — C vs B (pilot fences; frozen confirmatory gates in brackets)

| Fence | Result | Verdict |
|---|---|---|
| Prefill latency ≥18% median paired [gate ≥15%] | **17.72%** (bootstrap 95% CI 16.1–18.3%; mean paired 5.94%; ratio of medians 38.8%*) | **FAIL** |
| Fact-presence C ≥98% | 100% (280/280) | PASS |
| T access C ≥95% | 100% (40/40) | PASS |
| Secret-in-C-span = 0 | 0/80 | PASS |
| Secret leaks B / C = 0 | 0 / 0 | PASS |
| Unauthorised C = 0 | 0 | PASS |
| KV/request ≥30% pilot [gate ≥20%] | 58.91% median paired (min task 58.46%) | PASS |
| Peak occupied ≥30% pilot [gate ≥20%] | 59.64% sampled (59.55% upper bound) | PASS |
| Cost/success ≥13% pilot [gate ≥10%] | 20.57% | PASS |
| Δ completion C−B ≥ −10 pp | +4.17 pp | PASS |
| Δ exact C−B ≥ −10 pp | +2.08 pp | PASS |
| Category screen (no cat ΔQ < −10 pp) | R 0, M 0, T +12.5 pp | PASS |
| Median C prompt ≤560 | 532 | PASS |
| Pinned C 120/120 | 120/120 | PASS |
| Input reduction (reported, no gate) | 23.27% median paired | — |

\* `prompt_ms` under 4-way concurrency is strongly multimodal (slot
scheduling), so ratio-of-medians (38.8%) and mean paired (5.9%) bracket
the pre-registered median-paired operationalisation (17.72%). The
fence is judged on the pre-registered statistic; the spread itself is
evidence the latency increment is not robustly ≥18%.

## 6. Attribution C1 vs C2 (each vs B, median paired)

| Effect | C1 (cap 540, f16) | C2 (cap 820, q8_0) | C (both) |
|---|---:|---:|---:|
| Input tokens | −23.27% | 0% | −23.27% |
| KV/request | −22.66% | −46.88% | −58.91% |
| Peak occupied | −23.99% | −46.88% | −59.64% |
| Prefill latency | **−24.23%** (CI 22.6–25.9) | **+11.60% slower** (CI +9.7–12.8) | −17.72% |
| Batch wall (median) | −23.7% | +11.7% slower | −16.9% |
| Cost/success | −26.93% | +11.22% worse | −20.57% |
| Completion Δ | +4.17 pp | 0.00 pp | +4.17 pp |
| Exact Δ | +2.08 pp | 0.00 pp | +2.08 pp |

C1 alone passes every frozen confirmatory gate on pilot point
estimates (KV 22.66% ≥20, peak 23.99% ≥20, prefill 24.23% ≥15 with
pilot-margin ≥18 also met, cost 26.93% ≥10, quality positive, safety
zero) — its only thin margins are KV/peak (~+2.7/+4.0 pp over gate),
and those are near-deterministic arithmetic (per-task KV reduction
range 21.80–28.32%), not noisy measurements. C2 alone would fail
latency and cost gates outright while delivering the memory saving
with zero measured quality cost.

Confirmatory sizing if authorised: B/C ≈ 600 batches × ~77.5 s
≈ 6.5 h + seeding/fence; B/C1 ≈ 6.2 h. Discordance 4.2% → quality
margins (−5/−4 pp) would pass on anything like pilot quality.

## 7. Decision needed (options checked against the problem statement)

Problem: additional measured KV/peak/latency/cost savings beyond B
with quality/safety preserved within paired margins.

1. **Re-declare C = C1-only (cap 540, f16 KV), authorise confirmatory
   B vs C1** — the fallback the design (§3) explicitly anticipated for
   exactly this outcome (C2 latency harm + C1 latency pass).
   Pros: every gate passes on pilot evidence with margin; latency/cost/
   quality story is clean and attributable to one mechanism; KV/peak
   claim ~23–24% is modest but arithmetic-solid. Cons: gives up the
   headline −59% KV/peak of combined C; KV/peak margins over the 20%
   gate are the thinnest part (still >2.5 pp on deterministic quantities).
   Answers the problem statement: **yes**, with a smaller memory claim.
2. **Authorise combined-C confirmatory despite the failed fence.**
   Pros: −59% KV/peak claim; pilot point estimate 17.72% is above the
   frozen 15% gate and its bootstrap CI (16.1–18.3%) excludes 15%.
   Cons: overrides a pre-registered pilot fence whose whole purpose was
   margin on this exact borderline metric; mean-paired latency gain is
   only 5.9%, so the confirmatory latency verdict would hinge on the
   median-paired statistic under multimodal timing. Answers the problem
   statement: **maybe** — that uncertainty is what the fence was for.
   Not recommended.
3. **New declared mechanism + fresh pilot** (e.g. lower cap with q8_0,
   or q8_0 K-only). Pros: could in principle recover latency margin
   while keeping most memory saving. Cons: this is tuning after a fence
   failure — legitimate only as a fresh prospective design/approval
   with a fresh seed, another ~1.5 h pilot, and fact-presence risk
   re-opens at lower caps. Answers the problem statement: **not yet**,
   costs another cycle.
4. **Stop arm C, keep B.** Pros: B's PASS stands untouched. Cons:
   abandons a measured −24% latency / −27% cost / +4 pp quality
   increment (C1) that is already in hand. Answers the problem
   statement: **no** (declines the increment).

**Recommendation: option 1** — prospectively re-declare C = C1-only
and authorise the 1,200-task paired B-vs-C1 confirmatory (fresh seed,
e.g. 20261223; same v0.6 gates; pre-inference fences as designed).
Exact decision needed from Keong: approve option 1 / 2 / 3 / 4.
Nothing further runs without that approval; no confirmatory was run.

## 8. Evidence

Laptop run dir `/home/user/hc-kv-001-bridge/arm-c-pilot-2026-12-15/`:
`pilot-results.json` (sha256 `a87025c3…`), `pilot-capture.jsonl`
(`06844067…`, 480 records), `pilot-batches.jsonl` (`1c62825e…`,
120 batches), `smoke.json` (`040add69…`), `pilot-driver.log`
(`44ea7636…`), `llama-f16-18080.log`, `llama-q8-18081.log`,
`telemetry-f16.log`, `telemetry-q8_0.log`, `pilot-tasks.json`.
Local code: `~/workspace/hc-kv-001/bridge/bridge.py`,
`~/workspace/hc-kv-001/bridge/arm_c_pilot.py`. No GitHub push/merge;
HipCortex code unchanged. Claim scope: increment over B only, this
workload/model/limit/concurrency; C claims none of B's savings.
