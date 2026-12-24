/** The cooking lessons. `coach-core`'s `lesson.rs` decides which steps offer which. */
export const lessonIds = ['heat', 'cut', 'done', 'sear', 'dice', 'simmer'] as const;
export type LessonId = (typeof lessonIds)[number];

type Source = { name: string; url: string };
const source = {
	missState: {
		name: 'Mississippi State Extension',
		url: 'https://happyhealthy.extension.msstate.edu/cooking/cooking'
	},
	utahWet: {
		name: 'Utah State Extension',
		url: 'https://extension.usu.edu/fscreate/files/handout_moist_cooking.pdf'
	},
	virginia: {
		name: 'Virginia Tech Extension',
		url: 'https://pubs.ext.vt.edu/FST/FST-268/FST-268.html'
	},
	kentucky: {
		name: 'University of Kentucky Extension',
		url: 'https://publications.ca.uky.edu/sites/publications.ca.uky.edu/files/FCS3634.pdf'
	},
	idaho: {
		name: 'University of Idaho Extension',
		url: 'https://content-hub.uidaho.edu/api/public/content/2a52c57d369b4a43accffcbd587434bb?v=bd85a294'
	},
	purdue: {
		name: 'Purdue Extension',
		url: 'https://extension.purdue.edu/county/lawrence/com-dev/food-fun-4h/_docs/2023/july/knife_skills_and_practice.pdf'
	},
	fire: {
		name: 'U.S. Fire Administration',
		url: 'https://www.usfa.fema.gov/prevention/home-fires/prevent-fires/cooking/'
	},
	utahKnives: {
		name: 'Utah State Extension',
		url: 'https://ucanr.edu/sites/default/files/2024-02/393200.pdf'
	},
	montanaOnions: {
		name: 'Montana State Extension',
		url: 'https://www.montana.edu/extension/nutrition/nutrition-cooking-culture/food-fact-sheets/onions.html'
	},
	montanaPasta: {
		name: 'Montana State Extension',
		url: 'https://www.montana.edu/extension/buyeatlivebetter/other_nep_resources/fact_sheets/pastabilities/Factsheet_Pastabilities_.pdf'
	},
	oregon: {
		name: 'Oregon State Extension',
		url: 'https://extension.oregonstate.edu/imported-publication/sauteed-onions'
	},
	missOnions: {
		name: 'Mississippi State Extension on onions',
		url: 'https://extension.msstate.edu/blog/how-caramelize-onions'
	},
	illinois: {
		name: 'Illinois Extension, 4-H Cooking',
		url: 'https://extension.illinois.edu/sites/default/files/4h_cooking_201_book.pdf'
	},
	illinoisStirFry: {
		name: 'Illinois Extension on stir-frying',
		url: 'https://extension.illinois.edu/sites/default/files/4h_cooking_401_book.pdf'
	},
	arkansas: {
		name: 'Arkansas Extension',
		url: 'https://www.uaex.uada.edu/life-skills-wellness/food-nutrition/eating-well/arkansas-foods-blog/posts/Perfectly%20Poached%20Egg.pdf'
	},
	kansas: {
		name: 'Kansas State University',
		url: 'https://www.k-state.edu/lafene/services/nutrition/cooking/Cooking-Potatoes.pdf'
	},
	dakotaBoil: {
		name: 'North Dakota State Extension',
		url: 'https://www.ag.ndsu.edu/news/columns/prairie-fare/prairie-fare-jelly-jam-making-is-a-good-entry-point-into-home-food-preservation'
	},
	dakotaLid: {
		name: 'North Dakota State Extension on saving energy',
		url: 'https://www.ag.ndsu.edu/news/columns/prairie-fare/prairie-fare-save-energy-in-your-kitchen'
	},
	usdaThermometer: {
		name: 'USDA on thermometers',
		url: 'https://www.fsis.usda.gov/food-safety/safe-food-handling-and-preparation/food-safety-basics/food-thermometers'
	},
	usdaBurger: {
		name: 'USDA on the color of ground beef',
		url: 'https://www.fsis.usda.gov/food-safety/safe-food-handling-and-preparation/meat-fish/color-cooked-ground-beef-it-relates'
	},
	usdaColor: {
		name: 'USDA on the color of meat and poultry',
		url: 'https://www.fsis.usda.gov/food-safety/safe-food-handling-and-preparation/food-safety-basics/color-meat-and-poultry'
	},
	foodSafety: {
		name: 'FoodSafety.gov',
		url: 'https://www.foodsafety.gov/food-safety-charts/safe-minimum-internal-temperatures'
	},
	fda: { name: 'FDA', url: 'https://www.fda.gov/food/buy-store-serve-safe-food/safe-food-handling' }
} satisfies Record<string, Source>;

/** `about` is what the lesson shows, said on the button that opens it. */
export const lessons: Record<
	LessonId,
	{ title: string; about: string; sources: readonly Source[] }
> = {
	heat: {
		title: 'Low, medium or high?',
		about: 'What each heat does to an onion, and which one a job needs',
		sources: [
			source.montanaOnions,
			source.oregon,
			source.missOnions,
			source.missState,
			source.kentucky,
			source.illinoisStirFry
		]
	},
	cut: {
		title: 'Slices, sticks and cubes',
		about: 'One way to cut anything firm, in three steps',
		sources: [source.utahKnives, source.missState, source.illinois]
	},
	done: {
		title: 'Is it cooked?',
		about: 'Where the thermometer goes, and what it should say',
		sources: [
			source.foodSafety,
			source.fda,
			source.usdaThermometer,
			source.usdaBurger,
			source.usdaColor
		]
	},
	sear: {
		title: 'How to sear',
		about: 'When the oil is ready, and when to turn it',
		sources: [source.kentucky, source.idaho, source.fire, source.fda]
	},
	dice: {
		title: 'How to dice an onion',
		about: 'From a whole onion to even pieces',
		sources: [source.purdue, source.virginia, source.missState]
	},
	simmer: {
		title: 'Simmer or boil?',
		about: 'Tell them apart by the bubbles',
		sources: [
			source.missState,
			source.utahWet,
			source.dakotaBoil,
			source.dakotaLid,
			source.kansas,
			source.montanaPasta,
			source.arkansas
		]
	}
};

/** Where a lesson opens as its own page, and the step it goes back to. */
export const lessonHref = (id: LessonId, recipeId: string, step: number) =>
	`/food/lessons/${id}?recipe=${encodeURIComponent(recipeId)}&step=${step}`;
