<script lang="ts">
	import { REPO_URL } from '#lib/nav.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import DownloadIcon from '@lucide/svelte/icons/download';

	interface Asset { name: string; url: string; size: number; os: 'macos' | 'windows' | 'linux' | null }
	let { latest }: { latest: { tag: string; date: string; url: string; assets: Asset[] } | null } = $props();

	const OS = [
		{ id: 'macos', label: 'macOS' },
		{ id: 'windows', label: 'Windows' },
		{ id: 'linux', label: 'Linux' }
	] as const;
	const mb = (n: number) => `${(n / 1024 / 1024).toFixed(1)} MB`;
</script>

<h2 id="download" class="!mt-0 border-b pb-1.5 text-[1.4rem] font-bold">ダウンロード</h2>
{#if latest}
	<p class="mt-4 text-[0.97rem] leading-relaxed">
		最新の版は <a class="underline decoration-brand decoration-2 underline-offset-3" href={latest.url} target="_blank" rel="noopener">{latest.tag}</a> です。{latest.date} に公開しました。OS に合うファイルを取ってきて、展開して使います。
	</p>
	<div class="mt-4 grid gap-3 sm:grid-cols-3">
		{#each OS as os (os.id)}
			{@const files = latest.assets.filter((a) => a.os === os.id)}
			<div class="flex flex-col gap-2 rounded-lg border p-4">
				<div class="font-bold">{os.label}</div>
				{#each files as f (f.url)}
					<Button href={f.url} variant="outline" size="sm" class="h-auto justify-start py-1.5 text-left whitespace-normal">
						<DownloadIcon />
						<span class="flex flex-col"><span class="break-all">{f.name}</span><span class="text-xs text-muted-foreground">{mb(f.size)}</span></span>
					</Button>
				{:else}
					<span class="text-sm text-muted-foreground">この版には {os.label} のファイルがありません</span>
				{/each}
			</div>
		{/each}
	</div>
	<p class="mt-3 text-sm text-muted-foreground">
		ファイルのハッシュは同じリリースの SHA256SUMS にあります。GitHub Releases から入れたアプリは、<a class="underline" href="/docs/update">自動アップデート</a>で新しい版に入れ替わります。
	</p>
{:else}
	<p class="mt-4 text-[0.97rem] leading-relaxed">
		まだ公開した版はありません。下の手順でソースからビルドして使います。公開されると <a class="underline decoration-brand decoration-2 underline-offset-3" href={`${REPO_URL}/releases`} target="_blank" rel="noopener">GitHub Releases</a> に並びます。
	</p>
{/if}
