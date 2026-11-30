// Measure the web demo in headless Chrome: load a scene, wait for it to finish
// loading, record frame times over a fixed window, take a screenshot, and
// optionally a CPU profile. See README.md for the options and the artefacts
// a headless browser adds.
import { createServer } from "node:http";
import { createReadStream, existsSync, mkdirSync, mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { deflateSync } from "node:zlib";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { tmpdir } from "node:os";
import puppeteer from "puppeteer-core";
import { chromeFlags } from "./smoke.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../..");

const usage = `node probe.mjs [options]

  --build NAME        target/web-probe/www/NAME (default names)
  --app NAME          demo (default) or slice: the template game, served from
                      --dist, which takes no scene and reads --query
  --dist DIR          with --app slice, trunk's output (default target/slice/dist)
  --url URL           with --app slice, a page already served somewhere, the live
                      site's for one, in place of a local build; --query is added
  --scene NAME        a scene from examples/web/src/catalog.rs (default metropolis)
  --material NAME     open the material stage on this library material instead
  --query STRING      more query parameters, e.g. "night=0&walk=1&lod=bands"
  --label NAME        the result's name (default derived from the options)
  --out DIR           where results go (default target/web-probe/results)
  --angle BACKEND     vulkan (default, the real GPU through Dawn's Vulkan
                      backend) or swiftshader (Chrome's CPU WebGPU)
  --uncapped          no vsync and no frame-rate limit
  --window SECONDS    measurement window (default 5)
  --settle SECONDS    wait after loading before measuring (default 1)
  --quiet MS          network silence that counts as loaded (default 2000)
  --timeout SECONDS   give up on loading (default 120)
  --size WxH          viewport in CSS pixels (default 1600x900)
  --phone             emulate a phone: 412x915, DPR 2.625, touch, mobile
  --dpr N             device pixel ratio (with --phone or alone)
  --profile           CPU profile over the window: self and inclusive top functions
  --draws             count draw calls per frame (wraps GPURenderPassEncoder's
                      draw entry points, so frame times from this run are not
                      the baseline)
  --headful           show the browser
  --mbps N            hold the page's downloads to N megabits a second, as a
                      visitor's connection would
  --click X,Y[;X,Y]   click these points, in CSS pixels, a second apart, after
                      loading and before the window: a button of the game's panel
  --hold KEYS         hold these keys down through the window, e.g. "w" or "w,d",
                      after a click on the canvas: a walk, to measure hitches
  --capture           read the canvas's own texture back from the GPU after the
                      window and write it as LABEL.canvas.png: the frame the
                      browser drew, which a headless screenshot does not show
`;

