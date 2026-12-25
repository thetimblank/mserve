import { defineConfig } from 'vite';
import path from 'path';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
import { sentryVitePlugin } from '@sentry/vite-plugin';
import { version } from './package.json';

const host = process.env.TAURI_DEV_HOST;

/**
 * Uploads the source maps, so error reports name the real files and lines. Only the
 * release workflow has the token; every other build makes no source maps at all.
 */
const uploadSourceMaps = () => {
	const authToken = process.env.SENTRY_AUTH_TOKEN;
	if (!authToken) return [];
	return sentryVitePlugin({
		org: 'mserve',
		project: 'mserve',
		authToken,
		telemetry: false,
		// The same name `lib/sentry.ts` puts on every event.
		release: { name: `mserve@${version}`, inject: false, setCommits: false, deploy: false },
		// Never shipped inside the app, also when the upload fails.
		sourcemaps: { delete: true },
		// Unreadable stack traces are no reason to stop a release.
		errorHandler: (error) => {
			console.warn(`::warning title=Source maps were not uploaded::${error.message.replace(/\s+/g, ' ')}`);
		},
	});
};

// https://vitejs.dev/config/
export default defineConfig(async () => ({
	plugins: [react(), tailwindcss(), uploadSourceMaps()],
	resolve: {
		alias: {
			'@': path.resolve(__dirname, './src'),
		},
	},
	build: {
		rollupOptions: {
			input: {
				main: path.resolve(__dirname, 'index.html'),
				splashscreen: path.resolve(__dirname, 'splashscreen.html'),
			},
		},
	},

	// Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
	//
	// 1. prevent vite from obscuring rust errors
	clearScreen: false,
	// 2. tauri expects a fixed port, fail if that port is not available
	server: {
		port: 1420,
		strictPort: true,
		host: host || false,
		hmr: host
			? {
					protocol: 'ws',
					host,
					port: 1421,
				}
			: undefined,
		watch: {
			// 3. tell vite to ignore watching `src-tauri`
			ignored: ['**/src-tauri/**'],
		},
	},
}));
