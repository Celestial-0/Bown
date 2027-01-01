import { expect, setDefaultTimeout, test } from "bun:test";

setDefaultTimeout(30_000);

const baseUrl = process.env.BOWN_DOCS_BASE_URL ?? "http://localhost:3421";
const origin = new URL(baseUrl).origin;
const { workspace } = Bun.TOML.parse(
  await Bun.file(new URL("../../workspace/Cargo.toml", import.meta.url)).text(),
);
const bownVersion = workspace.package.version;
const installReadmes = ["../../README.md", "../../workspace/bown/README.md"];
const readmes = new Map();
for (const path of [...installReadmes, "../README.md"]) {
  readmes.set(path, await Bun.file(new URL(path, import.meta.url)).text());
}

const sections = {
  guides: ["getting-started", "runtime-files", "windows-gpui"],
  reference: [
    "init",
    "package",
    "verify",
    "configuration",
    "package-format",
    "safety",
    "licenses",
  ],
  project: ["status", "v0-0-3", "roadmap"],
  validation: [],
  research: [],
};
const canonicalPaths = [
  "/docs",
  ...Object.entries(sections).flatMap(([section, pages]) => [
    `/docs/${section}`,
    ...pages.map((page) => `/docs/${section}/${page}`),
  ]),
];

const pageCache = new Map();
function pageAt(path) {
  if (!pageCache.has(path)) {
    pageCache.set(
      path,
      (async () => {
        const response = await fetch(`${baseUrl}${path}`, {
          redirect: "manual",
        });
        const page = {
          status: response.status,
          ids: new Set(),
          links: [],
          images: [],
          sidebar: [],
          intro: "",
          badge: "",
          details: "",
          code: "",
          artwork: null,
          description: "",
          canonical: null,
          socialImage: null,
        };
        const append = (field) => (chunk) => {
          page[field] += chunk.text;
        };
        const rewriter = new HTMLRewriter()
          .on("[id]", {
            element: (element) => page.ids.add(element.getAttribute("id")),
          })
          .on("a[href]", {
            element: (element) => page.links.push(element.getAttribute("href")),
          })
          .on("img[src]", {
            element: (element) => page.images.push(element.getAttribute("src")),
          })
          .on("#nd-sidebar a[href]", {
            element: (element) =>
              page.sidebar.push(element.getAttribute("href")),
          })
          .on(
            path === "/"
              ? '#hero-heading, [aria-labelledby="hero-heading"] p'
              : "p",
            {
              element: () => {
                page.intro += " ";
              },
              text: append("intro"),
            },
          )
          .on('meta[name="description"]', {
            element: (element) => {
              page.description = element.getAttribute("content");
            },
          })
          .on('link[rel="canonical"]', {
            element: (element) => {
              page.canonical = element.getAttribute("href");
            },
          })
          .on('meta[property="og:image"]', {
            element: (element) => {
              page.socialImage = element.getAttribute("content");
            },
          });
        if (path === "/" || path === "/docs") {
          rewriter.on("sup", { text: append("badge") });
        }
        if (path === "/" || path === "/docs/guides/getting-started") {
          rewriter.on("pre", { text: append("code") });
        }
        if (path === "/") {
          rewriter.on("dd code", { text: append("details") });
          rewriter.on("a.bown-artwork", {
            element: (element) => {
              page.artwork = {
                href: element.getAttribute("href"),
                label: element.getAttribute("aria-label"),
              };
            },
          });
        }
        page.html = await rewriter.transform(response).text();
        return page;
      })(),
    );
  }
  return pageCache.get(path);
}

async function fetchMarkdown(path, headers) {
  const response = await fetch(`${baseUrl}${path}`, {
    redirect: "manual",
    headers,
  });
  return {
    status: response.status,
    headers: response.headers,
    text: await response.text(),
  };
}

// Direct and negotiated requests must exercise their own routes.
const markdownCache = new Map();
function markdownAt(path) {
  if (!markdownCache.has(path)) {
    markdownCache.set(path, fetchMarkdown(`${path}.md`));
  }
  return markdownCache.get(path);
}

