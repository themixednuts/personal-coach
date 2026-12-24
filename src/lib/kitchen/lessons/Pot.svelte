<script lang="ts">
	/**
	 * A glass pot, so the bubbles show all the way up. `heat` is what the water gets (burner plus
	 * lid); `burner` is only the flame. Bubbles are a function of `heat` and `time`, so a still
	 * picture (no JavaScript, reduced motion) is simply one moment of the moving one.
	 */
	import { clamp, lerp, noise, ramp, round } from './geometry.js';
	import type { PotFood } from './model.js';

	let {
		burner,
		heat,
		lid = false,
		food = null,
		time = 0,
		label
	}: { burner: number; heat: number; lid?: boolean; food?: PotFood | null; time?: number; label: string } = $props();
	const uid = $props.id();

	const [left, right, top, bottom] = [82, 278, 84, 192];
	const cx = 180;
	const [rx, ry] = [98, 21];
	const surface = 102;

	const rolling = $derived(ramp(heat, 0.6, 0.85));
	const bubbling = $derived(ramp(heat, 0.27, 0.42));

	const seeds = Array.from({ length: 64 }, (_, i) => ({
		x: noise(i * 3 + 1),
		phase: noise(i * 7 + 2),
		size: noise(i * 11 + 3),
		sway: noise(i * 13 + 4),
		/** The heat at which this one joins in: a few at a simmer, all of them at a boil. */
		from: i < 24 ? 0.27 + (i / 24) * 0.24 : 0.56 + ((i - 24) / 40) * 0.3
	}));
	const bubbles = $derived(
		seeds
			.map((s, i) => {
				const on = ramp(heat, s.from, s.from + 0.05);
				const pace = lerp(0.35, 1.05, rolling);
				const rise = (s.phase + time * pace * (0.75 + s.size * 0.5)) % 1;
				const r = lerp(2.6 + s.size * 2.6, 5 + s.size * 9, rolling) * lerp(0.55, 1.1, rise);
				const x = lerp(left + 18, right - 18, s.x) + Math.sin(rise * 9 + s.sway * 6) * lerp(2, 7, rolling);
				const bed = bottom - 6 + 9 * Math.sqrt(Math.max(0, 1 - ((x - cx) / rx) ** 2));
				return { i, x: round(x), y: round(lerp(bed, surface + 6, rise)), r: round(r * on) };
			})
			.filter((b) => b.r > 0.4)
	);
	/** Where bubbles break: rings at a simmer, domes at a boil. */
	const breaks = $derived(
		seeds.slice(0, 26).flatMap((s, i) => {
			const on = ramp(heat, s.from * 0.96 + (i < 24 ? 0 : 0.02), s.from + 0.08);
			if (on <= 0) return [];
			const life = (s.sway + time * lerp(0.5, 1.5, rolling)) % 1;
			const angle = s.phase * Math.PI * 2;
			const r = Math.sqrt(s.x) * 0.84;
			return [{ i, x: cx + Math.cos(angle) * r * rx, y: surface + Math.sin(angle) * r * ry, w: lerp(4 + s.size * 4, 10 + s.size * 13, rolling) * (0.5 + life * 0.6) * on, life }];
		}).sort((a, b) => a.y - b.y)
	);
	/** Tiny ones clinging to the bottom before anything rises. */
	const clinging = $derived(ramp(heat, 0.12, 0.26) * (1 - 0.6 * rolling));

	const flames = Array.from({ length: 9 }, (_, i) => ({ x: 108 + i * 18, k: 0.85 + noise(i) * 0.3 }));
	const flameSize = $derived(lerp(6, 31, burner));
	const flame = (x: number, tall: number) => {
		const h = tall * (0.92 + 0.08 * Math.sin(time * 9 + x));
		const w = 4 + h * 0.2;
		return `M${x} ${232 - h}C${x + w * 0.4} ${232 - h * 0.55} ${x + w} ${232 - h * 0.35} ${x + w * 0.8} 232Q${x} 236 ${x - w * 0.8} 232C${x - w} ${232 - h * 0.35} ${x - w * 0.4} ${232 - h * 0.55} ${x} ${232 - h}Z`;
	};

	/** Under a lid on high the steam lifts it: it rattles, and drops spit out from under the rim. */
	const over = $derived(lid ? ramp(heat, 0.9, 1) : 0);
	const lidLift = $derived(over * (2 + Math.abs(Math.sin(time * 16)) * 5));
	const rim = (dx: number) => top + ry * Math.sqrt(Math.max(0, 1 - (dx / 99) ** 2));
	const spits = Array.from({ length: 12 }, (_, i) => ({ side: i % 2 ? 1 : -1, phase: noise(i * 3), up: 8 + noise(i * 5) * 20, far: 16 + noise(i * 7) * 34, r: 1.6 + noise(i * 11) * 1.8 }));
	const spat = $derived(
		spits.map((s) => {
			const life = (s.phase + time * 1.3) % 1;
			return { x: round(cx + s.side * (96 + s.far * life)), y: round(top + 4 - s.up * 4 * life * (1 - life) + 26 * life * life), r: s.r, on: 1 - life * 0.6 };
		})
	);
	/** Drops that ran down the glass. */
	const runs = [-70, -38, 12, 46, 78].map((dx, i) => ({ x: cx + dx, y: rim(dx) + 2, l: 12 + noise(i * 7 + 3) * 26 }));

	// ---- Food ----
	const drift = $derived((i: number, amount: number): [number, number] => [
		Math.sin(time * (1.4 + noise(i) * 2) + i * 1.7) * amount,
		Math.cos(time * (1.8 + noise(i + 9) * 2) + i * 2.3) * amount
	]);
	const level = $derived(rolling);
	const potatoes = Array.from({ length: 9 }, (_, i) => ({
		x: lerp(left + 30, right - 30, i < 5 ? i / 4 : (i - 4.5) / 4) + (noise(i) - 0.5) * 8,
		y: i < 5 ? 183 : 160 + noise(i * 3) * 4,
		turn: noise(i * 5) * 50 - 25,
		up: noise(i * 7)
	}));
	const crumbs = Array.from({ length: 22 }, (_, i) => ({ x: lerp(left + 14, right - 14, noise(i * 3 + 7)), y: lerp(116, 190, noise(i * 5 + 2)), r: 1.6 + noise(i * 7) * 2.8 }));
	const pasta = Array.from({ length: 13 }, (_, i) => ({ clump: [cx - 44 + (i % 7) * 14.5, 189 - Math.floor(i / 7) * 10] as const, free: [lerp(left + 26, right - 26, noise(i * 3 + 2)), lerp(124, 184, noise(i * 5 + 1))] as const, turn: noise(i * 7) * 180 }));
	const loose = $derived(ramp(heat, 0.35, 0.72));
	const shreds = Array.from({ length: 26 }, (_, i) => {
		const angle = noise(i * 3) * Math.PI * 2;
		const r = 26 + noise(i * 5) * 46;
		return { x: Math.cos(angle) * r * 1.15, y: Math.sin(angle) * r * 0.62 - 8, turn: noise(i * 7) * 180, l: 7 + noise(i * 11) * 12, w: 2 + noise(i * 13) * 4 };
	});
	const fray = $derived(ramp(heat, 0.3, 0.9));
	const cloudy = $derived(food === 'potatoes' ? rolling * 0.6 : food === 'pasta' ? 0.2 + rolling * 0.12 : food === 'egg' ? fray * 0.3 : 0);
	const waft = (i: number) => `${round(Math.sin(time * 0.9 + i * 1.7) * 5)} ${round(-4 + Math.cos(time * 0.7 + i * 2.1) * 5)}`;
	const steam = $derived(ramp(heat, 0.08, 0.7));
