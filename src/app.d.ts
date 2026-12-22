declare global {
	namespace App {
		interface PageState {
			/**
			 * "Tell the coach" from the mic: the transcript and the server's reading of it
			 * (`/v1/voice/transcribe?parse=true`), shown on /tell without a second parse. A reload
			 * reads the text again from the URL.
			 */
			tell?: { text: string; outcome: unknown };
		}
	}
}

export {};
