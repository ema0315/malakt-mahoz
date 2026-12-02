<script lang="ts">
	import { Button } from '#lib/components/ui/button/index.js';
	import CopyIcon from '@lucide/svelte/icons/copy';
	import CheckIcon from '@lucide/svelte/icons/check';
	import FileTextIcon from '@lucide/svelte/icons/file-text';

	let { url }: { url: string } = $props();
	let status = $state<'idle' | 'done' | 'failed'>('idle');
	let reason = $state('');
	let timer: ReturnType<typeof setTimeout> | undefined;

	async function copy() {
		clearTimeout(timer);
		try {
			const res = await fetch(`${url}.md`);
			if (!res.ok) throw new Error(`HTTP ${res.status}`);
			await navigator.clipboard.writeText(await res.text());
			status = 'done';
			timer = setTimeout(() => (status = 'idle'), 1600);
		} catch (e) {
			status = 'failed';
			reason = (e as Error).message;
		}
	}
</script>

<div class="flex flex-wrap items-center gap-2">
	<Button variant="outline" size="sm" onclick={copy}>
		{#if status === 'done'}<CheckIcon />コピーしました{:else}<CopyIcon />Markdown をコピー{/if}
	</Button>
	<Button variant="outline" size="sm" href={`${url}.md`} target="_blank" rel="noopener">
		<FileTextIcon />Markdown で見る
	</Button>
	{#if status === 'failed'}
		<span class="text-xs text-destructive" role="alert">Markdown をコピーできませんでした（{reason}）</span>
	{/if}
</div>
