// docs/images を static/images に写す（サイトの /images/）。static/images は git に入れない。
import fs from 'node:fs';
import path from 'node:path';

const from = path.resolve(import.meta.dirname, '../../docs/images');
const to = path.resolve(import.meta.dirname, '../static/images');
if (!fs.existsSync(from)) {
	console.error(`docs/images が見つかりません: ${from}`);
	process.exit(1);
}
fs.rmSync(to, { recursive: true, force: true });
fs.cpSync(from, to, { recursive: true });
console.log(`docs/images → static/images（${fs.readdirSync(to).length} 個）`);
