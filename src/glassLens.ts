// Map a capsule onto the backdrop under it. The center is flat and the curved
// perimeter draws samples toward the center along the local surface normal.
export function lensSamples(width: number, height: number, liquid: boolean): Uint32Array {
  const samples = new Uint32Array(width * height);
  const radius = Math.min(width, height) / 2;
  const strength = liquid ? 0.48 : 0.21;
  for (let y = 0; y < height; y++) {
    const dy = y + 0.5 - height / 2;
    for (let x = 0; x < width; x++) {
      const dx = x + 0.5 - Math.max(radius, Math.min(width - radius, x + 0.5));
      const distance = Math.min(1, Math.sqrt(dx * dx + dy * dy) / radius);
      const bend = strength * distance ** 3;
      const sx = Math.round(x - dx * bend);
      const sy = Math.round(y - dy * bend);
      samples[y * width + x] = sy * width + sx;
    }
  }
  return samples;
}
