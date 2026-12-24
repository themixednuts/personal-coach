<script lang="ts">
	/**
	 * Meat cut open to show where a thermometer's tip is: a chicken thigh with its bone, a patty
	 * checked from the side, a roast. `at` is how far in the tip is. `degrees` is what the middle
	 * has reached, shown on the thermometer; without it the thermometer only says whether the spot is right, never that the meat is done.
	 */
	import { blend, clamp, lerp, noise } from '#lib/lessons/geometry.js';
	import { spot, type Meat } from './model.js';

	let { meat, at, degrees = null, label }: { meat: Meat; at: number; degrees?: number | null; label: string } = $props();
	const uid = $props.id();

	const shape: Record<Meat, { outline: string; from: readonly [number, number]; to: readonly [number, number]; middle: readonly [number, number] }> = {
		poultry: {
			outline: 'M58 164C48 128 82 98 132 92C186 84 262 86 298 118C322 142 312 184 268 194C206 206 74 208 58 164Z',
			from: [100, 96],
			to: [206, 146],
			middle: [168, 128]
		},
		ground: {
			outline: 'M124 150C122 124 140 113 164 112C208 108 262 108 304 112C330 113 346 126 344 152C346 178 332 188 306 189C260 192 208 192 162 189C138 188 122 176 124 150Z',
			from: [130, 151],
			to: [334, 151],
			middle: [234, 151]
		},
		whole: {
			outline: 'M62 150C58 98 100 72 160 68C224 62 292 78 306 126C316 170 286 200 224 204C160 210 70 212 62 150Z',
			from: [148, 72],
			to: [214, 196],
			middle: [184, 138]
		}
	};
	const m = $derived(shape[meat]);
	const tip = $derived([lerp(m.from[0], m.to[0], at), lerp(m.from[1], m.to[1], at)] as const);
	const way = $derived.by(() => {
		const [dx, dy] = [m.to[0] - m.from[0], m.to[1] - m.from[1]];
		const size = Math.hypot(dx, dy);
		return [dx / size, dy / size] as const;
	});
	/** The head stays outside, so it slides in with the tip. */
	const reach = $derived({ poultry: 118, ground: 150, whole: 140 }[meat]);
	const good = $derived(at >= spot[meat][0] && at <= spot[meat][1]);
	const head = $derived({ x: clamp(tip[0] - way[0] * reach - 48, 6, 250), y: clamp(tip[1] - way[1] * reach - 26, 6, 190) });
	const neck = $derived([head.x + 48, head.y + 26]);

	/** The middle as it cooks. Ground meat can look done long before it is. */
	const inside = $derived.by(() => {
		const f = degrees ?? 118;
		const t = (from: number, to: number) => clamp((f - from) / (to - from));
		if (meat === 'poultry') return blend(['#e2917f', '#ecc0a8', '#f3dfc8'], t(105, 168));
		if (meat === 'ground') return blend(['#b9473c', '#a75a45', '#8a6047', '#86604a'], t(105, 158));
		return blend(['#a82f35', '#c65a58', '#d98a80', '#b48a76'], t(105, 176));
	});
	const outer = $derived({ poultry: '#f2dec6', ground: '#7a5039', whole: '#9b7058' }[meat]);
	const crust = $derived({ poultry: '#d08a3e', ground: '#5d3a26', whole: '#5a3524' }[meat]);
	const crumbs = Array.from({ length: 60 }, (_, i) => ({ x: 134 + noise(i * 3) * 202, y: 116 + noise(i * 7 + 1) * 70, r: 1.6 + noise(i * 11) * 2.8 }));
	const grain = Array.from({ length: 13 }, (_, i) => ({ x: 88 + i * 17, y: 104 + noise(i * 5) * 20, l: 34 + noise(i * 9) * 34 }));
</script>

