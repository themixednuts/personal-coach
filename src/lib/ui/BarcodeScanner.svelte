<script lang="ts">
	import { Camera, ImageUp, X } from '@lucide/svelte';

	/**
	 * Web fallback scanner: the native BarcodeDetector where the browser has one, otherwise the
	 * zxing-wasm ponyfill with its WASM served from this app (no CDN). A live camera needs HTTPS;
	 * a photo works everywhere.
	 */
	let { ondetect }: { ondetect: (code: string) => void } = $props();

	const formats = ['ean_13', 'ean_8', 'upc_a', 'upc_e', 'code_128', 'qr_code', 'data_matrix'];
	type Detector = { detect(source: ImageBitmapSource): Promise<{ rawValue: string }[]> };

	let video = $state<HTMLVideoElement>();
	let stream = $state<MediaStream | null>(null);
	let status = $state('');
	let detector: Detector | null = null;
	let frame = 0;

	async function getDetector(): Promise<Detector> {
		if (detector) return detector;
		const native = (globalThis as { BarcodeDetector?: { new (o: object): Detector; getSupportedFormats(): Promise<string[]> } })
			.BarcodeDetector;
		if (native && (await native.getSupportedFormats()).includes('ean_13')) {
			detector = new native({ formats });
			return detector;
		}
		const [{ BarcodeDetector, setZXingModuleOverrides }, wasm] = await Promise.all([
			import('barcode-detector/ponyfill'),
			import('zxing-wasm/reader/zxing_reader.wasm?url')
		]);
		setZXingModuleOverrides({
			locateFile: (path: string, prefix: string) => (path.endsWith('.wasm') ? wasm.default : prefix + path)
		});
		detector = new BarcodeDetector({ formats: formats as never }) as unknown as Detector;
		return detector;
	}

	function found(code: string) {
		stop();
		status = '';
		ondetect(code);
	}

	async function start() {
		status = 'Starting camera…';
		try {
			const d = await getDetector();
			stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment' }, audio: false });
			await Promise.resolve();
			if (!video) return;
			video.srcObject = stream;
			await video.play();
			status = 'Point at a barcode.';
			const tick = async () => {
				if (!stream || !video) return;
				try {
					const [hit] = await d.detect(video);
					if (hit?.rawValue) return found(hit.rawValue);
				} catch {
					// Keep trying on the next frame.
				}
				frame = window.setTimeout(tick, 200);
			};
			void tick();
		} catch {
			stop();
			status = 'Camera unavailable. Take a photo or type the code.';
		}
	}

	function stop() {
		clearTimeout(frame);
		stream?.getTracks().forEach((t) => t.stop());
		stream = null;
	}

	async function fromPhoto(event: Event) {
		const file = (event.currentTarget as HTMLInputElement).files?.[0];
		if (!file) return;
		status = 'Reading photo…';
		try {
			const d = await getDetector();
			const [hit] = await d.detect(await createImageBitmap(file));
			if (hit?.rawValue) found(hit.rawValue);
			else status = 'No barcode found in that photo.';
		} catch {
			status = 'Couldn’t read that photo. Try again or type the code.';
		}
	}

	$effect(() => stop);
</script>

<div class="scanner">
	{#if stream}
		<div class="viewfinder">
			<video bind:this={video} muted playsinline aria-label="Camera preview"></video>
			<span class="frame" aria-hidden="true"></span>
			<button type="button" class="close" onclick={stop} aria-label="Stop camera"><X size={18} aria-hidden="true" /></button>
		</div>
	{:else}
		<div class="actions">
			<button type="button" class="pc-btn" onclick={start}><Camera size={18} aria-hidden="true" /> Scan barcode</button>
			<label class="pc-btn">
				<ImageUp size={18} aria-hidden="true" /> Photo
				<input class="pc-sr" type="file" accept="image/*" capture="environment" onchange={fromPhoto} />
			</label>
		</div>
	{/if}
	<p class="status" role="status">{status}</p>
</div>

<style>
	.scanner {
		display: grid;
		gap: var(--space-2);
	}
	.actions {
		display: grid;
		grid-template-columns: 1fr auto;
		gap: var(--space-2);
	}
	.actions .pc-btn {
		min-height: 3rem;
	}
	.actions label:has(input:focus-visible) {
		outline: 2.5px solid var(--done);
		outline-offset: 2px;
	}
	.viewfinder {
		position: relative;
		overflow: hidden;
		border-radius: var(--radius-lg);
		background: #000;
		aspect-ratio: 4 / 3;
	}
	video {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.frame {
		position: absolute;
		inset: 30% 12%;
		border: 2px solid rgb(255 255 255 / 0.85);
		border-radius: 12px;
	}
	.close {
		position: absolute;
		top: var(--space-2);
		right: var(--space-2);
		display: grid;
		place-items: center;
		width: 2.75rem;
		height: 2.75rem;
		border: 0;
		border-radius: 50%;
		background: rgb(0 0 0 / 0.55);
		color: #fff;
		cursor: pointer;
	}
	.status {
		min-height: 1.25rem;
		color: var(--ink-3);
		font-size: var(--fs-footnote);
	}
</style>
