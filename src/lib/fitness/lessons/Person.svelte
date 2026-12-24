<script lang="ts">
	/** The person in the movement lessons, from the side. What they hold is drawn by `hold`. */
	import { blend, hull, path, type Vec2 } from '#lib/lessons/geometry.js';
	import { reach, type Body } from './body.js';

	let {
		body,
		ankle,
		hands,
		flush = 0
	}: {
		body: Body;
		ankle: Vec2;
		/** Where the near and the far hand are, and which way each elbow points. */
		hands: { near: { at: Vec2; out: 1 | -1 }; far: { at: Vec2; out: 1 | -1 } };
		/** 0 to 1: how red the face is. */
		flush?: number;
	} = $props();
	const uid = $props.id();

	const ring = ([x, y]: Vec2, r: number): Vec2[] =>
		Array.from({ length: 20 }, (_, i) => [x + Math.cos((i / 10) * Math.PI) * r, y + Math.sin((i / 10) * Math.PI) * r]);
	/** A limb: thick at one end, thinner at the other. */
	const limb = (a: Vec2, ra: number, b: Vec2, rb: number) => path(hull([...ring(a, ra), ...ring(b, rb)]));
	const part = (a: Vec2, b: Vec2, t: number): Vec2 => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
	const moved = ([x, y]: Vec2, dx: number, dy = 0): Vec2 => [x + dx, y + dy];

	/** The shirt: how deep the trunk is in front of and behind its middle line, from hip to neck. */
	const front = [11, 11.5, 12, 12.5, 13, 13.6, 14.2, 14.8, 15, 14.8, 14, 12.6, 10.6, 8, 5.6];
	const back = [12, 10.8, 10, 9.6, 9.8, 10.4, 11.2, 12.2, 13.2, 14.2, 14.9, 15, 13.6, 10.8, 7];
	const trunk = $derived([
		...body.line.map((p, i) => body.beside(p, front[i])),
		...body.line.map((p, i) => body.beside(p, -back[i])).reverse()
	]);
	const smooth = (points: readonly Vec2[]) => {
		const mid = (a: Vec2, b: Vec2) => part(a, b, 0.5).map((n) => n.toFixed(1)).join(' ');
		const n = points.length;
		return `M${mid(points[n - 1], points[0])}${points.map((p, i) => `Q${p[0].toFixed(1)} ${p[1].toFixed(1)} ${mid(p, points[(i + 1) % n])}`).join('')}Z`;
	};
	const near = $derived(reach(body.shoulder, hands.near.at, hands.near.out));
	const far = $derived(reach(moved(body.shoulder, 3, -1), hands.far.at, hands.far.out));
	const seat = $derived(body.beside(body.line[0], -3.2, -1));
	const skin = '#d79a72';
	const shade = '#b87a55';
	const face = $derived(blend([skin, '#d9634f'], flush));
	const tilt = $derived(body.top.angle);

	const shoe = ([x, y]: Vec2) => `M${x - 9} ${y + 9}C${x - 11} ${y + 1} ${x - 8} ${y - 6} ${x - 5} ${y - 7}L${x + 5} ${y - 6}C${x + 9} ${y} ${x + 20} ${y + 1} ${x + 23} ${y + 5}C${x + 24} ${y + 8} ${x + 24} ${y + 9} ${x + 23} ${y + 9}Z`;
</script>

{#snippet leg(dx: number, flesh: string, shorts: string, sole: string)}
	<path d={limb(moved(body.knee, dx), 8.6, moved(ankle, dx, -2), 5.4)} fill={flesh} />
	<path d={limb(moved(part(body.knee, ankle, 0.3), dx - 1.6), 8, moved(part(body.knee, ankle, 0.62), dx), 6)} fill={flesh} />
	<path d={limb(moved(body.hip, dx), 13, moved(body.knee, dx), 8.8)} fill={flesh} />
	<path d={limb(moved(body.hip, dx), 13.8, moved(part(body.hip, body.knee, 0.62), dx), 12.4)} fill={shorts} />
	<path d={limb(moved(ankle, dx, -9), 6.2, moved(ankle, dx, -3), 6.2)} fill="#f4f5f7" />
	<path d={shoe(moved(ankle, dx))} fill={sole} /><path d="M{ankle[0] + dx - 9.6} {ankle[1] + 8}h33.4v2.2a1.6 1.6 0 0 1-1.6 1.6h-30.2a1.6 1.6 0 0 1-1.6-1.6z" fill="#fff" />
{/snippet}
{#snippet arm(shoulder: Vec2, a: { elbow: Vec2; hand: Vec2 }, flesh: string, sleeve: string)}
	<path d={limb(shoulder, 7.4, a.elbow, 5.6)} fill={flesh} /><path d={limb(a.elbow, 5.6, a.hand, 4)} fill={flesh} />
	<circle cx={a.hand[0]} cy={a.hand[1]} r="5.4" fill={flesh} />
	<path d={limb(shoulder, 8.8, part(shoulder, a.elbow, 0.52), 7.8)} fill={sleeve} />
{/snippet}

<defs>
	<linearGradient id="{uid}tee" x1="0" x2="1" y2=".25"><stop offset="0" stop-color="#1c56cf" /><stop offset=".6" stop-color="#3b7cf5" /><stop offset="1" stop-color="#5a93fa" /></linearGradient>
</defs>
<g>
	{@render leg(6, shade, '#30353f', '#8d939e')}
	{@render arm(moved(body.shoulder, 3, -1), far, shade, '#1a4bb4')}
	{@render leg(0, skin, '#434a58', '#4a505c')}
	<circle cx={seat[0]} cy={seat[1]} r="13.4" fill="#434a58" />
	<path d={limb(body.beside(body.line[12], 0), 6.4, body.neck, 6.2)} fill={shade} />
	<path d={limb(body.neck, 6, body.head, 6)} fill={shade} />
	<path d={smooth(trunk)} fill="url(#{uid}tee)" />
	<g transform="translate({body.head[0]} {body.head[1]}) rotate({tilt})">
		<path d="M-12.6 -3C-13 -13 -6 -17 1 -16.6C8.6 -16.4 13 -11 12.6 -4L15.4 1.6C15.8 2.8 14.8 3.4 13 3.4L12.4 8.4C12 11.4 9.4 12.6 5 12.2L-3 11C-9 9 -12.2 4 -12.6 -3Z" fill={face} />
		<path d="M-13.4 2C-16.4 -9 -10.4 -19.4 1 -19.2C8.4 -19 13.2 -15.4 13.4 -9.6C8 -8.8 3.4 -9.6 0.6 -11.4C0.8 -7 -1.4 -4.6 -4.2 -4C-5.4 0 -7.6 3.4 -10 6.4C-11.6 5.4 -12.8 4 -13.4 2Z" fill="#3a2a22" />
		<ellipse cx="-2.6" cy="0.6" rx="2.9" ry="3.9" fill={shade} />
		<circle cx="8.4" cy="-2.4" r="1.35" fill="#2a1d17" />
	</g>
	{@render arm(body.shoulder, near, skin, '#2a66e0')}
</g>
