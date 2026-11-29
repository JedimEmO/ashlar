// The page check: whether this browser's WebGPU can draw the page, asked
// before the module is fetched.
//
// A Trunk initializer (`data-initializer` on the rust link). Trunk's loader
// imports this module before it fetches the wasm, and the top-level `await`
// below runs the check during that import. When the browser cannot draw the
// page, the check writes a message over the canvas and throws, the import
// fails, and the loader never calls `init`, so Bevy never starts and never
// panics for want of an adapter.
//
// `FLOOR` is what a shader stage must be allowed. `full` is
// `ashlar_bevy::browser::BROWSER_LIMITS`'s two raised limits, and `handheld`
// is empty, WebGPU's guaranteed limits. `tests/webgpu_limits.rs` reads the
// line below and fails when it and the Rust constant disagree.
//
// The page says which floors it has with
// `<meta name="ashlar-webgpu" content="full">` (the slice) or
// `content="full handheld"` (the web demo). With both, the handheld floor
// applies when the query asks for `quality=handheld`, or names no quality on a
// touch screen, which is the rule the web demo's `main.rs` picks its tier by.
//
// A page that ships only the block-compressed copy of its maps adds the word
// `bc`: `content="full bc"`. The check then also refuses an adapter without
// `texture-compression-bc`, which would ask for a raw copy that is not there.
// Every desktop GPU has it; a phone's does not.

export const FLOOR = { full: { maxSampledTexturesPerShaderStage: 24, maxStorageTexturesPerShaderStage: 8 }, handheld: {} };

// The optional features each floor needs beside its limits,
// `ashlar_bevy::browser::FLOOR_FEATURES` and `HANDHELD_FEATURES` by their
// WebGPU names; `tests/webgpu_limits.rs` holds this line too. Bevy draws bloom
// into an `rg11b10ufloat` texture, and both tiers bloom by night. Its
// screen-space occlusion, on the full tier only, filters a 32-bit float depth.
// An adapter without either fails that texture and Bevy quits.
export const FEATURES = { full: ["rg11b10ufloat-renderable", "float32-filterable"], handheld: ["rg11b10ufloat-renderable"] };

// The words a shader stage's two limits go by in the refusal.
const WHAT = {
  maxSampledTexturesPerShaderStage: "read",
  maxStorageTexturesPerShaderStage: "write",
};

const NO_SECURE_CONTEXT =
  "WebGPU runs only on a page served over HTTPS or from localhost, and this one came over plain HTTP. " +
  "Open it from an https:// address, or from http://localhost on the machine serving it.";
const NO_WEBGPU =
  "This page draws with WebGPU, and this browser does not offer it. " +
  "Chrome and Edge have it on Windows, macOS, ChromeOS and Android 12 or later; " +
  "Safari 26 on macOS, iOS and iPadOS; Firefox 141 or later on Windows and on Apple-silicon Macs. " +
  "On Linux, Chrome has it on Intel graphics and on NVIDIA under Wayland, " +
  "and elsewhere behind chrome://flags/#enable-unsafe-webgpu.";
const NO_ADAPTER =
  "This browser has WebGPU but would not give the page a graphics adapter. " +
  "Hardware acceleration may be off in its settings, or the GPU may be on its block list; " +
  "chrome://gpu says which.";

const NO_BC =
  "This page ships its textures block-compressed, as desktop GPUs sample them, " +
  "and this browser's WebGPU does not offer texture-compression-bc. " +
  "It is a page for a desktop or a laptop.";

// The floors the page offers, from its `ashlar-webgpu` meta.
function offered() {
  const meta = document.querySelector('meta[name="ashlar-webgpu"]');
  const words = (meta?.getAttribute("content") ?? "full").split(/\s+/).filter(Boolean);
  return new Set(words);
}

// The tier this visit asks for: handheld when the page has one and the
// query or the pointer says so, the full frame otherwise.
function tier(floors) {
  if (!floors.has("handheld")) {
    return "full";
  }
  // A quality the demo does not know is ignored, as the demo ignores it.
  const quality = new URLSearchParams(window.location.search).get("quality");
  if (quality === "full" || quality === "handheld") {
    return quality;
  }
  return window.matchMedia("(pointer: coarse)").matches ? "handheld" : "full";
}

