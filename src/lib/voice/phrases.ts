/**
 * Cuts what a microphone hears into short phrases, by loudness alone: a phrase starts when it is
 * clearly louder than the room has been, and ends after half a second of quiet. Anything longer
 * than a command (talk, a running tap, a blender) is dropped, and the room's own noise is learned
 * from it.
 */
const window = 0.02;
const starts = 3;
const quiet = 25;
const longest = 4;
const shortest = 0.2;
/** Kept from before the start, or the first consonant is lost. */
const leadIn = 10;
const faintest = 0.01;

export class Phrases {
	#rate: number;
	#onphrase: (frames: Float32Array[]) => void;
	/** Frames of the window being filled. */
	#frames: Float32Array[] = [];
	#filled = 0;
	#sum = 0;
	/** The last quiet windows, then the phrase. */
	#kept: Float32Array[][] = [];
	#room = faintest / 3;
	#loud = 0;
	#silent = 0;
	#speaking = false;
	/** Windows of the phrase so far. */
	#long = 0;
	#level = 0;

	constructor(rate: number, onphrase: (frames: Float32Array[]) => void) {
		this.#rate = rate;
		this.#onphrase = onphrase;
	}

	/** Drops what was heard so far. */
	forget() {
		this.#frames = [];
		this.#filled = this.#sum = 0;
		this.#rest();
	}

	#rest() {
		this.#kept = [];
		this.#loud = this.#silent = this.#long = this.#level = 0;
		this.#speaking = false;
	}

	hear(frame: Float32Array) {
		this.#frames.push(frame);
		this.#filled += frame.length;
		for (const sample of frame) this.#sum += sample * sample;
		if (this.#filled < this.#rate * window) return;
		const level = Math.sqrt(this.#sum / this.#filled);
		this.#kept.push(this.#frames);
		this.#frames = [];
		this.#filled = this.#sum = 0;
		this.#window(level);
	}

	#window(level: number) {
		const loud = level > Math.max(faintest, this.#room * 3);
		if (!this.#speaking) {
			if (!loud) this.#room += (level - this.#room) * 0.05;
			this.#loud = loud ? this.#loud + 1 : 0;
			if (this.#loud < starts) {
				if (this.#kept.length > leadIn + starts) this.#kept.shift();
				return;
			}
			this.#speaking = true;
			this.#long = this.#loud;
			this.#silent = 0;
			this.#level = level;
			return;
		}
		this.#long++;
		this.#level += (level - this.#level) * 0.05;
		this.#silent = loud ? 0 : this.#silent + 1;
		if (this.#long * window > longest) {
			this.#room = Math.max(this.#room, this.#level / 2);
			this.#rest();
		} else if (this.#silent >= quiet) {
			const said = (this.#long - this.#silent) * window;
			const frames = this.#kept.flat();
			this.#rest();
			if (said >= shortest) this.#onphrase(frames);
		}
	}
}
