import type { RequestEvent } from '@sveltejs/kit';
import { openedCookie, openedCookieAge, parseOpened, withOpened } from '#lib/lessons/opened.js';

export const openedLessons = (event: Pick<RequestEvent, 'cookies'>) =>
	parseOpened(event.cookies.get(openedCookie));

/**
 * Marks a lesson whose page was loaded. The app fetches a page's data when a link is only hovered,
 * so those requests don't count; the page marks itself once it is shown.
 */
export function rememberLesson(
	event: Pick<RequestEvent, 'cookies' | 'isDataRequest' | 'url'>,
	id: string
) {
	if (event.isDataRequest) return;
	event.cookies.set(openedCookie, withOpened(event.cookies.get(openedCookie), id), {
		path: '/',
		sameSite: 'lax',
		secure: event.url.protocol === 'https:',
		httpOnly: false,
		maxAge: openedCookieAge
	});
}
