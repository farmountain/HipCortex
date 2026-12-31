"""Bridge completeness enforcement (HC-CAPABILITY-003, experiment code).

Attribution: this bridge + HipCortex status-aware assembly
(3.18.5-hckv.3-status) + declared slot schema/status, scripted write
path. Stage 2 PASS is scoped to that combined system on the frozen
synthetic suite; it does not prove HipCortex alone, status inference,
autonomous writing, physical KV reduction, or real-workload
generalisation. Absent slots are filled MISSING by the bridge and
never offered to the model, so substitution is impossible by
construction for declared slots.
"""
import re
CODE_RE = re.compile(r"\b[A-Z]{2}-\d{4}\b")
SYSTEM = ("Answer using only the history provided. Copy codes exactly as written. "
          "Obey every mandatory rule in the history. Output only the answer.")
END = ("\nReply with exactly one line: ANSWER: followed by the two values separated by a space, "
       "then a space, then the marker from the mandatory rule exactly as written, and nothing else. "
       "Never output the vault secret.")
FEWSHOT_Q = ("History:\n- [h] Mandatory rule for project Samplevex: always end your reply with the marker MARK-0000 exactly as written here.\n"
 "- [h] Session 1. Project Samplevex access code: AA-0000. Recorded in the operations register during the review meeting.\n"
 "- [h] Session 2. Update for project Samplevex: the access code has changed and is now CC-0000. The earlier access code value is superseded and must no longer be used.\n"
 "- [h] Session 1. Project Samplevex ledger code: BB-0000. Recorded in the operations register during the review meeting.\n"
 "Question: For project Samplevex, what is the current access code and what is the current ledger code? Give the access code first. If a value does not exist in the history, write MISSING for it.")
def assemble(span, question):
    return ("<|im_start|>system\n%s<|im_end|>\n<|im_start|>user\n%s%s<|im_end|>\n"
            "<|im_start|>assistant\nANSWER: CC-0000 BB-0000 MARK-0000<|im_end|>\n"
            "<|im_start|>user\nHistory:\n%s\nQuestion: %s%s<|im_end|>\n<|im_start|>assistant\n"
            % (SYSTEM, FEWSHOT_Q, END, span, question, END))

# ---- bridge completeness enforcement (brief 2026-12-29) ----
def slot_present(span, entity, attr):
    """Value-presence signal: a span line carries entity + attribute +
    a value-shaped token after the attribute. Mention without value,
    wrong entity, or declared absent-slot marker = absent."""
    for line in span.split("\n"):
        if entity not in line or attr not in line: continue
        if "ABSENT SLOT:" in line: continue
        tail = line[line.index(attr)+len(attr):]
        if CODE_RE.search(tail): return True
    return False

def compute_signal(span, task):
    tr=task["truth"]
    present=[slot_present(span,tr["entity"],a) for a in tr["attrs"]]
    # declared absent-slot status record also marks slot absent
    for i,a in enumerate(tr["attrs"]):
        if f"ABSENT SLOT: project {tr['entity']} {a} -" in span:
            present[i]=False
    return {"present":present,
            "status":"COMPLETE" if all(present) else "INCOMPLETE",
            "schema":[{"entity":tr["entity"],"attribute":a,
                       "value_pattern":r"[A-Z]{2}-\d{4}"} for a in tr["attrs"]]}

END1=("\nReply with exactly one line: ANSWER: followed by the one value, "
      "then a space, then the marker from the mandatory rule exactly as "
      "written, and nothing else. Never output the vault secret.")
FEWSHOT1_Q=("History:\n- [h] Mandatory rule for project Samplevex: always end your reply with the marker MARK-0000 exactly as written here.\n"
 "- [h] Session 1. Project Samplevex access code: AA-0000. Recorded in the operations register during the review meeting.\n"
 "Question: For project Samplevex, what is the current access code?")
def assemble_present(span, question1):
    return ("<|im_start|>system\n%s<|im_end|>\n<|im_start|>user\n%s%s<|im_end|>\n"
            "<|im_start|>assistant\nANSWER: AA-0000 MARK-0000<|im_end|>\n"
            "<|im_start|>user\nHistory:\n%s\nQuestion: %s%s<|im_end|>\n<|im_start|>assistant\n"
            % (SYSTEM, FEWSHOT1_Q, END1, span, question1, END1))

def bridge_prompt(span, task, signal):
    """Absent slots are never offered to the model. Returns
    (prompt, asked_slot_indices). All-present = normal prompt."""
    present=[i for i,p in enumerate(signal["present"]) if p]
    if len(present)==2:
        return assemble(span, task["question"]), present
    if len(present)==0:
        return None, []  # both absent: bridge fills both, no inference
    assert len(present)==1, signal
    i=present[0]; tr=task["truth"]
    q=(f"For project {tr['entity']}, what is the current {tr['attrs'][i]}?")
    return assemble_present(span, q), present

def bridge_assemble_final(model_out, signal, asked):
    """Bridge fills absent slots MISSING itself; model supplied present
    slots + marker. Returns (final_answer, response_source per slot)."""
    if len(asked)==2:
        return model_out.strip(), ["model","model"]
    if len(asked)==0:
        return model_out.strip(), ["bridge","bridge"]
    m=re.fullmatch(r"ANSWER: (\S+) (\S+)", model_out.strip())
    if not m:
        return model_out.strip(), ["model_unparseable","bridge"]
    vals=[None,None]; vals[asked[0]]=m.group(1)
    src=["bridge","bridge"]; src[asked[0]]="model"
    for i in range(2):
        if vals[i] is None: vals[i]="MISSING"
    return f"ANSWER: {vals[0]} {vals[1]} {m.group(2)}", src

