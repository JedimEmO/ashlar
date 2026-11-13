// `node --test tools/web-probe/`: the smoke test's verdict, without a browser.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { tmpdir } from "node:os";
import { deflateSync } from "node:zlib";
import { FLAT, catalogScenes, commonestShare, decodePng, failure, parse, serve, verdict } from "./smoke.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const recorded = (name) => JSON.parse(readFileSync(join(here, "fixtures", name), "utf8")).console;

const healthy = {
  console: recorded("console-healthy.json"), started: true, firstDraw: true, lost: false, timedOut: false,
  loaded: true, framesAfterLoad: 20, cooked: 1, maps: 12, flat: null, error: null,
};

test("a recorded healthy run passes, the browser's own favicon request included", () => {
  assert.ok(healthy.console.some((line) => line.includes("/favicon.ico")));
  assert.deepEqual(verdict(healthy, 20), []);
});

test("the recorded run that quit on the WebGL2 shader fails for that and nothing else", () => {
  const reasons = verdict({ ...healthy, console: recorded("console-quit.json") }, 20);
  assert.equal(reasons.length, 1, reasons.join("\n"));
  assert.match(reasons[0], /^the app quit: .*Quitting the application/);
});

test("a panic, a page error, a refused download, a lost context and an unknown scene each fail", () => {
  assert.equal(failure("[error] panicked at src/lib.rs:1:1: boom"), "the app panicked");
  assert.equal(failure("[pageerror] RuntimeError: unreachable"), "an uncaught error");
  assert.equal(failure("[http 404] http://127.0.0.1/assets/buildings/x.ashlar.gz"), "a download was refused");
  assert.equal(failure("[http 404] http://127.0.0.1/favicon.ico.gz"), "a download was refused");
  assert.equal(failure("[http 404] http://127.0.0.1:41000/favicon.ico"), null);
  assert.equal(failure("[requestfailed] http://127.0.0.1/a net::ERR_FAILED"), "a request failed");
  assert.equal(failure("[warning] WebGL: CONTEXT_LOST_WEBGL: loseContext: context lost"), "the WebGL context was lost");
  assert.equal(failure('[log] WARN ashlar_web: unknown scene "bridge"; see --help for scene names'), "the demo did not know the scene");
  assert.equal(failure("[log] INFO ashlar_web: scene loaded"), null);
  assert.deepEqual(verdict({ ...healthy, lost: true }, 20), ["the WebGL context was lost"]);
});

test("an app that stops drawing after it loaded fails", () => {
  const reasons = verdict({ ...healthy, framesAfterLoad: 3 }, 20);
  assert.match(reasons[0], /drew 3 frames after loading, not 20/);
});

test("an app that never starts, never draws or never fetches its scene fails, and says which", () => {
  const idle = { ...healthy, loaded: false, framesAfterLoad: 0 };
  assert.deepEqual(verdict({ ...idle, started: false, firstDraw: false }, 20), ["the app never started"]);
  assert.deepEqual(verdict({ ...idle, firstDraw: false }, 20), ["the app never drew"]);
  assert.deepEqual(verdict({ ...idle, cooked: 0, timedOut: true }, 20), [
    "the scene's cooked file (.ashlar.gz) was never fetched",
    "the scene did not finish loading in time",
  ]);
  assert.deepEqual(verdict({ ...idle, maps: 0, timedOut: true }, 20), [
    "no map (.ktx2) was fetched",
    "the scene did not finish loading in time",
  ]);
});

test("a flat frame and an error driving the page each fail", () => {
  assert.match(verdict({ ...healthy, flat: 0.93 }, 20)[0], /93\.0% one colour/);
  assert.match(verdict({ ...healthy, error: "Protocol error" }, 20)[0], /could not drive the page: Protocol error/);
});

