import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { imageSize } from 'image-size';
import { load, site } from './vite.mjs';

const md = await load('/src/lib/server/markdown.ts');
const { REPO_URL } = await load('/src/lib/nav.ts');

const root = path.resolve(site, '..');
const images = fs.readdirSync(path.join(root, 'docs/images'));
const pair = images.find((f) => /-light\.\w+$/.test(f) && images.includes(f.replace('-light', '-dark')));
const single = images.find((f) => !/-(light|dark)\.\w+$/.test(f));
const sizeOf = (f) => imageSize(fs.readFileSync(path.join(root, 'docs/images', f)));

const table = () => ({
	pages: new Map([
		['README.md', '/'],
		['docs/q7xk2mvp.md', '/docs/q7xk2mvp'],
		['docs/r9tn4hce.md', '/dev/r9tn4hce']
	]),
	anchors: new Map([
		['docs/q7xk2mvp.md', new Set(['k3vb8wza', '日本国民は'])],
		['docs/r9tn4hce.md', new Set()]
	])
});

test('ROOT is the repository above site', () => {
	assert.equal(md.ROOT, root);
});

test('parse reads github flavored markdown', () => {
	const tree = md.parse('# q7xk\n\n| a | b |\n| - | - |\n| 1 | 2 |\n');
	assert.deepEqual(
		tree.children.map((n) => n.type),
		['heading', 'table']
	);
});

test('headingIds gives the github slugs of every heading', () => {
	assert.deepEqual(
		md.headingIds('# 日本国民は\n\n## Q7xk Mvp\n\n### Q7xk Mvp\n'),
		new Set(['日本国民は', 'q7xk-mvp', 'q7xk-mvp-1'])
	);
});

test('a url with a scheme is external and kept as it is', () => {
	assert.deepEqual(md.resolveHref('https://q7xk2mvp.example/r9tn', 'README.md', table()), {
		url: 'https://q7xk2mvp.example/r9tn',
		external: true
	});
});

test('a link to a document on the site becomes its page url', () => {
	assert.deepEqual(md.resolveHref('docs/q7xk2mvp.md', 'README.md', table()), { url: '/docs/q7xk2mvp', external: false });
	assert.deepEqual(md.resolveHref('r9tn4hce.md', 'docs/q7xk2mvp.md', table()), { url: '/dev/r9tn4hce', external: false });
	assert.deepEqual(md.resolveHref('../README.md', 'docs/q7xk2mvp.md', table()), { url: '/', external: false });
});

test('a heading in the link is kept and percent encoding is decoded', () => {
	assert.deepEqual(md.resolveHref('docs/q7xk2mvp.md#k3vb8wza', 'README.md', table()), {
		url: '/docs/q7xk2mvp#k3vb8wza',
		external: false
	});
	assert.deepEqual(md.resolveHref(`docs/q7xk2mvp.md#${encodeURIComponent('日本国民は')}`, 'README.md', table()), {
		url: '/docs/q7xk2mvp#日本国民は',
		external: false
	});
	assert.deepEqual(md.resolveHref('#k3vb8wza', 'docs/q7xk2mvp.md', table()), { url: '#k3vb8wza', external: false });
});

test('for markdown the page url gets .md except the top page', () => {
	assert.deepEqual(md.resolveHref('q7xk2mvp.md#k3vb8wza', 'docs/r9tn4hce.md', table(), 'markdown'), {
		url: '/docs/q7xk2mvp.md#k3vb8wza',
		external: false
	});
	assert.deepEqual(md.resolveHref('../README.md', 'docs/q7xk2mvp.md', table(), 'markdown'), { url: '/', external: false });
});

test('an image under docs/images is served from /images', () => {
	assert.deepEqual(md.resolveHref(`images/${single}`, 'docs/q7xk2mvp.md', table()), { url: `/images/${single}`, external: false });
});

test('another file of the repository links to github', () => {
	assert.deepEqual(md.resolveHref('Cargo.toml', 'README.md', table()), {
		url: `${REPO_URL}/blob/main/Cargo.toml`,
		external: true
	});
	assert.deepEqual(md.resolveHref('../crates#k3vb', 'docs/q7xk2mvp.md', table()), {
		url: `${REPO_URL}/tree/main/crates#k3vb`,
		external: true
	});
});

test('imageInfo gives the url and size of an image under docs/images', () => {
	const { width, height } = sizeOf(single);
	assert.deepEqual(md.imageInfo(`docs/images/${single}`), { url: `/images/${single}`, width, height });
	assert.equal(md.imageInfo('Cargo.toml'), null);
});

