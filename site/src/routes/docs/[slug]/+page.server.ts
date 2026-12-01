import { docPage, tabEntries } from '#lib/server/routes.js';
import type { EntryGenerator, PageServerLoad } from './$types';

export const entries: EntryGenerator = () => tabEntries('docs');
export const load: PageServerLoad = ({ params }) => docPage('docs', params.slug);
