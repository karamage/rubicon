// Exercise the actual worker, WASI imports and bilingual examples before Pages deploys.
// Only the browser messaging and the fetch of the local Wasm file are simulated.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

const read = path => readFileSync(new URL("../site/" + path, import.meta.url));
const wasm = read("assets/playground.wasm");
let result;
const self = { postMessage(data) { result = data; } };
runInNewContext(read("assets/check-worker.js").toString(), {
  self, performance, crypto, TextEncoder, TextDecoder,
  fetch: async path => {
    assert.equal(path, "playground.wasm");
    return new Response(wasm);
  },
});

for (const ja of [false, true]) {
  const page = ja ? "ja/index.html" : "index.html";
  const html = read(page).toString();
  const samples = [...html.matchAll(/<(textarea|template)\b[^>]*>([^<]+)<\/\1>/g)];
  const expected = ["RB0502", "RB0603", "RB0501"];
  assert.equal(samples.length, expected.length, page);
  for (const [i, match] of samples.entries()) {
    result = undefined;
    await self.onmessage({ data: { source: match[2], ja } });
    assert.ok(result, `${page} sample ${i + 1} failed to run`);
    const [diagnostics] = result;
    assert.equal(diagnostics.length, 1, page);
    assert.equal(diagnostics[0].code, expected[i], page);
    assert.equal(diagnostics[0].severity, "error", page);
  }
}
console.log("All six playground examples produced the expected diagnostics.");
