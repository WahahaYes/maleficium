// chart-kernel@1's tooltip part, in place of chart@1's tooltip.js: the same
// contract (a global `chartTooltip` with `handler` and `hide`, defined before
// chart@1's main.js runs), drawn with m-kit tooltip under a heading that
// names the hovered lag.
(function () {
  'use strict';
  var tip = mkit.tooltip.tooltip(document.body);
  tip.el.id = 'tip';
  globalThis.chartTooltip = {
    handler: function (_h, event, _item, value) {
      if (!event) return tip.hide();
      var c = mkit.chart.tooltipContent(value);
      if (c) {
        var lag = value && typeof value === 'object' ? value.lag : undefined;
        c.title = 'Kernel at lag ' + (lag === undefined ? '?' : lag);
      }
      tip.show(c, event.clientX, event.clientY);
    },
    hide: function () {
      tip.hide();
    },
  };
})();
