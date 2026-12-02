<script lang="ts">
	// アプリのアイコン（crates/app/assets/icon/icon.svg と同じ形）
	let { class: className = 'size-7' }: { class?: string } = $props();
</script>

<svg class={className} viewBox="0 0 1024 1024" aria-hidden="true">
	<rect x="64" y="64" width="896" height="896" rx="208" fill="#17223b" />
	<path d="M300 716V340" fill="none" stroke="#f4eee1" stroke-width="92" stroke-linecap="round" />
	<path d="M300 340l196 268 240-300" fill="none" stroke="#ff8a3d" stroke-width="92" stroke-linecap="round" stroke-linejoin="round" />
</svg>
