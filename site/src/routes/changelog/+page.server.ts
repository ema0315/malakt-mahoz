import { getReleases } from '#lib/server/releases.js';
import type { PageServerLoad } from './$types';

export const load: PageServerLoad = async () => ({ releases: await getReleases() });
