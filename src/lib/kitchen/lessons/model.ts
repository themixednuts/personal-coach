/**
 * What each lesson's picture shows for a control's position, and which words go with it. The
 * positions are places on a slider, never minutes or degrees: real ones depend on the food, the
 * pan and the stove, and the lesson says so.
 */
import { clamp, ramp } from './geometry.js';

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
		text: 'Keep going until no brown is left. The root stays on.'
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
			id: 'hard',
			tone: 'over',
			word: 'Too high',
			title: 'Boiling hard under the lid',
			text: 'A lid holds the heat in. Turn the burner down once you cover the pot.'
		};
	return {
		id: 'boil',
		tone: 'right',
		word: 'Boil',
		title: 'Big bubbles all over, nonstop',
		text: 'At a full boil, stirring doesn’t stop them. Turn the heat down to get back to a simmer.'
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
			title: 'Below a simmer',
			text: 'Nothing breaks the surface. Turn it up until bubbles rise.'
		},
		mid: {
			id: 'mid',
			tone: 'right',
			word: 'Simmer',
			title: 'Gentle bubbles cook them through',
			text: 'They’re done when a fork slides in easily.'
		},
		high: {
			id: 'high',
			tone: 'early',
			word: 'Turn it down',
			title: 'A boil is only the start',
			text: 'Once the water boils, turn it down and let them simmer.'
		}
	},
	pasta: {
		low: {
			id: 'low',
			tone: 'early',
			word: 'Too low',
			title: 'The water isn’t ready',
			text: 'Wait for a boil before the pasta goes in.'
		},
		mid: {
			id: 'mid',
			tone: 'right',
			word: 'Fine too',
			title: 'A simmer cooks pasta as well',
			text: 'Start it in boiling water, and stir now and then so it doesn’t stick.'
		},
		high: {
			id: 'high',
			tone: 'right',
			word: 'Boil',
			title: 'Pasta can take a full boil',
			text: 'Add it a little at a time so the boil doesn’t stop. Stir so it doesn’t stick, and leave the lid off.'
		}
	},
	egg: {
		low: {
			id: 'low',
			tone: 'right',
			word: 'Poach',
			title: 'Bubbles stay on the bottom',
			text: 'The surface hardly moves, which suits an egg or a piece of fish.'
		},
		mid: {
			id: 'mid',
			tone: 'right',
			word: 'Gentle is fine',
			title: 'A quiet simmer works too',
			text: 'Don’t stir or swirl the water.'
		},
		high: {
			id: 'high',
			tone: 'over',
			word: 'Too rough',
			title: 'Don’t boil a poached egg',
			text: 'Boiling is too hard on delicate food. Turn it down until the water is quiet.'
		}
	}
};
export const potLevel = (heat: number) => (heat < 0.3 ? 'low' : heat < 0.66 ? 'mid' : 'high');
export const readPot = (food: PotFood, heat: number): Reading => wants[food][potLevel(heat)];

// ---- Low, medium or high heat ----

export const heats = ['low', 'medium', 'high'] as const;
export type Heat = (typeof heats)[number];

/** Chopped onion after `time` on this heat: how soft and see-through, and how brown. */
export function onion(heat: Heat, time: number) {
	if (heat === 'low') return { soft: ramp(time, 0.05, 0.75), brown: 0.06 * ramp(time, 0.6, 1) };
	if (heat === 'medium')
		return { soft: ramp(time, 0.04, 0.5), brown: 0.52 * ramp(time, 0.45, 1.05) };
	return { soft: 0.4 * ramp(time, 0.1, 1), brown: 0.98 * ramp(time, 0.12, 1) };
}

export function readOnion(heat: Heat, time: number): Reading {
	const { soft, brown } = onion(heat, time);
	if (heat === 'high') {
		if (brown < 0.12)
			return {
				id: 'raw',
				tone: 'early',
				word: 'Just in',
				title: 'White and firm',
				text: 'Watch the edges. On high, they color first.'
			};
		if (brown < 0.62)
			return {
				id: 'edges',
				tone: 'over',
				word: 'Too fast',
				title: 'Brown outside, firm inside',
				text: 'The outside colors before the inside has cooked. Turn it down.'
			};
		return {
			id: 'burnt',
			tone: 'over',
			word: 'Burnt',
			title: 'Black edges, still firm inside',
			text: 'High heat is for quick cooking that never stops moving, like a stir-fry.'
		};
	}
	if (soft < 0.35)
		return {
			id: 'raw',
			tone: 'early',
			word: 'Just in',
			title: 'White and firm',
			text: 'The heat hasn’t reached the middle yet.'
		};
	if (soft < 0.92)
		return {
			id: 'softening',
			tone: 'early',
			word: 'Getting there',
			title: 'The pieces start to look clear',
			text:
				heat === 'low'
					? 'A lid keeps their moisture in, so they don’t dry out and burn.'
					: 'Stir often, so every piece gets its turn on the bottom.'
		};
	if (heat === 'low')
		return {
			id: 'soft',
			tone: 'right',
			word: 'Soft',
			title: 'Soft and see-through, still pale',
			text: 'That’s what “soften” and “until translucent” mean. Low heat gets there without browning.'
		};
	if (brown < 0.24)
		return {
			id: 'clear',
			tone: 'right',
			word: 'Soft',
			title: 'Soft and see-through',
			text: 'Stop here if the recipe says “translucent”. Any longer and they start to brown.'
		};
	return {
		id: 'golden',
		tone: 'right',
		word: 'Golden',
		title: 'Golden, softer and sweeter',
		text: 'That’s “cook until golden”. If the edges get dark, turn it down.'
	};
}

