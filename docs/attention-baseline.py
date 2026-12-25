"""Attention load on this desk, from Claude Code transcripts (last N days).

Person prompts are user entries typed by the person in interactive sessions
(entrypoint 'cli'); Helper / SDK sessions are skipped. For each prompt after
the first: wait = prompt time - end of the previous turn (last assistant entry
before the prompt); work = that turn's length.
"""
import json, os, sys, glob, time, statistics as st
from datetime import datetime
from collections import defaultdict

ROOT = os.path.expanduser("~/.claude/projects")
DAYS = int(sys.argv[1]) if len(sys.argv) > 1 else 30
cut = time.time() - DAYS * 86400
SKIP = ("<local-command", "<task-notification", "<system-reminder", "The imperatorium plugin sent",
        "Caveat:", "[Request interrupted", "<command-message>", "This session is being continued")

def ts(s):
    return datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp()

sessions = {}
for f in glob.glob(os.path.join(ROOT, "*", "*.jsonl")):
    if os.path.getmtime(f) < cut:
        continue
    prompts, asst, entry = [], [], None
    with open(f, encoding="utf-8", errors="replace") as fh:
        for line in fh:
            if '"timestamp"' not in line:
                continue
            try:
                e = json.loads(line)
            except Exception:
                continue
            t = e.get("timestamp")
            if not t or e.get("isSidechain"):
                continue
            t = ts(t)
            if t < cut:
                continue
            if e.get("type") == "assistant":
                asst.append(t)
            elif e.get("type") == "user" and not e.get("isMeta"):
                if entry is None:
                    entry = e.get("entrypoint")
                c = e.get("message", {}).get("content")
                if isinstance(c, list):
                    if any(isinstance(b, dict) and b.get("type") == "tool_result" for b in c):
                        continue
                    c = " ".join(b.get("text", "") for b in c if isinstance(b, dict) and b.get("type") == "text")
                if not isinstance(c, str) or not c.strip() or c.lstrip().startswith(SKIP):
                    continue
                prompts.append(t)
    if entry and entry.startswith("sdk"):
        continue
    if prompts:
        sessions[f] = (sorted(prompts), sorted(asst))

episodes = []  # (prompt_t, session, wait, work)
turns = []     # (start, end, session) person-started turns
import bisect
for s, (P, A) in sessions.items():
    for i, p in enumerate(P):
        nxt = P[i + 1] if i + 1 < len(P) else float("inf")
        j = bisect.bisect_left(A, nxt) - 1
        if j >= 0 and A[j] > p:
            turns.append((p, A[j], s))
        if i == 0:
            continue
        j = bisect.bisect_left(A, p) - 1
        if j >= 0 and A[j] > P[i - 1]:
            episodes.append((p, s, p - A[j], A[j] - P[i - 1]))

allp = sorted((p, s) for s, (P, _) in sessions.items() for p in P)
q = lambda xs, k: sorted(xs)[min(len(xs) - 1, int(k * len(xs)))] if xs else float("nan")
m = lambda x: f"{x/60:.1f}m"
print(f"window: {DAYS} days; interactive sessions with prompts: {len(sessions)}; person prompts: {len(allp)}")

hours = defaultdict(list)
for p, s in allp:
    hours[int(p // 3600)].append(s)
act = list(hours.values())
print(f"active hours (>=1 prompt): {len(act)}; prompts/active hour median {st.median(map(len, act)):.0f}, p90 {q([len(h) for h in act], .9)}")
print(f"distinct sessions prompted per active hour: median {st.median(len(set(h)) for h in act):.0f}, p90 {q([len(set(h)) for h in act], .9)}, max {max(len(set(h)) for h in act)}")
sw = sum(1 for a, b in zip(allp, allp[1:]) if a[1] != b[1] and b[0] - a[0] < 1800)
same = sum(1 for a, b in zip(allp, allp[1:]) if a[1] == b[1] and b[0] - a[0] < 1800)
print(f"consecutive prompts within 30 min: to a different session {sw}, same session {same} ({sw/(sw+same):.0%} switches)")
gaps = [b[0] - a[0] for a, b in zip(allp, allp[1:]) if b[0] - a[0] < 1800]
print(f"gap between consecutive prompts (any session, <30m): median {gaps and st.median(gaps):.0f}s, p25 {q(gaps,.25):.0f}s")

W = [w for _, _, w, _ in episodes]
K = [k for _, _, _, k in episodes]
print(f"turn length (agent works alone): median {m(st.median(K))}, p75 {m(q(K,.75))}, p90 {m(q(K,.9))}")
print(f"wait for the person after a turn ends: median {m(st.median(W))}, p75 {m(q(W,.75))}, p90 {m(q(W,.9))}")
short = [w for w in W if w < 4 * 3600]
print(f"  (waits under 4h: n={len(short)}, median {m(st.median(short))}, p75 {m(q(short,.75))})")

# concurrency at each prompt: other sessions mid-turn, and other sessions finished-and-awaiting a later reply
def busy(t, me):
    return sum(1 for a, b, s in turns if s != me and a <= t < b)
ends = []  # (end_of_turn, next_prompt, session) waits under 4h
for p, s, w, _ in episodes:
    if w < 4 * 3600:
        ends.append((p - w, p, s))
def queued(t, me):
    return sum(1 for a, b, s in ends if s != me and a <= t < b)
buck = defaultdict(list)
for p, s, w, _ in episodes:
    if w < 4 * 3600:
        n = queued(p - w, s)
        buck[min(n, 4)].append(w)
print("wait by how many OTHER sessions were already waiting when this turn ended:")
for n in sorted(buck):
    xs = buck[n]
    print(f"  {n}{'+' if n == 4 else ''} waiting: n={len(xs):4d}  median {m(st.median(xs))}  p75 {m(q(xs,.75))}")
cw = [busy(p, s) for p, s in allp]
cq = [queued(p, s) for p, s in allp]
print(f"at each prompt, other sessions working: median {st.median(cw)}, p90 {q(cw,.9)}, max {max(cw)}; other sessions waiting on you: median {st.median(cq)}, p90 {q(cq,.9)}, max {max(cq)}")
util = sum(1 for g in gaps if g < 120) / max(1, len(gaps))
print(f"share of consecutive prompts under 2 min apart (back-to-back servicing): {util:.0%}")
