<script lang="ts">
	/**
	 * Dicing half an onion, drawn from real geometry: a half ellipsoid on a board, a knife that
	 * rocks on its tip, and pieces that are exactly the cells between the cuts. `at` scrubs from
	 * the whole half (0) to a pile of dice and the root end (1).
	 */
	import { camera, clamp, hull, lerp, noise, path, ramp, box, type Vec2, type Vec3 } from './geometry.js';
	import { crosswise, lengthwise, turnAt } from './model.js';

	let { at, label }: { at: number; label: string } = $props();
	const uid = $props.id();

	const view = camera({ tilt: 36, turn: 32, scale: 1.55, at: [128, 140] });
	// Half an onion: long axis x from the root (-) to the cut stem end (+).
	const [A, B, H] = [62, 53, 46];
	const stem = 50;
	/** Cuts stop here, short of the root. */
	const keep = -40;
	const dome = (x: number, y: number) => H * Math.sqrt(Math.max(0, 1 - (x / A) ** 2 - (y / B) ** 2));
	const reach = (x: number) => B * Math.sqrt(Math.max(0, 1 - (x / A) ** 2));
	const steps = (from: number, to: number, n: number) => Array.from({ length: n + 1 }, (_, i) => lerp(from, to, i / n));

	/** The outline of the onion between these limits, and the faces the camera sees. */
	function solid(x0: number, x1: number, y0 = -B, y1 = B) {
		const points: Vec2[] = [];
		for (const x of steps(x0, x1, 14)) {
			const r = reach(x);
			const [from, to] = [Math.max(y0, -r), Math.min(y1, r)];
			if (from > to) continue;
			for (const y of steps(from, to, 14)) {
				points.push(view([x, y, dome(x, y)]), view([x, y, 0]));
			}
		}
		return path(hull(points));
	}
	/** The cut face at `x`, with the onion's rings. */
	function face(x: number, y0 = -B, y1 = B) {
		const r = reach(x);
		const [from, to] = [Math.max(y0, -r), Math.min(y1, r)];
		const edge = steps(from, to, 24).map((y) => view([x, y, dome(x, y)]));
		return path([...edge, view([x, to, 0]), view([x, from, 0])]);
	}
	const rings = (x: number) =>
		[0.84, 0.67, 0.5, 0.33].flatMap((s) => {
			const height = (y: number) => H * Math.sqrt(Math.max(0, s * s - (x / A) ** 2 * s - (y / B) ** 2));
			const r = B * Math.sqrt(Math.max(0, s * s - (x / A) ** 2 * s));
			return r > 3 ? [path(steps(-r, r, 22).map((y) => view([x, y, height(y)])), false)] : [];
		});

	/** Lines from root to stem over the skin side. */
	const meridians = steps(0.14, 0.86, 8).map((k) => {
		const angle = k * Math.PI;
		return steps(0.02, 0.98, 26).map((v) => {
			const x = lerp(-A, A, v);
			const r = Math.sqrt(Math.max(0, 1 - (x / A) ** 2));
			return [x, -B * r * Math.cos(angle), H * r * Math.sin(angle)] as Vec3;
		});
	});

	// ---- Where the knife is ----
	const cutY = steps(-B * 0.7, B * 0.7, lengthwise - 1).reverse();
	const cutX = steps(stem - 11, keep, crosswise - 1);
	const first = $derived(clamp(at / turnAt) * lengthwise);
	const second = $derived(clamp((at - turnAt - 0.03) / (0.985 - turnAt - 0.03)) * crosswise);
	const across = $derived(at > turnAt);
	const index = $derived(Math.min((across ? crosswise : lengthwise) - 1, Math.floor(across ? second : first)));
	const part = $derived((across ? second : first) - index);
	/** Down through the food in the first two thirds of a cut, then up and over to the next. */
	const down = $derived(ramp(part, 0.05, 0.62) - ramp(part, 0.8, 1) * 0.9);
	const shown = $derived(at > 0.02 && at < 0.985);
	const lean = $derived(lerp(across ? 0.52 : 0.4, 0, down));

	/** Finished cuts across: everything right of here has fallen into dice. */
	const fallen = $derived(across ? (second >= crosswise ? crosswise : index + (part > 0.62 ? 1 : 0)) : 0);
	const end = $derived(fallen ? cutX[fallen - 1] : stem);

	// The knife lies in the plane of its cut; `along` runs from the tip to the handle.
	const blade: readonly Vec2[] = [[0, 1], [14, 0.2], [44, 0], [112, 0], [116, 3], [116, 31], [70, 30], [34, 22], [10, 9]];
	const bevel: readonly Vec2[] = [[0, 1], [14, 0.2], [44, 0], [112, 0], [113, 5], [44, 5], [16, 5]];
	const handle: readonly Vec2[] = [[116, 10], [124, 9], [150, 6], [176, 6], [184, 11], [183, 23], [174, 27], [150, 25], [130, 29], [116, 31]];
	const placed = $derived((points: readonly Vec2[], side = 0) =>
		points.map(([along, up]) => {
			const [c, s] = [Math.cos(lean), Math.sin(lean)];
			const [run, z] = [along * c - up * s, along * s + up * c + 0.6];
			return view(across ? [cutX[index] + side, B + 22 - run, z] : [keep - 6 + run, cutY[index] + side, z]);
		})
	);

	/** The top line of a lengthwise cut, only where the edge has already been. */
	function kerf(y: number, i: number) {
		const line = steps(keep, end, 26).filter((x) => reach(x) > Math.abs(y));
		if (i > index && !across) return '';
		const passed = across || i < index || part > 0.8;
		const open = line.filter((x) => passed || dome(x, y) >= (x - keep + 6) * Math.tan(lean));
		return path(open.map((x) => view([x, y, dome(x, y)])), false);
	}
	const crossing = $derived(across && shown && part > 0.1 && part < 0.8);

	// ---- Dice ----
	const cellY = [-B, ...[...cutY].reverse(), B];
	type Die = { from: Vec3; to: Vec3; size: Vec3; slab: number; tone: number };
	const dice: Die[] = Array.from({ length: crosswise }, (_, slab) => {
		const x1 = slab ? cutX[slab - 1] : stem;
		const x0 = cutX[slab];
		return cellY.slice(0, -1).flatMap((y0, row) => {
			const y1 = cellY[row + 1];
			const height = dome((x0 + x1) / 2, clamp(0, y0, y1) || (y0 + y1) / 2);
			const layers = Math.max(1, Math.round(height / 14));
			return Array.from({ length: layers }, (_, k) => {
				const seed = slab * 97 + row * 13 + k * 5;
				const size: Vec3 = [x1 - x0 - 2.5, Math.min(13, y1 - y0) - 1.5, 10.5];
				const spread = 58 + noise(seed) * 60;
				return {
					from: [x0 + 1, y0 + 1, (height / layers) * k] as Vec3,
					to: [spread, -46 + noise(seed + 1) * 78, k && noise(seed + 2) > 0.52 ? 10 : 0] as Vec3,
					size,
					slab,
					tone: noise(seed + 3)
				};
			});
		});
	}).flat();
	const moving = $derived(
		dice
			.filter((d) => d.slab < fallen)
			.map((d) => {
				const t = d.slab < index || at >= 0.985 ? 1 : ramp(part, 0.62, 0.97);
				const hop = Math.sin(t * Math.PI) * 9;
				const corner: Vec3 = [lerp(d.from[0], d.to[0], t), lerp(d.from[1], d.to[1], t), lerp(d.from[2], d.to[2], t) + hop];
				return { ...d, corner, depth: -corner[0] * 0.53 + corner[1] * 0.85 - corner[2] * 0.7 };
			})
			.sort((a, b) => b.depth - a.depth)
	);
	const tones = [
		['#fdf9ea', '#e7dcb8', '#d3c494'],
		['#f8f4dc', '#dfd8ad', '#c9bf8b'],
		['#fbf6e6', '#e3d5b4', '#cdbb90']
	];

	const board = box(view, [-92, -76, -9], [232, 152, 9]);
	const bottom = $derived(path(hull(steps(0, 1, 40).map((k) => view([lerp(-A, Math.min(A, end + 6), k), -reach(lerp(-A, Math.min(A, end), k)) - 5, 0])).concat(steps(0, 1, 40).map((k) => view([lerp(-A, Math.min(A, end + 10), k), reach(lerp(-A, Math.min(A, end), k)), 0]))))));
