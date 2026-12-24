/**
 * The browser's microphone (tech-design-voice 1.1), loaded only when it is turned on. An
 * AudioWorklet collects Float32 frames, an OfflineAudioContext resamples to 16 kHz mono and
 * `encodeWav` makes 16-bit PCM WAV. The audio lives only in this module's memory: it is never
 * written to IndexedDB, Cache Storage or the service worker, and it is dropped after use.
 */
import { Phrases } from './phrases.js';
import { encodeWav, longEnough, MAX_SECONDS, VOICE_RATE } from './wav.js';

const worklet = `
class Collect extends AudioWorkletProcessor {
  process(inputs) {
    const channel = inputs[0] && inputs[0][0];
    if (channel) this.port.postMessage(channel.slice(0));
    return true;
  }
}
registerProcessor('pc-collect', Collect);
`;

/** Turns the microphone on. Every frame it hears goes to `onframe` until `release`. */
async function openMic(onframe: (frame: Float32Array) => void) {
	const stream = await navigator.mediaDevices.getUserMedia({
		audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true }
	});
	const context = new AudioContext();
	const url = URL.createObjectURL(new Blob([worklet], { type: 'text/javascript' }));
	try {
		await context.audioWorklet.addModule(url);
	} finally {
		URL.revokeObjectURL(url);
	}
	const source = context.createMediaStreamSource(stream);
	const node = new AudioWorkletNode(context, 'pc-collect');
	node.port.onmessage = (event: MessageEvent<Float32Array>) => onframe(event.data);
	source.connect(node);
	return {
		rate: context.sampleRate,
		track: stream.getAudioTracks()[0],
		release() {
			node.port.onmessage = null;
			source.disconnect();
			node.disconnect();
			for (const track of stream.getTracks()) track.stop();
			void context.close();
		}
	};
}

/** The frames as a 16 kHz mono WAV, or null when they are under 0.3 s. */
async function toWav(frames: readonly Float32Array[], rate: number, seconds = MAX_SECONDS) {
	const length = frames.reduce((sum, frame) => sum + frame.length, 0);
	const samples = new Float32Array(Math.min(length, rate * seconds));
	let offset = 0;
	for (const frame of frames) {
		if (offset >= samples.length) break;
		samples.set(frame.subarray(0, samples.length - offset), offset);
		offset += frame.length;
	}
	if (!longEnough(samples.length, rate)) return null;
	const offline = new OfflineAudioContext(
		1,
		Math.ceil((samples.length * VOICE_RATE) / rate),
		VOICE_RATE
	);
	const buffer = offline.createBuffer(1, samples.length, rate);
	buffer.copyToChannel(samples, 0);
	const play = offline.createBufferSource();
	play.buffer = buffer;
	play.connect(offline.destination);
	play.start();
	const rendered = await offline.startRendering();
	return new Blob([encodeWav(rendered.getChannelData(0))], { type: 'audio/wav' });
}

export type Recording = {
	/** Stops and returns a 16 kHz mono WAV, or null when the clip was under 0.3 s. */
	stop: () => Promise<Blob | null>;
	/** Stops and drops everything; nothing is sent. */
	cancel: () => void;
	/** Seconds recorded so far. */
	elapsed: () => number;
};

export async function record(onLimit: () => void): Promise<Recording> {
	let frames: Float32Array[] = [];
	let length = 0;
	const mic = await openMic((frame) => {
		frames.push(frame);
		length += frame.length;
	});
	const limit = setTimeout(onLimit, MAX_SECONDS * 1000);
	const release = () => {
		clearTimeout(limit);
		mic.release();
	};
	return {
		elapsed: () => length / mic.rate,
		cancel() {
			release();
			frames = [];
		},
		async stop() {
			release();
			const said = frames;
			frames = [];
			return toWav(said, mic.rate);
		}
	};
}

/**
 * Listens until it is stopped and hands over each short phrase as a WAV. Longer talk is dropped
 * here and goes nowhere. `deaf` is asked for every frame: true while the page itself makes sound.
 * `onlost` hears when the browser or the phone took the microphone away.
 */
export async function listen(
	onphrase: (clip: Blob) => void,
	deaf: () => boolean,
	onlost: () => void
) {
	let phrases: Phrases | undefined;
	const mic = await openMic((frame) => {
		if (deaf()) phrases?.forget();
		else phrases?.hear(frame);
	});
	phrases = new Phrases(mic.rate, (frames) => {
		void toWav(frames, mic.rate).then((clip) => clip && onphrase(clip));
	});
	mic.track.addEventListener('ended', onlost);
	return () => {
		mic.track.removeEventListener('ended', onlost);
		mic.release();
	};
}
