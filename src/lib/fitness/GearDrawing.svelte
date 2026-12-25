<script lang="ts" module>
	/** Each piece of gear in a 48 x 48 box. */
	const drawings: Record<string, string> = {
		kettlebell:
			'M16.5 22 15 13.5A4.5 4.5 0 0 1 19.5 8h9a4.5 4.5 0 0 1 4.5 5.5L31.5 22M18 41h12c3-2.2 5-6 5-10a11 11 0 0 0-22 0c0 4 2 7.8 5 10z',
		dumbbells: 'M18 24h12M11 14h7v20h-7zM30 14h7v20h-7zM11 19H6v10h5M37 19h5v10h-5',
		pullUpBar: 'M8 42V6h32v36M8 14h32M14 11v6M20 11v6M28 11v6M34 11v6',
		yogaMat: 'M14 38a8 8 0 1 1 8-8 5 5 0 0 1-10 0 2 2 0 0 1 4 0M14 38h29v-4H20.9',
		bench: 'M8 18h32a3 3 0 0 1 0 6H8a3 3 0 0 1 0-6zM13 24v15M35 24v15M8 39h10M30 39h10',
		sturdyChair: 'M14 42V6h5v20M14 26h21v16M14 34h21M14 12h5M14 18h5',
		bands: 'M24 7c7 0 11 7 11 17s-4 17-11 17-11-7-11-17S17 7 24 7zM24 13c3.5 0 5.5 4.5 5.5 11S27.5 35 24 35s-5.5-4.5-5.5-11S20.5 13 24 13z',
		barbell: 'M2 24h7M14 24h20M39 24h7M9 11h5v26H9zM34 11h5v26h-5zM18 18v12M30 18v12',
		plasticBarbell:
			'M16 24h16M9 12c4 0 7 5 7 12s-3 12-7 12-6-5-6-12 2-12 6-12zM39 12c-4 0-7 5-7 12s3 12 7 12 6-5 6-12-2-12-6-12z',
		ezBar: 'M2 24h4M42 24h4M6 15h4v18H6zM38 15h4v18h-4zM10 24h4l4-5 6 9 6-9 4 5h4',
		squatRack: 'M13 42V6h22v36M8 42h10M30 42h10M3 19h42M13 24h5v-5M35 24h-5v-5M7 13v12M41 13v12',
		weightedVest:
			'M17 7 9 12v26a3 3 0 0 0 3 3h24a3 3 0 0 0 3-3V12l-8-5c0 5-3 8-7 8s-7-3-7-8zM24 15v26M14 25h6v8h-6zM28 25h6v8h-6z',
		medicineBall:
			'M24 8a16 16 0 1 0 0 32 16 16 0 0 0 0-32zM8.5 21c5 3 9.5 4 15.5 4s10.5-1 15.5-4M14 36.500c1-6 4.5-9 10-9s9 3 10 9',
		exerciseBall:
			'M24 5a18 18 0 1 0 0 36 18 18 0 0 0 0-36zM7 17c9 4 25 4 34 0M6.5 27c9 4 26 4 35 0M12 44h24',
		foamRoll:
			'M13 14c4 0 6.5 4.5 6.5 10S17 34 13 34s-6.5-4.5-6.5-10S9 14 13 14zM13 14h23c3.5 0 6 4.5 6 10s-2.5 10-6 10H13M13 20.500c1.5 0 2.5 1.5 2.5 3.500s-1 3.5-2.5 3.5-2.5-1.5-2.5-3.5 1-3.5 2.5-3.500z',
		cableStation: 'M10 42V6h24v5M6 42h18M10 20h9v18h-9M10 26h9M10 32h9M34 11v14M34 25l-5 6h10z',
		machine: 'M7 42V6h13v36M7 42h13M7 20h13M7 27h13M7 34h13M20 10h14v9M28 19h12M27 42V32h13V24M40 32v10'
	};
</script>

<script lang="ts">
	let { id, size = 48 }: { id: string; size?: number } = $props();
</script>

<svg
	viewBox="0 0 48 48"
	width={size}
	height={size}
	fill="none"
	stroke="currentColor"
	stroke-width="2.2"
	stroke-linecap="round"
	stroke-linejoin="round"
	aria-hidden="true"><path d={drawings[id] ?? ''} /></svg
>
