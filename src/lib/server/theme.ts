export const appearanceCookie = 'coach-appearance';

export function parseAppearance(value: unknown): 'system' | 'light' | 'dark' {
	return value === 'light' || value === 'dark' ? value : 'system';
}
