<script lang="ts">
	/**
	 * A skillet on a gas burner. `heat` drives the flame and, before the food goes in, the oil:
	 * a small pool, a thin film, a shimmer, then smoke. With `meat`, it shows a piece of chicken
	 * cooking, and `lift` raises its near edge to show the underside. Other food is drawn by whoever
	 * puts it in, around `middle`.
	 */
	import type { Snippet } from 'svelte';
	import { blend, browning, clamp, lerp, noise, ramp, round } from '#lib/lessons/geometry.js';

	type Meat = { brown: number; wet: number; grips: boolean; cooked: number; lift: number };
	let { heat, meat = null, time = 0, label, children }: { heat: number; meat?: Meat | null; time?: number; label: string; children?: Snippet } = $props();
	const uid = $props.id();

	const cx = 170;
	const cy = 106;
	const flat = 0.6;
	const ring = (r: number, y = cy) => ({ cx, cy: y, rx: r, ry: r * flat });

	/** A wobbly closed curve around the pan's middle: puddles and pieces of food. */
	function blob(radius: number, wobble: number, seed: number, squash = flat, at: [number, number] = [cx, cy], stretch = 1) {
		const n = 12;
		const points = Array.from({ length: n }, (_, i) => {
			const angle = (i / n) * Math.PI * 2;
			const r = radius * (1 + (noise(seed + i) - 0.5) * wobble);
			const taper = 1 - (stretch - 1) * 1.5 * Math.cos(angle);
			return [at[0] + Math.cos(angle) * r * stretch, at[1] + Math.sin(angle) * r * squash * taper] as const;
		});
		const mid = (a: readonly [number, number], b: readonly [number, number]) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
		const f = (v: number) => v.toFixed(1);
		const start = mid(points[n - 1], points[0]);
		return `M${f(start[0])} ${f(start[1])}${points
			.map((p, i) => {
				const next = mid(p, points[(i + 1) % n]);
				return `Q${f(p[0])} ${f(p[1])} ${f(next[0])} ${f(next[1])}`;
			})
			.join('')}Z`;
	}

	const flames = Array.from({ length: 13 }, (_, i) => {
		const angle = Math.PI * (0.05 + (0.9 * i) / 12);
		return { x: round(cx + Math.cos(angle) * 84), y: round(cy + 74 + Math.sin(angle) * 27), k: round(0.85 + noise(i) * 0.3) };
	});
	const flame = (f: (typeof flames)[number], size: number) => {
		const h = size * f.k * (0.92 + 0.08 * Math.sin(time * 9 + f.k * 40));
		const w = 5 + size * 0.14;
		const at = (dx: number, dy: number) => `${round(f.x + dx * w)} ${round(f.y - dy * h)}`;
		return `M${at(0, 1)}C${at(0.4, 0.55)} ${at(1, 0.35)} ${at(0.8, 0)}Q${at(0, -0.12)} ${at(-0.8, 0)}C${at(-1, 0.35)} ${at(-0.4, 0.55)} ${at(0, 1)}Z`;
	};
	const flameSize = $derived(lerp(9, 46, heat));

	// ---- Oil ----
	const full = $derived(!!meat || !!children);
	const spread = $derived(full ? 1 : ramp(heat, 0.08, 0.5));
	const film = $derived(blob(lerp(27, 95, spread), lerp(0.34, 0.13, spread), 23, flat, [cx, cy + 5]));
	const shimmer = $derived(full ? 0 : ramp(heat, 0.5, 0.62) * (1 - 0.55 * ramp(heat, 0.82, 0.95)));
	const smoke = $derived(meat ? ramp(meat.brown, 0.66, 0.9) : children ? 0 : ramp(heat, 0.8, 0.95));
	/** Slivers of light on the thin oil: each a lens along a ring around the middle. */
	const glints = Array.from({ length: 26 }, (_, i) => {
		const r = [24, 40, 40, 56, 56, 72, 72, 86][i % 8] + noise(i * 7) * 8;
		const from = noise(i * 3 + 1) * Math.PI * 2;
		const sweep = (24 + noise(i * 5) * 34) / r;
		const thick = 0.7 + noise(i * 11) * 1.1;
		const at = (k: number, out: number) => {
			const angle = from + sweep * (k - 0.5);
			const wide = r + out * thick * Math.sin(k * Math.PI) + Math.sin(k * 9 + i) * 2.6;
			return `${(cx + Math.cos(angle) * wide).toFixed(1)} ${(cy + 5 + Math.sin(angle) * wide * flat).toFixed(1)}`;
		};
		const ks = Array.from({ length: 11 }, (_, k) => k / 10);
		return { d: `M${ks.map((k) => at(k, 1)).join('L')}L${[...ks].reverse().map((k) => at(k, -1)).join('L')}Z`, delay: round(noise(i * 13) * -2) };
	});

	const drift = (i: number) => `${round(Math.sin(time * 0.9 + i * 1.7) * 5)} ${round(-3 + Math.cos(time * 0.7 + i * 2.1) * 5)}`;

	// ---- Meat ----
	const lift = $derived(meat?.lift ?? 0);
	const top = $derived(blend(['#eeb3a2', '#eab7a2', '#e3bfa6'], meat?.cooked ?? 0));
	const side = $derived(blend(['#d98f7d', '#e6cbb0', '#ecd9bf'], (meat?.cooked ?? 0) * 1.5));
	const shape = (squash: number, dy: number, grow = 1) => blob(62 * grow, 0.24, 41, squash, [cx - 2, cy + dy], 1.18);
	/** Seen from the front as it tips up, the underside opens from a sliver to almost round. */
	const tipped = $derived(lerp(0.12, 0.74, lift));
	const under = $derived(meat ? browning('#e8b3a0', meat.brown) : '#e8b3a0');
	/** Pulled off too soon, the crust stays behind in these spots. */
	const torn = Array.from({ length: 6 }, (_, i) => {
		const angle = (i / 6) * Math.PI * 2 + noise(i * 3 + 4);
		const r = 18 + noise(i * 5 + 1) * 24;
		return { x: Math.cos(angle) * r * 1.15, y: Math.sin(angle) * r, r: 9 + noise(i * 7) * 8, seed: 200 + i * 31 };
	});
	const patches = Array.from({ length: 16 }, (_, i) => {
		const angle = noise(i * 13 + 2) * Math.PI * 2;
		const r = Math.sqrt(noise(i * 17 + 5)) * 50;
		return { x: Math.cos(angle) * r * 1.14, y: Math.sin(angle) * r, r: 7 + noise(i * 19) * 11, seed: i * 29, dark: noise(i * 23) };
	});
	const sizzle = Array.from({ length: 26 }, (_, i) => {
		const angle = (i / 26) * Math.PI * 2 + noise(i) * 0.2;
		const r = 76 + noise(i * 3 + 9) * 9;
		return { x: round(cx - 2 + Math.cos(angle) * r * 1.03), y: round(cy + 11 + Math.sin(angle) * r * flat), r: round(1.6 + noise(i * 5) * 2.4), delay: round(noise(i * 7) * -1) };
	});
	const sizzling = $derived(meat ? ramp(heat, 0.35, 0.6) * (1 - lift * 0.6) : 0);
