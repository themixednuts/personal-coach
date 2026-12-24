import { error } from '@sveltejs/kit';
import { moveLessonIds } from '#lib/fitness/lessons/index.js';
import { rememberLesson } from '#lib/server/lessons.js';
import type { PageServerLoad } from './$types.js';

export const load: PageServerLoad = (event) => {
	const id = moveLessonIds.find((known) => known === event.params.id);
	if (!id) error(404, 'Lesson not found.');
	rememberLesson(event, id);
	const exercise = event.url.searchParams.get('exercise') ?? '';
	return {
		id,
		back: /^[a-z0-9-]{1,120}$/.test(exercise)
			? { href: `/train/exercises/${exercise}`, label: 'Exercise' }
			: { href: '/train/lessons', label: 'Movement lessons' }
	};
};
