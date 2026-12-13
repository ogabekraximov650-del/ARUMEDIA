#!/usr/bin/env python3
"""Ikkinchi akkauntga ko'chirish uchun AI fayllarini /tmp/out ga yig'adi."""

import os
import shutil

OUT = "/tmp/out"
BR = os.environ.get("BR", "ai-brain")
ROOT = os.getcwd()


def main():
    shutil.rmtree(OUT, ignore_errors=True)
    os.makedirs(os.path.join(OUT, ".github/workflows"), exist_ok=True)
    os.makedirs(os.path.join(OUT, "ci"), exist_ok=True)

    shutil.copytree(os.path.join(ROOT, "brain"), os.path.join(OUT, "brain"),
                    ignore=shutil.ignore_patterns("target", "brain.bin"))
    shutil.copytree(os.path.join(ROOT, "tool/ai"), os.path.join(OUT, "tool/ai"),
                    ignore=shutil.ignore_patterns("__pycache__"))
    shutil.copytree(os.path.join(ROOT, "ai_brain"), os.path.join(OUT, "ai_brain"))
    shutil.copy2(os.path.join(ROOT, "ci/ai_bot.json"), os.path.join(OUT, "ci/ai_bot.json"))

    wf = open(os.path.join(ROOT, ".github/workflows/ai-bot.yml"), encoding="utf-8").read()
    wf = wf.replace("      - uses: actions/checkout@v4\n        with:\n          fetch-depth: 0",
                    f"      - uses: actions/checkout@v4\n        with:\n          fetch-depth: 0\n"
                    f"          ref: {BR}")
    wf = wf.replace("ENCODE_TOKEN: ${{ secrets.ENCODE_TOKEN }}",
                    "ENCODE_TOKEN: ${{ secrets.ENCODE_TOKEN }}\n      AI_BRANCH: " + BR)
    wf = wf.replace("git push -q origin HEAD:main", "git push -q origin HEAD:${{ env.AI_BRANCH }}")
    open(os.path.join(OUT, ".github/workflows/ai-bot.yml"), "w", encoding="utf-8").write(wf)
    print("ai-bot.yml branch:", BR, "| ref:", "ref: " + BR in wf)


if __name__ == "__main__":
    main()
