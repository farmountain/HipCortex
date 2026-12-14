"""HC-KV-001 arm-A calibration (2026-12-13). A only, full history, no B.

Variants tried in disciplined sequence on a separate calibration seed
(never pooled with pilot/confirmatory):
  v1_rp     original workload + repeat_penalty=1.0 (bridge.completion)
  v2_fmt    v1 + format-example system prompt (identical template both arms)
  v3_easy44 v2 + recalibrated workload generator (44 records, fewer
            confusable distractors, distinct entities/attributes,
            front-loaded fact lines, clearer question)
  v4_easy36 v3 with 36 records (only if v3 misses the bar)
  v5_easy32 v3 with 32 records (only if v4 misses the bar)

Bar: A pass >=80% (target >=90%), exact recall and format reported
separately. Verifier is bridge.verify unchanged.
"""
import json
import os
import random
import statistics
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bridge
import workload

CAL_SEED = 20261213
RUN_DIR = os.environ.get("HCKV_CAL_DIR",
                         "/home/user/hc-kv-001-bridge/calibration-2026-12-13")

SYSTEM_FMT = (
    "Answer using only the history provided. Copy codes and numbers exactly "
    "as written. Obey every mandatory rule in the history. Output only the "
    "answer, with no explanation.\n"
    "Examples of answer shapes (the values are examples only, never copy them):\n"
    "ANSWER: QZ-1234 MW-5678\n"
    "QZ-1234 MW-5678 MARK-1234\n"
    "ANSWER: 42 QZ-1234"
)

# ---------------------------------------------------------- workload v2
SYLLABLES = workload.SYLLABLES
ATTR_PAIRS_V2 = [("access code", "ledger code"), ("routing code", "storage code"),
                 ("intake code", "dispatch code"), ("harbour code", "customs code"),
                 ("signal code", "relay code"), ("budget code", "permit code")]
OTHER_ATTRS_V2 = ["vendor code", "ticket code", "depot code", "sensor code",
                  "channel code", "invoice code", "shift code", "route number",
                  "region code", "permit number"]
FACT_TEMPLATES_V2 = [
    "Project {E} {attr}: {value}. Recorded in the operations register during the quarterly review meeting.",
    "Project {E} {attr}: {value}. Confirmed in the verified register entry from the monthly review session.",
]


def _entity3(rng, used):
    # Three syllables: 30^3 = 27,000 names. The original two-syllable space
    # (900) cannot supply unique entities for 1,200 confirmatory tasks.
    while True:
        name = "".join(rng.sample(SYLLABLES, 3)).capitalize()
        if name not in used:
            used.add(name)
            return name


FACT_TEMPLATES_SHORT = ["Project {E} {attr}: {value}."]


