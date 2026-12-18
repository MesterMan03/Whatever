---
title: Contributing to the docs
description: Where to edit guides, canonical reference sources, and the generated message catalogue.
---

## Run the site

From the repository root:

```sh
bun run docs:install
bun run docs:dev
```

The site uses [Astro Starlight](https://starlight.astro.build/). It builds static HTML with local Pagefind search; no documentation server or external search account is required in production.

## Edit the source of truth

| Content | Edit |
| --- | --- |
| Tutorials and guides | `website/src/content/docs/getting-started/` and `guides/` |
| Scripting API | `docs/scripting/<subsystem>.md` for each page and `docs/SCRIPTING.md` for the index |
| Editor / physics / shaders / sandbox | Their existing `docs/*.md` references |
| Wire contract and examples | `docs/IPC.md` |
| Native message fields | The actual types in `engine/src/script/ipc.rs` and related native DTOs |
| Navigation and theme | `website/astro.config.mjs`, `website/src/styles/docs.css` |

To add a subsystem, create a Markdown file in `docs/scripting/` with a top-level heading.
Use a lowercase filename with hyphens between words. Link it once on its own line in
`docs/SCRIPTING.md`, for example `- [Audio playback](scripting/audio.md)`.
The filename determines the website route (`/reference/api/audio/` in this example).
Both the website sidebar and Studio's offline guide follow the index order.

The generator checks for missing or duplicate links and builds the native message catalogue
from Rust definitions. If a native message introduces unfamiliar syntax, update
`website/scripts/generate-docs.mjs`. Git ignores generated pages. After editing a reference,
restart the dev server or run `bun run docs:generate`.

## Verify a change

```sh
bun run docs:build
bun run docs:preview
```

With the root development dependencies installed, also run `bun run docs:check-examples`.
It rebuilds the API and type-checks the scripting reference, tutorial and homepage examples against its
declarations. CI requires this check before deployment.

The build generates the reference, renders all pages, creates the search index, and checks local links, anchors, and assets. Set `DOCS_BASE` to a repository subpath when checking a project-site deployment. See `website/README.md` for Windows and POSIX examples.

Keep runnable examples aligned with the current API and the embedded VM's capability policy.

## GitHub Pages

The docs workflow builds and checks relevant pull requests. On `main` and manual runs, it uploads and deploys the static output to GitHub Pages. The workflow derives its origin and base path from Pages configuration, so both project sites and custom domains work.

Repository owners must select **GitHub Actions** under **Settings → Pages → Build and deployment → Source** once. The workflow does not commit built output or require a deployment branch.
