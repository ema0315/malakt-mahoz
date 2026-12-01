<script lang="ts">
	import { onMount } from 'svelte';
	import { cn } from '#lib/utils.js';

	let { headings }: { headings: { depth: number; id: string; text: string }[] } = $props();
	let active = $state('');

	// 画面の上に近い見出しを、今読んでいる所として目次に出す
	onMount(() => {
		const els = headings.map((h) => document.getElementById(h.id)).filter((e): e is HTMLElement => !!e);
		if (els.length === 0) return;
		const visible = new Set<string>();
		const io = new IntersectionObserver(
			(list) => {
				for (const e of list) {
					if (e.isIntersecting) visible.add(e.target.id);
					else visible.delete(e.target.id);
				}
				const first = els.find((el) => visible.has(el.id));
				if (first) active = first.id;
			},
			{ rootMargin: '-64px 0px -65% 0px' }
		);
		els.forEach((el) => io.observe(el));
		return () => io.disconnect();
	});
</script>

{#if headings.length}
	<nav aria-label="このページ" class="text-sm">
		<div class="mb-3 text-xs tracking-wider text-muted-foreground">このページ</div>
		<ul class="flex flex-col gap-1.5 border-l">
			{#each headings as h (h.id)}
				<li>
					<a
						href={`#${h.id}`}
						class={cn(
							'-ml-px block border-l-2 border-transparent py-0.5 leading-snug text-muted-foreground transition-colors hover:text-foreground',
							h.depth === 3 ? 'pl-6' : 'pl-3',
							active === h.id && 'border-brand text-foreground'
						)}>{h.text}</a
					>
				</li>
			{/each}
		</ul>
	</nav>
{/if}
