import { test } from 'node:test';
import assert from 'node:assert/strict';
import { load } from './vite.mjs';

const { norm, clip, find } = await load('/src/lib/search.ts');
const { search } = await load('/src/lib/search.svelte.ts');
const { cn } = await load('/src/lib/utils.ts');

const entry = (page, heading, text) => ({ url: `/docs/${page}`, page, where: 'q7xk2mvp', heading, text });

test('norm folds full width letters and upper case', () => {
	assert.equal(norm('Ｑ７ＸＫ２mvp'), 'q7xk2mvp');
	assert.equal(norm('日本国民は'), '日本国民は');
});

test('clip cuts by characters and appends an ellipsis', () => {
	assert.equal(clip('日本国民は、正当に選挙された', 5), '日本国民は…');
	assert.equal(clip('日本国民は', 5), '日本国民は');
});

test('an empty query lists the pages themselves without sections', () => {
	const index = [
		entry('q7xk2mvp', '', 'r9tn4hce'),
		entry('q7xk2mvp', 'k3vb8wza', 'x8hc5ljn'),
		...Array.from({ length: 15 }, (_, i) => entry(`m2pd${i}`, '', 't4wz'))
	];
	const hits = find(index, '  ');
	assert.equal(hits.length, 12);
	assert.deepEqual(hits[0], { entry: index[0], snippet: '' });
	assert.ok(hits.every((h) => h.entry.heading === ''));
});

test('a hit in the heading ranks above the page name and the page name above the text', () => {
	const inText = entry('k3vb', 'x8hc', 'q7xk2mvp');
	const inPage = entry('q7xk2mvp', 'm2pd', 't4wz');
	const inHeading = entry('r9tn', 'q7xk2mvp', 'v6qr');
	const hits = find([inText, inPage, inHeading], 'Q7XK2MVP');
	assert.deepEqual(
		hits.map((h) => h.entry),
		[inHeading, inPage, inText]
	);
});

test('a page entry ranks above a section with the same hits', () => {
	const section = entry('q7xk', 'r9tn', 'k3vb');
	const page = entry('q7xk', '', 'k3vb');
	assert.deepEqual(
		find([section, page], 'q7xk').map((h) => h.entry),
		[page, section]
	);
});

test('every term of the query has to match', () => {
	const both = entry('q7xk', 'r9tn', 'k3vb');
	const one = entry('q7xk', 'x8hc', 'm2pd');
	assert.deepEqual(
		find([both, one], 'q7xk k3vb').map((h) => h.entry),
		[both]
	);
});

test('the snippet starts thirty characters before the first term', () => {
	const text = '日本国民は、正当に選挙された国会における代表者を通じて行動し、われらとわれらの子孫のために、諸国民との協和による成果と';
	const [hit] = find([entry('q7xk', '', text)], '子孫');
	const at = Array.from(text).indexOf('子');
	assert.equal(hit.snippet, '…' + Array.from(text).slice(at - 30, at - 30 + 140).join(''));
	const [head] = find([entry('q7xk', '', text)], '日本国民');
	assert.equal(head.snippet, text);
});

test('the snippet is empty when only the page name or heading matches', () => {
	const [hit] = find([entry('q7xk', 'r9tn', 'k3vb')], 'r9tn');
	assert.equal(hit.snippet, '');
});

test('find returns at most the limit', () => {
	const index = Array.from({ length: 40 }, (_, i) => entry(`q7xk${i}`, '', 'r9tn'));
	assert.equal(find(index, 'r9tn').length, 30);
	assert.equal(find(index, 'r9tn', 5).length, 5);
});

test('the search dialog starts closed', () => {
	assert.deepEqual({ ...search }, { open: false });
});

test('cn joins class names', () => {
	assert.equal(cn('q7xk', 'r9tn'), 'q7xk r9tn');
});