test('clip cuts by characters and appends an ellipsis', () => {
	assert.equal(md.clip('日本国民は、正当に', 4), '日本国民…');
	assert.equal(md.clip('日本国民', 4), '日本国民');
});

test('render takes the title from the first heading and the description from the first paragraph', async () => {
	const long = '日本国民は、正当に選挙された国会における代表者を通じて行動し、'.repeat(5);
	const errors = [];
	const r = await md.render(`# q7xk2mvp\n\n${long}\nr9tn\n\n## k3vb\n\nx8hc\n`, 'docs/q7xk2mvp.md', table(), errors);
	assert.deepEqual(errors, []);
	assert.equal(r.title, 'q7xk2mvp');
	assert.equal(r.description, md.clip(`${long} r9tn`, 120));
	assert.equal(r.html.includes('<h1'), false);
});

test('render lists the h2 and h3 headings and the text under each as sections', async () => {
	const r = await md.render('# q7xk\n\nr9tn\n\n## k3vb\n\nx8hc\n\nm2pd\n\n### t4wz\n\nv6qr\n\n#### b5nj\n\ng7ls\n', 'docs/q7xk2mvp.md', table(), []);
	assert.deepEqual(r.headings, [
		{ depth: 2, id: 'k3vb', text: 'k3vb' },
		{ depth: 3, id: 't4wz', text: 't4wz' }
	]);
	assert.deepEqual(r.sections, [
		{ id: '', heading: 'q7xk', text: 'r9tn' },
		{ id: 'k3vb', heading: 'k3vb', text: 'x8hc m2pd' },
		{ id: 't4wz', heading: 't4wz', text: 'v6qr b5nj g7ls' }
	]);
	assert.match(r.html, /<h2 id="k3vb">k3vb<a class="heading-anchor" aria-label="この見出しへのリンク" href="#k3vb">#<\/a><\/h2>/);
	assert.match(r.html, /<h4 id="b5nj">b5nj<a class="heading-anchor"/);
});

test('render rewrites links and opens external ones in a new tab', async () => {
	const r = await md.render(
		'# q7xk\n\n[a](q7xk2mvp.md#k3vb8wza) [b](https://q7xk2mvp.example/)\n',
		'docs/r9tn4hce.md',
		table(),
		[]
	);
	assert.match(r.html, /<a href="\/docs\/q7xk2mvp#k3vb8wza">a<\/a>/);
	assert.match(r.html, /<a href="https:\/\/q7xk2mvp.example\/" target="_blank" rel="noopener noreferrer">b<\/a>/);
});

test('render gives images their size and pairs a light image with its dark one', async () => {
	const dark = pair.replace('-light', '-dark');
	const r = await md.render(`# q7xk\n\n![r9tn](images/${single})\n\n![k3vb](images/${pair})\n`, 'docs/q7xk2mvp.md', table(), []);
	const s = sizeOf(single);
	const l = sizeOf(pair);
	const d = sizeOf(dark);
	assert.match(r.html, new RegExp(`<img src="/images/${single}" alt="r9tn" width="${s.width}" height="${s.height}" loading="lazy" decoding="async">`));
	assert.match(
		r.html,
		new RegExp(
			`<span class="img-pair"><img src="/images/${pair}" alt="k3vb" width="${l.width}" height="${l.height}" loading="lazy" decoding="async" class="only-light"><img src="/images/${dark}" alt="k3vb" width="${d.width}" height="${d.height}" loading="lazy" decoding="async" class="only-dark"></span>`
		)
	);
});

test('render keeps images on the web as they are', async () => {
	const r = await md.render('# q7xk\n\n![r9tn](https://q7xk2mvp.example/k3vb.png)\n', 'docs/q7xk2mvp.md', table(), []);
	assert.match(r.html, /<img src="https:\/\/q7xk2mvp.example\/k3vb.png" alt="r9tn">/);
});

test('render wraps tables so that they scroll', async () => {
	const r = await md.render('# q7xk\n\n| a | b |\n| - | - |\n| 1 | 2 |\n', 'docs/q7xk2mvp.md', table(), []);
	assert.match(r.html, /<div class="table-wrap"><table>/);
});

test('render highlights code in both themes', async () => {
	const r = await md.render('# q7xk\n\n```rust\nfn r9tn() {}\n```\n\n```\nk3vb\n```\n', 'docs/q7xk2mvp.md', table(), []);
	assert.match(r.html, /<pre class="shiki shiki-themes github-light github-dark"/);
	assert.match(r.html, /--shiki-light:/);
	assert.match(r.html, /k3vb/);
});
