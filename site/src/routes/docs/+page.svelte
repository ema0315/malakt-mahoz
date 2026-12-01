<script lang="ts">
	import TabIndex from '#lib/components/site/TabIndex.svelte';
	import type { PageProps } from './$types';

	let { data }: PageProps = $props();
</script>

<TabIndex {data} />