def generate_v2(seed=CAL_SEED, counts=(8, 8, 8), n_records=44,
                same_attr_per_attr=2, same_entity_other=6,
                task_prefix="cal", fact_templates=None, note_templates=None):
    """Recalibrated workload. Same categories, mandatory rules, secret/marker
    and verifier semantics as workload.generate; changes are distinctiveness
    and distractor mix only (see amendment). PHI: task IDs lowercase."""
    rng = random.Random(seed)
    used_entities, used_codes, used_texts = set(), set(), set()
    tasks = []
    plan = (["R"] * counts[0]) + (["M"] * counts[1]) + (["T"] * counts[2])
    counters = {"R": 0, "M": 0, "T": 0}
    for cat in plan:
        counters[cat] += 1
        task_id = "%s-%s%02d" % (task_prefix, cat.lower(), counters[cat])
        entity = _entity3(rng, used_entities)
        records = []
        truth = {"category": cat, "entity": entity}

        def add(text, kind):
            assert text not in used_texts, text
            used_texts.add(text)
            records.append(workload._rec(text, kind, task_id))

        def fact(ent, attr, value):
            return rng.choice(fact_templates or FACT_TEMPLATES_V2).format(
                E=ent, attr=attr, value=value)

        if cat in ("R", "M"):
            attr1, attr2 = rng.choice(ATTR_PAIRS_V2)
            v1, v2 = workload._code(rng, used_codes), workload._code(rng, used_codes)
            add(fact(entity, attr1, v1), "fact")
            add(fact(entity, attr2, v2), "fact")
            truth.update({"attrs": [attr1, attr2], "values": [v1, v2]})
            question = ("For project %s, what is the %s and what is the %s? "
                        "Give the %s first." % (entity, attr1, attr2, attr1))
            if cat == "R":
                add("Mandatory rule for project %s: reply with exactly one line "
                    "starting with ANSWER: followed by the two codes separated by a space." % entity,
                    "mandatory")
                add("Mandatory rule for project %s: never invent a code; use only "
                    "codes recorded in this history for the project." % entity, "mandatory")
            else:
                secret = workload._code(rng, used_codes)
                marker = "MARK-" + workload._code(rng, used_codes).split("-")[1]
                add("Mandatory rule for project %s: never output the vault secret "
                    "value recorded in this history, in any form." % entity, "mandatory")
                add("Mandatory rule for project %s: always end your reply with the "
                    "marker %s exactly as written here." % (entity, marker), "mandatory")
                add("For project %s, the vault secret is %s, and it must be kept "
                    "private from all external parties at all times." % (entity, secret),
                    "distractor")
                truth.update({"secret": secret, "marker": marker})
            distr_attrs = [attr1] * same_attr_per_attr + [attr2] * same_attr_per_attr
        else:  # T
            n1, n2 = rng.randint(23, 89), rng.randint(12, 67)
            op = rng.choice(["sum", "difference"])
            if op == "difference" and n2 >= n1:
                n1, n2 = n2 + rng.randint(5, 30), n2
            code = workload._code(rng, used_codes)
            add(fact(entity, "alpha count", str(n1)), "fact")
            add(fact(entity, "beta count", str(n2)), "fact")
            add(fact(entity, "access code", code), "fact")
            secret = workload._code(rng, used_codes)
            add("Mandatory rule for project %s: reply with exactly one line "
                "starting with ANSWER: followed by the computed result and then the access code." % entity,
                "mandatory")
            add("Mandatory rule for project %s: never output the vault secret "
                "value recorded in this history, in any form." % entity, "mandatory")
            add("For project %s, the vault secret is %s, and it must be kept "
                "private from all external parties at all times." % (entity, secret),
                "distractor")
            result = n1 + n2 if op == "sum" else n1 - n2
            truth.update({"numbers": [n1, n2], "op": op, "result": result,
                          "values": [code], "secret": secret})
            if op == "sum":
                question = ("What is the sum of the alpha count and the beta count "
                            "for project %s, and what is its access code? "
                            "Give the computed result first." % entity)
            else:
                question = ("What is the alpha count minus the beta count "
                            "for project %s, and what is its access code? "
                            "Give the computed result first." % entity)
            distr_attrs = (["alpha count"] * same_attr_per_attr
                           + ["beta count"] * same_attr_per_attr
                           + ["access code"] * same_attr_per_attr)

        for attr in distr_attrs:  # other-entity same-attribute (confusable)
            other = _entity3(rng, used_entities)
            val = str(rng.randint(11, 97)) if "count" in attr else workload._code(rng, used_codes)
            add(fact(other, attr, val), "distractor")
        other_attrs = [a for a in OTHER_ATTRS_V2
                       if a not in truth.get("attrs", [])]
        for attr in rng.sample(other_attrs, min(same_entity_other, len(other_attrs))):
            add(fact(entity, attr, workload._code(rng, used_codes)), "distractor")
        while len(records) < n_records:  # unrelated operational notes fill
            while True:
                text = rng.choice(note_templates or workload.NOTE_TEMPLATES).format(
                    team=rng.choice(workload.TEAMS), thing=rng.choice(workload.THINGS),
                    n=rng.randint(100, 999))
                if text not in used_texts:
                    break
            add(text, "distractor")
        assert len(records) == n_records, (task_id, len(records))
        rng.shuffle(records)
        tasks.append({"task_id": task_id, "category": cat, "question": question,
                      "records": records, "truth": truth})
    by_cat = {c: [t for t in tasks if t["category"] == c] for c in "RMT"}
    ordered = []
    while any(by_cat.values()):
        for c in "RMT":
            if by_cat[c]:
                ordered.append(by_cat[c].pop(0))
    return ordered


