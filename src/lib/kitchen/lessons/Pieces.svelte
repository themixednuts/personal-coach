<script lang="ts">
	/**
	 * The same onion cut two ways, after the same `time` on the same heat: pieces of one size
	 * brown together, mixed sizes don't.
	 */
	import { box, browning, camera, clamp, noise, type Vec3 } from '#lib/lessons/geometry.js';
	import { pieceBrown } from './model.js';

	let { time, label }: { time: number; label: string } = $props();
	const uid = $props.id();

	type Piece = { at: readonly [x: number, y: number]; size: number; turn: number };
	/** Fills the pan with pieces that don't touch, biggest first. */
	function scatter(sizes: readonly number[], seed: number): Piece[] {
		const placed: Piece[] = [];
		for (const size of [...sizes].sort((a, b) => b - a)) {
			for (let i = 0; i < 400; i++) {
				const angle = noise(seed + i * 3 + size) * Math.PI * 2;
				const r = Math.sqrt(noise(seed + i * 5 + 1)) * (60 - size * 0.55);
				const at = [Math.cos(angle) * r, Math.sin(angle) * r] as const;
				if (placed.every((p) => Math.hypot(p.at[0] - at[0], p.at[1] - at[1]) > (p.size + size) * 0.66)) {
					placed.push({ at, size, turn: noise(seed + i) });
					break;
				}
			}
		}
		return placed.sort((a, b) => b.at[1] - a.at[1]);
	}
	const pans = [
		{ name: 'Even', x: 91, pieces: scatter(Array.from({ length: 19 }, () => 12), 3) },
		{ name: 'Uneven', x: 269, pieces: scatter([31, 27, 24, 6, 5, 7, 5, 6, 5, 7, 6, 5, 12, 6, 5, 7], 11) }
	];

	/** A cube standing in the pan, turned a little, with a darker foot where it meets the heat. */
	function cube(piece: Piece, x: number) {
		const view = camera({ tilt: 52, turn: 18 + piece.turn * 48, scale: 1, at: [x + piece.at[0], 98 - piece.at[1] * 0.72] });
		const s = piece.size;
		const corner: Vec3 = [-s / 2, -s / 2, 0];
		return { ...box(view, corner, [s, s, s * 0.8]), brown: pieceBrown(time, s) };
	}
</script>

<svg viewBox="0 0 360 214" role="img" aria-label={label}>
	<defs>
		<radialGradient id="{uid}floor" cx=".42" cy=".34" r=".8"><stop offset="0" stop-color="#5a5d65" /><stop offset=".6" stop-color="#3c3e45" /><stop offset="1" stop-color="#2b2d33" /></radialGradient>
	</defs>
	{#each pans as pan (pan.name)}
		<ellipse cx={pan.x} cy="112" rx="86" ry="62" class="shadow" />
		<ellipse cx={pan.x} cy="103" rx="84" ry="63" fill="#1d1e22" />
		<ellipse cx={pan.x} cy="96" rx="84" ry="63" class="rim" />
		<ellipse cx={pan.x} cy="97" rx="80" ry="59" fill="#1f2025" />
		<ellipse cx={pan.x} cy="101" rx="72" ry="51" fill="url(#{uid}floor)" />
		<ellipse cx={pan.x} cy="101" rx="70" ry="49" fill="#e9b63d" opacity=".32" />
		{#each pan.pieces as piece, i (i)}
			{@const c = cube(piece, pan.x)}
			<path d={c.left} fill={browning('#e4d9b2', clamp(c.brown * 1.12))} />
			<path d={c.right} fill={browning('#cfc196', clamp(c.brown * 1.16))} />
			<path d={c.top} fill={browning('#fdf9ea', clamp(c.brown * 0.94))} />
		{/each}
		<text x={pan.x} y="198" class="name">{pan.name}</text>
	{/each}
</svg>

<style>
	svg {
		width: 100%;
		height: auto;
		overflow: hidden;
	}
	.shadow {
		fill: light-dark(rgba(20, 60, 30, 0.14), rgba(0, 0, 0, 0.4));
	}
	.rim {
		fill: light-dark(#6d7079, #7d808a);
	}
	.name {
		fill: var(--ink);
		font-size: 15px;
		font-weight: 600;
		text-anchor: middle;
	}
</style>
