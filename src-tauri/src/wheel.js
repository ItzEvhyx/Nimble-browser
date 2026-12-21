// Runs in an isolated WebKit world. Only take over the document's default
// vertical scroll, after the target and its ancestors have seen the wheel.
(() => {
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const duration = 185;
  const steps = [];
  let frame = 0;
  let expectedY;
  let missedFrame = false;
  let nativeUntil = 0;
  // Pages such as trythocci.app animate the document scroll themselves
  // (Lenis, Locomotive, GSAP). Animating the same position from here makes
  // both writers fight every frame, so leave the wheel to the page.
  let conflicts = 0;
  const smoothScrollClass = /(?:^|\s)(?:lenis|lenis-smooth|has-scroll-smooth)(?:\s|$)/;

  function pageAnimatesScroll() {
    if (conflicts >= 2) return true;
    const html = document.documentElement;
    return Boolean(html && smoothScrollClass.test(String(html.className)));
  }

  function cancel() {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    steps.length = 0;
    missedFrame = false;
  }

  function animate(now) {
    frame = 0;
    if (document.hidden || reduced.matches) return cancel();
    const y = scrollY;
    if (Math.abs(y - expectedY) > 1) {
      // A clamped edge is our own motion. Any other mismatch means another
      // script wrote scrollTop; input that moves it has already cancelled.
      const root = document.scrollingElement;
      const max = root ? root.scrollHeight - root.clientHeight : 0;
      if (y > 1 && y < max - 1) conflicts++;
      return cancel();
    }
    // A single late frame is common during loading. At sustained <20 fps,
    // capping every frame to 24 ms queues seconds of wheel motion behind
    // the pointer. Finish claimed notches and let WebKit handle this burst.
    const late = now - steps[0].last > 50;
    if (late && missedFrame) {
      const remaining = steps.reduce((sum, step) => sum + step.distance - step.sent, 0);
      nativeUntil = performance.now() + 500;
      cancel();
      if (remaining) scrollBy({ top: remaining, behavior: 'instant' });
      return;
    }
    missedFrame = late;
    let pixels = 0;
    for (const step of steps) {
      // Bound the displacement after a missed frame. A busy page must still
      // finish the notch unless the user or a visibility change cancels it.
      const dt = now - step.last;
      step.elapsed += Math.max(0, Math.min(dt, 24));
      step.last = Math.max(step.last, now);
      const t = Math.min(1, step.elapsed / duration);
      const position = Math.round(step.distance * t * t * (3 - 2 * t));
      pixels += position - step.sent;
      step.sent = position;
    }
    while (steps.length && steps[0].sent === steps[0].distance) steps.shift();
    // A scrollY read after scrollBy can force layout on the same frame.
    // Check for a clamped edge or external movement on the next frame.
    expectedY = y + pixels;
    if (pixels) scrollBy({ top: pixels, behavior: 'instant' });
    if (steps.length) frame = requestAnimationFrame(animate);
    else missedFrame = false;
  }

  function documentOwnsWheel(event, root) {
    for (const node of event.composedPath()) {
      if (node === root) return true;
      if (!(node instanceof Element)) continue;
      if (node.matches('canvas,video,select,textarea,input,[contenteditable],[role=slider],[role=application]')) return false;
      const style = getComputedStyle(node);
      if (style.overscrollBehaviorY !== 'auto' ||
          (/(auto|scroll|overlay)/.test(style.overflowY) && node.scrollHeight > node.clientHeight)) return false;
    }
    return false;
  }

  window.addEventListener('wheel', event => {
    // Match the normalized pixel steps from GTK. Other gestures, nested
    // scrollers, snap points and page-owned interactions belong to WebKit.
    const distance = Math.round(event.deltaY);
    if (!event.isTrusted || !event.cancelable || event.defaultPrevented ||
        event.ctrlKey || event.shiftKey || event.altKey || event.metaKey ||
        event.deltaMode !== 0 || event.deltaX || Math.abs(distance) < 80 ||
        distance % 40 !== 0 || Math.abs(event.deltaY - distance) > 0.001 ||
        reduced.matches || document.hidden || pageAnimatesScroll()) return cancel();
    const now = performance.now();
    if (now < nativeUntil) {
      nativeUntil = now + 500;
      return;
    }
    const root = document.scrollingElement;
    if (!root) return cancel();
    const style = getComputedStyle(root);
    if (style.scrollSnapType !== 'none' || /hidden|clip/.test(style.overflowY) ||
        root.scrollHeight <= root.clientHeight || !documentOwnsWheel(event, root)) return cancel();
    event.preventDefault();
    if (!event.defaultPrevented) return;
    if (steps.length && steps[0].distance * distance < 0) cancel();
    // The first rAF timestamp can predate this handler. Give that first
    // frame a small visible response even when its measured delta is zero.
    steps.push({ distance, last: now, elapsed: 9, sent: 0 });
    if (!frame) {
      expectedY = scrollY;
      frame = requestAnimationFrame(animate);
    }
  }, { passive: false });

  for (const name of ['pointerdown', 'keydown', 'pagehide']) {
    window.addEventListener(name, cancel, true);
  }
  window.addEventListener('blur', cancel);
  document.addEventListener('visibilitychange', cancel);
})();
