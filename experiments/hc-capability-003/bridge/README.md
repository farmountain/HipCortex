# HC-CAPABILITY-003 combined system (experiment code)

HipCortex 3.18.5-hckv.3-status status-aware assembly (superseded
excluded by default, governing-rule pinned-class, absent-slot marker)
plus bridge completeness enforcement in `bridge.py` (declared slot
schema; absent slots filled MISSING by the bridge, never offered to
the model).

Stage 2 verdict: PASS (scoped), n=700 fresh paired cohort, seed
20261240. Completion 83.7% -> 92.0%, input -52.7%, occupied logical
KV -52.0%, peak -54.0%, cost/success -36.8%, secret leaks 0.
Attribution is the combined system with declared schema/status and
scripted write path -- not HipCortex alone. Physical KV NOT TESTED.
Does not prove status inference, autonomous writing, undeclared
formats, other models, real-workload generalisation, or production
readiness. Earlier flat-retrieval Stage 1 FAIL and the killed
status-only repair gate stand as recorded.

`stage2-runner.py` is the frozen confirmatory runner; `report.md`
is the Stage 2 report.
