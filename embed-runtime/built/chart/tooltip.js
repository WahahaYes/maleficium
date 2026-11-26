(function(mkit_chart, mkit_tooltip) {
	// embed-runtime/src/chart/tooltip.ts
	var tip = (0, mkit_tooltip.tooltip)(document.body);
	tip.el.id = "tip";
	globalThis.chartTooltip = {
		/** Vega's tooltip handler (`view.tooltip(handler)`). */
		handler(_h, event, _item, value) {
			if (!event) return tip.hide();
			tip.show((0, mkit_chart.tooltipContent)(value), event.clientX, event.clientY);
		},
		/** Hides it, on a redraw or when the pointer leaves the chart. */
		hide: () => tip.hide()
	};
})(mkit.chart, mkit.tooltip);
