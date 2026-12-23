"""Make examples/widgets/model/caffeine.glb, a ball-and-stick caffeine molecule.

Run from the repo root: python3 e2e/fixtures/playground/tools/caffeine_model.py
Needs NumPy.

The atoms and bonds are caffeine.sdf beside this file: PubChem's computed 3D
conformer of CID 2519, a work of the US government in the public domain. The
model is made here and dedicated to the public domain under CC0 1.0.
"""

import json
import struct
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
OUT = HERE.parents[3] / "examples/widgets/model/caffeine.glb"
# Each element's name, sRGB colour and radius.
ELEMENTS = {
    "C": ("Carbon", "#5c6270", 0.38),
    "N": ("Nitrogen", "#2a78d6", 0.38),
    "O": ("Oxygen", "#e34948", 0.38),
    "H": ("Hydrogen", "#c3c6cd", 0.25),
}
BOND = ("Bond", "#8d929e")


def sphere(rings: int = 24, sides: int = 36) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    down, around = np.meshgrid(np.linspace(0, np.pi, rings + 1), np.linspace(0, 2 * np.pi, sides + 1), indexing="ij")
    points = np.stack([np.sin(down) * np.sin(around), np.cos(down), np.sin(down) * np.cos(around)], -1)
    return points.reshape(-1, 3), points.reshape(-1, 3), grid(rings, sides)


def stick(sides: int = 20) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """An open cylinder of radius 1 from y = 0 to y = 1."""
    height, around = np.meshgrid([1.0, 0.0], np.linspace(0, 2 * np.pi, sides + 1), indexing="ij")
    normals = np.stack([np.sin(around), 0 * height, np.cos(around)], -1).reshape(-1, 3)
    return normals + np.stack([0 * height, height, 0 * height], -1).reshape(-1, 3), normals, grid(1, sides)


def grid(rows: int, columns: int) -> np.ndarray:
    at = (np.arange(rows)[:, None] * (columns + 1) + np.arange(columns)).ravel()
    return np.stack([at, at + columns + 1, at + 1, at + 1, at + columns + 1, at + columns + 2], -1).ravel()


def material(name: str, color: str) -> dict:
    srgb = np.array([int(color[i : i + 2], 16) for i in (1, 3, 5)]) / 255
    linear = np.where(srgb <= 0.04045, srgb / 12.92, ((srgb + 0.055) / 1.055) ** 2.4)
    surface = {"baseColorFactor": [*linear.round(4).tolist(), 1], "metallicFactor": 0, "roughnessFactor": 0.35}
    return {"name": name, "pbrMetallicRoughness": surface}


def turn(direction: np.ndarray) -> list[float]:
    """The quaternion that turns +y to a unit direction that is not -y."""
    q = np.array([direction[2], 0, -direction[0], 1 + direction[1]])
    return (q / np.linalg.norm(q)).round(5).tolist()


lines = (HERE / "caffeine.sdf").read_text().splitlines()
atom_count, bond_count = int(lines[3][:3]), int(lines[3][3:6])
atoms = [line.split() for line in lines[4 : 4 + atom_count]]
bonds = [[int(n) for n in line.split()[:3]] for line in lines[4 + atom_count :][:bond_count]]
places = np.array([[float(n) for n in atom[:3]] for atom in atoms])
places -= places.mean(0)

data = b""
views, accessors = [], []


def add(values: np.ndarray, kind: str, component: int, target: int) -> int:
    global data
    views.append({"buffer": 0, "byteOffset": len(data), "byteLength": values.nbytes, "target": target})
    accessor = {"bufferView": len(views) - 1, "componentType": component, "count": len(values), "type": kind}
    if kind == "VEC3":
        accessor |= {"min": values.min(0).tolist(), "max": values.max(0).tolist()}
    accessors.append(accessor)
    data += values.tobytes()
    data += b"\0" * (-len(data) % 4)
    return len(accessors) - 1


def shape(points: np.ndarray, normals: np.ndarray, corners: np.ndarray) -> dict:
    attributes = {
        "POSITION": add(points.astype("<f4"), "VEC3", 5126, 34962),
        "NORMAL": add(normals.astype("<f4"), "VEC3", 5126, 34962),
    }
    return {"attributes": attributes, "indices": add(corners.astype("<u2"), "SCALAR", 5123, 34963)}


ball, rod = shape(*sphere()), shape(*stick())
materials = [material(name, color) for name, color, _ in ELEMENTS.values()] + [material(*BOND)]
meshes = [{"name": m["name"], "primitives": [{**ball, "material": i}]} for i, m in enumerate(materials[:-1])]
meshes.append({"name": BOND[0], "primitives": [{**rod, "material": len(ELEMENTS)}]})

nodes = []
for (_, _, _, element, *_), place in zip(atoms, places):
    radius = ELEMENTS[element][2]
    nodes.append(
        {"mesh": list(ELEMENTS).index(element), "translation": place.round(4).tolist(), "scale": [radius] * 3}
    )
for start, end, order in bonds:
    a, b = places[start - 1], places[end - 1]
    length = float(np.linalg.norm(b - a))
    along = (b - a) / length
    # The molecule lies in the xy plane, and so do a double bond's two sticks.
    beside = np.cross(along, [0, 0, 1])
    for offset in (-0.13, 0.13) if order == 2 else (0,):
        thick = 0.075 if order == 2 else 0.11
        nodes.append(
            {
                "mesh": len(ELEMENTS),
                "translation": (a + beside * offset).round(4).tolist(),
                "rotation": turn(along),
                "scale": [thick, round(length, 4), thick],
            }
        )

gltf = {
    "asset": {"version": "2.0", "generator": "caffeine_model.py"},
    "scene": 0,
    "scenes": [{"nodes": list(range(len(nodes)))}],
    "nodes": nodes,
    "meshes": meshes,
    "materials": materials,
    "accessors": accessors,
    "bufferViews": views,
    "buffers": [{"byteLength": len(data)}],
}
header = json.dumps(gltf, separators=(",", ":")).encode()
header += b" " * (-len(header) % 4)
chunks = struct.pack("<II", len(header), 0x4E4F534A) + header + struct.pack("<II", len(data), 0x004E4942) + data
OUT.write_bytes(struct.pack("<III", 0x46546C67, 2, 12 + len(chunks)) + chunks)
