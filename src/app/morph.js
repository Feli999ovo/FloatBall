// One progress value owns both the reveal and the measured native contour. Reversing
// starts at the last painted value; a superseded callback cannot finish a newer run.
import { calm } from "./jelly.js";
import { body, mutable } from "./state.js";

export let progress = 0;
let current = null;

export function resetMorph() {
  current?.cancel();
  progress = 0;
  mutable.morphing = false;
  body.style.removeProperty("--reveal");
}

export function morph(open, paint) {
  current?.cancel();
  const from = progress,
    to = open ? 1 : 0,
    duration = calm() ? 0 : (open ? 180 : 140) * Math.abs(to - from),
    start = performance.now();
  mutable.morphing = true;
  return new Promise((resolve) => {
    let raf, timeout;
    const run = { cancel: () => finish(false) };
    current = run;
    const finish = (done) => {
      if (current !== run) return;
      current = null;
      cancelAnimationFrame(raf);
      clearTimeout(timeout);
      window.removeEventListener("blur", settle);
      mutable.morphing = false;
      resolve(done);
    };
    const tick = (u) => {
      if (current !== run) return;
      progress = from + (to - from) * (1 - (1 - u) ** 3);
      body.style.setProperty("--reveal", String(progress));
      paint();
      if (u === 1) finish(true);
      else raf = requestAnimationFrame(() => tick(Math.min(1, (performance.now() - start) / duration)));
    };
    const settle = () => tick(1);
    window.addEventListener("blur", settle);
    timeout = setTimeout(settle, duration + 120);
    tick(duration ? 0 : 1);
  });
}
