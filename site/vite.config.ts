import tailwindcss from '@tailwindcss/vite';
import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig({
	plugins: [
		tailwindcss(),
		sveltekit({
			compilerOptions: {
				// Force runes mode for the project, except for libraries. Can be removed in svelte 6.
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			// GitHub Pages は見つからない URL に 404.html を返す
			adapter: adapter({ fallback: '404.html' })
		})
	],
	server: {
		// docs/ と README.md はリポジトリの上の階層にある
		fs: { allow: ['..'] }
	}
});
