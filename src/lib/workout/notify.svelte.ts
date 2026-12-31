/**
 * Notifications about the workout in this browser: off until the owner turns them on. The
 * subscription lives in the browser and on the server, and both must have it. The service worker
 * is there for as long as they are on.
 */
import { dev } from '$app/env';
import type { Live } from '#lib/server/plan.js';
import { postAction, problemText } from '#lib/ui/action.js';
import { browserName, dueSoon, whyNot, type Browser } from './notify.js';

const devices = '/more/devices';

export const notify = $state<{
	/** This browser's own id on the server while they are on. */
	id: string | null;
	/** Why they can't work here. */
	why: string | null;
	/** Known, once the browser was asked. */
	ready: boolean;
	busy: boolean;
	problem: string | null;
}>({ id: null, why: null, ready: false, busy: false, problem: null });

const browser = (): Browser => ({
	userAgent: navigator.userAgent,
	touch: navigator.maxTouchPoints > 1,
	secure: isSecureContext,
	notifications: 'Notification' in window,
	push: 'serviceWorker' in navigator && 'PushManager' in window,
	installed: matchMedia('(display-mode: standalone)').matches,
	blocked: 'Notification' in window && Notification.permission === 'denied'
});

const registration = () => navigator.serviceWorker.getRegistration('/');

/** The id the server gives a subscription. */
async function idOf({ endpoint }: PushSubscription) {
	const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(endpoint));
	return [...new Uint8Array(hash)].map((byte) => byte.toString(16).padStart(2, '0')).join('');
}

/** Nothing of it stays in this browser. */
async function forget() {
	const own = await registration();
	await (await own?.pushManager.getSubscription())?.unsubscribe();
	await own?.unregister();
	notify.id = null;
}

/** Asks the browser and the server how it stands. */
export async function checkNotify() {
	notify.why = whyNot(browser());
	try {
		const subscription = notify.why
			? null
			: await (await registration())?.pushManager.getSubscription();
		if (!subscription) notify.id = null;
		else {
			const id = await idOf(subscription);
			const response = await fetch(`${devices}/notifications`);
			// Without an answer, what this browser knows counts.
			const known = response.ok ? ((await response.json()) as string[]) : [id];
			// Turned off from another device.
			if (known.includes(id)) notify.id = id;
			else await forget();
		}
	} catch {
		// Offline: the next time asks again.
	}
	notify.ready = true;
}

async function turnOn() {
	// First, while the tap still counts: a browser only asks in answer to one.
	const answer = await Notification.requestPermission();
	if (answer !== 'granted') {
		notify.why = whyNot(browser());
		return;
	}
	const keyed = await postAction(`${devices}?/notifyKey`, {});
	if (keyed.type !== 'success')
		throw new Error(problemText(keyed, false, "Couldn't turn them on. Try again."));
	const own = await navigator.serviceWorker.register('/service-worker.js', {
		scope: '/',
		updateViaCache: 'none',
		type: dev ? 'module' : 'classic'
	});
	await navigator.serviceWorker.ready;
	// One for an earlier key of the server can't be used again.
	await (await own.pushManager.getSubscription())?.unsubscribe();
	const subscription = await own.pushManager.subscribe({
		userVisibleOnly: true,
		applicationServerKey: String(keyed.data?.key)
	});
	const saved = await postAction(`${devices}?/notify`, {
		name: browserName(browser()),
		subscription: JSON.stringify(subscription)
	});
	if (saved.type !== 'success')
		throw new Error(problemText(saved, false, "Couldn't turn them on. Try again."));
	notify.id = String(saved.data?.id);
}

async function turnOff() {
	const { id } = notify;
	await forget();
	// Without an answer it goes by itself: the push service says that the subscription is gone.
	if (id) await postAction(`${devices}?/notifyOff`, { id });
}

/** The owner's tap, on or off. */
export async function switchNotify(on: boolean) {
	if (notify.busy) return;
	notify.busy = true;
	notify.problem = null;
	try {
		await (on ? turnOn() : turnOff());
	} catch (error) {
		if (on) await forget().catch(() => {});
		// The browser's own errors are for developers.
		const said = error instanceof Error && error.constructor === Error ? error.message : null;
		notify.problem = said ?? `This browser couldn't turn them ${on ? 'on' : 'off'}. Try again.`;
	} finally {
		notify.busy = false;
	}
}

/** Turned off in Settings › Devices, maybe for this browser. */
export async function turnedOff(id: string) {
	await checkNotify();
	if (notify.id === id) await forget();
}

/** The workout is on screen: what the lock screen still shows about it is old. */
async function clearShown() {
	if (!notify.id) return;
	for (const shown of (await (await registration())?.getNotifications()) ?? []) shown.close();
}

const AGAIN = 5_000;

/**
 * While the workout is on screen it needs no notification, so the server hears of it shortly
 * before there would be one, and at once when the screen locks or shows something else.
 */
export class OnScreen {
	#said = 0;

	#say(visible: boolean) {
		const body = new FormData();
		body.set('id', notify.id ?? '');
		body.set('visible', String(visible));
		// Also sent when the page is on its way out.
		navigator.sendBeacon('/train/workout/on-screen', body);
	}

	/** On every tick of the clock. */
	tick(live: Live | null, now: number) {
		if (!notify.id || document.visibilityState !== 'visible' || !dueSoon(live, now)) return;
		if (now - this.#said < AGAIN) return;
		this.#said = now;
		this.#say(true);
	}

	/** The screen was locked, shows something else, or is looked at again. */
	changed = () => {
		if (document.visibilityState === 'visible') void clearShown();
		else this.left();
	};

	/** The workout isn't on this screen any more. */
	left = () => {
		if (notify.id && this.#said) this.#say(false);
		this.#said = 0;
	};
}
