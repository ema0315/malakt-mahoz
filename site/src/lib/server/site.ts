import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { imageSize } from 'image-size';
import { TABS, type Kind, type NavPage, type NavTab, type TabId } from '#lib/nav.js';
import { ROOT, headingIds, parse, proseProblems, render, resolveHref, type Heading, type LinkTable, type Section } from './markdown';
import { loadTools, toolSections, type ToolGroup } from './tools';

export interface Page extends NavPage {
	kind: Kind;
	source: string;
	description: string;
	html: string;
	headings: Heading[];
	sections: Section[];
	updated: string | null;
	markdown: string;
	tools?: ToolGroup[];
}

export interface Site {
	tabs: NavTab[];
	pages: Page[];
	readme: Readme;
}

export interface Readme {
	tagline: string;
	shots: { alt: string; light: string; dark: string | null; width: number; height: number }[];
	features: { name: string; text: string; url: string | null }[];
}

export class SiteError extends Error {
	constructor(problems: string[]) {
		super(`ドキュメントサイトを作れませんでした。${new Set(problems).size} 件:\n` + [...new Set(problems)].map((p) => `  - ${p}`).join('\n'));
	}
}

function read(rel: string): string {
	return fs.readFileSync(path.join(ROOT, rel), 'utf8');
}

let shallowChecked = false;
function lastUpdated(rel: string): string | null {
	if (!shallowChecked) {
		const shallow = execFileSync('git', ['rev-parse', '--is-shallow-repository'], { cwd: ROOT, encoding: 'utf8' }).trim();
		if (shallow === 'true') {
			throw new SiteError(['git の履歴が浅いので、最終更新の日付を出せません。actions/checkout の fetch-depth: 0 で全部の履歴を取ってからビルドしてください']);
		}
		shallowChecked = true;
	}
	const out = execFileSync('git', ['log', '-1', '--format=%cs', '--', rel], { cwd: ROOT, encoding: 'utf8' }).trim();
	return out || null;
}

export function readmeSection(md: string, name: string): string | null {
	const lines = md.split('\n');
	const start = lines.findIndex((l) => l.trim() === `## ${name}`);
	if (start < 0) return null;
	let end = lines.findIndex((l, i) => i > start && /^## /.test(l));
	if (end < 0) end = lines.length;
	return lines.slice(start + 1, end).join('\n').trim();
}

export function rewriteMarkdown(md: string, from: string, table: LinkTable, siteUrl: string): string {
	return md.replace(/(!?)\[([^\]]*)\]\(([^)\s]+)(\s+"[^"]*")?\)/g, (all, bang: string, text: string, href: string, title = '') => {
		const r = resolveHref(href, from, table, 'markdown');
		if ('error' in r) return all;
		const url = r.external || r.url.startsWith('#') ? r.url : siteUrl + r.url;
		return `${bang}[${text}](${url}${title})`;
	});
}

