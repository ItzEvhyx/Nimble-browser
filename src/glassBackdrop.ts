// Use layout offsets so the sampled page backdrop stays aligned while chrome animates.
const surfaces = document.querySelectorAll<HTMLElement>(
  ".floating-glass, .sidebar-drawer, .popup-panel, .address-suggestions",
);
const lastOffsets = new WeakMap<HTMLElement, string>();

export function alignBackdrop(): void {
  // Skip layout reads completely when sampled backdrop isn't active (Windows, macOS,
  // internal pages, and docked layouts where chrome bars are solid).
  if (!document.documentElement.hasAttribute("data-glass-backdrop")) {
    return;
  }
  // Batch all layout reads before any style writes to prevent forced synchronous reflow thrashing.
  const updates: Array<{ surface: HTMLElement; x: number; y: number; key: string }> = [];
  for (const surface of surfaces) {
    if (surface.hidden) continue;
    let x = surface.clientLeft;
    let y = surface.clientTop;
    for (let element: HTMLElement = surface; element.offsetParent instanceof HTMLElement;) {
      const parent = element.offsetParent;
      x += element.offsetLeft + parent.clientLeft;
      y += element.offsetTop + parent.clientTop;
      element = parent;
    }
    const key = `${x},${y}`;
    if (lastOffsets.get(surface) !== key) {
      updates.push({ surface, x, y, key });
    }
  }
  for (const { surface, x, y, key } of updates) {
    lastOffsets.set(surface, key);
    surface.style.setProperty("--glass-x", `${x}px`);
    surface.style.setProperty("--glass-y", `${y}px`);
  }
}

const observer = new ResizeObserver(alignBackdrop);
observer.observe(document.body);
for (const surface of surfaces) {
  observer.observe(surface);
}
alignBackdrop();
