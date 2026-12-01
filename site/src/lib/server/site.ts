// サイト全体の中身を、リポジトリの docs/・README.md・api/generated/tools.json から作る。
// 行き先のないリンク、ない画像、nav.ts にない文書・二重の文書は、全部並べてビルドを止める
// （一部だけのサイトを出さない）。
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { imageSize } from 'image-size';
import { TABS, type Kind, type NavPage, type NavTab, type TabId } from '#lib/nav.js';
import { ROOT, headingIds, render, resolveHref, type Heading, type LinkTable, type Section } from './markdown';
import { loadTools, toolSections, type ToolGroup } from './tools';

export interface Page extends NavPage {
	kind: Kind;
	/** リポジトリの中の元のファイル（GitHub で編集のリンクと、最終更新に使う） */
	source: string;
	description: string;
	html: string;
	headings: Heading[];
	sections: Section[];
	/** git の最後のコミットの日付（YYYY-MM-DD）。まだコミットしていなければ null */
	updated: string | null;
	/** .md の URL で返す Markdown（リンクはサイトの URL に書き換えたもの） */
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
		super(`ドキュメントサイトを作れませんでした（${problems.length} 件）:\n` + problems.map((p) => `  - ${p}`).join('\n'));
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
			throw new SiteError(['git の履歴が浅いので、最終更新の日付を出せません。全部の履歴を取ってから（actions/checkout の fetch-depth: 0）ビルドしてください']);
		}
		shallowChecked = true;
	}
	const out = execFileSync('git', ['log', '-1', '--format=%cs', '--', rel], { cwd: ROOT, encoding: 'utf8' }).trim();
	return out || null;
}

/** README の「## 名前」の節の Markdown（見出しは含めない） */
export function readmeSection(md: string, name: string): string | null {
	const lines = md.split('\n');
	const start = lines.findIndex((l) => l.trim() === `## ${name}`);
	if (start < 0) return null;
	let end = lines.findIndex((l, i) => i > start && /^## /.test(l));
	if (end < 0) end = lines.length;
	return lines.slice(start + 1, end).join('\n').trim();
}

/** Markdown の中のリンクと画像のパスを、サイトの URL に書き換える（.md で返すときに使う） */
function rewriteMarkdown(md: string, from: string, table: LinkTable, siteUrl: string): string {
	return md.replace(/(!?)\[([^\]]*)\]\(([^)\s]+)(\s+"[^"]*")?\)/g, (all, bang: string, text: string, href: string, title = '') => {
		const r = resolveHref(href, from, table, 'markdown');
		if ('error' in r) return all;
		const url = r.external || r.url.startsWith('#') ? r.url : siteUrl + r.url;
		return `${bang}[${text}](${url}${title})`;
	});
}

function parseReadme(md: string, table: LinkTable, problems: string[]): Readme {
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
	for (const line of (section ?? '').split('\n')) {
		const m = line.match(/^- \*\*(.+?)\*\*[（(]?[^:：]*?[)）]?[:：]\s*(.+)$/);
		if (!m) continue;
		const [, name, rest] = m;
		let url: string | null = null;
		const link = rest.match(/\[[^\]]*\]\((docs\/[^)]+\.md)\)/);
		if (link) {
			const r = resolveHref(link[1], 'README.md', table);
			if ('error' in r) problems.push(`README.md: ${r.error}`);
			else url = r.url;
		}
		// 説明は、リンクの括弧と Markdown の印を外した文にする
		const text = rest
			.replace(/[（(][^（()）]*\[[^\]]*\]\([^)]*\)[^（()）]*[)）]/g, '')
			.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
			.replace(/`([^`]*)`/g, '$1')
			.replace(/\*\*([^*]*)\*\*/g, '$1')
			.trim();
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

/** サイトの中身。ビルドの間は 1 回だけ作り、開発中は元のファイルが変わったら作り直す */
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

/** .md と llms.txt に書く URL の頭。GitHub Pages のビルドでは configure-pages の base_url が入る */
export function siteUrl(): string {
	return (process.env.SITE_URL ?? '').replace(/\/$/, '');
}

async function build(): Promise<Site> {
	const problems: string[] = [];
	if (!fs.existsSync(path.join(ROOT, 'docs'))) throw new SiteError([`docs/ が見つかりません（${ROOT}）。site/ の中で実行してください`]);

	// 1. 並び（nav.ts）と docs/ を突き合わせる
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
				if (seen.has(e.slug)) problems.push(`nav.ts: 「${e.slug}」が 2 回あります（${seen.get(e.slug)} と ${key}）`);
				seen.set(e.slug, key);
				if (kind === 'doc' && !docFiles.includes(e.slug)) problems.push(`nav.ts: docs/${e.slug}.md がありません`);
				entries.push({ tab: tab.id, base: tab.base, group: group.title, slug: e.slug, label: e.label, kind });
			}
		}
	}
	for (const f of docFiles) {
		if (!entries.some((e) => e.kind === 'doc' && e.slug === f)) {
			problems.push(`docs/${f}.md がサイトの並び（site/src/lib/nav.ts）にありません`);
		}
	}

	// 2. リンクの表
	const readmeMd = read('README.md');
	const table: LinkTable = { pages: new Map(), anchors: new Map() };
	table.pages.set('README.md', '/');
	for (const e of entries) {
		if (e.kind === 'doc') {
			const rel = `docs/${e.slug}.md`;
			table.pages.set(rel, `${e.base}/${e.slug}`);
			table.anchors.set(rel, headingIds(read(rel)));
		}
	}

	// 3. 各ページ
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
			const md = `# ${e.label}\n\n## ソースからビルドする\n\n${section}\n`;
			const r = await render(md, 'README.md', table, problems);
			pages.push({
				tab: e.tab, group: e.group, slug: e.slug, url: pageUrl, kind: e.kind, source: 'README.md',
				title: e.label ?? 'インストール', label: e.label ?? 'インストール',
				description: 'GitHub Releases からダウンロードして使います。ソースからもビルドできます。',
				html: r.html,
				headings: [{ depth: 2, id: 'download', text: 'ダウンロードする' }, ...r.headings],
				sections: r.sections, updated: lastUpdated('README.md'),
				markdown: rewriteMarkdown(md, 'README.md', table, url)
			});
		} else {
			const title = 'MCP とアプリの中の AI のツール';
			pages.push({
				tab: e.tab, group: e.group, slug: e.slug, url: pageUrl, kind: e.kind, source: 'api/generated/tools.json',
				title, label: e.label ?? title,
				description: 'アプリの中の AI、MCP のサーバー、コマンド（malakt-mahoz call）が使うツールの一覧です。',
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
