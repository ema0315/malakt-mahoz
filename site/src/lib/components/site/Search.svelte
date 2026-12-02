<script lang="ts">
	import { goto } from '$app/navigation';
	import { Command, Dialog } from 'bits-ui';
	import FileTextIcon from '@lucide/svelte/icons/file-text';
	import HashIcon from '@lucide/svelte/icons/hash';
	import SearchIcon from '@lucide/svelte/icons/search';
	import CornerDownLeftIcon from '@lucide/svelte/icons/corner-down-left';
	import ArrowUpIcon from '@lucide/svelte/icons/arrow-up';
	import ArrowDownIcon from '@lucide/svelte/icons/arrow-down';
	import { search } from '#lib/search.svelte.js';
	import { clip, find, group, marks, terms, type Entry, type Mark } from '#lib/search.js';

	let query = $state('');
	let selected = $state('');
	let index = $state<Entry[] | null>(null);
	let failed = $state<string | null>(null);

	async function load() {
		if (index || failed) return;
		try {
			const res = await fetch('/search.json');
			if (!res.ok) throw new Error(`HTTP ${res.status}`);
			index = await res.json();
		} catch (e) {
			failed = `検索の索引を読めませんでした: ${(e as Error).message}`;
		}
	}

	$effect(() => {
		if (search.open) load();
	});

	const words = $derived(terms(query));
	const hits = $derived(index ? find(index, query) : []);
	const groups = $derived(group(hits));

	$effect(() => {
		selected = hits[0]?.entry.url ?? '';
	});

	function onkeydown(e: KeyboardEvent) {
		if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
			e.preventDefault();
			search.open = !search.open;
		}
	}

	function open(url: string) {
		search.open = false;
		query = '';
		goto(url);
	}
</script>

<svelte:window {onkeydown} />

{#snippet lit(parts: Mark[])}
	{#each parts as p, i (i)}{#if p.hit}<mark class="rounded-[3px] bg-brand/15 text-brand-ink">{p.text}</mark>{:else}{p.text}{/if}{/each}
{/snippet}

<Dialog.Root bind:open={search.open}>
	<Dialog.Portal>
		<Dialog.Overlay
			class="fixed inset-0 z-50 bg-black/30 backdrop-blur-[2px] duration-150 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=closed]:animate-out data-[state=closed]:fade-out-0"
		/>
		<Dialog.Content
			class="fixed top-[12vh] left-1/2 z-50 w-[calc(100%-2rem)] max-w-[640px] -translate-x-1/2 overflow-hidden rounded-xl border bg-popover text-popover-foreground shadow-2xl ring-1 ring-black/5 outline-none duration-150 data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-[0.97] data-[state=open]:slide-in-from-top-2 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-[0.97]"
		>
			<Dialog.Title class="sr-only">検索</Dialog.Title>
			<Dialog.Description class="sr-only">ページと見出しを検索します</Dialog.Description>
			<Command.Root shouldFilter={false} loop bind:value={selected} class="flex flex-col">
				<div class="flex h-12 items-center gap-3 border-b px-4">
					<SearchIcon class="size-4 shrink-0 text-muted-foreground" />
					<Command.Input
						bind:value={query}
						placeholder="ページと見出しを検索"
						class="h-full min-w-0 flex-1 bg-transparent text-[15px] outline-none placeholder:text-muted-foreground"
					/>
					<kbd class="hidden h-5 items-center rounded border bg-muted px-1.5 font-sans text-[11px] text-muted-foreground sm:inline-flex">Esc</kbd>
				</div>
				<Command.List class="max-h-[min(60vh,440px)] scroll-py-8 overflow-y-auto overscroll-contain">
					<Command.Viewport class="px-2 pb-2">
						{#if failed}
							<div class="px-3 py-10 text-center text-sm text-destructive">{failed}</div>
						{:else if !index}
							<Command.Loading class="px-3 py-10 text-center text-sm text-muted-foreground">読み込み中…</Command.Loading>
						{:else if hits.length === 0}
							<div class="px-3 py-10 text-center text-sm text-muted-foreground">「{query.trim()}」に合うページはありません</div>
						{:else}
							{#each groups as g (g.title)}
								<Command.Group value={g.title}>
									<Command.GroupHeading class="sticky top-0 z-10 bg-popover px-2 pt-3 pb-1 text-[11px] font-bold tracking-wide text-muted-foreground">
										{g.title}
									</Command.GroupHeading>
									<Command.GroupItems>
										{#each g.hits as h (h.entry.url)}
											<Command.Item
												value={h.entry.url}
												onSelect={() => open(h.entry.url)}
												class="group/item relative flex min-h-9 cursor-pointer items-center gap-2.5 rounded-md px-2 py-1.5 text-sm transition-colors duration-75 select-none data-selected:bg-accent dark:data-selected:bg-foreground/[0.07]"
											>
												<span class="flex size-6 shrink-0 items-center justify-center rounded border bg-background text-muted-foreground transition-colors group-data-selected/item:border-brand/40 group-data-selected/item:text-brand-ink">
													{#if h.entry.heading}<HashIcon class="size-3.5" />{:else}<FileTextIcon class="size-3.5" />{/if}
												</span>
												<span class="flex min-w-0 flex-1 flex-col">
													<span class="flex min-w-0 items-baseline gap-2">
														<span class="truncate">
															{@render lit(marks(h.entry.heading || h.entry.page, words))}
														</span>
														{#if h.entry.heading}
															<span class="shrink-0 truncate text-xs text-muted-foreground">{h.entry.page}</span>
														{/if}
													</span>
													{#if h.snippet}
														<span class="truncate text-xs leading-5 text-muted-foreground">{@render lit(marks(clip(h.snippet, 120), words))}</span>
													{/if}
												</span>
												<CornerDownLeftIcon class="size-3.5 shrink-0 text-muted-foreground opacity-0 transition-opacity group-data-selected/item:opacity-100" />
											</Command.Item>
										{/each}
									</Command.GroupItems>
								</Command.Group>
							{/each}
						{/if}
					</Command.Viewport>
				</Command.List>
				<div class="flex h-9 items-center gap-4 border-t bg-muted/40 px-4 text-[11px] text-muted-foreground">
					<span class="flex items-center gap-1.5">
						<kbd class="inline-flex size-4 items-center justify-center rounded border bg-background"><ArrowUpIcon class="size-2.5" /></kbd>
						<kbd class="inline-flex size-4 items-center justify-center rounded border bg-background"><ArrowDownIcon class="size-2.5" /></kbd>
						選択
					</span>
					<span class="flex items-center gap-1.5">
						<kbd class="inline-flex size-4 items-center justify-center rounded border bg-background"><CornerDownLeftIcon class="size-2.5" /></kbd>
						開く
					</span>
					{#if index && hits.length > 0}
						<span class="ml-auto tabular-nums">{hits.length} 件</span>
					{/if}
				</div>
			</Command.Root>
		</Dialog.Content>
	</Dialog.Portal>
</Dialog.Root>
