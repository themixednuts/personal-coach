import { readSizes } from '#lib/fitness/gear.js';
import { placeEquipmentLabel } from '#lib/fitness/labels.js';
import type { Location } from './plan.js';

/**
 * What the gear picker posted for a place, or null when a typed weight isn't a number. Gear that
 * was offered and left out isn't there. A bench or a chair is easy to miss in a list, so without
 * one it stays unknown and may be asked about when a move needs it.
 */
export function readGear(
	form: FormData,
	place: Location
): Pick<Location, 'equipment' | 'without' | 'sizes'> | null {
	const sizes = readSizes(form, place.sizes);
	if (!sizes) return null;
	const known = Object.keys(placeEquipmentLabel).filter((id) => id !== 'bodyOnly');
	const posted = form.getAll('equipment').map(String);
	// The picker doesn't offer `other`, so it stays as it was.
	const equipment = known.filter((id) =>
		id === 'other' ? place.equipment.includes(id) : posted.includes(id)
	);
	const without = known.filter(
		(id) => !equipment.includes(id) && !['other', 'bench', 'sturdyChair'].includes(id)
	);
	return { equipment, without, sizes };
}
