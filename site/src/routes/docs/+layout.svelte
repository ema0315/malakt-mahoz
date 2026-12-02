<script lang="ts">
	import DocsShell from '#lib/components/site/DocsShell.svelte';
	import type { LayoutProps } from './$types';

	let { data, children }: LayoutProps = $props();
</script>

<DocsShell tab={data.tabs.find((t) => t.id === 'docs')!}>
	{@render children()}
</DocsShell>
