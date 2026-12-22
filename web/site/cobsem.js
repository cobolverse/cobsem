// cobsem in the browser (and in node, for tools/web/check-site.mjs): the same
// Rust crate as the command line, built by web/wasm. JSON in, JSON out.
export async function loadCobsem(source) {
  const bytes = ArrayBuffer.isView(source) ? source : await (await fetch(source)).arrayBuffer();
  const { instance } = await WebAssembly.instantiate(bytes, {});
  const e = instance.exports;
  const enc = new TextEncoder(), dec = new TextDecoder();
  return function run(request) {
    const req = enc.encode(JSON.stringify(request));
    const p = e.cs_alloc(req.length);
    new Uint8Array(e.memory.buffer, p, req.length).set(req);
    e.cs_run(p, req.length);
    return JSON.parse(dec.decode(new Uint8Array(e.memory.buffer, e.cs_out_ptr(), e.cs_out_len())));
  };
}
