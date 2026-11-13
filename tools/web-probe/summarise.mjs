// Print the results of a probe run as Markdown tables.
//
//   node summarise.mjs [results-dir]
//
// One row per JSON file the probe wrote, then the top self and inclusive
// functions of every run that took a CPU profile.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const dir = process.argv[2] ?? "target/web-probe/results";
const runs = readdirSync(dir)
  .filter((f) => f.endsWith(".json"))
  .map((f) => JSON.parse(readFileSync(join(dir, f), "utf8")))
  .sort((a, b) => a.label.localeCompare(b.label));

const n = (x, d = 1) => (x == null || Number.isNaN(x) ? "–" : Number(x).toFixed(d));
const mb = (x) => (x == null ? "–" : (x / 1e6).toFixed(1));
console.log("| run | canvas | first draw s | loaded s | assets MB | interval median / p95 / max ms | callback median / p95 ms | draws/frame median | notes |");
console.log("| --- | --- | --- | --- | --- | --- | --- | --- | --- |");
for (const r of runs) {
  const f = r.frames ?? {};
  const kinds = r.load?.transferByKind ?? {};
  const assets = Object.entries(kinds).filter(([k]) => ![".wasm", ".js", "other", ".ico"].includes(k))
    .reduce((s, [, v]) => s + v, 0);
  const notes = [r.appQuit && "app quit", r.contextLost && "context lost", r.timedOut && "timed out",
    typeof f.gpuMs === "string" && f.gpuMs, f.gpuMs?.median != null && `gpu ${n(f.gpuMs.median, 2)} ms`]
    .filter(Boolean).join("; ");
  console.log(`| ${r.label} | ${r.page?.canvas?.join("x") ?? "–"} | ${n(r.load?.firstDraw / 1000, 2)} | ${n(r.load?.loaded / 1000, 2)} | ${mb(assets)} | ${n(f.intervalMs?.median)} / ${n(f.intervalMs?.p95)} / ${n(f.intervalMs?.max)} | ${n(f.callbackMs?.median)} / ${n(f.callbackMs?.p95)} | ${f.drawsPerFrame ? n(f.drawsPerFrame.median, 0) : "–"} | ${notes} |`);
}
for (const r of runs.filter((r) => r.profile)) {
  console.log(`\n#### ${r.label} (${r.profile.sampledMs} ms sampled)\n`);
  console.log("| self % | function | | inclusive % | function |");
  console.log("| --- | --- | --- | --- | --- |");
  for (let i = 0; i < 20; i++) {
    const s = r.profile.self[i];
    const t = r.profile.inclusive[i];
    const clip = (x) => (x ? x.fn.replace(/\|/g, "\\|").slice(0, 90) : "");
    console.log(`| ${s ? s.share : ""} | ${clip(s)} | | ${t ? t.share : ""} | ${clip(t)} |`);
  }
}

// Inclusive share of the profile under named parts of the frame. A sample
// counts once for every part whose function is anywhere on its stack, so parts
// nest: the main pass is inside the render system.
const parts = [
  ["main world (Main schedule)", /main_schedule::Main/],
  ["render world (run_render_schedule)", /run_render_schedule/],
  ["extract", /ExtractPlugin as bevy_app::plugin::Plugin>::build::\{closure/],
  ["  extract_meshes_for_cpu_building", /extract_meshes_for_cpu_building/],
  ["camera culling (check_visibility_cpu_culling)", /check_visibility_cpu_culling/],
  ["light culling (dir and point light mesh visibility)", /check_(dir|point)_light_mesh_visibility/],
  ["visibility ranges (check_visibility_ranges)", /FunctionSystem<fn\(bevy_ecs::change_detection::params::ResMut<bevy_camera::visibility::range::VisibleEntityRanges>/],
  ["batch_and_prepare_binned_render_phase", /batch_and_prepare_binned_render_phase/],
  ["  get_binned_batch_data", /get_binned_batch_data/],
  ["queue_material_meshes", /queue_material_meshes/],
  ["render_system (encode and submit)", /^bevy_render::renderer::render_system$/],
  ["  main_opaque_pass_3d", /main_opaque_pass_3d/],
  ["  queue submit (GL)", /QueueInterface>::submit/],
  ["calls into JS (GL entry points)", /^wasm-to-js$/],
  ["ashlar_bevy", /ashlar_bevy::/],
  ["ashlar_web (all, including its UI)", /ashlar_web::/],
  ["egui", /bevy_egui|egui::/],
];
function bucketise(file) {
  const profile = JSON.parse(readFileSync(file, "utf8"));
  const nodes = new Map(profile.nodes.map((node) => [node.id, node]));
  const parent = new Map();
  for (const node of profile.nodes) for (const c of node.children ?? []) parent.set(c, node.id);
  const totals = new Array(parts.length).fill(0);
  let sum = 0;
  for (let i = 0; i < profile.samples.length; i++) {
    const dt = profile.timeDeltas[i + 1] ?? profile.timeDeltas[i] ?? 0;
    sum += dt;
    const hit = new Array(parts.length).fill(false);
    for (let node = nodes.get(profile.samples[i]); node; node = nodes.get(parent.get(node.id))) {
      const fn = node.callFrame.functionName.replace(/\[[0-9a-f]+\]/g, "");
      parts.forEach(([, re], k) => { if (!hit[k] && re.test(fn)) hit[k] = true; });
    }
    hit.forEach((h, k) => { if (h) totals[k] += dt; });
  }
  return totals.map((t) => Math.round((t / sum) * 1000) / 10);
}
const profiled = readdirSync(dir).filter((f) => f.endsWith(".cpuprofile")).sort();
if (profiled.length) {
  console.log(`\n#### Inclusive share of the sampled frame by part, %\n`);
  console.log(`| part | ${profiled.map((f) => f.replace(".cpuprofile", "")).join(" | ")} |`);
  console.log(`| --- | ${profiled.map(() => "---").join(" | ")} |`);
  const columns = profiled.map((f) => bucketise(join(dir, f)));
  parts.forEach(([name], k) => console.log(`| ${name} | ${columns.map((c) => c[k]).join(" | ")} |`));
}
