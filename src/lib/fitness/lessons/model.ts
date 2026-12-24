/**
 * What each movement lesson shows for a control's position, and the words for it. The positions
 * are places on a slider, never degrees to aim for: how far a body bends is its own.
 */
import { clamp } from '#lib/lessons/geometry.js';
import type { Reading } from '#lib/lessons/reading.js';
import { body, hinged, squatted, touching, wallLean, type Pose } from './body.js';

/** Where the figure stands in its picture. */
const at = [158, 218] as const;

// ---- Hips back ----

export type Way = 'hips' | 'knees';
export const reachBack = (way: Way, t: number): Pose =>
	way === 'hips' ? hinged(at, wallLean * t) : squatted(at, t);

export function readReach(way: Way, t: number): Reading {
	if (t < 0.08)
		return {
			id: 'stand',
			tone: 'early',
			word: 'Start',
			title: 'Stand with your back to a wall',
			text: 'About a foot away from it, feet as wide as your shoulders.'
		};
	if (way === 'knees')
		return {
			id: 'squat',
			tone: 'over',
			word: 'That’s a squat',
			title: 'Your knees go forward and your hips drop',
			text: 'You never reach the wall. Good for a squat, but a hinge starts at the hips.'
		};
	if (t < 0.92)
		return {
			id: 'back',
			tone: 'early',
			word: 'Keep going',
			title: 'Reach for the wall with your butt',
			text: 'Your hips move first. Keep your knees slightly bent.'
		};
	return {
		id: 'wall',
		tone: 'right',
		word: 'That’s a hinge',
		title: 'Your butt touches the wall',
		text: 'The bend is at your hips, not in your back. Push your hips forward to stand up.'
	};
}

// ---- The stick ----

export type Flex = 'stiff' | 'loose';
/** How far each can lean before the back has to round to get lower. */
const limit: Record<Flex, number> = { stiff: 42, loose: 68 };
const deepest = 84;
/** Going lower: from the hips while they can, and then from the back. */
export function lower(flex: Flex, t: number): Pose {
	const lean = deepest * t;
	return hinged(at, Math.min(lean, limit[flex]), Math.max(0, lean - limit[flex]) * 0.85);
}

export function readLower(flex: Flex, t: number): Reading {
	const pose = lower(flex, t);
	if (!touching(body(pose)))
		return {
			id: `${flex}-round`,
			tone: 'over',
			word: 'Too low',
			title: 'The stick lifts off your butt',
			text: 'Your hips have stopped, so your back rounds to get lower. Go back up until all three spots touch.'
		};
	if (t < 0.08)
		return {
			id: 'tall',
			tone: 'early',
			word: 'Set up',
			title: 'The stick touches three spots',
			text: 'The back of your head, your upper back and your butt. A broom works.'
		};
	if (pose.lean < limit[flex] - 9)
		return {
			id: 'down',
			tone: 'early',
			word: 'Keep going',
			title: 'All three still touch',
			text: 'Your back stays flat while your hips go back.'
		};
	return {
		id: `${flex}-depth`,
		tone: 'right',
		word: 'Your depth',
		title: 'You feel a stretch behind your thighs',
		text:
			flex === 'stiff'
				? 'This is low enough for now. You’ll get lower as you practice.'
				: 'This is as low as your hips go. Come back up slowly.'
	};
}

// ---- Bracing ----

export type Belly = 'brace' | 'suck';
export function readBelly(way: Belly, t: number): Reading {
	if (t < 0.15)
		return {
			id: 'soft',
			tone: 'early',
			word: 'Relaxed',
			title: 'Press your fingertips into your sides',
			text: 'Find the soft spot between your ribs and your hip bones.'
		};
	if (way === 'suck')
		return {
			id: 'suck',
			tone: 'over',
			word: 'Not this',
			title: 'Your stomach goes in',
			text: 'Nothing pushes back against your fingers. Don’t suck it in, stiffen it.'
		};
	if (t < 0.7)
		return {
			id: 'sides',
			tone: 'early',
			word: 'More',
			title: 'Your sides push your fingers out',
			text: 'Laugh once to feel it. That’s the push you want to hold.'
		};
	return {
		id: 'braced',
		tone: 'right',
		word: 'Braced',
		title: 'Firm in front, at the sides and in back',
		text: 'As if someone’s about to drop a weight on your stomach. It gets hard and sticks out a little.'
	};
}

export type Breath = 'breathe' | 'hold';
/** One lift, down and back up: where the body is and what the lungs do. */
export function lift(way: Breath, t: number) {
	const down = Math.sin(Math.PI * clamp(t)) ** 1.1;
	const lowering = t < 0.5;
	const moving = t >= 0.06 && t < 0.96;
	if (way === 'hold')
		return { pose: hinged(at, 58 * down), air: 1, flow: 0, flush: clamp((t - 0.06) / 0.6) };
	return {
		pose: hinged(at, 58 * down),
		air: 0.1 + 0.9 * (lowering ? t * 2 : 2 - t * 2),
		flow: moving ? (lowering ? -1 : 1) : 0,
		flush: 0
	};
}

export function readBreath(way: Breath, t: number): Reading {
	if (way === 'hold')
		return t < 0.06
			? {
					id: 'held-start',
					tone: 'over',
					word: 'Held',
					title: 'A full breath, held',
					text: 'It’s easy to do without noticing. Move the weight and see.'
				}
			: {
					id: 'held',
					tone: 'over',
					word: 'Don’t hold it',
					title: 'Holding your breath raises your blood pressure',
					text: 'Your muscles get less oxygen, too. You can stay braced and still breathe.'
				};
	if (t < 0.06)
		return {
			id: 'ready',
			tone: 'early',
			word: 'Start',
			title: 'Brace, then lower the weight',
			text: 'Stay firm the whole time. Only your breath changes.'
		};
	if (t < 0.5)
		return {
			id: 'in',
			tone: 'right',
			word: 'Breathe in',
			title: 'In on the way down',
			text: 'Lowering is the easy half.'
		};
	if (t < 0.96)
		return {
			id: 'out',
			tone: 'right',
			word: 'Breathe out',
			title: 'Out as you lift',
			text: 'This is the hard half, and when people hold their breath most.'
		};
	return {
		id: 'top',
		tone: 'right',
		word: 'Back up',
		title: 'Take the next breath on the way down',
		text: 'It works the same for a curl, a squat or a press: out on the hard part.'
	};
}
