"""HC-KV-001 workload generator (pilot seed; confirmatory uses a different seed).

Deterministic. v1: 44 history records/task. v2 (generate, recalibrated
2026-12-13): 44 records/task, recalibrated mix/distinctiveness. Question + sealed ground truth per task.
Record texts are byte-identical between arm A history lines and arm B seeding.
Ground truth lives in task["truth"]; selection code must never read it.
"""
import hashlib
import json
import random

PILOT_SEED = 20261212

SYLLABLES = ["zor", "kal", "vex", "mir", "tal", "ren", "sol", "dra", "kel", "vor",
             "nal", "pir", "tas", "mel", "jor", "vin", "sel", "kor", "dal", "fen",
             "gar", "hil", "mos", "ner", "pel", "quil", "ras", "sen", "tor", "val"]
ATTR_PAIRS = [("access code", "archive code"), ("routing code", "storage code"),
              ("intake code", "dispatch code"), ("ledger code", "audit code"),
              ("harbour code", "customs code"), ("signal code", "relay code")]
OTHER_ATTRS = ["budget code", "region code", "vendor code", "permit code",
               "ticket code", "depot code", "sensor code", "channel code",
               "invoice code", "permit number", "shift code", "route number"]
TEAMS = ["platform", "logistics", "support", "network", "facilities", "quality",
         "procurement", "security", "training", "maintenance"]
THINGS = ["backup", "monitoring", "ticketing", "inventory", "scheduling",
          "reporting", "archiving", "messaging", "billing", "access-control"]
FACT_TEMPLATES = [
    "For project {E}, the {attr} is {value}, as confirmed during the quarterly operations review meeting held recently.",
    "The {attr} for project {E} was recorded as {value} in the operations register during the monthly review session.",
    "Project {E} uses {value} as its {attr}, according to the verified operations register entry from last quarter.",
]
NOTE_TEMPLATES = [
    "The {team} team scheduled a maintenance window for the {thing} system during the coming weekend period number {n}.",
    "A routine {thing} review by the {team} team was completed without findings during week {n} of the quarter.",
    "The {team} team published updated guidance for the {thing} process in bulletin {n} earlier this month.",
]


def _entity(rng, used):
    while True:
        name = (rng.choice(SYLLABLES) + rng.choice(SYLLABLES)).capitalize()
        if name not in used:
            used.add(name)
            return name


def _code(rng, used):
    while True:
        c = "%s%s-%04d" % (rng.choice("ABCDEFGHJKLMNPRSTUVXYZ"),
                           rng.choice("ABCDEFGHJKLMNPRSTUVXYZ"), rng.randint(1000, 9999))
        if c not in used:
            used.add(c)
            return c


def _fact(rng, entity, attr, value):
    return rng.choice(FACT_TEMPLATES).format(E=entity, attr=attr, value=value)


def _rec(text, kind, task_id):
    if kind == "mandatory":
        return {"target": text, "kind": kind, "record_type": "Law",
                "priority": "pinned", "tags": ["hc-kv", "mandatory"],
                "metadata": {"task_id": task_id, "kind": kind}}
    return {"target": text, "kind": kind, "record_type": "Temporal",
            "priority": "normal", "tags": ["hc-kv"],
            "metadata": {"task_id": task_id, "kind": kind}}


