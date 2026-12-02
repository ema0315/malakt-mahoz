<script lang="ts">
	import { page } from '$app/state';
	import { onMount } from 'svelte';
	import { APP_NAME, REPO_URL, type NavTab } from '#lib/nav.js';
	import { search } from '#lib/search.svelte.js';
	import { cn } from '#lib/utils.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import { Kbd } from '#lib/components/ui/kbd/index.js';
	import MenuIcon from '@lucide/svelte/icons/menu';
	import SearchIcon from '@lucide/svelte/icons/search';
	import DownloadIcon from '@lucide/svelte/icons/download';
	import Logo from './Logo.svelte';
	import ThemeToggle from './ThemeToggle.svelte';
	import Sidebar from './Sidebar.svelte';

	let { tabs }: { tabs: NavTab[] } = $props();
	let menu = $state(false);
	let mac = $state(false);
	onMount(() => {
		mac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
	});

	const here = $derived(page.url.pathname);
	const links = $derived([
		...tabs.map((t) => ({ href: t.base, label: t.label, active: here === t.base || here.startsWith(`${t.base}/`) })),
		{ href: '/changelog', label: '更新履歴', active: here === '/changelog' }
	]);
	const current = $derived(tabs.find((t) => here === t.base || here.startsWith(`${t.base}/`)));
</script>

<header class="sticky top-0 z-40 border-b bg-background/90 backdrop-blur supports-[backdrop-filter]:bg-background/75">
	<div class="mx-auto flex h-14 max-w-[90rem] items-center gap-2 px-4 sm:px-6 lg:px-8">
		<Sheet.Root bind:open={menu}>
			<Sheet.Trigger>
				{#snippet child({ props })}
					<Button {...props} variant="ghost" size="icon" class="-ml-2 lg:hidden" aria-label="メニュー">
						<MenuIcon />
					</Button>
				{/snippet}
			</Sheet.Trigger>
			<Sheet.Content side="left" class="w-80 overflow-y-auto p-5 pt-14">
				<Sheet.Title class="sr-only">メニュー</Sheet.Title>
				<div class="flex flex-col gap-1 border-b pb-4">
					{#each links as l (l.href)}
						<a
							href={l.href}
							onclick={() => (menu = false)}
							class={cn('rounded-md px-2.5 py-1.5 text-sm hover:bg-accent', l.active && 'bg-accent font-bold')}>{l.label}</a
						>
					{/each}
				</div>
				{#if current}
					<Sidebar tab={current} onnavigate={() => (menu = false)} />
				{/if}
			</Sheet.Content>
		</Sheet.Root>

		<a href="/" class="mr-4 flex shrink-0 items-center gap-2 font-bold">
			<Logo />
			<span>{APP_NAME}</span>
		</a>

		<nav class="hidden items-center gap-1 text-sm md:flex" aria-label="サイト">
			{#each links as l (l.href)}
				<a
					href={l.href}
					aria-current={l.active ? 'page' : undefined}
					class={cn(
						'rounded-md px-3 py-1.5 text-muted-foreground transition-colors hover:text-foreground',
						l.active && 'bg-accent text-foreground'
					)}>{l.label}</a
				>
			{/each}
		</nav>

		<div class="ml-auto flex items-center gap-1">
			<Button
				variant="outline"
				class="hidden w-56 justify-between text-muted-foreground sm:flex"
				onclick={() => (search.open = true)}
			>
				<span class="flex items-center gap-2"><SearchIcon />検索</span>
				<Kbd>{mac ? '⌘K' : 'Ctrl K'}</Kbd>
			</Button>
			<Button variant="ghost" size="icon" class="sm:hidden" aria-label="検索" onclick={() => (search.open = true)}>
				<SearchIcon />
			</Button>
			<Button variant="ghost" size="icon" href={REPO_URL} target="_blank" rel="noopener noreferrer" aria-label="GitHub">
				<svg viewBox="0 0 16 16" class="size-4" fill="currentColor" aria-hidden="true"
					><path
						d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"
					/></svg
				>
			</Button>
			<ThemeToggle />
			<Button href="/docs/install" class="ml-1 hidden sm:inline-flex">
				<DownloadIcon />ダウンロード
			</Button>
		</div>
	</div>
</header>
