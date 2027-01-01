import { createGetUrl } from "fumadocs-core/source";
import manifest from "../../package.json";

export const appName = "Bown";
export const bownVersion = manifest.version;
export const bownDescription =
  "Bown is a command-line toolkit for GPUI developers.";
export const bownSupport = `Bown ${bownVersion} supports Windows x64 and Linux x64 release inputs. It packages prebuilt applications into unsigned ZIP archives and verifies their contents offline.`;
export const docsRoute = "/docs";
export const docsImageRoute = "/og/docs";
export const siteUrl = new URL(
  process.env.NEXT_PUBLIC_SITE_URL ?? "http://localhost:3000",
);

const getImageUrl = createGetUrl(docsImageRoute);

export function getPageImageUrl(page: { slugs: string[]; locale?: string }) {
  const segments = [...page.slugs, "image.png"];

  return { segments, url: getImageUrl(segments, page.locale) };
}
