import type { InspectorAction, InspectorSnapshot, LogicalRect, ResponsiveViewport } from "./types";

export const VIEWPORT_PRESETS = [
  { id: "mobile", label: "Mobile", width: 390, height: 844 },
  { id: "tablet", label: "Tablet", width: 768, height: 1024 },
  { id: "desktop", label: "Desktop", width: 1440, height: 900 },
] as const;

export function viewportPreset({ width, height }: ResponsiveViewport): string {
  return VIEWPORT_PRESETS.find((preset) =>
    (preset.width === width && preset.height === height) ||
    (preset.width === height && preset.height === width)
  )?.id ?? "custom";
}

type Options = {
  run: (action: InspectorAction) => Promise<void>;
  focusPage: () => void;
};

function setBounds(element: HTMLElement, rect: LogicalRect | null): void {
  element.hidden = rect === null;
  if (!rect) return;
  element.style.left = `${rect.x}px`;
  element.style.top = `${rect.y}px`;
  element.style.width = `${rect.width}px`;
  element.style.height = `${rect.height}px`;
}

export function createInspectorControls({ run, focusPage }: Options) {
  const header = document.querySelector<HTMLElement>("#inspector-header-controls")!;
  const toggleResponsive = document.querySelector<HTMLButtonElement>("#btn-responsive-view")!;
  const closeInspector = document.querySelector<HTMLButtonElement>("#btn-close-inspector")!;
  const controls = document.querySelector<HTMLElement>("#responsive-controls")!;
  const divider = document.querySelector<HTMLElement>("#inspector-divider")!;
  const presetChoice = document.querySelector<HTMLSelectElement>("#responsive-preset")!;
  const sizeForm = document.querySelector<HTMLFormElement>("#responsive-size")!;
  const widthInput = document.querySelector<HTMLInputElement>("#responsive-width")!;
  const heightInput = document.querySelector<HTMLInputElement>("#responsive-height")!;
  const applyButton = document.querySelector<HTMLButtonElement>("#btn-responsive-apply")!;
  const rotateButton = document.querySelector<HTMLButtonElement>("#btn-rotate-viewport")!;
  const status = document.querySelector<HTMLElement>("#inspector-status")!;
  const scrollHint = document.querySelector<HTMLElement>("#responsive-scroll-hint")!;

  for (const preset of VIEWPORT_PRESETS) {
    const option = new Option(preset.label, preset.id);
    option.title = `${preset.width} × ${preset.height} CSS px`;
    presetChoice.add(option);
  }

  let inspector: InspectorSnapshot | null = null;
  let windowWidth = 0;
  let statusTimer = 0;
  let drag: { pointerId: number; startX: number; width: number } | null = null;
  let requestedWidth: number | null = null;
  let applyingWidth = false;

  function resizeDraft(): ResponsiveViewport {
    return { width: widthInput.valueAsNumber, height: heightInput.valueAsNumber };
  }

  function showApplyIfChanged(): void {
    const draft = resizeDraft();
    applyButton.hidden = !inspector?.responsive ||
      (draft.width === inspector.responsive.width && draft.height === inspector.responsive.height);
  }

  function report(error: unknown): void {
    status.textContent = error instanceof Error ? error.message : String(error);
    status.hidden = false;
    window.clearTimeout(statusTimer);
    statusTimer = window.setTimeout(() => { status.hidden = true; }, 4000);
  }

  function act(action: InspectorAction): void {
    status.hidden = true;
    void run(action).catch(report);
  }

  async function applyDockWidth(): Promise<void> {
    if (applyingWidth) return;
    applyingWidth = true;
    try {
      while (requestedWidth !== null && inspector?.docked) {
        const width = requestedWidth;
        requestedWidth = null;
        await run({ kind: "resize-dock", width });
      }
    } catch (error) {
      requestedWidth = null;
      report(error);
    } finally {
      applyingWidth = false;
    }
  }

  function resizeDock(width: number): void {
    requestedWidth = Math.max(1, Math.round(width));
    void applyDockWidth();
  }

  toggleResponsive.addEventListener("click", () => act({ kind: "toggle-responsive" }));
  closeInspector.addEventListener("click", () => act({ kind: "close" }));
  rotateButton.addEventListener("click", () => act({ kind: "rotate" }));
  widthInput.addEventListener("input", showApplyIfChanged);
  heightInput.addEventListener("input", showApplyIfChanged);
  presetChoice.addEventListener("change", () => {
    const choice = VIEWPORT_PRESETS.find(({ id }) => id === presetChoice.value);
    if (!choice) return;
    status.hidden = true;
    void run({ kind: "set-viewport", width: choice.width, height: choice.height }).catch((error) => {
      if (inspector?.responsive) presetChoice.value = viewportPreset(inspector.responsive);
      report(error);
    });
  });
  sizeForm.addEventListener("submit", (event) => {
    event.preventDefault();
    const { width, height } = resizeDraft();
    if (!inspector?.responsive || !Number.isSafeInteger(width) || !Number.isSafeInteger(height) ||
      (width === inspector.responsive.width && height === inspector.responsive.height)) return;
    act({ kind: "set-viewport", width, height });
  });

  divider.addEventListener("pointerdown", (event) => {
    if (event.button !== 0 || !inspector?.dockRect) return;
    drag = { pointerId: event.pointerId, startX: event.clientX, width: inspector.dockRect.width };
    divider.setPointerCapture(event.pointerId);
  });
  function moveDivider(event: PointerEvent): void {
    if (drag?.pointerId !== event.pointerId) return;
    resizeDock(drag.width + drag.startX - event.clientX);
  }
  divider.addEventListener("pointermove", moveDivider);
  divider.addEventListener("pointerup", moveDivider);
  divider.addEventListener("lostpointercapture", () => { drag = null; });
  divider.addEventListener("keydown", (event) => {
    if (!inspector?.dockRect || !["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const step = event.shiftKey ? 40 : 12;
    const delta = event.key === "ArrowLeft" ? step : -step;
    const width = event.key === "Home" ? 1 : event.key === "End" ? windowWidth : inspector.dockRect.width + delta;
    resizeDock(width);
  });

  return {
    toggleInspector: () => act({ kind: "toggle" }),
    render(next: InspectorSnapshot | null, viewportWidth: number): void {
      const previous = inspector;
      const focused = document.activeElement;
      const priorFocusInHeader = header.contains(focused);
      const priorFocusInControls = controls.contains(focused);
      const priorFocusInDivider = focused === divider;
      const sameTarget = next?.tabId === previous?.tabId;
      inspector = next;
      windowWidth = viewportWidth;
      header.hidden = next === null;
      toggleResponsive.setAttribute("aria-pressed", String(Boolean(next?.responsive)));
      if (!next?.docked) {
        requestedWidth = null;
        drag = null;
      }

      const dividerRect = next?.docked ? next.dividerRect : null;
      const controlsRect = next?.responsive ? next.controlsRect : null;
      setBounds(divider, dividerRect);
      setBounds(controls, controlsRect);
      scrollHint.hidden = !next?.scrollable;

      if (next?.docked && next.dockRect && dividerRect) {
        const width = Math.round(next.dockRect.width);
        divider.setAttribute("aria-valuenow", String(Math.round(100 * width / viewportWidth)));
        divider.setAttribute("aria-valuetext", `Inspector width ${width} pixels`);
      }
      if (next?.responsive && (!sameTarget || next.responsive.width !== previous?.responsive?.width ||
        next.responsive.height !== previous?.responsive?.height)) {
        widthInput.value = String(next.responsive.width);
        heightInput.value = String(next.responsive.height);
        presetChoice.value = viewportPreset(next.responsive);
        showApplyIfChanged();
      }

      if (!next && (priorFocusInHeader || priorFocusInControls || priorFocusInDivider)) {
        focusPage();
      } else if (next && ((!controlsRect && priorFocusInControls) || (!dividerRect && priorFocusInDivider))) {
        toggleResponsive.focus({ preventScroll: true });
      }

    },
  };
}