test("the Markdown index includes every canonical article exactly once", async () => {
  const response = await fetch(`${baseUrl}/llms.txt`);
  expect(response.status).toBe(200);
  const index = await response.text();
  const links = [...index.matchAll(/\]\((\/docs[^)]*\.md)\)/g)].map(
    (match) => match[1],
  );
  expect(links.sort()).toEqual(
    canonicalPaths.map((path) => `${path}.md`).sort(),
  );
});

test("the home page and manual show the workspace version", async () => {
  for (const path of ["/", "/docs"]) {
    const { badge, details } = await pageAt(path);
    expect(badge, path).toContain(bownVersion);
    if (path === "/") expect(details).toContain(bownVersion);
  }
});

test("product pages and READMEs describe the toolkit and its supported platform", async () => {
  const description =
    "Bown is a command-line toolkit for GPUI developers. " +
    `Bown ${bownVersion} supports Windows x64 and Linux x64 release inputs. ` +
    "It packages prebuilt applications into unsigned ZIP archives and verifies their contents offline.";

  function checkScope(copy, source) {
    expect(copy.replace(/\s+/g, " "), source).toContain(description);
  }

  for (const [path, readme] of readmes) {
    const [intro] = readme.split(/^## /m, 1);
    checkScope(intro, path);
  }

  for (const path of [
    "/",
    "/docs",
    "/docs/project/status",
    "/docs/project/roadmap",
  ]) {
    const { intro, description: metadata } = await pageAt(path);
    checkScope(intro, path);
    if (path === "/") {
      expect(metadata, "home page metadata").toBe(description);
    } else {
      checkScope((await markdownAt(path)).text, `${path}.md`);
    }
  }
});

test("installation guidance distinguishes crates.io from a checkout", async () => {
  const command = "cargo install bown --locked";
  const checkout = "cargo install --path workspace/bown --locked";
  const checkoutVersion = `bown ${bownVersion}`;
  const registry = "https://crates.io/crates/bown";
  for (const path of installReadmes) {
    const readme = readmes.get(path);
    expect(readme, path).toContain(command);
    expect(readme, path).toContain(checkout);
    expect(readme, path).toContain(checkoutVersion);
    expect(readme, path).toContain(registry);
    expect(readme, path).not.toContain("has not been published");
  }
  for (const path of ["/docs/guides/getting-started", "/docs/project/status"]) {
    const page = await pageAt(path);
    expect(page.links, path).toContain(registry);
    const { text: markdown } = await markdownAt(path);
    expect(markdown, path).toContain(command);
    expect(markdown, path).toContain(checkout);
    expect(markdown, path).toContain(checkoutVersion);
    expect(markdown, path).toContain("Rust 1.96.0 or later");
    expect(markdown, path).not.toContain("the pinned toolchain");
  }
  for (const path of ["/", "/docs/guides/getting-started"]) {
    const page = await pageAt(path);
    expect(page.status, path).toBe(200);
    expect(page.code, path).toContain(command);
    if (path === "/") expect(page.html).toContain("Install from crates.io");
  }
});

test("the inventory example matches the version reported by Bown", async () => {
  const { status, text } = await markdownAt("/docs/reference/package-format");
  expect(status).toBe(200);
  const field = text
    .split("\n")
    .find((line) => line.includes("`producer.version`"));
  expect(field).toContain(`"${bownVersion}"`);
});

test("the 0.0.3 upgrade guide connects the new checks to the reference", async () => {
  const path = "/docs/project/v0-0-3";
  for (const parent of ["/", "/docs", "/docs/project"]) {
    expect((await pageAt(parent)).links, parent).toContain(path);
  }
  const changes = await pageAt(path);
  for (const heading of [
    "publisher-signature",
    "layout-assertions",
    "static-windows-imports",
    "rust-verification-options",
  ]) {
    expect(changes.links).toContain(`/docs/reference/verify#${heading}`);
  }
  expect(changes.links).toContain("/docs/validation#bown-0-0-3");
});

test("the GPUI guide points to the standalone fixture workspace", async () => {
  const path = "fixtures/windows-gpui-fixture";
  const manifest = new URL(`../../${path}/Cargo.toml`, import.meta.url);
  expect(Bun.TOML.parse(await Bun.file(manifest).text())).toHaveProperty(
    "workspace",
  );
  const { text: markdown } = await markdownAt("/docs/guides/windows-gpui");
  expect(markdown).toContain(path);
  expect(markdown).not.toContain("examples/windows-gpui-fixture");
});

async function validationRecords() {
  const [page, markdown] = await Promise.all([
    pageAt("/docs/validation"),
    markdownAt("/docs/validation"),
  ]);
  return [page.html, markdown.text];
}

test("the 0.0.3 validation record identifies both candidates", async () => {
  for (const record of await validationRecords()) {
    expect(record).toContain("Bown 0.0.3");
    expect(record).toContain("WSL2");
    expect(record).toContain(
      "2d4d88f18d4979129b787bbb7ebf21ee62855c8e2621b452d52bdee697cdd4bb",
    );
    expect(record).toContain(
      "390aa54f90b515f13e9c0dc8268e89143029575423ec88fd6d85de38e27b8b30",
    );
  }
});

test("the Windows validation record identifies the tested 0.0.2 artifacts", async () => {
  for (const record of await validationRecords()) {
    expect(record).toContain("Bown 0.0.2");
    expect(record).toContain(
      "494d8c71f1fce6f66b1954219615a9b619b1d4c1089177c3d3a49319bfc1f81a",
    );
    expect(record).toContain(
      "1f950c55f1e62ba702cfd6a4318f90b5edcb776aed3dd10d85e9da8211aaa516",
    );
  }
});

test("the Data Lattice artwork is an accessible link to the starting guide", async () => {
  const { status, artwork } = await pageAt("/");
  expect(status).toBe(200);
  expect(artwork).toEqual({
    href: "/docs/guides/getting-started",
    label: "Open the Getting started guide",
  });
});

async function checkArticleLinks(path, links, { markdown = false } = {}) {
  const source = markdown ? `Markdown ${path}` : path;
  for (const href of links) {
    const destination = new URL(href, `${baseUrl}${path}`);
    const { pathname, hash } = destination;
    if (destination.origin !== origin || !pathname.startsWith("/docs"))
      continue;
    const targetPath = markdown ? pathname.replace(/\.md$/, "") : pathname;
    const context = `${source} links to ${href}`;
    expect(canonicalPaths, context).toContain(targetPath);
    if (hash) {
      const target = await pageAt(targetPath);
      const id = decodeURIComponent(hash.slice(1));
      expect(target.ids.has(id), context).toBe(true);
    }
  }
}

test("canonical pages, section navigation and heading links resolve", async () => {
  const pages = await Promise.all(canonicalPaths.map(pageAt));
  for (const [index, page] of pages.entries()) {
    const path = canonicalPaths[index];
    expect(page.status, path).toBe(200);
    expect(new URL(page.canonical).pathname, path).toBe(path);
    const navigation = page.sidebar.filter((href) =>
      canonicalPaths.includes(href),
    );
    expect(
      new Set(navigation).size,
      `no duplicate sidebar entries on ${path}`,
    ).toBe(navigation.length);
    for (const overview of [
      "/docs",
      ...Object.keys(sections).map((section) => `/docs/${section}`),
    ]) {
      expect(navigation, `section overview on ${path}`).toContain(overview);
    }
    expect(navigation, `active page on ${path}`).toContain(path);

    await checkArticleLinks(path, page.links);
  }
});

test("page Markdown, direct Markdown and negotiated Markdown agree", async () => {
  const fullResponse = await fetch(`${baseUrl}/llms-full.txt`);
  expect(fullResponse.status).toBe(200);
  const full = await fullResponse.text();
  for (const path of canonicalPaths) {
    const [markdown, direct, negotiated] = await Promise.all([
      markdownAt(path),
      fetchMarkdown(`/llms.mdx${path}.md`),
      fetchMarkdown(path, { Accept: "text/markdown" }),
    ]);
    for (const response of [markdown, direct, negotiated]) {
      expect(response.status, `Markdown ${path}`).toBe(200);
      expect(response.headers.get("content-type")).toContain("text/");
    }
    const { text } = markdown;
    expect(direct.text, path).toBe(text);
    expect(negotiated.text, path).toBe(text);
    expect(negotiated.headers.get("vary")).toContain("Accept");
    expect(full.includes(text.trim()), `full export includes ${path}`).toBe(
      true,
    );
    const links = Array.from(
      text.matchAll(/\[[^\]]*\]\(<?([^\s)>]+)>?\)/g),
      (match) => match[1],
    );
    await checkArticleLinks(path, links, { markdown: true });
  }
  for (const path of [
    "/docs.txt",
    "/docs/guides/runtime-files.txt",
    "/docs/unknown.md",
  ]) {
    expect(
      (await fetch(`${baseUrl}${path}`, { redirect: "manual" })).status,
      path,
    ).toBe(404);
  }
});

