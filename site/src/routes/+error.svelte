<script lang="ts">
	import { page } from '$app/state';
	import { Button } from '#lib/components/ui/button/index.js';
</script>

<svelte:head>
	<title>{page.status} | Malakt Mahoz</title>
</svelte:head>

<div class="mx-auto flex max-w-xl flex-col items-start gap-4 px-4 py-24">
	<div class="text-sm text-brand-ink">{page.status}</div>
	<h1 class="text-3xl font-bold">{page.status === 404 ? 'ページが見つかりません' : 'ページを表示できませんでした'}</h1>
	<p class="text-muted-foreground">{page.error?.message}（{page.url.pathname}）</p>
	<div class="flex gap-2">
		<Button href="/docs">ドキュメントへ</Button>
		<Button href="/" variant="outline">トップへ</Button>
	</div>
</div>
