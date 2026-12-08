import { AnimatePresence, motion } from 'motion/react';

import { cn } from '@/lib/cn';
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
 * they are the mark's own gradient, spread across the window as a haze. Each
 * is its own layer, a little larger than the window, so it can drift.
 */
const AMBER = `radial-gradient(circle 70vmin at 38% 34%, ${falloff('var(--brand-amber)')})`;
const EMBER = `radial-gradient(circle 80vmin at 64% 50%, ${falloff('var(--brand-ember)')})`;

/**
 * The backdrop behind every screen: a soft glow in the accent's colours,
 * centred behind the headline and the URL field on Home, which is where the
 * eye already is. It is faint enough that text on it reads as it would on the
 * flat page.
 *
 * Each light is a circle sized by the shorter side of the window, so it keeps
 * its shape everywhere. It belongs to the window, not to the page, so it stays
 * where it is while a screen scrolls or changes.
 *
 * With `moving`, the two lights drift slowly past each other (`ud-drift-*` in
 * globals.css): transform only, so the gradients are painted once and the
 * compositor does the rest. Reduce motion -- the app's or the system's --
 * holds them still. The whole fades in and out with its switch.
 */
export function Background({ active, moving }: { active: boolean; moving: boolean }) {
  return (
    <AnimatePresence initial={false}>
      {active && (
        <motion.div
          key="glow"
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 overflow-hidden"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1, transition: T.spatial }}
          exit={{ opacity: 0, transition: T.spatialOut }}
        >
          {/* Faded as a whole, so its own strength stays the one number that
              says how faint it is. */}
          <div className="absolute inset-0 opacity-[0.11] dark:opacity-[0.16]">
            <div
              className={cn('absolute -inset-[12%]', moving && 'motion-essential [animation:ud-drift-a_26s_ease-in-out_infinite_alternate]')}
              style={{ backgroundImage: AMBER }}
            />
            <div
              className={cn('absolute -inset-[12%]', moving && 'motion-essential [animation:ud-drift-b_34s_ease-in-out_infinite_alternate]')}
              style={{ backgroundImage: EMBER }}
            />
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
