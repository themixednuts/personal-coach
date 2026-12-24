<script lang="ts">
	/**
	 * Cut vegetables in a skillet: chopped onion going soft, then brown, or a mix for a stir-fry
	 * that jumps while it is tossed.
	 */
	import { blend, box, browning, camera, clamp, lerp, noise } from '#lib/lessons/geometry.js';
	import Pan from './Pan.svelte';

	let {
		heat,
		kind = 'onion',
		soft = 0,
		brown = 0,
		toss = 0,
		time = 0,
		label
	}: {
		/** The flame, 0 to 1. */
		heat: number;
		kind?: 'onion' | 'mix';
		soft?: number;
		brown?: number;
		toss?: number;
		time?: number;
		label: string;
	} = $props();

	type Piece = { x: number; y: number; w: number; d: number; h: number; turn: number; color: string; quick: number };
	function scatter(n: number, seed: number, make: (i: number) => Pick<Piece, 'w' | 'd' | 'h' | 'color'>): Piece[] {
		const placed: Piece[] = [];
		for (let i = 0; i < n; i++) {
			const piece = make(i);
			for (let go = 0; go < 60; go++) {
				const angle = noise(seed + i * 17 + go * 3) * Math.PI * 2;
				const r = Math.sqrt(noise(seed + i * 11 + go * 7)) * 80;
				const [x, y] = [Math.cos(angle) * r, Math.sin(angle) * r];
				if (go < 59 && placed.some((p) => Math.hypot(p.x - x, p.y - y) < (piece.w + p.w) * 0.6)) continue;
				placed.push({ ...piece, x, y, turn: noise(seed + i) * 80 - 40, quick: noise(seed + i * 5) });
				break;
			}
		}
		// Far ones first, so near ones cover them.
		return placed.sort((a, b) => b.y - a.y);
	}
	const onions = scatter(46, 5, (i) => {
		const size = 15 + noise(i * 3) * 3;
		return { w: size, d: size * 0.86, h: 7 + noise(i * 7) * 2, color: '#fdfbf0' };
	});
	const mix = scatter(34, 9, (i) => {
		const strip = i % 3 !== 2;
		return { w: strip ? 30 : 17, d: strip ? 7 : 15, h: strip ? 6 : 9, color: ['#e2572f', '#4c9a3f', '#f0b429'][i % 3] };
	});

	const drawn = $derived(
		(kind === 'mix' ? mix : onions).map((p) => {
			const up = toss * Math.max(0, Math.sin(time * 5 + p.quick * 20)) * (10 + p.quick * 26);
			const view = camera({ tilt: 37, turn: p.turn + up, scale: 1, at: [170 + p.x, 111 - p.y * 0.6 - up] });
			const h = p.h * (1 - 0.35 * soft);
			// The sides near the pan brown first; the top follows only as the middle cooks.
			const done = brown * (0.8 + p.quick * 0.4);
			const flesh = kind === 'mix' ? p.color : blend([p.color, '#fbf6da', '#f6efc6'], soft);
			const shade = (of: number) => blend([flesh, '#4a3a1c'], of);
			const at = (amount: number, of: number) => (kind === 'mix' ? blend([shade(of), '#2a1a0c'], amount * 0.35) : browning(shade(of), clamp(amount)));
			return { ...box(view, [-p.w / 2, -p.d / 2, 0], [p.w, p.d, h]), up, x: p.x, y: p.y, fill: [at(done * lerp(0.3, 0.86, soft), 0), at(done * 1.12, 0.14), at(done * 1.2, 0.24)] };
		})
	);
	const clear = $derived(kind === 'onion' ? 1 - 0.26 * soft * (1 - clamp(brown * 1.6)) : 1);
</script>

<Pan {heat} {time} {label}>
	{#each drawn as p, i (i)}
		{#if p.up < 4}<ellipse cx={170 + p.x + 1} cy={113 - p.y * 0.6} rx="10" ry="5" fill="#000" opacity=".22" />{/if}
	{/each}
	{#each drawn as p, i (i)}
		<g opacity={clear}><path d={p.left} fill={p.fill[1]} /><path d={p.right} fill={p.fill[2]} /><path d={p.top} fill={p.fill[0]} /></g>
	{/each}
</Pan>
