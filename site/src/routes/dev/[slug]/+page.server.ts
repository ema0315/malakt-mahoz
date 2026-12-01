import { docPage, tabEntries } from '#lib/server/routes.js';
import type { EntryGenerator, PageServerLoad } from './$types';

export const entries: EntryGenerator = () => tabEntries('dev');
export const load: PageServerLoad = ({ params }) => docPage('dev', params.slug);
