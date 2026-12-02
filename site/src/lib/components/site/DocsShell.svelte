<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { NavTab } from '#lib/nav.js';
	import Sidebar from './Sidebar.svelte';

	let { tab, children }: { tab: NavTab; children: Snippet } = $props();
</script>

<div class="mx-auto flex w-full max-w-[90rem] gap-10 px-4 sm:px-6 lg:px-8">
	<aside class="sticky top-14 hidden h-[calc(100dvh-3.5rem)] w-60 shrink-0 overflow-y-auto py-8 pr-2 lg:block">
		<Sidebar {tab} />
	</aside>
	<div class="min-w-0 flex-1 py-8 lg:py-10">
		{@render children()}
	</div>
</div>
