// Measure the web demo in headless Chrome: load a scene, wait for it to finish
// loading, record frame times over a fixed window, take a screenshot, and
// optionally a CPU profile. See README.md for the options and the artefacts
// a headless browser adds.
import { createServer } from "node:http";
import { createReadStream, existsSync, mkdirSync, mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { tmpdir } from "node:os";
import puppeteer from "puppeteer-core";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../..");

const usage = `node probe.mjs [options]

  --build NAME        target/web-probe/www/NAME (default names)
  --scene NAME        a scene from examples/web/src/catalog.rs (default metropolis)
  --material NAME     open the material stage on this library material instead
  --query STRING      more query parameters, e.g. "night=0&walk=1&lod=bands"
  --label NAME        the result's name (default derived from the options)
  --out DIR           where results go (default target/web-probe/results)
  --angle BACKEND     gl (default, the real GPU), vulkan, swiftshader, default
  --uncapped          no vsync and no frame-rate limit
  --window SECONDS    measurement window (default 5)
  --settle SECONDS    wait after loading before measuring (default 1)
  --quiet MS          network silence that counts as loaded (default 2000)
  --timeout SECONDS   give up on loading (default 120)
  --size WxH          viewport in CSS pixels (default 1600x900)
  --phone             emulate a phone: 412x915, DPR 2.625, touch, mobile
  --dpr N             device pixel ratio (with --phone or alone)
  --profile           CPU profile over the window: self and inclusive top functions
  --draws             count WebGL draw calls per frame (wraps the draw entry
                      points, so frame times from this run are not the baseline)
  --gpu-timer         time each frame's GL commands with EXT_disjoint_timer_query_webgl2
  --webgpu            enable WebGPU in Chrome (the build must be --webgpu)
  --headful           show the browser
`;

function parse(argv) {
  const o = {
    build: "names", scene: "metropolis", material: null, query: "", label: null,
    out: join(repo, "target/web-probe/results"), angle: "gl", uncapped: false,
    window: 5, settle: 1, quiet: 2000, timeout: 120, size: "1600x900", phone: false,
    dpr: null, profile: false, draws: false, gpuTimer: false, webgpu: false, headful: false,
  };
  const flags = { uncapped: 1, phone: 1, profile: 1, draws: 1, "gpu-timer": 1, webgpu: 1, headful: 1 };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "-h" || a === "--help") { console.log(usage); process.exit(0); }
    if (!a.startsWith("--")) throw new Error(`unexpected ${a}`);
    const key = a.slice(2);
    const camel = key.replace(/-(.)/g, (_, c) => c.toUpperCase());
    if (!(camel in o)) throw new Error(`unknown option ${a}`);
    if (flags[key]) { o[camel] = true; continue; }
    const v = argv[++i];
    if (v === undefined) throw new Error(`${a} wants a value`);
    o[camel] = typeof o[camel] === "number" ? Number(v) : v;
  }
  return o;
}

const types = {
  ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm",
  ".css": "text/css", ".png": "image/png", ".ron": "text/plain", ".ktx2": "image/ktx2",
};

