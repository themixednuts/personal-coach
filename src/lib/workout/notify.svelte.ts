/**
 * What the lock screen shows of a workout: the live timer (another app on the phone, for all
 * browsers), notifications in this browser, or nothing. Off until the owner chooses one, and the
 * server turns the other off.
 *
 * A subscription for notifications lives in the browser and on the server, and both must have it.
 * The service worker is there for as long as they are on.
 */
import { dev } from '$app/env';
import type { LiveTimer } from '#lib/server/live-timer.js';
import type { Live } from '#lib/server/plan.js';
import { postAction, problemText } from '#lib/ui/action.js';
import { browserName, dueSoon, whyNot, type Browser } from './notify.js';

const devices = '/more/devices';

export const notify = $state<{
	/** This browser's own id on the server while they are on. */
	id: string | null;
	/** Why they can't work here. */
	why: string | null;
	/** The live timer. Null when no app is connected for it. */
	timer: LiveTimer | null;
	/** Known, once the browser was asked. */
	ready: boolean;
	busy: boolean;
	problem: string | null;
}>({ id: null, why: null, timer: null, ready: false, busy: false, problem: null });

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
		const id = subscription ? await idOf(subscription) : null;
		// Without an answer, what this browser knows counts.
		notify.id = id;
		const response = await fetch(`${devices}/lock-screen`);
		if (response.ok) {
			const now = (await response.json()) as { timer: LiveTimer | null; browsers: string[] };
			notify.timer = now.timer;
			// Turned off from another device, or by the live timer.
			if (id && !now.browsers.includes(id)) await forget();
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
	if (notify.timer) notify.timer = { ...notify.timer, on: false };
}

async function switchTimer(on: boolean) {
	const switched = await postAction(`${devices}?/timerOn`, { on: String(on) });
	if (switched.type !== 'success')
		throw new Error(
			problemText(switched, false, `Couldn't turn it ${on ? 'on' : 'off'}. Try again.`)
		);
	if (notify.timer) notify.timer = { ...notify.timer, on };
	if (on) await forget();
}

async function turnOff() {
	if (notify.timer?.on) await switchTimer(false);
	const { id } = notify;
	await forget();
	// Without an answer it goes by itself: the push service says that the subscription is gone.
	if (id) await postAction(`${devices}?/notifyOff`, { id });
}

export type Choice = 'timer' | 'notifications' | 'off';

export const chosen = (): Choice =>
	notify.timer?.on ? 'timer' : notify.id ? 'notifications' : 'off';

/** The owner's tap. */
export async function choose(choice: Choice) {
	if (notify.busy || choice === chosen()) return;
	notify.busy = true;
	notify.problem = null;
	const change = {
		timer: () => switchTimer(true),
		notifications: turnOn,
		off: turnOff
	};
	try {
		await change[choice]();
	} catch (error) {
		if (choice === 'notifications') await forget().catch(() => {});
		// The browser's own errors are for developers.
		const said = error instanceof Error && error.constructor === Error ? error.message : null;
		notify.problem = said ?? "This browser couldn't change it. Try again.";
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
