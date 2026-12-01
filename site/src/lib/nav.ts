// サイトの並び。タブ・グループ・ページの順は、ここだけで決める。
// 文書のページの slug は docs/ のファイル名（拡張子なし）と同じにする。
// docs/ に文書を足して、ここに書き忘れるとビルドが止まる（src/lib/server/site.ts）。

export const REPO = 'ema0315/malakt-mahoz';
export const REPO_URL = `https://github.com/${REPO}`;
export const APP_NAME = 'Malakt Mahoz';

/** doc: docs/<slug>.md、install: README の「起動とビルド」と GitHub Releases、tools: api/generated/tools.json */
export type Kind = 'doc' | 'install' | 'tools';

export interface Entry {
	slug: string;
	/** サイドバーに出す名前。省くと文書の H1 */
	label?: string;
	kind?: Kind;
}

export interface Group {
	title: string;
	pages: Entry[];
}

export type TabId = 'docs' | 'dev';

export interface Tab {
	id: TabId;
	label: string;
	base: string;
	/** タブの最初のページ（base そのもの）の題 */
	title: string;
	groups: Group[];
}

export const TABS: Tab[] = [
	{
		id: 'docs',
		label: 'ドキュメント',
		base: '/docs',
		title: 'ドキュメント',
		groups: [
			{
				title: 'はじめに',
				pages: [
					{ slug: 'install', label: 'インストール', kind: 'install' },
					{ slug: 'update' },
					{ slug: 'startup', label: 'スタートアップ' },
					{ slug: 'profiles' },
					{ slug: 'lock' }
				]
			},
			{
				title: 'タスク管理',
				pages: [
					{ slug: 'timing' },
					{ slug: 'repeat' },
					{ slug: 'schedule' },
					{ slug: 'notices' },
					{ slug: 'tickets' },
					{ slug: 'pomodoro' },
					{ slug: 'timer' }
				]
			},
			{
				title: 'AI',
				pages: [
					{ slug: 'ai' },
					{ slug: 'routine' },
					{ slug: 'artifacts' },
					{ slug: 'terminal' },
					{ slug: 'mcp', label: 'MCP' }
				]
			},
			{
				title: '同期と取り込み',
				pages: [
					{ slug: 'caldav' },
					{ slug: 'notion' },
					{ slug: 'redmine' },
					{ slug: 'backlog' },
					{ slug: 'clickup' },
					{ slug: 'slack' },
					{ slug: 'reminders' },
					{ slug: 'import' },
					{ slug: 'export' }
				]
			}
		]
	},
	{
		id: 'dev',
		label: '開発者',
		base: '/dev',
		title: '開発者向け',
		groups: [
			{
				title: '拡張',
				pages: [{ slug: 'plugins' }, { slug: 'api' }, { slug: 'tools', label: 'ツールの一覧', kind: 'tools' }]
			},
			{
				title: '作り',
				pages: [{ slug: 'design' }, { slug: 'subjects' }, { slug: 'features' }, { slug: 'testing' }]
			}
		]
	}
];

/** サイドバーと前後のリンクに渡す形 */
export interface NavPage {
	tab: TabId;
	group: string;
	slug: string;
	url: string;
	label: string;
	title: string;
}

export interface NavTab {
	id: TabId;
	label: string;
	base: string;
	title: string;
	groups: { title: string; pages: NavPage[] }[];
}
