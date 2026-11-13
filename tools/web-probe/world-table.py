"""Turn `world-frames` JSON lines into Markdown tables.

    python3 -I tools/web-probe/world-table.py <world-frames.jsonl> [label...]

One table of frame, main-world, render-world and GPU time per scene and
segment, one of what each view draws, and one of the GPU passes. With labels,
only those runs, in that order.
"""

import json
import sys


def ms(stats, *keys):
    if not stats:
        return "-"
    return " / ".join(f"{stats[k]:.2f}" for k in keys)


def main():
    path = sys.argv[1]
    wanted = sys.argv[2:]
    rows = []
    with open(path, encoding="utf-8") as lines:
        for line in lines:
            line = line.strip()
            if line.startswith("{"):
                rows.append(json.loads(line))
    if wanted:
        rows = [r for label in wanted for r in rows if r["label"] == label]

    def name(r):
        extra = " terrain only" if r.get("only_terrain") else ""
        return f"{r['label']} | {r['scene']}{extra} | {r['segment']} | {r['size']}"

    print("| run | scene | segment | size | frame median / p95 / max ms | main ms | render ms "
          "| GPU median / p95 ms | spawns: chunks (max/frame) / assets | worst hitch ms "
          "| settle frames / max ms |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for r in rows:
        # Lines from before held files opened a hitch window name it a spawn hitch.
        hitch = r["worst_hitch_ms"] if "worst_hitch_ms" in r else r["worst_spawn_hitch_ms"]
        # Lines from before the harness logged its settling have no settle fields.
        settle = (f"{r['settle_frames']} / {r['settle_max_ms']:.1f}"
                  if "settle_frames" in r else "-")
        print(f"| {name(r)} | {ms(r['frame_ms'], 'median', 'p95', 'max')} "
              f"| {ms(r['main_ms'], 'median')} | {ms(r['render_ms'], 'median')} "
              f"| {ms(r['gpu_ms'], 'median', 'p95')} "
              f"| {r['chunk_spawns']} ({r['max_chunk_spawns_in_a_frame']}) / {r['asset_spawns']} "
              f"| {'-' if hitch is None else f'{hitch:.2f}'} | {settle} |")
    print()
    print("| run | scene | segment | size | entities | chunks | pieces visible / spawned by level "
          "| visible mesh entities | distinct meshes | materials | main-pass triangles |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |")
    for r in rows:
        levels = " ".join(f"L{p['level']} {p['visible']}/{p['spawned']}" for p in r["pieces"])
        print(f"| {name(r)} | {r['entities']} | {r['chunks']} | {levels} "
              f"| {r['visible_mesh_entities']} | {r['visible_distinct_meshes']} "
              f"| {r['visible_distinct_materials']} | {r['main_pass_triangles']:.0f} |")
    print()
    passes = sorted({p for r in rows for p in r["gpu_passes"]})
    print("| run | scene | segment | size | " + " | ".join(passes) + " |")
    print("| --- | --- | --- | --- | " + " | ".join("---" for _ in passes) + " |")
    for r in rows:
        cells = " | ".join(
            f"{r['gpu_passes'][p]:.3f}" if p in r["gpu_passes"] else "-" for p in passes
        )
        print(f"| {name(r)} | {cells} |")


if __name__ == "__main__":
    main()
