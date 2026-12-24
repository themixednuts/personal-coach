/**
 * What each lesson's picture shows for a control's position, and which words go with it. The
 * positions are places on a slider, never minutes or degrees: real ones depend on the food, the
 * pan and the stove, and the lesson says so.
 */
import { clamp } from './geometry.js';

/** `early` and `over` are the two ways to miss; `right` is what to look for. */
export type Tone = 'early' | 'right' | 'over';
export type Reading = { id: string; tone: Tone; word: string; title: string; text: string };

const pick = <T extends { upTo: number }>(steps: readonly T[], value: number) =>
	steps.find((s) => value <= s.upTo) ?? steps[steps.length - 1];

// ---- Searing ----

const oil: readonly (Reading & { upTo: number })[] = [
	{
		upTo: 0.3,
		id: 'still',
		tone: 'early',
		word: 'Not yet',
		title: 'The oil sits in one small pool',
		text: 'The pan is cold. Food put in now sticks and stews in its own juice.'
	},
	{
		upTo: 0.58,
		id: 'loose',
		tone: 'early',
		word: 'Almost',
		title: 'The oil runs thin',
		text: 'Tilt the pan: it slides like water and barely coats the bottom. Give it a little longer.'
	},
	{
		upTo: 0.8,
		id: 'shimmer',
		tone: 'right',
		word: 'Ready',
		title: 'The oil shimmers',
		text: 'It has spread into a thin film, and fine ripples catch the light. Lay the food in now.'
	},
	{
		upTo: 1,
		id: 'smoke',
		tone: 'over',
		word: 'Too hot',
		title: 'The oil smokes',
		text: 'Turn the burner off and let the pan cool. If the oil ever catches fire, cover the pan with a lid or a baking sheet: that puts it out.'
	}
];
export const readOil = (heat: number): Reading => pick(oil, heat);

export type SearHeat = 'low' | 'medium' | 'high';
const pace: Record<SearHeat, number> = { low: 0.2, medium: 1, high: 2.3 };

/** The underside after `time` (0..1 along the slider) on this heat. */
export function sear(heat: SearHeat, time: number) {
	const brown = clamp(time * pace[heat] * 0.8, 0, 1);
	return {
		/** 0 raw, about 0.5 golden, 1 black. */
		brown,
		/** Juice collects when the pan can't dry the surface. */
		wet: heat === 'low' ? clamp(time * 1.3) : clamp(0.25 - brown) * 0.6,
		/** Meat grips the pan until the crust forms. */
		grips: brown < 0.38,
		/** How far cooking has crept up from the pan. */
		cooked: clamp(time * (heat === 'low' ? 0.5 : heat === 'medium' ? 0.6 : 0.42))
	};
}

export function readSear(heat: SearHeat, time: number): Reading {
	const { brown } = sear(heat, time);
	if (heat === 'low' && time > 0.4)
		return {
			id: 'steams',
			tone: 'early',
			word: 'Too cool',
			title: 'It steams instead of browning',
			text: 'The pan can’t dry off the juice, so the meat turns gray. Use more heat, and pat the meat dry before it goes in.'
		};
	if (brown < 0.2)
		return {
			id: 'pale',
			tone: 'early',
			word: 'Leave it',
			title: 'Pale, and stuck to the pan',
			text: 'Pulling now tears it. Don’t move it while the crust forms.'
		};
	if (brown < 0.38)
		return {
			id: 'patchy',
			tone: 'early',
			word: 'Almost',
			title: 'Brown in patches, still gripping',
			text: 'If it holds on when you lift an edge, leave it a little longer.'
		};
	if (brown < 0.66)
		return {
			id: 'golden',
			tone: 'right',
			word: 'Turn it',
			title: 'Golden brown, and it lets go',
			text: 'An even crust comes away from the pan by itself. Turn it once.'
		};
	return {
		id: 'burnt',
		tone: 'over',
		word: 'Too far',
		title: 'Black patches taste bitter',
		text:
			heat === 'high'
				? 'High heat burns the outside while the middle is still raw. Turn it down.'
				: 'Turn it sooner next time, or lower the heat.'
	};
}

