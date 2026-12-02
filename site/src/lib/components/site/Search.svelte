<script lang="ts">
	import { goto } from '$app/navigation';
	import * as Command from '#lib/components/ui/command/index.js';
	import { search } from '#lib/search.svelte.js';
	import { clip, find, type Entry } from '#lib/search.js';

	let query = $state('');
	let index = $state<Entry[] | null>(null);
	let failed = $state<string | null>(null);

	async function load() {
		if (index || failed) return;
		try {
			const res = await fetch('/search.json');
			if (!res.ok) throw new Error(`HTTP ${res.status}`);
			index = await res.json();
		} catch (e) {
			failed = `検索の索引を読めませんでした（${(e as Error).message}）`;
		}
	}

	$effect(() => {
		if (search.open) load();
	});

	const results = $derived(index ? find(index, query) : []);

	function onkeydown(e: KeyboardEvent) {
		if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
			e.preventDefault();
			search.open = !search.open;
		}
	}

	function open(url: string) {
		search.open = false;
		query = '';
		goto(url);
	}
</script>

<svelte:window {onkeydown} />

<Command.Dialog bind:open={search.open} shouldFilter={false} title="検索" description="ページと見出しを検索します" class="sm:max-w-xl">
	<Command.Input placeholder="ページと見出しを検索" bind:value={query} />
	<Command.List class="max-h-[60vh]">
		{#if failed}
			<div class="px-3 py-6 text-center text-sm text-destructive">{failed}</div>
		{:else if !index}
			<Command.Loading>読み込み中…</Command.Loading>
		{:else if query.trim() && results.length === 0}
			<div class="px-3 py-6 text-center text-sm text-muted-foreground">「{query}」に合うページはありません</div>
		{:else}
			{#each results as r (r.entry.url)}
				<Command.Item value={r.entry.url} onSelect={() => open(r.entry.url)} class="flex-col items-start gap-0.5 py-2">
					<span class="text-sm">
						{#if r.entry.heading}{r.entry.page} <span class="text-muted-foreground">›</span> {r.entry.heading}{:else}{r.entry.page}{/if}
					</span>
					<span class="text-xs text-muted-foreground">{r.entry.where}</span>
					{#if r.snippet}
						<span class="line-clamp-2 text-xs text-muted-foreground">{clip(r.snippet, 120)}</span>
					{/if}
				</Command.Item>
			{/each}
		{/if}
	</Command.List>
</Command.Dialog>
