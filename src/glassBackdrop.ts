// Use layout offsets so the sampled page backdrop stays aligned while chrome animates.
const surfaces = document.querySelectorAll<HTMLElement>(
  ".floating-glass, .sidebar-drawer, .popup-panel, .address-suggestions",
);

export function alignBackdrop(): void {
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
