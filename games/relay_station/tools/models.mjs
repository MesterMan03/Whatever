import fs from "node:fs";
const path = "./mods/core/assets/";
const ink = "14212d",
	slate = "344459",
	metal = "758599",
	white = "d9e3dd",
	orange = "ff7117",
	cyan = "!56f9fb",
	gold = "!ffc062",
	ice = "!d8ffff";
let P = [],
	N = [],
	C = [],
	T = [],
	I = [];
function v(p, n, c, uv) {
	let glow = c[0] == "!",
		rgb = c
			.replace("!", "")
			.match(/../g)
			.map((a) => (parseInt(a, 16) / 255) ** 2.2);
	P.push(...p);
	N.push(...n);
	C.push(...rgb, 1);
	T.push(...(uv ?? [0, glow ? 2 : 0]));
	return P.length / 3 - 1;
}
function quad(a, b, c, d) {
	I.push(a, b, c, a, c, d);
}
function box(x, y, z, w, h, d, c, r = 0.012) {
	const s = [w / 2, h / 2, d / 2],
		o = [x, y, z];
	r = Math.min(r, ...s.map((a) => a * 0.85));
	for (let k = 0; k < 3; k++)
		for (let f of [-1, 1]) {
			let a = (k + 1) % 3,
				b = (k + 2) % 3,
				g = [];
			for (let i of [-1, -0.999, 0.999, 1])
				for (let j of [-1, -0.999, 0.999, 1]) {
					let p = [0, 0, 0],
						n = [0, 0, 0];
					n[k] = f;
					n[a] = Math.abs(i) == 1 ? Math.sign(i) * f : 0;
					n[b] = Math.abs(j) == 1 ? Math.sign(j) : 0;
					let l = Math.hypot(...n);
					n = n.map((u) => u / l);
					p[k] = f * (s[k] - r);
					p[a] = Math.sign(i) * f * (s[a] - r);
					p[b] = Math.sign(j) * (s[b] - r);
					g.push(
						v(
							p.map((u, t) => o[t] + u + n[t] * r),
							n,
							c,
						),
					);
				}
			for (let i = 0; i < 3; i++)
				for (let j = 0; j < 3; j++) {
					let t = i * 4 + j;
					quad(g[t], g[t + 4], g[t + 5], g[t + 1]);
				}
		}
}
function cyl(x, y, z, R, h, c, axis = "y", bevel = 0.014) {
	let b = Math.min(h * 0.25, R * 0.2, bevel),
		prev;
	const rot = (a, b, t) =>
		axis == "z" ? [a, b, t] : axis == "x" ? [t, a, b] : [b, t, a];
	for (let [r, t, n, q] of [
		[0, -h / 2, 0, -1],
		[R - b, -h / 2, 0, -1],
		[R, -h / 2 + b, 1, 0],
		[R, h / 2 - b, 1, 0],
		[R - b, h / 2, 0, 1],
		[0, h / 2, 0, 1],
	]) {
		let row = [];
		for (let i = 0; i <= 48; i++) {
			let a = Math.cos((i * Math.PI) / 24),
				u = Math.sin((i * Math.PI) / 24);
			row.push(
				v(
					rot(r * a, r * u, t).map((w, j) => w + [x, y, z][j]),
					rot(n * a, n * u, q),
					c,
				),
			);
			if (i && prev) quad(prev[i - 1], prev[i], row[i], row[i - 1]);
		}
		prev = row;
	}
}
function save(name) {
	let parts = [],
		offset = 0,
		views = [],
		acc = [],
		attr = {};
	for (let [key, data, size] of [
		["POSITION", P, 3],
		["NORMAL", N, 3],
		["TEXCOORD_0", T, 2],
		["COLOR_0", C, 4],
		["INDEX", I, 1],
	]) {
		let bytes = Buffer.from(
			(size == 1 ? new Uint32Array(data) : new Float32Array(data)).buffer,
		);
		let a = {
			bufferView: views.length,
			componentType: size == 1 ? 5125 : 5126,
			count: data.length / size,
			type: size == 1 ? "SCALAR" : "VEC" + size,
		};
		if (key == "POSITION") {
			a.min = [1e6, 1e6, 1e6];
			a.max = [-1e6, -1e6, -1e6];
			data.forEach((v, i) => {
				let j = i % 3;
				a.min[j] = Math.min(a.min[j], v);
				a.max[j] = Math.max(a.max[j], v);
			});
		}
		if (key != "INDEX") attr[key] = acc.length;
		acc.push(a);
		views.push({ buffer: 0, byteOffset: offset, byteLength: bytes.length });
		parts.push(bytes);
		offset += bytes.length;
	}
	let gltf = {
		asset: { version: "2.0" },
		scene: 0,
		scenes: [{ nodes: [0] }],
		nodes: [{ mesh: 0 }],
		meshes: [{ primitives: [{ attributes: attr, indices: 4 }] }],
		buffers: [{ byteLength: offset }],
		bufferViews: views,
		accessors: acc,
	};
	let json = JSON.stringify(gltf);
	json = json.padEnd(Math.ceil(json.length / 4) * 4);
	let head = (...n) => Buffer.from(new Uint32Array(n).buffer);
	fs.writeFileSync(
		path + name + ".glb",
		Buffer.concat([
			head(0x46546c67, 2, json.length + offset + 28, json.length, 0x4e4f534a),
			Buffer.from(json),
			head(offset, 0x004e4942),
			...parts,
		]),
	);
	P = [];
	N = [];
	C = [];
	T = [];
	I = [];
}
for (let i = -6; i <= 6; i++) {
	for (let j = -4; j <= 3; j++)
		box(i * 1.6, -0.085, j * 1.6, 1.59, 0.17, 1.59, "263448", 0.015);
	box(i * 1.6, 3, -4.86, 1.58, 7, 0.2, "213146", 0.04);
	for (let y of [0.35, 4.85])
		box(i * 1.6, y, -4.72, 1.52, 0.045, 0.045, "!527d9d");
	for (let h of [1, 2, 3, 4]) box(i * 1.6, h, -4.748, 1.52, 0.018, 0.02, ink);
	for (let y of [0.16, 4.65])
		for (let x of [-0.67, 0.67])
			cyl(i * 1.6 + x, y, -4.75, 0.034, 0.04, metal, "z");
}
for (let i of [-7, -5, -3, 3, 5, 7]) {
	box(i + 0.2, 2.4, -4.51, 0.22, 6, 0.45, slate);
	box(i + 0.2, 2.45, -4.27, 0.048, 3.8, 0.025, "!86cafe");
}
for (let z of [-1.22, 1.22])
	for (let x = -6; x <= 6; x += 0.32)
		box(x, 0.002, z, 0.205, 0.004, 0.038, metal);
