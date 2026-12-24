import { error } from '@sveltejs/kit';
import { lessonIds } from '#lib/kitchen/lessons/index.js';
import type { PageLoad } from './$types.js';

/** A lesson as its own page: what cook mode's link opens without JavaScript, or in a new tab. */
export const load: PageLoad = ({ params, url }) => {
	const id = lessonIds.find((known) => known === params.id);
	if (!id) error(404, 'Lesson not found.');
	const recipe = url.searchParams.get('recipe') ?? '';
	const step = url.searchParams.get('step') ?? '';
	const back =
		/^[a-z0-9_-]{1,120}$/i.test(recipe) && /^[1-9]\d{0,3}$/.test(step)
			? { href: `/food/recipes/${recipe}/cook?step=${step}`, label: `Step ${step}` }
			: { href: '/food/cook', label: 'Cook' };
	return { id, back };
};
