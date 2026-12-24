import { openedLessons } from '#lib/server/lessons.js';
import type { PageServerLoad } from './$types.js';

export const load: PageServerLoad = (event) => ({ opened: openedLessons(event) });
