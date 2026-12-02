import { getSite } from '#lib/server/site.js';
import { getReleases } from '#lib/server/releases.js';
import type { PageServerLoad } from './$types';

export const load: PageServerLoad = async () => {
	const site = await getSite();
	const latest = (await getReleases()).find((r) => !r.prerelease) ?? null;
	return { readme: site.readme, latest: latest && { tag: latest.tag, date: latest.date } };
};
