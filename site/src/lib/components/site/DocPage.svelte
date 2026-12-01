<script lang="ts">
	import { APP_NAME, REPO_URL } from '#lib/nav.js';
	import ChevronLeftIcon from '@lucide/svelte/icons/chevron-left';
	import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
	import CopyMarkdown from './CopyMarkdown.svelte';
	import Toc from './Toc.svelte';
	import Downloads from './Downloads.svelte';
	import Tools from './Tools.svelte';

	// docs/[slug] と dev/[slug] の load（src/lib/server/routes.ts の docPage）が返す形
	let { data }: { data: any } = $props();
	const page = $derived(data.page);
	const generated = $derived(page.source.startsWith('api/generated/'));
	const sourceUrl = $derived(`${REPO_URL}/${generated ? 'blob' : 'edit'}/main/${page.source}`);
</script>

<svelte:head>
	<title>{page.title} | {APP_NAME}</title>
	{#if page.description}<meta name="description" content={page.description} />{/if}
	<link rel="alternate" type="text/markdown" href={`${page.url}.md`} />
</svelte:head>

<div class="grid gap-10 xl:grid-cols-[minmax(0,1fr)_14rem]">
	<article class="min-w-0 max-w-3xl">
		<div class="text-sm text-brand-ink">{page.group}</div>
		<h1 class="mt-1 text-3xl leading-tight font-bold text-balance sm:text-[2.1rem]">{page.title}</h1>
		<div class="mt-4">
			<CopyMarkdown url={page.url} />
		</div>

		<div class="doc mt-8">
			{#if page.kind === 'install'}
				<Downloads latest={data.latest} />
			{/if}
			{#if page.kind === 'tools'}
				<Tools groups={page.tools} />
			{:else}
				{@html page.html}
			{/if}
		</div>

		<footer class="mt-14 flex flex-col gap-6 border-t pt-6">
			<div class="grid gap-3 sm:grid-cols-2">
				{#if data.prev}
					<a href={data.prev.url} class="group flex flex-col gap-0.5 rounded-lg border p-3 transition-colors hover:bg-accent">
						<span class="flex items-center gap-1 text-xs text-muted-foreground"><ChevronLeftIcon class="size-3.5" />前</span>
						<span class="font-bold">{data.prev.label}</span>
					</a>
				{:else}<span></span>{/if}
				{#if data.next}
					<a href={data.next.url} class="group flex flex-col items-end gap-0.5 rounded-lg border p-3 text-right transition-colors hover:bg-accent">
						<span class="flex items-center gap-1 text-xs text-muted-foreground">次<ChevronRightIcon class="size-3.5" /></span>
						<span class="font-bold">{data.next.label}</span>
					</a>
				{/if}
			</div>
			<div class="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
				<span>最終更新: {page.updated ?? 'まだコミットしていません'}</span>
				<a class="underline underline-offset-2 hover:text-foreground" href={sourceUrl} target="_blank" rel="noopener">
					{generated ? 'GitHub で見る' : 'GitHub で編集'}（{page.source}）
				</a>
			</div>
		</footer>
	</article>

	<aside class="hidden xl:block">
		<div class="sticky top-24 max-h-[calc(100dvh-7rem)] overflow-y-auto">
			<Toc headings={page.headings} />
		</div>
	</aside>
</div>
