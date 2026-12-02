import { test } from 'node:test';
import assert from 'node:assert/strict';
import { load } from './vite.mjs';

const md = await load('/src/lib/server/markdown.ts');
const NADO = 'など';
const A = '日本国民は、正当に選挙された国会における代表者を通じて行動し';
const B = 'われらとわれらの子孫のために';

test('proseProblems flags full width parentheses in prose with the file and line', () => {
	const problems = md.proseProblems(md.parse(`# q7xk2mvp\n\n${A}（${B}）\n`), 'docs/q7xk2mvp.md');
	assert.equal(problems.length, 1);
	assert.match(problems[0], /^docs\/q7xk2mvp\.md:3: 括弧があります/);
});

test('proseProblems flags half width parentheses in prose', () => {
	assert.equal(md.proseProblems(md.parse(`${A} (${B})\n`), 'README.md').length, 1);
});

test('proseProblems flags the word that stands for an open list', () => {
	const problems = md.proseProblems(md.parse(`${A}${NADO}\n`), 'README.md');
	assert.equal(problems.length, 1);
	assert.ok(problems[0].includes(`「${NADO}」があります`));
});

test('proseProblems leaves inline code, code blocks and link urls alone', () => {
	const text = `${A} \`f(q7xk2mvp)\`\n\n[${B}](https://q7xk2mvp.example/a_(b))\n\n\`\`\`sh\nq7xk2mvp (${NADO})\n\`\`\`\n`;
	assert.deepEqual(md.proseProblems(md.parse(text), 'README.md'), []);
});

test('proseProblems reads image alt text and html', () => {
	const text = `![${A}（${B}）](images/q7xk2mvp.webp)\n\n<sub>${B}${NADO}</sub>\n`;
	assert.equal(md.proseProblems(md.parse(text), 'README.md').length, 2);
});
