/** Display labels for My Plan values. Presentation only; the server owns the values. */

export const goalLabel = {
	strength: 'Strength',
	muscleGrowth: 'Muscle growth',
	general: 'General',
	endurance: 'Endurance'
} as const;

export const experienceLabel = {
	beginner: 'Beginner',
	intermediate: 'Intermediate',
	advanced: 'Advanced'
} as const;

export const dayTypeLabel = {
	fullBody: 'Full body',
	upper: 'Upper',
	lower: 'Lower',
	push: 'Push',
	pull: 'Pull',
	legs: 'Legs'
} as const;

export const splitLabel = {
	automatic: 'Automatic',
	fullBody: 'Full body',
	upperLower: 'Upper / lower',
	pushPullLegs: 'Push / pull / legs'
} as const;

export const weekDays = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'] as const;
export const dayName: Record<string, string> = {
	mon: 'Mon',
	tue: 'Tue',
	wed: 'Wed',
	thu: 'Thu',
	fri: 'Fri',
	sat: 'Sat',
	sun: 'Sun'
};

export const restChoices = [60, 90, 120, 180] as const;

export const regionLabel = {
	lowerBack: 'Lower back',
	shoulder: 'Shoulder',
	knee: 'Knee',
	wristElbow: 'Wrist or elbow',
	hipAnkle: 'Hip or ankle',
	neck: 'Neck'
} as const;

/**
 * Limitation severity, as the server applies it: `modify` keeps exercises for the area and adds a
 * lighter-load note; `avoidLoading` leaves out exercises that load it.
 */
export const severityLabel = {
	modify: 'Go lighter',
	avoidLoading: 'Avoid'
} as const;

export const equipmentLabel: Record<string, string> = {
	barbell: 'Barbell',
	dumbbells: 'Dumbbells',
	kettlebell: 'Kettlebell',
	cableStation: 'Cable station',
	machine: 'Machines',
	bands: 'Bands',
	bench: 'Bench',
	pullUpBar: 'Pull-up bar',
	squatRack: 'Squat rack',
	bodyOnly: 'Bodyweight',
	ezBar: 'EZ bar',
	medicineBall: 'Medicine ball',
	exerciseBall: 'Exercise ball',
	foamRoll: 'Foam roller',
	other: 'Other'
};

/**
 * Labels for a place's inventory: the library's equipment plus gear only a place records. A
 * plastic barbell is not a barbell, and a mat adds no load, rack or bench. These extra ids stay
 * out of the Exercise Library filters.
 */
export const placeEquipmentLabel: Record<string, string> = {
	...equipmentLabel,
	plasticBarbell: 'Plastic barbell',
	yogaMat: 'Yoga mat',
	weightedVest: 'Weighted vest',
	sturdyChair: 'Sturdy chair'
};

/** Equipment a location can hold, grouped as in a gym. Bodyweight needs nothing checked. */
export const equipmentGroups = [
	{
		label: 'Free weights',
		items: ['barbell', 'plasticBarbell', 'dumbbells', 'kettlebell', 'ezBar']
	},
	{ label: 'Racks and benches', items: ['squatRack', 'bench', 'sturdyChair', 'pullUpBar'] },
	{ label: 'Cables and machines', items: ['cableStation', 'machine'] },
	{
		label: 'Accessories',
		items: ['yogaMat', 'bands', 'weightedVest', 'medicineBall', 'exerciseBall', 'foamRoll']
	}
] as const;

/** A short inventory line, e.g. "Yoga mat, Pull-up bar, Plastic barbell" or "Bodyweight only". */
export function gearSummary(items: readonly string[], max = 3) {
	if (!items.length) return 'Bodyweight only';
	const names = items.map((id) => placeEquipmentLabel[id] ?? id);
	return names.length <= max
		? names.join(', ')
		: `${names.slice(0, max).join(', ')} +${names.length - max}`;
}

export const areaLabel: Record<string, string> = {
	trapezius: 'Traps',
	'upper-back': 'Upper back',
	'lower-back': 'Lower back',
	chest: 'Chest',
	biceps: 'Biceps',
	triceps: 'Triceps',
	forearm: 'Forearms',
	'back-deltoids': 'Rear delts',
	'front-deltoids': 'Front delts',
	abs: 'Abs',
	obliques: 'Obliques',
	adductor: 'Adductors',
	hamstring: 'Hamstrings',
	quadriceps: 'Quads',
	abductors: 'Abductors',
	calves: 'Calves',
	gluteal: 'Glutes'
};

export const areas = Object.keys(areaLabel);

export const reps = (low: number, high: number) => (low === high ? `${low}` : `${low}–${high}`);

/** "6–12" for reps, "10 s hold" for isometric holds: read as "3 × 6–12", "3 × 10 s hold". */
export const dose = (p: { kind: 'reps' | 'seconds'; low: number; high: number }) =>
	p.kind === 'seconds' ? `${reps(p.low, p.high)} s hold` : reps(p.low, p.high);

export const restLabel = (seconds: number) =>
	`${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