export const jobs = ['simmer', 'saute', 'stirFry'] as const;
export type Job = (typeof jobs)[number];
/** Where on the burner's dial each job belongs. */
export const dial: Record<Job, readonly [from: number, to: number]> = {
	simmer: [0.15, 0.42],
	saute: [0.42, 0.78],
	stirFry: [0.78, 1]
};

const jobWords: Record<Job, Record<'under' | 'in' | 'above', Omit<Reading, 'id' | 'tone'>>> = {
	simmer: {
		under: {
			word: 'Too low',
			title: 'Nothing breaks the surface',
			text: 'Turn it up until small bubbles rise.'
		},
		in: {
			word: 'Low',
			title: 'Small bubbles, here and there',
			text: 'Low or medium-low holds a simmer.'
		},
		above: {
			word: 'Too high',
			title: 'Now it boils',
			text: 'Turn it down and wait for the bubbles to get small.'
		}
	},
	saute: {
		under: {
			word: 'Too low',
			title: 'They soften and stay pale',
			text: 'Good for “soften”. For color, turn it up.'
		},
		in: {
			word: 'Medium',
			title: 'They sizzle and slowly turn golden',
			text: 'Medium to medium-high cooks small pieces through while they brown.'
		},
		above: {
			word: 'Too high',
			title: 'The outside burns first',
			text: 'The middle isn’t cooked yet when the outside is dark.'
		}
	},
	stirFry: {
		under: {
			word: 'Too low',
			title: 'Not hot enough to be quick',
			text: 'A stir-fry is done in a few minutes on high. That keeps vegetables crisp.'
		},
		in: {
			word: 'High',
			title: 'Hot, quick and always moving',
			text: 'Cut everything to one size, and keep lifting and turning it.'
		},
		above: { word: '', title: '', text: '' }
	}
};
export function readJob(job: Job, burner: number): Reading {
	const [from, to] = dial[job];
	const at = burner < from ? 'under' : burner <= to ? 'in' : 'above';
	return {
		id: `${job}-${at}`,
		tone: at === 'in' ? 'right' : at === 'under' ? 'early' : 'over',
		...jobWords[job][at]
	};
}

// ---- Slices, sticks and cubes ----

/** Where along the slider the knife takes the round side off, and the food rolls onto the flat. */
export const flatStages = { cut: 0.2, roll: 0.62, done: 0.9 };
export function readFlat(at: number): Reading {
	if (at < flatStages.cut)
		return {
			id: 'rolls',
			tone: 'over',
			word: 'It rolls',
			title: 'A round side won’t sit still',
			text: 'Give it a flat side to sit on before you cut anything else.'
		};
	if (at < flatStages.roll)
		return {
			id: 'trim',
			tone: 'early',
			word: 'One cut',
			title: 'Take a slice off one side',
			text: 'Curl your fingertips back, and cut straight down.'
		};
	if (at < flatStages.done)
		return {
			id: 'roll',
			tone: 'early',
			word: 'Turn it',
			title: 'Roll it onto the flat side',
			text: 'Now the cut side is on the board.'
		};
	return {
		id: 'steady',
		tone: 'right',
		word: 'Steady',
		title: 'It stays put',
		text: 'For neat sticks and cubes, take the other round sides off the same way.'
	};
}

export const cubeSizes = ['eighth', 'quarter', 'threeQuarter'] as const;
export type CubeSize = (typeof cubeSizes)[number];
export const cutStages = { slices: 0.02, stack: 0.32, sticks: 0.48, cubes: 0.74 };