<svg viewBox="0 0 360 250" role="img" aria-label={label}>
	<defs>
		<radialGradient id="{uid}in" gradientUnits="userSpaceOnUse" cx={m.middle[0]} cy={m.middle[1]} r={meat === 'ground' ? 104 : 116} gradientTransform="translate({m.middle[0]} {m.middle[1]}) scale(1 {meat === 'ground' ? 0.38 : 0.56}) translate({-m.middle[0]} {-m.middle[1]})">
			<stop offset=".25" stop-color={inside} /><stop offset="1" stop-color={outer} />
		</radialGradient>
		<clipPath id="{uid}meat"><path d={m.outline} /></clipPath>
		<linearGradient id="{uid}steel" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#eef1f6" /><stop offset="1" stop-color="#9aa1ad" /></linearGradient>
		<filter id="{uid}soft" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="5" /></filter>
	</defs>
	<rect x="0" y="204" width="360" height="46" fill="#d9ab78" /><rect x="0" y="204" width="360" height="3" fill="#ecc797" />
	<ellipse cx={m.middle[0]} cy="208" rx={meat === 'ground' ? 112 : 136} ry="9" fill="#5b3512" opacity=".4" filter="url(#{uid}soft)" />

	<g transform={meat === 'ground' ? 'translate(0 13)' : undefined}>
		<path d={m.outline} fill="url(#{uid}in)" />
		<g clip-path="url(#{uid}meat)">
			{#if meat === 'ground'}
				{#each crumbs as c, i (i)}<circle cx={c.x} cy={c.y} r={c.r} fill={i % 2 ? '#fff' : '#3a1d12'} opacity=".1" />{/each}
			{:else}
				{#each grain as g, i (i)}<path d="M{g.x} {g.y}q9 {g.l / 2} 2 {g.l}" class="grain" />{/each}
			{/if}
			{#if meat === 'whole'}
				<path d="M66 118C110 84 214 66 304 112" class="fat" /><path d="M246 104C256 126 250 150 266 172" class="gristle" />
			{/if}
			<path d={m.outline} fill="none" stroke={crust} stroke-width={meat === 'poultry' ? 9 : 12} />
			{#if meat === 'poultry'}<path d="M58 164C48 128 82 98 132 92C186 84 262 86 298 118" fill="none" stroke="#e7a64f" stroke-width="15" />{/if}
		</g>
		{#if meat === 'poultry'}
			<!-- The bone, cut across -->
			<ellipse cx="226" cy="152" rx="25" ry="21" fill="#f6eddc" stroke="#cbb490" stroke-width="2.5" /><ellipse cx="226" cy="152" rx="13" ry="10.5" fill="#a9574a" />
			<text x="226" y="190" class="tag">Bone</text>
		{/if}

		<!-- The probe: its tip is where it reads -->
		<path d="M{neck[0]} {neck[1]}L{tip[0]} {tip[1]}" stroke="#4b5059" stroke-width="7" stroke-linecap="round" />
		<path d="M{neck[0]} {neck[1]}L{tip[0]} {tip[1]}" stroke="url(#{uid}steel)" stroke-width="4.6" stroke-linecap="round" />
		<circle cx={tip[0]} cy={tip[1]} r="11" fill="none" stroke="#fff" stroke-width="5" opacity=".9" /><circle cx={tip[0]} cy={tip[1]} r="11" fill="none" stroke="#16171b" stroke-width="2.4" />
		<circle cx={tip[0]} cy={tip[1]} r="4" fill="#16171b" />
		<g transform="translate({head.x} {head.y})">
			<rect width="96" height="50" rx="13" fill="#2c2e35" /><rect x="7" y="7" width="82" height="36" rx="7" fill="#d5e5cd" />
			{#if degrees === null}<text x="48" y="33" class="lcd">{good ? 'Here' : '– –'}</text>
			{:else}<text x="48" y="33" class="lcd">{degrees} °F</text>{/if}
		</g>
	</g>
</svg>

<style>
	svg {
		width: 100%;
		height: auto;
		overflow: hidden;
	}
	.grain {
		fill: none;
		stroke: #5b1d18;
		stroke-width: 1.6;
		opacity: 0.14;
	}
	.fat {
		fill: none;
		stroke: #f3e3c6;
		stroke-width: 9;
		opacity: 0.85;
	}
	.gristle {
		fill: none;
		stroke: #f3e3c6;
		stroke-width: 3.5;
		stroke-linecap: round;
		opacity: 0.75;
	}
	.tag {
		fill: #3b2419;
		font-size: 13px;
		font-weight: 700;
		text-anchor: middle;
	}
	.lcd {
		fill: #16171b;
		font-size: 21px;
		font-weight: 700;
		text-anchor: middle;
		font-variant-numeric: tabular-nums;
	}
</style>
