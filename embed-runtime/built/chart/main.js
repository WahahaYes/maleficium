(function(mkit_chart) {
	/** The protocols this side speaks, announced in `ready`. */
	var PROTOCOLS = [1, 2];
	var isObject = (v) => typeof v === "object" && v !== null && !Array.isArray(v);
	/** The most tokens one message may set. */
	var MAX_TOKENS = 128;
	/**
	* Whether every `"` or `'` string in `v` is closed by its own quote, and every `(` and `[`
	* outside strings by its own `)` or `]`, in order.
	*/
	function balanced(v) {
		let quote = null;
		const closers = [];
		for (const c of v) if (quote !== null) {
			if (c === quote) quote = null;
		} else if (c === "\"" || c === "'") quote = c;
		else if (c === "(") closers.push(")");
		else if (c === "[") closers.push("]");
		else if ((c === ")" || c === "]") && closers.pop() !== c) return false;
		return quote === null && closers.length === 0;
	}
	/**
	* Whether `v` cannot break out of its declaration: it is not blank, has no `;`, brace,
	* `<`, backslash, newline, `url(`, `/*` or `*\/`, and its strings, parentheses and
	* brackets all close (the check src-tauri/core/src/theme.rs makes).
	*/
	function tokenValueOk(v) {
		return !/^[ \t\n\r\f]*$/.test(v) && !/[;{}<\\\n\r\f]/.test(v) && !/url\(|\/\*|\*\//i.test(v) && balanced(v);
	}
	/** Keeps only `--m-*` tokens whose values pass [tokenValueOk]; anything else is dropped. */
	function cleanTokens(v) {
		const out = {};
		if (!isObject(v)) return out;
		for (const [k, val] of Object.entries(v)) {
			if (Object.keys(out).length >= MAX_TOKENS) break;
			if (/^--m-[a-z0-9-]{1,40}$/.test(k) && typeof val === "string" && tokenValueOk(val)) out[k] = val;
		}
		return out;
	}
	function parseTheme(v) {
		if (!isObject(v) || v.mode !== "light" && v.mode !== "dark") return null;
		return {
			mode: v.mode,
			tokens: cleanTokens(v.tokens)
		};
	}
	var PARAM_TYPES = [
		"string",
		"number",
		"integer",
		"boolean"
	];
	var NAME = /^[a-z][a-z0-9]{0,23}$/;
	/** A param value of the shape a host may send: a short string, a finite number or a boolean. */
	function paramValueOk(v) {
		if (typeof v === "boolean") return true;
		if (typeof v === "number") return Number.isFinite(v);
		return typeof v === "string" && v.length <= 200;
	}
	/** Validates protocol 2's `params` record; a malformed entry is dropped. */
	function parseParams(v) {
		const out = {};
		if (!isObject(v)) return out;
		for (const [k, p] of Object.entries(v)) {
			if (!NAME.test(k) || !isObject(p) || !paramValueOk(p.value)) continue;
			if (typeof p.type !== "string" || !PARAM_TYPES.includes(p.type)) continue;
			const num = (x) => typeof x === "number" && Number.isFinite(x) ? x : void 0;
			const param = {
				value: p.value,
				writable: p.writable === true,
				type: p.type
			};
			const [minimum, maximum, step] = [
				num(p.minimum),
				num(p.maximum),
				num(p.step)
			];
			if (minimum !== void 0) param.minimum = minimum;
			if (maximum !== void 0) param.maximum = maximum;
			if (step !== void 0) param.step = step;
			if (Array.isArray(p.enum) && p.enum.every((e) => typeof e === "string")) param.enum = p.enum;
			out[k] = param;
		}
		return out;
	}
	/** Whether `v` is a value a selection of `kind` may hold. */
	function selectionValueOk(kind, v) {
		if (v === null) return true;
		if (!Array.isArray(v)) return false;
		if (kind === "interval") return v.length === 2 && v.every((x) => typeof x === "number" && Number.isFinite(x)) && v[0] <= v[1];
		return v.length <= 1e3 && v.every((x) => typeof x === "number" && Number.isFinite(x) || typeof x === "string" && x.length <= 200);
	}
	/** Validates protocol 2's `selections` record; a malformed entry is dropped. */
	function parseSelections(v) {
		const out = {};
		if (!isObject(v)) return out;
		for (const [k, s] of Object.entries(v)) {
			if (!NAME.test(k) || !isObject(s)) continue;
			if (s.kind !== "keys" && s.kind !== "interval") continue;
			if (!selectionValueOk(s.kind, s.value)) continue;
			out[k] = {
				kind: s.kind,
				value: s.value
			};
		}
		return out;
	}
	/** Validates an `init` message body; null when its shape is wrong. */
	function parseInit(data) {
		if (!isObject(data) || data.type !== "init") return null;
		if (data.protocol !== 1 && data.protocol !== 2) return null;
		const theme = parseTheme(data.theme);
		if (!theme || !isObject(data.sources)) return null;
		const sources = {};
		for (const [role, s] of Object.entries(data.sources)) {
			if (!isObject(s) || !(s.bytes instanceof ArrayBuffer)) return null;
			sources[role] = {
				name: typeof s.name === "string" ? s.name : role,
				mime: typeof s.mime === "string" ? s.mime : "",
				sha256: typeof s.sha256 === "string" ? s.sha256 : "",
				bytes: s.bytes
			};
		}
		return {
			protocol: data.protocol,
			widgetId: typeof data.widgetId === "string" ? data.widgetId : "",
			runtime: typeof data.runtime === "string" ? data.runtime : "",
			alt: typeof data.alt === "string" ? data.alt : "",
			options: isObject(data.options) ? data.options : {},
			sources,
			theme,
			params: data.protocol === 2 ? parseParams(data.params) : {},
			selections: data.protocol === 2 ? parseSelections(data.selections) : {}
		};
	}
	/** Applies every token as a custom property on :root and records the colour mode. */
	function applyTheme(theme) {
		const root = document.documentElement;
		for (const [k, v] of Object.entries(theme.tokens)) root.style.setProperty(k, v);
		root.dataset.mode = theme.mode;
		root.style.colorScheme = theme.mode;
	}
	function post(msg) {
		window.parent.postMessage({
			mfw: 1,
			...msg
		}, "*");
	}
	function status(state, message) {
		post({
			type: "status",
			state,
			...message ? { message: message.slice(0, 200) } : {}
		});
	}
	/**
	* Protocol 2: sets a document selection this widget binds, for every other
	* widget that binds it; null clears it. Any widget that binds a selection
	* may set it. The host checks the value against the selection's kind and
	* drops it otherwise; it does not echo the change back.
	*/
	function select(name, value) {
		post({
			type: "select",
			name,
			value
		});
	}
	/** Installs the one message listener and announces `ready`. */
	function startBridge(h) {
		window.addEventListener("message", (e) => {
			if (e.source !== window.parent) return;
			const d = e.data;
			if (!isObject(d) || d.mfw !== 1) return;
			try {
				if (d.type === "init") {
					const init = parseInit(d);
					if (init) h.onInit(init);
					else status("error", "the host sent a malformed init message");
				} else if (d.type === "theme") {
					const theme = parseTheme(d);
					if (theme) h.onTheme(theme);
				} else if (d.type === "param" && typeof d.name === "string" && paramValueOk(d.value)) h.onParam?.(d.name, d.value);
				else if (d.type === "selection" && typeof d.name === "string" && (selectionValueOk("keys", d.value) || selectionValueOk("interval", d.value))) h.onSelection?.(d.name, d.value);
				else if (d.type === "player" && (d.state === "open" || d.state === "closed" || d.state === "refused")) h.onPlayer?.(d.state);
				else if (d.type === "snapshot-request" && typeof d.requestId === "string") {
					const png = h.onSnapshot();
					if (png && png.length < 8388608) post({
						type: "snapshot",
						requestId: d.requestId,
						png
					});
				}
			} catch (err) {
				status("error", err instanceof Error ? err.message : "the widget failed");
			}
		});
		post({
			type: "ready",
			protocols: [...PROTOCOLS]
		});
	}
	// embed-runtime/src/chart/main.ts
	var host = document.getElementById("chart");
	var tip = globalThis.chartTooltip;
	host.addEventListener("mouseleave", tip.hide);
	var spec = null;
	var theme = null;
	var view = null;
	var scale = 1;
	/** The bound params' current values, by local name. */
	var bound = {};
	/** The bound selections: their kinds and the document's current values, by local name. */
	var selections = {};
	/** The compiled spec's dataset names, to tell a selection param (`<name>_store`) from a plain one. */
	var datasets = /* @__PURE__ */ new Set();
	var unknownSignals = /* @__PURE__ */ new Set();
	var aspect = 0;
	var drawnWidth = 0;
	var MIN_PLOT = 160;
	function fail(message) {
		host.textContent = "";
		const d = document.createElement("div");
		d.className = "msg";
		d.textContent = message;
		host.append(d);
		status("error", message);
	}
	async function draw() {
		if (!spec || !theme) return false;
		tip.hide();
		view?.finalize();
		host.textContent = "";
		const width = host.clientWidth;
		drawnWidth = width;
		const size = {
			width,
			height: Math.max(MIN_PLOT, Math.round(width / aspect))
		};
		const compiled = (0, mkit_chart.compileSpec)(spec, theme.tokens, size);
		datasets = new Set((compiled.data ?? []).map((d) => d.name));
		view = (0, mkit_chart.createView)(compiled, "svg");
		view.tooltip(tip.handler);
		view.initialize(host);
		for (const [name, value] of Object.entries(bound)) setSignal(view, name, value);
		for (const [name, s] of Object.entries(selections)) if (!picks(name)) setSignal(view, name, s.value);
		else listenSelection(view, name, s.kind);
		await view.runAsync();
		return true;
	}
	/** Whether the spec's param `name` is a selection the reader makes. */
	function picks(name) {
		return datasets.has(`${name}_store`);
	}
	var misfits = /* @__PURE__ */ new Set();
	/** Tells the document each change of the spec's selection `name`. */
	function listenSelection(v, name, kind) {
		v.addSignalListener(name, (_n, raw) => {
			const value = (0, mkit_chart.selectionOf)(kind, raw);
			if (value === void 0) {
				if (!misfits.has(name)) {
					misfits.add(name);
					console.warn(`chart: the spec's selection \`${name}\` is not ${kind === "keys" ? "a point selection on one field" : "an interval on one encoding"}`);
				}
				return;
			}
			selections[name].value = value;
			select(name, value);
		});
	}
	async function followSelection(name, value) {
		if (!selections[name]) return;
		selections[name].value = value;
		if (!view || picks(name)) return;
		setSignal(view, name, value);
		await view.runAsync();
		await capture();
	}
	/** Sets signal `name`; a spec without one warns once and is left alone. */
	function setSignal(v, name, value) {
		try {
			v.signal(name, value);
		} catch {
			if (unknownSignals.has(name)) return;
			unknownSignals.add(name);
			console.warn(`chart: the spec has no param \`${name}\` to bind`);
		}
	}
	async function follow(name, value) {
		bound[name] = value;
		if (!view) return;
		setSignal(view, name, value);
		await view.runAsync();
		await capture();
	}
	async function init(msg) {
		const root = document.documentElement;
		if (!aspect) aspect = root.clientWidth / Math.max(root.clientHeight, 1) || 4 / 3;
		theme = msg.theme;
		scale = (0, mkit_chart.parseScale)(msg.options.scale);
		for (const [name, p] of Object.entries(msg.params)) bound[name] = p.value;
		for (const [name, s] of Object.entries(msg.selections)) selections[name] = { ...s };
		applyTheme(theme);
		host.setAttribute("aria-label", msg.alt);
		status("loading");
		try {
			const src = msg.sources.spec;
			if (!src) return fail("the chart has no \"spec\" source");
			spec = (0, mkit_chart.resolveData)((0, mkit_chart.parseSpec)(src), msg.sources);
			await draw();
			await capture();
			status("loaded");
		} catch (err) {
			fail(err instanceof Error ? err.message : "the chart failed to render");
		}
	}
	function snapshot() {
		return lastPng;
	}
	var lastPng = null;
	async function capture() {
		if (view) lastPng = await view.toImageURL("png", scale);
	}
	startBridge({
		onInit: (m) => void init(m),
		onTheme: (t) => {
			theme = t;
			tip.hide();
			applyTheme(t);
			draw().then(capture);
		},
		onSnapshot: snapshot,
		onParam: (name, value) => void follow(name, value),
		onSelection: (name, value) => void followSelection(name, value)
	});
	var resizeTimer = 0;
	window.addEventListener("resize", () => {
		if (!spec || host.clientWidth === drawnWidth) return;
		window.clearTimeout(resizeTimer);
		resizeTimer = window.setTimeout(() => void draw().then(capture), 100);
	});
})(mkit.chart);
