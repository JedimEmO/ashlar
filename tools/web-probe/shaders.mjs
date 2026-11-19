// Every ashlar shader stage compiled by the browser's own WebGPU compiler.
//
//   ASHLAR_WGSL_DUMP=target/webgpu/wgsl cargo test -p ashlar-bevy --features strands --test webgpu_limits
//   node tools/web-probe/shaders.mjs target/webgpu/wgsl
//
// The test writes each composed stage as the WGSL that wgpu's WebGPU backend
// sends a browser, one `<n>-<stage>.wgsl` file per stage with its pipeline key
// on the first line. This hands each file to `createShaderModule` in headless
// Chrome on this machine's GPU, on a device asked for with the adapter's own
// limits as Bevy asks for one, and fails on any compilation message of type
// `error`. naga has already validated the text; this is where Chrome's Tint
// disagrees, for instance on derivatives in non-uniform control flow, which
// WGSL makes an error. Warnings are printed and do not fail the run.
import { createServer } from "node:http";
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
import puppeteer from "puppeteer-core";
import { chromeFlags } from "./smoke.mjs";

const dir = resolve(process.argv[2] ?? "target/webgpu/wgsl");
const angle = process.argv[3] ?? "vulkan";
const files = readdirSync(dir).filter((f) => f.endsWith(".wgsl")).sort((a, b) => parseInt(a) - parseInt(b) || a.localeCompare(b));
if (!files.length) throw new Error(`no .wgsl files in ${dir}; run the webgpu_limits test with ASHLAR_WGSL_DUMP=${dir}`);

// WebGPU needs a secure context, and an empty page from 127.0.0.1 is one.
const server = createServer((_, res) => res.writeHead(200, { "content-type": "text/html" }).end("<!doctype html><title>shaders</title>"));
await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
const profile = mkdtempSync(join(tmpdir(), "web-shaders-"));
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? "/usr/bin/google-chrome", headless: true, userDataDir: profile,
  args: ["--no-first-run", "--no-default-browser-check", ...chromeFlags(angle)], protocolTimeout: 1_800_000,
});
let errors = 0, warnings = 0, failed = [];
try {
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
  const adapter = await page.evaluate(async () => {
    const ask = () => navigator.gpu?.requestAdapter({ powerPreference: "high-performance" });
    // A fresh headless Chrome answers the first request with null.
    let a = await ask();
    if (!a) { await new Promise((r) => setTimeout(r, 250)); a = await ask(); }
    if (!a) return null;
    const limits = {};
    for (const k in a.limits) limits[k] = a.limits[k];
    window.__device = await a.requestDevice({ requiredFeatures: [...a.features], requiredLimits: limits });
    return `${a.info.vendor} ${a.info.architecture}, ${a.limits.maxSampledTexturesPerShaderStage} sampled and ${a.limits.maxStorageTexturesPerShaderStage} storage textures`;
  });
  if (!adapter) throw new Error("Chrome gave the page no WebGPU adapter");
  console.log(`adapter: ${adapter}; ${files.length} stages from ${dir}`);
  for (const file of files) {
    const code = readFileSync(join(dir, file), "utf8");
    const messages = await page.evaluate(async (code) => {
      const device = window.__device;
      device.pushErrorScope("validation");
      const module = device.createShaderModule({ code });
      const info = await module.getCompilationInfo();
      const scope = await device.popErrorScope();
      const messages = info.messages.map((m) => ({ type: m.type, line: m.lineNum, text: m.message }));
      if (scope && !messages.some((m) => m.type === "error")) messages.push({ type: "error", line: 0, text: scope.message });
      return messages;
    }, code);
    const key = code.split("\n", 1)[0];
    for (const m of messages) {
      if (m.type === "error") errors++;
      else if (m.type === "warning") warnings++;
      else continue;
      console.log(`${m.type} ${file}:${m.line} ${m.text.split("\n")[0]}\n      ${key}`);
    }
    if (messages.some((m) => m.type === "error")) failed.push(file);
  }
} finally {
  await browser.close().catch(() => {});
  server.close();
  rmSync(profile, { recursive: true, force: true });
}
console.log(`${files.length} stages compiled: ${errors} errors in ${failed.length} stages, ${warnings} warnings`);
process.exit(errors ? 1 : 0);
