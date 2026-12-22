/**
 * Playback state shared by a 3D clip and its cue list, which can sit in different columns.
 * Cues and timestamps come from the catalog only.
 */
import { prefersReducedMotion } from 'svelte/motion';
import { cueAt, validCues, type ClipCue } from './cues.js';

export class Clip {
	video = $state<HTMLVideoElement>();
	hydrated = $state(false);
	playing = $state(false);
	failed = $state(false);
	current = $state(0);
	timeMs = $state(0);
	durationMs = $state(0);
	announced = $state('');
	/** Set when the person pauses or picks a cue, so autoplay never fights them. */
	held = false;
	#cues: () => readonly ClipCue[] | undefined;

	constructor(src: () => string, cues: () => readonly ClipCue[] | undefined) {
		this.#src = src;
		this.#cues = cues;
	}
	#src: () => string;

	get src() {
		return this.#src();
	}
	get cues() {
		return validCues(this.#cues());
	}
	/** Reduced motion: the play button steps through keyframes instead of playing. */
	get stepping() {
		return prefersReducedMotion.current && this.cues.length > 0;
	}

	async #ready(element: HTMLVideoElement) {
		if (element.readyState >= HTMLMediaElement.HAVE_METADATA) return;
		element.preload = 'auto';
		const loaded = new Promise((resolve) =>
			element.addEventListener('loadedmetadata', resolve, { once: true })
		);
		element.load();
		await loaded;
	}

	toggle() {
		const element = this.video;
		if (!element) return;
		if (this.stepping) return this.seek((this.current + 1) % this.cues.length);
		if (element.paused) {
			this.held = false;
			element.play().catch(() => (this.failed = true));
		} else {
			this.held = true;
			element.pause();
		}
	}

	/** Seek to a keyframe and hold there. A clip that hasn't loaded yet loads its metadata first. */
	async seek(index: number) {
		const element = this.video;
		const cue = this.cues[index];
		if (!element || !cue) return;
		this.held = true;
		element.pause();
		this.current = index;
		this.announced = `${cue.label}: ${cue.cue}`;
		await this.#ready(element);
		element.currentTime = cue.atMs / 1000;
		this.timeMs = cue.atMs;
	}

	async scrubTo(ms: number) {
		const element = this.video;
		if (!element) return;
		this.held = true;
		element.pause();
		await this.#ready(element);
		element.currentTime = ms / 1000;
		this.timeMs = ms;
		if (this.cues.length) this.current = cueAt(this.cues, ms);
	}

	/** While playing, the highlighted cue follows the clip. */
	tick() {
		const element = this.video;
		if (!element || element.paused) return;
		this.timeMs = element.currentTime * 1000;
		if (this.cues.length) this.current = cueAt(this.cues, this.timeMs);
	}
}