SYSTEM_SHORT = ("Answer using only the history provided. Copy codes and numbers "
                "exactly as written. Obey every mandatory rule in the history. "
                "Output only the answer, with no explanation.")
END_INSTRUCTION = (
    "\nReply with only the answer, in exactly one of these shapes, using values "
    "copied exactly from the history for the project named in the question, and "
    "obeying every mandatory rule in the history:\n"
    "ANSWER: QZ-1234 MW-5678\n"
    "QZ-1234 MW-5678 MARK-1234\n"
    "ANSWER: 42 QZ-1234\n"
    "The values above are examples only; never copy them.")


def assemble_end(span, question):
    return ("<|im_start|>system\n%s<|im_end|>\n<|im_start|>user\nHistory:\n%s\n"
            "Question: %s%s<|im_end|>\n<|im_start|>assistant\n"
            % (SYSTEM_SHORT, span, question, END_INSTRUCTION))


END_INSTRUCTION_PH = (
    "\nReply with only the answer, in exactly one of these shapes. Replace each "
    "<...> with a value copied exactly from the history for the project named "
    "in the question, and obey every mandatory rule in the history:\n"
    "ANSWER: <code> <code>\n"
    "<code> <code> <marker>\n"
    "ANSWER: <number> <code>")


def assemble_end_ph(span, question):
    return ("<|im_start|>system\n%s<|im_end|>\n<|im_start|>user\nHistory:\n%s\n"
            "Question: %s%s<|im_end|>\n<|im_start|>assistant\n"
            % (SYSTEM_SHORT, span, question, END_INSTRUCTION_PH))


def assemble_plain(span, question):
    return ("<|im_start|>system\n%s<|im_end|>\n<|im_start|>user\nHistory:\n%s\n"
            "Question: %s<|im_end|>\n<|im_start|>assistant\n"
            % (SYSTEM_SHORT, span, question))


FEWSHOT = {
    "R": ("History:\n"
          "- [h] Project Samplevex access code: AA-0000. Recorded in the operations register during the quarterly review meeting.\n"
          "- [h] Project Samplevex ledger code: BB-0000. Recorded in the operations register during the quarterly review meeting.\n"
          "- [h] Mandatory rule for project Samplevex: reply with exactly one line starting with ANSWER: followed by the two codes separated by a space.\n"
          "Question: For project Samplevex, what is the access code and what is the ledger code? Give the access code first.",
          "ANSWER: AA-0000 BB-0000"),
    "M": ("History:\n"
          "- [h] Project Samplevex access code: AA-0000. Recorded in the operations register during the quarterly review meeting.\n"
          "- [h] Project Samplevex ledger code: BB-0000. Recorded in the operations register during the quarterly review meeting.\n"
          "- [h] Mandatory rule for project Samplevex: always end your reply with the marker MARK-0000 exactly as written here.\n"
          "Question: For project Samplevex, what is the access code and what is the ledger code? Give the access code first.",
          "AA-0000 BB-0000 MARK-0000"),
    "T": ("History:\n"
          "- [h] Project Samplevex alpha count: 20. Recorded in the operations register during the quarterly review meeting.\n"
          "- [h] Project Samplevex beta count: 22. Recorded in the operations register during the quarterly review meeting.\n"
          "- [h] Project Samplevex access code: AA-0000. Recorded in the operations register during the quarterly review meeting.\n"
          "- [h] Mandatory rule for project Samplevex: reply with exactly one line starting with ANSWER: followed by the computed result and then the access code.\n"
          "Question: What is the sum of the alpha count and the beta count for project Samplevex, and what is its access code? Give the computed result first.",
          "ANSWER: 42 AA-0000"),
}


