import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { load } from './vite.mjs';

const repo = fs.mkdtempSync(path.join(os.tmpdir(), 'q7xk2mvp-'));
fs.mkdirSync(path.join(repo, 'site'));
fs.mkdirSync(path.join(repo, 'api/generated'), { recursive: true });
const raw = {
	tools: [
		{
			name: 'k3vb8wza',
			group: 'data',
			description: '日本国民は',
			writes: true,
			confirm: true,
			input_schema: {
				type: 'object',
				properties: {
					text: { type: 'string', description: 'r9tn4hce' },
					kind: { type: 'string', enum: ['q7xk', 'r9tn'] },
					step: { type: 'integer', minimum: 1, maximum: 9 },
					low: { type: 'integer', minimum: 0 },
					high: { type: 'number', maximum: 5 },
					list: { type: 'array', items: { type: 'string' } },
					maybe: { type: ['string', 'null'], description: 'm2pd|t4wz' },
					free: {}
				},
				required: ['text', 'step'],
				additionalProperties: false
			}
		},
		{
			name: 'x8hc5ljn',
			group: 'app',
			description: '正当に選挙された',
			in_app_only: true,
			view: true,
			session: true,
			local_files: true,
			input_schema: { type: 'object', properties: {}, required: [], additionalProperties: false }
		},
		{
			name: 'v6qr3mxe',
			group: 'mcp',
			description: '国会における',
			input_schema: { type: 'object', properties: {}, required: [], additionalProperties: false }
		},
		{
			name: 'b5nj7gls',
			group: 'data',
			description: '代表者を通じて',
			input_schema: { type: 'object', properties: {}, required: [], additionalProperties: false }
		}
	]
};
fs.writeFileSync(path.join(repo, 'api/generated/tools.json'), JSON.stringify(raw));
const cwd = process.cwd();
process.chdir(path.join(repo, 'site'));
const { loadTools, toolSections } = await load('/src/lib/server/tools.ts');
const problems = [];
const { groups, markdown } = loadTools(problems);

after(() => {
	process.chdir(cwd);
	fs.rmSync(repo, { recursive: true, force: true });
});

test('loadTools groups the tools by data, app and mcp in the order they first appear', () => {
	assert.deepEqual(problems, []);
	assert.deepEqual(
		groups.map((g) => [g.id, g.title, g.tools.map((t) => t.name)]),
		[
			['data', 'Malakt.Data', ['k3vb8wza', 'b5nj7gls']],
			['app', 'Malakt.App', ['x8hc5ljn']],
			['mcp', 'Malakt.Mcp', ['v6qr3mxe']]
		]
	);
	assert.deepEqual(
		groups.map((g) => g.description),
		[
			'データベースの操作。アプリの中の AI、MCP、コマンドのすべてに出す',
			'画面と設定の操作。アプリの中の AI にだけ出す',
			'MCP のサーバーだけが持つ操作（スタートアップ、undo / redo）'
		]
	);
});

test('loadTools turns the flags into decorator names', () => {
	const [data, app, mcp] = groups;
	assert.deepEqual(data.tools[0].marks, ['@writes', '@confirm']);
	assert.deepEqual(app.tools[0].marks, ['@inAppOnly', '@view', '@session', '@localFiles']);
	assert.deepEqual(mcp.tools[0].marks, []);
});

test('loadTools describes each parameter with its type, whether it is required and its range', () => {
	assert.deepEqual(groups[0].tools[0].params, [
		{ name: 'text', type: 'string', required: true, description: 'r9tn4hce' },
		{ name: 'kind', type: '"q7xk" | "r9tn"', required: false, description: '' },
		{ name: 'step', type: 'integer', required: true, description: '（1〜9）' },
		{ name: 'low', type: 'integer', required: false, description: '（0 以上）' },
		{ name: 'high', type: 'number', required: false, description: '（5 以下）' },
		{ name: 'list', type: 'string[]', required: false, description: '' },
		{ name: 'maybe', type: 'string | null', required: false, description: 'm2pd|t4wz' },
		{ name: 'free', type: 'any', required: false, description: '' }
	]);
});

test('loadTools writes the tools as markdown with a table of parameters', () => {
	const lines = markdown.split('\n');
	assert.deepEqual(lines.slice(0, 7), [
		'# MCP とアプリの中の AI のツール',
		'',
		'アプリの中の AI、MCP のサーバー、コマンド（`malakt-mahoz call`）が使うツールの一覧です。`api/generated/tools.json` から作っています。',
		'',
		'## Malakt.Data',
		'',
		'データベースの操作。アプリの中の AI、MCP、コマンドのすべてに出す'
	]);
	assert.ok(markdown.includes('### k3vb8wza\n\n日本国民は `@writes` `@confirm`\n\n| 引数 | 型 | 必須 | 説明 |\n| --- | --- | --- | --- |\n'));
	assert.ok(markdown.includes('| `text` | `string` | 必須 | r9tn4hce |'));
	assert.ok(markdown.includes('| `kind` | `"q7xk" \\| "r9tn"` |  |  |'));
	assert.ok(markdown.includes('| `maybe` | `string \\| null` |  | m2pd\\|t4wz |'));
	assert.ok(markdown.includes('### b5nj7gls\n\n代表者を通じて\n\n## Malakt.App'));
	assert.ok(markdown.endsWith('### v6qr3mxe\n\n国会における\n'));
});

test('toolSections makes one search section per tool with its description and parameters', () => {
	assert.deepEqual(toolSections(groups.slice(1)), [
		{ id: 'x8hc5ljn', heading: 'x8hc5ljn', text: '正当に選挙された' },
		{ id: 'v6qr3mxe', heading: 'v6qr3mxe', text: '国会における' }
	]);
	assert.equal(toolSections(groups)[0].text, '日本国民は text r9tn4hce kind  step （1〜9） low （0 以上） high （5 以下） list  maybe m2pd|t4wz free ');
});
