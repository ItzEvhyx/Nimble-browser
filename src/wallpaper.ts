import { invoke } from "@tauri-apps/api/core";
import { binaryPayloadLength, imageSrcFromBytes } from "./binaryImage";
import { isBackdropClick } from "./dialog";
import type { ShellSnapshot, WallpaperAction, WallpaperState, WallpaperUpload } from "./types";
import {
  CAROUSEL_CLOSE_MS,
  CAROUSEL_DRAG_CLICK_THRESHOLD_PX,
  CAROUSEL_OPEN_FADE_MS,
  CAROUSEL_OPEN_TRAVEL_MS,
  CAROUSEL_TRANSITION_MS,
  CAROUSEL_WHEEL_THRESHOLD,
  CAROUSEL_WHEEL_THROTTLE_MS,
  clampCarouselIndex,
  computeCardVisualState,
  computeCarouselMetrics,
  easeOutCubic,
  reconcileCenteredIndex,
  type CarouselMetrics,
} from "./wallpaperCarousel";

interface WallpaperImage {
  id: string;
  element: HTMLImageElement;
  objectUrl: string | null;
}

interface CarouselCard {
  id: string;
  upload: WallpaperUpload;
  root: HTMLDivElement;
  surface: HTMLButtonElement;
  dim: HTMLSpanElement;
  badge: HTMLSpanElement;
  remove: HTMLButtonElement;
  thumbnail: WallpaperImage | null;
}

const CHECK_BADGE_SVG = `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12" /></svg>`;

function releaseImage(image: WallpaperImage | null): void {
  if (!image) return;
  image.element.remove();
  if (image.objectUrl) URL.revokeObjectURL(image.objectUrl);
}

async function decodeWallpaper(
  id: string,
  thumbnail: boolean,
  isCurrent: () => boolean,
): Promise<WallpaperImage | null> {
  const bytes = await invoke<ArrayBuffer | Uint8Array | number[]>("get_wallpaper_asset", {
    id,
    thumbnail,
  });
  if (!isCurrent()) return null;
  if (!binaryPayloadLength(bytes)) throw new Error("Empty wallpaper image");

  const { src, isObjectUrl } = await imageSrcFromBytes(bytes);
  const element = new Image();
  element.alt = "";
  const image = { id, element, objectUrl: isObjectUrl ? src : null };
  try {
    if (isCurrent()) {
      element.src = src;
      await element.decode();
      if (isCurrent()) return image;
    }
  } catch (error) {
    releaseImage(image);
    throw error;
  }
  releaseImage(image);
  return null;
}