// A PNG of `rows` (arrays of [r, g, b]), each row written with a different
// filter so the decoder's five are all exercised.
function png(rows) {
  const width = rows[0].length;
  const chunk = (type, body) => {
    const head = Buffer.alloc(8);
    head.writeUInt32BE(body.length, 0);
    head.write(type, 4, "latin1");
    return Buffer.concat([head, body, Buffer.alloc(4)]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(rows.length, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  const stride = width * 3;
  const flat = rows.map((row) => Buffer.from(row.flat()));
  const lines = flat.map((line, y) => {
    const filter = y % 5;
    const up = y > 0 ? flat[y - 1] : Buffer.alloc(stride);
    const out = Buffer.alloc(stride + 1);
    out[0] = filter;
    for (let x = 0; x < stride; x++) {
      const a = x >= 3 ? line[x - 3] : 0, b = up[x], c = x >= 3 ? up[x - 3] : 0;
      const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
      const predicted = [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][filter];
      out[x + 1] = (line[x] - predicted) & 0xff;
    }
    return out;
  });
  const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  return Buffer.concat([signature, chunk("IHDR", ihdr), chunk("IDAT", deflateSync(Buffer.concat(lines))), chunk("IEND", Buffer.alloc(0))]);
}

test("a screenshot decodes to its pixels, and a flat one reads as flat", () => {
  const rows = Array.from({ length: 10 }, (_, y) => Array.from({ length: 10 }, (_, x) => [x * 20, y * 20, (x * y) % 256]));
  const image = decodePng(png(rows));
  assert.equal(image.width, 10);
  assert.equal(image.height, 10);
  assert.deepEqual([...image.pixels], rows.flat(2));
  assert.equal(commonestShare(image), 0.01);
  const black = Array.from({ length: 10 }, () => Array.from({ length: 10 }, () => [3, 3, 4]));
  black[0][0] = [200, 160, 90];
  assert.ok(commonestShare(decodePng(png(black))) > FLAT);
});

test("options take scenes with an optional phone mode and refuse the rest", () => {
  const o = parse(["--scenes", "stone-bridge, city-alley:phone", "--frames", "5", "--frame-timeout", "30"]);
  assert.deepEqual(o.scenes, [{ name: "stone-bridge", phone: false }, { name: "city-alley", phone: true }]);
  assert.equal(o.frames, 5);
  assert.equal(o.frameTimeout, 30);
  assert.equal(o.angle, "swiftshader");
  assert.throws(() => parse(["--scenes", "a:tablet"]), /bad scene/);
  assert.throws(() => parse(["--frames", "0"]), /positive number/);
  assert.throws(() => parse(["--colour", "red"]), /unknown option/);
  assert.throws(() => parse(["--scenes", " , "]), /names no scene/);
});

test("the scene names come from the demo's catalog", () => {
  const names = catalogScenes(readFileSync(join(here, "../../examples/web/src/catalog.rs"), "utf8"));
  assert.equal(names.length, 12);
  assert.ok(names.includes("stone-bridge"));
  assert.ok(names.includes("interior"));
});

test("the server lays the asset root under /assets and nothing outside either root", async () => {
  const root = mkdtempSync(join(tmpdir(), "smoke-test-"));
  const dist = join(root, "dist");
  const assets = join(root, "assets");
  mkdirSync(dist);
  mkdirSync(assets);
  writeFileSync(join(dist, "index.html"), "page");
  writeFileSync(join(assets, "formats.ron"), "()");
  writeFileSync(join(root, "secret"), "no");
  const server = await serve(dist, assets);
  const base = `http://127.0.0.1:${server.address().port}`;
  try {
    assert.equal(await (await fetch(`${base}/`)).text(), "page");
    assert.equal(await (await fetch(`${base}/assets/formats.ron`)).text(), "()");
    assert.equal((await fetch(`${base}/missing.wasm`)).status, 404);
    assert.equal((await fetch(`${base}/favicon.ico`)).status, 204);
    assert.notEqual((await fetch(`${base}/%2e%2e/secret`)).status, 200);
    assert.notEqual((await fetch(`${base}/assets/%2e%2e/secret`)).status, 200);
  } finally {
    server.close();
    rmSync(root, { recursive: true, force: true });
  }
});
