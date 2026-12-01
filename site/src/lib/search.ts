// 検索。索引（/search.json）を見出しごとに部分一致で探す。日本語は語に分けずに、
// NFKC で全角と半角をそろえ、小文字にしてから比べる。空白で区切ると、全部の語を含むものだけ。

export interface Entry {
	url: string;
	page: string;
	where: string;
	heading: string;
	text: string;
}

export interface Hit {
	entry: Entry;
	snippet: string;
}

export function norm(s: string): string {
	return s.normalize('NFKC').toLowerCase();
}

/** 文字を数えて切る（バイトでは切らない） */
export function clip(s: string, n: number): string {
	const chars = Array.from(s);
	return chars.length > n ? chars.slice(0, n).join('') + '…' : s;
}

function snippet(text: string, term: string): string {
	const t = norm(text);
	const at = t.indexOf(term);
	if (at < 0) return '';
	const chars = Array.from(text);
	// norm は文字数を変えることがあるので、だいたいの位置から前後を出す
	const pos = Array.from(t.slice(0, at)).length;
	const start = Math.max(0, pos - 30);
	return (start > 0 ? '…' : '') + chars.slice(start, start + 140).join('');
}

export function find(index: Entry[], query: string, limit = 30): Hit[] {
	const terms = norm(query).split(/\s+/).filter(Boolean);
	if (terms.length === 0) {
		return index.filter((e) => !e.heading).slice(0, 12).map((entry) => ({ entry, snippet: '' }));
	}
	const scored: { entry: Entry; score: number; snippet: string }[] = [];
	for (const entry of index) {
		const page = norm(entry.page);
		const heading = norm(entry.heading);
		const text = norm(entry.text);
		let score = 0;
		let ok = true;
		for (const term of terms) {
			const s = (heading.includes(term) ? 4 : 0) + (page.includes(term) ? 3 : 0) + (text.includes(term) ? 1 : 0);
			if (s === 0) {
				ok = false;
				break;
			}
			score += s;
		}
		if (!ok) continue;
		if (!entry.heading) score += 0.5;
		scored.push({ entry, score, snippet: snippet(entry.text, terms[0]) });
	}
	scored.sort((a, b) => b.score - a.score);
	return scored.slice(0, limit).map(({ entry, snippet }) => ({ entry, snippet }));
}
