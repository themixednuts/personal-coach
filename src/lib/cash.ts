/** "$6.40 coffee": a cash entry waiting to sync, as shown (client-safe). */
export const cashText = (entry: { amountCents: number; memo: string | null }) =>
	`$${(entry.amountCents / 100).toFixed(2)}${entry.memo ? ` ${entry.memo}` : ''}`;
