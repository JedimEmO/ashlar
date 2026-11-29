// A smoke test for the browser builds: open the web demo's scenes, or the
// template game, in headless Chrome on WebGPU, and fail if the app quits,
// panics, raises a WebGPU validation error, loses its device, fails a
// download, never fetches its scene, stops drawing once it has loaded, or
// shows one flat colour. It measures nothing; probe.mjs does that.
//
//   node tools/web-probe/smoke.mjs --dist target/web/dist --assets target/web/assets --angle swiftshader \
//     --scenes interior:phone,stone-bridge:refused
//   node tools/web-probe/smoke.mjs --app slice --dist target/slice/dist
//
// `--angle vulkan` is this machine's GPU through Dawn's Vulkan backend, and
// `--angle swiftshader` is Chrome's CPU WebGPU, which a hosted runner without
// a GPU has. SwiftShader is below the browser floor: it lets a shader read 16
// textures and write 4, so there the full tier is refused and the phone tier
// draws.
//
// Each scene opens in a fresh browser. A `:phone` suffix emulates a phone and
// asks for the handheld tier, so that tier's shaders compile. A `:refused`
// suffix expects the page check's refusal instead of a frame: the run passes
// when the message shows within 30 s with the adapter's two numbers in it, the
// app never starts, and no module download starts after the refusal.
import { createServer } from "node:http";
import { createReadStream, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, extname, join, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { tmpdir } from "node:os";
import { inflateSync } from "node:zlib";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../..");

const usage = `node smoke.mjs [options]

  --app NAME          demo (default, examples/web) or slice (the template game,
                      examples/integration-game, which takes no scene)
  --dist DIR          trunk's output (default target/web/dist, or
                      target/slice/dist with --app slice)
  --assets DIR        the content step's output, served as /assets
                      (default DIST/assets, else target/web/assets)
  --scenes LIST       comma-separated demo scenes, each optionally :phone,
                      :refused or both (default stone-bridge,interior:phone);
                      with --app slice, "slice" (the default) or "slice:refused"
  --chrome PATH       the browser (default $CHROME, else /usr/bin/google-chrome)
  --angle BACKEND     vulkan (default, this machine's GPU) or swiftshader
                      (Chrome's CPU WebGPU, no GPU needed)
  --frames N          frames it must draw after loading (default 20)
  --timeout SECONDS   per scene, to load (default 300)
  --frame-timeout SECONDS
                      after loading, to draw those frames (default 120)
  --quiet MS          network silence that counts as loaded (default 3000)
  --flat-check on     fail a screenshot that is one flat colour (default off:
                      headless Chrome 157 puts no WebGPU canvas into a
                      screenshot, so the check sees the page and not the frame)
  --out DIR           a screenshot and a JSON file per scene
                      (default target/web-probe/smoke)
`;

// The Chrome flags that give a headless browser a WebGPU adapter. `vulkan` is
// Dawn's Vulkan backend on the machine's GPU; Chrome on Linux under X11 offers
// no core WebGPU adapter without `--enable-unsafe-webgpu`. `swiftshader` is
// Chrome's CPU adapter, which Chrome only hands out when told it may.
export function chromeFlags(angle) {
  const flags = {
    vulkan: ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-angle=vulkan", "--enable-gpu", "--ignore-gpu-blocklist"],
    // The last two put Chrome's own compositor on SwiftShader's Vulkan too.
    // Without them Chrome 158 has no shared image a WebGPU canvas can
    // present into ("Could not find SharedImageBackingFactory ...
    // WebgpuSwapChainTexture" in the GPU process's log), the first frame
    // loses the device, and Bevy quits on the loss.
    swiftshader: [
      "--enable-unsafe-webgpu", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--use-webgpu-adapter=swiftshader",
      "--use-vulkan=swiftshader", "--enable-features=Vulkan",
    ],
  }[angle];
  if (!flags) throw new Error(`--angle wants vulkan or swiftshader, not ${angle}`);
  return flags;
}

export function parse(argv) {
  const o = {
    app: "demo", dist: null, assets: null, scenes: null,
    chrome: process.env.CHROME ?? "/usr/bin/google-chrome", angle: "vulkan",
    frames: 20, timeout: 300, "frame-timeout": 120, quiet: 3000, "flat-check": "off", out: join(repo, "target/web-probe/smoke"),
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
  if (o["flat-check"] !== "on" && o["flat-check"] !== "off") throw new Error(`--flat-check wants on or off, not ${o["flat-check"]}`);
  o.flatCheck = o["flat-check"] === "on";
  delete o["flat-check"];
  chromeFlags(o.angle);
  if (o.app !== "demo" && o.app !== "slice") throw new Error(`--app wants demo or slice, not ${o.app}`);
  o.dist ??= join(repo, o.app === "slice" ? "target/slice/dist" : "target/web/dist");
  // The template game has no query string and so no scene: its one run is
  // `slice`, which takes the `:refused` mode as a demo scene does.
  o.scenes ??= o.app === "slice" ? "slice" : "stone-bridge,interior:phone";
  o.scenes = o.scenes.split(",").map((s) => s.trim()).filter(Boolean).map((s) => {
    const [name, ...modes] = s.split(":");
    const bad = modes.some((m) => m !== "phone" && m !== "refused") || new Set(modes).size !== modes.length;
    if (!name || bad) throw new Error(`bad scene ${s}: NAME, NAME:phone, NAME:refused or NAME:phone:refused`);
    return { name, phone: modes.includes("phone"), refused: modes.includes("refused") };
  });
  if (!o.scenes.length) throw new Error("--scenes names no scene");
  if (o.app === "slice" && o.scenes.some((s) => s.name !== "slice" || s.phone)) {
    throw new Error("--app slice takes no scene but `slice` or `slice:refused`");
  }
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
//
// `[gpuerror]` lines are the instrumentation's: an uncaptured WebGPU error,
// which is how a validation failure arrives, logged with `console.error`. The page check throws an
// `Error("ashlar: <reason>")` when it refuses, which reaches the page as an
// uncaught error; that is the refusal, named apart from other errors so that a
// scene asked for as `:refused` can expect it.
export const REFUSED = "the page check refused";
export function failure(line) {
  const fatal = [
    [/Quitting the application/, "the app quit"],
    [/panicked at/, "the app panicked"],
    [/Unable to find a GPU/, "Bevy found no WebGPU adapter"],
    [/^\[error\] \[gpuerror\] /, "a WebGPU validation error"],
    [/unknown scene/, "the demo did not know the scene"],
    [/^\[pageerror\] (Error: )?ashlar: /, REFUSED],
    [/Failed to load module script/, "a script of the page did not load"],
    [/^\[pageerror\]/, "an uncaught error"],
    [/^\[requestfailed\]/, "a request failed"],
    [/^\[http [45]\d\d\] (?!\S*\/favicon\.ico$)/, "a download was refused"],
  ];
  for (const [pattern, why] of fatal) if (pattern.test(line)) return why;
  return null;
}

// The verdict on a scene asked for as `:refused`: the page check must refuse
// with a message that names the adapter's two numbers, and nothing else may
// go wrong. `state.refusal` is what the run saw: the message's text, the
// adapter's limits, whether the app started, and the module downloads that
// started after the refusal. Trunk's preload starts one before the check
// runs; that one is noted in the result and does not fail the run.
export function refusedVerdict(state) {
  const reasons = [];
  for (const line of state.console) {
    const why = failure(line);
    if (why && why !== REFUSED) reasons.push(`${why}: ${line.slice(0, 300)}`);
  }
  if (state.error) reasons.push(`the test could not drive the page: ${state.error}`);
  const r = state.refusal ?? {};
  if (!r.message) {
    reasons.push("the page showed no refusal within 30 s");
  } else {
    const { sampled, storage } = r.adapter ?? {};
    const named = sampled !== undefined && storage !== undefined
      && r.message.includes(`read ${sampled} textures`) && r.message.includes(`write ${storage}`);
    if (!named) reasons.push(`the refusal does not name the adapter's ${sampled} and ${storage}: ${r.message.slice(0, 200)}`);
  }
  if (!state.console.some((line) => failure(line) === REFUSED)) reasons.push("the page check threw no `ashlar: ` error");
  if (state.started) reasons.push("the app started although the page refused");
  if (r.modulesAfter) reasons.push(`${r.modulesAfter} module download(s) started after the refusal`);
  return [...new Set(reasons)];
}

// The run's verdict from what was seen: the reasons it failed, empty when it
// passed.
export function verdict(state, wantFrames, { refused = false } = {}) {
  if (refused) return refusedVerdict(state);
  const reasons = [];
  for (const line of state.console) {
    const why = failure(line);
    if (why) reasons.push(`${why}: ${line.slice(0, 300)}`);
  }
  if (state.error) reasons.push(`the test could not drive the page: ${state.error}`);
  if (state.lost) reasons.push(`the WebGPU device was lost: ${state.lost}`);
  if (!state.started) reasons.push("the app never started");
  else if (!state.firstDraw) reasons.push("the app never drew");
  if (state.started && !state.cooked) reasons.push("no cooked file (.ashlar or .ashlar.gz) was fetched");
  if (state.started && !state.maps) reasons.push("no map (.ktx2) was fetched");
  if (state.timedOut) reasons.push("the scene did not finish loading in time");
  if (state.loaded && state.framesAfterLoad < wantFrames) {
    reasons.push(`drew ${state.framesAfterLoad} frames after loading, not ${wantFrames}: it stopped`);
  }
  if (state.loaded && !state.submitsAfterLoad) {
    reasons.push("submitted no work to the GPU queue after loading: it stopped");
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
// and nothing else. The check is off by default: headless Chrome 157 on this
// machine composites no WebGPU canvas into a screenshot, which shows the
// page's background on Vulkan and a white box on SwiftShader, and a canvas
// read back with `drawImage` is empty, so a screenshot cannot tell a drawn
// frame from a blank one. The queue's submits after loading are the sign of
// drawing instead. `--flat-check on` restores the check where it can see.
// The figures below are from the earlier GL builds, whose canvas a screenshot
// could read. In the probe's recorded runs, every scene that drew had
// its commonest colour on 44% of the frame or less, and a run that quit before
// drawing anything had it on 93%. A run that quit after drawing something
// faint sits between the two, at 48-70%, and passes this check; its console
// fails it. On a phone the panel takes more of the frame, so the check is
// weaker there.
export const FLAT = 0.9;

const types = {
  ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".wasm": "application/wasm",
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

// Runs in the page before its own scripts: counts animation frames and queue
// submits, notes the app's start and its first submit, and listens on every
// device the page asks for, for a loss and for uncaptured errors, which is
// how a WebGPU validation failure arrives. wgpu sets the device's own
// `onuncapturederror` after this listener, so this one hears an error first
// and logs it as `[gpuerror] <message>`, in order with what the app logs next.
// A shader module's compilation errors are logged as `[shadererror]`.
export function instrument() {
  const probe = { frames: 0, submits: 0, started: null, firstDraw: null, lost: null };
  window.__smoke = probe;
  addEventListener("TrunkApplicationStarted", () => { probe.started = performance.now(); });
  const raf = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = (callback) => raf((stamp) => { probe.frames++; callback(stamp); });
  if (!window.GPUAdapter) return;
  const requestDevice = GPUAdapter.prototype.requestDevice;
  GPUAdapter.prototype.requestDevice = async function (...args) {
    const device = await requestDevice.apply(this, args);
    device.lost.then((info) => { probe.lost = `${info.reason || "lost"}: ${info.message}`; });
    device.addEventListener("uncapturederror", (event) => {
      console.error(`[gpuerror] ${event.error?.message ?? event.error}`);
    });
    return device;
  };
  // A shader the browser refuses reaches the app only as "invalid due to a previous
  // error". The compiler's own words are asked for here, and logged with the lines
  // of the source they point at.
  const createShaderModule = GPUDevice.prototype.createShaderModule;
  GPUDevice.prototype.createShaderModule = function (descriptor) {
    const module = createShaderModule.call(this, descriptor);
    probe.modules = (probe.modules || 0) + 1;
    module.getCompilationInfo().then((info) => {
      if (probe.modules === 1 || info.messages.length) console.warn(`[shaderprobe] module ${probe.modules}: ${info.messages.length} messages`);
      const lines = String(descriptor?.code ?? "").split("\n");
      for (const message of info.messages) {
        if (message.type === "info") continue;
        const at = lines.slice(Math.max(0, message.lineNum - 3), message.lineNum + 1).join(" | ");
        console.warn(`[shadererror] ${message.lineNum}:${message.linePos} ${message.message} :: ${at}`);
      }
    }).catch(() => {
      // A device lost before the answer comes rejects this promise. The loss
      // is reported on its own; this is the probe's question, not the page's.
    });
    return module;
  };
  const submit = GPUQueue.prototype.submit;
  GPUQueue.prototype.submit = function (...args) {
    if (probe.firstDraw === null) probe.firstDraw = performance.now();
    probe.submits++;
    return submit.apply(this, args);
  };
}

// Whether a request is for the module: trunk's preload and wasm-bindgen's
// fetch both ask for the `_bg.wasm` file.
const isModule = (url) => new URL(url).pathname.endsWith(".wasm");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function run(puppeteer, o, server, scene) {
  // A phone's own pixel ratio would make SwiftShader draw a 1082 by 2402
  // frame; one is enough to compile and run the handheld shaders.
  const viewport = scene.phone
    ? { width: 412, height: 915, deviceScaleFactor: 1, isMobile: true, hasTouch: true }
    : { width: 1280, height: 720, deviceScaleFactor: 1 };
  const args = [
    "--no-first-run", "--no-default-browser-check",
    `--window-size=${viewport.width},${viewport.height}`, ...chromeFlags(o.angle),
  ];
  const label = [scene.name, scene.phone ? "phone" : null, scene.refused ? "refused" : null].filter(Boolean).join("_");
  const state = {
    console: [], started: false, firstDraw: false, lost: null, timedOut: false, loaded: false,
    framesAfterLoad: 0, submitsAfterLoad: 0, cooked: 0, maps: 0, mapCopies: new Set(), flat: null, error: null,
    refusal: null,
  };
  const started = Date.now();
  const profile = mkdtempSync(join(tmpdir(), "web-smoke-"));
  // When each module download started, in Date.now() time.
  const modules = [];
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
    page.on("request", (r) => {
      inflight.add(r); lastNet = Date.now();
      if (isModule(r.url())) modules.push(Date.now());
    });
    page.on("requestfinished", (r) => {
      inflight.delete(r); lastNet = Date.now();
      const status = r.response()?.status() ?? 0;
      const path = new URL(r.url()).pathname;
      if (status >= 400) state.console.push(`[http ${status}] ${r.url()}`);
      else if (status === 200 && /\.ashlar(\.gz)?$/.test(path)) state.cooked++;
      else if (status === 200 && path.endsWith(".ktx2")) {
        state.maps++;
        const copy = path.match(/\/assets\/([^/]*materials[^/]*)\//)?.[1];
        if (copy) state.mapCopies.add(copy);
      }
    });
    page.on("requestfailed", (r) => {
      inflight.delete(r); lastNet = Date.now();
      state.console.push(`[requestfailed] ${r.url()} ${r.failure()?.errorText ?? ""}`);
    });
    await page.evaluateOnNewDocument(instrument);
    const query = new URLSearchParams(o.app === "demo" ? { scene: scene.name } : {});
    if (scene.phone) query.set("quality", "handheld");
    const url = `http://127.0.0.1:${server.address().port}/${query.size ? `?${query}` : ""}`;
    await page.goto(url, { waitUntil: "domcontentloaded", timeout: o.timeout * 1000 });

    const poll = () => page.evaluate(() => ({ ...window.__smoke }));
    let probe;

    if (scene.refused) {
      // The refusal: the message over the canvas, within 30 s.
      const deadline = Date.now() + 30_000;
      let refusedAt = null;
      while (Date.now() < deadline) {
        await sleep(250);
        probe = await poll();
        const message = await page.evaluate(() => {
          const box = document.getElementById("ashlar-webgpu-message");
          const shown = box && box.getBoundingClientRect().width > 0 && getComputedStyle(box).visibility !== "hidden";
          return shown ? box.innerText : null;
        });
        if (message) { refusedAt = Date.now(); state.refusal = { message }; break; }
        if (probe.started) break;
      }
      if (state.refusal) {
        // A few seconds more, in which nothing may start.
        await sleep(3000);
        probe = await poll();
        state.refusal.adapter = await page.evaluate(async () => {
          const a = await navigator.gpu?.requestAdapter({ powerPreference: "high-performance" })
            ?? await navigator.gpu?.requestAdapter({ powerPreference: "high-performance" });
          return a ? { sampled: a.limits.maxSampledTexturesPerShaderStage, storage: a.limits.maxStorageTexturesPerShaderStage } : null;
        });
        state.refusal.modulesBefore = modules.filter((t) => t <= refusedAt).length;
        state.refusal.modulesAfter = modules.filter((t) => t > refusedAt).length;
        await page.screenshot({ path: join(o.out, `${label}.png`) });
      }
      state.started = probe?.started !== null && probe?.started !== undefined;
    } else {
      // Loaded: started, drawn, the scene's cooked file and maps fetched, and
      // the network quiet; a fatal line ends the wait at once.
      const deadline = started + o.timeout * 1000;
      const fatal = () => state.console.some((line) => failure(line));
      for (;;) {
        await sleep(250);
        probe = await poll();
        if (probe.lost || fatal()) break;
        if (probe.started && probe.firstDraw && state.cooked && state.maps && inflight.size === 0 && Date.now() - lastNet >= o.quiet) {
          state.loaded = true;
          break;
        }
        if (Date.now() > deadline) { state.timedOut = true; break; }
      }
      // Then it has to keep drawing: Bevy quits on a render error and the
      // page stops submitting work without losing its device. The frames get
      // a deadline of their own, so a slow load does not count as a stop.
      if (state.loaded) {
        const before = probe.frames;
        const submitsBefore = probe.submits;
        const frameDeadline = Date.now() + o.frameTimeout * 1000;
        while (Date.now() < frameDeadline) {
          await sleep(250);
          probe = await poll();
          state.framesAfterLoad = probe.frames - before;
          state.submitsAfterLoad = probe.submits - submitsBefore;
          if (probe.lost || fatal() || (state.framesAfterLoad >= o.frames && state.submitsAfterLoad >= o.frames)) break;
        }
        const picture = await page.screenshot({ path: join(o.out, `${label}.png`) });
        const share = commonestShare(decodePng(Buffer.from(picture)));
        state.commonest = share;
        if (o.flatCheck && share > FLAT) state.flat = share;
      }
      state.started = probe.started !== null;
      state.firstDraw = probe.firstDraw !== null;
      state.lost = probe.lost;
    }
  } catch (e) {
    state.error = e.message ?? String(e);
  } finally {
    await browser?.close().catch(() => {});
    rmSync(profile, { recursive: true, force: true });
  }
  const reasons = verdict(state, o.frames, { refused: scene.refused });
  const result = {
    scene: label, angle: o.angle, seconds: Math.round((Date.now() - started) / 100) / 10,
    framesAfterLoad: state.framesAfterLoad, submitsAfterLoad: state.submitsAfterLoad,
    fetched: { cooked: state.cooked, maps: state.maps, mapCopies: [...state.mapCopies], modules: modules.length },
    commonestColourShare: state.commonest ?? null, refusal: state.refusal,
    passed: reasons.length === 0, reasons, console: state.console.slice(-60),
  };
  writeFileSync(join(o.out, `${label}.json`), JSON.stringify(result, null, 2));
  return result;
}

async function main() {
  const o = parse(process.argv.slice(2));
  if (o.help) { console.log(usage); return 0; }
  const catalog = join(repo, "examples/web/src/catalog.rs");
  if (o.app === "demo" && existsSync(catalog)) {
    const known = catalogScenes(readFileSync(catalog, "utf8"));
    const unknown = o.scenes.filter((s) => !known.includes(s.name)).map((s) => s.name);
    if (unknown.length) throw new Error(`the demo has no scene ${unknown.join(", ")}; it has ${known.join(", ")}`);
  }
  o.dist = resolve(o.dist);
  if (!existsSync(join(o.dist, "index.html"))) throw new Error(`no index.html in ${o.dist}; build the ${o.app} with trunk first`);
  o.assets = resolve(o.assets ?? (existsSync(join(o.dist, "assets")) ? join(o.dist, "assets") : join(repo, "target/web/assets")));
  // The demo's content step writes formats.ron at the asset root; the
  // template game's writes its world's manifest under world/.
  const marker = o.app === "slice" ? "world/manifest.world.ron" : "formats.ron";
  if (!existsSync(join(o.assets, marker))) throw new Error(`no ${marker} in ${o.assets}; run the ${o.app}'s content step first`);
  mkdirSync(o.out, { recursive: true });
  const { default: puppeteer } = await import("puppeteer-core");
  const server = await serve(o.dist, o.assets);
  let failed = 0;
  try {
    for (const scene of o.scenes) {
      const result = await run(puppeteer, o, server, scene);
      if (result.passed && result.refusal) {
        const { adapter, modulesBefore } = result.refusal;
        console.log(`ok    ${result.scene}: refused at ${adapter.sampled} sampled and ${adapter.storage} storage textures, `
          + `${modulesBefore} module download(s) started before the refusal, ${result.seconds} s`);
      } else if (result.passed) {
        console.log(`ok    ${result.scene}: ${result.framesAfterLoad} frames and ${result.submitsAfterLoad} submits after loading, `
          + `maps from ${result.fetched.mapCopies.join(", ") || "nowhere"}, ${result.seconds} s`);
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