export function createWallpaperControls(
  reducedMotion: MediaQueryList,
  beforeOpen: () => Promise<void>,
  onSnapshot: (snapshot: ShellSnapshot) => void,
  onDialogChange: () => void,
) {
  const stage = document.getElementById("new-tab-stage") as HTMLElement;
  const background = document.getElementById("new-tab-wallpaper") as HTMLElement;
  const trigger = document.getElementById("btn-choose-wallpaper") as HTMLButtonElement;
  const dialog = document.getElementById("wallpaper-dialog") as HTMLDialogElement;
  const closeButton = document.getElementById("btn-close-wallpaper") as HTMLButtonElement;
  const defaultsButton = document.getElementById("btn-wallpaper-defaults") as HTMLButtonElement;
  const uploadButton = document.getElementById("btn-wallpaper-upload") as HTMLButtonElement;
  const carouselShell = document.getElementById("wallpaper-carousel-shell") as HTMLElement;
  const prevButton = document.getElementById("btn-wallpaper-prev") as HTMLButtonElement;
  const nextButton = document.getElementById("btn-wallpaper-next") as HTMLButtonElement;
  const deckViewport = document.getElementById("wallpaper-deck-viewport") as HTMLElement;
  const deckMotion = document.getElementById("wallpaper-deck-motion") as HTMLElement;
  const deckTrack = document.getElementById("wallpaper-recent") as HTMLElement;
  const dotsContainer = document.getElementById("wallpaper-dots") as HTMLElement;
  const emptyState = document.getElementById("wallpaper-empty") as HTMLElement;
  const clearButton = document.getElementById("btn-wallpaper-clear") as HTMLButtonElement;
  const status = document.getElementById("wallpaper-status") as HTMLElement;

  const cards = new Map<string, CarouselCard>();
  let orderedUploads: WallpaperUpload[] = [];
  let centeredIndex = 0;
  let centeredId: string | null = null;
  let visualPosition = 0;
  let animRafId = 0;
  let animStartPos = 0;
  let animTargetPos = 0;
  let animStartTime = 0;
  let preferAppliedOnNextRender = false;
  let closing = false;
  let deckAnimations: Animation[] = [];

  let metrics: CarouselMetrics = computeCarouselMetrics(600, 260);
  let state: WallpaperState | null = null;
  let activeTabId: number | null = null;
  let displayed: WallpaperImage | null = null;
  let exiting: WallpaperImage | null = null;
  let fade: Animation | null = null;
  let requestedAsset: string | null | undefined;
  let requestSequence = 0;
  let opening = false;
  let changing = false;
  let instantSwitchSeq = 0;
  let actionMessage = "";
  let backgroundError = "";

  // Drag / swipe state
  let dragPointerId: number | null = null;
  let dragCaptured = false;
  let dragStartX = 0;
  let dragStartPos = 0;
  let dragMovedPx = 0;
  let suppressClickUntilMs = 0;

  // Wheel gesture throttle state (matching Serpantinum 140 ms scrollThrottle)
  let wheelAccum = 0;
  let lastWheelStepMs = 0;

  function stopFade(): void {
    fade?.cancel();
    fade = null;
    releaseImage(exiting);
    exiting = null;
  }

  function stopDeckMotion(): void {
    for (const anim of deckAnimations) {
      anim.cancel();
    }
    deckAnimations = [];
    deckMotion.style.transform = "";
    deckMotion.style.opacity = "";
  }

  function stopTrackAnimation(): void {
    if (animRafId) {
      window.cancelAnimationFrame(animRafId);
      animRafId = 0;
    }
  }

  function displayWallpaper(image: WallpaperImage | null): void {
    stopFade();
    const previous = displayed;
    displayed = image;
    if (image) {
      background.append(image.element);
      stage.dataset.wallpaperOpen = "true";
    } else {
      delete stage.dataset.wallpaperOpen;
    }
    if (!image || !previous || reducedMotion.matches) {
      releaseImage(previous);
      return;
    }

    exiting = previous;
    const animation = image.element.animate([{ opacity: 0 }, { opacity: 1 }], {
      duration: 150,
      easing: "ease-out",
    });
    fade = animation;
    void animation.finished.then(
      () => {
        if (fade === animation) stopFade();
      },
      () => {},
    );
  }

  function renderStatus(): void {
    const message = actionMessage || backgroundError;
    status.hidden = !message;
    status.textContent = message;
  }

  async function updateBackground(): Promise<void> {
    if (!state) return;
    const { activeAsset: asset, drawGeneration } = state;
    const key = asset ? `${asset.id}:${drawGeneration}` : null;
    if (requestedAsset === key) return;
    requestedAsset = key;
    const sequence = ++requestSequence;
    backgroundError = "";
    renderStatus();
    if (!asset) {
      displayWallpaper(null);
      return;
    }
    if (displayed?.id === asset.id) return;

    const isCurrent = () => sequence === requestSequence;
    try {
      const image = await decodeWallpaper(asset.id, false, isCurrent);
      if (image) {
        if (isCurrent()) displayWallpaper(image);
        else releaseImage(image);
      }
    } catch {
      if (!isCurrent()) return;
      backgroundError = "This wallpaper could not be displayed.";
      renderStatus();
    }
  }

  function refreshMetrics(): void {
    const rect = deckViewport.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) {
      metrics = computeCarouselMetrics(rect.width, rect.height);
    }
  }

  function applyDeckTransforms(): void {
    const appliedId = state?.mode === "custom" ? state.selectedCustomId : null;
    const halfW = metrics.cardWidth / 2;
    const halfH = metrics.cardHeight / 2;

    orderedUploads.forEach((upload, index) => {
      const card = cards.get(upload.id);
      if (!card) return;
      const v = computeCardVisualState(index, visualPosition, metrics);
      card.root.style.width = `${metrics.cardWidth}px`;
      card.root.style.height = `${metrics.cardHeight}px`;
      card.root.style.marginLeft = `${-halfW}px`;
      card.root.style.marginTop = `${-halfH}px`;
      card.root.style.zIndex = String(v.zIndex);
      card.root.style.transform =
        `translate3d(${v.translateX.toFixed(2)}px, ${v.translateY.toFixed(2)}px, 0) ` +
        `rotate(${v.rotationDeg.toFixed(2)}deg) ` +
        `scale(${v.scaleX.toFixed(4)}, ${v.scaleY.toFixed(4)})`;
      card.dim.style.opacity = v.dimOpacity.toFixed(3);

      const isCenteredCard = index === centeredIndex;
      const isAppliedCard = appliedId === upload.id;
      card.root.classList.toggle("is-centered", isCenteredCard);
      card.root.classList.toggle("is-applied", isAppliedCard);

      if (isAppliedCard && isCenteredCard) {
        card.badge.hidden = false;
        card.badge.classList.remove("is-action");
        card.badge.innerHTML = `${CHECK_BADGE_SVG}<span>Current wallpaper</span>`;
      } else if (isCenteredCard && !isAppliedCard) {
        card.badge.hidden = false;
        card.badge.classList.add("is-action");
        card.badge.textContent = "Use wallpaper";
      } else {
        card.badge.hidden = true;
      }

      card.surface.setAttribute("aria-pressed", String(isAppliedCard));
      card.surface.setAttribute(
        "aria-label",
        isCenteredCard
          ? isAppliedCard
            ? `${upload.filename} — Current wallpaper`
            : `Use ${upload.filename} as New Tab wallpaper`
          : `Browse ${upload.filename}`,
      );
    });
  }

  function updateNavAndDots(): void {
    const count = orderedUploads.length;
    const showNav = count > 1;
    carouselShell.classList.toggle("is-single", count === 1);
    prevButton.hidden = !showNav;
    nextButton.hidden = !showNav;
    prevButton.disabled = changing || centeredIndex <= 0;
    nextButton.disabled = changing || centeredIndex >= count - 1;

    dotsContainer.hidden = !showNav;
    if (!showNav) {
      dotsContainer.replaceChildren();
      return;
    }

    if (dotsContainer.children.length !== count) {
      const frag = document.createDocumentFragment();
      for (let i = 0; i < count; i += 1) {
        const dot = document.createElement("button");
        dot.type = "button";
        dot.className = "wallpaper-dot";
        dot.dataset.index = String(i);
        dot.addEventListener("click", () => {
          navigateToIndex(i, true);
        });
        frag.append(dot);
      }
      dotsContainer.replaceChildren(frag);
    }

    for (let i = 0; i < count; i += 1) {
      const dot = dotsContainer.children.item(i) as HTMLButtonElement | null;
      const upload = orderedUploads[i];
      if (!dot || !upload) continue;
      const isCurrentDot = i === centeredIndex;
      dot.setAttribute("aria-current", isCurrentDot ? "true" : "false");
      dot.setAttribute("aria-label", `View wallpaper ${i + 1} of ${count}: ${upload.filename}`);
      dot.disabled = changing;
    }
  }

  function animateTrackTo(targetIndex: number, animate: boolean): void {
    stopTrackAnimation();
    if (!animate || reducedMotion.matches || Math.abs(visualPosition - targetIndex) < 0.001) {
      visualPosition = targetIndex;
      applyDeckTransforms();
      return;
    }

    animStartPos = visualPosition;
    animTargetPos = targetIndex;
    animStartTime = performance.now();

    const step = (now: number) => {
      const elapsed = now - animStartTime;
      const progress = Math.min(1, elapsed / CAROUSEL_TRANSITION_MS);
      const eased = easeOutCubic(progress);
      visualPosition = animStartPos + (animTargetPos - animStartPos) * eased;
      applyDeckTransforms();
      if (progress < 1) {
        animRafId = window.requestAnimationFrame(step);
      } else {
        animRafId = 0;
        visualPosition = animTargetPos;
        applyDeckTransforms();
      }
    };

    animRafId = window.requestAnimationFrame(step);
  }

  function navigateToIndex(nextIndex: number, animate = true): void {
    if (orderedUploads.length === 0) return;
    const clamped = clampCarouselIndex(nextIndex, orderedUploads.length);
    centeredIndex = clamped;
    centeredId = orderedUploads[clamped]?.id ?? null;
    updateNavAndDots();
    animateTrackTo(clamped, animate);
  }

  function addUploadCard(upload: WallpaperUpload): CarouselCard {
    const root = document.createElement("div");
    root.className = "wallpaper-card";
    root.dataset.uploadId = upload.id;

    const surface = document.createElement("button");
    surface.className = "wallpaper-card-surface";
    surface.type = "button";
    surface.title = upload.filename;

    const fallback = document.createElement("span");
    fallback.className = "wallpaper-card-fallback";
    fallback.textContent = upload.filename;

    const dim = document.createElement("span");
    dim.className = "wallpaper-card-dim";
    dim.setAttribute("aria-hidden", "true");

    const badge = document.createElement("span");
    badge.className = "wallpaper-card-badge";
    badge.hidden = true;

    surface.append(fallback, dim, badge);

    surface.addEventListener("click", () => {
      if (performance.now() < suppressClickUntilMs) return;
      const index = orderedUploads.findIndex((item) => item.id === upload.id);
      if (index < 0) return;
      if (index !== centeredIndex) {
        navigateToIndex(index, true);
        return;
      }
      if (state?.mode !== "custom" || state?.selectedCustomId !== upload.id) {
        void changeWallpaper({ kind: "select-custom", id: upload.id }, surface);
      }
    });

    const remove = document.createElement("button");
    remove.className = "wallpaper-card-remove";
    remove.type = "button";
    remove.textContent = "×";
    remove.setAttribute("aria-label", `Remove ${upload.filename} from saved wallpapers`);
    remove.title = `Remove ${upload.filename}`;
    remove.addEventListener("click", (event) => {
      event.stopPropagation();
      if (performance.now() < suppressClickUntilMs) return;
      void changeWallpaper({ kind: "remove-custom", id: upload.id }, remove);
    });

    root.append(surface, remove);

    const card: CarouselCard = {
      id: upload.id,
      upload,
      root,
      surface,
      dim,
      badge,
      remove,
      thumbnail: null,
    };
    cards.set(upload.id, card);

    const isCurrent = () => cards.get(upload.id) === card;
    void decodeWallpaper(upload.id, true, isCurrent).then(
      (image) => {
        if (!image) return;
        if (!isCurrent()) {
          releaseImage(image);
          return;
        }
        card.thumbnail = image;
        surface.prepend(image.element);
      },
      () => {
        // Filename fallback remains usable if thumbnail fails to decode.
      },
    );
    return card;
  }

  function renderPicker(animateTrack = false): void {
    if (!dialog.open || !state) return;
    const isDefaults = state.mode === "defaults";
    defaultsButton.disabled =
      changing || state.defaultsCount === 0 || (isDefaults && state.recentUploads.length === 0);
    defaultsButton.setAttribute("aria-checked", String(isDefaults));
    uploadButton.disabled = changing;
    clearButton.disabled = changing;
    renderStatus();

    const uploads = state.recentUploads.slice(0, 5);
    orderedUploads = uploads;
    const ids = new Set(uploads.map(({ id }) => id));
    for (const [id, card] of cards) {
      if (!ids.has(id)) {
        releaseImage(card.thumbnail);
        card.root.remove();
        cards.delete(id);
      }
    }

    uploads.forEach((upload, index) => {
      const card = cards.get(upload.id) ?? addUploadCard(upload);
      card.upload = upload;
      const existing = deckTrack.children.item(index);
      if (existing !== card.root) {
        deckTrack.insertBefore(card.root, existing);
      }
      card.surface.disabled = changing;
      card.remove.disabled = changing;
    });

    const hasUploads = uploads.length > 0;
    carouselShell.hidden = !hasUploads;
    emptyState.hidden = hasUploads;
    clearButton.hidden = !hasUploads;

    if (!hasUploads) {
      centeredIndex = 0;
      centeredId = null;
      visualPosition = 0;
      stopTrackAnimation();
      updateNavAndDots();
      return;
    }

    const appliedCustomId = state.mode === "custom" ? state.selectedCustomId : null;
    const nextIndex = reconcileCenteredIndex(
      uploads.map((u) => u.id),
      centeredId,
      centeredIndex,
      appliedCustomId,
      preferAppliedOnNextRender,
    );
    preferAppliedOnNextRender = false;
    centeredIndex = nextIndex;
    centeredId = uploads[nextIndex]?.id ?? null;

    refreshMetrics();
    updateNavAndDots();
    if (dragPointerId === null) {
      animateTrackTo(centeredIndex, animateTrack);
    } else {
      applyDeckTransforms();
    }
  }

  async function changeWallpaper(action: WallpaperAction, control: HTMLButtonElement): Promise<void> {
    if (!dialog.open || changing || closing) return;
    changing = true;
    actionMessage = action.kind === "upload-custom" ? "Opening image picker…" : "";
    renderPicker(false);
    try {
      const snapshot = await invoke<ShellSnapshot>("wallpaper_action", { action });
      if (action.kind === "upload-custom") {
        preferAppliedOnNextRender = true;
      }
      onSnapshot(snapshot);
      actionMessage = "";
    } catch (error) {
      actionMessage = String(error);
    } finally {
      changing = false;
      renderPicker(true);
      if (dialog.open) {
        const target =
          control.isConnected && !control.hidden && !control.disabled
            ? control
            : orderedUploads.length > 0
              ? (cards.get(orderedUploads[centeredIndex]?.id ?? "")?.surface ?? uploadButton)
              : uploadButton;
        target.focus({ preventScroll: true });
      }
    }
  }

  function playOpenAnimation(): void {
    stopDeckMotion();
    if (reducedMotion.matches || carouselShell.hidden) return;

    const travel = deckMotion.animate(
      [{ transform: "translate3d(0, 100%, 0)" }, { transform: "translate3d(0, 0, 0)" }],
      {
        duration: CAROUSEL_OPEN_TRAVEL_MS,
        easing: "cubic-bezier(0.3333, 1, 0.6667, 1)",
        fill: "both",
      },
    );
    const fadeIn = deckMotion.animate([{ opacity: 0 }, { opacity: 1 }], {
      duration: CAROUSEL_OPEN_FADE_MS,
      easing: "cubic-bezier(0.3333, 1, 0.6667, 1)",
      fill: "both",
    });
    deckAnimations = [travel, fadeIn];
    void Promise.allSettled([travel.finished, fadeIn.finished]).then(() => {
      if (deckAnimations[0] === travel) {
        stopDeckMotion();
      }
    });
  }

  function releasePickerThumbnails(): void {
    for (const card of cards.values()) {
      releaseImage(card.thumbnail);
      card.thumbnail = null;
      card.root.remove();
    }
    cards.clear();
  }

  function finalizeClose(restoreFocus: boolean): void {
    closing = false;
    stopDeckMotion();
    stopTrackAnimation();
    dragPointerId = null;
    deckTrack.classList.remove("is-dragging");
    if (dialog.open) {
      dialog.close();
    }
    releasePickerThumbnails();
    trigger.setAttribute("aria-expanded", "false");
    if (restoreFocus) {
      trigger.focus({ preventScroll: true });
    }
    onDialogChange();
  }

  function closePicker(restoreFocus: boolean, immediate = false): void {
    if (!dialog.open) return;
    if (immediate || reducedMotion.matches || carouselShell.hidden) {
      finalizeClose(restoreFocus);
      return;
    }
    if (closing) return;
    closing = true;
    stopDeckMotion();
    stopTrackAnimation();

    const exitTravel = deckMotion.animate(
      [{ transform: "translate3d(0, 0, 0)" }, { transform: "translate3d(0, 100%, 0)" }],
      {
        duration: CAROUSEL_CLOSE_MS,
        easing: "cubic-bezier(0.55, 0.055, 0.675, 0.19)",
        fill: "forwards",
      },
    );
    const exitFade = deckMotion.animate([{ opacity: 1 }, { opacity: 0 }], {
      duration: CAROUSEL_CLOSE_MS,
      easing: "cubic-bezier(0.55, 0.085, 0.68, 0.53)",
      fill: "forwards",
    });
    deckAnimations = [exitTravel, exitFade];
    void Promise.allSettled([exitTravel.finished, exitFade.finished]).then(() => {
      if (closing) {
        finalizeClose(restoreFocus);
      }
    });
  }

  // Horizontal pointer drag / swipe on deck
  deckTrack.addEventListener("pointerdown", (event) => {
    if (event.button !== 0 || orderedUploads.length <= 1 || changing || closing) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest(".wallpaper-card-remove")) return;
    dragPointerId = event.pointerId;
    dragCaptured = false;
    dragStartX = event.clientX;
    dragStartPos = visualPosition;
    dragMovedPx = 0;
    stopTrackAnimation();
  });

  deckTrack.addEventListener("pointermove", (event) => {
    if (dragPointerId !== event.pointerId) return;
    const dx = event.clientX - dragStartX;
    dragMovedPx = Math.max(dragMovedPx, Math.abs(dx));
    if (dragMovedPx > CAROUSEL_DRAG_CLICK_THRESHOLD_PX) {
      if (!dragCaptured) {
        dragCaptured = true;
        deckTrack.classList.add("is-dragging");
        try {
          deckTrack.setPointerCapture(event.pointerId);
        } catch {
          // Non-fatal if pointer capture is unavailable.
        }
      }
      const rawPos = dragStartPos - dx / metrics.cardStep;
      const minBound = -0.35;
      const maxBound = orderedUploads.length - 1 + 0.35;
      visualPosition = Math.max(minBound, Math.min(maxBound, rawPos));
      const nearest = clampCarouselIndex(visualPosition, orderedUploads.length);
      if (nearest !== centeredIndex) {
        centeredIndex = nearest;
        centeredId = orderedUploads[nearest]?.id ?? null;
        updateNavAndDots();
      }
      applyDeckTransforms();
    }
  });

  function finishDrag(pointerId: number): void {
    if (dragPointerId !== pointerId) return;
    const wasDrag = dragMovedPx > CAROUSEL_DRAG_CLICK_THRESHOLD_PX;
    const hadCapture = dragCaptured;
    dragPointerId = null;
    dragCaptured = false;
    deckTrack.classList.remove("is-dragging");
    if (hadCapture) {
      try {
        if (deckTrack.hasPointerCapture(pointerId)) {
          deckTrack.releasePointerCapture(pointerId);
        }
      } catch {
        // Non-fatal if pointer capture already ended.
      }
    }
    if (wasDrag) {
      suppressClickUntilMs = performance.now() + 260;
      const snapIndex = clampCarouselIndex(visualPosition, orderedUploads.length);
      navigateToIndex(snapIndex, true);
    }
  }

  deckTrack.addEventListener("pointerup", (event) => finishDrag(event.pointerId));
  deckTrack.addEventListener("pointercancel", (event) => finishDrag(event.pointerId));
  deckTrack.addEventListener("lostpointercapture", (event) => finishDrag(event.pointerId));

  // Wheel / trackpad gesture stepping (140 ms throttle like Serpantinum)
  deckViewport.addEventListener(
    "wheel",
    (event) => {
      if (orderedUploads.length <= 1 || changing || closing) return;
      event.preventDefault();
      const now = performance.now();
      if (now - lastWheelStepMs < CAROUSEL_WHEEL_THROTTLE_MS) {
        return;
      }
      const delta = Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY;
      if (Math.abs(delta) < 1) return;
      wheelAccum += delta;
      if (Math.abs(wheelAccum) >= CAROUSEL_WHEEL_THRESHOLD) {
        const dir = wheelAccum > 0 ? 1 : -1;
        wheelAccum = 0;
        lastWheelStepMs = now;
        navigateToIndex(centeredIndex + dir, true);
      }
    },
    { passive: false },
  );

  async function applyCustomWallpaperInstant(uploadId: string): Promise<void> {
    if (!dialog.open || closing) return;
    const seq = ++instantSwitchSeq;
    // Optimistically update local badge & toggle state so rapid arrow presses feel instant.
    if (state) {
      state = {
        ...state,
        mode: "custom",
        selectedCustomId: uploadId,
      };
      defaultsButton.setAttribute("aria-checked", "false");
      defaultsButton.disabled = changing || state.defaultsCount === 0;
      applyDeckTransforms();
    }
    try {
      const snapshot = await invoke<ShellSnapshot>("wallpaper_action", {
        action: { kind: "select-custom", id: uploadId },
      });
      if (seq !== instantSwitchSeq) return;
      onSnapshot(snapshot);
      actionMessage = "";
    } catch (error) {
      if (seq !== instantSwitchSeq) return;
      actionMessage = String(error);
      renderStatus();
    }
  }

  dialog.addEventListener("keydown", (event) => {
    if (event.altKey || event.ctrlKey || event.metaKey || closing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closePicker(true);
      return;
    }
    if (orderedUploads.length <= 1) return;
    const active = document.activeElement as HTMLElement | null;
    if (active && (active.tagName === "INPUT" || active.tagName === "TEXTAREA")) return;

    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      const dir = event.key === "ArrowLeft" ? -1 : 1;
      const nextIndex = clampCarouselIndex(centeredIndex + dir, orderedUploads.length);
      if (nextIndex === centeredIndex) return;
      // Instant deck snap + immediate wallpaper switch
      navigateToIndex(nextIndex, false);
      const nextUpload = orderedUploads[nextIndex];
      if (nextUpload) {
        if (active?.classList.contains("wallpaper-card-surface")) {
          cards.get(nextUpload.id)?.surface.focus({ preventScroll: true });
        }
        if (state?.mode !== "custom" || state?.selectedCustomId !== nextUpload.id) {
          void applyCustomWallpaperInstant(nextUpload.id);
        }
      }
    } else if ((event.key === "Enter" || event.key === " ") && active === deckTrack && !changing) {
      event.preventDefault();
      const currentUpload = orderedUploads[centeredIndex];
      if (
        currentUpload &&
        (state?.mode !== "custom" || state?.selectedCustomId !== currentUpload.id)
      ) {
        const cardSurface = cards.get(currentUpload.id)?.surface ?? uploadButton;
        void changeWallpaper({ kind: "select-custom", id: currentUpload.id }, cardSurface);
      }
    }
  });

  const resizeObserver = new ResizeObserver(() => {
    if (!dialog.open || orderedUploads.length === 0) return;
    refreshMetrics();
    applyDeckTransforms();
  });
  resizeObserver.observe(deckViewport);

  prevButton.addEventListener("click", () => navigateToIndex(centeredIndex - 1, true));
  nextButton.addEventListener("click", () => navigateToIndex(centeredIndex + 1, true));

  trigger.addEventListener("click", async () => {
    if (!state || dialog.open || opening) return;
    const openingTabId = activeTabId;
    opening = true;
    try {
      let openingError = "";
      try {
        await beforeOpen();
      } catch (error) {
        openingError = String(error);
      }
      if (activeTabId !== openingTabId) return;
      if (!changing) actionMessage = openingError;
      preferAppliedOnNextRender = true;
      centeredId = null;
      dialog.showModal();
      onDialogChange();
      trigger.setAttribute("aria-expanded", "true");
      renderPicker(false);
      playOpenAnimation();
    } finally {
      opening = false;
    }
  });

  closeButton.addEventListener("click", () => closePicker(true));
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    closePicker(true);
  });
  dialog.addEventListener("click", (event) => {
    if (isBackdropClick(dialog, event)) closePicker(true);
  });
  defaultsButton.addEventListener("click", () => {
    if (!state) return;
    if (state.mode !== "defaults") {
      void changeWallpaper({ kind: "use-defaults" }, defaultsButton);
    } else {
      const targetUpload = orderedUploads[centeredIndex] ?? orderedUploads[0];
      if (targetUpload) {
        void changeWallpaper({ kind: "select-custom", id: targetUpload.id }, defaultsButton);
      }
    }
  });
  uploadButton.addEventListener("click", () =>
    void changeWallpaper({ kind: "upload-custom" }, uploadButton),
  );
  clearButton.addEventListener("click", () =>
    void changeWallpaper({ kind: "clear-custom-cache" }, clearButton),
  );
  reducedMotion.addEventListener("change", () => {
    stopFade();
    stopDeckMotion();
    if (dialog.open && orderedUploads.length > 0) {
      animateTrackTo(centeredIndex, false);
    }
  });

  return {
    isOpen: () => dialog.open,
    render(next: WallpaperState | null, tabId: number | null, allowPicker = true): void {
      if (tabId !== activeTabId) closePicker(false, true);
      activeTabId = tabId;
      const wasOnNewTab = state !== null;
      state = next;
      trigger.hidden = !state || !allowPicker;
      if (state) {
        if (allowPicker && dialog.open) renderPicker(true);
        void updateBackground();
      } else {
        if (wasOnNewTab) {
          closePicker(false, true);
        }
        // Release decoded full-resolution wallpaper bitmaps while browsing web pages;
        // returning to New Tab re-decodes cleanly via `updateBackground()`.
        requestSequence += 1;
        requestedAsset = undefined;
        displayWallpaper(null);
      }
    },
  };
}
