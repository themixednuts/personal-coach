/**
 * The browser recorder (tech-design-voice §1.1), loaded only when the mic is pressed. An
 * AudioWorklet collects Float32 frames; on stop an OfflineAudioContext resamples to 16 kHz mono
 * and `encodeWav` makes 16-bit PCM WAV. The audio lives only in this module's memory: it is
 * never written to IndexedDB, Cache Storage or the service worker, and it is dropped after use.
 */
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

export type Recording = {
	/** Stops and returns a 16 kHz mono WAV, or null when the clip was under 0.3 s. */
	stop: () => Promise<Blob | null>;
	/** Stops and drops everything; nothing is sent. */
	cancel: () => void;
	/** Seconds recorded so far. */
	elapsed: () => number;
};

export async function record(onLimit: () => void): Promise<Recording> {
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
	let frames: Float32Array[] = [];
	let length = 0;
	node.port.onmessage = (event: MessageEvent<Float32Array>) => {
		frames.push(event.data);
		length += event.data.length;
	};
	source.connect(node);
	const limit = setTimeout(onLimit, MAX_SECONDS * 1000);

	const release = () => {
		clearTimeout(limit);
		node.port.onmessage = null;
		source.disconnect();
		node.disconnect();
		for (const track of stream.getTracks()) track.stop();
		void context.close();
	};

	return {
		elapsed: () => length / context.sampleRate,
		cancel() {
			release();
			frames = [];
			length = 0;
		},
		async stop() {
			const rate = context.sampleRate;
			release();
			const samples = new Float32Array(Math.min(length, rate * MAX_SECONDS));
			let offset = 0;
			for (const frame of frames) {
				if (offset >= samples.length) break;
				samples.set(frame.subarray(0, samples.length - offset), offset);
				offset += frame.length;
			}
			frames = [];
			if (!longEnough(samples.length, rate)) return null;
			// Resample to 16 kHz mono.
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
	};
}
