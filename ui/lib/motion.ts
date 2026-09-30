// Motion tokens (ADR 0.9): one place for durations and easing. Result rows never animate.
export const motion = {
  fast: 0.15, // state change: filter applied, status pill
  base: 0.2, // panels, screen transitions
  ease: [0.2, 0, 0, 1] as [number, number, number, number],
};

export const fade = {
  initial: { opacity: 0, y: 4 },
  animate: { opacity: 1, y: 0, transition: { duration: motion.base, ease: motion.ease } },
  exit: { opacity: 0, transition: { duration: motion.fast, ease: motion.ease } },
};