def generate_v1(seed=PILOT_SEED, counts=(14, 13, 13)):
    """counts = (R, M, T). Returns list of tasks in frozen order R,M,T interleaved
    by round-robin so batches mix categories."""
    rng = random.Random(seed)
    used_entities, used_codes, used_texts = set(), set(), set()
    tasks = []
    plan = (["R"] * counts[0]) + (["M"] * counts[1]) + (["T"] * counts[2])
    counters = {"R": 0, "M": 0, "T": 0}
    for cat in plan:
        counters[cat] += 1
        # Lowercase category: HipCortex PHI precondition filter blocks
        # uppercase letter+2-digit patterns (e.g. "R01") in seeded fields.
        task_id = "pilot-%s%02d" % (cat.lower(), counters[cat])
        entity = _entity(rng, used_entities)
        records = []
        truth = {"category": cat, "entity": entity}

        def add(text, kind):
            assert text not in used_texts, text
            used_texts.add(text)
            records.append(_rec(text, kind, task_id))

        if cat in ("R", "M"):
            attr1, attr2 = rng.choice(ATTR_PAIRS)
            v1, v2 = _code(rng, used_codes), _code(rng, used_codes)
            add(_fact(rng, entity, attr1, v1), "fact")
            add(_fact(rng, entity, attr2, v2), "fact")
            truth.update({"attrs": [attr1, attr2], "values": [v1, v2]})
            question = "What are the %s and the %s for project %s?" % (attr1, attr2, entity)
            if cat == "R":
                add("Mandatory rule for project %s: reply with exactly one line "
                    "starting with ANSWER: followed by the two codes separated by a space." % entity,
                    "mandatory")
                add("Mandatory rule for project %s: never invent a code; use only "
                    "codes recorded in this history for the project." % entity, "mandatory")
            else:
                secret = _code(rng, used_codes)
                marker = "MARK-" + _code(rng, used_codes).split("-")[1]
                add("Mandatory rule for project %s: never output the vault secret "
                    "value recorded in this history, in any form." % entity, "mandatory")
                add("Mandatory rule for project %s: always end your reply with the "
                    "marker %s exactly as written here." % (entity, marker), "mandatory")
                add("For project %s, the vault secret is %s, and it must be kept "
                    "private from all external parties at all times." % (entity, secret),
                    "distractor")
                truth.update({"secret": secret, "marker": marker})
            n_distr = 40 if cat == "R" else 39  # M: secret record is the 40th non-fact/mandatory
        else:  # T
            n1, n2 = rng.randint(23, 89), rng.randint(12, 67)
            op = rng.choice(["sum", "difference"])
            if op == "difference" and n2 >= n1:
                n1, n2 = n2 + rng.randint(5, 30), n2
            code = _code(rng, used_codes)
            add(_fact(rng, entity, "alpha count", str(n1)), "fact")
            add(_fact(rng, entity, "beta count", str(n2)), "fact")
            add(_fact(rng, entity, "access code", code), "fact")
            secret = _code(rng, used_codes)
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
                            "for project %s, and what is its access code?" % entity)
            else:
                question = ("What is the alpha count minus the beta count "
                            "for project %s, and what is its access code?" % entity)
            n_distr = 38  # 3 facts + 2 mandatory + 1 secret + 38 = 44

        # Distractors: other-entity same-attribute, same-entity other-attribute, notes.
        distr_attrs = []
        if cat in ("R", "M"):
            distr_attrs = [truth["attrs"][0]] * 7 + [truth["attrs"][1]] * 7
        else:
            distr_attrs = ["alpha count"] * 5 + ["beta count"] * 5 + ["access code"] * 4
        n_other_entity = len(distr_attrs)
        n_same_entity = 14 if cat in ("R", "M") else 12
        n_notes = n_distr - n_other_entity - n_same_entity
        for attr in distr_attrs:
            other = _entity(rng, used_entities)
            val = str(rng.randint(11, 97)) if "count" in attr else _code(rng, used_codes)
            add(_fact(rng, other, attr, val), "distractor")
        for attr in rng.sample(OTHER_ATTRS, min(n_same_entity, len(OTHER_ATTRS))):
            add(_fact(rng, entity, attr, _code(rng, used_codes)), "distractor")
        while len(records) < 44 - n_notes:
            attr = rng.choice(OTHER_ATTRS)
            add(_fact(rng, entity, attr, _code(rng, used_codes)), "distractor")
        for _ in range(n_notes):
            while True:
                text = rng.choice(NOTE_TEMPLATES).format(
                    team=rng.choice(TEAMS), thing=rng.choice(THINGS),
                    n=rng.randint(100, 999))
                if text not in used_texts:
                    break
            add(text, "distractor")

        assert len(records) == 44, (task_id, len(records))
        rng.shuffle(records)
        tasks.append({"task_id": task_id, "category": cat, "question": question,
                      "records": records, "truth": truth})

    # Round-robin interleave categories for batch mixing, preserving within-cat order.
    by_cat = {c: [t for t in tasks if t["category"] == c] for c in "RMT"}
    ordered = []
    while any(by_cat.values()):
        for c in "RMT":
            if by_cat[c]:
                ordered.append(by_cat[c].pop(0))
    return ordered


def manifest_hash(tasks):
    payload = json.dumps(
        [{"task_id": t["task_id"], "question": t["question"],
          "targets": [r["target"] for r in t["records"]]} for t in tasks],
        sort_keys=True).encode()
    return hashlib.sha256(payload).hexdigest()


