"""Per-system and per-schedule time from a Bevy `trace_chrome` file.

    python3 -I trace-split.py <trace.json> [frames] [match]

The window is the last `frames` runs of the Main schedule (default 120).
Schedule rows are wall time on the thread that ran them; system rows are the
sum of every run of that system in the window, whatever thread it ran on, so
systems that ran in parallel add up to more than the frame.
With `match`, the system table lists every system whose name contains it
instead of the thirty largest.
"""
import collections
import json
import sys

events = json.load(open(sys.argv[1]))
frames = int(sys.argv[2]) if len(sys.argv) > 2 else 120
match = sys.argv[3] if len(sys.argv) > 3 else None
mains = [e["ts"] for e in events if e.get("ph") == "B" and e["name"] == "schedule: name=Main"]
start = mains[-frames]
stacks = collections.defaultdict(list)
systems = collections.Counter()
schedules = collections.Counter()
for e in events:
    if e.get("ph") not in ("B", "E") or e["ts"] < start:
        continue
    key = (e["pid"], e["tid"])
    if e["ph"] == "B":
        stacks[key].append(e)
        continue
    if not stacks[key]:
        continue
    begin = stacks[key].pop()
    took = e["ts"] - begin["ts"]
    name = begin["name"]
    if name.startswith("system: name="):
        systems[name[len("system: name="):].strip('"')] += took
    elif name.startswith("schedule: name="):
        schedules[name[len("schedule: name="):]] += took
    elif name.startswith("sub app: name="):
        schedules["sub app " + name[len("sub app: name="):]] += took
print(f"window: last {frames} Main runs, {(events[-1]['ts'] - start) / 1000:.0f} ms")
print("\n| schedule | ms per frame |\n| --- | --- |")
for name, took in schedules.most_common(14):
    print(f"| {name} | {took / frames / 1000:.3f} |")
print("\n| system | ms per frame |\n| --- | --- |")
rows = systems.most_common() if match else systems.most_common(30)
for name, took in rows:
    if match and match not in name:
        continue
    print(f"| `{name[:110]}` | {took / frames / 1000:.3f} |")
