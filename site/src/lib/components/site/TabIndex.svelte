<script lang="ts">
	import { APP_NAME } from '#lib/nav.js';
	import ArrowRightIcon from '@lucide/svelte/icons/arrow-right';

	let { data }: { data: any } = $props();
	const INTRO: Record<string, string> = {
		docs: `${APP_NAME} の使い方です。インストールから、タスクの管理、AI、ほかのツールとの同期までを並べています。`,
		dev: 'プラグインと API の定義、アプリの作りとテストについてです。'
	};
</script>

<svelte:head>
	<title>{data.tab.title} | {APP_NAME}</title>
</svelte:head>

<div class="max-w-5xl">
	<div class="text-sm text-brand-ink">{data.tab.label}</div>
	<h1 class="mt-1 text-3xl font-bold sm:text-[2.1rem]">{data.tab.title}</h1>
	<p class="mt-3 max-w-2xl leading-relaxed text-muted-foreground">{INTRO[data.tab.id]}</p>

	{#each data.groups as g (g.title)}
		<section class="mt-10">
			<h2 class="text-lg font-bold">{g.title}</h2>
			<div class="mt-3 grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
				{#each g.pages as p (p.url)}
					<a href={p.url} class="group flex flex-col gap-1.5 rounded-lg border p-4 transition-colors hover:bg-accent">
						<span class="flex items-center justify-between gap-2 font-bold">
							{p.label}
							<ArrowRightIcon class="size-4 shrink-0 text-muted-foreground transition-transform group-hover:translate-x-0.5" />
						</span>
						{#if p.description}<span class="line-clamp-3 text-sm leading-relaxed text-muted-foreground">{p.description}</span>{/if}
					</a>
				{/each}
			</div>
		</section>
	{/each}
</div>