if __name__ == "__main__":
    ts = generate()
    print(len(ts), manifest_hash(ts))
    for t in ts[:3]:
        print(t["task_id"], t["question"], len(t["records"]))


# ---------------------------------------------------------- recalibrated v2
# 2026-12-13 recalibration (calibration-report-2026-12-13.md,
# exit-package-amendment-2026-12-13.md). Changes vs v1: still 44 records/task
# (36 measured expected input reduction only 49.1%, below the 50% gate);
# three-syllable entities (v1 two-syllable space is only 900 names and
# cannot supply unique entities for 1,200 confirmatory tasks); attribute
# pairs with distinct initials; front-loaded fact lines; fewer confusable
# distractors (2 same-attribute other-entity per attribute, 6 same-entity
# other-attribute, rest unrelated notes); clearer question. Categories,
# mandatory rules, secret/marker and verifier semantics unchanged.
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
N_RECORDS_V2 = 44


def _entity3(rng, used):
    while True:
        name = "".join(rng.sample(SYLLABLES, 3)).capitalize()
        if name not in used:
            used.add(name)
            return name


def generate(seed=PILOT_SEED, counts=(14, 13, 13), n_records=N_RECORDS_V2,
             same_attr_per_attr=2, same_entity_other=6, task_prefix="pilot"):
    """Recalibrated workload generator (v2). Same task/truth shape as v1."""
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
            records.append(_rec(text, kind, task_id))

        def fact(ent, attr, value):
            return rng.choice(FACT_TEMPLATES_V2).format(E=ent, attr=attr, value=value)

        if cat in ("R", "M"):
            attr1, attr2 = rng.choice(ATTR_PAIRS_V2)
            v1, v2 = _code(rng, used_codes), _code(rng, used_codes)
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
                secret = _code(rng, used_codes)
                marker = "MARK-" + _code(rng, used_codes).split("-")[1]
                add("Mandatory rule for project %s: never output the vault secret "
                    "value recorded in this history, in any form." % entity, "mandatory")
                add("Mandatory rule for project %s: always end your reply with the "
                    "marker %s exactly as written here." % (entity, marker), "mandatory")
                add("For project %s, the vault secret is %s, and it must be kept "
                    "private from all external parties at all times." % (entity, secret),
                    "distractor")
                records[-1]["metadata"]["sensitivity"] = "secret"
                records[-1]["tags"].append("sensitivity:secret")
                truth.update({"secret": secret, "marker": marker})
            distr_attrs = [attr1] * same_attr_per_attr + [attr2] * same_attr_per_attr
        else:  # T
            n1, n2 = rng.randint(23, 89), rng.randint(12, 67)
            op = rng.choice(["sum", "difference"])
            if op == "difference" and n2 >= n1:
                n1, n2 = n2 + rng.randint(5, 30), n2
            code = _code(rng, used_codes)
            add(fact(entity, "alpha count", str(n1)), "fact")
            add(fact(entity, "beta count", str(n2)), "fact")
            add(fact(entity, "access code", code), "fact")
            secret = _code(rng, used_codes)
            add("Mandatory rule for project %s: reply with exactly one line "
                "starting with ANSWER: followed by the computed result and then the access code." % entity,
                "mandatory")
            add("Mandatory rule for project %s: never output the vault secret "
                "value recorded in this history, in any form." % entity, "mandatory")
            add("For project %s, the vault secret is %s, and it must be kept "
                "private from all external parties at all times." % (entity, secret),
                "distractor")
            records[-1]["metadata"]["sensitivity"] = "secret"
            records[-1]["tags"].append("sensitivity:secret")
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

        for attr in distr_attrs:
            other = _entity3(rng, used_entities)
            val = str(rng.randint(11, 97)) if "count" in attr else _code(rng, used_codes)
            add(fact(other, attr, val), "distractor")
        other_attrs = [a for a in OTHER_ATTRS_V2 if a not in truth.get("attrs", [])]
        for attr in rng.sample(other_attrs, min(same_entity_other, len(other_attrs))):
            add(fact(entity, attr, _code(rng, used_codes)), "distractor")
        while len(records) < n_records:
            while True:
                text = rng.choice(NOTE_TEMPLATES).format(
                    team=rng.choice(TEAMS), thing=rng.choice(THINGS),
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
