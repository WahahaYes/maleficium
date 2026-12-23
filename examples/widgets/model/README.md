# Model

A 3D model from a glTF file, drawn by [three.js](https://threejs.org/). A drag or the arrow keys turn it, and buttons pick a view and zoom.

```latex
\interactive[poster=figures/model.png, width=\linewidth, height=0.594\linewidth, id=fig-model,
  options={view=Front}, alt={A ball-and-stick model of caffeine}]{widgets/model/}
```

## What to change

- **The model:** `caffeine.glb`, and its name in `index.html`. The view fits a model of any size. Export yours as one `.glb` file without Draco or Meshopt compression, whose decoders are not in the bundle.
- **The views:** each button in `index.html` holds the direction to look from, as `x y z`.
- **The key:** the list under the model in `index.html`. Delete it if your model needs none.
- **The canvas's `aria-label`** in `index.html` says what the model is.
- **The light:** `environmentIntensity` in `app.js`.
- **The option `view`** names the button the figure starts with. Without it, the first one is used.
- **The poster:** run `python3 -m http.server -b localhost` in the paper's folder and open `http://localhost:8000/widgets/model/#view=Front` in Firefox, in light mode and in a window about 700 pixels wide. Right-click below the figure and choose **Take Screenshot**. Point at the figure's left edge, where the dashed frame goes round all of it, click, and choose **Download**. Keep the picture as `figures/model.png`. In the line above, `height` is its height over its width.

What an exported paper refuses a widget is listed in the guide, under [What is refused](https://github.com/WahahaYes/maleficium/blob/main/docs/INTERACTIVE-PAPERS.md#what-is-refused).

## What is in it

| File | Source | Licence |
| --- | --- | --- |
| `caffeine.glb` | made for Maleficium from [PubChem's 3D conformer of caffeine](https://pubchem.ncbi.nlm.nih.gov/compound/2519) | CC0 1.0 |
| `vendor/three.bundle.min.js` | [three 0.188.0](https://registry.npmjs.org/three/-/three-0.188.0.tgz), bundled as below, sha256 `bf9767c063e2b62e1f330eea906ac387367e0b9b90d75c59f7211b63eb7b4c89` | MIT, `vendor/LICENSE` |

three.js is published as modules, which an exported page cannot carry, so it is bundled into one script. In an empty folder, put this in `entry.js`:

```js
export * from 'three';
export * from 'three/addons/controls/OrbitControls.js';
export * from 'three/addons/environments/RoomEnvironment.js';
export * from 'three/addons/loaders/GLTFLoader.js';
```

Then run:

```sh
npm install --ignore-scripts three@0.188.0 esbuild@0.28.2
npx esbuild entry.js --bundle --minify --format=iife --global-name=THREE --outfile=three.bundle.min.js
```
