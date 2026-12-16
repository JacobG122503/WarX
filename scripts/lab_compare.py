#!/usr/bin/env python3
"""Sets two lab scoreboards side by side: scripts/lab_compare.py [old] [new]
(target/lab/head.tsv and now.tsv by default). Lists the measures that moved
by more than the noise, worse first."""
import sys
FLOOR = {"idle%": 2.0, "walled%": 0.5, "turns/min": 0.05, "buzz%": 0.3, "ditherers%": 0.5, "spin%": 0.3, "quiet": 10.0, "left": 0.05, "foes_left": 0.05}
UP_IS_WORSE = {"left": False, "foes_left": False}
def load(p):
    d = {}
    for l in open(p):
        f = l.rstrip("\n").split("\t")
        d[(f[0], f[1])] = (float(f[2]), float(f[3]))
    return d
a = load(sys.argv[1] if len(sys.argv) > 1 else "target/lab/head.tsv")
b = load(sys.argv[2] if len(sys.argv) > 2 else "target/lab/now.tsv")
rows = []
for k, (m1, s1) in b.items():
    if k not in a:
        continue
    m0, s0 = a[k]
    d = m1 - m0
    if abs(d) <= max(FLOOR.get(k[1], 0), s0 + s1):
        continue
    bad = (d > 0) == UP_IS_WORSE.get(k[1], True)
    rows.append((not bad, k[0], k[1], m0, m1))
for good, name, m, m0, m1 in sorted(rows):
    print(f"{'better' if good else 'WORSE '} {name:<52} {m:>10} {m0:9.2f} -> {m1:9.2f}")
print(f"-- {sum(1 for r in rows if not r[0])} worse, {sum(1 for r in rows if r[0])} better")
