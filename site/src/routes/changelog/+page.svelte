<script lang="ts">
	import { APP_NAME, REPO_URL } from '#lib/nav.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import type { PageProps } from './$types';

	let { data }: PageProps = $props();
</script>

<svelte:head>
	<title>更新履歴 | {APP_NAME}</title>
</svelte:head>

<div class="mx-auto max-w-3xl px-4 py-10 sm:px-6">
	<div class="text-sm text-brand-ink">更新履歴</div>
	<h1 class="mt-1 text-3xl font-bold sm:text-[2.1rem]">更新履歴</h1>
	<p class="mt-3 leading-relaxed text-muted-foreground">
		<a class="underline underline-offset-2" href={`${REPO_URL}/releases`} target="_blank" rel="noopener">GitHub Releases</a> の版を、新しい順に並べています。
	</p>

	{#if data.releases.length === 0}
		<p class="mt-10 rounded-lg border p-6 text-muted-foreground">まだ公開した版はありません。</p>
	{:else}
		<div class="mt-10 flex flex-col gap-12">
			{#each data.releases as r (r.tag)}
				<section class="flex flex-col gap-3">
					<div class="flex flex-wrap items-baseline gap-3 border-b pb-2">
						<h2 id={r.tag} class="text-2xl font-bold"><a href={r.url} target="_blank" rel="noopener">{r.name}</a></h2>
						<span class="text-sm text-muted-foreground tabular-nums">{r.date}</span>
						{#if r.prerelease}<Badge variant="secondary">プレリリース</Badge>{/if}
					</div>
					<div class="doc">{@html r.html}</div>
				</section>
			{/each}
		</div>
	{/if}
</div>
