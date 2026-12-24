/**
 * Keeps the screen on while something on the page needs it: cook mode, and spoken cues. The browser
 * lets go of the lock whenever the page is hidden, so it is asked for again when it is back.
 */
export const awake = $state<{
	/** `unsupported`: this browser can't. `refused`: it can, but not now (often battery saver). */
	state: 'off' | 'on' | 'unsupported' | 'refused';
}>({ state: 'off' });

let holders = 0;
let lock: WakeLockSentinel | null = null;
let asking = false;

async function ask() {
	if (!holders || lock || asking || document.visibilityState !== 'visible') return;
	if (!('wakeLock' in navigator)) {
		awake.state = 'unsupported';
		return;
	}
	asking = true;
	const got = await navigator.wakeLock.request('screen').catch(() => null);
	asking = false;
	if (!got) {
		if (document.visibilityState === 'visible') awake.state = 'refused';
		return;
	}
	if (!holders) return void got.release();
	lock = got;
	awake.state = 'on';
	got.addEventListener('release', () => {
		if (lock !== got) return;
		lock = null;
		// Hidden pages always lose it; a visible one lost it to the battery.
		if (holders && document.visibilityState === 'visible') awake.state = 'refused';
	});
}

/** Holds the screen on until the returned function is called. Browser only. */
export function keepAwake() {
	holders++;
	if (holders === 1) document.addEventListener('visibilitychange', ask);
	void ask();
	return () => {
		holders--;
		if (holders) return;
		document.removeEventListener('visibilitychange', ask);
		const held = lock;
		lock = null;
		awake.state = 'off';
		void held?.release().catch(() => {});
	};
}
