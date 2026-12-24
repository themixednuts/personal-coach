import { error } from '@sveltejs/kit';
import { lessonIds } from '#lib/kitchen/lessons/index.js';
import { rememberLesson } from '#lib/server/lessons.js';
import type { PageServerLoad } from './$types.js';

/** A lesson as its own page: from the list, and what cook mode's link opens without JavaScript. */
export const load: PageServerLoad = (event) => {
	const { params, url } = event;
	const id = lessonIds.find((known) => known === params.id);
	if (!id) error(404, 'Lesson not found.');
	rememberLesson(event, id);
	const recipe = url.searchParams.get('recipe') ?? '';
	const step = url.searchParams.get('step') ?? '';
	const back =
		/^[a-z0-9_-]{1,120}$/i.test(recipe) && /^[1-9]\d{0,3}$/.test(step)
			? { href: `/food/recipes/${recipe}/cook?step=${step}`, label: `Step ${step}` }
			: { href: '/food/lessons', label: 'Cooking lessons' };
	return { id, back };
};
