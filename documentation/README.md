# Bown documentation

Bown's manual uses Next.js and Fumadocs. It explains the current local,
prebuilt-input Windows x64 workflow and distinguishes it from future GPUI
tooling directions.

## Run locally

From this directory, install dependencies and start the development server:

```sh
bun install
bun run dev
```

Open <http://localhost:3000>. Documentation lives under `content/docs/` as
Fumadocs MDX. Keep product context in the manual, and tie validation records to
the exact artifacts and environments actually tested.

## Verify changes

```sh
bun run test
bun run lint
bun run types:check
bun run build
```

The HTTP regression suite uses a built site. Start a production server in a
separate terminal, then run the tests:

```sh
bun run start --port 3421
```

```sh
bun run test
```

Set `BOWN_DOCS_BASE_URL` to test a different origin. Set
`NEXT_PUBLIC_SITE_URL` before building to use a site origin for canonical
metadata. The local default is `http://localhost:3000`.

Use a fresh production build for final acceptance. The suite checks canonical
routes, navigation, links and fragments, Markdown representations, images and
search. Test keyboard and mobile interactions in the browser as well.

## Framework references

Use the installed Next.js documentation under `node_modules/next/dist/docs/`
for version-specific APIs. Fumadocs maintains guides for
[writing pages](https://fumadocs.dev/docs/next/markdown.md),
[organizing folders](https://fumadocs.dev/docs/next/page-conventions.md),
[customizing the UI](https://fumadocs.dev/docs/next/guides/customize-ui.md),
[themes](https://fumadocs.dev/docs/ui/theme.md) and
[upgrades](https://fumadocs.dev/docs/next/upgrade.md).