</script>

{#snippet knife()}
	<g>
		<path d={path(placed(blade, 1.6))} fill="#7e848f" />
		<path d={path(placed(blade))} fill="url(#{uid}steel)" />
		<path d={path(placed(bevel))} fill="#f4f7fb" opacity=".85" />
		<path d={path(placed(handle, 5))} fill="#15161a" />
		<path d={path(placed(handle))} fill="#2c2e35" />
		{#each [132, 150, 168] as x (x)}
			{@const [c] = [placed([[x, 17]])[0]]}
			<circle cx={c[0]} cy={c[1]} r="2.6" fill="#b9bec8" />
		{/each}
	</g>
{/snippet}

{#snippet flesh(d: string)}
	<path {d} fill="url(#{uid}skin)" stroke="url(#{uid}skin)" stroke-width=".8" />
{/snippet}

{#snippet lines()}
	{#each meridians as m, i (i)}
		<path d={path(m.filter((p) => p[0] <= end).map(view), false)} class="vein" />
	{/each}
{/snippet}

<svg viewBox="0 0 360 250" role="img" aria-label={label}>
	<defs>
		<radialGradient id="{uid}skin" gradientUnits="userSpaceOnUse" cx="104" cy="78" r="128">
			<stop offset="0" stop-color="#fffdf3" /><stop offset=".42" stop-color="#f3efd0" /><stop offset=".8" stop-color="#d5d19a" /><stop offset="1" stop-color="#b5b277" />
		</radialGradient>
		<linearGradient id="{uid}steel" x1="0" y1="0" x2=".3" y2="1">
			<stop offset="0" stop-color="#b3b9c4" /><stop offset=".5" stop-color="#e3e7ee" /><stop offset="1" stop-color="#c3c9d3" />
		</linearGradient>
		<linearGradient id="{uid}wood" x1="0" x2="1" y2=".5">
			<stop offset="0" stop-color="#e3b98a" /><stop offset="1" stop-color="#cf9d68" />
		</linearGradient>
		<clipPath id="{uid}board"><path d={board.top} /></clipPath>
		<filter id="{uid}soft" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="3" /></filter>
	</defs>

	<path d={board.left} fill="#a87443" /><path d={board.right} fill="#8f5f34" /><path d={board.top} fill="url(#{uid}wood)" />
	<g clip-path="url(#{uid}board)" class="grain">
		{#each [-62, -44, -20, 2, 27, 41, 60] as y, i (y)}
			<path d={path(steps(-92, 140, 12).map((x) => view([x, y + Math.sin(x / 34 + i) * 3, 0])), false)} />
		{/each}
	</g>

	<path d={bottom} fill="#5b3512" opacity=".34" filter="url(#{uid}soft)" />

	<!-- The root end's little beard -->
	{#each [-9, -4, 1, 6, 11] as y (y)}
		<path d={path([view([-A + 2, y * 0.5, 6]), view([-A - 5, y * 0.8, 4]), view([-A - 11, y * 1.2, 1])], false)} class="root" />
	{/each}

	{#if !across && shown}
		{@const y = cutY[index]}
		{@render flesh(solid(-A, stem, y, B))}
		{@render lines()}
		{#each cutY as cut, i (i)}{#if cut > y}<path d={kerf(cut, i)} class="kerf" />{/if}{/each}
		{@render knife()}
		{@render flesh(solid(-A, stem, -B, y))}
		<path d={kerf(y, index)} class="kerf" />
		<g clip-path="url(#{uid}near)">{@render lines()}</g>
		<clipPath id="{uid}near"><path d={solid(-A, stem, -B, y)} /></clipPath>
	{:else}
		{@render flesh(solid(-A, end))}
		{@render lines()}
		{#if at > 0.02}{#each cutY as cut, i (i)}<path d={kerf(cut, i)} class="kerf" />{/each}{/if}
	{/if}

	<!-- The newest cut face -->
	{#if !crossing}
		<path d={face(end)} fill="#fffef6" stroke="#cfc890" stroke-width=".8" />
		{#each rings(end) as d, i (i)}<path {d} class="ring" />{/each}
		{#if at > 0.02}
			{#each cutY as cut, i (i)}
				{#if (across || i < index || (i === index && part > 0.62)) && reach(end) > Math.abs(cut)}
					<path d={path([view([end, cut, dome(end, cut)]), view([end, cut, 0])], false)} class="kerf" />
				{/if}
			{/each}
		{/if}
	{/if}

	{#each moving as d, i (i)}
		{@const b = box(view, d.corner, d.size)}
		{@const tone = tones[Math.floor(d.tone * 3)]}
		<path d={b.left} fill={tone[1]} /><path d={b.right} fill={tone[2]} /><path d={b.top} fill={tone[0]} />
	{/each}

	{#if across && shown}
		{@render knife()}
		{#if crossing}
			<!-- The slice coming off stands in front of the blade -->
			{@const x = cutX[index]}
			{@render flesh(solid(x, end))}
			<path d={face(end)} fill="#fffef6" stroke="#cfc890" stroke-width=".8" />
			{#each rings(end) as d, i (i)}<path {d} class="ring" />{/each}
			{#each cutY as cut, i (i)}
				{#if reach(end) > Math.abs(cut)}<path d={path([view([x, cut, dome(x, cut)]), view([end, cut, dome(end, cut)]), view([end, cut, 0])], false)} class="kerf" />{/if}
			{/each}
		{/if}
	{/if}
</svg>

<style>
	svg {
		width: 100%;
		height: auto;
		overflow: hidden;
	}
	.grain path {
		fill: none;
		stroke: #a9743f;
		stroke-width: 1.4;
		opacity: 0.35;
	}
	.vein {
		fill: none;
		stroke: #a9ab66;
		stroke-width: 1;
		opacity: 0.55;
	}
	.ring {
		fill: none;
		stroke: #c9c98d;
		stroke-width: 1.6;
	}
	.kerf {
		fill: none;
		stroke: #6d6a35;
		stroke-width: 1.7;
		stroke-linecap: round;
	}
	.root {
		fill: none;
		stroke: #a07a45;
		stroke-width: 1.8;
		stroke-linecap: round;
	}
</style>
