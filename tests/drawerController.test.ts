import assert from "node:assert/strict";
import test from "node:test";

import { DrawerController, type DrawerPhase } from "../src/drawerController.ts";

function createHarness(initialReducedMotion = false) {
  let reducedMotion = initialReducedMotion;
  const phases: Array<{ phase: DrawerPhase; reducedMotion: boolean }> = [];
  let closeCompletions = 0;

  let nextFrameId = 1;
  const frames = new Map<number, () => void>();
  let nextTimerId = 1;
  const timers = new Map<number, () => void>();

  const controller = new DrawerController({
    prefersReducedMotion: () => reducedMotion,
    onPhaseChange: (phase, isReduced) => {
      phases.push({ phase, reducedMotion: isReduced });
    },
    onCloseTransitionComplete: () => {
      closeCompletions += 1;
    },
    scheduleFrame: (cb) => {
      const id = nextFrameId++;
      frames.set(id, cb);
      return id;
    },
    cancelFrame: (id) => {
      frames.delete(id);
    },
    scheduleTimeout: (cb) => {
      const id = nextTimerId++;
      timers.set(id, cb);
      return id;
    },
    cancelTimeout: (id) => {
      timers.delete(id);
    },
  });

  function flushNextFrame(): boolean {
    const entry = frames.entries().next();
    if (entry.done) {
      return false;
    }
    const [id, cb] = entry.value;
    frames.delete(id);
    cb();
    return true;
  }

  function flushAllTimers(): void {
    const callbacks = Array.from(timers.values());
    timers.clear();
    for (const cb of callbacks) {
      cb();
    }
  }

  return {
    controller,
    phases,
    getCloseCompletions: () => closeCompletions,
    setReducedMotion: (value: boolean) => {
      reducedMotion = value;
    },
    pendingFrames: () => frames.size,
    pendingTimers: () => timers.size,
    flushNextFrame,
    flushAllTimers,
  };
}

test("drawer opens across animation frames and closes on transform transitionend", () => {
  const h = createHarness(false);

  h.controller.setOpen(true);
  assert.equal(h.controller.getPhase(), "opening");
  assert.equal(h.pendingFrames(), 1);

  assert.equal(h.flushNextFrame(), true);
  assert.equal(h.controller.getPhase(), "opening");
  assert.equal(h.flushNextFrame(), true);
  assert.equal(h.controller.getPhase(), "open");
  assert.equal(h.getCloseCompletions(), 0);

  h.controller.setOpen(false);
  assert.equal(h.controller.getPhase(), "closing");
  assert.equal(h.pendingTimers(), 1);
  assert.equal(h.getCloseCompletions(), 0);

  // Unrelated property transitions must not finalize the close early.
  h.controller.handleTransitionEnd("opacity");
  assert.equal(h.controller.getPhase(), "closing");
  assert.equal(h.getCloseCompletions(), 0);

  // Transform transitionend completes withdrawal and clears fallback timer.
  h.controller.handleTransitionEnd("transform");
  assert.equal(h.controller.getPhase(), "closed");
  assert.equal(h.getCloseCompletions(), 1);
  assert.equal(h.pendingTimers(), 0);
});

test("drawer close fallback timer completes when transitionend is absent", () => {
  const h = createHarness(false);

  h.controller.setOpen(true);
  h.flushNextFrame();
  h.flushNextFrame();

  h.controller.setOpen(false);
  assert.equal(h.controller.getPhase(), "closing");
  h.flushAllTimers();
  assert.equal(h.controller.getPhase(), "closed");
  assert.equal(h.getCloseCompletions(), 1);
});

test("rapid reopen cancels pending close withdrawal", () => {
  const h = createHarness(false);

  h.controller.setOpen(true);
  h.flushNextFrame();
  h.flushNextFrame();
  assert.equal(h.controller.getPhase(), "open");

  h.controller.setOpen(false);
  assert.equal(h.controller.getPhase(), "closing");
  assert.equal(h.pendingTimers(), 1);

  h.controller.setOpen(true);
  assert.equal(h.pendingTimers(), 0);
  assert.equal(h.controller.getPhase(), "opening");
  h.flushNextFrame();
  h.flushNextFrame();
  assert.equal(h.controller.getPhase(), "open");
  assert.equal(h.getCloseCompletions(), 0);
});

test("reduced-motion path opens and closes immediately without timers or frames", () => {
  const h = createHarness(true);

  h.controller.setOpen(true);
  assert.equal(h.controller.getPhase(), "open");
  assert.equal(h.pendingFrames(), 0);
  assert.equal(h.pendingTimers(), 0);
  assert.deepEqual(h.phases[0], { phase: "open", reducedMotion: true });

  h.controller.setOpen(false);
  assert.equal(h.controller.getPhase(), "closed");
  assert.equal(h.pendingFrames(), 0);
  assert.equal(h.pendingTimers(), 0);
  assert.equal(h.getCloseCompletions(), 1);
  assert.deepEqual(h.phases[1], { phase: "closed", reducedMotion: true });
});

test("duplicate setOpen calls during opening or closing do not cancel in-flight transitions", () => {
  const h = createHarness(false);

  h.controller.setOpen(true);
  assert.equal(h.controller.getPhase(), "opening");
  assert.equal(h.flushNextFrame(), true);
  // Duplicate state update arriving mid-open must not reset back to frame 0.
  h.controller.setOpen(true);
  assert.equal(h.flushNextFrame(), true);
  assert.equal(h.controller.getPhase(), "open");

  h.controller.setOpen(false);
  assert.equal(h.controller.getPhase(), "closing");
  // Duplicate close state update must not reset closing or invoke completion early.
  h.controller.setOpen(false);
  assert.equal(h.getCloseCompletions(), 0);
  h.controller.handleTransitionEnd("transform");
  assert.equal(h.controller.getPhase(), "closed");
  assert.equal(h.getCloseCompletions(), 1);
});
