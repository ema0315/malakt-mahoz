export interface Entry {
	url: string;
	page: string;
	group: string;
	heading: string;
	text: string;
}

export interface Hit {
	entry: Entry;
	snippet: string;
}

export interface HitGroup {
	title: string;
	hits: Hit[];
}

export interface Mark {
	text: string;
	hit: boolean;
}

export function norm(s: string): string {
	return s.normalize('NFKC').toLowerCase();
}

export function terms(query: string): string[] {
	return norm(query).split(/\s+/).filter(Boolean);
}

export function clip(s: string, n: number): string {
	const chars = Array.from(s);
	return chars.length > n ? chars.slice(0, n).join('') + '…' : s;
}

function snippet(text: string, term: string): string {
	const t = norm(text);
	const at = t.indexOf(term);
	if (at < 0) return '';
	const chars = Array.from(text);
	const pos = Array.from(t.slice(0, at)).length;
	const start = Math.max(0, pos - 30);
	return (start > 0 ? '…' : '') + chars.slice(start, start + 140).join('');
}

export function find(index: Entry[], query: string, limit = 30): Hit[] {
	const words = terms(query);
	if (words.length === 0) {
		return index.filter((e) => !e.heading).map((entry) => ({ entry, snippet: '' }));
	}
	const scored: { entry: Entry; score: number; snippet: string }[] = [];
	for (const entry of index) {
		const page = norm(entry.page);
		const heading = norm(entry.heading);
		const text = norm(entry.text);
		let score = 0;
		let ok = true;
		let titled = true;
		for (const term of words) {
			const inTitle = entry.heading ? heading.includes(term) : page.includes(term);
			const s = (heading.includes(term) ? 4 : 0) + (page.includes(term) ? 3 : 0) + (text.includes(term) ? 1 : 0);
			if (s === 0) {
				ok = false;
				break;
			}
			if (!inTitle) titled = false;
			score += s;
		}
		if (!ok) continue;
		if (!entry.heading) score += 0.5;
		const title = entry.heading ? heading : page;
		const whole = words.join(' ');
		if (title === whole) score += entry.heading ? 6 : 8;
		else if (title.startsWith(whole)) score += 2;
		scored.push({ entry, score, snippet: titled ? '' : snippet(entry.text, words[0]) });
	}
	scored.sort((a, b) => b.score - a.score);
	return scored.slice(0, limit).map(({ entry, snippet }) => ({ entry, snippet }));
}

export function group(hits: Hit[]): HitGroup[] {
	const groups = new Map<string, Hit[]>();
	for (const hit of hits) {
		const list = groups.get(hit.entry.group);
		if (list) list.push(hit);
		else groups.set(hit.entry.group, [hit]);
	}
	return Array.from(groups, ([title, hits]) => ({ title, hits }));
}

export function marks(text: string, words: string[]): Mark[] {
	const chars = Array.from(text);
	let folded = '';
	const owner: number[] = [];
	chars.forEach((c, i) => {
		const f = norm(c);
		folded += f;
		for (let k = 0; k < f.length; k++) owner.push(i);
	});
	const lit = new Array<boolean>(chars.length).fill(false);
	for (const word of words) {
		let at = folded.indexOf(word);
		while (at >= 0) {
			for (let k = at; k < at + word.length; k++) lit[owner[k]] = true;
			at = folded.indexOf(word, at + word.length);
		}
	}
	const out: Mark[] = [];
	chars.forEach((c, i) => {
		const last = out[out.length - 1];
		if (last && last.hit === lit[i]) last.text += c;
		else out.push({ text: c, hit: lit[i] });
	});
	return out;
}
