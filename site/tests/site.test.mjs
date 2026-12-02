import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { imageSize } from 'image-size';
import { load, site as siteDir } from './vite.mjs';

process.env.MALAKT_SITE_RELEASES = 'skip';
delete process.env.SITE_URL;

const root = path.resolve(siteDir, '..');
const read = (rel) => fs.readFileSync(path.join(root, rel), 'utf8');
const lib = await load('/src/lib/server/site.ts');
const routes = await load('/src/lib/server/routes.ts');
const { TABS, REPO, REPO_URL, APP_NAME } = await load('/src/lib/nav.ts');
const { headingIds } = await load('/src/lib/server/markdown.ts');
const site = await lib.getSite();
const tools = JSON.parse(read('api/generated/tools.json')).tools;

const images = fs.readdirSync(path.join(root, 'docs/images'));
const pair = images.find((f) => /-light\.\w+$/.test(f) && images.includes(f.replace('-light', '-dark')));
const single = images.find((f) => !/-(light|dark)\.\w+$/.test(f));

const table = () => ({
	pages: new Map([
		['README.md', '/'],
		['docs/q7xk2mvp.md', '/docs/q7xk2mvp']
	]),
	anchors: new Map([['docs/q7xk2mvp.md', new Set(['k3vb8wza'])]])
});

const entries = TABS.flatMap((t) =>
	t.groups.flatMap((g) => g.pages.map((e) => ({ tab: t.id, base: t.base, group: g.title, ...e, kind: e.kind ?? 'doc' })))
);
const fullTable = () => {
	const t = { pages: new Map([['README.md', '/']]), anchors: new Map() };
	for (const e of entries.filter((e) => e.kind === 'doc')) {
		t.pages.set(`docs/${e.slug}.md`, `${e.base}/${e.slug}`);
		t.anchors.set(`docs/${e.slug}.md`, headingIds(read(`docs/${e.slug}.md`)));
	}
	return t;
};

test('the repository of the site is the one on github', () => {
	assert.equal(REPO_URL, `https://github.com/${REPO}`);
	assert.equal(APP_NAME, 'Malakt Mahoz');
});

test('readmeSection gives the text under a level two heading up to the next one', () => {
	const md = '# q7xk\n\n## r9tn\n\n日本国民は\n\n### k3vb\n\nx8hc\n\n## m2pd\n\nt4wz\n';
	assert.equal(lib.readmeSection(md, 'r9tn'), '日本国民は\n\n### k3vb\n\nx8hc');
	assert.equal(lib.readmeSection(md, 'm2pd'), 't4wz');
});

test('rewriteMarkdown turns links into absolute markdown urls of the site', () => {
	const md = [
		'[a](docs/q7xk2mvp.md#k3vb8wza "r9tn")',
		'[b](https://q7xk2mvp.example/)',
		'[c](#k3vb8wza)',
		`![d](docs/images/${single})`,
		'[e](Cargo.toml)'
	].join('\n');
	assert.equal(
		lib.rewriteMarkdown(md, 'README.md', table(), 'https://q7xk2mvp.example'),
		[
			'[a](https://q7xk2mvp.example/docs/q7xk2mvp.md#k3vb8wza "r9tn")',
			'[b](https://q7xk2mvp.example/)',
			'[c](#k3vb8wza)',
			`![d](https://q7xk2mvp.example/images/${single})`,
			`[e](${REPO_URL}/blob/main/Cargo.toml)`
		].join('\n')
	);
});

