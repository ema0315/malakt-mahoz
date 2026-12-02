// Markdown を HTML にする。リンクと画像はサイトの URL に書き換え、行き先がないものは
// エラーとして集める（呼ぶ側が全部まとめてビルドを止める）。
import fs from 'node:fs';
import path from 'node:path';
import { unified } from 'unified';
import remarkParse from 'remark-parse';
import remarkGfm from 'remark-gfm';
import remarkRehype from 'remark-rehype';
import rehypeSlug from 'rehype-slug';
import rehypeAutolinkHeadings from 'rehype-autolink-headings';
import rehypeShiki from '@shikijs/rehype';
import rehypeStringify from 'rehype-stringify';
import GithubSlugger from 'github-slugger';
import { visit, SKIP } from 'unist-util-visit';
import { toString as mdToString } from 'mdast-util-to-string';
import { toString as hastToString } from 'hast-util-to-string';
import { imageSize } from 'image-size';
import type { Root as MdRoot, Heading as MdHeading, Paragraph } from 'mdast';
import type { Root as HRoot, Element, ElementContent } from 'hast';
import { REPO_URL } from '#lib/nav.js';

export const ROOT = path.resolve(process.cwd(), '..');

export interface Heading {
	depth: 2 | 3;
	id: string;
	text: string;
}

export interface Section {
	/** 見出しの ID。ページの最初の部分は空 */
	id: string;
	heading: string;
	text: string;
}

export interface Rendered {
	title: string;
	description: string;
	html: string;
	headings: Heading[];
	sections: Section[];
}

/** リンクの行き先を決めるための、サイト全体の表 */
export interface LinkTable {
	/** リポジトリの中のパス（docs/repeat.md）→ サイトの URL（/docs/repeat） */
	pages: Map<string, string>;
	/** リポジトリの中のパス → その文書の見出しの ID */
	anchors: Map<string, Set<string>>;
}

export function parse(md: string): MdRoot {
	return unified().use(remarkParse).use(remarkGfm).parse(md) as MdRoot;
}

/** GitHub と同じ規則で、文書の見出しの ID を全部出す（rehype-slug と同じ） */
export function headingIds(md: string): Set<string> {
	const slugger = new GithubSlugger();
	const ids = new Set<string>();
	visit(parse(md), 'heading', (node: MdHeading) => {
		ids.add(slugger.slug(mdToString(node)));
	});
	return ids;
}

function decode(s: string): string {
	try {
		return decodeURIComponent(s);
	} catch {
		return s;
	}
}

export type Target = 'html' | 'markdown';

/**
 * from（リポジトリの中のパス）に書いたリンクを、サイトの URL にする。
 * target が markdown なら、文書のページは .md の URL にする。行き先がなければ null と理由。
 */
