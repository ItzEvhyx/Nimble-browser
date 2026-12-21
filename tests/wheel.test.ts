import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../src-tauri/src/wheel.js", import.meta.url), "utf8");

function harness() {
  class Element {
    scrollHeight = 2000;
    clientHeight = 900;
    overflowY = "visible";
    scrollSnapType = "none";
    overscrollBehaviorY = "auto";
    matches() { return false; }
  }
  const root = new Element();
  const child = new Element();
  const reduced = { matches: false };
  const handlers = new Map<string, Function>();
  const listen = (name: string, callback: Function) => handlers.set(name, callback);
  let now = 0;
  let raf: undefined | ((time: number) => void);
  const deltas: number[] = [];
  const env = {
    window: { addEventListener: listen },
    document: {
      scrollingElement: root, documentElement: { className: "" }, hidden: false, addEventListener: listen,
    },
    Element, getComputedStyle: (el: Element) => el, matchMedia: () => reduced,
    performance: { now: () => now },
    scrollY: 0,
    scrollBy({ top }: { top: number }) { deltas.push(top); env.scrollY += top; },
    requestAnimationFrame(callback: typeof raf) {
      assert.equal(raf, undefined, "at most one frame should be pending");
      raf = callback;
      return 1;
    },
    cancelAnimationFrame() { raf = undefined; },
  };
  runInNewContext(source, env);
  return {
    root, child, reduced, env, deltas,
    dispatch: (type: string) => handlers.get(type)!(),
    wheel(deltaY = 120, extra = {}) {
      let claimed = false;
      handlers.get("wheel")!({
        isTrusted: true, cancelable: true, defaultPrevented: false,
        deltaMode: 0, deltaX: 0, deltaY,
        composedPath: () => [child, root],
        preventDefault() { claimed = this.defaultPrevented = true; },
        ...extra,
      });
      return claimed;
    },
    tick(dt = 16.67, count = 1) {
      for (let i = 0; i < count; i++) {
        const next = raf;
        raf = undefined;
        now += dt;
        next?.(now);
      }
    },
    idle: () => raf === undefined,
  };
}

test("wheel motion is bounded across missed frames and ends without idle work", () => {
  for (const dt of [6.94, 16.67, 33.33]) {
    const h = harness();
    assert.ok(h.wheel());
    h.tick(0);
    assert.ok(h.env.scrollY > 0);
    h.tick(350);
    h.tick(dt, 40);
    assert.equal(h.env.scrollY, 120);
    assert.ok(h.deltas.every(d => d > 0 && d <= 24));
    assert.ok(h.idle());
  }
});

test("sustained slow frames finish claimed notches and leave the rest of the burst native", () => {
  const h = harness();
  assert.ok(h.wheel(80));
  h.tick(125);
  assert.ok(h.wheel(120));
  h.tick(125);
  assert.equal(h.env.scrollY, 200);
  assert.ok(h.idle());
  for (let i = 0; i < 4; i++) {
    h.tick(200);
    assert.equal(h.wheel(-80), false);
    assert.ok(h.idle());
    assert.equal(h.env.scrollY, 200);
  }
  h.tick(600);
  assert.ok(h.wheel(-80));
  h.tick(16, 15);
  assert.equal(h.env.scrollY, 120);
  assert.ok(h.idle());
});

test("rolling notches add together and reversing cancels the remaining distance", () => {
  const h = harness();
  for (let i = 0; i < 4; i++) { h.wheel(); h.tick(16, 4); }
  h.tick(16, 15);
  assert.equal(h.env.scrollY, 480);
  h.wheel();
  h.tick(16, 2);
  const atTurn = h.env.scrollY;
  h.wheel(-120);
  h.tick(16, 15);
  assert.equal(h.env.scrollY, atTurn - 120);
});

test("a clamped scroll stops on the next frame without reading layout after the write", () => {
  const h = harness();
  let y = 0;
  let writes = 0;
  let readsAfterWrite = 0;
  Object.defineProperty(h.env, "scrollY", {
    get() {
      if (writes) readsAfterWrite++;
      return y;
    },
    set(value: number) {
      writes++;
      y = Math.min(2, value);
    },
  });
  assert.ok(h.wheel());
  h.tick(24);
  assert.equal(y, 2);
  assert.equal(readsAfterWrite, 0);
  h.tick(24);
  assert.equal(writes, 1);
  assert.ok(h.idle());
});

test("switching tabs, clicking and page position changes stop outstanding motion", () => {
  for (const reason of ["visibilitychange", "pagehide", "blur", "keydown", "pointerdown", "jump"]) {
    const h = harness();
    h.wheel();
    h.tick(20, 2);
    if (reason === "jump") h.env.scrollY = 600;
    else h.dispatch(reason);
    const y = h.env.scrollY;
    h.tick(16, 20);
    assert.equal(h.env.scrollY, y);
    assert.ok(h.idle());
  }
});

test("pages with their own smooth scrolling keep the wheel", () => {
  const h = harness();
  h.env.document.documentElement.className = "lenis lenis-smooth";
  assert.equal(h.wheel(), false);
  assert.ok(h.idle());
});

test("a script that keeps rewriting the scroll position takes over the wheel", () => {
  const h = harness();
  for (let i = 0; i < 2; i++) {
    assert.ok(h.wheel());
    h.tick(16);
    h.env.scrollY += 7; // e.g. Lenis lerping the same document
    h.tick(16);
    assert.ok(h.idle());
  }
  assert.equal(h.wheel(), false);
});

test("stopping at the end of the page does not count as a conflict", () => {
  const h = harness();
  h.root.scrollHeight = 905;
  let y = 0;
  Object.defineProperty(h.env, "scrollY", { get: () => y, set: (v: number) => { y = Math.min(5, v); } });
  for (let i = 0; i < 3; i++) {
    y = 0;
    assert.ok(h.wheel());
    h.tick(24, 3);
    assert.ok(h.idle());
  }
  assert.ok(h.wheel());
});

test("zoom, page controls, precision input, scroll snapping and reduced motion stay native", () => {
  const h = harness();
  for (const override of [
    { ctrlKey: true }, { shiftKey: true }, { defaultPrevented: true }, { deltaX: 2 },
    { isTrusted: false }, { cancelable: false }, { deltaMode: 1 },
  ]) assert.equal(h.wheel(120, override), false);
  for (const dy of [2, 40, 80.25, 119.9]) assert.equal(h.wheel(dy), false);
  h.child.overflowY = "auto";
  assert.equal(h.wheel(), false);
  h.child.overflowY = "visible";
  h.root.scrollSnapType = "y mandatory";
  assert.equal(h.wheel(), false);
  h.root.scrollSnapType = "none";
  h.reduced.matches = true;
  assert.equal(h.wheel(), false);
  assert.ok(h.idle());
});
