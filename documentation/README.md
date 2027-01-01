# Bown documentation

Bown is a command-line toolkit for GPUI developers.

Bown 0.0.3 supports Windows x64 and Linux x64 release inputs. It packages
prebuilt applications into unsigned ZIP archives and verifies their contents offline.

The manual uses Next.js and Fumadocs. The site shows the version in
`package.json`. The tests compare it with the Rust workspace version in
`../workspace/Cargo.toml`. The latest version on crates.io can differ from
the version in this checkout.

## Run locally

From this directory, install dependencies and start the development server.

```sh
bun install
bun run dev
```

Open <http://localhost:3000>. Edit the MDX files in `content/docs/` to update
the manual. Keep the product description and roadmap in the manual. Use
ASD-STE100 Simplified Technical English. Give one instruction per step.
Use the same term for each item. In each validation record, identify the
exact files and system that you tested.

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

Set `BOWN_DOCS_BASE_URL` to test a different server. To change the origin of
canonical URLs, set `NEXT_PUBLIC_SITE_URL` before you build the site.
The default is `http://localhost:3000`.

Use a new production build for the final tests. The tests check canonical
URLs, navigation, links, heading IDs, Markdown exports, images and search.
In a browser, test the site with a keyboard and on a small screen.

## Framework references

Use the installed Next.js documentation under `node_modules/next/dist/docs/`
for version-specific APIs. Fumadocs maintains guides for
[writing pages](https://fumadocs.dev/docs/next/markdown.md),
[organizing folders](https://fumadocs.dev/docs/next/page-conventions.md),
[customizing the UI](https://fumadocs.dev/docs/next/guides/customize-ui.md),
[themes](https://fumadocs.dev/docs/ui/theme.md) and
[upgrades](https://fumadocs.dev/docs/next/upgrade.md).
