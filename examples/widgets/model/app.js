const options = new URLSearchParams(location.hash.slice(1));
const canvas = document.getElementById('view');
const views = [...document.querySelectorAll('[data-view]')];

if (!document.createElement('canvas').getContext('webgl2')) {
  canvas.replaceWith('This figure needs WebGL, which is off in this browser.');
}
const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: true });
const scene = new THREE.Scene();
const room = new THREE.RoomEnvironment();
scene.environment = new THREE.PMREMGenerator(renderer).fromScene(room, 0.04).texture;
scene.environmentIntensity = 0.65;
const camera = new THREE.PerspectiveCamera();
const controls = new THREE.OrbitControls(camera, canvas);
// The wheel and a vertical swipe scroll the page. The buttons zoom.
controls.enableZoom = false;
controls.enablePan = false;
canvas.style.touchAction = 'pan-y';
let radius = 1;

function draw() {
  renderer.render(scene, camera);
}

// Fits the drawing to the canvas.
function resize() {
  const { clientWidth: width, clientHeight: height } = canvas;
  renderer.setPixelRatio(devicePixelRatio);
  renderer.setSize(width, height, false);
  camera.aspect = width / height;
  // 30 degrees across the shorter side.
  const tangent = Math.tan(Math.PI / 12) / Math.min(1, camera.aspect);
  camera.fov = THREE.MathUtils.radToDeg(2 * Math.atan(tangent));
  camera.updateProjectionMatrix();
  draw();
}

// Looks at the model from the direction a button names, as `x y z`.
function look(button) {
  const distance = radius / Math.sin(Math.PI / 12);
  camera.position.set(...button.dataset.view.split(' ').map(Number)).setLength(distance);
  controls.update();
  draw();
}

const turns = {
  ArrowLeft: () => controls.rotateLeft(0.15),
  ArrowRight: () => controls.rotateLeft(-0.15),
  ArrowUp: () => controls.rotateUp(0.15),
  ArrowDown: () => controls.rotateUp(-0.15),
};
canvas.addEventListener('keydown', (event) => {
  if (!turns[event.key] || event.altKey || event.ctrlKey || event.metaKey) return;
  event.preventDefault();
  turns[event.key]();
});
for (const button of views) button.addEventListener('click', () => look(button));
// A step nearer or farther: a scale under 1 is a longer step.
document.getElementById('in').addEventListener('click', () => controls.dollyIn(0.8));
document.getElementById('out').addEventListener('click', () => controls.dollyOut(0.8));
controls.addEventListener('change', draw);

new THREE.GLTFLoader().load(document.getElementById('model').href, ({ scene: model }) => {
  const sphere = new THREE.Box3().setFromObject(model).getBoundingSphere(new THREE.Sphere());
  model.position.sub(sphere.center);
  radius = sphere.radius;
  camera.near = radius / 100;
  camera.far = radius * 100;
  controls.minDistance = radius;
  controls.maxDistance = radius * 20;
  scene.add(model);
  new ResizeObserver(resize).observe(canvas);
  resize();
  look(views.find((button) => button.textContent === options.get('view')) ?? views[0]);
});
