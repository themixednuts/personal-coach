import { error, redirect } from '@sveltejs/kit';
import { appearanceCookie, parseAppearance } from '#lib/server/theme.js';
import type { RequestHandler } from './$types.js';

/** Saves the theme. Plain posts return to `to` (a same-site path), else Settings. */
export const POST: RequestHandler = async ({ request, cookies, url }) => {
	const form = await request.formData();
	const value = form.get('appearance');
	const appearance = parseAppearance(value);
	if (appearance !== value) error(400, 'Invalid appearance preference.');

	cookies.set(appearanceCookie, appearance, {
		path: '/',
		sameSite: 'lax',
		secure: url.protocol === 'https:',
		maxAge: 31_536_000
	});
	if (request.headers.get('accept')?.includes('application/json'))
		return new Response(null, { status: 204 });
	const to = String(form.get('to') ?? '');
	redirect(303, to.startsWith('/') && !to.startsWith('//') ? to : '/more#appearance');
};
