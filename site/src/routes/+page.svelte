<script lang="ts">
	import { APP_NAME, REPO_URL } from '#lib/nav.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import Logo from '#lib/components/site/Logo.svelte';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import BookOpenIcon from '@lucide/svelte/icons/book-open';
	import ArrowRightIcon from '@lucide/svelte/icons/arrow-right';
	import type { PageProps } from './$types';

	let { data }: PageProps = $props();
	const [hero, ...gallery] = $derived(data.readme.shots);
</script>

<svelte:head>
	<title>{APP_NAME}</title>
	<meta name="description" content={`${data.readme.tagline}。macOS・Windows・Linux のデスクトップアプリ`} />
</svelte:head>

{#snippet shot(s: { alt: string; light: string; dark: string | null; width: number; height: number }, eager = false)}
	<img
		src={s.light}
		alt={s.alt}
		width={s.width}
		height={s.height}
		loading={eager ? 'eager' : 'lazy'}
		decoding="async"
		class={['h-auto w-full rounded-lg border', s.dark && 'only-light']}
	/>
	{#if s.dark}
		<img src={s.dark} alt={s.alt} width={s.width} height={s.height} loading={eager ? 'eager' : 'lazy'} decoding="async" class="only-dark h-auto w-full rounded-lg border" />
	{/if}
{/snippet}

<section class="border-b">
	<div class="mx-auto grid max-w-6xl gap-10 px-4 pt-14 pb-12 sm:px-6 lg:px-8 lg:pt-20">
		<div class="flex flex-col items-start gap-5">
			<Logo class="size-14" />
			<h1 class="text-4xl font-bold sm:text-5xl">{APP_NAME}</h1>
			<p class="flex max-w-xl flex-col gap-1 text-lg leading-relaxed text-muted-foreground sm:text-xl">
				<span>{data.readme.tagline}</span>
				<span>macOS・Windows・Linux のデスクトップアプリ</span>
			</p>
			<div class="flex flex-wrap gap-2">
				<Button href="/docs/install" size="lg" class="px-4">
					<DownloadIcon />ダウンロード{#if data.latest}<span class="opacity-70">{data.latest.tag}</span>{/if}
				</Button>
				<Button href="/docs" size="lg" variant="outline" class="px-4"><BookOpenIcon />ドキュメント</Button>
				<Button href={REPO_URL} size="lg" variant="ghost" class="px-4" target="_blank" rel="noopener">GitHub</Button>
			</div>
		</div>
		{#if hero}
			<figure class="flex flex-col gap-2">
				{@render shot(hero, true)}
				<figcaption class="text-sm text-muted-foreground">{hero.alt}</figcaption>
			</figure>
		{/if}
	</div>
</section>

{#if gallery.length}
	<section class="border-b">
		<div class="mx-auto max-w-6xl px-4 py-14 sm:px-6 lg:px-8">
			<h2 class="text-2xl font-bold">画面</h2>
			<div class="mt-6 grid gap-6 sm:grid-cols-2">
				{#each gallery as s (s.light)}
					<figure class="flex flex-col gap-2">
						{@render shot(s)}
						<figcaption class="text-sm text-muted-foreground">{s.alt}</figcaption>
					</figure>
				{/each}
			</div>
		</div>
	</section>
{/if}

<section>
	<div class="mx-auto max-w-6xl px-4 py-14 sm:px-6 lg:px-8">
		<h2 class="text-2xl font-bold">機能</h2>
		<div class="mt-6 grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
			{#each data.readme.features as f (f.name)}
				{#if f.url}
					<a href={f.url} class="group flex flex-col gap-1.5 rounded-lg border p-4 transition-colors hover:bg-accent">
						<span class="flex items-center justify-between gap-2 font-bold">
							{f.name}<ArrowRightIcon class="size-4 shrink-0 text-muted-foreground transition-transform group-hover:translate-x-0.5" />
						</span>
						<span class="line-clamp-4 text-sm leading-relaxed text-muted-foreground">{f.text}</span>
					</a>
				{:else}
					<div class="flex flex-col gap-1.5 rounded-lg border p-4">
						<span class="font-bold">{f.name}</span>
						<span class="line-clamp-4 text-sm leading-relaxed text-muted-foreground">{f.text}</span>
					</div>
				{/if}
			{/each}
		</div>
	</div>
</section>

<footer class="border-t">
	<div class="mx-auto flex max-w-6xl flex-wrap gap-x-6 gap-y-2 px-4 py-8 text-sm text-muted-foreground sm:px-6 lg:px-8">
		<span>Apache-2.0</span>
		<a class="hover:text-foreground" href={REPO_URL} target="_blank" rel="noopener">GitHub</a>
		<a class="hover:text-foreground" href="/llms.txt">llms.txt</a>
	</div>
</footer>
