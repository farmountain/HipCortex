import bridge
SPAN="- [h] Session 1. Project Zorblax access code: AA-1111. Recorded.\n- ABSENT SLOT: project Zorblax ledger code - no value exists; answer MISSING for this slot."
TASK={"question":"q","truth":{"entity":"Zorblax","attrs":["access code","ledger code"]}}
def test_signal_absent():
    s=bridge.compute_signal(SPAN,TASK); assert s["present"]==[True,False] and s["status"]=="INCOMPLETE"
def test_bridge_fills_missing():
    s=bridge.compute_signal(SPAN,TASK); p,asked=bridge.bridge_prompt(SPAN,TASK,s)
    assert asked==[0] and "ledger code?" not in p
    final,src=bridge.bridge_assemble_final("ANSWER: AA-1111 MARK-0001",s,asked)
    assert final=="ANSWER: AA-1111 MISSING MARK-0001" and src==["model","bridge"]
def test_complete():
    span=SPAN.replace("ABSENT SLOT: project Zorblax ledger code - no value exists; answer MISSING for this slot.","Session 1. Project Zorblax ledger code: BB-2222.")
    s=bridge.compute_signal(span,TASK); assert s["status"]=="COMPLETE"