// A static server over the build directory. Files are served as they are on
// disk, with no compression, which is what a plain static host does with
// `.ashlar.gz` and `.ktx2`; the module's transfer size is reported separately
// from its gzipped size in sizes.txt.
function serve(root) {
  const server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    let file = join(root, path);
    if (!file.startsWith(root)) { res.writeHead(403).end(); return; }
    if (existsSync(file) && statSync(file).isDirectory()) file = join(file, "index.html");
    if (!existsSync(file)) { res.writeHead(404).end(); return; }
    res.writeHead(200, {
      "content-type": types[extname(file)] ?? "application/octet-stream",
      "content-length": statSync(file).size,
      "cache-control": "no-store",
    });
    createReadStream(file).pipe(res);
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

// Runs in the page before any of its own scripts. It times every
// requestAnimationFrame callback (the demo's frame is one: winit drives Bevy
// from the browser's animation frame), notes when the first draw call is made,
// and, when asked, counts draw calls or times the GL work of each frame.
function instrument(opts) {
  const probe = {
    frames: [], recording: true, firstDraw: null, contextCreated: null, started: null,
    lost: [], draws: 0, gpu: [], gpuError: null, drawCounts: [],
  };
  window.__probe = probe;
  addEventListener("TrunkApplicationStarted", () => { probe.started = performance.now(); });
  const raf = window.requestAnimationFrame.bind(window);
  let gl = null;
  let timer = null;
  let pending = [];
  window.requestAnimationFrame = (callback) => raf((stamp) => {
    const start = performance.now();
    let query = null;
    if (opts.gpuTimer && gl && timer) {
      // Collect finished queries first; a frame's result arrives a few
      // frames later.
      pending = pending.filter((q) => {
        if (!gl.getQueryParameter(q, gl.QUERY_RESULT_AVAILABLE)) return true;
        if (!gl.getParameter(timer.GPU_DISJOINT_EXT)) probe.gpu.push(gl.getQueryParameter(q, gl.QUERY_RESULT) / 1e6);
        gl.deleteQuery(q);
        return false;
      });
      query = gl.createQuery();
      gl.beginQuery(timer.TIME_ELAPSED_EXT, query);
    }
    probe.draws = 0;
    try {
      callback(stamp);
    } finally {
      const end = performance.now();
      if (query) { gl.endQuery(timer.TIME_ELAPSED_EXT); pending.push(query); }
      if (probe.recording) {
        probe.frames.push([start, end - start]);
        if (opts.draws) probe.drawCounts.push(probe.draws);
      }
    }
  });
  const getContext = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function (kind, ...rest) {
    const context = getContext.call(this, kind, ...rest);
    if (context && kind === "webgl2" && !probe.contextCreated && this.id === "ashlar") {
      probe.contextCreated = performance.now();
      gl = context;
      this.addEventListener("webglcontextlost", () => probe.lost.push(performance.now()));
      if (opts.gpuTimer) {
        timer = gl.getExtension("EXT_disjoint_timer_query_webgl2");
        if (!timer) probe.gpuError = "EXT_disjoint_timer_query_webgl2 unavailable";
      }
    }
    if (context && kind === "webgpu" && !probe.contextCreated) probe.contextCreated = performance.now();
    return context;
  };
  const proto = WebGL2RenderingContext.prototype;
  const entries = ["drawElements", "drawArrays", "drawElementsInstanced", "drawArraysInstanced", "drawRangeElements"];
  const originals = Object.fromEntries(entries.map((name) => [name, proto[name]]));
  for (const name of entries) {
    const original = originals[name];
    proto[name] = function (...args) {
      if (probe.firstDraw === null) {
        probe.firstDraw = performance.now();
        // Without --draws only the first draw is wanted, so the entry points
        // go back to the browser's own and cost nothing from here on.
        if (!opts.draws) for (const n of entries) proto[n] = originals[n];
      }
      probe.draws++;
      return original.apply(this, args);
    };
  }
  if (navigator.gpu) {
    const submit = GPUQueue.prototype.submit;
    GPUQueue.prototype.submit = function (...args) {
      if (probe.firstDraw === null) probe.firstDraw = performance.now();
      return submit.apply(this, args);
    };
  }
}

function stats(values) {
  if (!values.length) return null;
  const s = [...values].sort((a, b) => a - b);
  const at = (q) => s[Math.min(s.length - 1, Math.floor(q * (s.length - 1) + 0.5))];
  const mean = s.reduce((a, b) => a + b, 0) / s.length;
  const r = (x) => Math.round(x * 100) / 100;
  return { n: s.length, median: r(at(0.5)), p95: r(at(0.95)), max: r(s[s.length - 1]), mean: r(mean) };
}

// Self time and inclusive time per function from a V8 CPU profile. Inclusive
// time counts a function once per sample however often it recurses.
function summarise(profile, top = 40) {
  const nodes = new Map(profile.nodes.map((n) => [n.id, n]));
  const parent = new Map();
  for (const n of profile.nodes) for (const c of n.children ?? []) parent.set(c, n.id);
  const name = (n) => {
    const f = n.callFrame;
    return f.functionName || (f.url ? `(anonymous ${f.url.split("/").pop()}:${f.lineNumber})` : "(anonymous)");
  };
  const self = new Map();
  const total = new Map();
  const deltas = profile.timeDeltas;
  let sum = 0;
  for (let i = 0; i < profile.samples.length; i++) {
    const dt = (deltas[i + 1] ?? deltas[i] ?? 0) / 1000;
    sum += dt;
    let node = nodes.get(profile.samples[i]);
    const leaf = name(node);
    self.set(leaf, (self.get(leaf) ?? 0) + dt);
    const seen = new Set();
    while (node) {
      const n = name(node);
      if (!seen.has(n)) { seen.add(n); total.set(n, (total.get(n) ?? 0) + dt); }
      node = nodes.get(parent.get(node.id));
    }
  }
  const rank = (m) => [...m.entries()].sort((a, b) => b[1] - a[1]).slice(0, top)
    .map(([fn, ms]) => ({ fn, ms: Math.round(ms * 10) / 10, share: Math.round((ms / sum) * 1000) / 10 }));
  return { sampledMs: Math.round(sum), self: rank(self), inclusive: rank(total) };
}

async function main() {
  const o = parse(process.argv.slice(2));
  const www = join(repo, "target/web-probe/www", o.build);
  if (!existsSync(join(www, "index.html"))) throw new Error(`no build at ${www}; run build.sh ${o.build}`);
  mkdirSync(o.out, { recursive: true });
  const params = new URLSearchParams(o.query);
  if (o.material) params.set("material", o.material); else params.set("scene", o.scene);
  const [w, h] = o.size.split("x").map(Number);
  const viewport = o.phone
    ? { width: 412, height: 915, deviceScaleFactor: o.dpr ?? 2.625, isMobile: true, hasTouch: true }
    : { width: w, height: h, deviceScaleFactor: o.dpr ?? 1 };
  const label = o.label ?? [
    o.material ? `material-${o.material}` : o.scene, o.query.replace(/[&=]/g, "-") || null,
    o.phone ? "phone" : null, o.angle, o.uncapped ? "uncapped" : "vsync", o.webgpu ? "webgpu" : null,
  ].filter(Boolean).join("_");

  const server = await serve(www);
  const url = `http://127.0.0.1:${server.address().port}/?${params}`;
  const args = [
    "--no-first-run", "--no-default-browser-check", "--ignore-gpu-blocklist", "--enable-gpu",
    `--window-size=${viewport.width},${viewport.height}`,
  ];
  if (o.angle !== "default") args.push(`--use-angle=${o.angle}`);
  if (o.uncapped) args.push("--disable-gpu-vsync", "--disable-frame-rate-limit");
  if (o.webgpu) args.push("--enable-unsafe-webgpu", "--enable-features=Vulkan,WebGPUDeveloperFeatures");
  const profileDir = mkdtempSync(join(tmpdir(), "web-probe-"));
  const browser = await puppeteer.launch({
    executablePath: "/usr/bin/google-chrome",
    headless: !o.headful,
    args,
    userDataDir: profileDir,
    defaultViewport: null,
    protocolTimeout: 600000,
  });
  const result = { label, url, options: o, viewport, chrome: await browser.version() };
  const console_ = [];
  try {
    const page = await browser.newPage();
    await page.setViewport(viewport);
    if (o.phone) {
      await page.setUserAgent("Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Mobile Safari/537.36");
    }
    page.on("console", (m) => console_.push(`[${m.type()}] ${m.text()}`));
    page.on("pageerror", (e) => console_.push(`[pageerror] ${e.message}`));
    const inflight = new Set();
    let lastNet = 0;
    let bytes = 0;
    const byKind = {};
    let requests = 0;
    const t0 = Date.now();
    page.on("request", (r) => { inflight.add(r); requests++; lastNet = Date.now(); });
    page.on("requestfinished", async (r) => {
      inflight.delete(r); lastNet = Date.now();
      const response = r.response();
      const length = Number(response?.headers()["content-length"] ?? 0);
      bytes += length;
      const kind = new URL(r.url()).pathname.match(/\.([a-z0-9]+)(\.gz)?$/)?.[0] ?? "other";
      byKind[kind] = (byKind[kind] ?? 0) + length;
      if (response && response.status() >= 400) console_.push(`[http ${response.status()}] ${r.url()}`);
    });
    page.on("requestfailed", (r) => { inflight.delete(r); lastNet = Date.now(); console_.push(`[requestfailed] ${r.url()}`); });
    await page.evaluateOnNewDocument(instrument, { draws: o.draws, gpuTimer: o.gpuTimer });
    const cdp = await page.createCDPSession();
    await page.goto(url, { waitUntil: "domcontentloaded", timeout: o.timeout * 1000 });
    const navStart = await page.evaluate(() => performance.timeOrigin);

    // Loaded: the app has started, it has drawn, and the network has been
    // silent for `quiet` milliseconds.
    const deadline = Date.now() + o.timeout * 1000;
    for (;;) {
      await new Promise((r) => setTimeout(r, 200));
      const p = await page.evaluate(() => ({ started: window.__probe.started, firstDraw: window.__probe.firstDraw, lost: window.__probe.lost.length }));
      if (p.lost) break;
      if (p.started && p.firstDraw && inflight.size === 0 && Date.now() - lastNet >= o.quiet) break;
      if (Date.now() > deadline) { result.timedOut = true; break; }
    }
    const netIdle = lastNet - navStart;
    // A frame over 50 ms after the network went quiet is still loading:
    // decoding textures, spawning pieces, compiling pipelines.
    await new Promise((r) => setTimeout(r, o.settle * 1000));
    const load = await page.evaluate((netIdle) => {
      const p = window.__probe;
      const stalls = p.frames.filter(([s, d]) => d > 50);
      const lastStall = stalls.length ? stalls[stalls.length - 1] : null;
      return {
        contextCreated: p.contextCreated, appStarted: p.started, firstDraw: p.firstDraw,
        lastStallEnd: lastStall ? lastStall[0] + lastStall[1] : null,
        stallsOver50ms: stalls.length, framesBeforeWindow: p.frames.length,
        loaded: Math.max(netIdle, lastStall ? lastStall[0] + lastStall[1] : 0),
      };
    }, netIdle);
    load.networkIdle = netIdle;
    load.requests = requests;
    load.transferBytes = bytes;
    load.transferByKind = byKind;
    const round = (x) => (x == null ? x : Math.round(x));
    for (const k of Object.keys(load)) if (typeof load[k] === "number") load[k] = round(load[k]);
    result.load = load;

    if (o.profile) {
      await cdp.send("Profiler.enable");
      await cdp.send("Profiler.setSamplingInterval", { interval: 200 });
    }
    await page.evaluate(() => { window.__probe.frames = []; window.__probe.drawCounts = []; window.__probe.gpu = []; });
    if (o.profile) await cdp.send("Profiler.start");
    await new Promise((r) => setTimeout(r, o.window * 1000));
    let profile = null;
    if (o.profile) profile = (await cdp.send("Profiler.stop")).profile;
    const window_ = await page.evaluate(() => {
      const p = window.__probe;
      p.recording = false;
      return { frames: p.frames, draws: p.drawCounts, gpu: p.gpu, gpuError: p.gpuError, lost: p.lost };
    });
    const intervals = window_.frames.slice(1).map(([s], i) => s - window_.frames[i][0]);
    result.frames = {
      count: window_.frames.length,
      fps: Math.round((window_.frames.length / o.window) * 10) / 10,
      intervalMs: stats(intervals),
      callbackMs: stats(window_.frames.map(([, d]) => d)),
    };
    if (o.draws) result.frames.drawsPerFrame = stats(window_.draws.filter((d) => d > 0));
    if (o.gpuTimer) result.frames.gpuMs = window_.gpuError ? window_.gpuError : stats(window_.gpu);
    result.contextLost = window_.lost.length > 0 || undefined;
    // Bevy quits on an internal render error, and the page then stops
    // drawing without a context loss.
    result.appQuit = console_.some((line) => line.includes("Quitting the application")) || undefined;
    result.page = await page.evaluate(() => {
      const c = document.getElementById("ashlar");
      const probe = document.createElement("canvas").getContext("webgl2");
      const info = probe?.getExtension("WEBGL_debug_renderer_info");
      return {
        devicePixelRatio: devicePixelRatio,
        canvas: c ? [c.width, c.height] : null,
        coarsePointer: matchMedia("(pointer: coarse)").matches,
        renderer: info ? probe.getParameter(info.UNMASKED_RENDERER_WEBGL) : null,
        webgpu: !!navigator.gpu,
      };
    });
    const shot = join(o.out, `${label}.png`);
    await page.screenshot({ path: shot });
    result.screenshot = shot;
    if (profile) {
      writeFileSync(join(o.out, `${label}.cpuprofile`), JSON.stringify(profile));
      result.profile = summarise(profile);
    }
  } finally {
    result.console = console_.slice(0, 200);
    await browser.close();
    server.close();
    rmSync(profileDir, { recursive: true, force: true });
  }
  writeFileSync(join(o.out, `${label}.json`), JSON.stringify(result, null, 2));
  const f = result.frames ?? {};
  console.log(JSON.stringify({
    label, renderer: result.page?.renderer, canvas: result.page?.canvas, load: result.load,
    interval: f.intervalMs, callback: f.callbackMs, draws: f.drawsPerFrame, gpu: f.gpuMs,
    lost: result.contextLost, quit: result.appQuit, timedOut: result.timedOut,
  }));
  if (o.profile && result.profile) {
    console.log("self:", result.profile.self.slice(0, 15).map((x) => `${x.share}% ${x.fn}`).join("\n  "));
    console.log("inclusive:", result.profile.inclusive.slice(0, 25).map((x) => `${x.share}% ${x.fn}`).join("\n  "));
  }
}

main().catch((e) => { console.error(e); process.exit(1); });
