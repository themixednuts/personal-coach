/** The movement lessons. `coach-core`'s `lesson.rs` decides which exercises offer which. */
export const moveLessonIds = ['hinge', 'brace'] as const;
export type MoveLessonId = (typeof moveLessonIds)[number];

const source = {
	florida: {
		name: 'University of Florida Extension',
		url: 'https://blogs.ifas.ufl.edu/orangeco/?p=18347'
	},
	ace: {
		name: 'American Council on Exercise',
		url: 'https://www.acefitness.org/continuing-education/prosource/september-2015/5579/technique-series-how-to-deadlift/'
	},
	usc: {
		name: 'University of Southern California',
		url: 'https://yoga.usc.edu/wp-content/uploads/2025/09/Abdominal-Bracing-and-Sternal-Crunch.pdf'
	},
	penn: {
		name: 'Penn State Extension',
		url: 'https://extension.psu.edu/balance-breathing-and-flexibility'
	}
};

export const moveLessons: Record<
	MoveLessonId,
	{ title: string; about: string; sources: readonly { name: string; url: string }[] }
> = {
	hinge: {
		title: 'How to hinge at the hips',
		about: 'Bend at the hips and keep your back flat',
		sources: [source.florida, source.ace]
	},
	brace: {
		title: 'How to brace',
		about: 'Stiffen your middle, and still breathe',
		sources: [source.usc, source.penn]
	}
};
