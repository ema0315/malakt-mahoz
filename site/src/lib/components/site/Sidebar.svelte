<script lang="ts">
	import { page } from '$app/state';
	import type { NavTab } from '#lib/nav.js';
	import { cn } from '#lib/utils.js';

	let { tab, onnavigate }: { tab: NavTab; onnavigate?: () => void } = $props();
	const here = $derived(page.url.pathname);
</script>

<nav aria-label={tab.label} class="flex flex-col gap-6 text-sm">
	<div>
		<a
			href={tab.base}
			onclick={onnavigate}
			aria-current={here === tab.base ? 'page' : undefined}
			class={cn(
				'block rounded-md px-2.5 py-1.5 transition-colors hover:bg-accent',
				here === tab.base && 'bg-accent font-bold'
			)}>概要</a
		>
	</div>
	{#each tab.groups as g (g.title)}
		<div class="flex flex-col gap-1">
			<div class="px-2.5 pb-1 text-xs tracking-wider text-muted-foreground">{g.title}</div>
			<ul class="flex flex-col gap-px">
				{#each g.pages as p (p.url)}
					{@const active = here === p.url}
					<li>
						<a
							href={p.url}
							onclick={onnavigate}
							aria-current={active ? 'page' : undefined}
							class={cn(
								'relative block rounded-md px-2.5 py-1.5 leading-snug transition-colors hover:bg-accent',
								active && 'bg-accent font-bold before:absolute before:inset-y-1.5 before:left-0 before:w-[3px] before:rounded-full before:bg-brand'
							)}>{p.label}</a
						>
					</li>
				{/each}
			</ul>
		</div>
	{/each}
</nav>