</script>

<svg viewBox="0 0 360 250" role="img" aria-label={label}>
	<defs>
		<linearGradient id="{uid}water" x1="0" y1="0" x2="0" y2="1"><stop offset="0" class="w1" /><stop offset="1" class="w2" /></linearGradient>
		<radialGradient id="{uid}bubble" cx=".35" cy=".3" r=".75"><stop offset="0" stop-color="#fff" stop-opacity=".95" /><stop offset=".55" stop-color="#fff" stop-opacity=".25" /><stop offset="1" stop-color="#fff" stop-opacity=".6" /></radialGradient>
		<radialGradient id="{uid}yolk"><stop offset="0" stop-color="#ffb52e" /><stop offset=".55" stop-color="#ffc85c" stop-opacity=".9" /><stop offset="1" stop-color="#fff3d2" stop-opacity="0" /></radialGradient>
		<clipPath id="{uid}in"><path d="M{left} {surface - 16}V{bottom - 12}Q{left} {bottom + 12} {cx} {bottom + 12}Q{right} {bottom + 12} {right} {bottom - 12}V{surface - 16}Z" /></clipPath>
		<filter id="{uid}haze" x="-60%" y="-30%" width="220%" height="160%"><feGaussianBlur stdDeviation="6" /></filter>
	</defs>

	<ellipse cx={cx} cy="236" rx="126" ry="11" class="shadow" />
	{#each flames as f, i (i)}
		<path d={flame(f.x, flameSize * f.k)} fill="#3f7ff0" opacity=".85" />
		<path d={flame(f.x, flameSize * f.k * 0.55)} fill="#bfe0ff" />
	{/each}
	<path d="M96 232H264" class="grate" />

	<!-- Handles -->
	<path d="M{left} 112H{left - 24}Q{left - 32} 112 {left - 32} 120V126Q{left - 32} 134 {left - 24} 134H{left}" class="grip" />
	<path d="M{right} 112H{right + 24}Q{right + 32} 112 {right + 32} 120V126Q{right + 32} 134 {right + 24} 134H{right}" class="grip" />

	<!-- Far rim, water, then what is in it -->
	<ellipse cx={cx} cy={top} {rx} {ry} class="far" />
	<g clip-path="url(#{uid}in)">
		<rect x={left} y={surface} width={right - left} height={bottom - surface + 14} fill="url(#{uid}water)" />
		{#if cloudy}<rect x={left} y={surface} width={right - left} height={bottom - surface + 14} fill="#f2ecd9" opacity={cloudy} />{/if}
		<g opacity={clinging}>
			{#each seeds.slice(0, 30) as s, i (i)}
				{@const x = lerp(left + 10, right - 10, s.x)}
				<circle cx={x} cy={bottom - 1 + 9 * Math.sqrt(Math.max(0, 1 - ((x - cx) / rx) ** 2)) - s.size * 2} r={1 + s.size * 1.1} fill="#fff" opacity=".85" />
			{/each}
		</g>

		{#if food === 'potatoes'}
			{#each potatoes as p, i (i)}
				{@const d = drift(i, 1.5 * bubbling + 9 * level)}
				<g transform="translate({p.x + d[0]} {p.y - level * p.up * 26 + d[1] * 0.6}) rotate({p.turn + d[0]})">
					<g stroke-width="5" stroke-linejoin="round">
						<path d="M-14 -5L1 1L1 13L-14 7Z" fill="#e9cc78" stroke="#e9cc78" /><path d="M1 1L15 -5L15 7L1 13Z" fill="#d3b058" stroke="#d3b058" /><path d="M-14 -5L1 -11L15 -5L1 1Z" fill="#fbeeb8" stroke="#fbeeb8" />
					</g>
					{#if level > 0.1}
						<g fill="#fdf3cf" opacity={ramp(level, 0.1, 0.7)}>
							<path d="M-17 -8L-9 -12L-7 -6L-13 -1L-18 -2Z" /><path d="M6 -11L15 -8L18 0L10 -3Z" /><path d="M16 2L16 11L6 14L9 6Z" /><path d="M-17 3L-10 6L-6 13L-14 10Z" />
						</g>
					{/if}
				</g>
			{/each}
			{#each crumbs as c, i (i)}
				{@const d = drift(i + 40, 12)}
				<circle cx={c.x + d[0]} cy={c.y + d[1]} r={c.r} fill="#fdf3cf" stroke="#d9bd72" stroke-width=".6" opacity={ramp(level, 0.15, 0.7)} />
			{/each}
		{:else if food === 'pasta'}
			{#each pasta as p, i (i)}
				{@const d = drift(i, 1.5 * bubbling + 9 * loose)}
				{@const free = i % 3 === 0 ? ramp(loose, 0.5, 1) : i % 3 === 1 ? loose : ramp(loose, 0.2, 0.8)}
				<g transform="translate({lerp(p.clump[0], p.free[0], free) + d[0]} {lerp(p.clump[1], p.free[1], free) + d[1]}) rotate({lerp((p.turn % 40) - 20, p.turn, free) + d[1] * 3})">
					<rect x="-15" y="-5.5" width="30" height="11" rx="3" fill="#f0cf7f" stroke="#c99a3d" stroke-width="1" />
					<path d="M-11 -2H11M-11 2H11" stroke="#d9ae55" stroke-width="1.1" />
					<ellipse cx="14" cy="0" rx="2.6" ry="4.4" fill="#a87a2a" />
				</g>
			{/each}
		{:else if food === 'egg'}
			{@const d = drift(1, 1 + 5 * level)}
			<g transform="translate({cx + d[0]} {170 + d[1] - level * 12})">
				{#each shreds as s, i (i)}
					{@const at = drift(i + 60, 7 * level)}
					<path
						d="M{-s.l} 0C{-s.l * 0.4} {-s.w * 2} {s.l * 0.3} {s.w * 2.4} {s.l} {-s.w * 0.6}C{s.l * 0.5} {s.w * 3.4} {-s.l * 0.5} {s.w} {-s.l} 0Z"
						transform="translate({s.x * lerp(0.45, 1, fray) + at[0]} {s.y * lerp(0.4, 1, fray) + at[1]}) rotate({s.turn})"
						fill="#fffdf6"
						opacity={ramp(fray, i / 34, i / 34 + 0.25) * 0.92}
					/>
				{/each}
				<path transform="scale({lerp(1, 0.78, fray)} {lerp(1, 0.86, fray)})" d="M-41 9C-44 -3 -36 -15 -23 -19C-9 -26 12 -26 24 -19C37 -14 44 -2 40 9C36 21 18 23 1 22C-18 24 -37 21 -41 9Z" class="white" />
				<ellipse cx="-1" cy="-2" rx="21" ry="16" fill="url(#{uid}yolk)" />
				<path transform="scale({lerp(1, 0.78, fray)})" d="M-31 7C-27 14 -17 16 -9 14M16 13C24 13 31 8 33 1M-20 -13C-13 -18 -4 -19 3 -18" class="fold" />
			</g>
		{/if}

		{#each bubbles as b (b.i)}<circle cx={b.x} cy={b.y} r={b.r} fill="url(#{uid}bubble)" class="bubble" />{/each}
	</g>

	<!-- The surface -->
	<ellipse cx={cx} cy={surface} {rx} {ry} class="surface" />
	{#if cloudy}<ellipse cx={cx} cy={surface} {rx} {ry} fill="#f2ecd9" opacity={cloudy * 0.8} />{/if}
	{#each breaks as b (b.i)}
		{#if rolling > 0.35}
			<path d="M{b.x - b.w} {b.y}A{b.w} {b.w * lerp(0.5, 0.92, rolling)} 0 0 1 {b.x + b.w} {b.y}Q{b.x} {b.y + b.w * 0.42} {b.x - b.w} {b.y}Z" class="domed" opacity={1 - b.life * 0.4} />
			<path d="M{b.x - b.w * 0.55} {b.y - b.w * 0.42}q{b.w * 0.22} {-b.w * 0.26} {b.w * 0.5} {-b.w * 0.24}" stroke="#fff" stroke-width="2" stroke-linecap="round" fill="none" opacity=".9" />
		{:else}
			<ellipse cx={b.x} cy={b.y} rx={b.w} ry={b.w * 0.34} class="ripple" opacity={1 - b.life * 0.75} />
			{#if b.life < 0.5}<circle cx={b.x} cy={b.y - 1.5} r={2.6 + b.w * 0.18} fill="url(#{uid}bubble)" class="bubble" />{/if}
		{/if}
	{/each}

	<!-- Glass, near side -->
	<path d="M{left} {top}V{bottom - 12}Q{left} {bottom + 12} {cx} {bottom + 12}Q{right} {bottom + 12} {right} {bottom - 12}V{top}" class="glass" />
	<path d="M{left} {top}A{rx} {ry} 0 0 0 {right} {top}" class="lip" />
	<path d="M{left + 13} {top + 40}V{bottom - 26}" class="sheen" />

	{#if lid}
		<g transform="translate(0 {-lidLift})">
			<path d="M{left - 3} {top - 2}C{left + 6} {top - 34} {cx - 44} {top - 42} {cx} {top - 42}S{right - 6} {top - 34} {right + 3} {top - 2}A{rx + 3} {ry + 1} 0 0 1 {left - 3} {top - 2}Z" class="lid" />
			<path d="M{left - 3} {top - 2}A{rx + 3} {ry + 1} 0 0 0 {right + 3} {top - 2}" class="band" />
			<path d="M{left + 26} {top - 18}C{left + 40} {top - 30} {cx - 46} {top - 34} {cx - 30} {top - 35}" class="sheen" />
			<rect x={cx - 15} y={top - 55} width="30" height="13" rx="6.5" class="knob" />
		</g>
		{#if over > 0.02}
			<g opacity={over}>
				{#each runs as r, i (i)}<path d="M{r.x} {r.y}V{r.y + r.l}" class="run" /><ellipse cx={r.x} cy={r.y + r.l + 2} rx="3.4" ry="4.6" class="drop" />{/each}
				{#each spat as d, i (i)}<circle cx={d.x} cy={d.y} r={d.r} class="drop" opacity={d.on} />{/each}
				<g filter="url(#{uid}haze)" class="steam jet">
					<path d="M{left - 2} {top - 4}Q{left - 26} {top - 14} {left - 46} {top - 38}" transform="translate({waft(3)})" />
					<path d="M{right + 2} {top - 4}Q{right + 26} {top - 14} {right + 46} {top - 38}" transform="translate({waft(4)})" />
				</g>
			</g>
		{/if}
	{/if}

	{#if steam > 0.02}
		<g opacity={steam * (lid ? 0.35 : 0.6)} filter="url(#{uid}haze)" class="steam">
			<path d="M132 {lid ? 40 : 78}C116 58 146 44 130 18C124 6 132 -4 128 -14" transform="translate({waft(0)})" />
			<path d="M182 {lid ? 28 : 74}C200 50 166 38 184 12C190 2 180 -8 184 -16" transform="translate({waft(1)})" />
			<path d="M230 {lid ? 40 : 78}C216 56 244 42 230 18C224 4 234 -4 230 -14" transform="translate({waft(2)})" />
		</g>
	{/if}
</svg>

<style>
	svg {
		width: 100%;
		height: auto;
		overflow: hidden;
		--deep: light-dark(#8cc4e4, #2f6488);
		--light: light-dark(#c4e4f5, #4d8cb3);
	}
	.shadow {
		fill: light-dark(rgba(20, 40, 80, 0.12), rgba(0, 0, 0, 0.4));
	}
	.grate {
		stroke: light-dark(#4a4d55, #6a6d76);
		stroke-width: 5;
		stroke-linecap: round;
	}
	.w1 {
		stop-color: var(--light);
	}
	.w2 {
		stop-color: var(--deep);
	}
	.surface {
		fill: light-dark(#dcf0fa, #6ca6c9);
		stroke: light-dark(#ffffff, #a8d2ea);
		stroke-width: 1.5;
	}
	.bubble {
		stroke: #fff;
		stroke-width: 0.9;
		stroke-opacity: 0.8;
	}
	.ripple {
		fill: none;
		stroke: light-dark(#74b3d6, #d6eefb);
		stroke-width: 1.6;
	}
	.domed {
		fill: light-dark(#eaf7fd, #8fc3e0);
		stroke: light-dark(#7ab8da, #d6eefb);
		stroke-width: 1.4;
	}
	.far {
		fill: light-dark(rgba(255, 255, 255, 0.55), rgba(255, 255, 255, 0.06));
		stroke: light-dark(#8d95a3, #8b93a1);
		stroke-width: 2.5;
	}
	.glass {
		fill: none;
		stroke: light-dark(#8d95a3, #8b93a1);
		stroke-width: 3;
		stroke-linejoin: round;
	}
	.lip {
		fill: none;
		stroke: light-dark(#6f7786, #a9b0bd);
		stroke-width: 4;
	}
	.grip {
		fill: none;
		stroke: light-dark(#4a4d55, #7f848f);
		stroke-width: 9;
		stroke-linejoin: round;
	}
	.sheen {
		fill: none;
		stroke: #fff;
		stroke-width: 5;
		stroke-linecap: round;
		opacity: 0.55;
	}
	.lid {
		fill: light-dark(rgba(214, 226, 240, 0.72), rgba(150, 170, 195, 0.32));
		stroke: light-dark(#8d95a3, #8b93a1);
		stroke-width: 2.5;
	}
	.band {
		fill: none;
		stroke: light-dark(#6f7786, #a9b0bd);
		stroke-width: 5;
	}
	.knob {
		fill: light-dark(#33363d, #7f848f);
	}
	.white {
		fill: #fffdf6;
		stroke: #d5d8d4;
		stroke-width: 1.5;
	}
	.fold {
		fill: none;
		stroke-linecap: round;
		stroke: #d9dbd2;
		stroke-width: 1.8;
	}
	.drop {
		fill: light-dark(#a8d6ee, #8fc6e6);
		stroke: light-dark(#5fa3c9, #d6eefb);
		stroke-width: 0.9;
	}
	.run {
		stroke: light-dark(#8cc4e4, #a8d2ea);
		stroke-width: 2.6;
		stroke-linecap: round;
		opacity: 0.8;
	}
	.steam path {
		fill: none;
		stroke: light-dark(#ffffff, #cfd6e2);
		stroke-width: 14;
		stroke-linecap: round;
	}
</style>