for (let x of [-1.36, 0.88]) {
	cyl(x, 0.065, 0, 0.74, 0.13, ink);
	cyl(x, 0.16, 0, 0.64, 0.12, slate);
	cyl(x, 0.24, 0, 0.6, 0.05, x < 0 ? cyan : gold);
	cyl(x, 0.315, 0, 0.62, 0.11, ink);
	cyl(x, 0.38, 0, 0.52, 0.025, metal);
	cyl(x, 0.399, 0, 0.42, 0.02, ink);
	for (let j = -2; j <= 2; j++)
		box(x + j * 0.09, 0.14, 0.63 - j * j * 0.006, 0.045, 0.06, 0.02, white);
}
for (let [y, r, h, c] of [
	[0.09, 0.92, 0.18, ink],
	[0.235, 0.78, 0.14, metal],
	[0.34, 0.73, 0.08, ink],
	[0.41, 0.7, 0.07, gold],
	[0.52, 0.73, 0.15, orange],
	[0.635, 0.58, 0.09, slate],
])
	cyl(-3.13, y, 0, r, h, c);
box(-3.13, 0.77, 0, 0.85, 0.58, 0.78, slate, 0.08);
for (let x of [-4.6, 4.6])
	for (let z of [-2.4, -3.75]) {
		box(x, 0.51, z, 1.29, 1, 1.25, slate, 0.07);
		box(x, 0.92, z, 1.32, 0.08, 1.28, ink);
		for (let a of [-0.5, 0.5])
			box(x + a, 0.49, z + 0.63, 0.09, 0.92, 0.06, metal);
		box(x, 0.73, z + 0.64, 0.35, 0.05, 0.04, gold);
	}
