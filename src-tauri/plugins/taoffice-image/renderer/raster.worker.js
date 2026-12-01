const errors = { 1: "format", 2: "limits", 3: "coordinates", 4: "encode" };
let engine;

function write(bytes) {
  const pointer = engine.raster_input(bytes.byteLength);
  if (!pointer) throw new Error("limits");
  new Uint8Array(engine.memory.buffer, pointer, bytes.byteLength).set(bytes);
}

globalThis.onmessage = async ({ data: { id, input, wasm, edits, output } }) => {
  try {
    if (input) {
      ({ instance: { exports: engine } } = await WebAssembly.instantiate(wasm, {}));
      write(new Uint8Array(input));
      const status = engine.raster_load();
      if (status) throw new Error(errors[status] ?? "engine");
    }
    write(new TextEncoder().encode(JSON.stringify({ edits, output })));
    const status = engine.raster_render();
    if (status) throw new Error(errors[status] ?? "engine");
    const pixels = new Uint8Array(engine.memory.buffer, engine.raster_bytes(), engine.raster_length()).slice().buffer;
    globalThis.postMessage({ id, pixels, width: engine.raster_width(), height: engine.raster_height() }, [pixels]);
  } catch (failure) {
    const error = Object.values(errors).includes(failure.message) ? failure.message : "engine";
    globalThis.postMessage({ id, error });
  }
};
