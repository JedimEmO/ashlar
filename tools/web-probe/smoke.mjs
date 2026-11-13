// A smoke test for the built web demo: open scenes in headless Chrome on a
// software GPU, and fail if the app quits, panics, loses its WebGL context,
// fails a download, never fetches its scene, stops drawing once it has loaded,
// or shows one flat colour. It measures nothing; probe.mjs does that. CI runs
// it after trunk has built the demo, and it needs no GPU, so a hosted runner
// can run it.
//
//   node tools/web-probe/smoke.mjs --dist target/web/dist --assets target/web/assets
//
// Each scene opens in a fresh browser. A `:phone` suffix emulates a phone and
// asks for the handheld tier, so that tier's shaders compile.
import { createServer } from "node:http";
import { createReadStream, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, extname, join, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { tmpdir } from "node:os";
import { inflateSync } from "node:zlib";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../..");

const usage = `node smoke.mjs [options]

  --dist DIR          trunk's output (default target/web/dist)
  --assets DIR        the content step's output, served as /assets
                      (default DIST/assets, else target/web/assets)
  --scenes LIST       comma-separated scenes, each optionally :phone
                      (default stone-bridge,interior:phone)
  --chrome PATH       the browser (default $CHROME, else /usr/bin/google-chrome)
  --angle BACKEND     swiftshader (default, no GPU needed), gl or vulkan
  --frames N          frames it must draw after loading (default 20)
  --timeout SECONDS   per scene, to load (default 300)
  --frame-timeout SECONDS
                      after loading, to draw those frames (default 120)
  --quiet MS          network silence that counts as loaded (default 3000)
  --out DIR           a screenshot and a JSON file per scene
                      (default target/web-probe/smoke)
`;

export function parse(argv) {
  const o = {
    dist: join(repo, "target/web/dist"), assets: null, scenes: "stone-bridge,interior:phone",
    chrome: process.env.CHROME ?? "/usr/bin/google-chrome", angle: "swiftshader",
    frames: 20, timeout: 300, "frame-timeout": 120, quiet: 3000, out: join(repo, "target/web-probe/smoke"),
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "-h" || a === "--help") return { help: true };
    if (!a.startsWith("--")) throw new Error(`unexpected ${a}`);
    const key = a.slice(2);
    if (!(key in o)) throw new Error(`unknown option ${a}`);
    const v = argv[++i];
    if (v === undefined) throw new Error(`${a} wants a value`);
    if (typeof o[key] === "number") {
      const n = Number(v);
      if (!Number.isFinite(n) || n <= 0) throw new Error(`${a} wants a positive number, not ${v}`);
      o[key] = n;
    } else {
      o[key] = v;
    }
  }
  o.frameTimeout = o["frame-timeout"];
  delete o["frame-timeout"];
  o.scenes = o.scenes.split(",").map((s) => s.trim()).filter(Boolean).map((s) => {
    const [name, mode, ...rest] = s.split(":");
    if (rest.length || (mode !== undefined && mode !== "phone")) throw new Error(`bad scene ${s}: NAME or NAME:phone`);
    return { name, phone: mode === "phone" };
  });
  if (!o.scenes.length) throw new Error("--scenes names no scene");
  return o;
}

// The scene names the demo offers, read from its catalog. The demo opens its
// first scene in place of a name it does not know, which would pass a smoke
// test of the wrong scene.
export function catalogScenes(source) {
  const list = source.match(/pub const SCENES[^=]*=\s*\[([\s\S]*?)\n\];/);
  if (!list) throw new Error("no `pub const SCENES` in the demo's catalog");
  return [...list[1].matchAll(/^\s*name:\s*"([^"]+)"/gm)].map((m) => m[1]);
}

// What a console line, a page error or a failed request says about the run:
// `null` when it is no failure. A browser asks for /favicon.ico on its own,
// and the demo has none, so that one refusal is not the demo's.
export function failure(line) {
  const fatal = [
    [/Quitting the application/, "the app quit"],
    [/panicked at/, "the app panicked"],
    [/unknown scene/, "the demo did not know the scene"],
    [/^\[pageerror\]/, "an uncaught error"],
    [/^\[requestfailed\]/, "a request failed"],
    [/^\[http [45]\d\d\] (?!\S*\/favicon\.ico$)/, "a download was refused"],
    [/CONTEXT_LOST_WEBGL|context lost/i, "the WebGL context was lost"],
  ];
  for (const [pattern, why] of fatal) if (pattern.test(line)) return why;
  return null;
}

