/** Packages that share one license text. `scripts/third-party-licenses.mjs` writes the list. */
export type ThirdPartyLicense = {
	license: string;
	text: string;
	packages: { name: string; version: string; url: string }[];
};

/** Loaded on demand (over 600 KB), and as text so the type checker doesn't infer a type from all of it. */
export const loadThirdPartyLicenses = async (): Promise<ThirdPartyLicense[]> =>
	JSON.parse((await import('./third-party-licenses.json?raw')).default);