function parse(argv) {
  const o = {
    build: "names", app: "demo", dist: join(repo, "target/slice/dist"), url: "", scene: "metropolis", material: null, query: "", label: null,
    out: join(repo, "target/web-probe/results"), angle: "vulkan", uncapped: false,
    window: 5, settle: 1, quiet: 2000, timeout: 120, size: "1600x900", phone: false,
    dpr: null, profile: false, draws: false, headful: false, capture: false, click: "", hold: "", mbps: 0,
  };
  const flags = { uncapped: 1, phone: 1, profile: 1, draws: 1, headful: 1, capture: 1 };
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
  ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".wasm": "application/wasm",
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
// from the browser's animation frame), notes when the canvas gets its WebGPU
// context and when the first queue submit is made, notes a lost device, and,
// when asked, counts draw calls per frame.
function instrument(opts) {
  const probe = {
    frames: [], recording: true, firstDraw: null, contextCreated: null, started: null,
    lost: [], draws: 0, drawCounts: [], passes: {}, lastPasses: {},
  };
  window.__probe = probe;
  addEventListener("TrunkApplicationStarted", () => { probe.started = performance.now(); });
  const raf = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (callback) => raf((stamp) => {
    const start = performance.now();
    probe.draws = 0;
    if (Object.keys(probe.passes).length) probe.lastPasses = probe.passes;
    probe.passes = {};
    try {
      callback(stamp);
      if (probe.afterFrame) probe.afterFrame();
    } finally {
      const end = performance.now();
      if (probe.recording) {
        probe.frames.push([start, end - start]);
        if (opts.draws) probe.drawCounts.push(probe.draws);
      }
    }
  });
  const getContext = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function (kind, ...rest) {
    const context = getContext.call(this, kind, ...rest);
    if (context && kind === "webgpu" && !probe.contextCreated) probe.contextCreated = performance.now();
    return context;
  };
  if (!window.GPUAdapter) return;
  const requestDevice = GPUAdapter.prototype.requestDevice;
  GPUAdapter.prototype.requestDevice = async function (...args) {
    const device = await requestDevice.apply(this, args);
    device.lost.then(() => probe.lost.push(performance.now()));
    return device;
  };
  const submit = GPUQueue.prototype.submit;
  GPUQueue.prototype.submit = function (...args) {
    if (probe.firstDraw === null) probe.firstDraw = performance.now();
    return submit.apply(this, args);
  };
  if (opts.capture) {
    // The canvas's texture can be copied out only if it was configured for
    // it, so every configure asks for COPY_SRC as well. `__probe.capture()`
    // then copies the texture of the frame just drawn into a buffer, inside
    // the frame's own task, where the texture is still the one presented.
    const configure = GPUCanvasContext.prototype.configure;
    GPUCanvasContext.prototype.configure = function (descriptor) {
      probe.surface = { context: this, device: descriptor.device, format: descriptor.format };
      return configure.call(this, { ...descriptor, usage: (descriptor.usage ?? GPUTextureUsage.RENDER_ATTACHMENT) | GPUTextureUsage.COPY_SRC });
    };
    probe.capture = () => new Promise((done, failed) => {
      probe.afterFrame = () => {
        probe.afterFrame = null;
        try {
          const { context, device, format } = probe.surface;
          const texture = context.getCurrentTexture();
          const [width, height] = [texture.width, texture.height];
          const stride = Math.ceil((width * 4) / 256) * 256;
          const buffer = device.createBuffer({ size: stride * height, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ });
          const encoder = device.createCommandEncoder();
          encoder.copyTextureToBuffer({ texture }, { buffer, bytesPerRow: stride }, [width, height]);
          submit.call(device.queue, [encoder.finish()]);
          buffer.mapAsync(GPUMapMode.READ).then(() => {
            const bytes = new Uint8Array(buffer.getMappedRange());
            let text = "";
            for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
            done({ width, height, stride, format, data: btoa(text) });
          }, failed);
        } catch (error) { failed(error); }
      };
    });
  }
  if (opts.draws) {
    const proto = GPURenderPassEncoder.prototype;
    for (const name of ["draw", "drawIndexed", "drawIndirect", "drawIndexedIndirect"]) {
      const original = proto[name];
      proto[name] = function (...args) {
        probe.draws++;
        const pass = probe.passes[this.__label] ??= { draws: 0, instances: 0 };
        pass.draws++;
        if (name === "draw" || name === "drawIndexed") pass.instances += args[1] ?? 1;
        return original.apply(this, args);
      };
    }
    // Which pass each draw belongs to, by the label Bevy gives the pass.
    const begin = GPUCommandEncoder.prototype.beginRenderPass;
    GPUCommandEncoder.prototype.beginRenderPass = function (descriptor) {
      const pass = begin.call(this, descriptor);
      pass.__label = descriptor?.label || "(unnamed)";
      return pass;
    };
  }
}

// An RGBA picture as a PNG, with no filter on any row.
function png(width, height, rgba) {
  const table = new Int32Array(256).map((_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c; });
  const crc = (bytes) => { let c = -1; for (const b of bytes) c = table[(c ^ b) & 0xff] ^ (c >>> 8); return (c ^ -1) >>> 0; };
  const chunk = (type, body) => {
    const out = Buffer.alloc(12 + body.length);
    out.writeUInt32BE(body.length, 0);
    out.write(type, 4, "latin1");
    body.copy(out, 8);
    out.writeUInt32BE(crc(out.subarray(4, 8 + body.length)), 8 + body.length);
    return out;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 6, 0, 0, 0], 8);
  const raw = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) rgba.copy(raw, y * (width * 4 + 1) + 1, y * width * 4, (y + 1) * width * 4);
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", header), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

