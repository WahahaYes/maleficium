(function(mkit_table) {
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
	function decodeText(s) {
		return new TextDecoder("utf-8").decode(s.bytes);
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
	// embed-runtime/src/table/main.ts
	var app = document.getElementById("app");
	var scroll = document.querySelector(".scroll");
	var filterInput = document.getElementById("filter");
	var count = document.getElementById("count");
	var table = null;
	var columns = [];
	var formats = /* @__PURE__ */ new Map();
	var maxRows = 0;
	var sort = null;
	var shown = [];
	function fail(message) {
		scroll.textContent = "";
		const d = document.createElement("div");
		d.className = "msg";
		d.textContent = message;
		scroll.append(d);
		count.textContent = "";
		status("error", message);
	}
	function render() {
		if (!table) return;
		shown = (0, mkit_table.visibleRows)(table, {
			sort,
			filter: filterInput.value
		});
		const rows = maxRows > 0 ? shown.slice(0, maxRows) : shown;
		const t = document.createElement("table");
		const head = t.createTHead().insertRow();
		for (const c of columns) {
			const th = document.createElement("th");
			th.textContent = c.name;
			th.scope = "col";
			th.tabIndex = 0;
			if (c.numeric) th.className = "num";
			const active = sort && sort.column === c.name;
			th.setAttribute("aria-sort", active ? sort.descending ? "descending" : "ascending" : "none");
			const toggle = () => {
				sort = !active ? {
					column: c.name,
					descending: false
				} : !sort.descending ? {
					column: c.name,
					descending: true
				} : null;
				render();
			};
			th.addEventListener("click", toggle);
			th.addEventListener("keydown", (e) => {
				if (e.key === "Enter" || e.key === " ") {
					e.preventDefault();
					toggle();
				}
			});
			head.append(th);
		}
		const body = t.createTBody();
		for (const i of rows) {
			const tr = body.insertRow();
			for (const c of columns) {
				const td = tr.insertCell();
				td.textContent = (0, mkit_table.formatCell)(table.rows[i][c.index], formats.get(c.index));
				if (c.numeric) td.className = "num";
			}
		}
		scroll.textContent = "";
		scroll.append(t);
		count.textContent = `${shown.length} of ${table.rows.length} rows`;
	}
	function snapshot() {
		if (!table) return null;
		const cv = document.createElement("canvas");
		const w = Math.max(1, Math.round(app.clientWidth));
		const h = Math.max(1, Math.round(app.clientHeight));
		cv.width = w;
		cv.height = h;
		const g = cv.getContext("2d");
		if (!g) return null;
		const cs = getComputedStyle(document.documentElement);
		const token = (n) => cs.getPropertyValue(n).trim();
		const plate = token("--m-figure-bg");
		const ink = token("--m-figure-ink");
		if (plate) {
			g.fillStyle = plate;
			g.fillRect(0, 0, w, h);
		}
		const surface = token("--m-figure-surface");
		if (surface) {
			g.fillStyle = surface;
			g.fillRect(0, 0, w, 26);
		}
		if (ink) g.fillStyle = ink;
		const font = token("--m-font-body") || "sans-serif";
		const colW = Math.floor(w / Math.max(1, columns.length));
		g.font = `600 13px ${font}`;
		columns.forEach((c, x) => g.fillText(c.name, 8 + x * colW, 18));
		g.font = `13px ${font}`;
		(maxRows > 0 ? shown.slice(0, maxRows) : shown).slice(0, Math.floor((h - 24) / 20)).forEach((i, y) => {
			columns.forEach((c, x) => g.fillText((0, mkit_table.formatCell)(table.rows[i][c.index], formats.get(c.index)), 8 + x * colW, 40 + y * 20));
		});
		return cv.toDataURL("image/png");
	}
	function init(msg) {
		applyTheme(msg.theme);
		app.setAttribute("aria-label", msg.alt);
		status("loading");
		const src = msg.sources.data;
		if (!src) return fail("the table has no \"data\" source");
		const opts = (0, mkit_table.resolveOptions)(msg.options);
		if (!opts.ok) return fail(opts.error);
		table = (0, mkit_table.buildTable)(decodeText(src));
		if (table.columns.length === 0) return fail("the CSV is empty");
		const vis = (0, mkit_table.visibleColumns)(table, opts.options.columns);
		if (!vis.ok) return fail(vis.error);
		const fmt = (0, mkit_table.formatsByColumn)(table, opts.options.format);
		if (!fmt.ok) return fail(fmt.error);
		if (opts.options.sort && !table.columns.some((c) => c.name.toLowerCase() === opts.options.sort.column.toLowerCase())) return fail(`no column "${opts.options.sort.column}" to sort by`);
		columns = vis.columns;
		formats = fmt.byIndex;
		maxRows = opts.options.maxRows;
		const named = opts.options.sort;
		sort = named ? {
			...named,
			column: table.columns.find((c) => c.name.toLowerCase() === named.column.toLowerCase()).name
		} : null;
		filterInput.value = opts.options.filter;
		render();
		status("loaded");
	}
	filterInput.addEventListener("input", render);
	startBridge({
		onInit: init,
		onTheme: applyTheme,
		onSnapshot: snapshot
	});
})(mkit.table);
