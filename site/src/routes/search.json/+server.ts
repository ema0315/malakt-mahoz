import { json } from '@sveltejs/kit';
import { getSite } from '#lib/server/site.js';
import type { RequestHandler } from './$types';

export const prerender = true;

export const GET: RequestHandler = async () => {
	const site = await getSite();
	return json(
		site.pages.flatMap((p) =>
			p.sections.map((s) => ({
				url: s.id ? `${p.url}#${s.id}` : p.url,
				page: p.label,
				group: p.group,
				heading: s.id ? s.heading : '',
				text: s.text
			}))
		)
	);
};
