/**
 * Where the coach API lives and how patient to be with it. Read through effect `Config`, so
 * the token stays `Redacted` and tests swap in their own values.
 */
import { Config, Context, Duration, Effect, Layer, Option, type Redacted } from 'effect';

export type CoachConfigShape = {
	/** Origin of `coach-server`, e.g. `http://127.0.0.1:4352`. */
	readonly apiUrl: string;
	/** Sent as `X-Coach-Internal-Token` when set. */
	readonly internalToken: Option.Option<Redacted.Redacted<string>>;
	/** Hard limit for one call, retries included. */
	readonly timeout: Duration.Duration;
	/** Extra attempts for transient failures of safe calls. */
	readonly retries: number;
	/** First backoff step (exponential, jittered). */
	readonly backoff: Duration.Duration;
};

export class CoachConfig extends Context.Service<CoachConfig, CoachConfigShape>()(
	'personal-coach/CoachConfig'
) {}

/** The time zone the call is made in, sent as `X-Coach-Zone`. Without one it is the owner's last. */
export const CallZone = Context.Reference<string | undefined>('personal-coach/CallZone', {
	defaultValue: () => undefined
});

const config = Config.all({
	apiUrl: Config.URL('COACH_API_URL').pipe(Config.map((url) => url.origin)),
	internalToken: Config.option(Config.Redacted('COACH_INTERNAL_TOKEN')),
	timeout: Config.Duration('COACH_API_TIMEOUT').pipe(Config.withDefault(Duration.seconds(6))),
	retries: Config.Int('COACH_API_RETRIES').pipe(Config.withDefault(2)),
	backoff: Config.Duration('COACH_API_BACKOFF').pipe(Config.withDefault(Duration.millis(150)))
});

/** From the ambient `ConfigProvider` (the boundary supplies one built from SvelteKit's env). */
export const layerFromConfig = Layer.effect(
	CoachConfig,
	Effect.gen(function* () {
		return CoachConfig.of(yield* config);
	})
);

/** Fixed values, for tests and tools. */
export const layerOf = (values: Partial<CoachConfigShape> & { apiUrl: string }) =>
	Layer.succeed(
		CoachConfig,
		CoachConfig.of({
			internalToken: Option.none(),
			timeout: Duration.seconds(6),
			retries: 2,
			backoff: Duration.millis(150),
			...values
		})
	);
