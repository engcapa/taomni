// Charge wire bytes against one monotonic timeline per transfer. In particular,
// Cygwin can deliver many small reads within a single Windows timer tick.
function createPacer(bytesPerSecond, now = () => performance.now()) {
  const start = now();
  let bytes = 0;
  return (size) => {
    bytes += size;
    const remaining = bytes * 1000 / bytesPerSecond - (now() - start);
    return remaining >= 1 ? Math.ceil(remaining) : 0;
  };
}

module.exports = { createPacer };
