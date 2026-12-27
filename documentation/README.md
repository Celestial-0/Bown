# Bown documentation

The Bown 0.0.2 manual uses Next.js and Fumadocs. It covers packaging and
verification for prebuilt Windows x64 applications. The site displays the
version in `package.json`. The tests compare it with the Rust workspace
version in `../workspace/Cargo.toml`. The latest version on crates.io can
differ from the version in this checkout.

## Run locally

From this directory, install dependencies and start the development server.

```sh
bun install
bun run dev
```

Open <http://localhost:3000>. Documentation lives under `content/docs/` as
Fumadocs MDX. Keep product context in the manual, and tie validation records to
the exact artifacts and environments actually tested.

## Verify changes

Check the source and build the site.

```sh
bun run lint
bun run types:check
bun run build
```

Start the production server for the HTTP tests.

```sh
bun run start --port 3421
```

In a second terminal, run the tests from this directory.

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
