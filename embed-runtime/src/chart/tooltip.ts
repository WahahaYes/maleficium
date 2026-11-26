// chart@1's tooltip part (tooltip.js in its package): what hovering a mark
// shows, as the global `chartTooltip` the chart part (main.js) hands to Vega.
// It runs first. A runtime extending chart@1 replaces this file to change the
// tooltip and nothing else; it must define `chartTooltip` the same way.
import { tooltipContent } from '../kit/chart';
import { tooltip } from '../kit/tooltip';

const tip = tooltip(document.body);
tip.el.id = 'tip';

(globalThis as unknown as { chartTooltip: unknown }).chartTooltip = {
  /** Vega's tooltip handler (`view.tooltip(handler)`). */
  handler(_h: unknown, event: MouseEvent, _item: unknown, value: unknown): void {
    if (!event) return tip.hide();
    tip.show(tooltipContent(value), event.clientX, event.clientY);
  },
  /** Hides it, on a redraw or when the pointer leaves the chart. */
  hide: (): void => tip.hide(),
};
