/**
 * The drawing kit behind the lesson pictures: one camera for every scene, so a pan, a pot and an
 * onion look like they stand on the same worktop. Everything is plain math to SVG paths, which
 * the server can draw too.
 *
 * World axes: x runs right and towards you, y runs right and away, z is up.
 */
export type Vec3 = readonly [x: number, y: number, z: number];
export type Vec2 = readonly [x: number, y: number];

export const clamp = (v: number, low = 0, high = 1) => Math.min(high, Math.max(low, v));
export const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
/** How far `v` is through `from..to`, eased at both ends, held at 0 and 1 outside. */
export const ramp = (v: number, from: number, to: number) => {
	const t = clamp((v - from) / (to - from));
	return t * t * (3 - 2 * t);
};

/** A repeatable "random" number in 0..1: the same picture on the server and in the browser. */
export const noise = (seed: number) => {
	const x = Math.sin(seed * 127.1 + 311.7) * 43758.5453;
	return x - Math.floor(x);
};

export type Camera = (point: Vec3) => Vec2;

/** Looks down at `tilt` degrees, turned by `turn`, with the world's origin at `at`. */
export function camera(options: { tilt: number; turn: number; scale: number; at: Vec2 }): Camera {
	const tilt = (options.tilt * Math.PI) / 180;
	const turn = (options.turn * Math.PI) / 180;
	const [sinTilt, cosTilt] = [Math.sin(tilt), Math.cos(tilt)];
	const [sinTurn, cosTurn] = [Math.sin(turn), Math.cos(turn)];
	return ([x, y, z]) => {
		const across = x * cosTurn + y * sinTurn;
		const away = -x * sinTurn + y * cosTurn;
		return [
			options.at[0] + across * options.scale,
			options.at[1] - (away * sinTilt + z * cosTilt) * options.scale
		];
	};
}

/** A tenth of a pixel is as fine as a picture needs. */
export const round = (n: number) => Math.round(n * 10) / 10;

/** Points as an SVG path. */
export const path = (points: readonly Vec2[], close = true) =>
	points.length
		? `M${points.map(([x, y]) => `${round(x)} ${round(y)}`).join('L')}${close ? 'Z' : ''}`
		: '';

/** The outline of a convex solid is the convex hull of its projected points. */
export function hull(points: readonly Vec2[]): Vec2[] {
	const sorted = [...points].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
	const cross = (o: Vec2, a: Vec2, b: Vec2) =>
		(a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
	const half = (list: readonly Vec2[]) => {
		const out: Vec2[] = [];
		for (const p of list) {
			while (out.length > 1 && cross(out[out.length - 2], out[out.length - 1], p) <= 0) out.pop();
			out.push(p);
		}
		out.pop();
		return out;
	};
	return [...half(sorted), ...half(sorted.reverse())];
}

/** Where a solid's own three axes point in the world. */
export type Axes = readonly [Vec3, Vec3, Vec3];

/** Turns a solid the short way round from one pose to another. */
export function turnBetween(from: Axes, to: Axes, t: number): Axes {
	if (t <= 0) return from;
	if (t >= 1) return to;
	// The rotation that takes `from` to `to`, as an axis and an angle.
	const m = [0, 1, 2].map((r) =>
		[0, 1, 2].map((c) => [0, 1, 2].reduce((sum, k) => sum + to[k][r] * from[k][c], 0))
	);
	const angle = Math.acos(clamp((m[0][0] + m[1][1] + m[2][2] - 1) / 2, -1, 1));
	const raw = [m[2][1] - m[1][2], m[0][2] - m[2][0], m[1][0] - m[0][1]];
	const size = Math.hypot(...raw) || 1;
	const [x, y, z] = raw.map((n) => n / size);
	const [c, s] = [Math.cos(angle * t), Math.sin(angle * t)];
	const spin = ([a, b, d]: Vec3): Vec3 => {
		const along = (x * a + y * b + z * d) * (1 - c);
		return [
			a * c + (y * d - z * b) * s + x * along,
			b * c + (z * a - x * d) * s + y * along,
			d * c + (x * b - y * a) * s + z * along
		];
	};
	return [spin(from[0]), spin(from[1]), spin(from[2])];
}

/** The three faces of a box that this camera sees: its top, the side facing right and the left. */
export function box(view: Camera, corner: Vec3, size: Vec3) {
	const [x, y, z] = corner;
	const [w, d, h] = size;
	const p = (i: number, j: number, k: number) => view([x + i * w, y + j * d, z + k * h]);
	return {
		top: path([p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)]),
		right: path([p(1, 0, 0), p(1, 1, 0), p(1, 1, 1), p(1, 0, 1)]),
		left: path([p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1)])
	};
}

/**
 * The faces of a turned box that this camera sees. `corner(i, j, k)` gives its corners, i, j and k
 * each 0 or 1; `side` is 0, 1 or 2 for the axis a face looks along.
 */
export function solid(view: Camera, corner: (i: number, j: number, k: number) => Vec3) {
	const at = (i: number, j: number, k: number) => view(corner(i, j, k));
	const faces = [
		[0, at(1, 0, 0), at(1, 1, 0), at(1, 1, 1), at(1, 0, 1)],
		[0, at(0, 1, 0), at(0, 0, 0), at(0, 0, 1), at(0, 1, 1)],
		[1, at(0, 0, 0), at(1, 0, 0), at(1, 0, 1), at(0, 0, 1)],
		[1, at(1, 1, 0), at(0, 1, 0), at(0, 1, 1), at(1, 1, 1)],
		[2, at(0, 0, 1), at(1, 0, 1), at(1, 1, 1), at(0, 1, 1)],
		[2, at(0, 1, 0), at(1, 1, 0), at(1, 0, 0), at(0, 0, 0)]
	] as const;
	return faces.flatMap(([side, a, b, c, d]) => {
		// Counterclockwise from outside, so on screen (y down) a face towards us has this sign.
		const area = (c[0] - a[0]) * (d[1] - b[1]) - (d[0] - b[0]) * (c[1] - a[1]);
		return area < -0.01 ? [{ side, d: path([a, b, c, d]) }] : [];
	});
}

type Rgb = readonly [number, number, number];
const rgb = (hex: string): Rgb => [
	parseInt(hex.slice(1, 3), 16),
	parseInt(hex.slice(3, 5), 16),
	parseInt(hex.slice(5, 7), 16)
];

/** The color at `t` along evenly spaced `stops`. */
export function blend(stops: readonly string[], t: number) {
	const at = clamp(t) * (stops.length - 1);
	const i = Math.min(stops.length - 2, Math.floor(at));
	const [a, b] = [rgb(stops[i]), rgb(stops[i + 1])];
	return `#${a
		.map((v, c) =>
			Math.round(lerp(v, b[c], at - i))
				.toString(16)
				.padStart(2, '0')
		)
		.join('')}`;
}

/** Raw to golden to burnt: a cut surface in a hot pan. 0.5 is golden, 1 is black. */
export const browning = (base: string, amount: number) =>
	blend([base, '#e2b36b', '#b8702c', '#6b3716', '#23150f'], amount);
