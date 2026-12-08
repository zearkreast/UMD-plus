import { AnimatePresence, motion } from 'motion/react';

import { T } from '@/lib/motion';

/**
 * How a light thins out from its centre to its rim: a bell curve a third of
 * the radius wide, lowered by the little it still has at the rim so that it
 * ends at nothing. A straight fade leaves a bright point in the middle and a
 * ring where it stops; a bell has neither, so the glow shows no edge anywhere.
 */
function falloff(colour: string): string {
  const rim = Math.exp(-4.5);
  return Array.from({ length: 13 }, (_, i) => {
    const at = i / 12;
    const strength = (Math.exp(-4.5 * at * at) - rim) / (1 - rim);
    return `color-mix(in srgb, ${colour} ${(strength * 100).toFixed(1)}%, transparent) ${(at * 100).toFixed(1)}%`;
  }).join(', ');
}

/**
 * Two lights, the mark's two ends: amber falling from the upper left, ember
 * from the right, overlapping behind the headline and the field. Together
 * they are the mark's own gradient, spread across the window as a haze.
 */
const GLOW = [
  `radial-gradient(circle 70vmin at 38% 34%, ${falloff('var(--brand-amber)')})`,
  `radial-gradient(circle 80vmin at 64% 50%, ${falloff('var(--brand-ember)')})`,
].join(', ');

/**
 * The backdrop behind every screen: a soft glow in the mark's colours -- the
 * accent's, as the mark itself is -- centred behind the headline and the URL
 * field on Home, which is where the eye already is. It is faint enough that
 * text on it reads as it would on the flat page.
 *
 * It is a circle sized by the shorter side of the window, so it keeps its
 * shape everywhere. On a phone it spills past both edges as a haze rather than
 * fitting between them as a column of light. It belongs to the window, not to
 * the page, so it stays where it is while a screen scrolls or changes.
 *
 * It stands still. A single gradient is painted once and costs nothing after
 * that, which is why the phone and the desktop can share it. It fades in and
 * out with its switch (low resource mode, and on the desktop its own setting),
 * by opacity alone.
 */
export function Background({ active }: { active: boolean }) {
  return (
    <AnimatePresence initial={false}>
      {active && (
        <motion.div
          key="glow"
          aria-hidden="true"
          className="pointer-events-none absolute inset-0"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1, transition: T.spatial }}
          exit={{ opacity: 0, transition: T.spatialOut }}
        >
          {/* Faded as a whole by the layer above, so its own strength stays
              the one number that says how faint it is. */}
          <div
            className="absolute inset-0 opacity-[0.09] dark:opacity-[0.13]"
            style={{ backgroundImage: GLOW }}
          />
        </motion.div>
      )}
    </AnimatePresence>
  );
}