// ---- Dicing ----

const prep: readonly (Reading & { upTo: number })[] = [
	{
		upTo: 0.14,
		id: 'root',
		tone: 'right',
		word: 'Look',
		title: 'Find the root end',
		text: 'It’s the hairy one. The root holds the layers together, so it stays on.'
	},
	{
		upTo: 0.35,
		id: 'trim',
		tone: 'right',
		word: 'First cut',
		title: 'Cut off the stem end',
		text: 'That’s the end across from the root. Now the onion has a flat side to stand on.'
	},
	{
		upTo: 0.65,
		id: 'halve',
		tone: 'right',
		word: 'Halve it',
		title: 'Stand it up and cut down through the root',
		text: 'Go through the middle of the root, so each half keeps a piece of it.'
	},
	{
		upTo: 0.8,
		id: 'open',
		tone: 'right',
		word: 'Look',
		title: 'Every layer meets at the root',
		text: 'Without the root they slide apart while you cut.'
	},
	{
		upTo: 0.96,
		id: 'peel',
		tone: 'right',
		word: 'Peel',
		title: 'Pull off the brown layers',
		text: 'Start at the cut stem end and peel back toward the root.'
	},
	{
		upTo: 1,
		id: 'flat',
		tone: 'right',
		word: 'Ready',
		title: 'Lay it flat side down',
		text: 'A flat side can’t roll. A round onion can.'
	}
];
export const readPrep = (at: number): Reading => pick(prep, at);

export function readClaw(curl: number): Reading {
	if (curl < 0.4)
		return {
			id: 'flat',
			tone: 'over',
			word: 'Not safe',
			title: 'Your fingertip is under the blade',
			text: 'Flat fingers reach past the spot you’re about to cut.'
		};
	if (curl < 0.8)
		return {
			id: 'half',
			tone: 'early',
			word: 'Almost',
			title: 'The fingertip still leads',
			text: 'Keep curling until the knuckle is the closest part to the knife.'
		};
	return {
		id: 'claw',
		tone: 'right',
		word: 'Safe grip',
		title: 'Your knuckle guides the blade',
		text: 'Fingertips and thumb are tucked behind it. Slide the claw back a little for each cut.'
	};
}

/** Cuts in the dice lesson: towards the root first, then across. */
export const lengthwise = 5;
export const crosswise = 7;
/** Where the first run of cuts ends along the slider. */
export const turnAt = 0.42;

export function readDice(at: number): Reading {
	if (at < 0.02)
		return {
			id: 'start',
			tone: 'early',
			word: 'Set up',
			title: 'Flat side down, root end on',
			text: 'Hold it with the claw, and keep the root away from the knife.'
		};
	if (at <= turnAt)
		return {
			id: 'lengthwise',
			tone: 'right',
			word: 'First cuts',
			title: 'Cut toward the root, not through it',
			text: 'Stop about half an inch short, so the half stays in one piece.'
		};
	if (at < 0.985)
		return {
			id: 'crosswise',
			tone: 'right',
			word: 'Then across',
			title: 'Turn the knife and slice across',
			text: 'Each slice falls apart into dice. The layers do the third cut for you.'
		};
	return {
		id: 'done',
		tone: 'right',
		word: 'Done',
		title: 'Stop at the root',
		text: 'Leave the root end. The space between your cuts set the size of the dice.'
	};
}

/** How brown a piece is after `time`: small pieces burn while big ones have barely started. */
export const pieceBrown = (time: number, size: number) =>
	clamp(time * 0.52 * (12 / size) ** (size > 12 ? 2 : 1.1), 0, 1);

export function readEven(time: number): Reading {
	if (time < 0.25)
		return {
			id: 'raw',
			tone: 'early',
			word: 'Just in',
			title: 'Same onion, cut two ways',
			text: 'Both pans get the same heat for the same time.'
		};
	if (time < 0.65)
		return {
			id: 'apart',
			tone: 'early',
			word: 'Partway',
			title: 'The small pieces race ahead',
			text: 'On the right, bits are browning while the big ones are still raw.'
		};
	return {
		id: 'even',
		tone: 'right',
		word: 'Compare',
		title: 'Even dice finish together',
		text: 'On the right, some pieces are burnt and some are undercooked. Even matters more than small.'
	};
}