// The run's verdict from what was seen: the reasons it failed, empty when it
// passed.
export function verdict(state, wantFrames) {
  const reasons = [];
  for (const line of state.console) {
    const why = failure(line);
    if (why) reasons.push(`${why}: ${line.slice(0, 300)}`);
  }
  if (state.error) reasons.push(`the test could not drive the page: ${state.error}`);
  if (state.lost) reasons.push("the WebGL context was lost");
  if (!state.started) reasons.push("the app never started");
  else if (!state.firstDraw) reasons.push("the app never drew");
  if (state.started && !state.cooked) reasons.push("the scene's cooked file (.ashlar.gz) was never fetched");
  if (state.started && !state.maps) reasons.push("no map (.ktx2) was fetched");
  if (state.timedOut) reasons.push("the scene did not finish loading in time");
  if (state.loaded && state.framesAfterLoad < wantFrames) {
    reasons.push(`drew ${state.framesAfterLoad} frames after loading, not ${wantFrames}: it stopped`);
  }
  if (state.flat !== undefined && state.flat !== null) {
    reasons.push(`the frame is ${(state.flat * 100).toFixed(1)}% one colour: nothing was drawn but the clear colour and the panel`);
  }
  return [...new Set(reasons)];
}

// An 8-bit, non-interlaced PNG as Chrome writes a screenshot: width, height,
// channels and the unfiltered pixels.
export function decodePng(buffer) {
  if (buffer.readUInt32BE(0) !== 0x89504e47) throw new Error("not a PNG");
  let offset = 8;
  let width = 0, height = 0, channels = 0;
  const data = [];
  while (offset < buffer.length) {
    const length = buffer.readUInt32BE(offset);
    const type = buffer.toString("latin1", offset + 4, offset + 8);
    const body = buffer.subarray(offset + 8, offset + 8 + length);
    if (type === "IHDR") {
      width = body.readUInt32BE(0);
      height = body.readUInt32BE(4);
      const depth = body[8], colour = body[9], interlace = body[12];
      channels = { 0: 1, 2: 3, 4: 2, 6: 4 }[colour];
      if (depth !== 8 || !channels || interlace !== 0) throw new Error(`unsupported PNG: depth ${depth}, colour type ${colour}, interlace ${interlace}`);
    } else if (type === "IDAT") {
      data.push(body);
    } else if (type === "IEND") {
      break;
    }
    offset += 12 + length;
  }
  const raw = inflateSync(Buffer.concat(data));
  const stride = width * channels;
  const pixels = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    const line = raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1));
    const out = pixels.subarray(y * stride, (y + 1) * stride);
    const up = y > 0 ? pixels.subarray((y - 1) * stride, y * stride) : null;
    for (let x = 0; x < stride; x++) {
      const a = x >= channels ? out[x - channels] : 0;
      const b = up ? up[x] : 0;
      const c = up && x >= channels ? up[x - channels] : 0;
      let predicted = 0;
      if (filter === 1) predicted = a;
      else if (filter === 2) predicted = b;
      else if (filter === 3) predicted = (a + b) >> 1;
      else if (filter === 4) {
        const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
        predicted = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      } else if (filter !== 0) throw new Error(`bad PNG filter ${filter}`);
      out[x] = (line[x] + predicted) & 0xff;
    }
  }
  return { width, height, channels, pixels };
}

// The share of the picture's pixels that are its commonest colour, exactly.
export function commonestShare({ width, height, channels, pixels }) {
  const counts = new Map();
  let best = 0;
  for (let i = 0; i < width * height; i++) {
    let key = 0;
    for (let c = 0; c < Math.min(channels, 3); c++) key = key * 256 + pixels[i * channels + c];
    const n = (counts.get(key) ?? 0) + 1;
    counts.set(key, n);
    if (n > best) best = n;
  }
  return best / (width * height);
}

// A frame that is almost all one colour shows the clear colour and the panel
// and nothing else. In the probe's recorded runs, every scene that drew had
// its commonest colour on 44% of the frame or less, and a run that quit before
// drawing anything had it on 93%. A run that quit after drawing something
// faint sits between the two, at 48-70%, and passes this check; its console
// fails it. On a phone the panel takes more of the frame, so the check is
// weaker there.
export const FLAT = 0.9;

const types = {
  ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm",
  ".css": "text/css", ".png": "image/png", ".ron": "text/plain", ".ktx2": "image/ktx2",
};

