<script lang="ts">
	/**
	 * A squared-off potato becomes slices, a stack, sticks and cubes. The three sizes are drawn to
	 * scale with each other; the thin one starts from a smaller block.
	 */
	import { box, camera, clamp, lerp, path, ramp, solid, type Vec2, type Vec3 } from '#lib/lessons/geometry.js';
	import Knife from './Knife.svelte';
	import { cutStages, type CubeSize } from './model.js';

	let { size, at, label }: { size: CubeSize; at: number; label: string } = $props();
	const uid = $props.id();

	const inch = 50;
	const cuts = { eighth: { width: 1 / 8, across: 7, long: 14 }, quarter: { width: 1 / 4, across: 5, long: 8 }, threeQuarter: { width: 3 / 4, across: 2, long: 3 } };
	const n = $derived(cuts[size].across);
	const m = $derived(cuts[size].long);
	const w = $derived(cuts[size].width * inch);
	const [side, long] = $derived([n * w, m * w]);
	/** The thin one is looked at from closer by. The knife keeps its size. */
	const zoom = $derived(size === 'eighth' ? 1.75 : 1.28);
	const view = $derived(camera({ tilt: 36, turn: 32, scale: zoom, at: [172, 158] }));
	const board = $derived(box(camera({ tilt: 36, turn: 32, scale: 1.12, at: [176, 160] }), [-150, -122, -10], [306, 236, 10]));

	const slicing = $derived(clamp((at - cutStages.slices) / (cutStages.stack - 0.03 - cutStages.slices)));
	const stacking = $derived(clamp((at - cutStages.stack) / (cutStages.sticks - 0.02 - cutStages.stack)));
	const sticking = $derived(clamp((at - cutStages.sticks) / (cutStages.cubes - 0.03 - cutStages.sticks)));
	const cubing = $derived(clamp((at - cutStages.cubes) / (0.97 - cutStages.cubes)));

	/** How many of `count` cuts are through, and how far the next one is. */
	const progress = (t: number, count: number) => ({ done: Math.min(count, Math.floor(t * count + 1e-6)), part: (t * count) % 1 });
	const a = $derived(progress(slicing, n - 1));
	const b = $derived(progress(sticking, n - 1));
	const c = $derived(progress(cubing, m - 1));
	const gap = $derived(size === 'eighth' ? 0.9 : size === 'quarter' ? 1.8 : 6);
	/** What `done` cuts make of `count` widths: the block that is left, then the pieces cut off it. */
	const strips = (count: number, done: number) => [
		{ from: 0, wide: count - done, off: 0 },
		...Array.from({ length: done }, (_, i) => ({ from: count - done + i, wide: 1, off: gap * (i + 1) }))
	];

	type Piece = { depth: number; faces: ReturnType<typeof solid> };
	const pieces = $derived.by(() => {
		const out: Piece[] = [];
		const add = (corner: (i: number, j: number, k: number) => Vec3) => {
			const [x, y, z] = corner(0.5, 0.5, 0.5);
			out.push({ depth: x * 0.43 - y * 0.69 + z * 0.59, faces: solid(view, corner) });
		};
		const [x0, y0] = [-long / 2, -side / 2];
		if (stacking < 1) {
			for (const { from, wide, off } of strips(n, a.done)) {
				// The last one cut falls first, and the others land on it.
				const own = ramp(stacking * (n + 1.4) - (n - 1 - from), 0, 2.2);
				const angle = (own * Math.PI) / 2;
				const y = lerp(y0 + from * w + off, y0, own);
				const z = lerp(0, (n - from) * w, own) + Math.sin(own * Math.PI) * w;
				add((i, u, k) => [x0 + i * long, y + u * wide * w * Math.cos(angle) + k * side * Math.sin(angle), z - u * wide * w * Math.sin(angle) + k * side * Math.cos(angle)]);
			}
		} else {
			const [across, along] = [strips(n, b.done), strips(m, c.done)];
			along.forEach((x, i) =>
				across.forEach((y, j) => {
					for (let k = 0; k < n; k++) {
						// Only the outside shows.
						if (i < along.length - 1 && j > 0 && k < n - 1) continue;
						add((p, q, r) => [x0 + x.off + (x.from + p * x.wide) * w, y0 + y.off + (y.from + q * y.wide) * w, (k + r) * w]);
					}
				})
			);
		}
		return out.sort((p, q) => p.depth - q.depth);
	});

	/** Down through the food, then up and on to the next cut. */
	const height = (part: number) => (part < 0.7 ? lerp(side + 14, 0, ramp(part, 0.1, 0.7)) : lerp(0, side + 14, ramp(part, 0.7, 1)));
	const knife = $derived.by(() => {
		if (slicing > 0 && slicing < 1) {
			const y = side / 2 - (a.done + 1) * w + gap / 2;
			return (along: number, up: number, off: number): Vec2 => view([along / zoom - long / 2 - 14, y + off, height(a.part) + up / zoom]);
		}
		if (sticking > 0 && sticking < 1) {
			const y = side / 2 - (b.done + 1) * w + gap / 2;
			return (along: number, up: number, off: number): Vec2 => view([along / zoom - long / 2 - 14, y + off, height(b.part) + up / zoom]);
		}
		if (cubing > 0 && cubing < 1) {
			const x = long / 2 - (c.done + 1) * w + gap / 2;
			return (along: number, up: number, off: number): Vec2 => view([x + off, side / 2 + 14 - along / zoom, height(c.part) + up / zoom]);
		}
		return null;
	});
	const color = ['#dcbf74', '#eed795', '#fbefc0'];
</script>

<svg viewBox="0 0 360 250" role="img" aria-label={label}>
	<defs>
		<linearGradient id="{uid}wood" x1="0" x2="1" y2=".5"><stop offset="0" stop-color="#e3b98a" /><stop offset="1" stop-color="#cf9d68" /></linearGradient>
		<filter id="{uid}soft" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="4" /></filter>
	</defs>
	<path d={board.left} fill="#a87443" /><path d={board.right} fill="#8f5f34" /><path d={board.top} fill="url(#{uid}wood)" />
	<path d={path([view([-long / 2 - 6, -side / 2 - 10, 0]), view([long / 2 + 4, -side / 2 - 10, 0]), view([long / 2 + 4, side / 2, 0]), view([-long / 2 - 6, side / 2, 0])])} fill="#5b3512" opacity=".34" filter="url(#{uid}soft)" />
	{#each pieces as piece, i (i)}
		{#each piece.faces as face, f (f)}<path d={face.d} fill={color[face.side]} class="edge" class:thin={size === 'eighth'} />{/each}
	{/each}
	{#if knife}<Knife place={knife} />{/if}
</svg>

<style>
	svg {
		width: 100%;
		height: auto;
		overflow: hidden;
	}
	.edge {
		stroke: #b8954a;
		stroke-width: 0.9;
		stroke-linejoin: round;
	}
	.thin {
		stroke-width: 0.6;
	}
</style>
