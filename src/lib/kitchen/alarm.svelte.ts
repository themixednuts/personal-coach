/**
 * The sound of a timer that is up: short beeps, over and over, until it is stopped. The browser's
 * audio clock starts and repeats it, so a busy or throttled page doesn't delay it.
 *
 * A browser plays nothing until the page has been tapped, also after a reload: `blocked` says so.
 * A locked phone or a sleeping tab stops the page's clock and its sound, and nothing here can
 * change that; it rings when the page is back.
 */
const every = 2.4;
const beeps = 4;

function beeping(context: AudioContext) {
	const rate = context.sampleRate;
	const buffer = context.createBuffer(1, Math.round(rate * every), rate);
	const samples = buffer.getChannelData(0);
	for (let beep = 0; beep < beeps; beep++) {
		const from = Math.round(beep * 0.2 * rate);
		const length = Math.round(0.12 * rate);
		for (let i = 0; i < length; i++) {
			// A square wave carries over a kitchen fan; the soft edges keep it from clicking.
			const edge = Math.min(1, i / (0.004 * rate), (length - i) / (0.004 * rate));
			samples[from + i] = Math.sign(Math.sin((2 * Math.PI * 1046.5 * i) / rate)) * 0.4 * edge;
		}
	}
	return buffer;
}

/** Safari: a ring is heard with the silent switch on, and music goes on when it is over. */
function audioSession(type: 'playback' | 'auto') {
	const { audioSession: session } = navigator as Navigator & { audioSession?: { type: string } };
	if (session) session.type = type;
}

export class Alarm {
	/** The browser wants a tap before it makes any sound. */
	blocked = $state(false);
	#context: AudioContext | null = null;
	#buffer: AudioBuffer | null = null;
	#playing: AudioBufferSourceNode | null = null;
	/** When it rings, or since when it has. */
	#at: number | null = null;
	#shaking: ReturnType<typeof setInterval> | undefined;

	/** Beeps are in the air, which a microphone would hear. */
	get sounding() {
		if (this.#at === null || !this.#playing) return false;
		const since = (Date.now() - this.#at) / 1000;
		return since >= 0 && since % every < beeps * 0.2 + 0.1;
	}

	/** Call from a tap where there is one: that is when a browser allows sound. */
	allow = () => {
		if (typeof AudioContext === 'undefined') return;
		if (!this.#context) {
			this.#context = new AudioContext();
			this.#context.addEventListener('statechange', () => this.#heard());
		}
		if (this.#context.state !== 'running') void this.#context.resume().catch(() => {});
		this.#heard();
	};

	#heard() {
		const running = this.#context?.state === 'running';
		this.blocked = !running;
		// The audio clock stood still in between.
		if (running && this.#at !== null && !this.#playing) this.#play(this.#at);
		if (!running) this.#silence();
	}

	/** Rings from then on (now, when that is past), or not at all. */
	ring(at: number | null) {
		if (at === this.#at) return;
		this.#silence();
		this.#at = at;
		clearInterval(this.#shaking);
		if (at === null) return audioSession('auto');
		this.allow();
		if (this.#context?.state === 'running' && !this.#playing) this.#play(at);
	}

	#play(at: number) {
		const context = this.#context!;
		this.#buffer ??= beeping(context);
		const source = context.createBufferSource();
		source.buffer = this.#buffer;
		source.loop = true;
		source.connect(context.destination);
		source.start(context.currentTime + Math.max(0, (at - Date.now()) / 1000));
		this.#playing = source;
	}

	#silence() {
		this.#playing?.stop();
		this.#playing?.disconnect();
		this.#playing = null;
	}

	/** It is up: also shakes a phone that can. */
	up() {
		audioSession('playback');
		clearInterval(this.#shaking);
		// Browsers refuse it, with a complaint, before the first tap.
		const shake = () =>
			navigator.userActivation?.hasBeenActive && navigator.vibrate?.([200, 100, 200]);
		shake();
		this.#shaking = setInterval(shake, every * 1000);
	}

	stop() {
		this.ring(null);
		void this.#context?.close().catch(() => {});
		this.#context = null;
		this.#buffer = null;
	}
}
