// 全部のページの Markdown を、サイトの並びの順につないだもの。
import { getSite, siteUrl } from '#lib/server/site.js';
import type { RequestHandler } from './$types';

export const prerender = true;

export const GET: RequestHandler = async () => {
	const site = await getSite();
	const url = siteUrl();
	const body = site.pages.map((p) => `<!-- ${url}${p.url} -->\n\n${p.markdown.trim()}\n`).join('\n---\n\n');
	return new Response(body, { headers: { 'content-type': 'text/plain; charset=utf-8' } });
};
