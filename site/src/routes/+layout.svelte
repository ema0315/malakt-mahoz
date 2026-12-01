<script lang="ts">
	import './layout.css';
	import { ModeWatcher } from 'mode-watcher';
	import Header from '#lib/components/site/Header.svelte';
	import Search from '#lib/components/site/Search.svelte';
	import type { LayoutProps } from './$types';

	let { data, children }: LayoutProps = $props();
</script>

<svelte:head>
	<link rel="icon" href="/favicon.svg" type="image/svg+xml" />
	<link rel="alternate" type="text/plain" href="/llms.txt" title="llms.txt" />
</svelte:head>

<ModeWatcher />
<a
	href="#main"
	class="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 focus:rounded-md focus:bg-background focus:px-3 focus:py-2 focus:shadow"
	>本文へ</a
>
<Header tabs={data.tabs} />
<main id="main">
	{@render children()}
</main>
<Search />
