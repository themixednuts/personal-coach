/**
 * A person seen from the side, facing right, as joints: enough to show how a movement bends the
 * body, with limbs that keep their length. Angles are degrees from upright.
 */
import { clamp, lerp, type Vec2 } from '#lib/lessons/geometry.js';

const [shin, thigh, spine, upperArm, forearm] = [50, 50, 62, 32, 29];
const rad = (degrees: number) => (degrees * Math.PI) / 180;
const from = ([x, y]: Vec2, degrees: number, length: number): Vec2 => [
	x + Math.sin(rad(degrees)) * length,
	y - Math.cos(rad(degrees)) * length
];

export type Pose = {
	/** Where the ankle stands. */
	at: Vec2;
	/** How far the shin tips forward and the thigh back. */
	shin: number;
	thigh: number;
	/** How far the trunk leans forward. */
	lean: number;
	/** How much the back bends on top of that; 0 is flat. */
	round: number;
};

export function body(pose: Pose) {
	const knee = from(pose.at, pose.shin, shin);
	const hip = from(knee, -pose.thigh, thigh);
	// The spine bends evenly: its low end leans less than the trunk, its top end more.
	const steps = 14;
	const angle = (u: number) => pose.lean + pose.round * (2 * u - 1);
	const line: { at: Vec2; angle: number }[] = [{ at: hip, angle: angle(0) }];
	for (let i = 1; i <= steps; i++)
		line.push({
			at: from(line[i - 1].at, angle((i - 0.5) / steps), spine / steps),
			angle: angle(i / steps)
		});
	const top = line[steps];
	const shoulder = line[steps - 2].at;
	/** A point off the trunk's middle line: ahead of it, and further up along it. */
	const beside = (p: { at: Vec2; angle: number }, ahead: number, up = 0): Vec2 =>
		from(from(p.at, p.angle + 90, ahead), p.angle, up);
	const neck = beside(top, 1, 4);
	const head = beside(top, 2, 20);
	return { knee, hip, line, top, shoulder, neck, head, beside };
}
export type Body = ReturnType<typeof body>;

/** Where an elbow goes for a hand that has to be at `hand`; `out` picks the side it points to. */
export function reach(shoulder: Vec2, hand: Vec2, out: 1 | -1): { elbow: Vec2; hand: Vec2 } {
	const [dx, dy] = [hand[0] - shoulder[0], hand[1] - shoulder[1]];
	const far = Math.hypot(dx, dy) || 1;
	const span = clamp(far, Math.abs(upperArm - forearm) + 1, upperArm + forearm - 0.5);
	const along = (span ** 2 + upperArm ** 2 - forearm ** 2) / (2 * span);
	const off = Math.sqrt(Math.max(0, upperArm ** 2 - along ** 2)) * out;
	const [ux, uy] = [dx / far, dy / far];
	return {
		elbow: [shoulder[0] + ux * along - uy * off, shoulder[1] + uy * along + ux * off],
		hand: [shoulder[0] + ux * span, shoulder[1] + uy * span]
	};
}

/** How far the back of the head, the upper back and the seat are from the middle line. */
const behind = 15;
/** A stick held against the back: it rests on the upper back and the head. */
export function stick(b: Body) {
	const upper = b.line[11];
	const touch = {
		head: b.beside(b.top, -behind, 20),
		upper: b.beside(upper, -behind),
		seat: b.beside(b.line[0], -behind)
	};
	const [dx, dy] = [touch.head[0] - touch.upper[0], touch.head[1] - touch.upper[1]];
	const size = Math.hypot(dx, dy);
	const [ux, uy] = [dx / size, dy / size];
	const on = (d: number): Vec2 => [touch.upper[0] + ux * d, touch.upper[1] + uy * d];
	/** How far off the stick the seat is: the gap that opens when the back rounds. */
	const gap = Math.abs(
		(touch.seat[0] - touch.upper[0]) * uy - (touch.seat[1] - touch.upper[1]) * ux
	);
	return { touch, from: on(-88), to: on(46), low: on(-40), high: on(26), gap };
}

/** The seat is still on the stick, so the back is flat. */
export const touching = (b: Body) => stick(b).gap < 3.2;

/** Standing to hinged: the hips go back while the shins stay upright. */
export const hinged = (at: Vec2, lean: number, round = 0): Pose => ({
	at,
	shin: lerp(0, 5, clamp(lean / 75)),
	thigh: lerp(0, 33, clamp(lean / 75) ** 0.8),
	lean,
	round
});
/** How far you lean once your seat reaches a wall about a foot behind you. */
export const wallLean = 58;
/** Where that wall is, for somebody standing at `at`. */
export const wallAt = (at: Vec2) => {
	const b = body(hinged(at, wallLean));
	return b.beside(b.line[0], -behind - 1.4)[0];
};
/** Standing to squatting: the knees go forward and the hips drop. */
export const squatted = (at: Vec2, t: number): Pose => ({
	at,
	shin: lerp(0, 40, t),
	thigh: lerp(0, 54, t),
	lean: lerp(0, 36, t),
	round: 0
});
