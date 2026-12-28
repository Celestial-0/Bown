import { expect, setDefaultTimeout, test } from "bun:test";

setDefaultTimeout(30_000);

const baseUrl = process.env.BOWN_DOCS_BASE_URL ?? "http://localhost:3421";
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
  project: ["status", "roadmap"],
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
        const response = await fetch(`${baseUrl}${path}`);
        const page = {
          status: response.status,
          ids: new Set(),
          links: [],
          images: [],
          sidebar: [],
          intro: "",
          description: "",
          canonical: null,
          socialImage: null,
        };
        page.html = await new HTMLRewriter()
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
              text: (chunk) => {
                page.intro += chunk.text;
              },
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
          })
          .transform(response)
          .text();
        return page;
      })(),
    );
  }
  return pageCache.get(path);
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
    let badge = "";
    let details = "";
    await new HTMLRewriter()
      .on("sup", {
        text: (chunk) => {
          badge += chunk.text;
        },
      })
      .on("dd code", {
        text: (chunk) => {
          details += chunk.text;
        },
      })
      .transform(await fetch(`${baseUrl}${path}`))
      .text();
    expect(badge, path).toContain(bownVersion);
    if (path === "/") expect(details).toContain(bownVersion);
  }
});

test("product pages and READMEs describe the toolkit and its supported platform", async () => {
  const description =
    "Bown is a command-line toolkit for GPUI developers. " +
    `Bown ${bownVersion} supports Windows x64 only. ` +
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
      const markdown = await fetch(`${baseUrl}${path}.md`);
      checkScope(await markdown.text(), `${path}.md`);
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
    const markdown = await (await fetch(`${baseUrl}${path}.md`)).text();
    expect(markdown, path).toContain(command);
    expect(markdown, path).toContain(checkout);
    expect(markdown, path).toContain(checkoutVersion);
    expect(markdown, path).toContain("Rust 1.96.0 or later");
    expect(markdown, path).not.toContain("the pinned toolchain");
  }
  for (const path of ["/", "/docs/guides/getting-started"]) {
    const response = await fetch(`${baseUrl}${path}`);
    expect(response.status, path).toBe(200);
    let code = "";
    await new HTMLRewriter()
      .on("pre", {
        text: (chunk) => {
          code += chunk.text;
        },
      })
      .transform(response)
      .text();
    expect(code, path).toContain(command);
    if (path === "/") {
      const home = await fetch(`${baseUrl}/`);
      expect(await home.text()).toContain("Install from crates.io");
    }
  }
});

test("the inventory example matches the version reported by Bown", async () => {
  const response = await fetch(`${baseUrl}/docs/reference/package-format.md`);
  expect(response.status).toBe(200);
  const field = (await response.text())
    .split("\n")
    .find((line) => line.includes("`producer.version`"));
  expect(field).toContain(`"${bownVersion}"`);
});

test("the Windows validation record identifies the tested 0.0.2 artifacts", async () => {
  const [page, markdown] = await Promise.all([
    pageAt("/docs/validation"),
    fetch(`${baseUrl}/docs/validation.md`).then((response) => response.text()),
  ]);
  for (const record of [page.html, markdown]) {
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
  const response = await fetch(`${baseUrl}/`);
  expect(response.status).toBe(200);
  let artwork = null;
  await new HTMLRewriter()
    .on("a.bown-artwork", {
      element: (element) => {
        artwork = {
          href: element.getAttribute("href"),
          label: element.getAttribute("aria-label"),
        };
      },
    })
    .transform(response)
    .text();
  expect(artwork).toEqual({
    href: "/docs/guides/getting-started",
    label: "Open the Getting started guide",
  });
});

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

    for (const href of page.links) {
      const destination = new URL(href, `${baseUrl}${path}`);
      if (destination.origin !== new URL(baseUrl).origin) continue;
      if (!destination.pathname.startsWith("/docs")) continue;
      expect(canonicalPaths, `${path} links to ${href}`).toContain(
        destination.pathname,
      );
      if (destination.hash) {
        const target = await pageAt(destination.pathname);
        expect(
          target.ids.has(decodeURIComponent(destination.hash.slice(1))),
          `${path} links to ${href}`,
        ).toBe(true);
      }
    }
  }
});

