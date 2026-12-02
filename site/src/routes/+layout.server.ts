import { getSite } from '#lib/server/site.js';
import type { LayoutServerLoad } from './$types';

export const load: LayoutServerLoad = async () => {
	const site = await getSite();
	return { tabs: site.tabs };
};