test('parseReadme reads the tagline, the screenshots and the features', () => {
	const md = [
		'# q7xk2mvp',
		'',
		'[![r9tn](https://q7xk2mvp.example/r9tn.svg)](https://q7xk2mvp.example/)',
		'![k3vb](https://q7xk2mvp.example/k3vb.svg)',
		'',
		'日本国民は ',
		'',
		`<img alt="x8hc" src="docs/images/${pair}">`,
		`<img alt="m2pd" src="docs/images/${single}">`,
		'',
		'## 機能',
		'',
		'- **t4wz**: 正当に選挙された（[docs/q7xk2mvp.md](docs/q7xk2mvp.md)）',
		'- **v6qr**（b5nj）: `g7ls` と **国会** と [代表者](https://q7xk2mvp.example/)',
		'- r9tn',
		'',
		'## k3vb',
		'',
		'- **x8hc**: m2pd'
	].join('\n');
	const problems = [];
	const readme = lib.parseReadme(md, table(), problems);
	assert.deepEqual(problems, []);
	assert.equal(readme.tagline, '日本国民は');
	const size = (f) => {
		const { width, height } = imageSize(fs.readFileSync(path.join(root, 'docs/images', f)));
		return { width, height };
	};
	assert.deepEqual(readme.shots, [
		{ alt: 'x8hc', light: `/images/${pair}`, dark: `/images/${pair.replace('-light', '-dark')}`, ...size(pair) },
		{ alt: 'm2pd', light: `/images/${single}`, dark: null, ...size(single) }
	]);
	assert.deepEqual(readme.features, [
		{ name: 't4wz', text: '正当に選挙された', url: '/docs/q7xk2mvp' },
		{ name: 'v6qr', text: 'g7ls と 国会 と 代表者', url: null }
	]);
});

test('siteUrl comes from SITE_URL without the trailing slash', () => {
	assert.equal(lib.siteUrl(), '');
	process.env.SITE_URL = 'https://q7xk2mvp.example/r9tn/';
	try {
		assert.equal(lib.siteUrl(), 'https://q7xk2mvp.example/r9tn');
	} finally {
		delete process.env.SITE_URL;
	}
});

test('getSite returns the same site while the documents are unchanged', async () => {
	assert.equal(await lib.getSite(), site);
	assert.equal(lib.getSite(), lib.getSite());
});

test('the site has one page per entry of the navigation in its order', () => {
	assert.deepEqual(
		site.pages.map((p) => [p.tab, p.group, p.slug, p.url, p.kind]),
		entries.map((e) => [e.tab, e.group, e.slug, `${e.base}/${e.slug}`, e.kind])
	);
});

test('the tabs of the site follow the navigation and list their pages', () => {
	assert.deepEqual(
		site.tabs.map((t) => [t.id, t.label, t.base, t.title, t.groups.map((g) => g.title)]),
		TABS.map((t) => [t.id, t.label, t.base, t.title, t.groups.map((g) => g.title)])
	);
	for (const tab of site.tabs) {
		for (const g of tab.groups) {
			assert.deepEqual(
				g.pages,
				site.pages
					.filter((p) => p.tab === tab.id && p.group === g.title)
					.map(({ tab, group, slug, url, label, title }) => ({ tab, group, slug, url, label, title }))
			);
		}
	}
});

