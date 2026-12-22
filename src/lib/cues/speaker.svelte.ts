/**
 * Spoken cues on the web (tech-design-voice §4.1, §4.3):
 * - `speechSynthesis` with on-device voices only (`localService`), so cue text never goes to a
 *   network voice; with none, cues are unavailable and say why;
 * - off by default; one tap on the workout and cook screens (this browser remembers it);
 * - a new cue cancels the one speaking (newest wins); a cue more than 5 s late is dropped;
 * - while cues are on, the screen is kept awake (Wake Lock) so they arrive;
 * - the last cue is also written to a polite live region.
 * Unsupported browsers change nothing: the toggle explains and nothing is spoken.
 */
import type { CueId } from './templates.js';

const key = 'coach-cues';

export const cues = $state<{
	on: boolean;
	available: boolean | null;
	reason: string | null;
	last: string;
}>({
	on: false,
	available: null,
	reason: null,
	last: ''
});

let voice: SpeechSynthesisVoice | null = null;
let wake: { release: () => Promise<void> } | null = null;

function pickVoice() {
	const voices = speechSynthesis.getVoices();
	const lang = navigator.language || 'en-US';
	const local = voices.filter((v) => v.localService);
	voice =
		local.find((v) => v.lang === lang) ??
		local.find((v) => v.lang.startsWith(lang.slice(0, 2))) ??
		null;
	cues.available = !!voice;
	cues.reason = voice ? null : 'No on-device voice in this browser.';
	if (!voice) cues.on = false;
}

/** Call once from the screen that offers cues (browser only). */
export function setUpCues() {
	if (typeof window === 'undefined') return;
	if (!('speechSynthesis' in window) || typeof SpeechSynthesisUtterance === 'undefined') {
		cues.available = false;
		cues.reason = "This browser can't speak cues.";
		return;
	}
	pickVoice();
	speechSynthesis.addEventListener('voiceschanged', pickVoice);
	cues.on = !!voice && localStorage.getItem(key) === 'on';
	void keepAwake();
	return () => {
		speechSynthesis.removeEventListener('voiceschanged', pickVoice);
		speechSynthesis.cancel();
		void wake?.release();
		wake = null;
	};
}

async function keepAwake() {
	const lock = (
		navigator as Navigator & {
			wakeLock?: { request: (type: 'screen') => Promise<{ release: () => Promise<void> }> };
		}
	).wakeLock;
	if (cues.on && lock && !wake) wake = await lock.request('screen').catch(() => null);
	if (!cues.on && wake) {
		await wake.release().catch(() => {});
		wake = null;
	}
}

export function toggleCues() {
	if (!cues.available) return;
	cues.on = !cues.on;
	localStorage.setItem(key, cues.on ? 'on' : 'off');
	if (!cues.on) speechSynthesis.cancel();
	void keepAwake();
}

/**
 * Speaks one cue (text from `cueText`). `due` is when it should have been said; a cue more than
 * 5 s late (a throttled tab) is dropped.
 */
export function say(_id: CueId, text: string | null, due = Date.now()) {
	if (!text || !cues.on || !voice || Date.now() - due > 5000) return;
	cues.last = text;
	speechSynthesis.cancel();
	const utterance = new SpeechSynthesisUtterance(text);
	utterance.voice = voice;
	utterance.lang = voice.lang;
	speechSynthesis.speak(utterance);
}
