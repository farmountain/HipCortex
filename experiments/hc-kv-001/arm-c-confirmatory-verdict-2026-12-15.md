# HC-KV-001 Arm C Confirmatory Verdict — PASS (12/12 gates)

2026-12-15, seed 20261223, 1,200 paired B (cap 820/f16) vs
C (cap 540/f16 dynamic context, C1-only re-declared), workload v2,
HipCortex 3.18.4-hckv.2 limit 10, Qwen2.5-3B q8_0 few-shot.

- Completion C 95.83% vs B 92.58%, ΔQ +3.25 pp, LCB95 +1.78 > −5 PASS
- Exact C 97.83% vs B 96.25%, ΔR +1.58 pp, LCB95 +0.83 > −4 PASS
- Compliance C 99.92%, LCB95 ΔM −0.21 > −2 PASS
- Secret leaks C 0, unauthorised C 0 PASS
- Floors B/C PASS, category fence PASS (T ΔQ +10.75 pp)
- KV/request −22.80% ≥20 PASS; peak occupied −24.00% ≥20 PASS
- Prefill latency −23.59% ≥15 PASS (travel-excluded sensitivity 23.70%)
- Cost/success −26.23% ≥10 PASS
- Pre-inference fences all pass; assertions 0/2,400; retries 0

Claim: increment over B only, frozen scope. C claims none of B's
savings vs full history. Full report:
`arm-c-confirmatory-report-2026-12-15.md`; machine verdict:
`arm-c-confirmatory-verdict-2026-12-15.json` (sha256 `eeec48d3…`).