cyl(3.21, 0.1, -0.96, 0.81, 0.2, ink);
cyl(3.21, 0.22, -0.96, 0.65, 0.065, metal);
box(3.21, 1, -0.96, 0.39, 1.6, 0.38, slate);
box(3.21, 0.78, -0.766, 0.05, 0.85, 0.04, cyan);
cyl(3.21, 1.66, -0.91, 0.145, 0.32, ink, "z");
save("bay");
function joint(x, r, d) {
	cyl(x, 0, 0, r, d, ink, "z", 0.035);
	for (let f of [-1, 1]) {
		cyl(x, 0, f * d * 0.5, r * 0.84, 0.085, metal, "z");
		cyl(x, 0, f * (d * 0.5 + 0.049), r * 0.69, 0.046, ink, "z");
		cyl(x, 0, f * (d * 0.5 + 0.078), r * 0.46, 0.038, orange, "z");
		cyl(x, 0, f * (d * 0.5 + 0.098), r * 0.24, 0.025, slate, "z");
		for (let i = 0; i < 6; i++)
			cyl(
				x + r * 0.76 * Math.cos((i * Math.PI) / 3),
				r * 0.76 * Math.sin((i * Math.PI) / 3),
				f * (d * 0.5 + 0.05),
				0.023,
				0.022,
				ink,
				"z",
			);
	}
}
for (let [name, l, r, d] of [
	["upper", 2.24, 0.49, 0.82],
	["lower", 2.43, 0.37, 0.71],
]) {
	box(l * 0.5, 0, 0, l - 0.32, r * 1.35, d * 0.72, orange, 0.087);
	for (let f of [-1, 1]) {
		box(l * 0.5, 0, f * d * 0.364, l - 0.75, r * 0.79, 0.036, ink, 0.016);
		box(l * 0.5, 0, f * d * 0.4, l - 0.9, r * 0.54, 0.043, slate);
		for (let i = 0; i < 4; i++)
			box(
				0.63 + i * 0.115,
				0,
				f * d * 0.437,
				0.06,
				r * 0.31,
				0.028,
				i == 0 ? gold : metal,
			);
		box(l - 0.87, 0, f * d * 0.437, 0.58, 0.038, 0.025, white);
	}
	cyl(l * 0.47, r * 0.82, 0, 0.057, l * 0.62, metal, "x");
	cyl(l * 0.36, r * 0.82, 0, 0.105, l * 0.34, ink, "x");
	joint(0, r, d);
	save(name);
}
joint(0, 0.274, 0.51);
box(0, -0.284, 0, 0.97, 0.15, 0.35, slate, 0.04);
box(0, -0.342, 0, 0.62, 0.064, 0.42, ink);
box(0, -0.28, 0.19, 0.3, 0.04, 0.025, cyan);
save("hand");
box(0, -0.461, 0, 0.092, 0.35, 0.27, orange, 0.03);
box(0, -0.606, 0, 0.12, 0.13, 0.31, ink);
save("finger");
cyl(0, 0, 0, 0.31, 0.52, cyan);
for (let f of [-1, 1]) {
	cyl(0, f * 0.302, 0, 0.364, 0.105, ink);
	cyl(0, f * 0.34, 0, 0.35, 0.038, metal);
	cyl(0, f * 0.245, 0, 0.32, 0.03, ice);
}
for (let i = 0; i < 6; i++)
	cyl(
		0.32 * Math.cos((i * Math.PI) / 3),
		0,
		0.32 * Math.sin((i * Math.PI) / 3),
		0.028,
		0.53,
		slate,
	);
save("cell");
box(0, 0, -0.15, 3.34, 2.34, 0.28, slate, 0.07);
box(0, 0, -0.038, 3.21, 2.21, 0.064, ink, 0.027);
for (let x of [-1.6, 1.6])
	for (let y of [-1.08, 1.08]) cyl(x, y, -0.007, 0.035, 0.02, metal, "z");
save("bezel");
quad(
	...[
		[-1.53, -1.02, 0, 1],
		[1.53, -1.02, 1, 1],
		[1.53, 1.02, 1, 0],
		[-1.53, 1.02, 0, 0],
	].map(([x, y, u, t]) => v([x, y, 0.004], [0, 0, 1], "ffffff", [u, t])),
);
save("screen");
box(0, 0, 0, 1.48, 0.094, 0.12, cyan);
save("strip");