export function resolveHref(
	href: string,
	from: string,
	table: LinkTable,
	target: Target = 'html'
): { url: string; external: boolean } | { error: string } {
	if (/^[a-z][a-z0-9+.-]*:/i.test(href)) return { url: href, external: true };
	const hashAt = href.indexOf('#');
	const pathPart = hashAt < 0 ? href : href.slice(0, hashAt);
	const hash = hashAt < 0 ? '' : decode(href.slice(hashAt + 1));
	const repoPath = pathPart
		? path.posix.normalize(path.posix.join(path.posix.dirname(from), decode(pathPart)))
		: from;
	if (repoPath.startsWith('..')) return { error: `リポジトリの外を指しています: ${href}` };

	const page = table.pages.get(repoPath);
	if (page !== undefined) {
		if (hash) {
			const ids = table.anchors.get(repoPath);
			if (ids && !ids.has(hash)) return { error: `見出しがありません: ${href}` };
		}
		const url = target === 'markdown' && page !== '/' ? `${page}.md` : page;
		return { url: pathPart ? url + (hash ? `#${hash}` : '') : `#${hash}`, external: false };
	}
	const abs = path.join(ROOT, repoPath);
	if (!fs.existsSync(abs)) return { error: `ファイルがありません: ${href}` };
	if (/^docs\/[^/]+\.md$/.test(repoPath)) return { error: `サイトの並び（nav.ts）にない文書です: ${href}` };
	if (repoPath.startsWith('docs/images/')) {
		return { url: `/images/${repoPath.slice('docs/images/'.length)}`, external: false };
	}
	const kind = fs.statSync(abs).isDirectory() ? 'tree' : 'blob';
	return { url: `${REPO_URL}/${kind}/main/${repoPath}${hash ? `#${hash}` : ''}`, external: true };
}

/** README などに書いた画像のパス（リポジトリの中）を、サイトの URL と大きさにする */
export function imageInfo(repoPath: string): { url: string; width: number; height: number } | null {
	if (!repoPath.startsWith('docs/images/')) return null;
	const abs = path.join(ROOT, repoPath);
	if (!fs.existsSync(abs)) return null;
	const { width, height } = imageSize(fs.readFileSync(abs));
	return { url: `/images/${repoPath.slice('docs/images/'.length)}`, width: width ?? 0, height: height ?? 0 };
}

function img(src: string, alt: string, size: { width: number; height: number }, className?: string): Element {
	return {
		type: 'element',
		tagName: 'img',
		properties: {
			src,
			alt,
			width: size.width,
			height: size.height,
			loading: 'lazy',
			decoding: 'async',
			...(className ? { className: [className] } : {})
		},
		children: []
	};
}

/** リンクと画像を書き換え、表を囲み、見出しと検索の区切りを集める */
function rehypeSite(opts: { from: string; table: LinkTable; errors: string[]; out: { headings: Heading[]; sections: Section[] }; title: string }) {
	return (tree: HRoot) => {
		visit(tree, 'element', (node: Element, index, parent) => {
			if (node.tagName === 'a' && typeof node.properties.href === 'string') {
				const r = resolveHref(node.properties.href, opts.from, opts.table);
				if ('error' in r) {
					opts.errors.push(`${opts.from}: ${r.error}`);
					return;
				}
				node.properties.href = r.url;
				if (r.external) {
					node.properties.target = '_blank';
					node.properties.rel = ['noopener', 'noreferrer'];
				}
			}
			if (node.tagName === 'img' && typeof node.properties.src === 'string' && parent && index !== undefined) {
				const src = node.properties.src;
				const alt = String(node.properties.alt ?? '');
				if (/^https?:/.test(src)) return;
				const repoPath = path.posix.normalize(path.posix.join(path.posix.dirname(opts.from), decode(src)));
				const info = imageInfo(repoPath);
				if (!info) {
					opts.errors.push(`${opts.from}: 画像がありません: ${src}`);
					return;
				}
				// ライトとダークの対があれば、サイトのテーマで切り替える
				const dark = repoPath.replace(/-light(\.\w+)$/, '-dark$1');
				const darkInfo = dark !== repoPath ? imageInfo(dark) : null;
				const replacement: Element = darkInfo
					? {
							type: 'element',
							tagName: 'span',
							properties: { className: ['img-pair'] },
							children: [img(info.url, alt, info, 'only-light'), img(darkInfo.url, alt, darkInfo, 'only-dark')]
						}
					: img(info.url, alt, info);
				parent.children[index] = replacement as ElementContent;
				return SKIP;
			}
		});

		// 表を横に送れる枠で囲む。リンクを書き換えたあとに別に回す（囲んだ所で中を飛ばすと、表の中のリンクを書き換えられない）
		visit(tree, 'element', (node: Element, index, parent) => {
			if (node.tagName === 'table' && parent && index !== undefined) {
				parent.children[index] = {
					type: 'element',
					tagName: 'div',
					properties: { className: ['table-wrap'] },
					children: [node]
				};
				return SKIP;
			}
		});

		// 題の H1 は本文に入れない（ページが別に出す）
		const h1 = tree.children.findIndex((n) => n.type === 'element' && n.tagName === 'h1');
		if (h1 >= 0) tree.children.splice(h1, 1);

		// 見出しと、検索の区切り（H2・H3 ごと）
		let current: Section = { id: '', heading: opts.title, text: '' };
		const sections: Section[] = [current];
		for (const node of tree.children) {
			if (node.type === 'element' && (node.tagName === 'h2' || node.tagName === 'h3')) {
				const id = String(node.properties.id ?? '');
				const text = hastToString(node).trim();
				opts.out.headings.push({ depth: node.tagName === 'h2' ? 2 : 3, id, text });
				current = { id, heading: text, text: '' };
				sections.push(current);
			} else if (node.type === 'element') {
				const t = hastToString(node).replace(/\s+/g, ' ').trim();
				if (t) current.text += (current.text ? ' ' : '') + t;
			}
		}
		opts.out.sections.push(...sections);
	};
}

/** 文字を数えて切る（バイトでは切らない） */
export function clip(s: string, n: number): string {
	const chars = Array.from(s);
	return chars.length > n ? chars.slice(0, n).join('') + '…' : s;
}

/**
 * Markdown を HTML にする。最初の H1 は題として抜き出し、本文には入れない。
 * errors に、行き先のないリンクと画像を足す。
 */
export async function render(md: string, from: string, table: LinkTable, errors: string[]): Promise<Rendered> {
	const tree = parse(md);
	let title = '';
	let description = '';
	const h1 = tree.children.find((n): n is MdHeading => n.type === 'heading' && n.depth === 1);
	if (h1) title = mdToString(h1);
	const firstPara = tree.children.find((n): n is Paragraph => n.type === 'paragraph');
	if (firstPara) description = clip(mdToString(firstPara).replace(/\s+/g, ' ').trim(), 120);

	const out = { headings: [] as Heading[], sections: [] as Section[] };
	// H1 も入れたまま slug を振る（GitHub と同じ数え方にして、#見出し のリンクをそろえる）。H1 は rehypeSite で抜く
	const processor = unified()
		.use(remarkRehype)
		.use(rehypeSlug)
		.use(rehypeSite, { from, table, errors, out, title })
		.use(rehypeAutolinkHeadings, {
			behavior: 'append',
			test: ['h2', 'h3', 'h4'],
			properties: { className: ['heading-anchor'], ariaLabel: 'この見出しへのリンク' },
			content: { type: 'text', value: '#' }
		})
		.use(rehypeShiki, {
			themes: { light: 'github-light', dark: 'github-dark' },
			defaultColor: false,
			langs: ['sh', 'bash', 'toml', 'html', 'json', 'rust', 'typescript', 'javascript', 'yaml'],
			fallbackLanguage: 'text',
			defaultLanguage: 'text'
		})
		.use(rehypeStringify);
	const hast = (await processor.run(tree as never)) as HRoot;
	const html = processor.stringify(hast as never);
	return { title, description, html: String(html), headings: out.headings, sections: out.sections };
}
