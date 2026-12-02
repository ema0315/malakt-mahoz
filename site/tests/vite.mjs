import { after } from 'node:test';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';

export const site = fileURLToPath(new URL('..', import.meta.url));

let server = null;

export async function load(path) {
	server ??= await createServer({
		root: site,
		configFile: `${site}vite.config.ts`,
		server: { middlewareMode: true, hmr: false, ws: false },
		appType: 'custom',
		logLevel: 'silent'
	});
	return server.ssrLoadModule(path);
}

after(async () => {
	await server?.close();
});
