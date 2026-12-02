import fs from 'node:fs';
import path from 'node:path';
import { ROOT, type Section } from './markdown';

export interface Param {
	name: string;
	type: string;
	required: boolean;
	description: string;
}

export interface Tool {
	name: string;
	description: string;
	marks: string[];
	params: Param[];
}

export interface ToolGroup {
	id: string;
	title: string;
	description: string;
	tools: Tool[];
}

const GROUPS: Record<string, { title: string; description: string }> = {
	data: { title: 'Malakt.Data', description: 'データベースの操作。アプリの中の AI、MCP、コマンドのすべてに出す' },
	app: { title: 'Malakt.App', description: '画面と設定の操作。アプリの中の AI にだけ出す' },
	mcp: { title: 'Malakt.Mcp', description: 'MCP のサーバーだけが持つ、スタートアップと undo / redo の操作' }
};

const MARKS: [key: string, label: string][] = [
	['writes', '@writes'],
	['confirm', '@confirm'],
	['in_app_only', '@inAppOnly'],
	['view', '@view'],
	['session', '@session'],
	['local_files', '@localFiles']
];

interface Schema {
	type?: string | string[];
	description?: string;
	enum?: unknown[];
	items?: Schema;
	properties?: Record<string, Schema>;
	required?: string[];
	minimum?: number;
	maximum?: number;
}

function typeName(s: Schema): string {
	if (s.enum) return s.enum.map((v) => JSON.stringify(v)).join(' | ');
	const t = Array.isArray(s.type) ? s.type.join(' | ') : (s.type ?? 'any');
	if (t === 'array' && s.items) return `${typeName(s.items)}[]`;
	return t;
}

function range(s: Schema): string {
	if (s.minimum !== undefined && s.maximum !== undefined) return `${s.minimum}〜${s.maximum}`;
	if (s.minimum !== undefined) return `${s.minimum} 以上`;
	if (s.maximum !== undefined) return `${s.maximum} 以下`;
	return '';
}

function withRange(description: string, r: string): string {
	if (!r) return description;
	if (!description) return r;
	return `${description.replace(/。$/, '')}。${r}`;
}

export function loadTools(problems: string[]): { groups: ToolGroup[]; markdown: string } {
	const rel = 'api/generated/tools.json';
	let raw: { tools: { name: string; group: string; description: string; input_schema: Schema; [k: string]: unknown }[] };
	try {
		raw = JSON.parse(fs.readFileSync(path.join(ROOT, rel), 'utf8'));
	} catch (e) {
		problems.push(`${rel} を読めませんでした: ${(e as Error).message}`);
		return { groups: [], markdown: '' };
	}
	const groups: ToolGroup[] = [];
	for (const t of raw.tools) {
		const meta = GROUPS[t.group];
		if (!meta) {
			problems.push(`${rel}: ${t.name} のグループ「${t.group}」の名前が site/src/lib/server/tools.ts にありません`);
			continue;
		}
		let g = groups.find((x) => x.id === t.group);
		if (!g) {
			g = { id: t.group, ...meta, tools: [] };
			groups.push(g);
		}
		const req = new Set(t.input_schema.required ?? []);
		g.tools.push({
			name: t.name,
			description: t.description,
			marks: MARKS.filter(([k]) => t[k] === true).map(([, label]) => label),
			params: Object.entries(t.input_schema.properties ?? {}).map(([name, s]) => ({
				name,
				type: typeName(s),
				required: req.has(name),
				description: withRange(s.description ?? '', range(s))
			}))
		});
	}

	const md = [
		'# MCP とアプリの中の AI のツール',
		'',
		'アプリの中の AI、MCP のサーバー、`malakt-mahoz call` のコマンドが使うツールの一覧です。`api/generated/tools.json` から作っています。',
		''
	];
	for (const g of groups) {
		md.push(`## ${g.title}`, '', g.description, '');
		for (const t of g.tools) {
			md.push(`### ${t.name}`, '', t.description + (t.marks.length ? ` ${t.marks.map((m) => `\`${m}\``).join(' ')}` : ''), '');
			if (t.params.length) {
				md.push('| 引数 | 型 | 必須 | 説明 |', '| --- | --- | --- | --- |');
				for (const p of t.params) {
					md.push(`| \`${p.name}\` | \`${p.type.replace(/\|/g, '\\|')}\` | ${p.required ? '必須' : ''} | ${p.description.replace(/\|/g, '\\|')} |`);
				}
				md.push('');
			}
		}
	}
	return { groups, markdown: md.join('\n') };
}

export function toolSections(groups: ToolGroup[]): Section[] {
	return groups.flatMap((g) =>
		g.tools.map((t) => ({
			id: t.name,
			heading: t.name,
			text: [t.description, ...t.params.map((p) => `${p.name} ${p.description}`)].join(' ')
		}))
	);
}