test("rendered evidence and social images are available", async () => {
  const urls = new Set();
  for (const path of canonicalPaths) {
    const page = await pageAt(path);
    expect(page.socialImage, path).toBeTruthy();
    for (const image of [...page.images, page.socialImage]) {
      // HTMLRewriter leaves entity escapes in attribute values.
      const url = new URL(image.replaceAll("&amp;", "&"), baseUrl);
      urls.add(url.pathname + url.search);
    }
  }
  for (const path of urls) {
    const response = await fetch(`${baseUrl}${path}`);
    expect(response.status, path).toBe(200);
    expect(response.headers.get("content-type"), path).toContain("image/");
    await response.arrayBuffer();
  }
});

test("search returns current pages and valid heading destinations", async () => {
  for (const [query, expected] of [
    ["bown package", "/docs/reference/package"],
    ["runtime files", "/docs/guides/runtime-files"],
    ["Current status", "/docs/project/status"],
    ["Windows x64", "/docs/project/status"],
    ["Upgrade from 0.0.2", "/docs/project/v0-0-3"],
  ]) {
    const response = await fetch(
      `${baseUrl}/api/search?query=${encodeURIComponent(query)}`,
    );
    expect(response.status).toBe(200);
    const results = await response.json();
    let found = false;
    for (const result of results) {
      const destination = new URL(result.url, baseUrl);
      if (destination.pathname === expected) found = true;
      expect(canonicalPaths).toContain(destination.pathname);
      if (destination.hash) {
        const page = await pageAt(destination.pathname);
        expect(
          page.ids.has(decodeURIComponent(destination.hash.slice(1))),
          result.url,
        ).toBe(true);
      }
    }
    expect(found, query).toBe(true);
  }
});

