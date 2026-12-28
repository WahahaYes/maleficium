/** A caught value's text: `String(e)` cut to `max` characters. */
export function errorText(e: unknown, max = 200): string {
  return String(e).slice(0, max);
}
