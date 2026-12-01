// 文書のタブ（docs・dev）のページで共通の読み込み。
import { error } from '@sveltejs/kit';
import type { TabId } from '#lib/nav.js';
import { getSite } from './site';
import { getReleases } from './releases';

export async function tabEntries(tab: TabId) {
	const site = await getSite();
	return site.pages.filter((p) => p.tab === tab).map((p) => ({ slug: p.slug }));
}

export async function tabIndex(tab: TabId) {
	const site = await getSite();
	const t = site.tabs.find((x) => x.id === tab)!;
	return {
		tab: t,
		groups: t.groups.map((g) => ({
			title: g.title,
			pages: g.pages.map((p) => {
				const full = site.pages.find((x) => x.url === p.url)!;
				return { url: p.url, label: p.label, title: p.title, description: full.description };
			})
		}))
	};
}

export async function docPage(tab: TabId, slug: string) {
	const site = await getSite();
	const i = site.pages.findIndex((p) => p.tab === tab && p.slug === slug);
	if (i < 0) error(404, 'ページが見つかりません');
	const { markdown: _md, sections: _s, ...page } = site.pages[i];
	const near = (j: number) => {
		const p = site.pages[j];
		return p && p.tab === tab ? { url: p.url, label: p.label } : null;
	};
	const releases = page.kind === 'install' ? await getReleases() : null;
	const latest = releases?.find((r) => !r.prerelease) ?? null;
	return { page, prev: near(i - 1), next: near(i + 1), latest };
}

export async function markdownOf(tab: TabId, slug: string) {
	const site = await getSite();
	const p = site.pages.find((x) => x.tab === tab && x.slug === slug);
	if (!p) error(404, 'ページが見つかりません');
	return new Response(p.markdown, { headers: { 'content-type': 'text/markdown; charset=utf-8' } });
}
