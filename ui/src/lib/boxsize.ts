/**
 * The next height of a box that grows with what is typed.
 *
 * `floor` is the resting height, from its rows, before a keystroke. The box
 * never goes under that. While the text only grew, it never gets shorter
 * either: measuring the field as it collapses in a flex row reports a height
 * the text did not ask for, and pinning that is what made the sidebar's box
 * shrink on every key.
 */
export function growingBoxHeight(
  scrollHeight: number,
  floor: number,
  max: number,
  previous: number,
  grew: boolean,
): number {
  const measured = Math.max(floor, Math.min(Math.max(0, scrollHeight), max))
  if (grew && previous > 0) return Math.max(measured, Math.min(previous, max))
  return measured
}
