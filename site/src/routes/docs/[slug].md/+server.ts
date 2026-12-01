import { markdownOf, tabEntries } from '#lib/server/routes.js';
import type { EntryGenerator, RequestHandler } from './$types';

export const prerender = true;
export const entries: EntryGenerator = () => tabEntries('docs');
export const GET: RequestHandler = ({ params }) => markdownOf('docs', params.slug);