// The limits in `floor` that `adapter` falls short of.
function short(adapter, floor) {
  return Object.entries(floor).filter(([name, wanted]) => adapter.limits[name] < wanted);
}

// The features of the `name` floor that `adapter` does not offer.
function absent(adapter, name) {
  return FEATURES[name].filter((feature) => !adapter.features.has(feature));
}

// An adapter, asked for twice: a fresh headless Chrome answers the first
// request with `null` and the second with the GPU.
async function adapter() {
  const options = { powerPreference: "high-performance" };
  const first = await navigator.gpu.requestAdapter(options);
  if (first) {
    return first;
  }
  await new Promise((resolve) => setTimeout(resolve, 250));
  return navigator.gpu.requestAdapter(options);
}

// The message over the canvas, and the error that stops the loader.
function refuse(reason, html) {
  const write = () => {
    const box = document.createElement("div");
    box.id = "ashlar-webgpu-message";
    box.setAttribute("role", "alert");
    box.innerHTML = `<p>${html}</p>`;
    document.body.appendChild(box);
  };
  if (document.body) {
    write();
  } else {
    document.addEventListener("DOMContentLoaded", write, { once: true });
  }
  throw new Error(`ashlar: ${reason}`);
}

async function check() {
  if (!window.isSecureContext) {
    refuse("not a secure context", NO_SECURE_CONTEXT);
  }
  if (!navigator.gpu) {
    refuse("no navigator.gpu", NO_WEBGPU);
  }
  const found = await adapter();
  if (!found) {
    refuse("no WebGPU adapter", NO_ADAPTER);
  }
  const floors = offered();
  const asked = tier(floors);
  const missing = short(found, FLOOR[asked]);
  const lacking = absent(found, asked);
  if (missing.length > 0 || lacking.length > 0) {
    const floor = FLOOR[asked];
    const has = (name) => found.limits[name];
    const sampled = "maxSampledTexturesPerShaderStage";
    const storage = "maxStorageTexturesPerShaderStage";
    let html = "";
    if (missing.length > 0) {
      html +=
        `This browser's WebGPU lets a shader ${WHAT[sampled]} ${has(sampled)} textures and ${WHAT[storage]} ${has(storage)}, ` +
        `and this page needs ${floor[sampled] ?? has(sampled)} and ${floor[storage] ?? has(storage)}.`;
    }
    if (lacking.length > 0) {
      html +=
        `${html ? " " : ""}This browser's WebGPU does not offer ${lacking.join(" or ")}, ` +
        `and this page cannot draw without ${lacking.length > 1 ? "them" : "it"}.`;
    }
    const fits = (other) => short(found, FLOOR[other]).length === 0 && absent(found, other).length === 0;
    if (asked === "full" && floors.has("handheld") && fits("handheld")) {
      // The same scene and view, at the other tier.
      const handheld = new URL(window.location.href);
      handheld.searchParams.set("quality", "handheld");
      html +=
        ` <a href="${handheld.href}">Open the demo at phone quality</a>, ` +
        "which this browser can draw.";
    }
    const named = [
      ...missing.map(([name, wanted]) => `${name} ${has(name)} < ${wanted}`),
      ...lacking.map((name) => `no ${name}`),
    ].join(", ");
    refuse(`below the floor: ${named}`, html);
  }
  if (floors.has("bc") && !found.features.has("texture-compression-bc")) {
    refuse("no texture-compression-bc", NO_BC);
  }
  const info = found.info ?? {};
  console.info(
    "ashlar: WebGPU adapter",
    info.vendor ?? "",
    info.architecture ?? "",
    `sampled textures ${found.limits.maxSampledTexturesPerShaderStage}`,
    `storage textures ${found.limits.maxStorageTexturesPerShaderStage}`,
    `rg11b10ufloat-renderable ${found.features.has("rg11b10ufloat-renderable")}`,
    `float32-filterable ${found.features.has("float32-filterable")}`,
    `texture-compression-bc ${found.features.has("texture-compression-bc")}`,
    `texture-compression-astc ${found.features.has("texture-compression-astc")}`,
  );
}

await check();

// Trunk's initializer hook. The check above has already run by the time the
// loader calls this, so there is nothing left to do but let it continue.
export default function initializer() {
  return {};
}
