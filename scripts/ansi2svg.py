#!/usr/bin/env python3
"""Render ANSI-colored terminal output as a self-contained SVG.

Used to keep the README demo images in sync with the real output:

    rubicon check examples/checkout-en/spec.md --color always | python3 scripts/ansi2svg.py --title "rubicon check examples/checkout-en/spec.md" > docs/demo-pass.svg
"""
import argparse
import html
import re
import sys
import unicodedata

PALETTE = {
    "30": "#6e7681", "31": "#ff8b72", "32": "#8ee8ae", "33": "#ffcc90",
    "34": "#ffb49f", "35": "#bc8cff", "36": "#ffcc90", "37": "#fcf9f3",
    "90": "#6e7681", "91": "#ffa198", "92": "#56d364", "93": "#e3b341",
    "94": "#79c0ff", "95": "#d2a8ff", "96": "#56d4dd", "97": "#f0f6fc",
}
FG = "#fcf9f3"
NBSP = "\u00a0"
BG = "#22211e"
CSI = re.compile(r"\x1b\[([0-9;]*)m")


def width(ch):
    return 2 if unicodedata.east_asian_width(ch) in ("W", "F") else 1


def parse(line):
    """Yield (text, style) runs."""
    style = {"fg": None, "bold": False, "dim": False}
    pos = 0
    for m in CSI.finditer(line):
        if m.start() > pos:
            yield line[pos:m.start()], dict(style)
        for code in (m.group(1) or "0").split(";"):
            if code in ("0", ""):
                style = {"fg": None, "bold": False, "dim": False}
            elif code == "1":
                style["bold"] = True
            elif code == "2":
                style["dim"] = True
            elif code in PALETTE:
                style["fg"] = PALETTE[code]
        pos = m.end()
    if pos < len(line):
        yield line[pos:], dict(style)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--title", default="")
    ap.add_argument("--max-lines", type=int, default=0)
    ap.add_argument("--cols", type=int, default=0)
    args = ap.parse_args()
    lines = sys.stdin.read().rstrip("\n").split("\n")
    if args.max_lines and len(lines) > args.max_lines:
        lines = lines[: args.max_lines]
    cw, lh, pad, top = 8.4, 20, 24, 65
    plain = [CSI.sub("", l) for l in lines]
    cols = args.cols or max(sum(width(c) for c in l) for l in plain)
    cols = max(cols, 4 + sum(width(c) for c in args.title) * 15 / 14)
    w = int(cols * cw + pad * 2)
    h = int(top + len(lines) * lh + pad)
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" role="img" aria-label="{html.escape(args.title)}">',
        f'<rect width="{w}" height="{h}" rx="10" fill="{BG}"/>',
        f'<path stroke="#504d47" d="M0 46H{w}"/>',
        '<path d="M24 16l7 7-7 7m11 0h8" stroke="#ff7656" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>',
        f'<text x="55" y="28" fill="{FG}" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="15">{html.escape(args.title)}</text>',
        f'<g font-family="ui-monospace,SFMono-Regular,Menlo,Consolas,\'Noto Sans Mono CJK JP\',monospace" font-size="14" xml:space="preserve">',
    ]
    for i, line in enumerate(lines):
        y = top + i * lh + 4
        x = pad
        for text, st in parse(line):
            if not text:
                continue
            fill = st["fg"] or FG
            attrs = f'x="{x:.1f}" y="{y}" fill="{fill}"'
            if st["bold"]:
                attrs += ' font-weight="bold"'
            if st["dim"]:
                attrs += ' opacity="0.74"'
            n = sum(width(c) for c in text)
            attrs += f' textLength="{n * cw:.1f}" lengthAdjust="spacingAndGlyphs"'
            body = html.escape(text).replace(" ", NBSP)
            out.append(f"<text {attrs}>{body}</text>")
            x += n * cw
    out.append("</g></svg>")
    print("\n".join(out))


if __name__ == "__main__":
    main()