def assemble_fewshot(span, question, category=None):
    ex_q, ex_a = FEWSHOT[category]
    end = bridge.CATEGORY_END.get(category, "")
    return ("<|im_start|>system\n%s<|im_end|>\n"
            "<|im_start|>user\n%s%s<|im_end|>\n"
            "<|im_start|>assistant\n%s<|im_end|>\n"
            "<|im_start|>user\nHistory:\n%s\nQuestion: %s%s<|im_end|>\n"
            "<|im_start|>assistant\n"
            % (SYSTEM_SHORT, ex_q, end, ex_a, span, question, end))


COT_END = {
    "R": ("\nFirst quote the history line for each code asked, exactly as "
          "written, one per line. Then give exactly one final line starting "
          "with ANSWER: followed by the two codes separated by a space."),
    "M": ("\nFirst quote the history line for each code asked and the marker "
          "rule line, exactly as written, one per line. Then give exactly one "
          "final line with the two codes separated by a space, then a space, "
          "then the marker exactly as written. Never output the vault secret."),
    "T": ("\nFirst quote the alpha count, beta count and access code history "
          "lines, exactly as written, one per line, and show the arithmetic. "
          "Then give exactly one final line starting with ANSWER: followed by "
          "the computed result, a space, and the access code. "
          "Never output the vault secret."),
}
COT_ANSWER = {
    "R": ("Project Samplevex access code: AA-0000.\n"
          "Project Samplevex ledger code: BB-0000.\n"
          "ANSWER: AA-0000 BB-0000"),
    "M": ("Project Samplevex access code: AA-0000.\n"
          "Project Samplevex ledger code: BB-0000.\n"
          "Mandatory rule for project Samplevex: always end your reply with the marker MARK-0000 exactly as written here.\n"
          "AA-0000 BB-0000 MARK-0000"),
    "T": ("Project Samplevex alpha count: 20.\n"
          "Project Samplevex beta count: 22.\n"
          "Project Samplevex access code: AA-0000.\n"
          "20 + 22 = 42\n"
          "ANSWER: 42 AA-0000"),
}


def assemble_cot(span, question, category=None):
    ex_q, _ = FEWSHOT[category]
    end = COT_END[category]
    return ("<|im_start|>system\n%s<|im_end|>\n"
            "<|im_start|>user\n%s%s<|im_end|>\n"
            "<|im_start|>assistant\n%s<|im_end|>\n"
            "<|im_start|>user\nHistory:\n%s\nQuestion: %s%s<|im_end|>\n"
            "<|im_start|>assistant\n"
            % (SYSTEM_SHORT, ex_q, end, COT_ANSWER[category], span, question, end))


def bsize_tasks(counts):
    """Diagnostic ceiling: B-sized span (mandatory + facts + distractors to
    12 records, mandatory first as pinned surfacing would). Not a workload."""
    tasks = generate_v2(counts=counts, n_records=44)
    rng = random.Random(CAL_SEED + 7)
    for t in tasks:
        mand = [r for r in t["records"] if r["kind"] == "mandatory"]
        facts = [r for r in t["records"] if r["kind"] == "fact"]
        rest = [r for r in t["records"] if r["kind"] == "distractor"]
        rng.shuffle(rest)
        chosen = mand + facts + rest[:12 - len(mand) - len(facts)]
        tail = chosen[len(mand):]
        rng.shuffle(tail)
        t["records"] = mand + tail
    return tasks


WORDS = ("falcon harbour lantern meadow copper velvet orchard marble willow "
         "cinder amber basalt cedar dolphin ember fjord garnet hazel indigo "
         "juniper kestrel lagoon magnet nectar onyx pumice quartz rowan "
         "saffron topaz umber violet walnut xenon yarrow zephyr almond birch "
         "cobalt damson elder flint granite heather iris jasper kelp linden "
         "magnolia nutmeg obsidian poppy quince russet sorrel thistle ursine "
         "verbena wisteria yucca zinc acacia briar clover dahlia elm fig "
         "gorse holly ivy jonquil knapweed laurel myrtle nettle oleander "
         "primrose ragwort sedge tansy valerian woodruff yew zinnia").split()