export function parseReadme(md: string, table: LinkTable, problems: string[]): Readme {
	const lines = md.split('\n');
	const h1 = lines.findIndex((l) => l.startsWith('# '));
	const tagline = lines.slice(h1 + 1).find((l) => l.trim() && !l.startsWith('[![') && !l.startsWith('!['))?.trim() ?? '';
	if (!tagline) problems.push('README.md: アプリの説明の一文が見つかりません');

	const shots: Readme['shots'] = [];
	for (const m of md.matchAll(/<img alt="([^"]+)" src="([^"]+)"/g)) {
		const [, alt, src] = m;
		const light = path.posix.normalize(src);
		const r = resolveHref(light, 'README.md', table);
		if ('error' in r) {
			problems.push(`README.md: ${r.error}`);
			continue;
		}
		const abs = path.join(ROOT, light);
		const darkRel = light.replace(/-light(\.\w+)$/, '-dark$1');
		const dark = darkRel !== light && fs.existsSync(path.join(ROOT, darkRel)) ? `/images/${path.posix.basename(darkRel)}` : null;
		const size = imageDims(abs);
		shots.push({ alt, light: r.url, dark, ...size });
	}

	const features: Readme['features'] = [];
	const section = readmeSection(md, '機能');
	if (!section) problems.push('README.md: 「## 機能」の節がありません');
	const rows = (section ?? '').split('\n').filter((l) => l.startsWith('|'));
	for (const line of rows.slice(2)) {
		const [nameCell, textCell] = line.replace(/^\|/, '').replace(/\|$/, '').split('|').map((c) => c.trim());
		if (!nameCell || !textCell) continue;
		let url: string | null = null;
		const link = nameCell.match(/^\[([^\]]*)\]\(([^)]+)\)$/);
		if (link) {
			const r = resolveHref(link[2], 'README.md', table);
			if ('error' in r) problems.push(`README.md: ${r.error}`);
			else url = r.url;
		}
		const name = link ? link[1] : nameCell;
		const text = textCell
			.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
			.replace(/`([^`]*)`/g, '$1')
			.replace(/\*\*([^*]*)\*\*/g, '$1');
		features.push({ name, text, url });
	}
	if (section && features.length === 0) problems.push('README.md: 「## 機能」の一覧を読めませんでした');
	return { tagline, shots, features };
}

function imageDims(abs: string): { width: number; height: number } {
	const { width, height } = imageSize(fs.readFileSync(abs));
	return { width: width ?? 0, height: height ?? 0 };
}

function signature(): string {
	const files = [
		...fs.readdirSync(path.join(ROOT, 'docs')).map((f) => `docs/${f}`),
		'README.md',
		'api/generated/tools.json'
	];
	return files.map((f) => `${f}:${fs.statSync(path.join(ROOT, f)).mtimeMs}`).join('|');
}

let cache: { sig: string; site: Promise<Site> } | null = null;

export function getSite(): Promise<Site> {
	const sig = signature();
	if (!cache || cache.sig !== sig) {
		cache = { sig, site: build() };
		cache.site.catch(() => {
			cache = null;
		});
	}
	return cache.site;
}

export function siteUrl(): string {
	return (process.env.SITE_URL ?? '').replace(/\/$/, '');
}

async function build(): Promise<Site> {
	const problems: string[] = [];
	if (!fs.existsSync(path.join(ROOT, 'docs'))) throw new SiteError([`${ROOT} に docs/ が見つかりません。site/ の中で実行してください`]);

	const docFiles = fs
		.readdirSync(path.join(ROOT, 'docs'))
		.filter((f) => f.endsWith('.md'))
		.map((f) => f.slice(0, -3));
	const seen = new Map<string, string>();
	const entries: { tab: TabId; base: string; group: string; slug: string; label?: string; kind: Kind }[] = [];
	for (const tab of TABS) {
		for (const group of tab.groups) {
			for (const e of group.pages) {
				const kind = e.kind ?? 'doc';
				const key = `${tab.id}/${e.slug}`;
				if (seen.has(e.slug)) problems.push(`nav.ts: 「${e.slug}」が ${seen.get(e.slug)} と ${key} の 2 回あります`);
				seen.set(e.slug, key);
				if (kind === 'doc' && !docFiles.includes(e.slug)) problems.push(`nav.ts: docs/${e.slug}.md がありません`);
				entries.push({ tab: tab.id, base: tab.base, group: group.title, slug: e.slug, label: e.label, kind });
			}
		}
	}
	for (const f of docFiles) {
		if (!entries.some((e) => e.kind === 'doc' && e.slug === f)) {
			problems.push(`docs/${f}.md が site/src/lib/nav.ts のサイトの並びにありません`);
		}
	}

	const readmeMd = read('README.md');
	problems.push(...proseProblems(parse(readmeMd), 'README.md'));
	const table: LinkTable = { pages: new Map(), anchors: new Map() };
	table.pages.set('README.md', '/');
	for (const e of entries) {
		if (e.kind === 'doc') {
			const rel = `docs/${e.slug}.md`;
			table.pages.set(rel, `${e.base}/${e.slug}`);
			table.anchors.set(rel, headingIds(read(rel)));
		}
	}

	const url = siteUrl();
	const tools = loadTools(problems);
	const pages: Page[] = [];
	for (const e of entries) {
		const pageUrl = `${e.base}/${e.slug}`;
		if (e.kind === 'doc') {
			const source = `docs/${e.slug}.md`;
			const md = read(source);
			const r = await render(md, source, table, problems);
			if (!r.title) problems.push(`${source}: 最初の行に # の題がありません`);
			pages.push({
				tab: e.tab, group: e.group, slug: e.slug, url: pageUrl, kind: e.kind, source,
				title: r.title, label: e.label ?? r.title, description: r.description,
				html: r.html, headings: r.headings, sections: r.sections,
				updated: lastUpdated(source), markdown: rewriteMarkdown(md, source, table, url)
			});
		} else if (e.kind === 'install') {
			const section = readmeSection(readmeMd, '起動とビルド');
			if (!section) {
				problems.push('README.md: 「## 起動とビルド」の節がありません');
				continue;
			}
			const md = `# ${e.label}\n\n## ソースからのビルド\n\n${section}\n`;
			const r = await render(md, 'README.md', table, problems);
			pages.push({
				tab: e.tab, group: e.group, slug: e.slug, url: pageUrl, kind: e.kind, source: 'README.md',
				title: e.label ?? 'インストール', label: e.label ?? 'インストール',
				description: 'GitHub Releases からダウンロードして使います。ソースからもビルドできます。',
				html: r.html,
				headings: [{ depth: 2, id: 'download', text: 'ダウンロード' }, ...r.headings],
				sections: r.sections, updated: lastUpdated('README.md'),
				markdown: rewriteMarkdown(md, 'README.md', table, url)
			});
		} else {
			const title = 'MCP とアプリの中の AI のツール';
			pages.push({
				tab: e.tab, group: e.group, slug: e.slug, url: pageUrl, kind: e.kind, source: 'api/generated/tools.json',
				title, label: e.label ?? title,
				description: 'アプリの中の AI、MCP のサーバー、malakt-mahoz call のコマンドが使うツールの一覧です。',
				html: '', tools: tools.groups,
				headings: tools.groups.map((g) => ({ depth: 2 as const, id: g.id, text: g.title })),
				sections: toolSections(tools.groups), updated: lastUpdated('api/generated/tools.json'),
				markdown: tools.markdown
			});
		}
	}

	const readme = parseReadme(readmeMd, table, problems);
	if (problems.length) throw new SiteError(problems);

	const tabs: NavTab[] = TABS.map((t) => ({
		id: t.id, label: t.label, base: t.base, title: t.title,
		groups: t.groups.map((g) => ({
			title: g.title,
			pages: pages
				.filter((p) => p.tab === t.id && p.group === g.title)
				.map(({ tab, group, slug, url, label, title }) => ({ tab, group, slug, url, label, title }))
		}))
	}));
	return { tabs, pages, readme };
}
