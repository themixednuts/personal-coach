/**
 * Which lessons were opened in this browser. A cookie, so the server can draw the list with them
 * marked and it works without JavaScript.
 */
export const openedCookie = 'coach-lessons';
export const openedCookieAge = 31_536_000;

/** Ids are joined with a dot, which a cookie holds as it is. */
export const parseOpened = (value: string | undefined): string[] => [
	...new Set((value ?? '').split('.').filter((id) => /^[a-z]{1,24}$/.test(id)))
];

/** The cookie's value once `id` is opened too. The newest come last, and only 60 are kept. */
export const withOpened = (value: string | undefined, id: string) =>
	[...parseOpened(value).filter((known) => known !== id), id].slice(-60).join('.');

/** Marks a lesson the moment it is on screen, wherever it opened. */
export function rememberOpened(id: string) {
	const value = document.cookie.match(new RegExp(`(?:^|; )${openedCookie}=([^;]*)`))?.[1];
	const secure = location.protocol === 'https:' ? '; secure' : '';
	document.cookie = `${openedCookie}=${withOpened(value, id)}; path=/; max-age=${openedCookieAge}; samesite=lax${secure}`;
}
