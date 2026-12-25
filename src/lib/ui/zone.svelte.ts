import { browser } from '$app/env';
import { zoneFrom } from '#lib/dates.js';
import { placeOf, readZoneCookie, writeZoneCookie, zoneCookie } from '#lib/zone.js';
import { showToast } from './toast.svelte.js';

/** The zone this page is shown in. Every day and time on it follows (dates.ts). */
const shown = $state({ zone: browser ? document.documentElement.dataset.zone : undefined });
if (browser) zoneFrom(() => shown.zone);

/**
 * Looks at the device's clock. When it is in another time zone than before, the page's days and
 * times follow at once, and the cookie tells the server with the next request, whatever that is
 * and however late it comes. True when the page's data is another zone's, so it has to be read
 * again.
 */
export function followDevice(): boolean {
	const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
	const cookie = document.cookie
		.split('; ')
		.find((pair) => pair.startsWith(`${zoneCookie}=`))
		?.slice(zoneCookie.length + 1);
	const kept = readZoneCookie(cookie && decodeURIComponent(cookie));
	if (kept?.zone !== zone) {
		const value = writeZoneCookie({ zone, mark: kept ? 'moved' : 'new' });
		const secure = location.protocol === 'https:' ? '; secure' : '';
		document.cookie = `${zoneCookie}=${encodeURIComponent(value)}; path=/; max-age=31536000; samesite=lax${secure}`;
		// Once, on the screen that is open; another tab only follows.
		if (kept) showToast(`Now on ${placeOf(zone)} time`);
	}
	if (shown.zone === zone) return false;
	shown.zone = zone;
	document.documentElement.dataset.zone = zone;
	return true;
}