test("page Markdown, direct Markdown and negotiated Markdown agree", async () => {
  const fullResponse = await fetch(`${baseUrl}/llms-full.txt`);
  expect(fullResponse.status).toBe(200);
  const full = await fullResponse.text();
  for (const path of canonicalPaths) {
    const [markdown, direct, negotiated] = await Promise.all([
      fetch(`${baseUrl}${path}.md`),
      fetch(`${baseUrl}/llms.mdx${path}.md`),
      fetch(`${baseUrl}${path}`, { headers: { Accept: "text/markdown" } }),
    ]);
    for (const response of [markdown, direct, negotiated]) {
      expect(response.status, `Markdown ${path}`).toBe(200);
      expect(response.headers.get("content-type")).toContain("text/");
    }
    const text = await markdown.text();
    expect(await direct.text(), path).toBe(text);
    expect(await negotiated.text(), path).toBe(text);
    expect(negotiated.headers.get("vary")).toContain("Accept");
    expect(full.includes(text.trim()), `full export includes ${path}`).toBe(
      true,
    );
    for (const match of text.matchAll(/\[[^\]]*\]\(<?([^\s)>]+)>?\)/g)) {
      const destination = new URL(match[1], `${baseUrl}${path}`);
      if (destination.origin !== new URL(baseUrl).origin) continue;
      if (!destination.pathname.startsWith("/docs")) continue;
      const targetPath = destination.pathname.replace(/\.md$/, "");
      expect(canonicalPaths, `Markdown ${path} links to ${match[1]}`).toContain(
        targetPath,
      );
      if (destination.hash) {
        const target = await pageAt(targetPath);
        expect(
          target.ids.has(decodeURIComponent(destination.hash.slice(1))),
          `Markdown ${path} links to ${match[1]}`,
        ).toBe(true);
      }
    }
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
      // Exercise the configured image path on this running instance.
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
  ]) {
    const response = await fetch(
      `${baseUrl}/api/search?query=${encodeURIComponent(query)}`,
    );
    expect(response.status).toBe(200);
    const results = await response.json();
    expect(
      results.some(
        (result) => new URL(result.url, baseUrl).pathname === expected,
      ),
      query,
    ).toBe(true);
    for (const result of results) {
      const destination = new URL(result.url, baseUrl);
      expect(canonicalPaths).toContain(destination.pathname);
      if (destination.hash) {
        const page = await pageAt(destination.pathname);
        expect(
          page.ids.has(decodeURIComponent(destination.hash.slice(1))),
          result.url,
        ).toBe(true);
      }
    }
  }
});

test("section links have a separate keyboard disclosure control", async () => {
  const response = await fetch(`${baseUrl}/docs/guides/getting-started`);
  const html = await response.text();
  expect(html.includes('aria-label="Toggle Guides"')).toBe(true);
  expect(html.includes('href="/docs/guides"')).toBe(true);
});

test("the first-candidate journey reaches both focused task guides", async () => {
  const overview = await fetch(`${baseUrl}/docs/guides`);
  const html = await overview.text();
  for (const guide of ["runtime-files", "windows-gpui"]) {
    const path = `/docs/guides/${guide}`;
    expect(html.includes(`href="${path}"`), `guide link ${path}`).toBe(true);
    const page = await fetch(`${baseUrl}${path}`);
    expect(page.status, path).toBe(200);
  }
});

test("project articles use their nested canonical routes", async () => {
  const current = await fetch(`${baseUrl}/docs/project/status`);
  expect(current.status).toBe(200);
  expect(await current.text()).toContain("Current status");

  const retired = await fetch(`${baseUrl}/docs/status`, { redirect: "manual" });
  expect(retired.status).toBe(404);
});

test("moved articles retire every flat HTML and Markdown route", async () => {
  for (const [section, slug] of [
    ["project", "status"],
    ["project", "roadmap"],
  ]) {
    for (const suffix of ["", ".md"]) {
      const current = await fetch(
        `${baseUrl}/docs/${section}/${slug}${suffix}`,
      );
      expect(current.status, `${section}/${slug}${suffix}`).toBe(200);
      const retired = await fetch(`${baseUrl}/docs/${slug}${suffix}`, {
        redirect: "manual",
      });
      expect(retired.status, `${slug}${suffix}`).toBe(404);
    }
  }

  for (const retired of [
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
