#!/usr/bin/env python3
"""NOLDAN neyron model (char-level transformer) — o'zbekcha matnda o'qitiladi.

UZ: hech qanday tayyor model ishlatilmaydi: arxitektura, lug'at va og'irliklar
noldan (random) boshlanadi. Maqsad — o'zbekcha matn statistikasini o'rganish;
keyin suhbat ma'lumoti bilan davom ettiriladi.
EN: a from-scratch char-level GPT trained on Uzbek text (no pretrained weights).
"""

import math
import os
import re
import time
import urllib.request

import torch
import torch.nn as nn
import torch.nn.functional as F

OUT = "tool/ai/scratch"
TXT = f"{OUT}/uz.txt"
URL = os.environ.get("UZ_URL", "https://dumps.wikimedia.org/uzwiki/latest/uzwiki-latest-pages-articles.xml.bz2")
MAX_CHARS = int(os.environ.get("AI_CHARS", "6000000"))
STEPS = int(os.environ.get("AI_STEPS", "900"))
BLOCK = int(os.environ.get("AI_BLOCK", "192"))
BATCH = int(os.environ.get("AI_BATCH", "32"))
N_LAYER = int(os.environ.get("AI_LAYERS", "4"))
N_HEAD = int(os.environ.get("AI_HEADS", "4"))
N_EMBD = int(os.environ.get("AI_EMBD", "192"))
LR = float(os.environ.get("AI_LR", "3e-3"))


UA = ("ARUmediatv-bot/1.0 (from-scratch model training; "
      "https://github.com/ogabekraximov650-del/ARUGRAM)")


def fetch_text():
    os.makedirs(OUT, exist_ok=True)
    if os.path.exists(TXT) and os.path.getsize(TXT) > 100_000:
        print(f"matn bor: {os.path.getsize(TXT)} bayt")
        return
    print("o'zbekcha matn yuklanmoqda (uz.wikipedia dump)...")
    req = urllib.request.Request(URL, headers={"User-Agent": UA})
    raw = urllib.request.urlopen(req, timeout=300).read()
    print(f"yuklandi: {len(raw)} bayt (siqilgan)")
    import bz2
    xml = bz2.decompress(raw).decode("utf-8", errors="replace")
    # Wiki matnidan toza matn: teglar va izohlarni olib tashlash
    txt = re.sub(r"<[^>]+>", " ", xml)
    txt = re.sub(r"\{\{[^{}]*\}\}", " ", txt)
    txt = re.sub(r"\[\[(?:[^|\]]*\|)?([^\]]+)\]\]", r"\1", txt)
    txt = re.sub(r"[ \t]+", " ", txt)
    txt = re.sub(r"\n{2,}", "\n", txt)
    txt = txt[:MAX_CHARS]
    with open(TXT, "w", encoding="utf-8") as f:
        f.write(txt)
    print(f"toza matn: {len(txt)} belgi -> {TXT}")


class Block(nn.Module):
    def __init__(self, n_embd, n_head):
        super().__init__()
        self.ln1 = nn.LayerNorm(n_embd)
        self.attn = nn.MultiheadAttention(n_embd, n_head, batch_first=True)
        self.ln2 = nn.LayerNorm(n_embd)
        self.mlp = nn.Sequential(nn.Linear(n_embd, 4 * n_embd), nn.GELU(),
                                 nn.Linear(4 * n_embd, n_embd))

    def forward(self, x):
        h = self.ln1(x)
        a, _ = self.attn(h, h, h, need_weights=False,
                         attn_mask=torch.triu(torch.ones(h.size(1), h.size(1),
                                                         device=h.device), 1).bool())
        x = x + a
        return x + self.mlp(self.ln2(x))


class GPT(nn.Module):
    def __init__(self, vocab):
        super().__init__()
        self.tok = nn.Embedding(vocab, N_EMBD)
        self.pos = nn.Embedding(BLOCK, N_EMBD)
        self.blocks = nn.Sequential(*[Block(N_EMBD, N_HEAD) for _ in range(N_LAYER)])
        self.ln = nn.LayerNorm(N_EMBD)
        self.head = nn.Linear(N_EMBD, vocab)

    def forward(self, idx, targets=None):
        b, t = idx.shape
        x = self.tok(idx) + self.pos(torch.arange(t, device=idx.device))[None]
        x = self.blocks(x)
        logits = self.head(self.ln(x))
        if targets is None:
            return logits, None
        return logits, F.cross_entropy(logits.view(-1, logits.size(-1)),
                                       targets.reshape(-1))


@torch.no_grad()
def sample(model, stoi, itos, prompt="O'zbekiston", n=120):
    model.eval()
    idx = torch.tensor([[stoi.get(c, 0) for c in prompt]], dtype=torch.long)
    for _ in range(n):
        logits, _ = model(idx[:, -BLOCK:])
        probs = F.softmax(logits[:, -1, :] / 0.9, dim=-1)
        nxt = torch.multinomial(probs, 1)
        idx = torch.cat([idx, nxt], dim=1)
    model.train()
    return "".join(itos[i] for i in idx[0].tolist())


def main():
    t0 = time.time()
    torch.manual_seed(1337)
    torch.set_num_threads(max(1, os.cpu_count() or 2))
    fetch_text()
    text = open(TXT, encoding="utf-8").read()
    chars = sorted(set(text))
    stoi = {c: i for i, c in enumerate(chars)}
    itos = {i: c for c, i in stoi.items()}
    print(f"lug'at: {len(chars)} belgi, matn: {len(text)} belgi")
    data = torch.tensor([stoi[c] for c in text], dtype=torch.long)

    model = GPT(len(chars))
    n_par = sum(p.numel() for p in model.parameters())
    print(f"model: {n_par / 1e6:.2f}M parametr (NOLDAN, random init)")
    opt = torch.optim.AdamW(model.parameters(), lr=LR, betas=(0.9, 0.95))
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=LR, total_steps=STEPS,
                                                pct_start=0.1)

    for step in range(1, STEPS + 1):
        ix = torch.randint(len(data) - BLOCK - 1, (BATCH,))
        x = torch.stack([data[i:i + BLOCK] for i in ix])
        y = torch.stack([data[i + 1:i + BLOCK + 1] for i in ix])
        _, loss = model(x, y)
        opt.zero_grad(set_to_none=True)
        loss.backward()
        torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
        opt.step()
        sched.step()
        if step % 25 == 0 or step == 1:
            print(f"step {step}/{STEPS} loss={loss.item():.3f} "
                  f"({int(time.time() - t0)} s)", flush=True)
        if step % 300 == 0:
            print("namuna:", sample(model, stoi, itos)[:160].replace("\n", " "))

    print(f"\nTAYYOR: {STEPS} step, {int(time.time() - t0)} s, "
          f"yakuniy loss={loss.item():.3f}")
    for p in ("O'zbekiston", "Salom", "Anime"):
        print(f">> {p} → {sample(model, stoi, itos, p, 100).replace(chr(10), ' ')}")
    os.makedirs(f"{OUT}/model", exist_ok=True)
    torch.save({"state": model.state_dict(), "chars": chars}, f"{OUT}/model/scratch.pt")
    print("model saqlandi:", f"{OUT}/model/scratch.pt")


if __name__ == "__main__":
    main()