</script>

<svg viewBox="0 0 360 250" role="img" aria-label={label}>
	<defs>
		<radialGradient id="{uid}floor" cx=".42" cy=".34" r=".8">
			<stop offset="0" stop-color="#5a5d65" /><stop offset=".6" stop-color="#3c3e45" /><stop offset="1" stop-color="#2b2d33" />
		</radialGradient>
		<linearGradient id="{uid}wall" x1="0" x2="1">
			<stop offset="0" stop-color="#24262b" /><stop offset=".3" stop-color="#4b4e56" /><stop offset=".55" stop-color="#2d2f35" /><stop offset="1" stop-color="#1d1e22" />
		</linearGradient>
		<linearGradient id="{uid}handle" x1="0" y1="0" x2=".4" y2="1">
			<stop offset="0" stop-color="#54575f" /><stop offset="1" stop-color="#222429" />
		</linearGradient>
		<!-- Oil is clear: the pan shows through, and the edge is a little deeper in color. -->
		<radialGradient id="{uid}oil" cx=".5" cy=".5" r=".5">
			<stop offset="0" stop-color="#f5bf3f" stop-opacity={lerp(0.58, 0.16, spread)} /><stop offset=".7" stop-color="#f3ba3c" stop-opacity={lerp(0.64, 0.24, spread)} /><stop offset=".94" stop-color="#f7c855" stop-opacity={lerp(0.8, 0.46, spread)} /><stop offset="1" stop-color="#c98a22" stop-opacity=".6" />
		</radialGradient>
		<linearGradient id="{uid}rim" x1="0" y1="0" x2=".7" y2="1">
			<stop offset="0" stop-color="#fff6d8" stop-opacity=".95" /><stop offset=".4" stop-color="#ffe3a0" stop-opacity=".35" /><stop offset="1" stop-color="#ffe3a0" stop-opacity=".12" />
		</linearGradient>
		<radialGradient id="{uid}top" cx=".36" cy=".26" r=".9">
			<stop offset="0" stop-color="#fff" stop-opacity=".5" /><stop offset=".45" stop-color="#fff" stop-opacity="0" /><stop offset="1" stop-color="#7a2f1e" stop-opacity=".22" />
		</radialGradient>
		<clipPath id="{uid}in"><ellipse {...ring(101, cy + 5)} /></clipPath>
		<clipPath id="{uid}under"><path d={shape(tipped, -8 - 30 * lift)} /></clipPath>
		<filter id="{uid}soft" x="-40%" y="-40%" width="180%" height="180%"><feGaussianBlur stdDeviation="2.2" /></filter>
		<filter id="{uid}haze" x="-60%" y="-30%" width="220%" height="160%"><feGaussianBlur stdDeviation="3.6" /></filter>
		<linearGradient id="{uid}wisp" gradientUnits="userSpaceOnUse" x1="0" y1="116" x2="0" y2="4">
			<stop offset="0" class="wisp" stop-opacity="0" /><stop offset=".3" class="wisp" stop-opacity=".95" /><stop offset="1" class="wisp" stop-opacity="0" />
		</linearGradient>
	</defs>

	<!-- Burner and flame -->
	<ellipse cx={cx} cy={cy + 92} rx="132" ry="34" class="shadow" />
	<ellipse cx={cx} cy={cy + 82} rx="98" ry="33" class="burner" />
	<ellipse cx={cx} cy={cy + 78} rx="86" ry="27" class="ring" />
	{#each flames as f, i (i)}
		<path d={flame(f, flameSize)} fill="#3f7ff0" opacity=".85" />
		<path d={flame(f, flameSize * 0.55)} fill="#bfe0ff" />
	{/each}

	<!-- Handle, behind the rim -->
	<g transform="translate(0 -22)">
	<path d="M262 88C290 72 316 58 342 45C352 40 362 52 352 59C328 75 302 90 276 106Z" fill="url(#{uid}handle)" />
	<path d="M282 86C304 74 324 63 344 52" class="shine" />
	</g>

	<!-- Body: outside, rim, inner wall, floor -->
	<path d="M{cx - 123} {cy - 6}C{cx - 120} {cy + 24} {cx - 108} {cy + 38} {cx - 98} {cy + 46}C{cx - 70} {cy + 86} {cx + 70} {cy + 86} {cx + 98} {cy + 46}C{cx + 108} {cy + 38} {cx + 120} {cy + 24} {cx + 123} {cy - 6}Z" fill="url(#{uid}wall)" />
	<ellipse {...ring(124, cy - 6)} class="rim" />
	<ellipse {...ring(119, cy - 5)} fill="#1f2025" />
	<ellipse {...ring(104, cy + 4)} fill="url(#{uid}floor)" />
	{#if heat > 0.05}<ellipse {...ring(96, cy + 5)} fill="#ff6a2b" opacity={0.12 * ramp(heat, 0.3, 1)} filter="url(#{uid}soft)" />{/if}

	<g clip-path="url(#{uid}in)">
		<path d={film} fill="#120b02" opacity={0.4 * (1 - spread)} transform="translate(1.5 2.5)" />
		<path d={film} fill="url(#{uid}oil)" opacity={full ? 0.7 : 1} />
		<path d={film} fill="none" stroke="url(#{uid}rim)" stroke-width={lerp(1.8, 1.2, spread)} opacity={full ? 0.4 : 1} />
		{#if !full}
			<!-- The ceiling light, mirrored: tight on a pool, stretched as the film thins. -->
			<g fill="none" stroke="#fffbea" stroke-linecap="round" opacity={0.85 - 0.35 * spread}>
				<path d="M{cx - lerp(23, 66, spread)} {cy + 2 - lerp(3, 18, spread)}Q{cx - lerp(17, 46, spread)} {cy + 2 - lerp(12, 40, spread)} {cx - lerp(3, 10, spread)} {cy + 2 - lerp(14, 46, spread)}" stroke-width={lerp(3.2, 2.2, spread)} />
				<path d="M{cx + lerp(4, 6, spread)} {cy + 2 - lerp(14, 46.5, spread)}L{cx + lerp(7, 16, spread)} {cy + 2 - lerp(13.4, 45.5, spread)}" stroke-width={lerp(3, 2, spread)} />
			</g>
		{/if}
		<g opacity={shimmer}>
			<ellipse cx={cx - 30} cy={cy - 14} rx="46" ry="15" fill="#ffedb0" opacity=".26" filter="url(#{uid}haze)" />
			<ellipse cx={cx + 34} cy={cy + 28} rx="38" ry="11" fill="#ffedb0" opacity=".2" filter="url(#{uid}haze)" />
			{#each glints as g, i (i)}<path d={g.d} class="glint" opacity={round(0.68 + 0.32 * Math.sin(time * 3.3 + g.delay * 9))} transform="translate({round(Math.sin(time * 1.6 + g.delay * 5) * 3)} 0)" />{/each}
		</g>

		{#if meat}
			{#if meat.wet > 0.05}
				<path d={blob(lerp(66, 92, meat.wet), 0.18, 63, flat, [cx - 2, cy + 9])} fill="#c9b39c" opacity={0.8 * meat.wet} />
				<path d={blob(lerp(60, 80, meat.wet), 0.2, 71, flat, [cx - 10, cy + 5])} fill="#f1e4d2" opacity={0.4 * meat.wet} />
			{/if}
			{#if lift > 0 && meat.grips}
				<!-- Torn bits stay stuck to the pan -->
				{#each torn as t, i (i)}
					<path d={blob(t.r * 0.9, 0.9, t.seed, 0.5, [cx - 2 + t.x, cy + 22 + t.y * 0.45])} fill="#a8503f" />
					<path d={blob(t.r * 0.9, 0.9, t.seed, 0.5, [cx - 2 + t.x, cy + 19 + t.y * 0.45])} fill="#efb09f" />
				{/each}
			{:else if lift > 0}
				{#each patches as p, i (i)}
					<ellipse cx={cx - 2 + p.x} cy={cy + 6 + p.y * flat} rx={p.r * 0.55} ry={p.r * 0.26} fill={browning('#d9a78e', clamp(meat.brown + 0.12))} opacity={lift * 0.8} />
				{/each}
			{/if}
			{#each sizzle as s, i (i)}
				<circle cx={s.x} cy={round(s.y - Math.abs(Math.sin(time * 6 + s.delay * 9)) * 1.8)} r={s.r} class="fizz" opacity={sizzling} />
			{/each}
		{/if}
	</g>
	{@render children?.()}
	<path d="M{cx - 103} {cy + 1}A104 {104 * flat} 0 0 1 {cx - 20} {cy - 56}" class="edge" />

	{#if meat}
		{#if lift < 0.02}
			<path d={shape(flat, 14, 1.04)} fill="#000" opacity=".28" filter="url(#{uid}soft)" />
			<path d={shape(flat, 9)} fill={browning('#d9927f', meat.brown * 0.92)} />
			<path d={shape(flat, 5)} fill={side} />
			<path d={shape(flat, -3)} fill={side} />
			<path d={shape(flat, -8)} fill={top} />
			<path d={shape(flat, -8)} fill="url(#{uid}top)" />
			<path d="M{cx - 44} {cy - 22}C{cx - 20} {cy - 38} {cx + 14} {cy - 36} {cx + 34} {cy - 26}M{cx - 30} {cy - 6}C{cx - 8} {cy - 12} {cx + 22} {cy - 10} {cx + 46} {cy - 14}" class="grain" />
		{:else}
			{@const y = -8 - 30 * lift}
			<path d={shape(flat * 0.8, 10, 0.9)} fill="#000" opacity={0.3 * (1 - lift * 0.4)} filter="url(#{uid}soft)" />
			<!-- The far arm of the tongs is under the meat -->
			<g class="tongs"><path d="M{cx + 44} {cy + y + 34 * tipped}C{cx + 84} {cy + y + 6} {cx + 112} {cy + y - 30} {cx + 150} {cy + y - 92}" /></g>
			<path d={shape(tipped, y - 9)} fill={top} />
			<path d={shape(tipped, y - 5)} fill={side} />
			<path d={shape(tipped, y)} fill={under} />
			<g clip-path="url(#{uid}under)">
				{#each patches as p, i (i)}
					<path
						d={blob(p.r, 0.5, p.seed, tipped, [cx - 2 + p.x, cy + y + p.y * tipped])}
						fill={browning('#dc9c86', clamp(meat.brown * (0.75 + p.dark * 0.75) + (meat.brown > 0.1 ? 0.06 : 0)))}
						opacity=".72"
					/>
				{/each}
				{#if meat.grips}
					{#each torn as t, i (i)}
						<path d={blob(t.r, 0.9, t.seed, tipped, [cx - 2 + t.x, cy + y + t.y * tipped])} fill="#c9604f" />
						<path d={blob(t.r * 0.78, 0.9, t.seed, tipped, [cx - 1 + t.x, cy + y + 1.5 + t.y * tipped])} fill="#f0a796" />
					{/each}
				{/if}
				<path d={shape(tipped, y - 7, 0.92)} fill="none" stroke="#fff" stroke-opacity=".2" stroke-width="7" filter="url(#{uid}soft)" />
			</g>
			<g class="tongs">
				<path d="M{cx + 30} {cy + y + 8 * tipped - 6}C{cx + 74} {cy + y - 16} {cx + 104} {cy + y - 48} {cx + 138} {cy + y - 98}" />
				<ellipse cx={cx + 30} cy={cy + y + 8 * tipped - 6} rx="10" ry="6" transform="rotate(-18 {cx + 30} {cy + y + 8 * tipped - 6})" />
			</g>
		{/if}
	{/if}

	{#if smoke > 0.01}
		<g opacity={smoke} filter="url(#{uid}haze)" class="smoke" stroke="url(#{uid}wisp)">
			<path d="M112 112C86 92 134 74 108 50C92 34 118 20 104 2" stroke-width="9" transform="translate({drift(0)})" />
			<path d="M140 106C166 86 122 70 146 46C160 32 138 18 148 2" stroke-width="7" transform="translate({drift(1)})" />
			<path d="M188 104C212 84 164 68 192 42C206 28 184 16 194 0" stroke-width="10" transform="translate({drift(2)})" />
			<path d="M232 112C210 92 254 76 230 52C216 36 244 22 232 2" stroke-width="8" transform="translate({drift(3)})" />
		</g>
	{/if}
</svg>

<style>
	svg {
		width: 100%;
		height: auto;
		overflow: hidden;
	}
	.shadow {
		fill: light-dark(rgba(60, 30, 15, 0.13), rgba(0, 0, 0, 0.4));
	}
	.burner {
		fill: light-dark(#3a3c42, #0f1013);
	}
	.rim {
		fill: light-dark(#6d7079, #7d808a);
	}
	.shine {
		fill: none;
		stroke: #9a9ea8;
		stroke-width: 2.5;
		stroke-linecap: round;
		opacity: 0.5;
	}
	.edge {
		fill: none;
		stroke: #fff;
		stroke-width: 3;
		stroke-linecap: round;
		opacity: 0.16;
	}
	.grain {
		fill: none;
		stroke: #fff;
		stroke-width: 3;
		stroke-linecap: round;
		opacity: 0.28;
	}
	.glint {
		fill: #fffdf0;
	}
	.ring {
		fill: none;
		stroke: light-dark(#5b5e66, #2b2d33);
		stroke-width: 5;
	}
	.fizz {
		fill: #fff4cf;
		stroke: #c8922e;
		stroke-width: 0.6;
	}
	.tongs path {
		fill: none;
		stroke: light-dark(#8b8f99, #a9adb7);
		stroke-width: 8;
		stroke-linecap: round;
	}
	.tongs ellipse {
		fill: light-dark(#767a85, #c1c5ce);
	}
	.smoke path {
		fill: none;
		stroke-linecap: round;
	}
	.wisp {
		stop-color: light-dark(#6f727b, #d3d6dd);
	}
</style>
