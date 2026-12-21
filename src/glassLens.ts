// Map a capsule or rounded-rectangle container onto the backdrop under it.
// The center stays flat and clearly legible while the curved perimeter bends
// samples inward along the local border normal, creating Liquid Glass edge refraction.
export function lensSamples(
  width: number,
  height: number,
  liquid: boolean,
  bevelRadius?: number,
): Uint32Array {
  const samples = new Uint32Array(width * height);
  const maxRadius = Math.min(width, height) / 2;
  const radius =
    bevelRadius !== undefined && bevelRadius > 0
      ? Math.min(bevelRadius, maxRadius)
      : maxRadius;
  const strength = liquid ? 0.62 : 0.21;
  const power = liquid ? 2.6 : 3;
  const innerLeft = radius;
  const innerRight = width - radius;
  const innerTop = radius;
  const innerBottom = height - radius;
  for (let y = 0; y < height; y++) {
    const py = y + 0.5;
    const cy = Math.max(innerTop, Math.min(innerBottom, py));
    const dy = py - cy;
    for (let x = 0; x < width; x++) {
      const px = x + 0.5;
      const cx = Math.max(innerLeft, Math.min(innerRight, px));
      const dx = px - cx;
      let sx = x;
      let sy = y;
      if (dx !== 0 || dy !== 0) {
        const distance = Math.min(1, Math.hypot(dx, dy) / radius);
        const bend = strength * distance ** power;
        sx = Math.max(0, Math.min(width - 1, Math.round(x - dx * bend)));
        sy = Math.max(0, Math.min(height - 1, Math.round(y - dy * bend)));
      }
      samples[y * width + x] = sy * width + sx;
    }
  }
  return samples;
}