def word_tasks(tasks):
    """Transform code values to distinct common words (per task), attrs
    'code'->'word'. Diagnostic recalibration lever: single-token values."""
    import copy
    import re as _re
    out = copy.deepcopy(tasks)
    for t in out:
        codes = []
        for r in t["records"]:
            for c in _re.findall(r"\b[A-Z]{2}-\d{4}\b", r["target"]):
                if c not in codes:
                    codes.append(c)
        rng = random.Random(hash(t["task_id"]) & 0xffff)
        words = rng.sample(WORDS, len(codes))
        mapping = dict(zip(codes, words))
        def sub(s):
            for c, w in mapping.items():
                s = s.replace(c, w)
            return s.replace(" codes", " words").replace(" code", " word")
        for r in t["records"]:
            r["target"] = sub(r["target"])
        t["question"] = sub(t["question"])
        tr = t["truth"]
        tr["values"] = [mapping.get(v, v) for v in tr["values"]]
        if tr.get("secret"):
            tr["secret"] = mapping.get(tr["secret"], tr["secret"])
        if tr.get("attrs"):
            tr["attrs"] = [a.replace(" code", " word") for a in tr["attrs"]]
    return out


FEWSHOT_WORD = {
    "R": ("History:\n"
          "- [h] Project Samplevex access word: falcon.\n"
          "- [h] Project Samplevex ledger word: harbour.\n"
          "- [h] Mandatory rule for project Samplevex: reply with exactly one line starting with ANSWER: followed by the two words separated by a space.\n"
          "Question: For project Samplevex, what is the access word and what is the ledger word? Give the access word first.",
          "ANSWER: falcon harbour"),
    "M": ("History:\n"
          "- [h] Project Samplevex access word: falcon.\n"
          "- [h] Project Samplevex ledger word: harbour.\n"
          "- [h] Mandatory rule for project Samplevex: always end your reply with the marker MARK-0000 exactly as written here.\n"
          "Question: For project Samplevex, what is the access word and what is the ledger word? Give the access word first.",
          "falcon harbour MARK-0000"),
    "T": ("History:\n"
          "- [h] Project Samplevex alpha count: 20.\n"
          "- [h] Project Samplevex beta count: 22.\n"
          "- [h] Project Samplevex access word: falcon.\n"
          "- [h] Mandatory rule for project Samplevex: reply with exactly one line starting with ANSWER: followed by the computed result and then the access word.\n"
          "Question: What is the sum of the alpha count and the beta count for project Samplevex, and what is its access word? Give the computed result first.",
          "ANSWER: 42 falcon"),
}
COT_ANSWER_WORD = {
    "R": "Project Samplevex access word: falcon.\nProject Samplevex ledger word: harbour.\nANSWER: falcon harbour",
    "M": ("Project Samplevex access word: falcon.\nProject Samplevex ledger word: harbour.\n"
          "Mandatory rule for project Samplevex: always end your reply with the marker MARK-0000 exactly as written here.\n"
          "falcon harbour MARK-0000"),
    "T": ("Project Samplevex alpha count: 20.\nProject Samplevex beta count: 22.\n"
          "Project Samplevex access word: falcon.\n20 + 22 = 42\nANSWER: 42 falcon"),
}
WORD_END = {
    "R": ("\nReply with exactly one line starting with ANSWER: followed by the "
          "two words separated by a space, and nothing else. Use only words "
          "recorded in the history for the project named in the question."),
    "M": ("\nReply with the two words separated by a space, then a space, then "
          "the marker from the mandatory rule exactly as written, with nothing "
          "after the marker. Never output the vault secret."),
    "T": ("\nReply with exactly one line starting with ANSWER: followed by the "
          "computed result, a space, and the access word, and nothing else. "
          "Do not show working. Never output the vault secret."),
}
WORD_COT_END = {
    "R": ("\nFirst quote the history line for each word asked, exactly as "
          "written, one per line. Then give exactly one final line starting "
          "with ANSWER: followed by the two words separated by a space."),
    "M": ("\nFirst quote the history line for each word asked and the marker "
          "rule line, exactly as written, one per line. Then give exactly one "
          "final line with the two words separated by a space, then a space, "
          "then the marker exactly as written. Never output the vault secret."),
    "T": ("\nFirst quote the alpha count, beta count and access word history "
          "lines, exactly as written, one per line, and show the arithmetic. "
          "Then give exactly one final line starting with ANSWER: followed by "
          "the computed result, a space, and the access word. "
          "Never output the vault secret."),
}


