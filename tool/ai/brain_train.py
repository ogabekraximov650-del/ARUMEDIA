#!/usr/bin/env python3
"""Asosiy miyya: `ai_brain/mem.jsonl` dagi yangi savol-javoblarni OG'IRLIKLARGA o'rgatadi.

UZ: bitta model (SmolLM2-135M) + to'planib boruvchi LoRA adapter. Har run:
yangi qatorlar olinadi -> LoRA davom etadi (resume) -> adapter yangilanadi.
Ya'ni bilim bazada emas, og'irliklarda qoladi. CPU (Actions), GPU kerak emas.
EN: continual LoRA training of the single base brain on new memory rows.
"""

import json
import os
import time

import torch
from datasets import Dataset
from peft import LoraConfig, PeftModel, get_peft_model
from transformers import AutoModelForCausalLM, AutoTokenizer, Trainer, TrainingArguments

BASE = os.environ.get("AI_BASE", "HuggingFaceTB/SmolLM2-135M")
MEM = "ai_brain/mem.jsonl"
ADAPTER = "ai_brain/adapter"
MARK = "ai_brain/trained.json"
GEN = "tool/ai/data/uz.jsonl"
MAXLEN = int(os.environ.get("AI_MAXLEN", "256"))
MAX_STEPS = int(os.environ.get("AI_MAX_STEPS", "600"))
LR = float(os.environ.get("AI_LR", "5e-4"))


def prompt_of(q):
    return f"### Savol:\n{q.strip()}\n\n### Javob:\n"


def read_mem():
    rows = []
    if os.path.exists(MEM):
        with open(MEM, encoding="utf-8") as f:
            for ln in f:
                ln = ln.strip()
                if not ln:
                    continue
                try:
                    r = json.loads(ln)
                except Exception:
                    continue
                if r.get("savol") and r.get("javob"):
                    rows.append(r)
    return rows


def read_general():
    rows = []
    if os.path.exists(GEN):
        with open(GEN, encoding="utf-8") as f:
            for ln in f:
                ln = ln.strip()
                if not ln:
                    continue
                try:
                    r = json.loads(ln)
                except Exception:
                    continue
                if r.get("instruction") and r.get("output"):
                    rows.append((r["instruction"], r["output"]))
                elif r.get("text"):
                    rows.append(r["text"])
    return rows


def load_pairs():
    mark = {}
    if os.path.exists(MARK):
        try:
            mark = json.load(open(MARK, encoding="utf-8"))
        except Exception:
            mark = {}
    done = int(mark.get("done") or 0)
    rows = read_mem()
    return rows[:done], rows[done:], done


class Collator:
    def __init__(self, pad_id):
        self.pad_id = pad_id

    def __call__(self, feats):
        n = max(len(f["input_ids"]) for f in feats)
        ids, lab, att = [], [], []
        for f in feats:
            k = n - len(f["input_ids"])
            ids.append(list(f["input_ids"]) + [self.pad_id] * k)
            lab.append(list(f["labels"]) + [-100] * k)
            att.append(list(f["attention_mask"]) + [0] * k)
        return {"input_ids": torch.tensor(ids, dtype=torch.long),
                "labels": torch.tensor(lab, dtype=torch.long),
                "attention_mask": torch.tensor(att, dtype=torch.long)}


def encode(tok, pairs, general):
    texts = []
    for r in pairs:
        texts.append((prompt_of(r["savol"]), r["javob"].strip()))
    for g in general:
        if isinstance(g, tuple):
            texts.append(g)
        else:
            texts.append(("", g))

    ids, labs, att = [], [], []
    for p, a in texts:
        pi = tok(p, add_special_tokens=False)["input_ids"] if p else []
        ai = tok(a + tok.eos_token, add_special_tokens=False)["input_ids"]
        x = (pi + ai)[:MAXLEN]
        lab = ([-100] * len(pi) + ai)[:MAXLEN]
        if not ai or len(lab) <= len([v for v in lab if v == -100]):
            continue
        ids.append(x)
        labs.append(lab)
        att.append([1] * len(x))
    return Dataset.from_dict({"input_ids": ids, "labels": labs, "attention_mask": att})


def main():
    t0 = time.time()
    torch.set_num_threads(max(1, os.cpu_count() or 2))
    old, new, done = load_pairs()
    print(f"xotira: {len(old) + len(new)} qator, yangi: {len(new)}, oldin o'qitilgan: {done}", flush=True)

    general = read_general()
    if not new and not general:
        print("yangi ma'lumot yo'q — o'qitish shart emas", flush=True)
        return 0
    if not new:
        print("yangi savol-javob yo'q — faqat umumiy matn bilan davom etiladi", flush=True)

    tok = AutoTokenizer.from_pretrained(BASE)
    if tok.pad_token is None:
        tok.pad_token = tok.eos_token
    model = AutoModelForCausalLM.from_pretrained(BASE, torch_dtype=torch.float32)
    model.config.use_cache = False
    if os.path.exists(os.path.join(ADAPTER, "adapter_config.json")):
        print("mavjud adapter davom ettiriladi (resume)", flush=True)
        model = PeftModel.from_pretrained(model, ADAPTER, is_trainable=True)
    else:
        cfg = LoraConfig(r=8, lora_alpha=16, lora_dropout=0.05, bias="none",
                         task_type="CAUSAL_LM",
                         target_modules=["q_proj", "k_proj", "v_proj", "o_proj"])
        model = get_peft_model(model, cfg)
    model.print_trainable_parameters()

    ds = encode(tok, new, general)
    if len(ds) == 0:
        print("o'qitish uchun namuna yo'q", flush=True)
        return 0
    print(f"namunalar: {len(ds)}", flush=True)

    steps = min(MAX_STEPS, max(200, 2 * len(ds)))
    args = TrainingArguments(
        output_dir="tool/ai/out", max_steps=steps,
        per_device_train_batch_size=4, gradient_accumulation_steps=2,
        learning_rate=LR, logging_steps=25, save_strategy="no",
        report_to=[], use_cpu=True, dataloader_num_workers=0, warmup_steps=10,
    )
    tr = Trainer(model=model, args=args, train_dataset=ds,
                 data_collator=Collator(tok.pad_token_id))
    tr.train()

    os.makedirs(ADAPTER, exist_ok=True)
    model.save_pretrained(ADAPTER)
    tok.save_pretrained(ADAPTER)
    json.dump({"done": len(old) + len(new), "steps": steps,
               "at": int(time.time())}, open(MARK, "w"))

    model.eval()
    probe = new[-3:] if new else []
    for r in probe:
        p = prompt_of(r["savol"])
        ids = tok(p, return_tensors="pt")
        with torch.no_grad():
            out = model.generate(**ids, max_new_tokens=48, do_sample=False,
                                 repetition_penalty=1.3, no_repeat_ngram_size=4,
                                 pad_token_id=tok.pad_token_id)
        got = tok.decode(out[0][ids["input_ids"].shape[1]:], skip_special_tokens=True)
        print(f"\n>> {r['savol']}\n   kutildi: {r['javob'].strip()[:80]}\n   javob:   {got.strip()[:120]}",
              flush=True)
    print(f"\nadapter yangilandi: {ADAPTER}; jami {int(time.time() - t0)} s", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
