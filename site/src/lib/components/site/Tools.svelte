<script lang="ts">
	interface Param { name: string; type: string; required: boolean; description: string }
	interface Tool { name: string; description: string; marks: string[]; params: Param[] }
	let { groups }: { groups: { id: string; title: string; description: string; tools: Tool[] }[] } = $props();
</script>

<p>
	アプリの中の AI、MCP のサーバー、<code>malakt-mahoz call</code> のコマンドが使うツールです。<code>api/generated/tools.json</code> から作っています。印の意味は <a href="/dev/api#印">API の定義</a> にあります。
</p>
{#each groups as g (g.id)}
	<h2 id={g.id}>{g.title}</h2>
	<p>{g.description}。{g.tools.length} 個あります。</p>
	{#each g.tools as t (t.name)}
		<h3 id={t.name}><code>{t.name}</code></h3>
		<p>
			{t.description}
			{#each t.marks as m (m)}<code class="ml-1.5">{m}</code>{/each}
		</p>
		{#if t.params.length}
			<div class="table-wrap">
				<table>
					<thead><tr><th>引数</th><th>型</th><th>必須</th><th>説明</th></tr></thead>
					<tbody>
						{#each t.params as p (p.name)}
							<tr>
								<td><code>{p.name}</code></td>
								<td><code>{p.type}</code></td>
								<td>{p.required ? '必須' : ''}</td>
								<td>{p.description}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		{/if}
	{/each}
{/each}