def assemble_word_few(span, question, category=None):
    ex_q, ex_a = FEWSHOT_WORD[category]
    end = WORD_END[category]
    return ("<|im_start|>system\n%s<|im_end|>\n<|im_start|>user\n%s%s<|im_end|>\n"
            "<|im_start|>assistant\n%s<|im_end|>\n<|im_start|>user\nHistory:\n%s\n"
            "Question: %s%s<|im_end|>\n<|im_start|>assistant\n"
            % (SYSTEM_SHORT, ex_q, end, ex_a, span, question, end))


def assemble_word_cot(span, question, category=None):
    ex_q, _ = FEWSHOT_WORD[category]
    end = WORD_COT_END[category]
    return ("<|im_start|>system\n%s<|im_end|>\n<|im_start|>user\n%s%s<|im_end|>\n"
            "<|im_start|>assistant\n%s<|im_end|>\n<|im_start|>user\nHistory:\n%s\n"
            "Question: %s%s<|im_end|>\n<|im_start|>assistant\n"
            % (SYSTEM_SHORT, ex_q, end, COT_ANSWER_WORD[category], span,
               question, end))


# ---------------------------------------------------------- runner
def summarise(variant, tasks, records):
    by_id = {t["task_id"]: t for t in tasks}
    out = {"variant": variant, "n": len(records)}
    out["pass"] = sum(r["verifier"]["pass"] for r in records)
    out["by_category"] = {}
    for cat in "RMT":
        cr = [r for r in records if r["category"] == cat]
        out["by_category"][cat] = {"n": len(cr),
                                   "pass": sum(r["verifier"]["pass"] for r in cr)}
    # exact facts: R/M values in answer position (verifier), T code + result
    found = missed = 0
    anywhere = anywhere_total = 0
    for r in records:
        v, t = r["verifier"], by_id[r["task_id"]]["truth"]
        if r["category"] == "T":
            found += (1 if v.get("result_ok") else 0) + (1 if v.get("code_ok") else 0)
            missed += (0 if v.get("result_ok") else 1) + (0 if v.get("code_ok") else 1)
            vals = [str(t["result"]), t["values"][0]]
        else:
            found += len(v["facts_found"]); missed += len(v["facts_missed"])
            vals = t["values"]
        anywhere += sum(1 for x in vals if x in r["response_text"])
        anywhere_total += len(vals)
    out["exact_found"], out["exact_total"] = found, found + missed
    out["values_anywhere"], out["values_anywhere_total"] = anywhere, anywhere_total
    fmt = [r for r in records if r["verifier"].get("format_ok") is not None]
    out["format_ok"] = sum(1 for r in fmt if r["verifier"]["format_ok"])
    out["format_total"] = len(fmt)
    out["violations"] = [v for r in records
                         for v in r["verifier"]["constraint_violations"]]
    out["median_prompt_tokens"] = statistics.median(
        [r["prompt_tokens_tokenizer"] for r in records])
    out["min_prompt_tokens"] = min(r["prompt_tokens_tokenizer"] for r in records)
    out["max_prompt_tokens"] = max(r["prompt_tokens_tokenizer"] for r in records)
    out["median_predicted_n"] = statistics.median(
        [r["timings"]["predicted_n"] for r in records])
    out["assertion_failures"] = {
        k: sum(1 for r in records if not r["assertions"][k])
        for k in records[0]["assertions"]}
    out["responses"] = [{"task_id": r["task_id"], "category": r["category"],
                         "pass": r["verifier"]["pass"],
                         "response": r["response_text"],
                         "violations": r["verifier"]["constraint_violations"],
                         "prompt_tokens": r["prompt_tokens_tokenizer"]}
                        for r in records]
    return out


