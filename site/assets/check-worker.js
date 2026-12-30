// Run the in-memory Rust analyzer in isolation. No filesystem, environment,
// terminal, or subprocesses are available to the Markdown being checked.
function analyzer(module) {
  const badDescriptor = () => 8; // WASI EBADF
  const wasi = {
    clock_time_get(id, precision, ptr) {
      const nanos = BigInt(Math.floor(performance.now() * 1e6));
      new DataView(api.memory.buffer).setBigUint64(ptr, nanos, true);
      return 0;
    },
    random_get(ptr, len) {
      crypto.getRandomValues(new Uint8Array(api.memory.buffer, ptr, len));
      return 0;
    },
    environ_sizes_get(count, size) {
      const data = new DataView(api.memory.buffer);
      data.setUint32(count, 0, true);
      data.setUint32(size, 0, true);
      return 0;
    },
    environ_get: () => 0,
    proc_exit: () => { throw Error("Analyzer stopped"); },
  };
  for (const { name } of WebAssembly.Module.imports(module)) {
    if (/^(fd_|path_)/.test(name)) wasi[name] = badDescriptor;
  }
  const api = new WebAssembly.Instance(module, { wasi_snapshot_preview1: wasi }).exports;
  api._initialize?.();
  return (source, ja) => {
    const bytes = new TextEncoder().encode(source);
    const ptr = api.prepare(bytes.length);
    new Uint8Array(api.memory.buffer, ptr, bytes.length).set(bytes);
    const length = api.check(ja);
    const result = new Uint8Array(api.memory.buffer, api.result(), length);
    return JSON.parse(new TextDecoder().decode(result));
  };
}

let check;
self.onmessage = async ({ data }) => {
  try {
    if (!check) {
      const response = await fetch("playground.wasm");
      if (!response.ok) throw Error("Cannot load analyzer");
      check = analyzer(await WebAssembly.compile(await response.arrayBuffer()));
    }
    self.postMessage(check(data.source, data.ja));
  } catch {
    self.postMessage(null);
  }
};
