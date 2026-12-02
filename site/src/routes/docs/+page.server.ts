import { tabIndex } from '#lib/server/routes.js';
import type { PageServerLoad } from './$types';

export const load: PageServerLoad = () => tabIndex('docs');
