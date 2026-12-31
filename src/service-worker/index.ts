/**
 * Only for notifications about the workout, and only registered once the owner turned them on
 * (`#lib/workout/notify.svelte.ts`). It has no `fetch` handler and no cache: the app always comes
 * from the server.
 *
 * An iPhone shows a message by itself (Declarative Web Push). It lets this run first, which takes
 * the one before off the lock screen: iOS doesn't replace one that has the same tag. Other browsers
 * show nothing by themselves.
 */
const sw = globalThis as unknown as ServiceWorkerGlobalScope;

type Message = {
	notification: { title: string; body: string; lang: string; tag: string; navigate: string };
};

async function show(event: PushEvent) {
	for (const old of await sw.registration.getNotifications()) old.close();
	// Set where the browser shows it itself.
	if ('notification' in event && event.notification) return;
	if (!event.data) return;
	const { title, navigate, ...shown } = (event.data.json() as Message).notification;
	const icon = '/apple-touch-icon.png';
	// `renotify`: one with the same tag makes itself heard, too.
	const options = { ...shown, icon, renotify: true, data: navigate };
	await sw.registration.showNotification(title, options);
}

async function open(address: string) {
	const windows = await sw.clients.matchAll({ type: 'window', includeUncontrolled: true });
	const shown = windows.find((one) => one.url.startsWith(address));
	await (shown ? shown.focus() : sw.clients.openWindow(address));
}

sw.addEventListener('push', (event) => event.waitUntil(show(event)));
sw.addEventListener('notificationclick', (event) => {
	event.notification.close();
	event.waitUntil(open(String(event.notification.data)));
});