// The canvas's texture, read back by `__probe.capture()`, as a PNG.
async function captureCanvas(page, path) {
  const shot = await page.evaluate(() => window.__probe.capture());
  const bytes = Buffer.from(shot.data, "base64");
  const rgba = Buffer.alloc(shot.width * shot.height * 4);
  const bgra = shot.format.startsWith("bgra");
  for (let y = 0; y < shot.height; y++) {
    for (let x = 0; x < shot.width; x++) {
      const from = y * shot.stride + x * 4, to = (y * shot.width + x) * 4;
      rgba[to] = bytes[from + (bgra ? 2 : 0)];
      rgba[to + 1] = bytes[from + 1];
      rgba[to + 2] = bytes[from + (bgra ? 0 : 2)];
      rgba[to + 3] = 255;
    }
  }
  writeFileSync(path, png(shot.width, shot.height, rgba));
  return { path, width: shot.width, height: shot.height, format: shot.format };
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
  if (o.app !== "demo" && o.app !== "slice") throw new Error(`--app wants demo or slice, not ${o.app}`);
  const slice = o.app === "slice";
  const www = slice ? resolve(o.dist) : join(repo, "target/web-probe/www", o.build);
  if (o.url && !slice) throw new Error("--url goes with --app slice");
  if (!o.url && !existsSync(join(www, "index.html"))) {
    throw new Error(slice ? `no build at ${www}; run just slice-web` : `no build at ${www}; run build.sh ${o.build}`);
  }
  mkdirSync(o.out, { recursive: true });
  const params = new URLSearchParams(o.query);
  if (slice) { /* the template game takes no scene */ } else if (o.material) params.set("material", o.material); else params.set("scene", o.scene);
  const [w, h] = o.size.split("x").map(Number);
  const viewport = o.phone
    ? { width: 412, height: 915, deviceScaleFactor: o.dpr ?? 2.625, isMobile: true, hasTouch: true }
    : { width: w, height: h, deviceScaleFactor: o.dpr ?? 1 };
  const label = o.label ?? [
    slice ? "slice" : o.material ? `material-${o.material}` : o.scene, o.query.replace(/[&=]/g, "-") || null,
    o.phone ? "phone" : null, o.angle, o.uncapped ? "uncapped" : "vsync",
  ].filter(Boolean).join("_");

  const server = o.url ? null : await serve(www);
  const url = o.url
    ? `${o.url}${params.size ? `${o.url.includes("?") ? "&" : "?"}${params}` : ""}`
    : `http://127.0.0.1:${server.address().port}/?${params}`;
  const args = [
    "--no-first-run", "--no-default-browser-check",
    `--window-size=${viewport.width},${viewport.height}`, ...chromeFlags(o.angle),
  ];
  if (o.uncapped) args.push("--disable-gpu-vsync", "--disable-frame-rate-limit");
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
    // The template game says when its loading screen goes; what had arrived
    // by then is what a visitor waited for.
    let walkable = null;
    page.on("console", (m) => {
      console_.push(`[${m.type()}] ${m.text()}`);
      if (walkable === null && /loading: the \w+ is in/.test(m.text())) walkable = { ms: Date.now() - t0, bytes, requests };
    });
    page.on("pageerror", (e) => console_.push(`[pageerror] ${e.message}`));
    const inflight = new Set();
    let lastNet = 0;
    let bytes = 0;
    const byKind = {};
    let requests = 0;
    const t0 = Date.now();
    const requestLog = [];
    page.on("request", (r) => { inflight.add(r); requests++; lastNet = Date.now(); requestLog.push([Date.now(), new URL(r.url()).pathname.split("/").slice(-2).join("/")]); });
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
    await page.evaluateOnNewDocument(instrument, { draws: o.draws, capture: o.capture });
    const cdp = await page.createCDPSession();
    if (o.mbps > 0) {
      await cdp.send("Network.enable");
      await cdp.send("Network.emulateNetworkConditions", {
        offline: false, latency: 20, downloadThroughput: (o.mbps * 1e6) / 8, uploadThroughput: (o.mbps * 1e6) / 8,
      });
    }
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
    load.walkable = walkable;
    const round = (x) => (x == null ? x : Math.round(x));
    for (const k of Object.keys(load)) if (typeof load[k] === "number") load[k] = round(load[k]);
    result.load = load;

    for (const point of o.click.split(";").filter(Boolean)) {
      const [x, y] = point.split(",").map(Number);
      await page.mouse.click(x, y);
      await new Promise((r) => setTimeout(r, 1000));
    }
    result.urlAfterClicks = page.url();
    if (o.profile) {
      await cdp.send("Profiler.enable");
      await cdp.send("Profiler.setSamplingInterval", { interval: 200 });
    }
    const held = o.hold ? o.hold.split(",").filter(Boolean) : [];
    if (held.length) {
      await page.mouse.click(200, 200);
      await new Promise((r) => setTimeout(r, 500));
      for (const key of held) await page.keyboard.down(key);
    }
    await page.evaluate(() => { window.__probe.frames = []; window.__probe.drawCounts = []; });
    const windowStart = Date.now();
    if (o.profile) await cdp.send("Profiler.start");
    await new Promise((r) => setTimeout(r, o.window * 1000));
    let profile = null;
    if (o.profile) profile = (await cdp.send("Profiler.stop")).profile;
    for (const key of held) await page.keyboard.up(key);
    const window_ = await page.evaluate(() => {
      const p = window.__probe;
      p.recording = false;
      return { frames: p.frames, draws: p.drawCounts, lost: p.lost, passes: p.lastPasses };
    });
    const intervals = window_.frames.slice(1).map(([s], i) => s - window_.frames[i][0]);
    result.frames = {
      count: window_.frames.length,
      fps: Math.round((window_.frames.length / o.window) * 10) / 10,
      intervalMs: stats(intervals),
      callbackMs: stats(window_.frames.map(([, d]) => d)),
      over25ms: window_.frames.filter(([, d]) => d > 25).length,
      over50ms: window_.frames.filter(([, d]) => d > 50).length,
      worst: window_.frames.map(([, d]) => Math.round(d)).sort((a, b) => b - a).slice(0, 8),
      worstAt: window_.frames.filter(([, d]) => d > 25).map(([s, d]) => [Math.round((s - window_.frames[0][0]) / 100) / 10, Math.round(d)]).slice(0, 40),
    };
    if (held.length) result.frames.requestsInWindow = requestLog.filter(([t]) => t >= windowStart).map(([t, path]) => [Math.round((t - windowStart) / 100) / 10, path]);
    if (o.draws) result.frames.drawsPerFrame = stats(window_.draws.filter((d) => d > 0));
    if (o.draws) result.frames.drawsByPass = window_.passes;
    result.deviceLost = window_.lost.length > 0 || undefined;
    // Bevy quits on an internal render error, and the page then stops
    // drawing without losing its device.
    result.appQuit = console_.some((line) => line.includes("Quitting the application")) || undefined;
    result.page = await page.evaluate(async () => {
      const c = document.querySelector("canvas");
      const adapter = await navigator.gpu?.requestAdapter({ powerPreference: "high-performance" });
      return {
        devicePixelRatio: devicePixelRatio,
        canvas: c ? [c.width, c.height] : null,
        coarsePointer: matchMedia("(pointer: coarse)").matches,
        renderer: adapter ? `${adapter.info.vendor} ${adapter.info.architecture}` : null,
      };
    });
    const shot = join(o.out, `${label}.png`);
    await page.screenshot({ path: shot });
    result.screenshot = shot;
    if (o.capture) result.canvasShot = await captureCanvas(page, join(o.out, `${label}.canvas.png`));
    if (profile) {
      writeFileSync(join(o.out, `${label}.cpuprofile`), JSON.stringify(profile));
      result.profile = summarise(profile);
    }
  } finally {
    result.console = console_.slice(0, 200);
    await browser.close();
    server?.close();
    rmSync(profileDir, { recursive: true, force: true });
  }
  writeFileSync(join(o.out, `${label}.json`), JSON.stringify(result, null, 2));
  const f = result.frames ?? {};
  console.log(JSON.stringify({
    label, renderer: result.page?.renderer, canvas: result.page?.canvas, load: result.load,
    interval: f.intervalMs, callback: f.callbackMs, draws: f.drawsPerFrame,
    lost: result.deviceLost, quit: result.appQuit, timedOut: result.timedOut,
  }));
  if (o.profile && result.profile) {
    console.log("self:", result.profile.self.slice(0, 15).map((x) => `${x.share}% ${x.fn}`).join("\n  "));
    console.log("inclusive:", result.profile.inclusive.slice(0, 25).map((x) => `${x.share}% ${x.fn}`).join("\n  "));
  }
}

main().catch((e) => { console.error(e); process.exit(1); });
