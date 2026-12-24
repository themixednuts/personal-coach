/** The cooking lessons. `coach-core`'s `lesson.rs` decides which steps offer which. */
export const lessonIds = ['sear', 'dice', 'simmer'] as const;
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
	fda: { name: 'FDA', url: 'https://www.fda.gov/food/buy-store-serve-safe-food/safe-food-handling' }
} satisfies Record<string, Source>;

/** `about` is what the lesson shows, said on the button that opens it. */
export const lessons: Record<
	LessonId,
	{ title: string; about: string; sources: readonly Source[] }
> = {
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
		sources: [source.missState, source.utahWet]
	}
};

/** Where a lesson opens as its own page, and the step it goes back to. */
export const lessonHref = (id: LessonId, recipeId: string, step: number) =>
	`/food/lessons/${id}?recipe=${encodeURIComponent(recipeId)}&step=${step}`;