export function readCut(size: CubeSize, at: number): Reading {
	if (at < cutStages.slices)
		return {
			id: 'block',
			tone: 'early',
			word: 'Set up',
			title: 'Flat side down',
			text: 'Pick a size, then move the knife. Every cube starts as a slice and then a stick.'
		};
	if (at < cutStages.stack)
		return {
			id: 'slices',
			tone: 'right',
			word: 'Slices',
			title: 'Cut straight down into slices',
			text: 'How thick you make them sets the size of everything after.'
		};
	if (at < cutStages.sticks)
		return {
			id: 'stack',
			tone: 'right',
			word: 'Stack',
			title: 'Lay the slices on top of each other',
			text: 'Or cut them one at a time, if the pile slides.'
		};
	if (at < cutStages.cubes)
		return {
			id: `sticks-${size}`,
			tone: 'right',
			word: size === 'eighth' ? 'Julienne' : 'Sticks',
			title: 'Cut the stack into sticks',
			text:
				size === 'eighth'
					? 'Sticks ⅛ inch wide look like matchsticks. A recipe calls them julienne.'
					: 'Make them as wide as the slices are thick.'
		};
	return {
		id: `cubes-${size}`,
		tone: 'right',
		word: { eighth: 'Tiny dice', quarter: 'Small dice', threeQuarter: 'Large dice' }[size],
		title: 'Cut across the sticks',
		text: {
			eighth: 'Same width again. Smaller than this, a recipe says “mince”.',
			quarter: 'Same width again, and you have cubes. Small ones cook faster.',
			threeQuarter: 'Same width again. Big cubes take longer, so give them a head start.'
		}[size]
	};
}

// ---- Is it cooked? ----

export const meats = ['poultry', 'ground', 'whole'] as const;
export type Meat = (typeof meats)[number];
/** Safe minimum temperatures inside, in °F and °C (foodsafety.gov, FDA). */
export const safe: Record<Meat, { f: number; c: number }> = {
	poultry: { f: 165, c: 74 },
	ground: { f: 160, c: 71 },
	whole: { f: 145, c: 63 }
};

/** How far in the tip has to be: from here the thickest part starts, and there it is past it. */
export const spot: Record<Meat, readonly [from: number, to: number]> = {
	poultry: [0.45, 0.8],
	ground: [0.38, 0.66],
	whole: [0.4, 0.68]
};
const past: Record<Meat, Pick<Reading, 'title' | 'text'>> = {
	poultry: {
		title: 'The tip touches the bone',
		text: 'Pull it back a little. Keep it off bone, fat and gristle.'
	},
	ground: {
		title: 'It’s nearly out the other side',
		text: 'Pull it back until the tip is in the center.'
	},
	whole: {
		title: 'It went past the middle',
		text: 'Pull it back until the tip is in the center of the thickest part.'
	}
};
export function readSpot(meat: Meat, at: number): Reading {
	const [from, to] = spot[meat];
	if (at < from)
		return {
			id: `${meat}-shallow`,
			tone: 'early',
			word: 'Go deeper',
			title: 'The tip is near the edge',
			text: 'The outside cooks first, so a number from here says nothing about the middle.'
		};
	if (at > to) return { id: `${meat}-past`, tone: 'over', word: 'Too far', ...past[meat] };
	return {
		id: `${meat}-right`,
		tone: 'right',
		word: 'Read it here',
		...{
			poultry: {
				title: 'The thickest part, clear of the bone',
				text: 'For a whole bird, check the inner thigh, the inner wing and the thick part of the breast.'
			},
			ground: {
				title: 'In from the side, to the center',
				text: 'A patty is too thin to check from the top. Thin chops and chicken breasts work the same way.'
			},
			whole: {
				title: 'The center of the thickest part',
				text: 'Check a second spot too, to be sure it cooked evenly.'
			}
		}[meat]
	};
}

/** The thermometer in the second scene runs from 100 to 180 °F. */
export const degrees = (at: number) => Math.round(100 + at * 80);
export const celsius = (f: number) => Math.round(((f - 32) * 5) / 9);
/** Browned enough inside to look done. */
export const looksDone = 148;

export function readDegrees(meat: Meat, f: number): Reading {
	const min = `${safe[meat].f} °F (${safe[meat].c} °C)`;
	if (f < safe[meat].f) {
		if (meat === 'ground' && f >= looksDone)
			return {
				id: 'ground-brown',
				tone: 'over',
				word: 'Not safe yet',
				title: 'Brown all through, and still not safe',
				text: 'In a USDA study, over a quarter of fresh patties turned brown before 160 °F. Go by the number.'
			};
		return {
			id: `${meat}-under`,
			tone: 'early',
			word: 'Not safe yet',
			title: 'Keep cooking',
			text: {
				poultry: `Chicken, turkey and other poultry need ${min}, whatever color they are.`,
				ground: `Ground beef, pork and lamb need ${min}. Ground poultry needs 165 °F (74 °C).`,
				whole: `Steaks, chops and roasts of beef, pork, veal and lamb need ${min}, and then a rest.`
			}[meat]
		};
	}
	return {
		id: `${meat}-safe`,
		tone: 'right',
		...{
			poultry: {
				word: 'Safe',
				title: 'It reached 165 °F',
				text: 'It can still look a little pink. If the thermometer says 165 °F, it’s safe.'
			},
			ground: {
				word: 'Safe',
				title: 'It reached 160 °F',
				text: 'Some patties stay pink even now. The number counts, not the color.'
			},
			whole: {
				word: 'Now rest it',
				title: 'Take it off the heat for 3 minutes',
				text: 'The rest is part of making it safe, so don’t cut it before then. Pink inside is fine.'
			}
		}[meat]
	};
}