// A static server over trunk's output, with the asset root under /assets as
// the site lays it out. Files go as they are on disk, as a static host sends
// them. The browser's own request for /favicon.ico gets an empty answer when
// the demo has none, as a host with a default icon would give.
export function serve(dist, assets) {
  const inside = (root, path) => {
    const file = resolve(root, `.${path}`);
    return file === root || file.startsWith(root + sep) ? file : null;
  };
  const server = createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    let file = path.startsWith("/assets/") ? inside(assets, path.slice("/assets".length)) : inside(dist, path);
    if (!file) { res.writeHead(403).end(); return; }
    if (existsSync(file) && statSync(file).isDirectory()) file = join(file, "index.html");
    if (!existsSync(file)) {
      res.writeHead(path === "/favicon.ico" ? 204 : 404).end();
      return;
    }
    res.writeHead(200, {
      "content-type": types[extname(file)] ?? "application/octet-stream",
      "content-length": statSync(file).size,
      "cache-control": "no-store",
    });
    createReadStream(file).pipe(res);
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

// Runs in the page before its own scripts: counts animation frames, notes the
// app's start, its first draw and any context loss on the demo's canvas.
function instrument() {
  const probe = { frames: 0, started: null, firstDraw: null, lost: 0 };
  window.__smoke = probe;
  addEventListener("TrunkApplicationStarted", () => { probe.started = performance.now(); });
  const raf = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (callback) => raf((stamp) => { probe.frames++; callback(stamp); });
  const getContext = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function (kind, ...rest) {
    const context = getContext.call(this, kind, ...rest);
    if (context && kind === "webgl2" && this.id === "ashlar" && !this.__smoke) {
      this.__smoke = true;
      this.addEventListener("webglcontextlost", () => { probe.lost++; });
    }
    return context;
  };
  const proto = WebGL2RenderingContext.prototype;
  const entries = ["drawElements", "drawArrays", "drawElementsInstanced", "drawArraysInstanced", "drawRangeElements"];
  const originals = Object.fromEntries(entries.map((name) => [name, proto[name]]));
  for (const name of entries) {
    proto[name] = function (...args) {
      if (probe.firstDraw === null) {
        probe.firstDraw = performance.now();
        for (const n of entries) proto[n] = originals[n];
      }
      return originals[name].apply(this, args);
    };
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function run(puppeteer, o, server, scene) {
  // A phone's own pixel ratio would make SwiftShader draw a 1082 by 2402
  // frame; one is enough to compile and run the handheld shaders.
  const viewport = scene.phone
    ? { width: 412, height: 915, deviceScaleFactor: 1, isMobile: true, hasTouch: true }
    : { width: 1280, height: 720, deviceScaleFactor: 1 };
  const args = [
    "--no-first-run", "--no-default-browser-check", "--ignore-gpu-blocklist",
    `--use-angle=${o.angle}`, `--window-size=${viewport.width},${viewport.height}`,
  ];
  // Chrome only lets WebGL fall back to SwiftShader when told it may.
  if (o.angle === "swiftshader") args.push("--enable-unsafe-swiftshader");
  else args.push("--enable-gpu");
  const label = scene.phone ? `${scene.name}_phone` : scene.name;
  const state = {
    console: [], started: false, firstDraw: false, lost: false, timedOut: false, loaded: false,
    framesAfterLoad: 0, cooked: 0, maps: 0, flat: null, error: null,
  };
  const started = Date.now();
  const profile = mkdtempSync(join(tmpdir(), "web-smoke-"));
  let browser = null;
  try {
    browser = await puppeteer.launch({
      executablePath: o.chrome, headless: true, args, userDataDir: profile,
      defaultViewport: null, protocolTimeout: (o.timeout + o.frameTimeout + 60) * 1000,
    });
    const page = await browser.newPage();
    await page.setViewport(viewport);
    if (scene.phone) {
      await page.setUserAgent("Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Mobile Safari/537.36");
    }
    page.on("console", (m) => state.console.push(`[${m.type()}] ${m.text()}`));
    page.on("pageerror", (e) => state.console.push(`[pageerror] ${e.message}`));
    const inflight = new Set();
    let lastNet = Date.now();
    page.on("request", (r) => { inflight.add(r); lastNet = Date.now(); });
    page.on("requestfinished", (r) => {
      inflight.delete(r); lastNet = Date.now();
      const status = r.response()?.status() ?? 0;
      if (status >= 400) state.console.push(`[http ${status}] ${r.url()}`);
      else if (status === 200 && r.url().endsWith(".ashlar.gz")) state.cooked++;
      else if (status === 200 && r.url().endsWith(".ktx2")) state.maps++;
    });
    page.on("requestfailed", (r) => {
      inflight.delete(r); lastNet = Date.now();
      state.console.push(`[requestfailed] ${r.url()} ${r.failure()?.errorText ?? ""}`);
    });
    await page.evaluateOnNewDocument(instrument);
    const query = new URLSearchParams({ scene: scene.name });
    if (scene.phone) query.set("quality", "handheld");
    const url = `http://127.0.0.1:${server.address().port}/?${query}`;
    await page.goto(url, { waitUntil: "domcontentloaded", timeout: o.timeout * 1000 });

    // Loaded: started, drawn, the scene's cooked file and maps fetched, and
    // the network quiet; a fatal line ends the wait at once.
    const deadline = started + o.timeout * 1000;
    const fatal = () => state.console.some((line) => failure(line));
    let probe;
    for (;;) {
      await sleep(250);
      probe = await page.evaluate(() => ({ ...window.__smoke }));
      if (probe.lost || fatal()) break;
      if (probe.started && probe.firstDraw && state.cooked && state.maps && inflight.size === 0 && Date.now() - lastNet >= o.quiet) {
        state.loaded = true;
        break;
      }
      if (Date.now() > deadline) { state.timedOut = true; break; }
    }
    // Then it has to keep drawing: Bevy quits on a render error and the page
    // stops asking for frames without losing its context. The frames get a
    // deadline of their own, so a slow load does not count as a stop.
    if (state.loaded) {
      const before = probe.frames;
      const frameDeadline = Date.now() + o.frameTimeout * 1000;
      while (Date.now() < frameDeadline) {
        await sleep(250);
        probe = await page.evaluate(() => ({ ...window.__smoke }));
        state.framesAfterLoad = probe.frames - before;
        if (probe.lost || fatal() || state.framesAfterLoad >= o.frames) break;
      }
      const picture = await page.screenshot({ path: join(o.out, `${label}.png`) });
      const share = commonestShare(decodePng(Buffer.from(picture)));
      state.commonest = share;
      if (share > FLAT) state.flat = share;
    }
    state.started = probe.started !== null;
    state.firstDraw = probe.firstDraw !== null;
    state.lost = probe.lost > 0;
  } catch (e) {
    state.error = e.message ?? String(e);
  } finally {
    await browser?.close().catch(() => {});
    rmSync(profile, { recursive: true, force: true });
  }
  const reasons = verdict(state, o.frames);
  const result = {
    scene: label, seconds: Math.round((Date.now() - started) / 100) / 10,
    framesAfterLoad: state.framesAfterLoad, fetched: { cooked: state.cooked, maps: state.maps },
    commonestColourShare: state.commonest ?? null,
    passed: reasons.length === 0, reasons, console: state.console.slice(-60),
  };
  writeFileSync(join(o.out, `${label}.json`), JSON.stringify(result, null, 2));
  return result;
}

async function main() {
  const o = parse(process.argv.slice(2));
  if (o.help) { console.log(usage); return 0; }
  const catalog = join(repo, "examples/web/src/catalog.rs");
  if (existsSync(catalog)) {
    const known = catalogScenes(readFileSync(catalog, "utf8"));
    const unknown = o.scenes.filter((s) => !known.includes(s.name)).map((s) => s.name);
    if (unknown.length) throw new Error(`the demo has no scene ${unknown.join(", ")}; it has ${known.join(", ")}`);
  }
  o.dist = resolve(o.dist);
  if (!existsSync(join(o.dist, "index.html"))) throw new Error(`no index.html in ${o.dist}; build the demo with trunk first`);
  o.assets = resolve(o.assets ?? (existsSync(join(o.dist, "assets")) ? join(o.dist, "assets") : join(repo, "target/web/assets")));
  if (!existsSync(join(o.assets, "formats.ron"))) throw new Error(`no formats.ron in ${o.assets}; run the demo's content step first`);
  mkdirSync(o.out, { recursive: true });
  const { default: puppeteer } = await import("puppeteer-core");
  const server = await serve(o.dist, o.assets);
  let failed = 0;
  try {
    for (const scene of o.scenes) {
      const result = await run(puppeteer, o, server, scene);
      if (result.passed) {
        console.log(`ok    ${result.scene}: ${result.framesAfterLoad} frames after loading, ${result.seconds} s`);
      } else {
        failed++;
        console.log(`FAIL  ${result.scene} after ${result.seconds} s:`);
        for (const reason of result.reasons) console.log(`        ${reason}`);
        console.log("      last console lines:");
        for (const line of result.console.slice(-15)) console.log(`        ${line.slice(0, 200)}`);
      }
    }
  } finally {
    server.close();
  }
  console.log(`${o.scenes.length - failed} of ${o.scenes.length} scenes passed; screenshots and logs in ${o.out}`);
  return failed ? 1 : 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().then((code) => process.exit(code), (e) => { console.error(e.message ?? e); process.exit(2); });
}