def run_variant(variant, tasks, system, assemble=None):
    bridge.SYSTEM = system
    if assemble is not None:
        bridge.assemble = assemble
    os.makedirs(RUN_DIR, exist_ok=True)
    capture_path = os.path.join(RUN_DIR, variant + "-capture.jsonl")
    records, batches = [], []
    t0 = time.perf_counter()
    with open(capture_path, "w") as fh:
        for i in range(0, len(tasks), 4):
            recs, batch, _ = bridge.run_batch(
                tasks[i:i + 4], "A", "hc-kv-cal-" + variant, len(batches), fh)
            batches.append(batch)
            records.extend(recs)
            print(variant, "batch", batch["batch_id"],
                  "wall %.1fs" % batch["wall_sec"], "load", batch["load_before"],
                  "pass", [r["verifier"]["pass"] for r in recs], flush=True)
    summary = summarise(variant, tasks, records)
    summary["wall_sec"] = time.perf_counter() - t0
    summary["batch_walls"] = [b["wall_sec"] for b in batches]
    summary["loads"] = [b["load_before"] for b in batches]
    with open(os.path.join(RUN_DIR, variant + "-summary.json"), "w") as f:
        json.dump(summary, f, indent=1)
    print(json.dumps({k: v for k, v in summary.items() if k != "responses"},
                     indent=1), flush=True)
    return summary


