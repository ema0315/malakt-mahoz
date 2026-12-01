<script lang="ts">
	import DocPage from '#lib/components/site/DocPage.svelte';
	import type { PageProps } from './$types';

	let { data }: PageProps = $props();
</script>

<DocPage {data} />