test("section links have a separate keyboard disclosure control", async () => {
  const page = await pageAt("/docs/guides/getting-started");
  expect(page.html).toContain('aria-label="Toggle Guides"');
  expect(page.sidebar).toContain("/docs/guides");
});

test("the first-candidate journey reaches both focused task guides", async () => {
  const overview = await pageAt("/docs/guides");
  for (const guide of ["runtime-files", "windows-gpui"]) {
    const path = `/docs/guides/${guide}`;
    expect(overview.links, `guide link ${path}`).toContain(path);
    const page = await pageAt(path);
    expect(page.status, path).toBe(200);
  }
});

test("project articles use their nested canonical routes", async () => {
  for (const slug of ["status", "roadmap"]) {
    const path = `/docs/project/${slug}`;
    const page = await pageAt(path);
    expect(page.status, path).toBe(200);
    if (slug === "status") expect(page.html).toContain("Current status");
    expect((await markdownAt(path)).status, `${path}.md`).toBe(200);
  }
});

test("moved articles retire every flat HTML and Markdown route", async () => {
  for (const retired of [
    "status",
    "status.md",
    "roadmap",
    "roadmap.md",
    "windows-native-workflow",
    "windows-gpui-fixture",
    "windows-runtime-assets",
    "windows-release-init",
    "v0-0-2",
  ]) {
    expect(
      (await fetch(`${baseUrl}/docs/${retired}`, { redirect: "manual" }))
        .status,
      retired,
    ).toBe(404);
  }
});