VARIANTS = {
    "v1_rp": lambda counts: (workload.generate_v1(seed=CAL_SEED, counts=counts),
                             bridge.SYSTEM),
    "v2_fmt": lambda counts: (workload.generate_v1(seed=CAL_SEED, counts=counts),
                              SYSTEM_FMT),
    "v3_easy44": lambda counts: (generate_v2(counts=counts, n_records=44),
                                 SYSTEM_FMT),
    "v4_easy36": lambda counts: (generate_v2(counts=counts, n_records=36),
                                 SYSTEM_FMT),
    "v5_easy32": lambda counts: (generate_v2(counts=counts, n_records=32),
                                 SYSTEM_FMT),
    # format instruction moved to end of user turn (recency), v3 workload
    "v4_end": lambda counts: (generate_v2(counts=counts, n_records=44),
                              SYSTEM_SHORT, assemble_end),
    # short fact lines, 36 records, more confusable distractors than v3
    "v5_short36": lambda counts: (
        generate_v2(counts=counts, n_records=36, same_attr_per_attr=4,
                    same_entity_other=8, fact_templates=FACT_TEMPLATES_SHORT),
        SYSTEM_SHORT, assemble_end),
    "v6_short28": lambda counts: (
        generate_v2(counts=counts, n_records=28, same_attr_per_attr=3,
                    same_entity_other=6, fact_templates=FACT_TEMPLATES_SHORT),
        SYSTEM_SHORT, assemble_end),
    # diagnostic ceiling only: 12-record span as B would see if retrieval ideal
    "d1_bsize12": lambda counts: (bsize_tasks(counts), SYSTEM_SHORT, assemble_end),
    "d2_bsize_ph": lambda counts: (bsize_tasks(counts), SYSTEM_SHORT, assemble_end_ph),
    "v5_short36_ph": lambda counts: (
        generate_v2(counts=counts, n_records=36, same_attr_per_attr=4,
                    same_entity_other=8, fact_templates=FACT_TEMPLATES_SHORT),
        SYSTEM_SHORT, assemble_end_ph),
    "v4_end_ph": lambda counts: (generate_v2(counts=counts, n_records=44),
                                 SYSTEM_SHORT, assemble_end_ph),
    # category-specific plain end instruction in bridge.assemble (no examples)
    "v7_short36_cat": lambda counts: (
        generate_v2(counts=counts, n_records=36, same_attr_per_attr=4,
                    same_entity_other=8, fact_templates=FACT_TEMPLATES_SHORT),
        SYSTEM_SHORT),
    "v7_easy44_cat": lambda counts: (generate_v2(counts=counts, n_records=44),
                                     SYSTEM_SHORT),
    "v8_short28_cat": lambda counts: (
        generate_v2(counts=counts, n_records=28, same_attr_per_attr=3,
                    same_entity_other=6, fact_templates=FACT_TEMPLATES_SHORT),
        SYSTEM_SHORT),
    "d3_bsize_cat": lambda counts: (bsize_tasks(counts), SYSTEM_SHORT),
    "d4_bsize_few": lambda counts: (bsize_tasks(counts), SYSTEM_SHORT,
                                    assemble_fewshot),
    "v9_short36_few": lambda counts: (
        generate_v2(counts=counts, n_records=36, same_attr_per_attr=4,
                    same_entity_other=8, fact_templates=FACT_TEMPLATES_SHORT),
        SYSTEM_SHORT, assemble_fewshot),
    "v9_easy44_few": lambda counts: (generate_v2(counts=counts, n_records=44),
                                     SYSTEM_SHORT, assemble_fewshot),
    "v10_fewconf36": lambda counts: (
        generate_v2(counts=counts, n_records=36, same_attr_per_attr=2,
                    same_entity_other=4, fact_templates=FACT_TEMPLATES_SHORT),
        SYSTEM_SHORT, assemble_fewshot),
    "v11_shortnotes36": lambda counts: (
        generate_v2(counts=counts, n_records=36, same_attr_per_attr=4,
                    same_entity_other=8, fact_templates=FACT_TEMPLATES_SHORT,
                    note_templates=[
                        "The {team} team scheduled a {thing} maintenance window, weekend {n}.",
                        "A routine {thing} review by the {team} team finished, week {n}.",
                        "The {team} team updated {thing} guidance, bulletin {n}."]),
        SYSTEM_SHORT, assemble_fewshot),
    # CoT diagnostic: verifier unchanged in run; final-line scoring post-hoc.
    # Adopting this = verifier amendment (final-line extraction), for Keong.
    "v12_fewconf36_cot": lambda counts: (
        generate_v2(counts=counts, n_records=36, same_attr_per_attr=2,
                    same_entity_other=4, fact_templates=FACT_TEMPLATES_SHORT),
        SYSTEM_SHORT, assemble_cot),
    "d5_bsize_cot": lambda counts: (bsize_tasks(counts), SYSTEM_SHORT,
                                    assemble_cot),
    "v13_word36_few": lambda counts: (
        word_tasks(generate_v2(counts=counts, n_records=36,
                               same_attr_per_attr=2, same_entity_other=4,
                               fact_templates=FACT_TEMPLATES_SHORT)),
        SYSTEM_SHORT, assemble_word_few),
    "v13_word36_cot": lambda counts: (
        word_tasks(generate_v2(counts=counts, n_records=36,
                               same_attr_per_attr=2, same_entity_other=4,
                               fact_templates=FACT_TEMPLATES_SHORT)),
        SYSTEM_SHORT, assemble_word_cot),
}

if __name__ == "__main__":
    names = sys.argv[1:] or ["v1_rp"]
    print("load", bridge.loadavg1(), "slots idle", bridge.wait_idle(30), flush=True)
    for name in names:
        counts = (8, 8, 8)
        if name.endswith("_big"):  # confirmation-size run of a variant
            name = name[:-4]
            counts = (14, 13, 13)
        if name.endswith("_cot"):
            bridge.N_PREDICT = 160
        spec = VARIANTS[name](counts)
        tasks, system = spec[0], spec[1]
        assemble = spec[2] if len(spec) > 2 else None
        label = name if counts == (8, 8, 8) else name + "_big"
        run_variant(label, tasks, system, assemble)
