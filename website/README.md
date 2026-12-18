# Whatever modding docs

An [Astro Starlight](https://starlight.astro.build/) static documentation website.
Requires Bun 1.4.2+ for dependency installation, scripts and the Astro build.
It is independent of the native engine build and does not launch mod scripts.

From the repository root:

```sh
bun run docs:install
bun run docs:dev
bun run docs:build
bun run docs:preview
```

The dev server defaults to `http://127.0.0.1:4321`. Search is generated during the
production build; use `docs:preview` to test it. Build output is `website/dist/`.
Dependencies have their own `website/bun.lock`; no native toolchain is needed.

## Content

- Write tutorials and guides in `src/content/docs/`.
- Edit the [scripting reference](../docs/SCRIPTING.md) in `../docs/scripting/` and
  the other references in `../docs/`.
- Give each new subsystem a lowercase, hyphenated filename and a top-level heading.
  Add one link on its own line in `../docs/SCRIPTING.md`, like
  `- [Audio playback](scripting/audio.md)`. Studio and the website follow that order.
- `scripts/scripting.mjs` checks the index for missing or duplicate pages.
  `scripts/generate-docs.mjs` generates the reference pages and the native message
  catalogue from Rust definitions. Update the generator for new native enum syntax.
  The dev and build commands recreate the generated files, which Git ignores.
- After changing canonical files while dev is running, run `bun run docs:generate`
  or restart the dev server. Authored guide edits reload normally.
- Links in Markdown use root-relative documentation routes, such as
  `/reference/api/scenes/`. The Markdown plugin adds the configured deployment base.
  Astro components should use `import.meta.env.BASE_URL`.

`docs:build` checks internal routes, anchors, and asset references after rendering.
It doesn't fetch external websites. The native IPC specification distinguishes
declared variants from inactive/unimplemented behavior.

`bun run docs:check-examples` rebuilds the API and type-checks the homepage,
tutorial and scripting reference snippets against its declarations. This separate check needs the root
development dependencies (`bun install --frozen-lockfile`), but no native toolchain.
CI runs it before allowing a Pages deployment.

## GitHub Pages

`.github/workflows/docs.yml` builds relevant pull requests and deploys pushes to
`main` plus manual runs on `main`. It uses the standard GitHub Pages artifact and
deployment actions with job-scoped permissions. PRs never receive deployment
permissions and don't require Pages to be enabled.

Once, set **Settings → Pages → Build and deployment → Source → GitHub Actions**
in the repository. The default project URL will be
`https://mesterman03.github.io/Whatever/`; configure-pages supplies the actual
origin/base path, including a custom domain if one is configured.

This change prepares the workflow locally. It takes effect after the changes are
pushed to GitHub. No built files or deployment branch are committed.

To verify the project base locally in PowerShell:

```powershell
$env:DOCS_SITE = "https://mesterman03.github.io"
$env:DOCS_BASE = "/Whatever"
bun run docs:build
bun run docs:preview
```

Open `http://127.0.0.1:4321/Whatever/`. Remove the overrides for a root preview:

```powershell
Remove-Item Env:DOCS_SITE, Env:DOCS_BASE -ErrorAction SilentlyContinue
```

On POSIX shells:

```sh
DOCS_SITE=https://mesterman03.github.io DOCS_BASE=/Whatever bun run docs:build
DOCS_SITE=https://mesterman03.github.io DOCS_BASE=/Whatever bun run docs:preview
```
