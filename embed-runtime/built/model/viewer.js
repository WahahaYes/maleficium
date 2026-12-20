(function(mkit_scene3d) {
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
	// embed-runtime/src/model/viewer.ts
	var { Box3, Color, DirectionalLight, HemisphereLight, Matrix4, PerspectiveCamera, Scene, Sphere, Vector3, WebGLRenderer: Renderer } = mkit_scene3d.THREE;
	var FOV = 40;
	var host = document.getElementById("view");
	var note = document.getElementById("msg");
	var renderer = null;
	var controls = null;
	var model = null;
	var view = {
		camera: null,
		size: null,
		background: null
	};
	var scene = new Scene();
	var camera = new PerspectiveCamera(FOV, 1, .1, 1e3);
	camera.add(new DirectionalLight(0xffffff, 2.2));
	scene.add(camera, new HemisphereLight(0xffffff, 9079445, 1.6));
	function fail(message) {
		note.hidden = false;
		note.textContent = message;
		status("error", message);
	}
	function background() {
		return view.background ?? getComputedStyle(document.body).backgroundColor;
	}
	function render() {
		renderer?.render(scene, camera);
	}
	function resize() {
		if (!renderer) return;
		const w = Math.max(host.clientWidth, 1);
		const h = Math.max(host.clientHeight, 1);
		renderer.setSize(w, h, false);
		camera.aspect = w / h;
		camera.updateProjectionMatrix();
		render();
	}
	function ensureRenderer() {
		if (renderer) return renderer;
		const r = new Renderer({
			antialias: true,
			alpha: true
		});
		r.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
		r.setClearColor(0, 0);
		r.domElement.tabIndex = 0;
		host.prepend(r.domElement);
		const c = new mkit_scene3d.OrbitControls(camera, r.domElement);
		c.enableDamping = false;
		c.listenToKeyEvents(r.domElement);
		c.addEventListener("change", render);
		renderer = r;
		controls = c;
		return r;
	}
	function dispose(o) {
		o.traverse((n) => {
			const m = n;
			m.geometry?.dispose();
			for (const mat of [].concat(m.material ?? [])) mat.dispose();
		});
	}
	/** Places the camera where the `camera` option says, orbiting the model's nearest point ahead. */
	function place(m, sphere) {
		new Matrix4().fromArray(m).decompose(camera.position, camera.quaternion, new Vector3());
		const forward = new Vector3(0, 0, -1).applyQuaternion(camera.quaternion);
		const toCenter = sphere.center.clone().sub(camera.position);
		const c = (0, mkit_scene3d.clip)(toCenter.length(), sphere.radius);
		camera.near = c.near;
		camera.far = c.far;
		camera.updateProjectionMatrix();
		const ahead = toCenter.dot(forward);
		controls.target.copy(camera.position).addScaledVector(forward, ahead > 1e-6 ? ahead : Math.max(toCenter.length(), 1));
		controls.update();
	}
	function fit(obj) {
		const sphere = new Box3().setFromObject(obj).getBoundingSphere(new Sphere());
		if (view.camera) return place(view.camera, sphere);
		const center = sphere.center;
		const f = (0, mkit_scene3d.frame)(sphere.radius, FOV, camera.aspect);
		camera.near = f.near;
		camera.far = f.far;
		camera.position.copy(center).add(new Vector3(.6, .45, 1).normalize().multiplyScalar(f.distance));
		camera.updateProjectionMatrix();
		controls.target.copy(center);
		controls.update();
	}
	function parse(bytes) {
		return new Promise((resolve, reject) => {
			const g = globalThis;
			const saved = g.createImageBitmap;
			g.createImageBitmap = void 0;
			try {
				new mkit_scene3d.GLTFLoader().parse(bytes, "", (gltf) => resolve(gltf.scene), (e) => reject(e instanceof Error ? e : /* @__PURE__ */ new Error("the model could not be parsed")));
			} catch (e) {
				reject(e instanceof Error ? e : /* @__PURE__ */ new Error("the model could not be parsed"));
			} finally {
				g.createImageBitmap = saved;
			}
		});
	}
	async function init(msg) {
		view = {
			camera: (0, mkit_scene3d.parseCamera)(msg.options.camera),
			size: (0, mkit_scene3d.parseSize)(msg.options.size),
			background: (0, mkit_scene3d.parseBackground)(msg.options.background)
		};
		if (view.camera) camera.up.fromArray(view.camera, 4).normalize();
		if (view.background) document.body.style.background = view.background;
		if (view.size) host.style.aspectRatio = `${view.size.width} / ${view.size.height}`;
		applyTheme(msg.theme);
		host.setAttribute("role", "img");
		host.setAttribute("aria-label", msg.alt);
		status("loading");
		try {
			const src = msg.sources.model;
			if (!src) return fail("the model widget has no \"model\" source");
			const bad = (0, mkit_scene3d.checkGlb)(src.bytes);
			if (bad) return fail(bad);
			const loaded = await parse(src.bytes);
			const r = ensureRenderer();
			if (model) {
				scene.remove(model);
				dispose(model);
			}
			model = loaded;
			scene.add(model);
			r.domElement.setAttribute("aria-label", msg.alt);
			resize();
			fit(model);
			render();
			note.hidden = true;
			status("loaded");
		} catch (err) {
			fail(err instanceof Error ? err.message : "the model failed to load");
		}
	}
	/** The current view over the background, as a PNG data URL, `size` pixels when set. */
	function snapshot() {
		if (!renderer || !model) return null;
		const r = renderer;
		const ratio = r.getPixelRatio();
		if (view.size) {
			r.setPixelRatio(1);
			r.setSize(view.size.width, view.size.height, false);
			camera.aspect = view.size.width / view.size.height;
			camera.updateProjectionMatrix();
		}
		render();
		const src = r.domElement;
		const c = document.createElement("canvas");
		c.width = src.width;
		c.height = src.height;
		const ctx = c.getContext("2d");
		if (ctx) {
			const bg = background();
			if (bg !== "transparent") {
				ctx.fillStyle = new Color(bg).getStyle();
				ctx.fillRect(0, 0, c.width, c.height);
			}
			ctx.drawImage(src, 0, 0);
		}
		if (view.size) {
			r.setPixelRatio(ratio);
			resize();
		}
		return ctx ? c.toDataURL("image/png") : null;
	}
	startBridge({
		onInit: (m) => void init(m),
		onTheme: (t) => {
			applyTheme(t);
		},
		onSnapshot: snapshot
	});
	window.addEventListener("resize", resize);
	new ResizeObserver(resize).observe(host);
})(mkit.scene3d);