test('a document page is rendered from its file in docs', () => {
	const e = entries.find((e) => e.kind === 'doc');
	const page = site.pages.find((p) => p.slug === e.slug);
	const md = read(`docs/${e.slug}.md`);
	assert.equal(page.source, `docs/${e.slug}.md`);
	assert.equal(page.title, md.split('\n')[0].replace(/^# /, ''));
	assert.equal(page.label, e.label ?? page.title);
	assert.equal(page.updated, execFileSync('git', ['log', '-1', '--format=%cs', '--', page.source], { cwd: root, encoding: 'utf8' }).trim());
	assert.equal(page.markdown, lib.rewriteMarkdown(md, page.source, fullTable(), ''));
	assert.ok(page.html.length > 0);
	assert.equal(page.sections[0].heading, page.title);
});

test('every document page has its title as label unless the navigation names it', () => {
	for (const e of entries.filter((e) => e.kind === 'doc')) {
		const page = site.pages.find((p) => p.slug === e.slug);
		assert.equal(page.label, e.label ?? page.title);
		assert.match(page.updated, /^\d{4}-\d{2}-\d{2}$/);
	}
});

test('the install page is made from the install and build sections of the readme', () => {
	const e = entries.find((e) => e.kind === 'install');
	const page = site.pages.find((p) => p.slug === e.slug);
	const readme = read('README.md');
	assert.equal(page.source, 'README.md');
	assert.equal(page.title, e.label);
	assert.equal(page.description, 'ワンライナーか GitHub Releases からのダウンロードで入れます。ソースからもビルドできます。');
	assert.deepEqual(page.headings[0], { depth: 2, id: 'ワンライナーで入れる', text: 'ワンライナーで入れる' });
	assert.deepEqual(page.headings[1], { depth: 2, id: 'download', text: 'ダウンロードする' });
	assert.deepEqual(page.headings[2], { depth: 2, id: 'ソースからビルドする', text: 'ソースからビルドする' });
	const intro = page.intro.replace(/<[^>]+>/g, '');
	assert.match(intro, /curl -fsSL \S+\/install\.sh \| sh/);
	assert.match(intro, /irm \S+\/install\.ps1 \| iex/);
	assert.equal(
		page.markdown,
		lib.rewriteMarkdown(
			`# ${e.label}\n\n## ワンライナーで入れる\n\n${lib.readmeSection(readme, 'インストール')}\n\n## ソースからビルドする\n\n${lib.readmeSection(readme, '起動とビルド')}\n`,
			'README.md',
			fullTable(),
			''
		)
	);
});

test('the install scripts are served as utf-8 text from the root of the site', () => {
	const headers = fs.readFileSync(path.join(siteDir, 'static/_headers'), 'utf8');
	for (const script of ['install.sh', 'install.ps1']) {
		assert.ok(fs.existsSync(path.join(siteDir, 'static', script)));
		assert.match(headers, new RegExp(`^/${script.replace('.', '\\.')}\\n  Content-Type: text/plain; charset=utf-8$`, 'm'));
	}
});

test('the tools page lists the tools of generated/tools.json', () => {
	const page = site.pages.find((p) => p.kind === 'tools');
	assert.equal(page.source, 'api/generated/tools.json');
	assert.equal(page.title, 'MCP とアプリの中の AI のツール');
	assert.equal(page.html, '');
	assert.deepEqual(
		page.tools.flatMap((g) => g.tools.map((t) => t.name)),
		[...new Set(tools.map((t) => t.group))].flatMap((g) => tools.filter((t) => t.group === g).map((t) => t.name))
	);
	assert.deepEqual(
		page.headings,
		page.tools.map((g) => ({ depth: 2, id: g.id, text: g.title }))
	);
});

test('the readme part of the site has the tagline, screenshots and features', () => {
	const problems = [];
	assert.deepEqual(site.readme, lib.parseReadme(read('README.md'), fullTable(), problems));
	assert.deepEqual(problems, []);
	assert.ok(site.readme.tagline.length > 0);
	assert.ok(site.readme.shots.length > 0);
	assert.ok(site.readme.features.length > 0);
});

test('tabEntries lists the slugs of a tab', async () => {
	assert.deepEqual(
		await routes.tabEntries('dev'),
		entries.filter((e) => e.tab === 'dev').map((e) => ({ slug: e.slug }))
	);
});

test('tabIndex lists the groups of a tab with the description of each page', async () => {
	const index = await routes.tabIndex('docs');
	assert.equal(index.tab, site.tabs[0]);
	assert.deepEqual(
		index.groups,
		site.tabs[0].groups.map((g) => ({
			title: g.title,
			pages: g.pages.map((p) => {
				const full = site.pages.find((x) => x.url === p.url);
				return { url: p.url, label: p.label, title: p.title, description: full.description };
			})
		}))
	);
});

test('docPage gives the page with the previous and next page of the same tab', async () => {
	const docs = site.pages.filter((p) => p.tab === 'docs');
	const first = await routes.docPage('docs', docs[0].slug);
	assert.equal(first.prev, null);
	assert.deepEqual(first.next, { url: docs[1].url, label: docs[1].label });
	assert.equal(first.latest, null);
	assert.equal('markdown' in first.page, false);
	assert.equal('sections' in first.page, false);
	assert.equal(first.page.html, docs[0].html);
	const last = await routes.docPage('docs', docs.at(-1).slug);
	assert.deepEqual(last.prev, { url: docs.at(-2).url, label: docs.at(-2).label });
	assert.equal(last.next, null);
});

test('markdownOf answers the markdown of the page', async () => {
	const page = site.pages.find((p) => p.tab === 'dev');
	const res = await routes.markdownOf('dev', page.slug);
	assert.equal(res.headers.get('content-type'), 'text/markdown; charset=utf-8');
	assert.equal(await res.text(), page.markdown);
});

test('the layout prerenders every page without a trailing slash and loads the tabs', async () => {
	const layout = await load('/src/routes/+layout.ts');
	assert.equal(layout.prerender, true);
	assert.equal(layout.trailingSlash, 'never');
	const server = await load('/src/routes/+layout.server.ts');
	assert.deepEqual(await server.load(), { tabs: site.tabs });
});

test('the top page loads the readme and the latest release', async () => {
	const top = await load('/src/routes/+page.server.ts');
	assert.deepEqual(await top.load(), { readme: site.readme, latest: null });
});

test('the changelog loads the releases', async () => {
	const changelog = await load('/src/routes/changelog/+page.server.ts');
	assert.deepEqual(await changelog.load(), { releases: [] });
});

for (const tab of ['docs', 'dev']) {
	test(`the ${tab} routes load the index, the pages and their markdown`, async () => {
		const index = await load(`/src/routes/${tab}/+page.server.ts`);
		assert.deepEqual(await index.load(), await routes.tabIndex(tab));
		const page = await load(`/src/routes/${tab}/[slug]/+page.server.ts`);
		const slugs = await page.entries();
		assert.deepEqual(slugs, await routes.tabEntries(tab));
		assert.deepEqual(await page.load({ params: slugs[0] }), await routes.docPage(tab, slugs[0].slug));
		const md = await load(`/src/routes/${tab}/[slug].md/+server.ts`);
		assert.equal(md.prerender, true);
		assert.deepEqual(await md.entries(), slugs);
		const res = await md.GET({ params: slugs[0] });
		assert.equal(await res.text(), site.pages.find((p) => p.tab === tab && p.slug === slugs[0].slug).markdown);
	});
}

test('llms.txt lists every page with a link to its markdown and its description', async () => {
	const route = await load('/src/routes/llms.txt/+server.ts');
	assert.equal(route.prerender, true);
	const res = await route.GET();
	assert.equal(res.headers.get('content-type'), 'text/plain; charset=utf-8');
	const text = await res.text();
	const lines = text.split('\n');
	assert.equal(lines[0], '# Malakt Mahoz');
	assert.equal(lines[2], `> ${site.readme.tagline}。macOS・Windows・Linux で動くデスクトップアプリです。`);
	assert.ok(text.includes('全部のページをつないだものは /llms-full.txt です。'));
	for (const tab of site.tabs) {
		for (const g of tab.groups) {
			assert.ok(lines.includes(`## ${tab.label} / ${g.title}`));
			for (const p of g.pages) {
				const full = site.pages.find((x) => x.url === p.url);
				assert.ok(lines.includes(`- [${p.title}](${p.url}.md)${full.description ? `: ${full.description}` : ''}`));
			}
		}
	}
});

test('llms-full.txt joins the markdown of every page', async () => {
	const route = await load('/src/routes/llms-full.txt/+server.ts');
	assert.equal(route.prerender, true);
	const res = await route.GET();
	assert.equal(res.headers.get('content-type'), 'text/plain; charset=utf-8');
	assert.equal(await res.text(), site.pages.map((p) => `<!-- ${p.url} -->\n\n${p.markdown.trim()}\n`).join('\n---\n\n'));
});

test('search.json has one entry per section of every page', async () => {
	const route = await load('/src/routes/search.json/+server.ts');
	assert.equal(route.prerender, true);
	const index = await (await route.GET()).json();
	const label = new Map(site.tabs.map((t) => [t.id, t.label]));
	assert.deepEqual(
		index,
		site.pages.flatMap((p) =>
			p.sections.map((s) => ({
				url: s.id ? `${p.url}#${s.id}` : p.url,
				page: p.title,
				where: `${label.get(p.tab)} / ${p.group}`,
				heading: s.id ? s.heading : '',
				text: s.text
			}))
		)
	);
});

test('sync-images copies docs/images to static/images', () => {
	const out = execFileSync(process.execPath, ['scripts/sync-images.mjs'], { cwd: siteDir, encoding: 'utf8' });
	assert.equal(out, `docs/images → static/images（${images.length} 個）\n`);
	assert.deepEqual(fs.readdirSync(path.join(siteDir, 'static/images')).sort(), [...images].sort());
});