// ---- Simmer and boil ----

/** A lid keeps heat in, so the same burner setting cooks harder under it. */
export const waterHeat = (burner: number, lid: boolean) => clamp(burner + (lid ? 0.26 : 0));

export function readWater(burner: number, lid: boolean): Reading {
	const heat = waterHeat(burner, lid);
	if (heat < 0.3)
		return {
			id: 'steam',
			tone: 'early',
			word: 'Not yet',
			title: 'Steam, but no bubbles',
			text: 'Tiny bubbles may cling to the bottom. Nothing breaks the surface.'
		};
	if (heat < 0.66)
		return {
			id: 'simmer',
			tone: 'right',
			word: 'Simmer',
			title: 'Small bubbles, here and there',
			text: lid
				? 'Lift the lid now and then to check. Under a lid it takes less heat to stay here.'
				: 'They rise and break gently. This is what “simmer” in a recipe means.'
		};
	if (lid && heat > 0.92)
		return {
			id: 'spits',
			tone: 'over',
			word: 'Too high',
			title: 'The lid rattles and water spits out',
			text: 'A lid holds the heat in. Turn the burner down as soon as you cover the pot.'
		};
	return {
		id: 'boil',
		tone: 'right',
		word: 'Boil',
		title: 'Big bubbles all over, nonstop',
		text: 'Stirring doesn’t stop them. Turn the heat down to get back to a simmer.'
	};
}

export const potFoods = ['potatoes', 'pasta', 'egg'] as const;
export type PotFood = (typeof potFoods)[number];

const wants: Record<PotFood, Record<'low' | 'mid' | 'high', Reading>> = {
	potatoes: {
		low: {
			id: 'low',
			tone: 'early',
			word: 'Too low',
			title: 'They sit in warm water',
			text: 'With no bubbles at all they take much longer to soften.'
		},
		mid: {
			id: 'mid',
			tone: 'right',
			word: 'Simmer',
			title: 'The pieces keep their edges',
			text: 'Gentle bubbles cook them without knocking them about. Soups and stews work the same way.'
		},
		high: {
			id: 'high',
			tone: 'over',
			word: 'Too rough',
			title: 'The edges break off',
			text: 'A hard boil bangs the pieces together, and the bits cloud the water.'
		}
	},
	pasta: {
		low: {
			id: 'low',
			tone: 'early',
			word: 'Too low',
			title: 'It sinks and sticks together',
			text: 'Still water lets the pieces settle on each other.'
		},
		mid: {
			id: 'mid',
			tone: 'early',
			word: 'Not enough',
			title: 'Some of it still clumps',
			text: 'Turn it up, and stir while you wait.'
		},
		high: {
			id: 'high',
			tone: 'right',
			word: 'Boil',
			title: 'It tumbles and stays apart',
			text: 'A full boil keeps the pasta moving. Stir it in the first minute too.'
		}
	},
	egg: {
		low: {
			id: 'low',
			tone: 'right',
			word: 'Below a simmer',
			title: 'The white stays in one piece',
			text: 'Poaching wants hot water that hardly moves, never a boil.'
		},
		mid: {
			id: 'mid',
			tone: 'early',
			word: 'A bit much',
			title: 'The edges start to fray',
			text: 'Turn it down until the bubbles stop breaking the surface.'
		},
		high: {
			id: 'high',
			tone: 'over',
			word: 'Too rough',
			title: 'The white tears into strands',
			text: 'Boiling water pulls the egg apart before it can set.'
		}
	}
};
export const potLevel = (heat: number) => (heat < 0.3 ? 'low' : heat < 0.66 ? 'mid' : 'high');
export const readPot = (food: PotFood, heat: number): Reading => wants[food][potLevel(heat)];
